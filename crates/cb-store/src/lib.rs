//! The SQLite store: migrations, a supervised writer thread plus a reader pool connected by `async_channel`, the
//! repositories, the capture journal, the CaptureBar draft and the FTS5 sanitizer (DESIGN §4.4, §5.1).
//!
//! [`Store`] is a cheap, cloneable handle; each repository ([`Entries`], [`Resources`], [`Stages`],
//! [`SourceCacheRepo`], [`Vectors`], [`Dialogues`], [`Docs`], [`Search`], [`Audit`], [`Maintenance`],
//! [`QueryLogRepo`], [`Collections`], [`Catalog`], [`AppMeta`]) is a borrowed view obtained from it. Every async
//! method completes on any executor; its future is `Send`. [`CaptureJournal`] and [`DraftStore`] do blocking file
//! I/O and return `io::Result`. Feature `test-util` adds `Store::open_temp` for dependents' tests.

mod copy;
mod db;
mod draft;
mod error;
pub mod fts;
mod import;
mod journal;
mod migrate;
mod reader;
mod repo;
mod store;
#[cfg(test)]
mod tests;
mod writer;

pub use copy::{CopiedDatabase, copy_database};
pub use draft::DraftStore;
pub use error::StoreError;
pub use import::{Added, prepare_import};
pub use journal::CaptureJournal;
pub use migrate::refuse_newer;
pub use repo::{
    AppMeta, Audit, Catalog, CitationRef, Collections, CourseRow, DialogueMetaPatch, DialogueRecord,
    Books, Dialogues, Docs, Entries, FoundDoc, Lessons, ListedDoc, Maintenance, NewDialogue, QueryLogRepo, ReadingList, Resources, Search, Shared,
    SourceCacheRepo, Stages, StoredWork, VecOwner, VecOwnerKind, Vectors,
};
pub use store::{Store, StoreOptions};

/// Compile-time checks of the contract that dependents rely on: the handles are thread-safe and every repository
/// future is `Send` (cb-core, cb-enrich, cb-dialogue and cb-semantic await them inside tokio tasks). Nothing here runs
/// a store method.
#[cfg(test)]
mod contract_tests {
    use std::future::Future;
    use std::time::Duration;

    use super::*;

    /// A value of any type, for type-checking calls that are never executed.
    fn val<T>() -> T {
        unreachable!("compile-time contract check only")
    }

    fn send<F: Future + Send>(_: F) {}

