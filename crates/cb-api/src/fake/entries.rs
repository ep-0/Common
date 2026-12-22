//! Entries: capture, the Book query (every `EntrySort` in both directions, empty values last, ties on `seq` DESC),
//! facets, patches and the Inbox, deletes and merges, stable citation keys, inserts and search.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use cb_types::{
    AttributionStatus, Capture, CiteStyle, CiteTargetView, CoreEvent, DeleteMode, DocId,
    EntryDetail, EntryId, EntryKind, EntryPatch, EntryQuery, EntrySort, EntryStatus, EntrySummary,
    Facets, HeadlinePref, InsertFormat, InsertPayload, InsertTarget, NearDuplicate, OriginalText,
    Page, Placement, PlacementFilter, Provenance, RankedResource, RefinementId, RefinementKind,
    RefinementStatus, ResourceId, SearchHit, SearchHitKind, SortDir, StageSet, StatedSource,
    Suggestion,     SuggestionState, SuggestionWhy, TagView, TextAuthor, Timestamp, Visibility,
};

use super::state::{FakeEntry, Fx, KeyOwner, State, normalize_tag, not_found, refused};
use super::text;
use crate::CoreError;

/// Default number of results for `complete_titles` and `search_everything` when the caller passes 0.
const DEFAULT_RESULTS: usize = 20;

/// Store snippet markers (§5.1 `cb_store::fts`), which cb-ui-kit turns into highlight ranges.
const SNIPPET_START: char = '\u{E000}';
const SNIPPET_END: char = '\u{E001}';

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SortKey {
    Time(Timestamp),
    Text(String),
    Num(i64),
}

impl State {
    /// Adds a scripted entry: keeps its cite key when it is set and unique, otherwise assigns one.
    pub(super) fn ingest_entry(&mut self, mut detail: EntryDetail) {
        let quote = detail.analysis.as_ref().and_then(|a| a.quote.as_ref());
        let work = quote
            .and_then(|q| q.work.clone())
            .or_else(|| detail.attribution.as_ref().and_then(|a| a.work.clone()));
        let locator = quote.and_then(|q| q.locator.clone());
        let wanted = detail.summary.cite_key.trim().to_owned();
        detail.summary.cite_key = if wanted.is_empty() {
            let base = text::base_key(
                detail.summary.author.as_deref(),
                work.as_deref(),
                locator.as_deref(),
                None,
                &detail.summary.title,
            );
            self.unique_key(&base)
        } else {
            self.unique_key(&wanted)
        };
        let id = detail.summary.id;
        self.keys.insert(
            text::casefold(&detail.summary.cite_key),
            KeyOwner::Entry(id),
        );
        let links = detail.related.iter().map(|r| (r.id, r.kind)).collect();
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.insert(
            id,
            FakeEntry {
                detail,
                seq,
                trashed: false,
                links,
                blocked_tags: Default::default(),
                work,
                locator,
            },
        );
    }

    /// `base`, or `base-2`, `base-3`, ... : unique across entry keys, aliases and source keys (case-insensitive).
    pub(super) fn unique_key(&self, base: &str) -> String {
        let base = if base.is_empty() { "note" } else { base };
        if !self.keys.contains_key(&text::casefold(base)) {
            return base.to_owned();
        }
        let mut n = 2_u32;
        loop {
            let key = format!("{base}-{n}");
            if !self.keys.contains_key(&text::casefold(&key)) {
                return key;
            }
            n += 1;
        }
    }

    pub(super) fn capture(&mut self, c: Capture, fx: &mut Fx) -> Result<EntrySummary, CoreError> {
        if self.fail_captures > 0 {
            self.fail_captures -= 1;
            return Err(CoreError::new(
                "Not kept",
                "The book couldn't be written just now (scripted failure). Your text is still here; try again.",
                true,
            ));
        }
        if let Some(existing) = self.entries.get(&c.id) {
            return Ok(existing.detail.summary.clone());
        }
        if c.text.trim().is_empty() {
            return Err(refused("Nothing to keep", "The note is empty."));
        }
        let mut c = c;
        let id = c.id;
        let mut kind = c
            .kind_hint
            .map_or_else(|| heuristic_kind(&c.text), |(k, _)| k);
        if let Some(q) = cb_text::quotation::read(&c.text)
            && (kind.is_verbatim() || (q.whole && c.kind_hint.is_none()))
            && c.author.is_none()
            && c.work.is_none()
        {
            if !kind.is_verbatim() {
                kind = EntryKind::Quote;
            }
            c.user_source = c.user_source.or(q.source());
            let place = q.place_or_address();
            (c.author, c.work, c.locator) = (q.author, q.work, place);
        }
        let title = text::title_from(&c.text);
        let base = text::base_key(
            c.author.as_deref(),
            c.work.as_deref(),
            c.locator.as_deref(),
            None,
            &title,
        );
        let cite_key = self.unique_key(&base);
        let now = Timestamp::now();
        let mut tags: Vec<TagView> = Vec::new();
        for raw in &c.tags {
            let name = raw.trim().trim_start_matches('#').trim();
            if !name.is_empty()
                && !tags
                    .iter()
                    .any(|t| normalize_tag(&t.name) == normalize_tag(name))
            {
                tags.push(TagView {
                    name: name.to_owned(),
                    provenance: Provenance::User,
                });
            }
        }
        let summary = EntrySummary {
            id,
            kind,
            title,
            display_text: c.text.clone(),
            showing_refinement: false,
            tags,
            created_at: now,
            updated_at: now,
            status: EntryStatus::New,
            pinned: false,
            archived: false,
            private: c.private,
            placed_in_docs: 0,
            saved_resources: 0,
            resources: 0,
            attribution: None,
            flagged: false,
            starred: false,
            insight_kind: None,
            author: c.author.clone(),
            last_seen_at: None,
            cite_key: cite_key.clone(),
            in_inbox: true,
        };
        let normalized = normalize_text(&c.text);
        let duplicate_of = self
            .entries
            .values()
            .find(|e| !e.trashed && normalize_text(&e.original()) == normalized)
            .map(|e| e.detail.summary.id);
        let detail = EntryDetail {
            summary,
            originals: vec![OriginalText {
                version: 1,
                text: c.text,
                author: TextAuthor::User,
                created_at: now,
            }],
            refinements: Vec::new(),
            analysis: None,
            resources: Vec::new(),
            attribution: None,
            related: Vec::new(),
            stages: Vec::new(),
            origin: c.origin,
            user_source: c.user_source,
            source: StatedSource::default(),
            placements: Vec::new(),
            headline: HeadlinePref::Auto,
            near_duplicates: Vec::new(),
            sent_to_internet: Vec::new(),
        };
        self.keys
            .insert(text::casefold(&cite_key), KeyOwner::Entry(id));
        let seq = self.next_seq;
        self.next_seq += 1;
        self.entries.insert(
            id,
            FakeEntry {
                detail,
                seq,
                trashed: false,
                links: Vec::new(),
                blocked_tags: Default::default(),
                work: c.work,
                locator: c.locator,
            },
        );
        let summary = self.entry(id)?.detail.summary.clone();
        fx.emit(CoreEvent::EntryCreated(summary));
        if let Some(other) = duplicate_of {
            let dup = NearDuplicate {
                other,
                score: 1.0,
                exact_text: true,
            };
            self.entry_mut(id)?.detail.near_duplicates.push(dup.clone());
            fx.emit(CoreEvent::NearDuplicate { entry: id, dup });
        }
        let enrichment = &self.settings.enrichment;
        if c.enrich && enrichment.auto_enrich {
            self.start_enrichment(id, StageSet::ALL, None, fx);
        }
        Ok(self.entry(id)?.detail.summary.clone())
    }

