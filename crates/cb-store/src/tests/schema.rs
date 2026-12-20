//! Schema guarantees: pragmas, CHECK lists vs enums, CHECK constraints, append-only and immutability triggers,
//! migrations of fixture databases, newer-schema refusal, backups.

use std::collections::BTreeSet;

use cb_types::{
    AttributionStatus, AuthorBasis, CollectionKind, DocId, EntryKind, EntryStatus, InsertFormat,
    InsertKind, InsertPayload, InsertTarget, InsightKind, LinkKind, Provenance, QueryTrigger,
    RefineStyle, RefinementId, RefinementKind, RefinementStatus, SourceId, SuggestionState,
    TurnRole, TurnStatus,
};
use rusqlite::Connection;

use super::{add, count, read, store, write};
use crate::db::{IdBlob, enum_str};
use crate::migrate::{HEAD, MIGRATIONS, user_version};
use crate::{Store, StoreError, StoreOptions};

#[tokio::test]
async fn mmap_size_is_never_set() {
    let (s, _dir) = store();
    let reader: i64 = read(&s, |c| c.query_row("PRAGMA mmap_size", [], |r| r.get(0))).await;
    assert_eq!(reader, 0, "reader connections never map the database");
    let writer: i64 = s
        .write_raw("test", |c| {
            c.query_row("PRAGMA mmap_size", [], |r| r.get(0))
                .map_err(crate::db::sql_err)
        })
        .await
        .expect("pragma");
    assert_eq!(writer, 0, "the writer never maps the database");
    let (journal, sync, fk): (String, i64, i64) = s
        .write_raw("test", |c| {
            let pragmas = || -> rusqlite::Result<(String, i64, i64)> {
                let j = c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
                let s = c.query_row("PRAGMA synchronous", [], |r| r.get(0))?;
                let f = c.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
                Ok((j, s, f))
            };
            pragmas().map_err(crate::db::sql_err)
        })
        .await
        .expect("pragmas");
    assert_eq!(journal, "wal");
    assert_eq!(sync, 2, "synchronous=FULL");
    assert_eq!(fk, 1);
    let source = include_str!("../db.rs");
    assert!(!source.contains("mmap_size\""), "no code sets mmap_size");
}

/// The values listed in `CHECK (col IN (...))` for `table.col`, read from the live schema.
fn check_list(conn: &Connection, table: &str, col: &str) -> BTreeSet<String> {
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |r| r.get(0),
        )
        .expect("table sql");
    let needle = format!("CHECK ({col} IN (");
    let start = sql
        .find(&needle)
        .unwrap_or_else(|| panic!("no CHECK list for {table}.{col}"))
        + needle.len();
    let end = start + sql[start..].find(')').expect("end of list");
    sql[start..end]
        .split(',')
        .map(|v| v.trim().trim_matches('\'').to_owned())
        .collect()
}

fn strings<T: serde::Serialize>(all: &[T]) -> BTreeSet<String> {
    all.iter()
        .map(|v| enum_str(v).expect("unit variant"))
        .collect()
}

