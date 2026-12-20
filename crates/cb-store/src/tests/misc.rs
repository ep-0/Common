//! The smaller repositories: app_meta, source cache and budget, catalog, search, vectors, stages, query log, audit
//! idempotency keys, and resources.

use std::time::Duration;

use cb_types::{
    EntryId, EntryKind, GutenbergRow, QueryLogEntry, QueryTrigger, RefineStyle, RefinementKind,
    RefinementStatus, RunId, SearchHitKind, SourceId, Stage, StageState, SuggestionState,
    WaitReason,
};

use super::entries::{ranked, refinement, resource};
use super::{add, count, store, write};
use crate::db::{IdBlob, now};
use crate::{StoreError, VecOwner, VecOwnerKind};

#[tokio::test]
async fn app_meta_get_set_including_machine_keys() {
    let (s, _dir) = store();
    let m = s.meta();
    assert_eq!(m.get("ui.theme".into()).await.expect("get"), None);
    m.set("ui.theme".into(), "studio-dark".into())
        .await
        .expect("set");
    m.set("ui.theme".into(), "studio-light".into())
        .await
        .expect("replace");
    assert_eq!(
        m.get("ui.theme".into()).await.expect("get").as_deref(),
        Some("studio-light")
    );
    let facts = r#"{"calibration":null,"co_residency":null}"#;
    m.set("machine.facts".into(), facts.into())
        .await
        .expect("machine");
    m.set("machine.gpu".into(), "RTX".into())
        .await
        .expect("machine");
    assert_eq!(
        m.get("machine.facts".into()).await.expect("get").as_deref(),
        Some(facts)
    );
    assert_eq!(
        m.get("machine.gpu".into()).await.expect("get").as_deref(),
        Some("RTX")
    );
}

#[tokio::test]
async fn source_cache_ttl_gc_and_budget() {
    let (s, _dir) = store();
    let c = s.cache();
    c.put(
        SourceId::Wikipedia,
        "q:virtue".into(),
        br#"[{"t":1}]"#.to_vec(),
        Duration::from_secs(3600),
    )
    .await
    .expect("put");
    c.put(
        SourceId::Wikipedia,
        "q:old".into(),
        b"[]".to_vec(),
        Duration::ZERO,
    )
    .await
    .expect("put expired");
    c.put(
        SourceId::Sep,
        "q:virtue".into(),
        b"[2]".to_vec(),
        Duration::MAX,
    )
    .await
    .expect("forever");
    assert_eq!(
        c.get(SourceId::Wikipedia, "q:virtue".into())
            .await
            .expect("get"),
        Some(br#"[{"t":1}]"#.to_vec())
    );
    assert_eq!(
        c.get(SourceId::Wikipedia, "q:old".into())
            .await
            .expect("get"),
        None,
        "expired"
    );
    assert_eq!(
        c.get(SourceId::Sep, "q:virtue".into()).await.expect("get"),
        Some(b"[2]".to_vec()),
        "per source"
    );
    assert_eq!(
        c.get(SourceId::Iep, "q:virtue".into()).await.expect("get"),
        None
    );
    assert_eq!(c.gc().await.expect("gc"), 1);
    assert_eq!(count(&s, "source_cache").await, 2);
    c.put(
        SourceId::Wikipedia,
        "q:virtue".into(),
        b"[3]".to_vec(),
        Duration::from_secs(60),
    )
    .await
    .expect("replace");
    assert_eq!(
        c.get(SourceId::Wikipedia, "q:virtue".into())
            .await
            .expect("get"),
        Some(b"[3]".to_vec())
    );

    assert_eq!(c.budget_today(SourceId::Core).await.expect("none"), None);
    c.record_spend(SourceId::Core, 0.25, Some(9.75))
        .await
        .expect("spend");
    c.record_spend(SourceId::Core, 0.5, None)
        .await
        .expect("spend");
    c.record_spend(SourceId::Core, f64::NAN, None)
        .await
        .expect("nan counts as free");
    assert_eq!(
        c.budget_today(SourceId::Core).await.expect("budget"),
        Some((0.75, Some(9.75)))
    );
    let calls: i64 = super::read(&s, |c| {
        c.query_row("SELECT calls FROM source_budget", [], |r| r.get(0))
    })
    .await;
    assert_eq!(calls, 3);
}

#[tokio::test]
async fn catalog_replace_all_and_search() {
    let (s, _dir) = store();
    let row = |id, title: &str, authors: &str, subjects: &str| GutenbergRow {
        id,
        title: title.into(),
        authors: authors.into(),
        subjects: subjects.into(),
        language: "en".into(),
        issued: "1999-01-01".into(),
    };
    let n = s
        .catalog()
        .replace_all(vec![
            row(1, "Meditations", "Marcus Aurelius", "Stoics; Ethics"),
            row(2, "Essays", "Michel de Montaigne", "French essays"),
            row(3, "On the Shortness of Life", "Seneca", "Stoics; Time"),
        ])
        .await
        .expect("replace");
    assert_eq!(n, 3);
    assert_eq!(s.catalog().count().await.expect("count"), 3);
    let hits = s
        .catalog()
        .search("stoics".into(), 0)
        .await
        .expect("search");
    let mut ids: Vec<u32> = hits.iter().map(|r| r.id).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![1, 3]);
    assert_eq!(
        s.catalog()
            .search("montaigne".into(), 1)
            .await
            .expect("search")[0],
        row(2, "Essays", "Michel de Montaigne", "French essays")
    );
    // Replacing drops what is no longer in the catalog, index included.
    s.catalog()
        .replace_all(vec![row(9, "Walden", "Thoreau", "Nature")])
        .await
        .expect("replace");
    assert_eq!(s.catalog().count().await.expect("count"), 1);
    assert!(
        s.catalog()
            .search("stoics".into(), 0)
            .await
            .expect("search")
            .is_empty()
    );
    assert_eq!(
        s.catalog()
            .search("walden".into(), 0)
            .await
            .expect("search")
            .len(),
        1
    );
}

