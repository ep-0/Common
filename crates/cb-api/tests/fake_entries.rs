//! FakeCore entries: capture failures and idempotency, the Book query against a naive reference sort, filters and
//! facets, the Inbox rules, merges and aliases, source keys, inserts, enrichment, search.

mod common;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::time::Duration;

use cb_api::fake;
use cb_types::{
    AttributionStatus, CiteStyle, CiteTargetView, CollectionKind, CoreEvent, EntryId, EntryKind,
    EntryPatch, EntryQuery, EntrySort, EntryStatus, EntrySummary, HeadlinePref, HostState,
    InsertFormat, InsertTarget, InsightCandidate, InsightKind, NoticeAction, Provenance,
    RefineStyle, RefinementKind, SearchHitKind, SettingsEdit, SortDir, Stage, StageSet, StageState,
    StartDialogue, SuggestionState, Timestamp, Visibility, WaitReason,
};
use common::{capture, capture_of, collect, empty_script, err, get, start_empty, until, wait_for};
use serde_json::json;

const LONG: Duration = Duration::from_secs(10);

fn all(q: EntryQuery) -> EntryQuery {
    EntryQuery { limit: 1000, ..q }
}

fn ids(items: &[EntrySummary]) -> Vec<EntryId> {
    items.iter().map(|e| e.id).collect()
}

#[test]
fn scripted_capture_failures_then_one_entry_per_id() {
    let mut script = empty_script();
    script.fail_captures = 2;
    let api = fake::start(script);
    let c = capture_of("Kept on the third try");
    for _ in 0..2 {
        let e = err(api.capture(c.clone()));
        assert!(e.retryable, "a scripted capture failure is retryable");
    }
    let first = get(api.capture(c.clone()));
    let again = get(api.capture(c.clone()));
    assert_eq!(first.id, c.id);
    assert_eq!(again, first, "the retry answers the same entry");
    let page = get(api.query_entries(EntryQuery::default()));
    assert_eq!(page.total, 1);
    assert!(first.in_inbox && first.status == EntryStatus::New);
    assert!(
        err(api.capture(capture_of("   ")))
            .title
            .contains("Nothing"),
        "empty captures are refused"
    );
}

/// The documented order: key (empty values last in both directions), then creation order descending.
fn reference_key(sort: EntrySort, s: &EntrySummary) -> Option<(i128, String)> {
    let text = |v: &str| (!v.trim().is_empty()).then(|| (0, v.trim().to_lowercase()));
    let time = |t: Timestamp| Some((t.as_nanosecond(), String::new()));
    match sort {
        EntrySort::Created | EntrySort::Relevance => time(s.created_at),
        EntrySort::Updated => time(s.updated_at),
        EntrySort::Title => text(&s.title),
        EntrySort::Kind => EntryKind::ALL
            .iter()
            .position(|k| *k == s.kind)
            .map(|p| (p as i128, String::new())),
        EntrySort::Tags => s.tags.iter().filter_map(|t| text(&t.name)).min(),
        EntrySort::Author => s.author.as_deref().and_then(text),
        EntrySort::Sources => Some((s.resources.into(), String::new())),
        EntrySort::Used => Some((s.placed_in_docs.into(), String::new())),
        EntrySort::Status => Some((s.status.sort_rank().into(), String::new())),
        EntrySort::Stale => time(s.last_seen_at.unwrap_or(Timestamp::MIN)),
    }
}