fn set(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[tokio::test]
async fn check_lists_match_enums_both_directions() {
    let (s, _dir) = store();
    read(&s, |c| {
        let cases: Vec<(&str, &str, BTreeSet<String>)> = vec![
            ("entries", "kind", strings(&EntryKind::ALL)),
            ("entries", "insight_kind", strings(&InsightKind::ALL)),
            ("entries", "kind_prov", strings(&Provenance::ALL)),
            ("entries", "title_prov", strings(&Provenance::ALL)),
            (
                "entries",
                "headline",
                set(&["auto", "original", "refinement"]),
            ),
            ("entries", "status", strings(&EntryStatus::ALL)),
            ("entry_originals", "author", set(&["user", "model"])),
            (
                "refinements",
                "kind",
                [
                    RefinementKind::Rephrase(RefineStyle::Clarify),
                    RefinementKind::Gloss,
                    RefinementKind::UserEdit,
                    RefinementKind::Distilled,
                ]
                .iter()
                .map(|k| k.tag().to_owned())
                .collect(),
            ),
            ("refinements", "style", strings(&RefineStyle::ALL)),
            ("refinements", "status", strings(&RefinementStatus::ALL)),
            ("entry_tags", "prov", set(&["user", "model"])),
            (
                "entry_resources",
                "state",
                strings(&[
                    SuggestionState::Suggested,
                    SuggestionState::Saved,
                    SuggestionState::Dismissed,
                ])
                .into_iter()
                .chain(["superseded".to_owned()])
                .collect(),
            ),
            (
                "quote_attributions",
                "status",
                strings(&AttributionStatus::ALL),
            ),
            (
                "quote_attributions",
                "author_basis",
                strings(&AuthorBasis::ALL),
            ),
            ("entry_links", "kind", strings(&LinkKind::ALL)),
            ("query_log", "trigger", strings(&QueryTrigger::ALL)),
            (
                "collections",
                "kind",
                CollectionKind::ALL
                    .iter()
                    .map(|k| k.tag().to_owned())
                    .collect(),
            ),
            ("dialogue_turns", "role", strings(&TurnRole::ALL)),
            ("dialogue_turns", "status", strings(&TurnStatus::ALL)),
            ("doc_citations", "insert_kind", strings(&InsertKind::ALL)),
        ];
        for (table, col, want) in cases {
            let have = check_list(c, table, col);
            let missing: Vec<_> = want.difference(&have).collect();
            let extra: Vec<_> = have.difference(&want).collect();
            assert!(
                missing.is_empty(),
                "{table}.{col}: enum values not allowed by the CHECK: {missing:?}"
            );
            assert!(
                extra.is_empty(),
                "{table}.{col}: CHECK values with no enum variant: {extra:?}"
            );
        }
        // The Provenance values allowed on tags are exactly the two a tag can have.
        assert_eq!(LinkKind::ALL.len(), 10);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn every_link_kind_round_trips() {
    let (s, _dir) = store();
    let src = add(&s, "source note").await;
    let mut links = Vec::new();
    let mut dsts = Vec::new();
    for (i, kind) in LinkKind::ALL.iter().enumerate() {
        let d = add(&s, &format!("destination {i}")).await;
        dsts.push(d.id);
        links.push((d.id, *kind, 0.5 + i as f32 / 100.0));
    }
    s.entries()
        .put_links(src.id, links.clone())
        .await
        .expect("links");
    let got = s.entries().links(src.id).await.expect("read links");
    let kinds: BTreeSet<String> = got
        .iter()
        .map(|r| enum_str(&r.kind).expect("kind"))
        .collect();
    assert_eq!(
        kinds,
        strings(&LinkKind::ALL),
        "every kind is stored and read back"
    );
    for (dst, kind, score) in links {
        let r = got.iter().find(|r| r.id == dst).expect("link present");
        assert_eq!(r.kind, kind);
        assert!((r.score - score).abs() < 1e-6);
    }
    // Backlinks: each destination sees the source.
    let back = s.entries().links(dsts[0]).await.expect("backlinks");
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].id, src.id);
}

#[tokio::test]
async fn every_insert_kind_round_trips() {
    let (s, _dir) = store();
    let e = add(&s, "a note to insert").await;
    let doc = s
        .docs()
        .upsert(r"C:\lib\essay.md".into(), "Essay".into(), 10)
        .await
        .expect("doc");
    for format in InsertFormat::ALL {
        s.docs()
            .record_citation(
                doc.id,
                InsertPayload {
                    target: InsertTarget::Entry(e.id),
                    format,
                    text: "inserted paragraph".into(),
                    cite_key: Some(e.cite_key.clone()),
                    footnote_definition: None,
                    warning: None,
                },
            )
            .await
            .expect("record");
    }
    let kinds: BTreeSet<String> = read(&s, |c| {
        let mut st = c.prepare("SELECT insert_kind FROM doc_citations")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    })
    .await;
    assert_eq!(kinds, strings(&InsertKind::ALL));
    let detail = s
        .entries()
        .detail(e.id)
        .await
        .expect("detail")
        .expect("exists");
    let placed: BTreeSet<String> = detail
        .placements
        .iter()
        .map(|p| enum_str(&p.kind).expect("kind"))
        .collect();
    assert_eq!(placed, strings(&InsertKind::ALL));
    assert_eq!(
        detail.summary.placed_in_docs, 1,
        "one document, however many uses"
    );
}

#[tokio::test]
async fn check_constraints_reject_bad_rows() {
    let (s, _dir) = store();
    // SEP / IEP snippets are capped at 300 characters.
    let long = "x".repeat(301);
    let insert = |source: &'static str, snippet: String| {
        let s = s.clone();
        async move {
            write(&s, move |c| {
                c.execute(
                    "INSERT INTO resources(id, dedupe_key, kind, title, url, snippet, first_seen, refreshed_at, primary_source)
                     VALUES (?1, ?2, 'encyclopedia', 't', 'u', ?3, 'x', 'x', ?4)",
                    rusqlite::params![
                        cb_types::ResourceId::new().blob(),
                        uuid::Uuid::now_v7().to_string(),
                        snippet,
                        source
                    ],
                )
            })
            .await
        }
    };
    assert!(
        matches!(insert("sep", long.clone()).await, Err(StoreError::Sqlite(m)) if m.contains("CHECK"))
    );
    assert!(matches!(
        insert("iep", long.clone()).await,
        Err(StoreError::Sqlite(_))
    ));
    insert("sep", "x".repeat(300))
        .await
        .expect("300 is allowed");
    insert("open_alex", long)
        .await
        .expect("other sources keep long snippets");

    // source_cache.body must be a JSON array.
    let cache = s.cache();
    let ttl = std::time::Duration::from_secs(60);
    assert!(
        cache
            .put(SourceId::Wikipedia, "k".into(), b"{}".to_vec(), ttl)
            .await
            .is_err()
    );
    assert!(
        cache
            .put(SourceId::Wikipedia, "k".into(), b"not json".to_vec(), ttl)
            .await
            .is_err()
    );
    assert!(
        cache
            .put(SourceId::Wikipedia, "k".into(), vec![0xff, 0xfe], ttl)
            .await
            .is_err()
    );
    cache
        .put(SourceId::Wikipedia, "k".into(), b"[]".to_vec(), ttl)
        .await
        .expect("array");

    // Enumerated columns reject unknown values, including the distilled refinement kind's neighbours.
    let e = add(&s, "a refinement target").await;
    let id = e.id;
    let bad = write(&s, move |c| {
        c.execute(
            "INSERT INTO refinements(id, entry_id, original_version, kind, text, status, created_at)
             VALUES (?1, ?2, 1, 'summary', 't', 'ok', 'x')",
            rusqlite::params![RefinementId::new().blob(), id.blob()],
        )
    })
    .await;
    assert!(matches!(bad, Err(StoreError::Sqlite(m)) if m.contains("CHECK")));
    write(&s, move |c| {
        c.execute(
            "INSERT INTO refinements(id, entry_id, original_version, kind, text, status, created_at)
             VALUES (?1, ?2, 1, 'distilled', 't', 'ok', 'x')",
            rusqlite::params![RefinementId::new().blob(), id.blob()],
        )
    })
    .await
    .expect("distilled is a refinement kind");
    // A refinement must refine an existing original version.
    let orphan = write(&s, move |c| {
        c.execute(
            "INSERT INTO refinements(id, entry_id, original_version, kind, text, status, created_at)
             VALUES (?1, ?2, 7, 'gloss', 't', 'ok', 'x')",
            rusqlite::params![RefinementId::new().blob(), id.blob()],
        )
    })
    .await;
    assert!(orphan.is_err(), "composite foreign key to entry_originals");
    let bad_link = write(&s, move |c| {
        c.execute(
            "INSERT INTO entry_links(src, dst, kind, score, created_at) VALUES (?1, ?1, 'cites', 1, 'x')",
            [id.blob()],
        )
    })
    .await;
    assert!(bad_link.is_err());
}

#[tokio::test]
async fn originals_are_append_only_and_refinements_immutable() {
    let (s, _dir) = store();
    let e = add(&s, "the first words").await;
    let id = e.id;
    let upd = write(&s, move |c| {
        c.execute(
            "UPDATE entry_originals SET text = 'changed' WHERE entry_id = ?1",
            [id.blob()],
        )
    })
    .await;
    assert_eq!(upd, Err(StoreError::Immutable));
    let del = write(&s, move |c| {
        c.execute(
            "DELETE FROM entry_originals WHERE entry_id = ?1",
            [id.blob()],
        )
    })
    .await;
    assert_eq!(
        del,
        Err(StoreError::Immutable),
        "originals of a live entry are never deleted"
    );
    let rid = RefinementId::new();
    s.entries()
        .insert_refinement(cb_types::Refinement {
            id: rid,
            entry: id,
            original_version: 1,
            kind: RefinementKind::Gloss,
            text: "a gloss".into(),
            provenance: None,
            faith: None,
            status: RefinementStatus::Ok,
            created_at: crate::db::now(),
        })
        .await
        .expect("refinement");
    let upd = write(&s, move |c| {
        c.execute(
            "UPDATE refinements SET status = 'rejected' WHERE id = ?1",
            [rid.blob()],
        )
    })
    .await;
    assert_eq!(upd, Err(StoreError::Immutable));
    // The originals still read back unchanged, and a purge (the only way originals go) works.
    let o = s.entries().originals(id).await.expect("originals");
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].text, "the first words");
    s.entries()
        .delete(id, cb_types::DeleteMode::SoftDelete)
        .await
        .expect("trash");
    assert_eq!(
        s.entries()
            .purge_deleted_older_than(0)
            .await
            .expect("purge"),
        1
    );
    assert_eq!(count(&s, "entry_originals").await, 0);
    assert_eq!(count(&s, "refinements").await, 0);
}