#[tokio::test]
async fn search_everything_bm25_and_idf() {
    let (s, _dir) = store();
    let a = add(&s, "virtue is sufficient for happiness").await;
    let b = add(&s, "virtue virtue everywhere").await;
    let gone = add(&s, "virtue in the trash").await;
    s.entries()
        .delete(gone.id, cb_types::DeleteMode::SoftDelete)
        .await
        .expect("trash");
    let d = s
        .docs()
        .upsert(r"C:\v.md".into(), "Virtue essay".into(), 3)
        .await
        .expect("doc");
    s.docs()
        .index_text(d.id, "Virtue essay".into(), "an essay on virtue".into())
        .await
        .expect("index");
    let dl = s
        .dialogues()
        .create(crate::NewDialogue {
            id: cb_types::DialogueId::new(),
            mode: cb_types::DialogueMode::Open,
            title: "Talk".into(),
            seed: cb_types::Seed::None,
            seed_text: String::new(),
            system_prompt: "sys".into(),
            context_block: None,
            challenge: cb_types::Challenge::Gentle,
            use_book: false,
            model: None,
            state_json: "{}".into(),
        })
        .await
        .expect("dialogue");
    let t = cb_types::Turn {
        id: cb_types::TurnId::new(),
        n: 1,
        role: cb_types::TurnRole::User,
        content: "what is virtue?".into(),
        sent_content: "what is virtue?".into(),
        thinking: None,
        mode: cb_types::DialogueMode::Open,
        move_id: None,
        status: cb_types::TurnStatus::Complete,
        model: None,
        metrics: None,
        problem: None,
        created_at: now(),
    };
    s.dialogues()
        .append_turn(dl, t.clone())
        .await
        .expect("turn");

    let hits = s
        .search()
        .everything("virtue".into(), 0)
        .await
        .expect("everything");
    assert_eq!(hits.len(), 4, "{hits:?}");
    assert!(
        hits.windows(2).all(|w| w[0].score >= w[1].score),
        "best first"
    );
    assert!(hits.iter().any(|h| h.kind == SearchHitKind::Entry(a.id)));
    assert!(hits.iter().any(|h| h.kind == SearchHitKind::Doc(d.id)));
    assert!(hits.iter().any(|h| h.kind
        == SearchHitKind::Turn {
            dialogue: dl,
            turn: t.id
        }));
    assert!(!hits.iter().any(|h| h.kind == SearchHitKind::Entry(gone.id)));
    assert!(
        hits.iter()
            .all(|h| h.snippet.contains(crate::fts::SNIPPET_START)
                && h.snippet.contains(crate::fts::SNIPPET_END))
    );
    assert_eq!(
        s.search()
            .everything("virtue".into(), 2)
            .await
            .expect("limit")
            .len(),
        2
    );
    assert!(
        s.search()
            .everything("  ()  ".into(), 0)
            .await
            .expect("nothing searchable")
            .is_empty()
    );

    let bm = s
        .search()
        .entries_bm25("virtue".into(), 0)
        .await
        .expect("bm25");
    assert_eq!(
        bm.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![b.id, a.id]
    );
    assert!(bm[0].1 > bm[1].1 && bm[1].1 > 0.0);

    let idf = s
        .search()
        .idf(vec![
            "virtue".into(),
            "happiness".into(),
            "absent".into(),
            "()".into(),
        ])
        .await
        .expect("idf");
    let get = |t: &str| {
        idf.iter()
            .find(|(x, _)| x == t)
            .map(|(_, v)| *v)
            .expect("term")
    };
    // N = 2 live entries (the trashed one is not indexed).
    let expect = |df: f32| ((2.0 - df + 0.5) / (df + 0.5) + 1.0).ln();
    assert!((get("virtue") - expect(2.0)).abs() < 1e-5);
    assert!((get("happiness") - expect(1.0)).abs() < 1e-5);
    assert!((get("absent") - expect(0.0)).abs() < 1e-5);
    assert_eq!(get("()"), 0.0);
    assert!(get("absent") > get("happiness") && get("happiness") > get("virtue"));
}