#[test]
fn every_sort_in_both_directions_matches_a_naive_reference() {
    let mut script = fake::sample_script();
    script.latency = Duration::ZERO;
    let created: HashMap<EntryId, usize> = script
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.summary.id, i))
        .collect();
    let api = fake::start(script);
    let archived = get(api.query_entries(all(EntryQuery {
        archived: Visibility::Only,
        ..EntryQuery::default()
    })));
    assert!(archived.total > 0, "the sample has archived entries");
    let visible = get(api.query_entries(all(EntryQuery::default())));
    assert_eq!(visible.total + archived.total, 60);
    for sort in EntrySort::ALL {
        for dir in [SortDir::Asc, SortDir::Desc] {
            let page = get(api.query_entries(all(EntryQuery {
                sort,
                dir,
                archived: Visibility::Include,
                ..EntryQuery::default()
            })));
            assert_eq!(page.items.len(), 60);
            let mut expected = page.items.clone();
            expected.sort_by(|a, b| {
                let by_key = match (reference_key(sort, a), reference_key(sort, b)) {
                    (None, None) => Ordering::Equal,
                    (None, Some(_)) => Ordering::Greater,
                    (Some(_), None) => Ordering::Less,
                    (Some(x), Some(y)) if dir == SortDir::Asc => x.cmp(&y),
                    (Some(x), Some(y)) => y.cmp(&x),
                };
                by_key.then_with(|| created[&b.id].cmp(&created[&a.id]))
            });
            assert_eq!(ids(&page.items), ids(&expected), "{sort:?} {dir:?}");
        }
    }
    // Empty values last in both directions, with real gaps in the sample.
    for dir in [SortDir::Asc, SortDir::Desc] {
        let page = get(api.query_entries(all(EntryQuery {
            sort: EntrySort::Author,
            dir,
            ..EntryQuery::default()
        })));
        let first_empty = page
            .items
            .iter()
            .position(|e| e.author.is_none())
            .expect("some entries have no author");
        assert!(
            page.items[first_empty..].iter().all(|e| e.author.is_none()),
            "{dir:?}: empties are not last"
        );
    }
}

#[test]
fn filters_facets_and_paging() {
    let mut script = fake::sample_script();
    script.latency = Duration::ZERO;
    let api = fake::start(script);
    let q = |edit: &dyn Fn(&mut EntryQuery)| {
        let mut q = all(EntryQuery::default());
        edit(&mut q);
        get(api.query_entries(q)).items
    };
    let quotes = q(&|q| q.kinds = vec![EntryKind::Quote]);
    assert!(!quotes.is_empty() && quotes.iter().all(|e| e.kind == EntryKind::Quote));
    let stoic = q(&|q| q.tags_all = vec!["#Stoicism".into()]);
    assert!(
        !stoic.is_empty()
            && stoic
                .iter()
                .all(|e| e.tags.iter().any(|t| t.name == "stoicism"))
    );
    let not_stoic = q(&|q| q.tags_none = vec!["stoicism".into()]);
    assert!(
        not_stoic
            .iter()
            .all(|e| e.tags.iter().all(|t| t.name != "stoicism"))
    );
    let seneca = q(&|q| q.author = Some("seneca".into()));
    assert!(!seneca.is_empty() && seneca.iter().all(|e| e.author.as_deref() == Some("Seneca")));
    assert!(q(&|q| q.untagged = true).iter().all(|e| e.tags.is_empty()));
    assert!(!q(&|q| q.untagged = true).is_empty());
    let mis = q(&|q| q.attribution = Some(AttributionStatus::Misattributed));
    assert_eq!(mis.len(), 2, "Gandhi and Einstein");
    assert!(q(&|q| q.flagged_only = true).iter().all(|e| e.flagged));
    assert!(q(&|q| q.starred = Some(true)).iter().all(|e| e.starred));
    assert!(q(&|q| q.starred = Some(false)).iter().all(|e| !e.starred));
    assert!(
        q(&|q| q.has_sources = Some(true))
            .iter()
            .all(|e| e.resources > 0)
    );
    assert!(
        q(&|q| q.statuses = vec![EntryStatus::Failed])
            .iter()
            .all(|e| e.status == EntryStatus::Failed)
    );
    let inbox = q(&|q| q.inbox = true);
    assert!(!inbox.is_empty() && inbox.iter().all(|e| e.in_inbox));
    let linked = q(&|q| q.has_links = Some(true));
    let unlinked = q(&|q| q.has_links = Some(false));
    assert!(!linked.is_empty() && !unlinked.is_empty());
    assert_eq!(linked.len() + unlinked.len(), q(&|_| {}).len());
    let text = q(&|q| q.text = Some("SUFFER imagination".into()));
    assert_eq!(text.len(), 1, "text terms are ANDed and case-insensitive");
    let now = Timestamp::now();
    let week_ago = now
        .checked_sub(jiff::SignedDuration::from_hours(24 * 7))
        .expect("in range");
    let recent = q(&|q| q.created = Some((week_ago, now)));
    assert!(
        !recent.is_empty()
            && recent
                .iter()
                .all(|e| e.created_at >= week_ago && e.created_at < now)
    );

    let facets = get(api.facets(all(EntryQuery::default())));
    let total: u32 = facets.kinds.iter().map(|(_, n)| n).sum();
    assert_eq!(total as usize, q(&|_| {}).len());
    assert!(
        facets.tags.windows(2).all(|w| w[0].1 >= w[1].1),
        "tags by count"
    );
    assert_eq!(
        facets.homeless as usize,
        q(&|_| {}).iter().filter(|e| e.placed_in_docs == 0).count()
    );
    assert!(facets.authors.iter().any(|(a, n)| a == "Seneca" && *n >= 2));

    let page = get(api.query_entries(EntryQuery {
        limit: 7,
        offset: 7,
        ..EntryQuery::default()
    }));
    assert_eq!((page.items.len(), page.offset), (7, 7));
    let zero = get(api.query_entries(EntryQuery {
        limit: 0,
        ..EntryQuery::default()
    }));
    assert_eq!(
        zero.items.len() as u64,
        zero.total.min(u64::from(EntryQuery::DEFAULT_LIMIT)),
        "limit 0 = default"
    );
}