#[tokio::test]
async fn a_database_from_a_newer_version_is_refused_untouched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("commonbook.sqlite3");
    {
        let c = Connection::open(&path).expect("open");
        c.execute_batch("CREATE TABLE future(x); PRAGMA user_version = 99;")
            .expect("future db");
    }
    let before = std::fs::read(&path).expect("read");
    let err = Store::open(&path, StoreOptions::default()).expect_err("refused");
    assert_eq!(
        err,
        StoreError::NewerSchema {
            found: 99,
            supported: HEAD
        }
    );
    assert_eq!(std::fs::read(&path).expect("read"), before, "not modified");
    assert!(!dir.path().join("commonbook.sqlite3-wal").exists());
}

/// A version-1 database with data in every table the store's own migration touches.
fn v1_fixture(path: &std::path::Path) -> (cb_types::EntryId, cb_types::EntryId) {
    let c = Connection::open(path).expect("open");
    c.execute_batch(MIGRATIONS[0].sql).expect("v1 schema");
    c.pragma_update(None, "user_version", 1).expect("v1");
    let a = cb_types::EntryId::new();
    let b = cb_types::EntryId::new();
    let now = "2026-12-01T10:00:00.000000000Z";
    for (id, title, key) in [(a, "Zeta Ünïcode Title", "zeta"), (b, "alpha", "alpha")] {
        c.execute(
            "INSERT INTO entries(id, kind, kind_prov, title, origin, stated_author, cite_key, created_at, updated_at)
             VALUES (?1, 'thought', 'heuristic', ?2, '{\"type\":\"quick_capture\"}', 'Seneca', ?3, ?4, ?4)",
            rusqlite::params![id.blob(), title, key, now],
        )
        .expect("entry");
        c.execute(
            "INSERT INTO entry_originals(entry_id, version, text, created_at) VALUES (?1, 1, ?2, ?3)",
            rusqlite::params![id.blob(), format!("text of {title}"), now],
        )
        .expect("original");
    }
    c.execute(
        "INSERT INTO tags(id, name, created_at) VALUES (1, 'Stoicism', ?1)",
        [now],
    )
    .expect("tag");
    c.execute(
        "INSERT INTO entry_tags(entry_id, tag_id, prov) VALUES (?1, 1, 'user')",
        [a.blob()],
    )
    .expect("tag");
    let r = cb_types::ResourceId::new();
    c.execute(
        "INSERT INTO resources(id, dedupe_key, kind, title, url, first_seen, refreshed_at, primary_source)
         VALUES (?1, 'url:x', 'paper', 'Paper', 'https://x', ?2, ?2, 'open_alex')",
        rusqlite::params![r.blob(), now],
    )
    .expect("resource");
    c.execute(
        "INSERT INTO entry_resources(entry_id, resource_id, run_id, score, rank, state, updated_at)
         VALUES (?1, ?2, ?3, 0.5, 0, 'saved', ?4)",
        rusqlite::params![a.blob(), r.blob(), [0u8; 16], now],
    )
    .expect("entry resource");
    let d = DocId::new();
    c.execute(
        "INSERT INTO documents(id, path, title, created_at, updated_at) VALUES (?1, 'C:\\e.md', 'E', ?2, ?2)",
        rusqlite::params![d.blob(), now],
    )
    .expect("doc");
    c.execute(
        "INSERT INTO doc_citations(doc_id, entry_id, insert_kind, inserted_at) VALUES (?1, ?2, 'link', ?3)",
        rusqlite::params![d.blob(), a.blob(), now],
    )
    .expect("citation");
    c.execute(
        "INSERT INTO dialogues(id, mode, title, seed_kind, seed_entry, seed_text, system_prompt, created_at, updated_at)
         VALUES (?1, 'socratic', 'Old dialogue', 'entry', ?2, 'seed', 'sys', ?3, ?3)",
        rusqlite::params![cb_types::DialogueId::new().blob(), a.blob(), now],
    )
    .expect("dialogue");
    (a, b)
}