#[tokio::test]
async fn vectors_put_load_missing() {
    let (s, _dir) = store();
    let a = add(&s, "first").await;
    let b = add(&s, "second").await;
    let v = s.vectors();
    let model = "embeddinggemma".to_owned();
    assert_eq!(
        v.put(
            VecOwner::Original {
                entry: a.id,
                version: 1
            },
            model.clone(),
            3,
            vec![1.0, 2.0],
            7
        )
        .await
        .map_err(|e| matches!(e, StoreError::Internal(_))),
        Err(true)
    );
    v.put(
        VecOwner::Original {
            entry: a.id,
            version: 1,
        },
        model.clone(),
        3,
        vec![1.0, 2.0, 3.0],
        7,
    )
    .await
    .expect("put");
    v.put(
        VecOwner::Original {
            entry: a.id,
            version: 1,
        },
        model.clone(),
        3,
        vec![0.5, 0.25, -1.0],
        u64::MAX,
    )
    .await
    .expect("replace");
    v.put(
        VecOwner::Tag("virtue".into()),
        model.clone(),
        3,
        vec![0.0; 3],
        1,
    )
    .await
    .expect("tag");
    let r = s
        .resources()
        .upsert_ranked(
            a.id,
            RunId::new(),
            vec![ranked(
                resource("R", &["X"], None, "https://r"),
                SuggestionState::Suggested,
            )],
        )
        .await
        .expect("r")[0];
    v.put(VecOwner::Resource(r), model.clone(), 3, vec![1.0; 3], 1)
        .await
        .expect("resource");
    let all = v
        .load_all(VecOwnerKind::Original, model.clone(), 3)
        .await
        .expect("load");
    assert_eq!(
        all,
        vec![(
            VecOwner::Original {
                entry: a.id,
                version: 1
            },
            vec![0.5, 0.25, -1.0]
        )]
    );
    assert!(
        v.load_all(VecOwnerKind::Original, model.clone(), 768)
            .await
            .expect("other dims")
            .is_empty()
    );
    assert_eq!(
        v.load_all(VecOwnerKind::Tag, model.clone(), 3)
            .await
            .expect("tags")[0]
            .0,
        VecOwner::Tag("virtue".into())
    );
    assert_eq!(
        v.load_all(VecOwnerKind::Resource, model.clone(), 3)
            .await
            .expect("res")[0]
            .0,
        VecOwner::Resource(r)
    );
    let missing = v
        .missing(VecOwnerKind::Original, model.clone(), 3, 0)
        .await
        .expect("missing");
    assert_eq!(
        missing,
        vec![(
            VecOwner::Original {
                entry: b.id,
                version: 1
            },
            "second".to_owned()
        )]
    );
    let rf = refinement(
        b.id,
        1,
        RefinementKind::Rephrase(RefineStyle::Clarify),
        RefinementStatus::Ok,
        "Second, refined.",
    );
    s.entries()
        .insert_refinement(rf.clone())
        .await
        .expect("refinement");
    let rej = refinement(
        b.id,
        1,
        RefinementKind::Gloss,
        RefinementStatus::Rejected,
        "no",
    );
    s.entries().insert_refinement(rej).await.expect("rejected");
    let missing = v
        .missing(VecOwnerKind::Refinement, model.clone(), 3, 0)
        .await
        .expect("missing");
    assert_eq!(
        missing,
        vec![(VecOwner::Refinement(rf.id), "Second, refined.".to_owned())]
    );
    v.put(
        VecOwner::Refinement(rf.id),
        model.clone(),
        3,
        vec![1.0; 3],
        2,
    )
    .await
    .expect("put");
    // Trashed entries' vectors are not loaded, and are deleted when the entry is purged.
    s.entries()
        .delete(a.id, cb_types::DeleteMode::SoftDelete)
        .await
        .expect("trash");
    assert!(
        v.load_all(VecOwnerKind::Original, model.clone(), 3)
            .await
            .expect("load")
            .is_empty()
    );
    s.entries()
        .purge_deleted_older_than(0)
        .await
        .expect("purge");
    assert_eq!(
        count(&s, "embeddings WHERE owner_kind = 'original'").await,
        0
    );
    assert_eq!(
        v.load_all(VecOwnerKind::Refinement, model.clone(), 3)
            .await
            .expect("load")
            .len(),
        1
    );
    // Malformed rows are skipped rather than failing the load.
    write(&s, |c| {
        c.execute(
            "INSERT INTO embeddings(owner_kind, owner_id, model, dims, vec, text_hash, created_at)
             VALUES ('original', x'00', 'embeddinggemma', 3, x'00', 0, 'x')",
            [],
        )
    })
    .await
    .expect("malformed");
    assert!(
        v.load_all(VecOwnerKind::Original, model, 3)
            .await
            .expect("load")
            .is_empty()
    );
}

