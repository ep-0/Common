//! The conformance cases (DESIGN §4.16). Each creates its own entries, documents and dialogues, marked with a token
//! unique to the run, and restores any setting it changes, so the suite can run against a core that already holds
//! data (FakeCore's sample script, or the real core in its test harness).

use std::path::{Path, PathBuf};
use std::time::Duration;

use cb_types::{
    Challenge, CiteStyle, CiteTargetView, CollectionKind, CollectionRef, CoreEvent, DeleteMode,
    DialogueEvent, DialogueMode, DocId, EntryKind, EntryPatch, EntrySort, EntrySummary, FolderContents,
    InsertFormat, InsertTarget, InsightCandidate, InsightKind, JobId, LibraryNodeView,
    PlacementFilter, Provenance, QuestionId, RecoveryChoice, RefineStyle, SaveReason, SecretsPatch,
    SecretsStatus, Seed, SettingsEdit, SettingsOp, Shelf, SortDir, Stage, StageSet, StageState,
    StartDialogue, Timestamp, TrashRef, TurnOptions, TurnStatus, Visibility,
};
use serde_json::json;

use super::support::{
    BODY_LIMIT, CALL_LIMIT, Ctx, WORK_LIMIT, ensure, fails, ok, sleep,
    update_settings_from_threads, within,
};