#[test]
fn inbox_rules() {
    let api = start_empty();
    let reviewed = |id| !get(api.entry_detail(id)).expect("exists").summary.in_inbox;
    let a = capture(&api, "edited later");
    get(api.edit_original(a.id, "edited now".into()));
    assert!(reviewed(a.id), "edit_original is a review");
    let b = capture(&api, "headline chosen");
    get(api.set_headline(b.id, HeadlinePref::Original));
    assert!(reviewed(b.id), "set_headline is a review");
    let c = capture(&api, "collected");
    let coll = get(api.create_collection("Shelf".into(), CollectionKind::Manual));
    get(api.add_to_collection(coll.id, c.id));
    assert!(reviewed(c.id), "adding to a collection is a review");
    let d = capture(&api, "rekinded");
    get(api.patch_entry(
        d.id,
        EntryPatch {
            kind: Some(EntryKind::Question),
            ..EntryPatch::default()
        },
    ));
    assert!(reviewed(d.id), "any patch field is a review");
    let e = capture(&api, "untouched");
    get(api.patch_entry(e.id, EntryPatch::default()));
    assert!(!reviewed(e.id), "an empty patch is not a review");
    get(api.patch_entry(
        a.id,
        EntryPatch {
            reviewed: Some(false),
            ..EntryPatch::default()
        },
    ));
    assert!(!reviewed(a.id), "reviewed: false returns it to the Inbox");
    let f = capture(&api, "near twin");
    let g = capture(&api, "near twin");
    get(api.resolve_duplicate(f.id, g.id, false));
    assert!(
        reviewed(f.id) && reviewed(g.id),
        "resolving a duplicate is a review"
    );
}