    fn futures_are_send(s: &Store) {
        send(s.close(Duration::ZERO));

        let e = s.entries();
        send(e.create(val(), val(), val()));
        send(e.add_original(val(), val(), val()));
        send(e.originals(val()));
        send(e.insert_refinement(val()));
        send(e.set_display_refinement(val(), val()));
        send(e.put_analysis(val(), val()));
        send(e.latest_analysis(val()));
        send(e.apply_model_metadata(val(), val()));
        send(e.patch(val(), val()));
        send(e.set_status(val(), val()));
        send(e.put_attribution(val(), val()));
        send(e.put_links(val(), val()));
        send(e.links(val()));
        send(e.summary(val()));
        send(e.detail(val()));
        send(e.query(val()));
        send(e.facets(val()));
        send(e.resolve_cite_key(val()));
        send(e.tag_vocabulary(val()));
        send(e.blocked_tags(val()));
        send(e.delete(val(), val()));
        send(e.purge_deleted_older_than(val()));
        send(e.trashed());
        send(e.purge(val()));
        send(e.create_from_capture(val(), val(), val(), val()));
        send(e.set_headline(val(), val()));
        send(e.same_normalized_text(val()));
        send(e.merge(val(), val()));
        send(e.touch_seen(val()));
        send(e.count_llm_calls(val(), val()));
        send(e.create_insight(val()));

        let r = s.resources();
        send(r.upsert_ranked(val(), val(), val()));
        send(r.for_entry(val()));
        send(r.set_state(val(), val(), val()));
        send(r.cite_key(val(), val()));
        send(r.get(val()));

        let st = s.stages();
        send(st.set(val(), val(), val(), val(), val()));
        send(st.get(val()));
        send(st.is_done(val(), val(), val()));
        send(st.resumable());

        let c = s.cache();
        send(c.get(val(), val()));
        send(c.put(val(), val(), val(), val()));
        send(c.record_spend(val(), val(), val()));
        send(c.budget_today(val()));
        send(c.gc());

        let v = s.vectors();
        send(v.put(val(), val(), val(), val(), val()));
        send(v.load_all(val(), val(), val()));
        send(v.missing(val(), val(), val(), val()));

        let d = s.dialogues();
        send(d.create(val()));
        send(d.load(val()));
        send(d.append_turn(val(), val()));
        send(d.checkpoint_turn(val(), val(), val()));
        send(d.finish_turn(val(), val(), val(), val(), val(), val()));
        send(d.reopen_turn(val()));
        send(d.trash(val()));
        send(d.restore(val()));
        send(d.trashed());
        send(d.purge(val()));
        send(d.supersede(val(), val(), val()));
        send(d.update_meta(val(), val()));
        send(d.save_state(val(), val(), val()));
        send(d.save_ledger(val(), val(), val()));
        send(d.set_system_prompt(val(), val(), val(), val()));
        send(d.list(val()));
        send(d.repair_interrupted());

        let doc = s.docs();
        send(doc.upsert(val(), val(), val()));
        send(doc.by_path(val()));
        send(doc.by_id(val()));
        send(doc.move_path(val(), val()));
        send(doc.forget_path(val()));
        send(doc.touch_opened(val()));
        send(doc.recent(val()));
        send(doc.forget_recent(val()));
        send(doc.snapshot_text(val(), val()));
        send(doc.index_text(val(), val(), val()));
        send(doc.snapshot(val(), val(), val()));
        send(doc.snapshots(val()));
        send(doc.record_citation(val(), val()));
        send(doc.reconcile_citations(val(), val()));
        send(doc.note_texts(val()));

        let se = s.search();
        send(se.everything(val(), val()));
        send(se.entries_bm25(val(), val()));
        send(se.idf(val()));

        send(s.audit().record(val()));
        send(s.maint().backup_to(val()));
        send(s.maint().optimize());

        let q = s.query_log();
        send(q.append(val(), val()));
        send(q.for_entry(val()));

        let co = s.collections();
        send(co.list());
        send(co.create(val(), val()));
        send(co.rename(val(), val()));
        send(co.remove(val()));
        send(co.add(val(), val()));
        send(co.remove_entry(val(), val()));
        send(co.reorder(val(), val(), val()));
        send(co.folio_for_doc(val()));

        let ca = s.catalog();
        send(ca.replace_all(val()));
        send(ca.search(val(), val()));
        send(ca.count());

        let m = s.meta();
        send(m.get(val()));
        send(m.set(val(), val()));
    }

    #[test]
    fn handles_are_thread_safe_and_futures_send() {
        fn shared<T: Send + Sync + Clone + 'static>() {}
        fn owned<T: Send + 'static>() {}
        shared::<Store>();
        shared::<StoreOptions>();
        shared::<StoreError>();
        shared::<DraftStore>();
        shared::<VecOwner>();
        shared::<NewDialogue>();
        shared::<DialogueRecord>();
        shared::<CitationRef>();
        owned::<CaptureJournal>();
        let _: fn(&Store) = futures_are_send;
    }

    #[test]
    fn store_options_default_matches_design() {
        let o = StoreOptions::default();
        assert_eq!(o.readers, 2);
        assert_eq!(o.busy_timeout, Duration::from_millis(5000));
        assert!(o.synchronous_full);
    }

    #[test]
    fn snippet_markers_are_private_use() {
        assert_eq!(fts::SNIPPET_START, '\u{E000}');
        assert_eq!(fts::SNIPPET_END, '\u{E001}');
    }

    #[test]
    fn vec_owner_kind_covers_every_owner() {
        let owners = [
            VecOwner::Original {
                entry: cb_types::EntryId::new(),
                version: 1,
            },
            VecOwner::Refinement(cb_types::RefinementId::new()),
            VecOwner::Resource(cb_types::ResourceId::new()),
            VecOwner::Tag("stoicism".to_owned()),
        ];
        let kinds: Vec<VecOwnerKind> = owners.iter().map(VecOwner::kind).collect();
        assert_eq!(kinds, VecOwnerKind::ALL);
    }
}