    pub(super) fn query(&self, q: &EntryQuery) -> Page<EntrySummary> {
        let hits = self.sorted_hits(q);
        let total = u64::try_from(hits.len()).unwrap_or(u64::MAX);
        let limit = if q.limit == 0 {
            EntryQuery::DEFAULT_LIMIT
        } else {
            q.limit
        };
        let items = hits
            .into_iter()
            .skip(to_usize(q.offset))
            .take(to_usize(limit))
            .map(|e| e.detail.summary.clone())
            .collect();
        Page {
            items,
            total,
            offset: q.offset,
        }
    }

    fn sorted_hits(&self, q: &EntryQuery) -> Vec<&FakeEntry> {
        let terms = q.text.as_deref().map(text::terms).unwrap_or_default();
        let mut keyed: Vec<(Option<SortKey>, u64, &FakeEntry)> = self
            .entries
            .values()
            .filter(|e| self.matches(e, q))
            .map(|e| (sort_key(e, q.sort, &terms), e.seq, e))
            .collect();
        let pin_first = q.pinned_first && !(q.sort == EntrySort::Relevance && !terms.is_empty());
        keyed.sort_by(|a, b| {
            let by_pin = if pin_first {
                b.2.detail.summary.pinned.cmp(&a.2.detail.summary.pinned)
            } else {
                Ordering::Equal
            };
            by_pin
                .then_with(|| match (&a.0, &b.0) {
                    (None, None) => Ordering::Equal,
                    // Empty values sort last in both directions.
                    (None, Some(_)) => Ordering::Greater,
                    (Some(_), None) => Ordering::Less,
                    (Some(x), Some(y)) => match q.dir {
                        SortDir::Asc => x.cmp(y),
                        SortDir::Desc => y.cmp(x),
                    },
                })
                .then_with(|| b.1.cmp(&a.1))
        });
        keyed.into_iter().map(|(_, _, e)| e).collect()
    }

    fn matches(&self, e: &FakeEntry, q: &EntryQuery) -> bool {
        let s = &e.detail.summary;
        if !visible(q.trashed, e.trashed) || !visible(q.archived, s.archived) {
            return false;
        }
        if let Some(raw) = q.text.as_deref() {
            let hay = e.haystack();
            if !text::terms(raw).iter().all(|t| hay.contains(t.as_str())) {
                return false;
            }
        }
        if !q.kinds.is_empty() && !q.kinds.contains(&s.kind) {
            return false;
        }
        if !q.tags_all.iter().all(|t| e.has_tag(t)) || q.tags_none.iter().any(|t| e.has_tag(t)) {
            return false;
        }
        if let Some(author) = q.author.as_deref() {
            let want = text::casefold(author.trim());
            if !s
                .author
                .as_deref()
                .is_some_and(|a| text::casefold(a).contains(&want))
            {
                return false;
            }
        }
        if let Some(r) = &q.collection {
            let Some(c) = self.collection_by_ref(r) else {
                return false;
            };
            if !self.collection_contains(c, e) {
                return false;
            }
        }
        if let Some(source) = q.source
            && !e
                .detail
                .resources
                .iter()
                .any(|r| r.resource.hits.iter().any(|h| h.source == source))
        {
            return false;
        }
        if !q.statuses.is_empty() && !q.statuses.contains(&s.status) {
            return false;
        }
        let placed = s.placed_in_docs > 0;
        match q.placement {
            PlacementFilter::Any => {}
            PlacementFilter::Homeless if placed => return false,
            PlacementFilter::Placed if !placed => return false,
            PlacementFilter::Homeless | PlacementFilter::Placed => {}
        }
        if let Some((from, to)) = q.created
            && (s.created_at < from || s.created_at >= to)
        {
            return false;
        }
        if q.attribution.is_some() && s.attribution != q.attribution {
            return false;
        }
        if (q.flagged_only && !s.flagged)
            || (q.untagged && !s.tags.is_empty())
            || (q.inbox && !s.in_inbox)
        {
            return false;
        }
        let wants = |want: Option<bool>, have: bool| want.is_none_or(|w| w == have);
        wants(q.starred, s.starred)
            && wants(q.private, s.private)
            && wants(q.has_sources, s.resources > 0)
            && wants(q.has_links, self.has_links(e))
    }