#[test]
fn merges_chain_aliases_and_move_everything_to_the_keeper() {
    let api = start_empty();
    let mut ca = capture_of("first");
    ca.tags = vec!["one".into()];
    let a = get(api.capture(ca));
    let mut cb = capture_of("second");
    cb.tags = vec!["two".into()];
    let b = get(api.capture(cb));
    let c = capture(&api, "third");
    let coll = get(api.create_collection("Keep".into(), CollectionKind::Manual));
    get(api.add_to_collection(coll.id, b.id));
    get(api.resolve_duplicate(a.id, b.id, true));
    get(api.resolve_duplicate(c.id, a.id, true));
    for key in [&a.cite_key, &b.cite_key, &c.cite_key] {
        match get(api.resolve_cite_key(key.clone())) {
            Some(CiteTargetView::Entry(e)) => {
                assert_eq!(e.id, c.id, "{key} resolves to the final keeper")
            }
            other => panic!("{key}: {other:?}"),
        }
    }
    let keeper = get(api.entry_detail(c.id)).expect("keeper");
    assert_eq!(keeper.summary.cite_key, c.cite_key);
    assert_eq!(keeper.originals.len(), 3, "originals are appended");
    let tags: Vec<&str> = keeper
        .summary
        .tags
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert!(tags.contains(&"one") && tags.contains(&"two"));
    let visible = get(api.query_entries(EntryQuery::default()));
    assert_eq!(ids(&visible.items), vec![c.id]);
    let members = get(api.query_entries(EntryQuery {
        collection: Some(cb_types::CollectionRef::Id(coll.id)),
        ..EntryQuery::default()
    }));
    assert_eq!(
        ids(&members.items),
        vec![c.id],
        "the keeper takes the absorbed entry's place in collections"
    );
    assert!(
        err(api.resolve_duplicate(c.id, c.id, true))
            .title
            .contains("Not changed")
    );
    // Trashed notes (absorbed ones included) are neither merged again nor merged into nor linked.
    let d = capture(&api, "fourth");
    assert!(
        err(api.resolve_duplicate(d.id, b.id, true))
            .title
            .contains("Not merged"),
        "an absorbed note is not absorbed twice"
    );
    assert!(
        err(api.resolve_duplicate(a.id, d.id, true))
            .title
            .contains("Not merged"),
        "nothing merges into a trashed keeper"
    );
    assert!(
        err(api.resolve_duplicate(d.id, a.id, false))
            .title
            .contains("Not linked")
    );
    match get(api.resolve_cite_key(b.cite_key.clone())) {
        Some(CiteTargetView::Entry(e)) => assert_eq!(e.id, c.id, "refusals change no alias"),
        other => panic!("{other:?}"),
    }
    assert!(get(api.entry_detail(d.id)).is_some_and(|e| e.summary.in_inbox));
    // A new capture never takes an alias.
    let mut twin = capture_of("first again");
    twin.tags = vec!["x".into()];
    let fresh = get(api.capture(twin));
    assert!(![&a.cite_key, &b.cite_key].contains(&&fresh.cite_key));
}