/// True for a stored citation key: `[a-z][a-z0-9-]*`, at most 40 characters.
fn valid_key(k: &str) -> bool {
    k.len() <= 40
        && k.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && k.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_terminal(s: &StageState) -> bool {
    matches!(
        s,
        StageState::Done
            | StageState::Skipped(_)
            | StageState::Degraded(_)
            | StageState::Failed { .. }
    )
}

/// Every path in the tree.
fn tree_paths(nodes: &[LibraryNodeView], out: &mut Vec<PathBuf>) {
    for n in nodes {
        out.push(n.path.clone());
        tree_paths(&n.children, out);
    }
}

async fn doc_moved(cx: &Ctx, doc: DocId, to: &Path, trashed: bool) -> Result<(), String> {
    cx.wait_event("DocMoved", WORK_LIMIT, |e| {
        matches!(e, CoreEvent::DocMoved { doc: d, to: t, trashed: tr, .. } if *d == doc && t == to && *tr == trashed)
    })
    .await
    .map(|_| ())
}

async fn reopen_keeps(cx: &Ctx, path: &Path, doc: DocId) -> Result<(), String> {
    let opened = ok("open_doc", cx.api.open_doc(path.to_path_buf())).await?;
    ensure!(
        opened.meta.id == doc,
        "{} reopened with DocId {} instead of {doc}",
        path.display(),
        opened.meta.id
    );
    Ok(())
}

// ---- entries and citation keys ----

pub(super) async fn capture_idempotent_by_id(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let c = Ctx::new_capture(format!("A thought kept once {tok}"));
    let first = cx.capture(&c).await?;
    ensure!(
        first.id == c.id,
        "capture answered id {} for capture id {}",
        first.id,
        c.id
    );
    let second = ok("second capture", cx.api.capture(c.clone())).await?;
    ensure!(second.id == c.id, "the retry answered id {}", second.id);
    ensure!(
        second.cite_key == first.cite_key,
        "the retry changed the cite key"
    );
    let page = cx.find(&tok, |_| {}).await?;
    ensure!(
        page.total == 1 && page.items.len() == 1,
        "two captures with one id gave {} entries",
        page.total
    );
    Ok(())
}

pub(super) async fn cite_key_stable(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let mut c = Ctx::new_capture(format!(
        "We suffer more often in imagination than in reality {tok}"
    ));
    c.kind_hint = Some((EntryKind::Quote, Provenance::User));
    c.author = Some("Seneca".to_owned());
    c.work = Some("Moral Letters".to_owned());
    c.locator = Some("Letter 13".to_owned());
    let s = cx.capture(&c).await?;
    let key = s.cite_key.clone();
    ensure!(
        valid_key(&key),
        "cite key {key:?} at creation is not [a-z][a-z0-9-]*"
    );

    let patched = ok(
        "patch_entry",
        cx.api.patch_entry(
            s.id,
            EntryPatch {
                title: Some(format!("Retitled {tok}")),
                ..EntryPatch::default()
            },
        ),
    )
    .await?;
    ensure!(
        patched.cite_key == key,
        "patch_entry(title) changed the key {key} to {}",
        patched.cite_key
    );

    ok(
        "edit_original",
        cx.api.edit_original(
            s.id,
            format!("We suffer more in imagination than in reality {tok}"),
        ),
    )
    .await?;
    ok("enrich", cx.api.enrich(s.id, StageSet::ANALYZE, true)).await?;
    let detail = cx
        .poll("re-analysis to finish", WORK_LIMIT, || async {
            let d = ok("entry_detail", cx.api.entry_detail(s.id)).await?;
            Ok(d.filter(|d| {
                d.stages
                    .iter()
                    .any(|v| v.stage == Stage::Analyze && is_terminal(&v.state))
            }))
        })
        .await?;
    ensure!(
        detail.summary.cite_key == key,
        "re-analysis changed the key {key} to {}",
        detail.summary.cite_key
    );

    match ok("resolve_cite_key", cx.api.resolve_cite_key(key.clone())).await? {
        Some(CiteTargetView::Entry(e)) if e.id == s.id => {}
        other => return Err(format!("resolve_cite_key({key}) gave {other:?}")),
    }
    let unknown = ok(
        "resolve_cite_key",
        cx.api.resolve_cite_key(format!("no-such-key-{tok}")),
    )
    .await?;
    ensure!(unknown.is_none(), "an unknown key resolved to {unknown:?}");

    let mut twin = c.clone();
    twin.id = cb_types::EntryId::new();
    twin.text = format!("We suffer more often in imagination than in reality {tok} again");
    let other = cx.capture(&twin).await?;
    ensure!(
        valid_key(&other.cite_key),
        "second key {:?} is malformed",
        other.cite_key
    );
    ensure!(
        !other.cite_key.eq_ignore_ascii_case(&key),
        "two entries share the key {key} (keys are one case-insensitive namespace)"
    );
    match ok(
        "resolve_cite_key",
        cx.api.resolve_cite_key(other.cite_key.clone()),
    )
    .await?
    {
        Some(CiteTargetView::Entry(e)) if e.id == other.id => Ok(()),
        x => Err(format!("resolve_cite_key({}) gave {x:?}", other.cite_key)),
    }
}

pub(super) async fn format_insert_every_format(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let quote = format!("Nowhere is the man who is everywhere {tok}.");
    let mut c = Ctx::new_capture(quote.clone());
    c.kind_hint = Some((EntryKind::Quote, Provenance::User));
    c.author = Some("Seneca".to_owned());
    c.work = Some("Moral Letters".to_owned());
    c.locator = Some("Letter 2".to_owned());
    let s = cx.capture(&c).await?;
    let key = s.cite_key.clone();
    let cited = format!("[@{key}]");
    let doc = cx.new_doc(None, &format!("Inserts {tok}")).await?.meta.id;
    let target = InsertTarget::Entry(s.id);
    for format in InsertFormat::ALL {
        let p = ok(
            "format_insert",
            cx.api.format_insert(target, format, CiteStyle::AuthorYear),
        )
        .await?;
        ensure!(
            p.target == target && p.format == format,
            "{format:?}: the payload names another target or format"
        );
        if let Some(k) = &p.cite_key {
            ensure!(
                *k == key,
                "{format:?} used the key {k}, not the stored {key}"
            );
        }
        match format {
            InsertFormat::BlockQuote => ensure!(
                p.text.lines().all(|l| l.starts_with('>'))
                    && p.text.contains(&quote)
                    && p.text.contains(&cited),
                "BlockQuote is not a verbatim block quote citing {cited}: {:?}",
                p.text
            ),
            InsertFormat::InlineQuote => ensure!(
                p.text.contains(&quote) && p.text.contains(&cited),
                "InlineQuote is not a verbatim quote citing {cited}: {:?}",
                p.text
            ),
            InsertFormat::CitationKey => ensure!(
                p.text == cited && p.cite_key.as_deref() == Some(key.as_str()),
                "CitationKey gave {:?} (key {:?})",
                p.text,
                p.cite_key
            ),
            InsertFormat::Link => ensure!(
                p.text.contains(&s.id.to_string()),
                "Link does not point at the entry: {:?}",
                p.text
            ),
            InsertFormat::Footnote => ensure!(
                p.text.contains("[^")
                    && p.footnote_definition
                        .as_deref()
                        .is_some_and(|d| d.contains("[^")),
                "Footnote gave {:?} / {:?}",
                p.text,
                p.footnote_definition
            ),
            InsertFormat::OwnWords { .. } => {
                ensure!(
                    p.text.trim() == quote,
                    "OwnWords of a quotation must be the original verbatim: {:?}",
                    p.text
                );
            }
        }
        ok("record_insertion", cx.api.record_insertion(doc, p)).await?;
        let d = ok("entry_detail", cx.api.entry_detail(s.id))
            .await?
            .ok_or("the entry vanished")?;
        ensure!(
            d.placements
                .iter()
                .any(|pl| pl.doc == doc && pl.kind == format.kind()),
            "{format:?} did not record a {:?} placement",
            format.kind()
        );
    }
    for style in [
        CiteStyle::AuthorYear,
        CiteStyle::Chicago,
        CiteStyle::Apa,
        CiteStyle::Mla,
        CiteStyle::Pandoc,
    ] {
        let p = ok(
            "format_insert",
            cx.api
                .format_insert(target, InsertFormat::BlockQuote, style),
        )
        .await?;
        ensure!(
            p.text.contains(&quote),
            "{style:?} block quote is not verbatim: {:?}",
            p.text
        );
    }
    let thought = cx
        .capture(&Ctx::new_capture(format!(
            "i don't really know why {tok} matters"
        )))
        .await?;
    let own = ok(
        "format_insert",
        cx.api.format_insert(
            InsertTarget::Entry(thought.id),
            InsertFormat::OwnWords {
                force_original: true,
            },
            CiteStyle::AuthorYear,
        ),
    )
    .await?;
    ensure!(
        own.text.trim() == format!("i don't really know why {tok} matters"),
        "force_original gave {:?}",
        own.text
    );
    Ok(())
}

/// §0.3: a private entry sends nothing. Enriching its sources logs no query and fetches no source.
pub(super) async fn private_entries_send_nothing(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let mut c = Ctx::new_capture(format!(
        "A private worry about stoicism and attention {tok}"
    ));
    c.private = true;
    let s = cx.capture(&c).await?;
    ensure!(s.private, "the capture is not private");
    ok("enrich", cx.api.enrich(s.id, StageSet::SOURCES, true)).await?;
    let detail = cx
        .poll("the source stages to finish", WORK_LIMIT, || async {
            let d = ok("entry_detail", cx.api.entry_detail(s.id)).await?;
            Ok(d.filter(|d| {
                let sources: Vec<_> = d
                    .stages
                    .iter()
                    .filter(|v| StageSet::SOURCES.contains(v.stage))
                    .collect();
                sources.iter().any(|v| v.stage == Stage::Retrieve)
                    && sources.iter().all(|v| is_terminal(&v.state))
            }))
        })
        .await?;
    ensure!(
        detail.sent_to_internet.is_empty(),
        "a private entry sent {} queries: {:?}",
        detail.sent_to_internet.len(),
        detail
            .sent_to_internet
            .iter()
            .map(|q| (q.source, q.query.clone()))
            .collect::<Vec<_>>()
    );
    ensure!(
        detail.resources.is_empty(),
        "a private entry got {} sources",
        detail.resources.len()
    );
    Ok(())
}

pub(super) async fn resource_cite_key_assigned_once(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let s = cx
        .capture(&Ctx::new_capture(format!(
            "Stoicism and the training of attention {tok}"
        )))
        .await?;
    ok("enrich", cx.api.enrich(s.id, StageSet::SOURCES, true)).await?;
    let detail = cx
        .poll("sources to arrive", WORK_LIMIT, || async {
            let d = ok("entry_detail", cx.api.entry_detail(s.id)).await?;
            Ok(d.filter(|d| !d.resources.is_empty()))
        })
        .await?;
    let res = detail
        .resources
        .first()
        .map(|r| r.resource.clone())
        .ok_or("no source")?;
    let target = InsertTarget::Resource {
        entry: s.id,
        resource: res.id,
    };
    for format in InsertFormat::ALL
        .into_iter()
        .filter(|f| !f.allowed_for_resource())
    {
        fails(
            "format_insert(resource)",
            cx.api.format_insert(target, format, CiteStyle::AuthorYear),
        )
        .await?;
    }
    let first = ok(
        "format_insert",
        cx.api
            .format_insert(target, InsertFormat::CitationKey, CiteStyle::AuthorYear),
    )
    .await?;
    let key = first
        .cite_key
        .clone()
        .ok_or("CitationKey of a source gave no key")?;
    ensure!(valid_key(&key), "source key {key:?} is malformed");
    ensure!(
        first.text == format!("[@{key}]"),
        "CitationKey gave {:?}",
        first.text
    );
    ensure!(key != s.cite_key, "the source got its entry's key {key}");
    for format in [InsertFormat::Footnote, InsertFormat::CitationKey] {
        let again = ok(
            "format_insert",
            cx.api.format_insert(target, format, CiteStyle::Chicago),
        )
        .await?;
        ensure!(
            again.cite_key.as_deref() == Some(key.as_str()),
            "{format:?} gave key {:?}, not {key}",
            again.cite_key
        );
    }
    match ok("resolve_cite_key", cx.api.resolve_cite_key(key.clone())).await? {
        Some(CiteTargetView::Resource { resource, entry })
            if resource.id == res.id && entry == s.id =>
        {
            Ok(())
        }
        other => Err(format!("resolve_cite_key({key}) gave {other:?}")),
    }
}

// ---- the Book query ----

#[derive(Debug, PartialEq, PartialOrd)]
enum SortVal {
    Time(Timestamp),
    Text(String),
    Num(i64),
}

fn sort_val(sort: EntrySort, s: &EntrySummary) -> Option<SortVal> {
    let text = |v: &str| {
        let v = v.trim();
        (!v.is_empty()).then(|| SortVal::Text(v.to_lowercase()))
    };
    match sort {
        EntrySort::Created | EntrySort::Relevance => Some(SortVal::Time(s.created_at)),
        EntrySort::Updated => Some(SortVal::Time(s.updated_at)),
        EntrySort::Title => text(&s.title),
        EntrySort::Kind => EntryKind::ALL
            .iter()
            .position(|k| *k == s.kind)
            .map(|p| SortVal::Num(i64::try_from(p).unwrap_or(i64::MAX))),
        EntrySort::Tags => s.tags.iter().filter_map(|t| text(&t.name)).fold(
            None,
            |m: Option<SortVal>, v| match m {
                Some(m) if m <= v => Some(m),
                _ => Some(v),
            },
        ),
        EntrySort::Author => s.author.as_deref().and_then(text),
        EntrySort::Sources => Some(SortVal::Num(s.resources.into())),
        EntrySort::Used => Some(SortVal::Num(s.placed_in_docs.into())),
        EntrySort::Status => Some(SortVal::Num(s.status.sort_rank().into())),
        EntrySort::Stale => Some(SortVal::Time(s.last_seen_at.unwrap_or(Timestamp::MIN))),
    }
}

/// Neighbours are in order for `dir`, and empty values come last in both directions.
fn check_order(sort: EntrySort, dir: SortDir, items: &[EntrySummary]) -> Result<(), String> {
    for pair in items.windows(2) {
        let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        match (sort_val(sort, a), sort_val(sort, b)) {
            (None, Some(_)) => {
                return Err(format!(
                    "{sort:?} {dir:?}: an empty value sorted before {:?}",
                    b.title
                ));
            }
            (Some(x), Some(y)) => {
                let ordered = match dir {
                    SortDir::Asc => x <= y,
                    SortDir::Desc => x >= y,
                };
                ensure!(
                    ordered,
                    "{sort:?} {dir:?}: {:?} ({x:?}) came before {:?} ({y:?})",
                    a.title,
                    b.title
                );
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) async fn query_sort_every_variant(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let specs: [(EntryKind, &str, &[&str], Option<&str>); 4] = [
        (EntryKind::Thought, "Alpha", &["s-b"], None),
        (EntryKind::Quote, "Bravo", &["s-c", "s-a"], Some("Zeno")),
        (EntryKind::Question, "Charlie", &[], Some("Aristotle")),
        (EntryKind::Observation, "Delta", &["s-d"], None),
    ];
    let coll = ok(
        "create_collection",
        cx.api
            .create_collection(format!("Sorting {tok}"), CollectionKind::Manual),
    )
    .await?;
    let mut ids = Vec::new();
    for (kind, word, tags, author) in specs {
        let mut c = Ctx::new_capture(format!("{word} {tok}"));
        c.kind_hint = Some((kind, Provenance::User));
        c.tags = tags.iter().map(|t| (*t).to_owned()).collect();
        c.author = author.map(str::to_owned);
        let s = cx.capture(&c).await?;
        ok("add_to_collection", cx.api.add_to_collection(coll.id, s.id)).await?;
        ids.push(s.id);
        sleep(Duration::from_millis(3)).await;
    }
    // Give one entry a placement (Used) and one a last-seen time (Stale).
    let doc = cx.new_doc(None, &format!("Sorting {tok}")).await?.meta.id;
    if let Some(first) = ids.first() {
        let p = ok(
            "format_insert",
            cx.api.format_insert(
                InsertTarget::Entry(*first),
                InsertFormat::Link,
                CiteStyle::AuthorYear,
            ),
        )
        .await?;
        ok("record_insertion", cx.api.record_insertion(doc, p)).await?;
    }
    if let Some(second) = ids.get(1) {
        cx.api.mark_seen(*second);
    }
    for sort in EntrySort::ALL {
        for dir in [SortDir::Asc, SortDir::Desc] {
            let page = cx
                .find(&tok, |q| {
                    q.sort = sort;
                    q.dir = dir;
                })
                .await?;
            ensure!(
                page.items.len() == 4,
                "{sort:?} {dir:?} returned {} of the 4 entries",
                page.items.len()
            );
            if sort != EntrySort::Relevance {
                check_order(sort, dir, &page.items)?;
            }
            // Relevance without text falls back to Created.
            let q = cb_types::EntryQuery {
                collection: Some(CollectionRef::Id(coll.id)),
                sort,
                dir,
                limit: 100,
                ..cb_types::EntryQuery::default()
            };
            let by_coll = ok("query_entries", cx.api.query_entries(q)).await?;
            ensure!(
                by_coll.items.len() == 4,
                "{sort:?} {dir:?} by collection returned {} entries",
                by_coll.items.len()
            );
            check_order(sort, dir, &by_coll.items)?;
        }
    }
    let page = cx.find(&tok, |q| q.limit = 2).await?;
    ensure!(
        page.items.len() == 2 && page.total == 4,
        "limit 2 gave {} items, total {}",
        page.items.len(),
        page.total
    );
    let rest = cx
        .find(&tok, |q| {
            q.limit = 2;
            q.offset = 2;
        })
        .await?;
    ensure!(
        rest.items.len() == 2 && rest.offset == 2,
        "offset 2 gave {} items",
        rest.items.len()
    );
    ensure!(
        page.items
            .iter()
            .all(|a| rest.items.iter().all(|b| a.id != b.id)),
        "pages overlap"
    );
    Ok(())
}

pub(super) async fn trashed_visibility(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let s = cx
        .capture(&Ctx::new_capture(format!("Soon in the trash {tok}")))
        .await?;
    let keep = cx
        .capture(&Ctx::new_capture(format!("Stays put {tok}")))
        .await?;
    ok(
        "delete_entry",
        cx.api.delete_entry(s.id, DeleteMode::SoftDelete),
    )
    .await?;
    let ids = |p: &cb_types::Page<EntrySummary>| p.items.iter().map(|e| e.id).collect::<Vec<_>>();
    let default = cx.find(&tok, |_| {}).await?;
    ensure!(
        ids(&default) == vec![keep.id],
        "default query shows trashed entries: {:?}",
        ids(&default)
    );
    let only = cx.find(&tok, |q| q.trashed = Visibility::Only).await?;
    ensure!(
        ids(&only) == vec![s.id],
        "is:trashed listed {:?}",
        ids(&only)
    );
    let all = cx.find(&tok, |q| q.trashed = Visibility::Include).await?;
    ensure!(
        all.items.len() == 2,
        "Include listed {} entries",
        all.items.len()
    );
    ok(
        "delete_entry(Restore)",
        cx.api.delete_entry(s.id, DeleteMode::Restore),
    )
    .await?;
    let restored = cx.find(&tok, |_| {}).await?;
    ensure!(
        restored.items.len() == 2,
        "restore left {} visible",
        restored.items.len()
    );

    ok(
        "delete_entry(Archive)",
        cx.api.delete_entry(s.id, DeleteMode::Archive),
    )
    .await?;
    let default = cx.find(&tok, |_| {}).await?;
    ensure!(
        ids(&default) == vec![keep.id],
        "default query shows archived entries"
    );
    let archived = cx.find(&tok, |q| q.archived = Visibility::Only).await?;
    ensure!(
        ids(&archived) == vec![s.id],
        "archived Only listed {:?}",
        ids(&archived)
    );
    Ok(())
}

pub(super) async fn inbox_reviewed(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let s = cx
        .capture(&Ctx::new_capture(format!("Unreviewed {tok}")))
        .await?;
    ensure!(s.in_inbox, "a new capture is not in the Inbox");
    let inbox = cx.find(&tok, |q| q.inbox = true).await?;
    ensure!(
        inbox.items.iter().any(|e| e.id == s.id),
        "is:inbox misses a new capture"
    );
    let reviewed = ok(
        "patch_entry",
        cx.api.patch_entry(
            s.id,
            EntryPatch {
                reviewed: Some(true),
                ..EntryPatch::default()
            },
        ),
    )
    .await?;
    ensure!(
        !reviewed.in_inbox,
        "reviewed: true left the entry in the Inbox"
    );
    let inbox = cx.find(&tok, |q| q.inbox = true).await?;
    ensure!(
        inbox.items.is_empty(),
        "is:inbox still lists a reviewed entry"
    );
    let back = ok(
        "patch_entry",
        cx.api.patch_entry(
            s.id,
            EntryPatch {
                reviewed: Some(false),
                ..EntryPatch::default()
            },
        ),
    )
    .await?;
    ensure!(
        back.in_inbox,
        "reviewed: false did not return the entry to the Inbox"
    );
    let tagged = ok(
        "patch_entry",
        cx.api.patch_entry(
            s.id,
            EntryPatch {
                tags_add: vec![format!("t{tok}")],
                ..EntryPatch::default()
            },
        ),
    )
    .await?;
    ensure!(
        !tagged.in_inbox,
        "tagging an entry is a review but left it in the Inbox"
    );
    Ok(())
}

pub(super) async fn has_links_filter(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let seed = cx
        .capture(&Ctx::new_capture(format!("Attention is a habit {tok}")))
        .await?;
    let lone = cx
        .capture(&Ctx::new_capture(format!("Unlinked {tok}")))
        .await?;
    let view = ok(
        "start_dialogue",
        cx.api.start_dialogue(StartDialogue {
            mode: DialogueMode::Socratic,
            seed: Seed::Entry(seed.id),
            title: Some(format!("Links {tok}")),
            first_message: None,
            challenge: Challenge::Gentle,
            use_book: false,
            depth: None,
        }),
    )
    .await?;
    ok("stop_turn", cx.api.stop_turn(view.id)).await?;
    cx.wait_idle(view.id).await?;
    let pick = InsightCandidate {
        statement: format!("Attention is shaped like a habit {tok}."),
        kind: InsightKind::Claim,
        turns: Vec::new(),
        user_words: Some(format!("attention {tok} is a habit, not a budget")),
    };
    let saved = ok("save_insights", cx.api.save_insights(view.id, vec![pick])).await?;
    let insight = *saved.first().ok_or("save_insights saved nothing")?;
    let linked = cx.find(&tok, |q| q.has_links = Some(true)).await?;
    let linked_ids: Vec<_> = linked.items.iter().map(|e| e.id).collect();
    ensure!(
        linked_ids.contains(&insight)
            && linked_ids.contains(&seed.id)
            && !linked_ids.contains(&lone.id),
        "has_links: true listed {linked_ids:?} (insight {insight}, seed {}, lone {})",
        seed.id,
        lone.id
    );
    let unlinked = cx.find(&tok, |q| q.has_links = Some(false)).await?;
    ensure!(
        unlinked.items.iter().map(|e| e.id).collect::<Vec<_>>() == vec![lone.id],
        "has_links: false listed {:?}",
        unlinked.items.iter().map(|e| &e.title).collect::<Vec<_>>()
    );
    ok(
        "dialogue_control",
        cx.api
            .dialogue_control(view.id, cb_types::DialogueControl::Archive(true)),
    )
    .await?;
    Ok(())
}

// ---- collections, folios and insertions ----

pub(super) async fn collections_round_trip(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let name = format!("Round trip {tok}");
    let c = ok(
        "create_collection",
        cx.api
            .create_collection(name.clone(), CollectionKind::Manual),
    )
    .await?;
    ensure!(
        c.name == name && c.kind == CollectionKind::Manual && c.count == 0,
        "created {c:?}"
    );
    fails(
        "create_collection(same name)",
        cx.api
            .create_collection(name.to_uppercase(), CollectionKind::Manual),
    )
    .await?;
    fails(
        "create_collection(empty name)",
        cx.api
            .create_collection("  ".to_owned(), CollectionKind::Manual),
    )
    .await?;
    let mut ids = Vec::new();
    for word in ["one", "two", "three"] {
        let s = cx
            .capture(&Ctx::new_capture(format!("Member {word} {tok}")))
            .await?;
        ok("add_to_collection", cx.api.add_to_collection(c.id, s.id)).await?;
        ids.push(s.id);
    }
    let outsider = cx
        .capture(&Ctx::new_capture(format!("Outsider {tok}")))
        .await?;
    let (Some(&a), Some(&b), Some(&last)) = (ids.first(), ids.get(1), ids.get(2)) else {
        return Err("captures missing".to_owned());
    };
    // The resulting order ([last, b, a]) cannot be read back through CoreApi (CollectionView has no members and
    // EntrySort no collection order), so only acceptance and refusal of reorders are checked here.
    ok(
        "reorder_collection(first)",
        cx.api.reorder_collection(c.id, last, None),
    )
    .await?;
    ok(
        "reorder_collection(after)",
        cx.api.reorder_collection(c.id, a, Some(b)),
    )
    .await?;
    fails(
        "reorder_collection(non-member)",
        cx.api.reorder_collection(c.id, outsider.id, None),
    )
    .await?;
    fails(
        "reorder_collection(after non-member)",
        cx.api.reorder_collection(c.id, a, Some(outsider.id)),
    )
    .await?;
    let count = |list: &[cb_types::CollectionView]| {
        list.iter()
            .find(|x| x.id == c.id)
            .map(|x| (x.count, x.name.clone()))
    };
    let list = ok("collections", cx.api.collections()).await?;
    ensure!(
        count(&list) == Some((3, name.clone())),
        "collections() shows {:?}",
        count(&list)
    );
    let members = cx
        .find(&tok, |q| q.collection = Some(CollectionRef::Id(c.id)))
        .await?;
    ensure!(
        members.items.len() == 3,
        "in:collection listed {} entries",
        members.items.len()
    );

    let renamed = format!("Renamed {tok}");
    ok(
        "rename_collection",
        cx.api.rename_collection(c.id, renamed.clone()),
    )
    .await?;
    ok(
        "remove_from_collection",
        cx.api.remove_from_collection(c.id, b),
    )
    .await?;
    let list = ok("collections", cx.api.collections()).await?;
    ensure!(
        count(&list) == Some((2, renamed.clone())),
        "after rename and remove: {:?}",
        count(&list)
    );
    let by_name = cx
        .find(&tok, |q| {
            q.collection = Some(CollectionRef::Name(renamed.clone()))
        })
        .await?;
    ensure!(
        by_name.items.len() == 2,
        "in:<name> listed {} entries",
        by_name.items.len()
    );
    ok("remove_collection", cx.api.remove_collection(c.id)).await?;
    let list = ok("collections", cx.api.collections()).await?;
    ensure!(
        count(&list).is_none(),
        "the collection is still listed after remove"
    );
    Ok(())
}

pub(super) async fn folio_by_name(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let doc = cx.new_doc(None, &format!("Folio doc {tok}")).await?.meta.id;
    let name = format!("Folio {tok}");
    let folio = ok(
        "create_collection",
        cx.api
            .create_collection(name.clone(), CollectionKind::Folio { doc }),
    )
    .await?;
    let s = cx
        .capture(&Ctx::new_capture(format!("Belongs in the folio {tok}")))
        .await?;
    let other = cx
        .capture(&Ctx::new_capture(format!("Not in the folio {tok}")))
        .await?;
    ok(
        "add_to_collection",
        cx.api.add_to_collection(folio.id, s.id),
    )
    .await?;
    let by_name = cx
        .find(&tok, |q| {
            q.collection = Some(CollectionRef::Name(name.clone()))
        })
        .await?;
    let ids: Vec<_> = by_name.items.iter().map(|e| e.id).collect();
    ensure!(
        ids == vec![s.id],
        "in:{name} listed {ids:?}, not only {}",
        s.id
    );
    let lower = cx
        .find(&tok, |q| {
            q.collection = Some(CollectionRef::Name(name.to_lowercase()))
        })
        .await?;
    ensure!(lower.items.len() == 1, "in:<name> is case-sensitive");
    let unknown = cx
        .find(&tok, |q| {
            q.collection = Some(CollectionRef::Name(format!("No such folio {tok}")))
        })
        .await?;
    ensure!(
        unknown.items.is_empty(),
        "an unknown folio name matched {} entries",
        unknown.items.len()
    );
    ensure!(
        other.in_inbox,
        "precondition: a new capture is in the Inbox"
    );
    let after = ok("entry_detail", cx.api.entry_detail(s.id))
        .await?
        .ok_or("entry vanished")?;
    ensure!(
        !after.summary.in_inbox,
        "adding to a folio did not take the entry out of the Inbox"
    );
    Ok(())
}

pub(super) async fn record_insertion_houses(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let opened = cx.new_doc(None, &format!("Housing {tok}")).await?;
    let doc = opened.meta.id;
    let s = cx
        .capture(&Ctx::new_capture(format!("Homeless until inserted {tok}")))
        .await?;
    let stay = cx
        .capture(&Ctx::new_capture(format!("Still homeless {tok}")))
        .await?;
    ensure!(
        s.in_inbox && s.placed_in_docs == 0,
        "precondition: a new capture is homeless and in the Inbox"
    );
    let p = ok(
        "format_insert",
        cx.api.format_insert(
            InsertTarget::Entry(s.id),
            InsertFormat::BlockQuote,
            CiteStyle::AuthorYear,
        ),
    )
    .await?;
    ok("record_insertion", cx.api.record_insertion(doc, p)).await?;
    let d = ok("entry_detail", cx.api.entry_detail(s.id))
        .await?
        .ok_or("entry vanished")?;
    ensure!(
        d.placements.iter().any(|pl| pl.doc == doc),
        "no placement in the document"
    );
    ensure!(
        d.summary.placed_in_docs >= 1,
        "placed_in_docs is {}",
        d.summary.placed_in_docs
    );
    ensure!(
        !d.summary.in_inbox,
        "record_insertion left the entry in the Inbox"
    );
    let placed = cx
        .find(&tok, |q| q.placement = PlacementFilter::Placed)
        .await?;
    ensure!(
        placed.items.iter().map(|e| e.id).collect::<Vec<_>>() == vec![s.id],
        "Placed filter listed {}",
        placed.items.len()
    );
    let homeless = cx
        .find(&tok, |q| q.placement = PlacementFilter::Homeless)
        .await?;
    ensure!(
        homeless.items.iter().map(|e| e.id).collect::<Vec<_>>() == vec![stay.id],
        "Homeless filter is wrong"
    );
    // Being used is not being set aside: that is up to the person.
    let folio = ok("folio", cx.api.folio(doc)).await?;
    ensure!(folio.notes.is_empty(), "record_insertion set the entry aside");
    Ok(())
}

pub(super) async fn merge_keeps_alias(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let keeper = cx
        .capture(&Ctx::new_capture(format!("The same thought twice {tok}")))
        .await?;
    let absorbed = cx
        .capture(&Ctx::new_capture(format!("The same thought twice {tok}")))
        .await?;
    ensure!(
        keeper.cite_key != absorbed.cite_key,
        "two entries share the key {}",
        keeper.cite_key
    );
    ok(
        "resolve_duplicate(merge)",
        cx.api.resolve_duplicate(keeper.id, absorbed.id, true),
    )
    .await?;
    for key in [&absorbed.cite_key, &keeper.cite_key] {
        match ok("resolve_cite_key", cx.api.resolve_cite_key(key.clone())).await? {
            Some(CiteTargetView::Entry(e)) if e.id == keeper.id => {
                ensure!(
                    e.cite_key == keeper.cite_key,
                    "the keeper's key changed to {}",
                    e.cite_key
                );
            }
            other => return Err(format!("after the merge {key} resolved to {other:?}")),
        }
    }
    let visible = cx.find(&tok, |_| {}).await?;
    ensure!(
        visible.items.iter().map(|e| e.id).collect::<Vec<_>>() == vec![keeper.id],
        "after the merge {} entries are visible",
        visible.items.len()
    );
    let a = cx
        .capture(&Ctx::new_capture(format!("Linked twin {tok}")))
        .await?;
    let b = cx
        .capture(&Ctx::new_capture(format!("Linked twin {tok} again")))
        .await?;
    ok(
        "resolve_duplicate(link)",
        cx.api.resolve_duplicate(a.id, b.id, false),
    )
    .await?;
    let both = cx.find(&format!("twin {tok}"), |_| {}).await?;
    ensure!(both.items.len() == 2, "linking duplicates hid one of them");
    Ok(())
}

// ---- documents and the library ----

pub(super) async fn library_rename_move_trash_keep_docid(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let root = cx.library_dir().await?;
    let folder = ok(
        "create_folder",
        cx.api
            .create_folder(root.clone(), format!("Conformance {tok}")),
    )
    .await?;
    let opened = cx
        .new_doc(Some(folder.clone()), &format!("Doc {tok}"))
        .await?;
    let doc = opened.meta.id;
    let p0 = opened.meta.path.clone();

    let p1 = ok(
        "rename_path",
        cx.api.rename_path(p0.clone(), format!("Renamed {tok}")),
    )
    .await?;
    ensure!(
        p1 != p0 && p1.parent() == p0.parent(),
        "rename_path moved {} to {}",
        p0.display(),
        p1.display()
    );
    ensure!(
        p1.extension() == p0.extension(),
        "rename_path dropped the extension: {}",
        p1.display()
    );
    doc_moved(cx, doc, &p1, false).await?;
    reopen_keeps(cx, &p1, doc).await?;

    let sub = ok(
        "create_folder",
        cx.api.create_folder(folder.clone(), "Sub".to_owned()),
    )
    .await?;
    let p2 = ok("move_path", cx.api.move_path(p1.clone(), sub.clone())).await?;
    ensure!(
        p2.parent() == Some(sub.as_path()),
        "move_path put the file at {}",
        p2.display()
    );
    doc_moved(cx, doc, &p2, false).await?;
    reopen_keeps(cx, &p2, doc).await?;
    fails(
        "move_path(into itself)",
        cx.api.move_path(folder.clone(), sub.clone()),
    )
    .await?;

    let folder2 = ok(
        "rename_path(folder)",
        cx.api
            .rename_path(folder.clone(), format!("Conformance renamed {tok}")),
    )
    .await?;
    let p3 = folder2
        .join("Sub")
        .join(p2.file_name().ok_or("no file name")?);
    doc_moved(cx, doc, &p3, false).await?;
    reopen_keeps(cx, &p3, doc).await?;

    let p4 = ok("trash_path", cx.api.trash_path(p3.clone())).await?;
    ensure!(p4 != p3, "trash_path left the file in place");
    doc_moved(cx, doc, &p4, true).await?;
    let mut paths = Vec::new();
    tree_paths(
        &ok("library_tree", cx.api.library_tree()).await?,
        &mut paths,
    );
    ensure!(
        !paths.contains(&p3) && !paths.contains(&p4),
        "the trashed file is still in the library tree"
    );
    ensure!(
        paths.contains(&folder2.join("Sub")),
        "the renamed folder is missing from the tree"
    );
    Ok(())
}

/// A folder as the sidebar has it.
fn on_shelf(shelf: &Shelf, dir: &Path) -> Option<u32> {
    shelf.folders.iter().zip(0..).find(|(f, _)| f.path == dir).map(|(_, ix)| ix)
}

pub(super) async fn folders_never_share_a_name(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let root = cx.library_dir().await?;
    let make = |dir: &Path, name: &str| cx.api.create_folder(dir.to_path_buf(), name.to_owned());
    let time = ok("create_folder", make(&root, &format!("Time {tok}"))).await?;
    cx.wait_event("ListsChanged", WORK_LIMIT, |e| matches!(e, CoreEvent::ListsChanged)).await?;
    let book = ok("create_folder", make(&root, &format!("Book {tok}"))).await?;
    let inner = ok("create_folder", make(&book, &format!("Time {tok}"))).await?;
    for (what, answer) in [
        ("making a folder", make(&root, &format!("TIME {tok}"))),
        ("renaming a folder", cx.api.rename_path(book.clone(), format!("time {tok}"))),
        ("moving a folder", cx.api.move_path(inner.clone(), root.clone())),
    ] {
        let e = fails(what, answer).await?;
        ensure!(e.is_name_taken(), "{what} with a name that is taken gave {e}");
    }
    for name in ["", "a/b", "what?", ".hidden", "con"] {
        let e = fails("create_folder", make(&root, name)).await?;
        ensure!(!e.is_name_taken() && !e.detail.is_empty(), "{name:?} gave {e}");
    }
    fails("move_path(into itself)", cx.api.move_path(book.clone(), inner.clone())).await?;

    // An essay gets a number, and keeps its title.
    let title = format!("What is time? {tok}");
    let first = cx.new_doc(Some(time.clone()), &title).await?.meta;
    let second = cx.new_doc(Some(book.clone()), &title).await?.meta;
    let to = ok("move_path", cx.api.move_path(second.path.clone(), time.clone())).await?;
    ensure!(to != first.path && to.parent() == Some(time.as_path()), "it went to {}", to.display());
    let shelf = ok("shelf", cx.api.shelf()).await?;
    for doc in [first.id, second.id] {
        let e = shelf.essays.iter().find(|e| e.id == doc).ok_or("an essay is not on the shelf")?;
        ensure!(e.title == title && e.exists, "it is called {:?}", e.title);
        ensure!(e.folder == on_shelf(&shelf, &time), "it is not in its folder");
    }
    // Where its own name is free, the number goes.
    let back = ok("move_path", cx.api.move_path(to, book.clone())).await?;
    ensure!(back == second.path, "it came back as {}", back.display());
    Ok(())
}

pub(super) async fn folders_take_their_essays_along(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let root = cx.library_dir().await?;
    let time = ok("create_folder", cx.api.create_folder(root.clone(), format!("On time {tok}"))).await?;
    let deleted = cx.new_doc(Some(time.clone()), &format!("Deleted {tok}")).await?.meta;
    let kept = cx.new_doc(Some(time.clone()), &format!("Kept {tok}")).await?.meta;
    ok("trash_path", cx.api.trash_path(deleted.path.clone())).await?;
    let (draft, late) = (DocId::new(), DocId::new());
    for d in [draft, late] {
        ok("draft_in", cx.api.draft_in(d, time.clone())).await?;
    }

    let now = ok("rename_path", cx.api.rename_path(time.clone(), format!("Duration {tok}"))).await?;
    cx.wait_event("FolderMoved", WORK_LIMIT, |e| {
        matches!(e, CoreEvent::FolderMoved { from, to, trashed: false } if *from == time && *to == now)
    })
    .await?;
    let saved = ok("save_new_doc", cx.api.save_new_doc(draft, "Begun in it.".to_owned(), SaveReason::Autosave)).await?;
    ensure!(saved.meta.path.parent() == Some(now.as_path()), "a draft was made at {}", saved.meta.path.display());
    let trash = ok("trash", cx.api.trash()).await?;
    let item = trash.iter().find(|t| t.title == format!("Deleted {tok}")).ok_or("it is not in the trash")?;
    ok("restore_from_trash", cx.api.restore_from_trash(item.what.clone())).await?;
    reopen_keeps(cx, &now.join(deleted.path.file_name().ok_or("no file name")?), deleted.id).await?;

    // The folder goes to the trash whole, and comes back whole.
    let held = ok("folder_contents", cx.api.folder_contents(now.clone())).await?;
    ensure!(held == FolderContents { folders: 0, essays: 3, others: 0 }, "it holds {held:?}");
    let gone = ok("trash_path", cx.api.trash_path(now.clone())).await?;
    doc_moved(cx, kept.id, &gone.join(kept.path.file_name().ok_or("no file name")?), true).await?;
    let saved = ok("save_new_doc", cx.api.save_new_doc(late, "Its folder is gone.".to_owned(), SaveReason::Autosave)).await?;
    ensure!(saved.meta.path.parent() == Some(root.as_path()), "a draft was made at {}", saved.meta.path.display());
    let shelf = ok("shelf", cx.api.shelf()).await?;
    ensure!(
        on_shelf(&shelf, &now).is_none() && !shelf.essays.iter().any(|e| e.id == kept.id),
        "a deleted folder is still on the shelf"
    );
    let trash = ok("trash", cx.api.trash()).await?;
    let item = trash.iter().find(|t| t.what == TrashRef::File(gone.clone())).ok_or("it is not in the trash")?;
    ensure!(item.title == format!("Duration {tok}") && item.holds == Some(held), "the trash has {item:?}");
    ok("restore_from_trash", cx.api.restore_from_trash(item.what.clone())).await?;
    let shelf = ok("shelf", cx.api.shelf()).await?;
    let there = on_shelf(&shelf, &now);
    ensure!(there.is_some(), "the folder did not come back");
    let back = shelf.essays.iter().filter(|e| e.folder == there && e.exists).count();
    ensure!(back == 3, "{back} of its 3 essays came back");
    Ok(())
}

pub(super) async fn save_doc_as_moves_docid(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let opened = cx.new_doc(None, &format!("Save as {tok}")).await?;
    let doc = opened.meta.id;
    let old = opened.meta.path.clone();
    let first = format!("# Save as {tok}\n\nFirst version.\n");
    let second = format!("# Save as {tok}\n\nSecond version.\n");
    ok(
        "save_doc",
        cx.api.save_doc(doc, first.clone(), SaveReason::Explicit),
    )
    .await?;
    let dest = old.with_file_name(format!("Copy {tok}.md"));
    let saved = ok(
        "save_doc_as",
        cx.api.save_doc_as(doc, second.clone(), dest.clone()),
    )
    .await?;
    ensure!(
        saved.meta.id == doc,
        "save_doc_as answered DocId {}",
        saved.meta.id
    );
    ensure!(
        saved.meta.path == dest,
        "save_doc_as saved to {}",
        saved.meta.path.display()
    );
    doc_moved(cx, doc, &dest, false).await?;
    let copy = ok("open_doc(copy)", cx.api.open_doc(dest.clone())).await?;
    ensure!(
        copy.meta.id == doc && copy.text == second,
        "the copy reopened as {} with other text",
        copy.meta.id
    );
    let original = ok("open_doc(original)", cx.api.open_doc(old.clone())).await?;
    ensure!(original.meta.id != doc, "the old file kept the DocId");
    ensure!(
        original.text == first,
        "the old file lost its last saved content"
    );
    Ok(())
}

pub(super) async fn recent_docs_order(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let a = cx.new_doc(None, &format!("Recent A {tok}")).await?;
    sleep(Duration::from_millis(20)).await;
    let b = cx.new_doc(None, &format!("Recent B {tok}")).await?;
    sleep(Duration::from_millis(20)).await;
    ok("open_doc", cx.api.open_doc(a.meta.path.clone())).await?;
    let recent = ok("recent_docs", cx.api.recent_docs(0)).await?;
    let pos = |id| recent.iter().position(|r| r.meta.id == id);
    match (pos(a.meta.id), pos(b.meta.id)) {
        (Some(pa), Some(pb)) => ensure!(pa < pb, "recent_docs put B (opened earlier) before A"),
        other => return Err(format!("recent_docs is missing a document: {other:?}")),
    }
    ensure!(
        recent
            .windows(2)
            .all(|w| w.first().map(|x| x.last_opened_at) >= w.get(1).map(|y| y.last_opened_at)),
        "recent_docs is not ordered by last open"
    );
    let two = ok("recent_docs(2)", cx.api.recent_docs(2)).await?;
    ensure!(two.len() <= 2, "recent_docs(2) returned {}", two.len());
    ok("forget_recent", cx.api.forget_recent(b.meta.id)).await?;
    let recent = ok("recent_docs", cx.api.recent_docs(0)).await?;
    ensure!(
        !recent.iter().any(|r| r.meta.id == b.meta.id),
        "forget_recent kept the document"
    );
    ensure!(
        recent.iter().any(|r| r.meta.id == a.meta.id),
        "forget_recent removed another document"
    );
    Ok(())
}

pub(super) async fn recovery_discard(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let opened = cx.new_doc(None, &format!("Recovery {tok}")).await?;
    let doc = opened.meta.id;
    let unsaved = format!("# Recovery {tok}\n\nUnsaved words.\n");
    let registry = cx.api.recovery();
    registry.update(doc, opened.meta.path.clone(), unsaved.clone().into(), 1);
    let flushed = registry.flush_all_sync();
    ensure!(flushed >= 1, "flush_all_sync wrote {flushed} journals");
    let items = ok("recovery_items", cx.api.recovery_items()).await?;
    let item = items
        .iter()
        .find(|i| i.doc == doc)
        .ok_or("the flushed journal is not in recovery_items")?;
    ensure!(item.journal_text == unsaved, "the journal holds other text");
    let restored = ok(
        "resolve_recovery(Restore)",
        cx.api.resolve_recovery(doc, RecoveryChoice::Restore),
    )
    .await?;
    ensure!(
        restored.as_deref() == Some(unsaved.as_str()),
        "Restore gave {restored:?}"
    );
    let discarded = ok(
        "resolve_recovery(Discard)",
        cx.api.resolve_recovery(doc, RecoveryChoice::Discard),
    )
    .await?;
    ensure!(discarded.is_none(), "Discard gave text back");
    registry.saved(doc, 1);
    let items = ok("recovery_items", cx.api.recovery_items()).await?;
    ensure!(
        !items.iter().any(|i| i.doc == doc),
        "Discard left the journal in recovery_items"
    );
    Ok(())
}

pub(super) async fn snapshot_text(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let doc = cx.new_doc(None, &format!("Snapshots {tok}")).await?.meta.id;
    let v1 = format!("# Snapshots {tok}\n\nVersion one.\n");
    let meta = ok("snapshot_now", cx.api.snapshot_now(doc, v1.clone())).await?;
    let text = ok("snapshot_text", cx.api.snapshot_text(doc, meta.id)).await?;
    ensure!(text == v1, "snapshot_text returned other text");
    ok(
        "save_doc",
        cx.api.save_doc(
            doc,
            format!("# Snapshots {tok}\n\nVersion two.\n"),
            SaveReason::Explicit,
        ),
    )
    .await?;
    let list = ok("snapshots", cx.api.snapshots(doc)).await?;
    ensure!(
        list.iter().any(|m| m.id == meta.id),
        "snapshots() lost the manual snapshot"
    );
    let again = ok("snapshot_text", cx.api.snapshot_text(doc, meta.id)).await?;
    ensure!(again == v1, "a later save changed the snapshot");
    fails(
        "snapshot_text(unknown)",
        cx.api.snapshot_text(doc, i64::MAX),
    )
    .await?;
    Ok(())
}

// ---- settings, secrets and the system ----

pub(super) async fn secrets_never_echoed(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let before = ok("secrets_status", cx.api.secrets_status()).await?;
    let secret = format!("conformance-secret-{tok}");
    let set = Some(Some(secret.clone()));
    let (patch, clear, field): (SecretsPatch, SecretsPatch, fn(&SecretsStatus) -> bool) =
        if !before.core {
            (
                SecretsPatch {
                    core: set,
                    ..SecretsPatch::default()
                },
                SecretsPatch {
                    core: Some(None),
                    ..SecretsPatch::default()
                },
                |s| s.core,
            )
        } else if !before.semantic_scholar {
            (
                SecretsPatch {
                    semantic_scholar: set,
                    ..SecretsPatch::default()
                },
                SecretsPatch {
                    semantic_scholar: Some(None),
                    ..SecretsPatch::default()
                },
                |s| s.semantic_scholar,
            )
        } else if !before.openalex {
            (
                SecretsPatch {
                    openalex: set,
                    ..SecretsPatch::default()
                },
                SecretsPatch {
                    openalex: Some(None),
                    ..SecretsPatch::default()
                },
                |s| s.openalex,
            )
        } else {
            // Every key is already set (with values this suite does not know); changing one could not be undone.
            return Ok(());
        };
    let status = ok("update_secrets", cx.api.update_secrets(patch.clone())).await?;
    ensure!(
        field(&status),
        "update_secrets did not report the key as set"
    );
    let again = ok("secrets_status", cx.api.secrets_status()).await?;
    ensure!(
        field(&again),
        "secrets_status does not report the key as set"
    );
    let settings = ok("settings", cx.api.settings()).await?;
    let shown = format!(
        "{status:?}{again:?}{patch:?}{settings:?}{}",
        serde_json::to_string(&settings).map_err(|e| e.to_string())?
    );
    ensure!(!shown.contains(&secret), "a key value was echoed");
    let cleared = ok("update_secrets(clear)", cx.api.update_secrets(clear)).await?;
    ensure!(!field(&cleared), "clearing the key left it set");
    Ok(())
}

pub(super) async fn settings_changed_event(cx: &Ctx) -> Result<(), String> {
    let before = ok("settings", cx.api.settings()).await?;
    let want = !before.ui.caret_blink;
    // The body has its own limit so the restore below always runs inside the case's.
    let result = within(BODY_LIMIT, "settings_changed_event", async {
        let next = ok(
            "update_settings",
            cx.api
                .update_settings(SettingsEdit::set("/ui/caret_blink", json!(want))),
        )
        .await?;
        ensure!(
            next.ui.caret_blink == want,
            "update_settings resolved with the old value"
        );
        cx.wait_event(
            "SettingsChanged",
            WORK_LIMIT,
            |e| matches!(e, CoreEvent::SettingsChanged(s) if s.ui.caret_blink == want),
        )
        .await?;
        let now = ok("settings", cx.api.settings()).await?;
        ensure!(
            now.ui.caret_blink == want,
            "settings() does not show the change"
        );
        fails(
            "update_settings(invalid)",
            cx.api
                .update_settings(SettingsEdit::set("/editor/measure_chars", json!("wide"))),
        )
        .await?;
        fails(
            "update_settings(unknown key)",
            cx.api
                .update_settings(SettingsEdit::set("/editor/no_such_setting", json!(1))),
        )
        .await?;
        let after = ok("settings", cx.api.settings()).await?;
        ensure!(
            after.editor.measure_chars == before.editor.measure_chars,
            "a refused edit changed the settings"
        );
        Ok(())
    })
    .await
    .and_then(|r| r);
    ok(
        "update_settings(restore)",
        cx.api.update_settings(SettingsEdit::set(
            "/ui/caret_blink",
            json!(before.ui.caret_blink),
        )),
    )
    .await?;
    result
}

pub(super) async fn concurrent_settings_edits(cx: &Ctx) -> Result<(), String> {
    let before = ok("settings", cx.api.settings()).await?;
    let measure = if before.editor.measure_chars < 150 {
        before.editor.measure_chars + 7
    } else {
        before.editor.measure_chars - 7
    };
    let motion = !before.ui.reduce_motion;
    let result = within(BODY_LIMIT, "concurrent_settings_edits", async {
        // Issued from two threads at once, so the two edits really race.
        let mut pendings = update_settings_from_threads(
            &cx.api,
            vec![
                SettingsEdit::set("/editor/measure_chars", json!(measure)),
                SettingsEdit::set("/ui/reduce_motion", json!(motion)),
            ],
        )
        .await?
        .into_iter();
        let (Some(first), Some(second)) = (pendings.next(), pendings.next()) else {
            return Err("an edit was not issued".to_owned());
        };
        let r1 = ok("update_settings(measure_chars)", first).await;
        let r2 = ok("update_settings(reduce_motion)", second).await;
        r1?;
        r2?;
        let now = ok("settings", cx.api.settings()).await?;
        ensure!(
            now.editor.measure_chars == measure && now.ui.reduce_motion == motion,
            "one of two concurrent edits was lost (measure_chars {}, reduce_motion {})",
            now.editor.measure_chars,
            now.ui.reduce_motion
        );
        Ok(())
    })
    .await
    .and_then(|r| r);
    let restore = SettingsEdit::set("/editor/measure_chars", json!(before.editor.measure_chars))
        .then(SettingsOp::Set {
            pointer: "/ui/reduce_motion".to_owned(),
            value: json!(before.ui.reduce_motion),
        });
    ok("update_settings(restore)", cx.api.update_settings(restore)).await?;
    result
}

pub(super) async fn machine_facts_reflects_calibrate(cx: &Ctx) -> Result<(), String> {
    let result = ok("calibrate", cx.api.calibrate()).await?;
    let facts = ok("machine_facts", cx.api.machine_facts()).await?;
    let stored = facts
        .calibration
        .ok_or("machine_facts has no calibration after calibrate()")?;
    ensure!(
        stored.model == result.model
            && stored.chosen_num_ctx == result.chosen_num_ctx
            && stored.measured_at == result.measured_at,
        "machine_facts holds another calibration"
    );
    Ok(())
}

pub(super) async fn model_inventory_never_offers_27b(cx: &Ctx) -> Result<(), String> {
    let models = ok("model_inventory", cx.api.model_inventory()).await?;
    let slow: Vec<_> = models
        .iter()
        .filter(|m| m.name.starts_with("qwen3.8:27b"))
        .collect();
    ensure!(
        slow.iter().any(|m| m.installed),
        "the inventory lists no installed qwen3.8:27b (the harness must provide one)"
    );
    for m in slow {
        ensure!(m.role.is_none(), "{} has the role {:?}", m.name, m.role);
    }
    Ok(())
}

pub(super) async fn offline_refuses_downloads(cx: &Ctx) -> Result<(), String> {
    let before = ok("settings", cx.api.settings()).await?;
    ok(
        "update_settings(offline)",
        cx.api
            .update_settings(SettingsEdit::set("/network/offline", json!(true))),
    )
    .await?;
    // The body has its own limit so the restore below always runs inside the case's.
    let result = within(BODY_LIMIT, "offline_refuses_downloads", async {
        for (what, stream) in [
            ("pull_model", cx.api.pull_model("qwen3.5:4b".to_owned())),
            (
                "download_gutenberg_catalog",
                cx.api.download_gutenberg_catalog(),
            ),
        ] {
            // A refusal is one error item (the stream has no other way to say why); a stream that just ends could
            // equally be a download that was dropped.
            let first = within(CALL_LIMIT, what, stream.next()).await?;
            ensure!(
                first
                    .as_ref()
                    .is_some_and(|item| item.error.is_some() && item.completed == 0),
                "{what} in Offline mode was not refused with an error item: {first:?}"
            );
        }
        Ok(())
    })
    .await
    .and_then(|r| r);
    ok(
        "update_settings(restore)",
        cx.api.update_settings(SettingsEdit::set(
            "/network/offline",
            json!(before.network.offline),
        )),
    )
    .await?;
    result
}

pub(super) async fn retry_unknown_job_fails(cx: &Ctx) -> Result<(), String> {
    ok("system_status", cx.api.system_status()).await?;
    let e = fails("retry(unknown job)", cx.api.retry(JobId::new())).await?;
    ensure!(
        e.title != crate::CoreError::CORE_STOPPED_TITLE,
        "retry of an unknown job stopped the core"
    );
    ensure!(
        !e.retryable,
        "retrying an unknown job is reported as retryable"
    );
    Ok(())
}

// ---- dialogue and questions ----

pub(super) async fn dialogue_busy_while_streaming(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let view = ok(
        "start_dialogue",
        cx.api.start_dialogue(StartDialogue {
            mode: DialogueMode::Socratic,
            seed: Seed::Text(format!("Attention is a resource {tok}")),
            title: Some(format!("Busy {tok}")),
            first_message: None,
            challenge: Challenge::Firm,
            use_book: false,
            depth: None,
        }),
    )
    .await?;
    let id = view.id;
    ok("stop_turn", cx.api.stop_turn(id)).await?;
    cx.wait_idle(id).await?;
    let turn = ok(
        "send_turn",
        cx.api.send_turn(
            id,
            "Is attention a resource, or a relationship?".to_owned(),
            TurnOptions::default(),
        ),
    )
    .await?;
    let send = cx
        .api
        .send_turn(id, "And another thing".to_owned(), TurnOptions::default());
    let regenerate = cx.api.regenerate(id, TurnOptions::default());
    let edit = cx
        .api
        .edit_and_resend(id, turn, "Edited".to_owned(), TurnOptions::default());
    let cont = cx.api.continue_reply(id);
    let results = [
        ("send_turn", fails("send_turn while streaming", send).await?),
        (
            "regenerate",
            fails("regenerate while streaming", regenerate).await?,
        ),
        (
            "edit_and_resend",
            fails("edit_and_resend while streaming", edit).await?,
        ),
        (
            "continue_reply",
            fails("continue_reply while streaming", cont).await?,
        ),
    ];
    for (what, e) in &results {
        ensure!(
            e.is_busy(),
            "{what} while streaming failed with {e}, not Busy"
        );
    }
    cx.wait_event("TurnStarted", WORK_LIMIT, |e| {
        matches!(e, CoreEvent::Dialogue(DialogueEvent::TurnStarted { turn: t, .. }) if *t == turn)
    })
    .await?;
    ok("stop_turn", cx.api.stop_turn(id)).await?;
    cx.wait_idle(id).await?;
    let v = ok("dialogue", cx.api.dialogue(id)).await?;
    let t = v
        .turns
        .iter()
        .find(|t| t.id == turn)
        .ok_or("the streamed turn is missing")?;
    ensure!(
        matches!(
            t.status,
            TurnStatus::Cancelled | TurnStatus::Complete | TurnStatus::Partial
        ),
        "the stopped turn ended as {:?}",
        t.status
    );
    ok("stop_turn(idle)", cx.api.stop_turn(id)).await?;
    ok(
        "dialogue_control",
        cx.api
            .dialogue_control(id, cb_types::DialogueControl::Archive(true)),
    )
    .await?;
    Ok(())
}

pub(super) async fn answer_question_resumes_waiting_job(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let q = cx
        .question(Duration::from_secs(10))
        .await
        .map_err(|e| format!("{e} (the harness must arrange one)"))?;
    let (first, _) = q
        .choices
        .first()
        .cloned()
        .ok_or("the question offers no choices")?;
    let choice = if q.choices.iter().any(|(c, _)| *c == q.default_choice) {
        q.default_choice.clone()
    } else {
        first
    };
    // A user-initiated rewrite asked for while the question is open: when the question is the lifecycle gate's
    // about the model rewrites run on, the rewrite waits on it (§7.4: one question per model, every waiting request
    // gets its answer); otherwise it runs at once. Either way it must not be left waiting once the question is
    // answered.
    let mut c = Ctx::new_capture(format!("i don't really know why the habit of {tok} holds"));
    c.kind_hint = Some((EntryKind::Thought, Provenance::User));
    let s = cx.capture(&c).await?;
    ok("refine", cx.api.refine(s.id, RefineStyle::Concise)).await?;
    ok(
        "answer_question",
        cx.api.answer_question(q.id, choice.clone(), false),
    )
    .await?;
    cx.poll(
        "the rewrite asked for during the question to finish",
        WORK_LIMIT,
        || async {
            let d = ok("entry_detail", cx.api.entry_detail(s.id)).await?;
            Ok(d.filter(|d| {
                d.stages
                    .iter()
                    .any(|v| v.stage == Stage::Refine && is_terminal(&v.state))
            })
            .map(|_| ()))
        },
    )
    .await?;
    fails(
        "answer_question(again)",
        cx.api.answer_question(q.id, choice, false),
    )
    .await?;
    fails(
        "answer_question(unknown)",
        cx.api
            .answer_question(QuestionId::new(), "allow".to_owned(), false),
    )
    .await?;
    Ok(())
}