    /// Any link in either direction whose kind is not `duplicate`.
    fn has_links(&self, e: &FakeEntry) -> bool {
        let id = e.detail.summary.id;
        e.links
            .iter()
            .any(|(_, k)| *k != cb_types::LinkKind::Duplicate)
            || self.entries.values().any(|other| {
                other
                    .links
                    .iter()
                    .any(|(to, k)| *to == id && *k != cb_types::LinkKind::Duplicate)
            })
    }

    pub(super) fn facets(&self, q: &EntryQuery) -> Facets {
        let hits: Vec<&FakeEntry> = self
            .entries
            .values()
            .filter(|e| self.matches(e, q))
            .collect();
        let count = |pred: &dyn Fn(&EntrySummary) -> bool| {
            u32::try_from(hits.iter().filter(|e| pred(&e.detail.summary)).count())
                .unwrap_or(u32::MAX)
        };
        let kinds = EntryKind::ALL
            .iter()
            .map(|k| (*k, count(&|s: &EntrySummary| s.kind == *k)))
            .filter(|(_, n)| *n > 0)
            .collect();
        let statuses = EntryStatus::ALL
            .iter()
            .map(|st| (*st, count(&|s: &EntrySummary| s.status == *st)))
            .filter(|(_, n)| *n > 0)
            .collect();
        let mut tags: BTreeMap<String, (String, u32)> = BTreeMap::new();
        let mut authors: BTreeMap<String, (String, u32)> = BTreeMap::new();
        for e in &hits {
            for t in &e.detail.summary.tags {
                tags.entry(text::casefold(&t.name))
                    .or_insert_with(|| (t.name.clone(), 0))
                    .1 += 1;
            }
            if let Some(a) = e
                .detail
                .summary
                .author
                .as_deref()
                .filter(|a| !a.trim().is_empty())
            {
                authors
                    .entry(text::casefold(a))
                    .or_insert_with(|| (a.to_owned(), 0))
                    .1 += 1;
            }
        }
        Facets {
            kinds,
            tags: ranked(tags),
            authors: ranked(authors),
            statuses,
            homeless: count(&|s: &EntrySummary| s.placed_in_docs == 0),
        }
    }