#[tokio::test]
async fn stages_track_attempts_idempotency_and_resume() {
    let (s, _dir) = store();
    let e = add(&s, "staged").await;
    let st = s.stages();
    st.set(e.id, 1, Stage::Analyze, StageState::Pending, "k1".into())
        .await
        .expect("pending");
    st.set(
        e.id,
        1,
        Stage::Analyze,
        StageState::Running {
            progress: None,
            eta_s: None,
        },
        "k1".into(),
    )
    .await
    .expect("running");
    st.set(
        e.id,
        1,
        Stage::Retrieve,
        StageState::Waiting(WaitReason::Offline),
        "r1".into(),
    )
    .await
    .expect("waiting");
    st.set(e.id, 1, Stage::Embed, StageState::Done, "e1".into())
        .await
        .expect("done");
    let mut resumable = st.resumable().await.expect("resumable");
    resumable.sort_by_key(|(_, s)| *s);
    assert_eq!(
        resumable,
        vec![(e.id, Stage::Analyze), (e.id, Stage::Retrieve)]
    );
    assert!(st.is_done(e.id, Stage::Embed, "e1").await.expect("done"));
    assert!(
        !st.is_done(e.id, Stage::Embed, "e2")
            .await
            .expect("other key"),
        "a different idempotency key re-runs"
    );
    assert!(
        !st.is_done(e.id, Stage::Analyze, "k1")
            .await
            .expect("running")
    );
    st.set(
        e.id,
        1,
        Stage::Analyze,
        StageState::Degraded("fallback".into()),
        "k1".into(),
    )
    .await
    .expect("degraded");
    assert!(
        st.is_done(e.id, Stage::Analyze, "k1")
            .await
            .expect("degraded counts")
    );
    st.set(
        e.id,
        1,
        Stage::Analyze,
        StageState::Skipped("off".into()),
        "k1".into(),
    )
    .await
    .expect("skipped");
    assert!(
        !st.is_done(e.id, Stage::Analyze, "k1")
            .await
            .expect("skipped re-runs")
    );
    let views = st.get(e.id).await.expect("get");
    assert_eq!(
        views.iter().map(|v| v.stage).collect::<Vec<_>>(),
        vec![Stage::Embed, Stage::Analyze, Stage::Retrieve]
    );
    assert_eq!(views[1].state, StageState::Skipped("off".into()));
    let attempts = |stage: &'static str| {
        let s = s.clone();
        async move {
            super::read(&s, move |c| {
                c.query_row(
                    "SELECT attempts FROM stage_status WHERE stage = ?1",
                    [stage],
                    |r| r.get::<_, i64>(0),
                )
            })
            .await
        }
    };
    assert_eq!(attempts("analyze").await, 1);
    st.set(
        e.id,
        1,
        Stage::Analyze,
        StageState::Running {
            progress: None,
            eta_s: None,
        },
        "k1".into(),
    )
    .await
    .expect("again");
    st.set(
        e.id,
        1,
        Stage::Analyze,
        StageState::Running {
            progress: None,
            eta_s: None,
        },
        "k1".into(),
    )
    .await
    .expect("still");
    assert_eq!(attempts("analyze").await, 2, "entering running counts once");
    st.set(
        e.id,
        2,
        Stage::Analyze,
        StageState::Running {
            progress: None,
            eta_s: None,
        },
        "k2".into(),
    )
    .await
    .expect("v2");
    assert_eq!(
        attempts("analyze").await,
        1,
        "a new version starts counting again"
    );
    // Trashed entries do not resume.
    s.entries()
        .delete(e.id, cb_types::DeleteMode::SoftDelete)
        .await
        .expect("trash");
    assert!(st.resumable().await.expect("resumable").is_empty());
    assert_eq!(
        st.set(
            EntryId::new(),
            1,
            Stage::Embed,
            StageState::Done,
            "x".into()
        )
        .await,
        Err(StoreError::NotFound)
    );
}