#[tokio::test]
async fn every_fixture_database_migrates_to_head() {
    // Fixture 0: a new, empty file.
    let dir = tempfile::tempdir().expect("tempdir");
    let fresh = dir.path().join("fresh.sqlite3");
    std::fs::write(&fresh, b"").expect("empty file");
    let s = Store::open(&fresh, StoreOptions::default()).expect("open empty");
    assert_eq!(s.read(user_version).await.expect("version"), HEAD);
    s.close(std::time::Duration::from_secs(10))
        .await
        .expect("close");
    assert!(
        !dir.path().join("backups").exists(),
        "nothing to back up in an empty database"
    );

    // Fixture 1: a populated version-1 database.
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("commonbook.sqlite3");
    let (a, b) = v1_fixture(&path);
    let s = Store::open(&path, StoreOptions::default()).expect("migrate v1");
    let backup = dir.path().join("backups").join("pre-migration-v1.sqlite3");
    assert!(backup.exists(), "pre-migration copy");
    {
        let c = Connection::open(&backup).expect("backup opens");
        assert_eq!(
            user_version(&c).expect("version"),
            1,
            "the copy is the database before migrating"
        );
        let n: i64 = c
            .query_row("SELECT count(*) FROM entries", [], |r| r.get(0))
            .expect("count");
        assert_eq!(n, 2);
    }
    let sa = s.entries().summary(a).await.expect("summary").expect("a");
    assert_eq!(sa.resources, 1, "n_sources backfilled");
    assert_eq!(sa.saved_resources, 1);
    assert_eq!(sa.placed_in_docs, 1, "n_used backfilled");
    assert_eq!(sa.cite_key, "zeta");
    let keys: (String, Option<String>, Option<String>) = read(&s, move |c| {
        c.query_row(
            "SELECT title_fold, author_fold, tag_first FROM entries WHERE id = ?1",
            [a.blob()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    })
    .await;
    assert_eq!(
        keys,
        (
            "zeta ünïcode title".into(),
            Some("seneca".into()),
            Some("stoicism".into())
        )
    );
    let page = s
        .entries()
        .query(cb_types::EntryQuery {
            sort: cb_types::EntrySort::Title,
            dir: cb_types::SortDir::Asc,
            ..Default::default()
        })
        .await
        .expect("query");
    let ids: Vec<_> = page.items.iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![b, a]);
    // The pre-v2 dialogue loads with its seed rebuilt from the seed_* columns.
    let list = s
        .dialogues()
        .list(cb_types::DialogueQuery {
            text: None,
            include_archived: true,
            offset: 0,
            limit: 0,
        })
        .await
        .expect("dialogues");
    let rec = s
        .dialogues()
        .load(list.items[0].id)
        .await
        .expect("load")
        .expect("exists");
    assert_eq!(rec.seed, cb_types::Seed::Entry(a));
    // New writes work on the migrated database.
    let c = add(&s, "after migration").await;
    assert!(s.entries().summary(c.id).await.expect("summary").is_some());
    s.close(std::time::Duration::from_secs(10))
        .await
        .expect("close");
    // Reopening at head neither migrates nor backs up again.
    let s = Store::open(&path, StoreOptions::default()).expect("reopen");
    s.close(std::time::Duration::from_secs(10))
        .await
        .expect("close");
    let backups = std::fs::read_dir(dir.path().join("backups"))
        .expect("dir")
        .count();
    assert_eq!(backups, 1);
}

/// The program's own error text used to be stored as the reply; what the model wrote stays where it is.
#[test]
fn migration_4_takes_error_text_out_of_the_conversation() {
    let c = Connection::open_in_memory().expect("open");
    for m in MIGRATIONS.iter().take(3) {
        // Comparison keys and sort keys are filled in Rust; this test does not need them.
        c.execute_batch(m.sql).expect("migrate");
    }
    c.execute_batch(
        "INSERT INTO dialogues(id, mode, title, seed_kind, system_prompt, created_at, updated_at)
           VALUES (x'01', 'open', 't', 'none', '', 'x', 'x');
         INSERT INTO dialogue_turns(id, dialogue_id, n, role, content, sent_content, mode, status, created_at) VALUES
           (x'11', x'01', 1, 'user', 'Ollama error: is what I typed', '', 'open', 'complete', 'x'),
           (x'12', x'01', 2, 'assistant', 'Ollama error: Ollama did not answer in time', '', 'open', 'failed', 'x'),
           (x'13', x'01', 3, 'assistant', 'Half a reply', '', 'open', 'failed', 'x');",
    )
    .expect("rows");
    c.execute_batch(MIGRATIONS[3].sql).expect("migration 4");
    let rows: Vec<(String, Option<String>)> = c
        .prepare("SELECT content, problem FROM dialogue_turns ORDER BY n")
        .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .expect("rows");
    assert_eq!(
        rows,
        vec![
            ("Ollama error: is what I typed".into(), None),
            (String::new(), Some("The reply could not be finished.".into())),
            ("Half a reply".into(), None),
        ]
    );
}

#[tokio::test]
async fn backup_to_writes_a_consistent_copy() {
    let (s, dir) = store();
    for i in 0..5 {
        add(&s, &format!("note number {i}")).await;
    }
    let target = dir.path().join("backups").join("daily.sqlite3");
    s.maint().backup_to(target.clone()).await.expect("backup");
    s.maint().optimize().await.expect("optimize");
    assert!(target.exists());
    assert!(
        !dir.path()
            .join("backups")
            .join("daily.sqlite3.tmp")
            .exists()
    );
    let c = Connection::open(&target).expect("open backup");
    let n: i64 = c
        .query_row("SELECT count(*) FROM entries", [], |r| r.get(0))
        .expect("count");
    assert_eq!(n, 5);
    assert_eq!(user_version(&c).expect("version"), HEAD);
    // Nothing may hold the old copy open while it is replaced (Windows refuses to replace an open file).
    drop(c);
    // Backing up again replaces the file.
    add(&s, "one more").await;
    s.maint()
        .backup_to(target.clone())
        .await
        .expect("backup again");
    let c = Connection::open(&target).expect("open backup");
    let n: i64 = c
        .query_row("SELECT count(*) FROM entries", [], |r| r.get(0))
        .expect("count");
    assert_eq!(n, 6);
}

#[tokio::test]
async fn backlinks_use_the_dst_index() {
    let (s, _dir) = store();
    let plan: Vec<String> = read(&s, |c| {
        let mut st = c.prepare(&format!(
            "EXPLAIN QUERY PLAN {}",
            crate::repo::entries_links_sql()
        ))?;
        let rows = st.query_map([[0u8; 16]], |r| r.get::<_, String>(3))?;
        rows.collect()
    })
    .await;
    assert!(
        plan.iter().any(|l| l.contains("entry_links_dst")),
        "backlinks must be served by entry_links_dst: {plan:?}"
    );
}

/// Step 11: the summaries of paragraphs were taken out of the program. The writer's own lines go with them, and nothing
/// else that stands beside an essay does.
#[tokio::test]
async fn the_lines_of_paragraphs_go_and_the_remarks_stay() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("ten.sqlite3");
    let s = Store::open(&db, StoreOptions::default()).expect("open");
    let doc = s.docs().upsert(r"C:\lib\On time.md".into(), "On time".into(), 100).await.expect("doc").id;
    for (text, place) in [("Say more.", 0), ("What time is.", 1)] {
        let it = cb_types::Beside::new(doc, cb_types::BesideKind::Remark, text.into(), None, place);
        s.docs().keep_beside(it).await.expect("kept");
    }
    write(&s, |c| {
        c.execute("UPDATE beside SET kind = 'line' WHERE text = 'What time is.'", [])?;
        c.execute_batch(
            "CREATE TABLE paragraph_lines (doc_id BLOB NOT NULL, hash INTEGER NOT NULL, line TEXT NOT NULL,
             PRIMARY KEY (doc_id, hash)) WITHOUT ROWID;",
        )?;
        // The tables of the steps after 11 go too: bringing it up makes them again. A later step adds its own here.
        c.execute_batch("DROP TABLE where_stopped;")?;
        c.pragma_update(None, "user_version", 10)
    })
    .await
    .expect("back to version 10");
    s.close(std::time::Duration::from_secs(10)).await.expect("close");

    let s = Store::open(&db, StoreOptions::default()).expect("brought up");
    assert_eq!(s.read(user_version).await.expect("version"), HEAD);
    let kept = s.docs().beside(doc).await.expect("what stands beside it");
    assert_eq!(kept.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["Say more."]);
    let tables: i64 =
        read(&s, |c| c.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'paragraph_lines'", [], |r| r.get(0))).await;
    assert_eq!(tables, 0);
}