#[test]
fn a_source_gets_one_key_on_first_citation_and_is_saved() {
    let mut script = fake::sample_script();
    script.latency = Duration::ZERO;
    let source_entry = script
        .entries
        .iter()
        .find(|e| {
            e.resources.len() >= 2
                && e.resources
                    .iter()
                    .all(|r| r.state != SuggestionState::Saved)
        })
        .expect("a sample entry with unsaved sources")
        .clone();
    let api = fake::start(script);
    let entry = source_entry.summary.id;
    let (r0, r1) = (
        &source_entry.resources[0].resource,
        &source_entry.resources[1].resource,
    );
    let link = get(api.format_insert(
        InsertTarget::Resource {
            entry,
            resource: r1.id,
        },
        InsertFormat::Link,
        CiteStyle::Chicago,
    ));
    assert!(
        link.cite_key.is_none() && link.text.contains(&r1.url),
        "a link is not a citation"
    );
    let target = InsertTarget::Resource {
        entry,
        resource: r0.id,
    };
    let first = get(api.format_insert(target, InsertFormat::Footnote, CiteStyle::Chicago));
    let key = first.cite_key.clone().expect("a key");
    assert!(
        first
            .footnote_definition
            .as_deref()
            .is_some_and(|d| d.contains(&format!("[@{key}]")))
    );
    let detail = get(api.entry_detail(entry)).expect("entry");
    let state = |id| {
        detail
            .resources
            .iter()
            .find(|r| r.resource.id == id)
            .map(|r| r.state)
    };
    assert_eq!(
        state(r0.id),
        Some(SuggestionState::Saved),
        "citing a source saves it"
    );
    assert_eq!(state(r1.id), Some(SuggestionState::Suggested));
    assert_eq!(detail.summary.saved_resources, 1);
    let again = get(api.format_insert(target, InsertFormat::CitationKey, CiteStyle::Apa));
    assert_eq!(again.cite_key.as_deref(), Some(key.as_str()));
    assert!(
        err(api.format_insert(target, InsertFormat::BlockQuote, CiteStyle::Apa))
            .title
            .contains("source")
    );
    match get(api.resolve_cite_key(key.clone())) {
        Some(CiteTargetView::Resource { resource, entry: e }) => {
            assert_eq!((resource.id, e), (r0.id, entry))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn inserts_quote_verbatim_warn_on_doubtful_attribution_and_prefer_ok_rewrites() {
    let mut script = fake::sample_script();
    script.latency = Duration::ZERO;
    let gandhi = script
        .entries
        .iter()
        .find(|e| e.summary.attribution == Some(AttributionStatus::Misattributed))
        .expect("misattributed")
        .clone();
    let verified = script
        .entries
        .iter()
        .find(|e| {
            e.summary.attribution == Some(AttributionStatus::Verified) && e.analysis.is_some()
        })
        .expect("verified")
        .clone();
    let rewritten = script
        .entries
        .iter()
        .find(|e| e.summary.showing_refinement)
        .expect("rewritten")
        .clone();
    let api = fake::start(script);
    let p = get(api.format_insert(
        InsertTarget::Entry(gandhi.summary.id),
        InsertFormat::InlineQuote,
        CiteStyle::AuthorYear,
    ));
    assert!(
        p.warning.is_some(),
        "a misattributed quotation carries a warning"
    );
    assert!(p.text.contains(&gandhi.originals[0].text));
    let v = get(api.format_insert(
        InsertTarget::Entry(verified.summary.id),
        InsertFormat::BlockQuote,
        CiteStyle::Chicago,
    ));
    assert!(v.warning.is_none());
    let author = verified.summary.author.clone().expect("author");
    let key = get(api.entry_detail(verified.summary.id))
        .expect("entry")
        .summary
        .cite_key;
    assert!(!key.is_empty() && v.cite_key.as_deref() == Some(key.as_str()));
    let last = v.text.lines().last().unwrap_or_default();
    assert!(
        last.starts_with("> - ") && last.contains(&author) && last.ends_with(&format!("[@{key}]")),
        "{}",
        v.text
    );
    let own = get(api.format_insert(
        InsertTarget::Entry(rewritten.summary.id),
        InsertFormat::OwnWords {
            force_original: false,
        },
        CiteStyle::AuthorYear,
    ));
    assert_eq!(
        own.text, rewritten.summary.display_text,
        "own words use the ok rewrite"
    );
    assert_ne!(own.text, rewritten.originals[0].text);
    let forced = get(api.format_insert(
        InsertTarget::Entry(rewritten.summary.id),
        InsertFormat::OwnWords {
            force_original: true,
        },
        CiteStyle::AuthorYear,
    ));
    assert_eq!(forced.text, rewritten.originals[0].text);
}

#[test]
fn enrichment_streams_stages_and_finishes_ready() {
    let api = start_empty();
    let events = api.subscribe();
    let mut c = capture_of("i don't really know why attention feels like a habit");
    c.enrich = true;
    let s = get(api.capture(c));
    let done = wait_for(
        &events,
        LONG,
        |e| matches!(e, CoreEvent::EntryUpdated(u) if u.id == s.id && u.status == EntryStatus::Ready),
    );
    assert!(done.is_some(), "enrichment never finished");
    let d = get(api.entry_detail(s.id)).expect("entry");
    assert!(
        d.stages
            .iter()
            .all(|v| matches!(v.state, StageState::Done | StageState::Skipped(_))),
        "{:?}",
        d.stages
    );
    assert!(d.analysis.is_some());
    assert!(
        d.summary.showing_refinement,
        "an ok rewrite of a thought becomes the headline"
    );
    assert!(
        d.refinements
            .iter()
            .any(|r| r.kind == RefinementKind::Rephrase(RefineStyle::Clarify))
    );
    assert!(
        d.summary
            .tags
            .iter()
            .any(|t| t.provenance == Provenance::Model)
    );
    assert!(!d.resources.is_empty() && !d.sent_to_internet.is_empty());
    assert_eq!(
        d.summary.cite_key, s.cite_key,
        "enrichment never changes the key"
    );

    // The event sequence of a second run.
    let mut c2 = capture_of("Attention is a habit, and habits can be trained");
    c2.enrich = true;
    let s2 = get(api.capture(c2));
    let seen = collect(&events, Duration::from_millis(1_500));
    let mine = |pred: &dyn Fn(&CoreEvent) -> bool| seen.iter().any(pred);
    assert!(mine(
        &|e| matches!(e, CoreEvent::Stage { entry, stage: Stage::Analyze, state: StageState::Running { .. } } if *entry == s2.id)
    ));
    assert!(mine(
        &|e| matches!(e, CoreEvent::RefinementStreaming { entry, .. } if *entry == s2.id)
    ));
    assert!(mine(
        &|e| matches!(e, CoreEvent::RefinementReady { entry, .. } if *entry == s2.id)
    ));
    assert!(mine(
        &|e| matches!(e, CoreEvent::Resources { entry, is_final: true, .. } if *entry == s2.id)
    ));
    assert!(mine(
        &|e| matches!(e, CoreEvent::Related { entry, related } if *entry == s2.id && !related.is_empty())
    ));
    assert!(mine(
        &|e| matches!(e, CoreEvent::QueryLogged { entry, .. } if *entry == s2.id)
    ));
}

#[test]
fn failed_stages_offer_a_retry_that_works_once() {
    let mut script = empty_script();
    script.fail_rate = 1.0;
    let api = fake::start(script);
    let events = api.subscribe();
    let mut c = capture_of("This will fail");
    c.enrich = true;
    let s = get(api.capture(c));
    let notice = wait_for(
        &events,
        LONG,
        |e| matches!(e, CoreEvent::Notice(n) if matches!(n.action, Some(NoticeAction::Retry(_)))),
    );
    let Some(CoreEvent::Notice(n)) = notice else {
        panic!("no retry notice")
    };
    let Some(NoticeAction::Retry(job)) = n.action else {
        unreachable!()
    };
    until("the entry to fail", LONG, || {
        let d = get(api.entry_detail(s.id))?;
        (d.summary.status == EntryStatus::Failed).then_some(())
    });
    get(api.retry(job));
    assert!(
        err(api.retry(job)).title.contains("retry"),
        "a job is retried once"
    );
    assert!(!err(api.retry(cb_types::JobId::new())).retryable);
}

#[test]
fn paused_enrichment_waits_then_resumes() {
    let api = start_empty();
    get(api.update_settings(SettingsEdit::set("/enrichment/paused", json!(true))));
    let mut c = capture_of("Waiting for the pause to end");
    c.enrich = true;
    let s = get(api.capture(c));
    let d = get(api.entry_detail(s.id)).expect("entry");
    assert_eq!(d.summary.status, EntryStatus::Waiting);
    assert!(
        d.stages
            .iter()
            .all(|v| v.state == StageState::Waiting(WaitReason::Paused))
    );
    get(api.update_settings(SettingsEdit::set("/enrichment/paused", json!(false))));
    until("enrichment after unpausing", LONG, || {
        (get(api.entry_detail(s.id))?.summary.status == EntryStatus::Ready).then_some(())
    });
}

#[test]
fn ollama_down_waits_until_retry_ollama_starts_it() {
    let mut script = empty_script();
    script.host = HostState::Unreachable {
        error: "connection refused".into(),
    };
    let api = fake::start(script);
    let events = api.subscribe();
    let mut c = capture_of("Needs a model");
    c.enrich = true;
    let s = get(api.capture(c));
    let d = get(api.entry_detail(s.id)).expect("entry");
    assert!(
        d.stages
            .iter()
            .all(|v| v.state == StageState::Waiting(WaitReason::ModelUnavailable))
    );
    assert!(
        err(api.calibrate()).retryable,
        "calibration waits for Ollama"
    );
    get(api.retry_ollama());
    let starting = wait_for(
        &events,
        LONG,
        |e| matches!(e, CoreEvent::System(s) if matches!(s.host, HostState::Starting { .. })),
    );
    assert!(starting.is_some());
    let owned = wait_for(
        &events,
        LONG,
        |e| matches!(e, CoreEvent::System(s) if matches!(s.host, HostState::Owned { .. })),
    );
    assert!(owned.is_some());
    until("waiting work to resume", LONG, || {
        (get(api.entry_detail(s.id))?.summary.status == EntryStatus::Ready).then_some(())
    });
    get(api.retry_ollama());

    let mut missing = empty_script();
    missing.host = HostState::NotInstalled;
    let api = fake::start(missing);
    assert!(err(api.retry_ollama()).title.contains("installed"));
}

#[test]
fn cancel_refine_and_blocked_model_tags() {
    let api = start_empty();
    let mut c = capture_of("Cancelled before it starts");
    c.enrich = true;
    let s = get(api.capture(c));
    get(api.cancel_enrich(s.id));
    let d = get(api.entry_detail(s.id)).expect("entry");
    assert!(
        d.stages
            .iter()
            .all(|v| v.state == StageState::Skipped("Cancelled".into()))
    );
    std::thread::sleep(Duration::from_millis(300));
    let later = get(api.entry_detail(s.id)).expect("entry");
    assert_eq!(later.stages, d.stages, "a cancelled run does nothing more");
    get(api.cancel_enrich(s.id));

    let mut q = capture_of("A quotation stays verbatim");
    q.kind_hint = Some((EntryKind::Quote, Provenance::User));
    let quote = get(api.capture(q));
    assert!(
        err(api.refine(quote.id, RefineStyle::Concise))
            .title
            .contains("rephrased")
    );

    let events = api.subscribe();
    let mut t = capture_of("Boredom clears the desk before new work arrives");
    t.enrich = true;
    let thought = get(api.capture(t));
    until("first enrichment", LONG, || {
        (get(api.entry_detail(thought.id))?.summary.status == EntryStatus::Ready).then_some(())
    });
    get(api.refine(thought.id, RefineStyle::Concise));
    let ready = wait_for(
        &events,
        LONG,
        |e| matches!(e, CoreEvent::RefinementReady { entry, refinement } if *entry == thought.id && refinement.kind == RefinementKind::Rephrase(RefineStyle::Concise)),
    );
    assert!(ready.is_some());
    let detail = get(api.entry_detail(thought.id)).expect("entry");
    let model_tag = detail
        .summary
        .tags
        .iter()
        .find(|t| t.provenance == Provenance::Model)
        .expect("a model tag")
        .name
        .clone();
    get(api.patch_entry(
        thought.id,
        EntryPatch {
            tags_remove: vec![model_tag.clone()],
            ..EntryPatch::default()
        },
    ));
    get(api.enrich(thought.id, StageSet::ANALYZE, true));
    until("re-analysis", LONG, || {
        let d = get(api.entry_detail(thought.id))?;
        d.stages
            .iter()
            .any(|v| {
                v.stage == Stage::Analyze
                    && v.state == StageState::Done
                    && d.summary.status == EntryStatus::Ready
            })
            .then_some(())
    });
    let tags = get(api.entry_detail(thought.id))
        .expect("entry")
        .summary
        .tags;
    assert!(
        tags.iter().all(|t| t.name != model_tag),
        "a removed model tag came back"
    );
}

#[test]
fn near_duplicates_are_flagged_at_capture() {
    let api = start_empty();
    let events = api.subscribe();
    let a = capture(&api, "Keep the original; rewrite the copy.");
    let b = capture(&api, "keep the original, rewrite the copy");
    let dup = wait_for(
        &events,
        LONG,
        |e| matches!(e, CoreEvent::NearDuplicate { entry, dup } if *entry == b.id && dup.other == a.id),
    );
    assert!(dup.is_some());
    assert_eq!(
        get(api.entry_detail(b.id))
            .expect("b")
            .near_duplicates
            .len(),
        1
    );
    get(api.resolve_duplicate(b.id, a.id, false));
    assert!(
        get(api.entry_detail(b.id))
            .expect("b")
            .near_duplicates
            .is_empty()
    );
}

#[test]
fn search_completion_and_suggestions() {
    let mut script = fake::sample_script();
    script.latency = Duration::ZERO;
    let root = script.library[0].path.parent().expect("root").to_path_buf();
    let api = fake::start(script);
    get(api.open_doc(root.join("Essays").join("On Attention.md")));
    let hits = get(api.search_everything("judgments".into(), 0));
    assert!(
        hits.iter()
            .any(|h| matches!(h.kind, SearchHitKind::Turn { .. })),
        "dialogue turns are searched"
    );
    let hits = get(api.search_everything("attention".into(), 50));
    assert!(
        hits.iter()
            .any(|h| matches!(h.kind, SearchHitKind::Entry(_)))
    );
    assert!(
        hits.iter().any(|h| matches!(h.kind, SearchHitKind::Doc(_))),
        "opened documents are searched"
    );
    assert!(hits.windows(2).all(|w| w[0].score >= w[1].score));
    assert!(
        hits.iter().any(|h| h.snippet.contains('\u{E000}')),
        "snippets mark the matches"
    );
    assert!(get(api.search_everything("   ".into(), 5)).is_empty());
    let titles = get(api.complete_titles("we suf".into(), 5));
    assert!(
        titles
            .first()
            .is_some_and(|(_, t)| t.starts_with("We suffer"))
    );
    let suggestions = get(api.suggest_for_passage(
        None,
        "Attention and boredom: walking, scrolling and the habit of focus".into(),
    ));
    assert!(!suggestions.is_empty() && suggestions.len() <= 5);
}

#[test]
fn harvested_insights_are_reviewed_and_derived_from_the_seed() {
    let api = start_empty();
    let seed = capture(&api, "Notes become knowledge when they disagree");
    let view = get(api.start_dialogue(StartDialogue {
        mode: cb_types::DialogueMode::Dialectic,
        seed: cb_types::Seed::Entry(seed.id),
        title: None,
        first_message: Some("Disagreement between notes is the point.".into()),
        challenge: cb_types::Challenge::Firm,
        use_book: true,
        depth: None,
    }));
    get(api.stop_turn(view.id));
    let harvest = get(api.harvest(view.id, cb_types::JobId::new()));
    let mine = harvest
        .insights
        .iter()
        .find(|i| i.user_words.is_some())
        .expect("the user's own words")
        .clone();
    let picks = vec![
        mine,
        InsightCandidate {
            statement: "A model's phrasing".into(),
            kind: InsightKind::Question,
            turns: vec![2],
            user_words: None,
        },
    ];
    let saved = get(api.save_insights(view.id, picks));
    assert_eq!(saved.len(), 2);
    for id in &saved {
        let d = get(api.entry_detail(*id)).expect("insight");
        assert!(
            !d.summary.in_inbox,
            "harvested insights are created reviewed"
        );
        assert!(
            d.related
                .iter()
                .any(|r| r.id == seed.id && r.kind == cb_types::LinkKind::DerivedFrom)
        );
        assert!(!d.summary.cite_key.is_empty());
    }
    let question = get(api.entry_detail(saved[1])).expect("question");
    assert_eq!(question.summary.kind, EntryKind::Question);
    assert!(matches!(
        question.originals[0].author,
        cb_types::TextAuthor::Model { .. }
    ));
    let linked = get(api.query_entries(EntryQuery {
        has_links: Some(true),
        ..EntryQuery::default()
    }));
    assert!(
        ids(&linked.items).contains(&seed.id),
        "incoming links count"
    );
}