    pub(super) fn patch_entry(
        &mut self,
        id: EntryId,
        p: EntryPatch,
        fx: &mut Fx,
    ) -> Result<EntrySummary, CoreError> {
        let refined_when_ok = self.settings.enrichment.headline_refined_when_ok;
        let e = self.entry_mut(id)?;
        let title = match p.title.as_deref().map(str::trim) {
            Some("") => return Err(refused("Not changed", "A title can't be empty.")),
            other => other.map(str::to_owned),
        };
        let acted = title.is_some()
            || p.kind.is_some()
            || !p.tags_add.is_empty()
            || !p.tags_remove.is_empty()
            || p.user_source.is_some()
            || p.source.is_some()
            || p.pinned.is_some()
            || p.archived.is_some()
            || p.private.is_some()
            || p.starred.is_some();
        let s = &mut e.detail.summary;
        if let Some(t) = title {
            s.title = t;
        }
        if let Some(k) = p.kind {
            s.kind = k;
        }
        for raw in &p.tags_remove {
            let want = normalize_tag(raw);
            let had = s.tags.len();
            s.tags.retain(|t| normalize_tag(&t.name) != want);
            if s.tags.len() < had {
                e.blocked_tags.insert(want);
            }
        }
        for raw in &p.tags_add {
            let name = raw.trim().trim_start_matches('#').trim();
            let want = normalize_tag(name);
            if name.is_empty() {
                continue;
            }
            e.blocked_tags.remove(&want);
            match s.tags.iter_mut().find(|t| normalize_tag(&t.name) == want) {
                Some(theirs) => theirs.provenance = Provenance::User,
                None => s.tags.push(TagView {
                    name: name.to_owned(),
                    provenance: Provenance::User,
                }),
            }
        }
        if let Some(source) = p.user_source {
            e.detail.user_source = source
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty());
            (e.work, e.locator) = (None, None);
        }
        if let Some(source) = p.source {
            set_source(e, source);
        }
        let s = &mut e.detail.summary;
        if let Some(v) = p.pinned {
            s.pinned = v;
        }
        if let Some(v) = p.archived {
            s.archived = v;
        }
        if let Some(v) = p.private {
            s.private = v;
        }
        if let Some(v) = p.starred {
            s.starred = v;
        }
        e.touch(false);
        e.detail.summary.in_inbox = match p.reviewed {
            Some(reviewed) => !reviewed,
            None if acted => false,
            None => e.detail.summary.in_inbox,
        };
        refresh_headline(e, refined_when_ok);
        let summary = e.detail.summary.clone();
        fx.emit(CoreEvent::EntryUpdated(summary.clone()));
        Ok(summary)
    }

    pub(super) fn edit_original(
        &mut self,
        id: EntryId,
        new_text: String,
        fx: &mut Fx,
    ) -> Result<u32, CoreError> {
        if new_text.trim().is_empty() {
            return Err(refused("Not changed", "The original can't be empty."));
        }
        let refined_when_ok = self.settings.enrichment.headline_refined_when_ok;
        let auto = self.settings.enrichment.auto_enrich;
        let e = self.entry_mut(id)?;
        let version = e.original_version() + 1;
        // What was only read off the old text goes along with the new one.
        let old = e.original();
        if e.detail.summary.title == text::title_from(&old) {
            e.detail.summary.title = text::title_from(&new_text);
        }
        let named = |t: &str| {
            cb_text::quotation::read(t).map(|q| {
                let place = q.place_or_address();
                StatedSource { author: q.author, work: q.work, place }
            })
        };
        if let (Some(was), Some(now)) = (named(&old), named(&new_text))
            && was == source_of(e)
            && now != was
        {
            set_source(e, now);
        }
        e.detail.originals.push(OriginalText {
            version,
            text: new_text,
            author: TextAuthor::User,
            created_at: Timestamp::now(),
        });
        // Their words are what the note shows from now on.
        e.detail.headline = HeadlinePref::Original;
        e.touch(true);
        refresh_headline(e, refined_when_ok);
        fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
        if auto {
            self.start_enrichment(id, StageSet::ALL, None, fx);
        }
        Ok(version)
    }

    pub(super) fn set_headline(
        &mut self,
        id: EntryId,
        pref: HeadlinePref,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let refined_when_ok = self.settings.enrichment.headline_refined_when_ok;
        let e = self.entry_mut(id)?;
        if let HeadlinePref::Refinement(rid) = pref
            && !e.detail.refinements.iter().any(|r| r.id == rid)
        {
            return Err(not_found("rewrite"));
        }
        e.detail.headline = pref;
        e.touch(true);
        refresh_headline(e, refined_when_ok);
        fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
        Ok(())
    }

    pub(super) fn set_resource_state(
        &mut self,
        entry: EntryId,
        res: ResourceId,
        state: SuggestionState,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let e = self.entry_mut(entry)?;
        let r = e
            .detail
            .resources
            .iter_mut()
            .find(|r| r.resource.id == res)
            .ok_or_else(|| not_found("source"))?;
        r.state = state;
        recount(e);
        fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
        Ok(())
    }

    pub(super) fn mark_seen(&mut self, id: EntryId) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.detail.summary.last_seen_at = Some(Timestamp::now());
        }
    }

    pub(super) fn delete_entry(
        &mut self,
        id: EntryId,
        mode: DeleteMode,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let e = self.entry_mut(id)?;
        match mode {
            DeleteMode::Archive => {
                e.detail.summary.archived = true;
                e.touch(true);
                fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
            }
            DeleteMode::SoftDelete => {
                e.trashed = true;
                e.touch(false);
                fx.emit(CoreEvent::EntryRemoved(id));
                self.runs.remove(&id);
            }
            DeleteMode::Restore => {
                e.trashed = false;
                e.detail.summary.archived = false;
                e.touch(false);
                fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
                fx.emit(CoreEvent::EntryRestored(id));
            }
        }
        Ok(())
    }

    /// Link (`merge` false: a `duplicate` link) or Merge (`merge` true: `other` is absorbed into `id`, its key becomes
    /// an alias of `id`). Either way both leave the Inbox and the near-duplicate banner goes away.
    pub(super) fn resolve_duplicate(
        &mut self,
        id: EntryId,
        other: EntryId,
        merge: bool,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        if id == other {
            return Err(refused(
                "Not changed",
                "A note can't be a duplicate of itself.",
            ));
        }
        // A trashed note (an absorbed one included) is neither merged nor linked: merging into a trashed keeper would
        // hide both notes, and absorbing an absorbed one again would re-point its alias.
        if self.entry(id)?.trashed || self.entry(other)?.trashed {
            let title = if merge { "Not merged" } else { "Not linked" };
            return Err(refused(title, "That note is in the trash."));
        }
        for (a, b) in [(id, other), (other, id)] {
            let e = self.entry_mut(a)?;
            e.detail.near_duplicates.retain(|d| d.other != b);
        }
        if !merge {
            let e = self.entry_mut(id)?;
            if !e.links.contains(&(other, cb_types::LinkKind::Duplicate)) {
                e.links.push((other, cb_types::LinkKind::Duplicate));
            }
            for x in [id, other] {
                let e = self.entry_mut(x)?;
                e.touch(true);
                fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
            }
            return Ok(());
        }
        let refined_when_ok = self.settings.enrichment.headline_refined_when_ok;
        let absorbed = self.entry_mut(other)?;
        absorbed.trashed = true;
        absorbed.touch(false);
        let absorbed_key = absorbed.detail.summary.cite_key.clone();
        let originals = absorbed.detail.originals.clone();
        let tags = absorbed.detail.summary.tags.clone();
        let links = absorbed.links.clone();
        let resources = absorbed.detail.resources.clone();
        let placements = absorbed.detail.placements.clone();
        let keeper = self.entry_mut(id)?;
        let first_new = keeper.original_version() + 1;
        for (version, o) in (first_new..).zip(originals) {
            keeper.detail.originals.push(OriginalText {
                version,
                text: o.text,
                author: o.author,
                created_at: Timestamp::now(),
            });
        }
        for t in tags {
            if !keeper.has_tag(&t.name) {
                keeper.detail.summary.tags.push(t);
            }
        }
        for (to, kind) in links {
            if to != id && !keeper.links.contains(&(to, kind)) {
                keeper.links.push((to, kind));
            }
        }
        for r in resources {
            if !keeper
                .detail
                .resources
                .iter()
                .any(|k| k.resource.id == r.resource.id)
            {
                keeper.detail.resources.push(r);
            }
        }
        for p in placements {
            if !keeper.detail.placements.contains(&p) {
                keeper.detail.placements.push(p);
            }
        }
        recount(keeper);
        keeper.touch(true);
        refresh_headline(keeper, refined_when_ok);
        let keeper_summary = keeper.detail.summary.clone();
        // The absorbed key (and any alias that pointed at the absorbed entry) now resolves to the keeper, and so do
        // the keys of the sources that moved with it.
        for owner in self.keys.values_mut() {
            match owner {
                KeyOwner::Alias(a) if *a == other => *a = id,
                KeyOwner::Resource { entry, .. } if *entry == other => *entry = id,
                _ => {}
            }
        }
        self.keys
            .insert(text::casefold(&absorbed_key), KeyOwner::Alias(id));
        for c in &mut self.collections {
            if let Some(pos) = c.members.iter().position(|m| *m == other) {
                if c.members.contains(&id) {
                    c.members.remove(pos);
                } else {
                    c.members[pos] = id;
                }
            }
        }
        self.runs.remove(&other);
        fx.emit(CoreEvent::EntryRemoved(other));
        fx.emit(CoreEvent::EntryUpdated(keeper_summary));
        Ok(())
    }

    pub(super) fn resolve_cite_key(&self, key: &str) -> Option<CiteTargetView> {
        let key = key
            .trim()
            .trim_start_matches('[')
            .trim_start_matches('@')
            .trim_end_matches(']')
            .trim();
        match self.keys.get(&text::casefold(key))? {
            KeyOwner::Entry(id) | KeyOwner::Alias(id) => self
                .entries
                .get(id)
                .map(|e| CiteTargetView::Entry(e.detail.summary.clone())),
            KeyOwner::Resource { entry, resource } => {
                let e = self.entries.get(entry)?;
                let r = e
                    .detail
                    .resources
                    .iter()
                    .find(|r| r.resource.id == *resource)?;
                Some(CiteTargetView::Resource {
                    resource: r.resource.clone(),
                    entry: *entry,
                })
            }
        }
    }

    /// The source's stored key, assigned on its first citation (and the source saved for the entry).
    pub(super) fn resource_key(
        &mut self,
        entry: EntryId,
        res: ResourceId,
        fx: &mut Fx,
    ) -> Result<String, CoreError> {
        let e = self.entry(entry)?;
        let r = e
            .detail
            .resources
            .iter()
            .find(|r| r.resource.id == res)
            .ok_or_else(|| not_found("source"))?;
        if let Some(key) = self.resource_keys.get(&res) {
            return Ok(key.clone());
        }
        // "Last, First" or "First Last": base_key takes the last word of what it is given.
        let surname = r.resource.authors.first().map(|a| {
            a.split_once(',')
                .map_or(a.as_str(), |(last, _)| last)
                .to_owned()
        });
        let base = text::base_key(
            surname.as_deref(),
            None,
            None,
            r.resource.year,
            &r.resource.title,
        );
        let key = self.unique_key(&base);
        self.keys.insert(
            text::casefold(&key),
            KeyOwner::Resource {
                entry,
                resource: res,
            },
        );
        self.resource_keys.insert(res, key.clone());
        let e = self.entry_mut(entry)?;
        if let Some(r) = e.detail.resources.iter_mut().find(|r| r.resource.id == res)
            && r.state != SuggestionState::Saved
        {
            r.state = SuggestionState::Saved;
            recount(e);
            fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
        }
        Ok(key)
    }

    pub(super) fn format_insert(
        &mut self,
        target: InsertTarget,
        format: InsertFormat,
        style: CiteStyle,
        fx: &mut Fx,
    ) -> Result<InsertPayload, CoreError> {
        match target {
            InsertTarget::Entry(id) => {
                let e = self.entry(id)?;
                Ok(entry_payload(e, format, style))
            }
            InsertTarget::Resource { entry, resource } => {
                if !format.allowed_for_resource() {
                    return Err(refused(
                        "Can't insert a source that way",
                        "A source can be inserted as a citation key, a footnote or a link.",
                    ));
                }
                let r = self
                    .entry(entry)?
                    .detail
                    .resources
                    .iter()
                    .find(|r| r.resource.id == resource)
                    .map(|r| r.resource.clone())
                    .ok_or_else(|| not_found("source"))?;
                let (text, cite_key, footnote) = match format {
                    InsertFormat::Link => (format!("[{}]({})", r.title, r.url), None, None),
                    InsertFormat::Footnote => {
                        let key = self.resource_key(entry, resource, fx)?;
                        let year = r.year.map(|y| format!(" ({y})")).unwrap_or_default();
                        let authors = if r.authors.is_empty() {
                            String::new()
                        } else {
                            format!("{}, ", r.authors.join(", "))
                        };
                        let def = format!("[^1]: {authors}*{}*{year}. {} [@{key}]", r.title, r.url);
                        ("[^1]".to_owned(), Some(key), Some(def))
                    }
                    _ => {
                        let key = self.resource_key(entry, resource, fx)?;
                        (format!("[@{key}]"), Some(key), None)
                    }
                };
                Ok(InsertPayload {
                    target,
                    format,
                    text,
                    cite_key,
                    footnote_definition: footnote,
                    warning: None,
                })
            }
        }
    }

    /// Houses the entry in `doc` and takes it out of the Inbox.
    pub(super) fn record_insertion(
        &mut self,
        doc: DocId,
        payload: &InsertPayload,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let meta = self
            .library
            .meta(doc)
            .ok_or_else(|| not_found("document"))?;
        match payload.target {
            InsertTarget::Entry(id) => {
                let e = self.entry_mut(id)?;
                let kind = payload.format.kind();
                if !e
                    .detail
                    .placements
                    .iter()
                    .any(|p| p.doc == doc && p.kind == kind)
                {
                    e.detail.placements.push(Placement {
                        doc,
                        doc_title: meta.title.clone(),
                        kind,
                    });
                }
                recount(e);
                e.touch(true);
                fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
            }
            InsertTarget::Resource { entry, resource } => {
                let e = self.entry_mut(entry)?;
                if let Some(r) = e
                    .detail
                    .resources
                    .iter_mut()
                    .find(|r| r.resource.id == resource)
                {
                    r.state = SuggestionState::Saved;
                }
                recount(e);
                e.touch(true);
                fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
            }
        }
        Ok(())
    }

    pub(super) fn complete_titles(&self, prefix: &str, limit: u32) -> Vec<(EntryId, String)> {
        let want = text::casefold(prefix.trim());
        let mut hits: Vec<(bool, Timestamp, EntryId, String)> = self
            .entries
            .values()
            .filter(|e| !e.trashed)
            .filter_map(|e| {
                let title = &e.detail.summary.title;
                let folded = text::casefold(title);
                let starts = folded.starts_with(&want);
                (starts || folded.contains(&want)).then(|| {
                    (
                        starts,
                        e.detail.summary.updated_at,
                        e.detail.summary.id,
                        title.clone(),
                    )
                })
            })
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        hits.into_iter()
            .take(results(limit))
            .map(|(_, _, id, title)| (id, title))
            .collect()
    }

    pub(super) fn search_everything(&self, q: &str, limit: u32) -> Vec<SearchHit> {
        let terms = text::terms(q);
        if terms.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<SearchHit> = Vec::new();
        for e in self.entries.values().filter(|e| !e.trashed) {
            if let Some(score) = score(&e.haystack(), &terms) {
                hits.push(SearchHit {
                    kind: SearchHitKind::Entry(e.detail.summary.id),
                    title: e.detail.summary.title.clone(),
                    snippet: snippet(&e.detail.summary.display_text, &terms),
                    score,
                });
            }
        }
        for (doc, meta, body) in self.library.indexed_docs() {
            if let Some(score) = score(&text::casefold(&format!("{} {body}", meta.title)), &terms) {
                hits.push(SearchHit {
                    kind: SearchHitKind::Doc(doc),
                    title: meta.title.clone(),
                    snippet: snippet(&body, &terms),
                    score,
                });
            }
        }
        for d in self.dialogues.values().filter(|d| d.is_listed()) {
            for t in &d.view.turns {
                if let Some(score) = score(&text::casefold(&t.content), &terms) {
                    hits.push(SearchHit {
                        kind: SearchHitKind::Turn {
                            dialogue: d.view.id,
                            turn: t.id,
                        },
                        title: d.view.title.clone(),
                        snippet: snippet(&t.content, &terms),
                        score,
                    });
                }
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.title.cmp(&b.title))
        });
        hits.truncate(results(limit));
        hits
    }

    /// Nearby (F7): keyword overlap only; never generated text.
    pub(super) fn suggest_for_passage(&self, passage: &str) -> Vec<Suggestion> {
        let want = text::content_terms(passage);
        if want.len() < 3 {
            return Vec::new();
        }
        let mut out: Vec<Suggestion> = self
            .entries
            .values()
            .filter(|e| !e.trashed && !e.detail.summary.archived)
            .filter_map(|e| {
                let s = &e.detail.summary;
                let tag_text: Vec<&str> = s.tags.iter().map(|t| t.name.as_str()).collect();
                let have = text::content_terms(&format!(
                    "{} {} {}",
                    s.title,
                    s.display_text,
                    tag_text.join(" ")
                ));
                let shared: Vec<String> =
                    want.iter().filter(|w| have.contains(w)).cloned().collect();
                if shared.is_empty() {
                    return None;
                }
                let score = shared.len() as f32 / (have.len().max(1) as f32).sqrt();
                Some(Suggestion {
                    entry: s.clone(),
                    score,
                    why: SuggestionWhy::Keyword(shared.into_iter().take(3).collect()),
                })
            })
            .collect();
        out.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.entry.title.cmp(&b.entry.title))
        });
        out.truncate(5);
        out
    }
}