#[tokio::test]
async fn query_log_is_newest_first() {
    let (s, _dir) = store();
    let e = add(&s, "logged").await;
    let q = |query: &str, trigger| QueryLogEntry {
        source: SourceId::Wikipedia,
        query: query.into(),
        trigger,
        sent_at: now(),
        results: Some(2),
        from_cache: false,
    };
    s.query_log()
        .append(Some(e.id), q("first", QueryTrigger::Enrichment))
        .await
        .expect("append");
    s.query_log()
        .append(Some(e.id), q("second", QueryTrigger::Provenance))
        .await
        .expect("append");
    s.query_log()
        .append(None, q("user search", QueryTrigger::UserSearch))
        .await
        .expect("no entry");
    let log = s.query_log().for_entry(e.id).await.expect("log");
    assert_eq!(
        log.iter().map(|l| l.query.as_str()).collect::<Vec<_>>(),
        vec!["second", "first"]
    );
    assert_eq!(
        log[1],
        q("first", QueryTrigger::Enrichment).clone_with_time(log[1].sent_at)
    );
    assert_eq!(
        s.query_log()
            .append(Some(EntryId::new()), q("x", QueryTrigger::Enrichment))
            .await,
        Err(StoreError::NotFound)
    );
    assert_eq!(count(&s, "query_log").await, 3);
}

trait WithTime {
    fn clone_with_time(&self, t: cb_types::Timestamp) -> Self;
}

impl WithTime for QueryLogEntry {
    fn clone_with_time(&self, t: cb_types::Timestamp) -> Self {
        Self {
            sent_at: t,
            ..self.clone()
        }
    }
}

#[tokio::test]
async fn idempotency_keys_are_unique() {
    let (s, _dir) = store();
    let c = super::capture("journaled once");
    s.entries()
        .create_from_capture(c, 99, EntryKind::Thought, "t".into())
        .await
        .expect("create");
    // The journal sequence is UNIQUE in the table itself, whatever the insert path.
    let dup = write(&s, |c| {
        c.execute(
            "INSERT INTO entries(id, kind, kind_prov, title, origin, journal_seq, cite_key, created_at, updated_at)
             VALUES (?1, 'thought', 'heuristic', 't', '{}', 99, 'unique-key', 'x', 'x')",
            [EntryId::new().blob()],
        )
    })
    .await;
    assert!(matches!(dup, Err(StoreError::Sqlite(m)) if m.contains("UNIQUE")));
    // Entry ids are unique too.
    let e = add(&s, "id").await;
    let id = e.id;
    let dup = write(&s, move |c| {
        c.execute(
            "INSERT INTO entries(id, kind, kind_prov, title, origin, cite_key, created_at, updated_at)
             VALUES (?1, 'thought', 'heuristic', 't', '{}', 'another-key', 'x', 'x')",
            [id.blob()],
        )
    })
    .await;
    assert!(dup.is_err());
    // Cite keys are unique ignoring case.
    let key = e.cite_key.to_uppercase();
    let dup = write(&s, move |c| {
        c.execute(
            "INSERT INTO entries(id, kind, kind_prov, title, origin, cite_key, created_at, updated_at)
             VALUES (?1, 'thought', 'heuristic', 't', '{}', ?2, 'x', 'x')",
            rusqlite::params![EntryId::new().blob(), key],
        )
    })
    .await;
    assert!(dup.is_err());
}

#[tokio::test]
async fn resources_upsert_dedupe_states_and_supersede() {
    let (s, _dir) = store();
    let e = add(&s, "sourced").await;
    let res = s.resources();
    let mut wiki = resource(
        "Virtue ethics",
        &["Wikipedia"],
        None,
        "https://en.wikipedia.org/wiki/Virtue_ethics",
    );
    wiki.kind = cb_types::ResourceKind::Encyclopedia;
    let mut sep = resource(
        "Virtue Ethics",
        &["Hursthouse"],
        Some(2022),
        "https://plato.stanford.edu/entries/ethics-virtue/",
    );
    sep.kind = cb_types::ResourceKind::Encyclopedia;
    sep.snippet = Some("y".repeat(400));
    sep.hits[0].source = SourceId::Sep;
    let run1 = RunId::new();
    let ids = res
        .upsert_ranked(
            e.id,
            run1,
            vec![
                ranked(wiki.clone(), SuggestionState::Suggested),
                ranked(sep.clone(), SuggestionState::Suggested),
            ],
        )
        .await
        .expect("run 1");
    assert_eq!(ids, vec![wiki.id, sep.id]);
    let got = res.get(sep.id).await.expect("get").expect("exists");
    assert_eq!(
        got.snippet.map(|s| s.chars().count()),
        Some(300),
        "SEP snippets are cut to 300 characters"
    );
    res.set_state(e.id, wiki.id, SuggestionState::Saved)
        .await
        .expect("save");
    assert_eq!(
        res.set_state(e.id, cb_types::ResourceId::new(), SuggestionState::Saved)
            .await,
        Err(StoreError::NotFound)
    );
    // The same work found again (same URL, new id) is deduplicated; run 2 drops the SEP suggestion.
    let mut wiki_again = wiki.clone();
    wiki_again.id = cb_types::ResourceId::new();
    wiki_again.hits[0].source = SourceId::OpenAlexSemantic;
    let ids = res
        .upsert_ranked(
            e.id,
            RunId::new(),
            vec![ranked(wiki_again, SuggestionState::Suggested)],
        )
        .await
        .expect("run 2");
    assert_eq!(ids, vec![wiki.id], "matched by URL to the stored resource");
    let shown = res.for_entry(e.id).await.expect("for entry");
    assert_eq!(
        shown.len(),
        1,
        "the untouched suggestion of the older run is superseded"
    );
    assert_eq!(
        shown[0].state,
        SuggestionState::Saved,
        "the user's choice survives a new run"
    );
    assert_eq!(
        shown[0].resource.hits.len(),
        2,
        "hits from both sources are merged"
    );
    let sm = s.entries().summary(e.id).await.expect("s").expect("e");
    assert_eq!((sm.resources, sm.saved_resources), (1, 1));
    assert!(
        res.get(cb_types::ResourceId::new())
            .await
            .expect("get")
            .is_none()
    );
    assert_eq!(
        res.upsert_ranked(EntryId::new(), RunId::new(), vec![])
            .await,
        Err(StoreError::NotFound)
    );
}