/// The words of a quotation as the note has them.
pub(super) fn quote_of(e: &FakeEntry) -> String {
    let original = e.original();
    e.detail
        .analysis
        .as_ref()
        .filter(|a| a.original_version == e.original_version())
        .and_then(|a| a.quote.as_ref())
        .map(|q| q.text.clone())
        .filter(|q| !q.is_empty() && original.contains(q.as_str()))
        .or_else(|| cb_text::quotation::read(&original).map(|q| original[q.words].trim().to_owned()).filter(|q| !q.is_empty()))
        .or_else(|| cb_text::quotation::marked(&original).map(|words| original[words].to_owned()))
        .unwrap_or_else(|| original.trim().to_owned())
}

/// The payload for an entry target. Quotes are the original verbatim (the analysed quote span when it is an exact
/// substring of the current original).
fn entry_payload(e: &FakeEntry, format: InsertFormat, style: CiteStyle) -> InsertPayload {
    let s = &e.detail.summary;
    let key = s.cite_key.clone();
    let original = e.original();
    let quote = quote_of(e);
    let attribution = attribution_line(e, style);
    let (text, cite_key, footnote) = match format {
        InsertFormat::BlockQuote => {
            let mut t: String = quote
                .lines()
                .map(|l| {
                    if l.is_empty() {
                        ">".to_owned()
                    } else {
                        format!("> {l}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            match &attribution {
                Some(a) => t.push_str(&format!("\n> - {a} [@{key}]")),
                None => t.push_str(&format!("\n> - [@{key}]")),
            }
            (t, Some(key), None)
        }
        InsertFormat::InlineQuote => (format!("\"{quote}\" [@{key}]"), Some(key), None),
        InsertFormat::CitationKey => (format!("[@{key}]"), Some(key), None),
        InsertFormat::Link => (format!("[{}](cb://entry/{})", s.title, s.id), None, None),
        InsertFormat::Footnote => {
            let what = attribution.unwrap_or_else(|| s.title.clone());
            let def = format!("[^1]: {what} [@{key}]");
            ("[^1]".to_owned(), Some(key), Some(def))
        }
        InsertFormat::OwnWords { force_original } => {
            // The refined text only when it is ok (never for verbatim kinds); otherwise the original.
            let version = e.original_version();
            let refined = (!force_original && !s.kind.is_verbatim())
                .then(|| {
                    let shown = match e.detail.headline {
                        HeadlinePref::Refinement(rid) => {
                            e.detail.refinements.iter().find(|r| r.id == rid)
                        }
                        HeadlinePref::Auto | HeadlinePref::Original => None,
                    };
                    shown
                        .filter(|r| r.status == RefinementStatus::Ok)
                        .or_else(|| {
                            e.detail.refinements.iter().rev().find(|r| {
                                r.original_version == version
                                    && r.status == RefinementStatus::Ok
                                    && r.kind != RefinementKind::Gloss
                            })
                        })
                        .map(|r| r.text.clone())
                })
                .flatten();
            (refined.unwrap_or(original), None, None)
        }
    };
    let mut warning = match s.attribution {
        Some(AttributionStatus::Misattributed) => {
            Some("Wikiquote lists this quotation as misattributed.".to_owned())
        }
        Some(AttributionStatus::Disputed) => {
            Some("Wikiquote lists this attribution as disputed.".to_owned())
        }
        Some(AttributionStatus::Conflict) => {
            Some("Sources disagree about who said this.".to_owned())
        }
        _ => None,
    };
    if warning.is_none() && matches!(format, InsertFormat::OwnWords { .. }) && s.kind.is_verbatim()
    {
        warning =
            Some("This is a quotation; as your own words it carries no attribution.".to_owned());
    }
    InsertPayload {
        target: InsertTarget::Entry(s.id),
        format,
        text,
        cite_key,
        footnote_definition: footnote,
        warning,
    }
}

/// "Seneca, *Moral Letters* 13" in the requested style; `None` without an author or a work.
fn attribution_line(e: &FakeEntry, style: CiteStyle) -> Option<String> {
    let author = e
        .detail
        .attribution
        .as_ref()
        .and_then(|a| a.found_author.clone())
        .or_else(|| e.detail.summary.author.clone())
        .filter(|a| !a.trim().is_empty());
    let work = e.work.as_deref().filter(|w| !w.trim().is_empty());
    let locator = e.locator.as_deref().filter(|l| !l.trim().is_empty());
    if author.is_none() && work.is_none() {
        return None;
    }
    let (sep, work_sep) = match style {
        CiteStyle::Mla => (". ", ", "),
        CiteStyle::Apa => (", ", ", "),
        CiteStyle::AuthorYear | CiteStyle::Chicago | CiteStyle::Pandoc => (", ", " "),
    };
    let mut line = author.unwrap_or_default();
    if let Some(w) = work {
        if !line.is_empty() {
            line.push_str(sep);
        }
        line.push_str(&format!("*{w}*"));
        if let Some(l) = locator {
            line.push_str(work_sep);
            line.push_str(l);
        }
    }
    Some(line)
}

/// Picks the headline: the refined text when the preference (or Auto with an ok rewrite) says so.
/// Who said it, in which work and where, as far as they are known.
pub(super) fn source_of(e: &FakeEntry) -> StatedSource {
    StatedSource { author: e.detail.summary.author.clone(), work: e.work.clone(), place: e.locator.clone() }
}

fn set_source(e: &mut FakeEntry, source: StatedSource) {
    let source = source.tidy();
    e.detail.user_source =
        cb_text::quotation::source_in_words(&source, &source_of(e), e.detail.user_source.as_deref());
    (e.detail.attribution, e.detail.summary.attribution) = (None, None);
    (e.detail.summary.author, e.work, e.locator) = (source.author, source.work, source.place);
}

pub(super) fn refresh_headline(e: &mut FakeEntry, refined_when_ok: bool) {
    let original = e.original();
    let version = e.original_version();
    let verbatim = e.detail.summary.kind.is_verbatim();
    let refined = match e.detail.headline {
        _ if verbatim => None,
        HeadlinePref::Original => None,
        HeadlinePref::Refinement(rid) => refinement_text(e, rid),
        HeadlinePref::Auto if refined_when_ok => e
            .detail
            .refinements
            .iter()
            .rev()
            .find(|r| {
                r.original_version == version
                    && r.status == RefinementStatus::Ok
                    && matches!(
                        r.kind,
                        RefinementKind::Rephrase(_) | RefinementKind::UserEdit
                    )
            })
            .map(|r| r.text.clone()),
        HeadlinePref::Auto => None,
    };
    let flagged = e
        .detail
        .refinements
        .iter()
        .rev()
        .find(|r| r.original_version == version)
        .is_some_and(|r| r.status == RefinementStatus::Flagged);
    let s = &mut e.detail.summary;
    s.showing_refinement = refined.is_some();
    s.display_text = refined.unwrap_or(original);
    s.flagged = flagged;
}

fn refinement_text(e: &FakeEntry, rid: RefinementId) -> Option<String> {
    e.detail
        .refinements
        .iter()
        .find(|r| r.id == rid)
        .map(|r| r.text.clone())
}

/// Recomputes the counters shown on cards from the entry's resources and placements.
pub(super) fn recount(e: &mut FakeEntry) {
    let count = |pred: &dyn Fn(&RankedResource) -> bool| {
        u32::try_from(e.detail.resources.iter().filter(|r| pred(r)).count()).unwrap_or(u32::MAX)
    };
    let resources = count(&|r: &RankedResource| r.state != SuggestionState::Dismissed);
    let saved = count(&|r: &RankedResource| r.state == SuggestionState::Saved);
    let mut docs: Vec<DocId> = e.detail.placements.iter().map(|p| p.doc).collect();
    docs.sort_unstable();
    docs.dedup();
    let s = &mut e.detail.summary;
    s.resources = resources;
    s.saved_resources = saved;
    s.placed_in_docs = u32::try_from(docs.len()).unwrap_or(u32::MAX);
}

fn sort_key(e: &FakeEntry, sort: EntrySort, terms: &[String]) -> Option<SortKey> {
    let s = &e.detail.summary;
    let text_key = |v: &str| {
        let v = v.trim();
        (!v.is_empty()).then(|| SortKey::Text(text::casefold(v)))
    };
    match sort {
        EntrySort::Created => Some(SortKey::Time(s.created_at)),
        EntrySort::Updated => Some(SortKey::Time(s.updated_at)),
        EntrySort::Relevance if terms.is_empty() => Some(SortKey::Time(s.created_at)),
        EntrySort::Relevance => {
            let hay = e.haystack();
            let hits: usize = terms.iter().map(|t| hay.matches(t.as_str()).count()).sum();
            Some(SortKey::Num(i64::try_from(hits).unwrap_or(i64::MAX)))
        }
        EntrySort::Title => text_key(&s.title),
        EntrySort::Kind => {
            let rank = EntryKind::ALL
                .iter()
                .position(|k| *k == s.kind)
                .unwrap_or(EntryKind::ALL.len());
            Some(SortKey::Num(i64::try_from(rank).unwrap_or(i64::MAX)))
        }
        EntrySort::Tags => s.tags.iter().filter_map(|t| text_key(&t.name)).min(),
        EntrySort::Author => s.author.as_deref().and_then(text_key),
        EntrySort::Sources => Some(SortKey::Num(s.resources.into())),
        EntrySort::Used => Some(SortKey::Num(s.placed_in_docs.into())),
        EntrySort::Status => Some(SortKey::Num(s.status.sort_rank().into())),
        // Never-seen entries count as the oldest.
        EntrySort::Stale => Some(SortKey::Time(s.last_seen_at.unwrap_or(Timestamp::MIN))),
    }
}

fn visible(v: Visibility, flag: bool) -> bool {
    match v {
        Visibility::Exclude => !flag,
        Visibility::Include => true,
        Visibility::Only => flag,
    }
}

/// Count-descending, then name.
fn ranked(counts: BTreeMap<String, (String, u32)>) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = counts.into_values().collect();
    out.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| text::casefold(&a.0).cmp(&text::casefold(&b.0)))
    });
    out
}

/// Kind decided at capture time (§1 F2): a leading quotation mark is a quote, a trailing '?' a question.
fn heuristic_kind(raw: &str) -> EntryKind {
    let t = raw.trim();
    if t.starts_with(['"', '“', '«', '>']) {
        EntryKind::Quote
    } else if t.ends_with('?') {
        EntryKind::Question
    } else {
        EntryKind::Thought
    }
}

fn normalize_text(s: &str) -> String {
    text::terms(s).join(" ")
}

fn to_usize(n: u32) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

fn results(limit: u32) -> usize {
    if limit == 0 {
        DEFAULT_RESULTS
    } else {
        to_usize(limit)
    }
}

/// Fraction of `terms` found in `hay` (already lowercased); `None` when not every term is present.
fn score(hay: &str, terms: &[String]) -> Option<f32> {
    let found = terms.iter().filter(|t| hay.contains(t.as_str())).count();
    (found == terms.len()).then(|| {
        let occurrences: usize = terms.iter().map(|t| hay.matches(t.as_str()).count()).sum();
        occurrences as f32
    })
}

/// Up to 160 characters around the first match, with the store's snippet markers around matched terms.
fn snippet(text_in: &str, terms: &[String]) -> String {
    let mut body: String = text_in.split_whitespace().collect::<Vec<_>>().join(" ");
    if body.chars().count() > 160 {
        body = body.chars().take(159).collect::<String>() + "…";
    }
    let folded = text::casefold(&body);
    if folded.len() != body.len() {
        return body;
    }
    let mut marks: Vec<(usize, usize)> = Vec::new();
    for t in terms {
        if let Some(at) = folded.find(t.as_str())
            && body.is_char_boundary(at)
            && body.is_char_boundary(at + t.len())
            && !marks.iter().any(|&(s, e)| at < e && s < at + t.len())
        {
            marks.push((at, at + t.len()));
        }
    }
    marks.sort_unstable();
    let mut out = String::with_capacity(body.len() + 4 * marks.len());
    let mut last = 0;
    for (s, e) in marks {
        out.push_str(&body[last..s]);
        out.push(SNIPPET_START);
        out.push_str(&body[s..e]);
        out.push(SNIPPET_END);
        last = e;
    }
    out.push_str(&body[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_marks_terms_on_char_boundaries() {
        let s = snippet(
            "We suffer more often in imagination",
            &["suffer".to_owned(), "imagination".to_owned()],
        );
        assert_eq!(
            s,
            "We \u{E000}suffer\u{E001} more often in \u{E000}imagination\u{E001}"
        );
        assert_eq!(
            snippet("İstanbul notes", &["notes".to_owned()]),
            "İstanbul notes",
            "length-changing casefold: no marks"
        );
    }

    #[test]
    fn heuristic_kinds() {
        assert_eq!(heuristic_kind("“To be is to do.”"), EntryKind::Quote);
        assert_eq!(heuristic_kind("Why write?"), EntryKind::Question);
        assert_eq!(heuristic_kind("Writing is thinking."), EntryKind::Thought);
    }
}
