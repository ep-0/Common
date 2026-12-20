//! The protocol conformance suite (feature `conformance`), run against both FakeCore and the real cb-core (backed by
//! FakeOllama and FakeScholar) (DESIGN §4.16, §12).
//!
//! Owned by the `api-fake` unit (§13). Runtime-neutral: the suite only awaits `Pending` and `StreamHandle`, and its
//! timeouts use one shared timer thread, so it runs under `futures::executor::block_on`, gpui or tokio alike.
//!
//! What the harness must provide: a running core whose event stream has not been taken by anyone else (the suite
//! subscribes once), a writable library, Ollama answering (calibration, rewrites and dialogue) with `qwen3.8:27b`
//! listed as installed (the advisor case), the network not in Offline mode (sources), dialogue replies that stream
//! for longer than a call round trip (the Busy case), and one `CoreEvent::Question` raised within about 10 s of the
//! suite starting and still open when the last case runs (it answers it). Best is the lifecycle gate's question about
//! a foreign copy of the model rewrites run on, so the rewrite that case asks for waits on it. Every case makes its
//! own entries, documents and dialogues, marked with a token unique to the run, and restores the settings it changes
//! (and `run_all` puts back any it could not), so the suite can run against a core that already holds data.

mod cases;
mod lessons;
mod support;

use std::sync::Arc;
use std::time::Duration;

use crate::CoreApi;

/// Upper bound for one case (its calls and the background work it waits for).
const CASE_LIMIT: Duration = Duration::from_secs(60);

/// Runs every case and returns `(case name, outcome)` for each, in a fixed order.
///
/// Cases include: rename/move/trash keep the DocId and emit DocMoved; save_doc_as moves the DocId; recent_docs orders
/// by last open; resolve_recovery(Discard) makes recovery_items() empty; update_secrets never echoes key values; every
/// InsertFormat yields the right InsertKind and a verbatim quote; send_turn while streaming returns a Busy error;
/// answer_question resumes the waiting job (a rewrite asked for while the question is open is not left waiting once
/// it is answered); retry of an unknown JobId fails cleanly; update_settings emits SettingsChanged; collection
/// create/add/reorder/remove round-trips (the order itself is not observable through `CoreApi`); snapshot_text
/// returns the snapshotted text; private entries send nothing to the internet (§0.3).
///
/// v1.2: every entry has a cite_key at creation that survives patch_entry(title)/re-analysis; resolve_cite_key returns
/// it (and the keeper after resolve_duplicate(merge)), None for unknown keys; format_insert(CitationKey) uses exactly
/// that key; a Resource target gets a key once and keeps it; capture() twice with the same id yields one entry;
/// query_entries honours every EntrySort in both SortDir directions with empty values last; is:trashed lists only
/// trashed entries; in:<name> resolves a folio by name; two concurrent update_settings edits (from two threads) to
/// different fields both survive; record_insertion houses the entry and removes it from the Inbox; machine_facts
/// reflects calibrate(); an installed qwen3.8:27b is never offered for a role; Offline mode refuses downloads with an
/// error item.
pub async fn run_all(api: Arc<dyn CoreApi>) -> Vec<(&'static str, Result<(), String>)> {
    let cx = support::Ctx::new(api);
    // What the settings the cases change looked like before the run (None: the core does not answer).
    let before = support::within(support::CALL_LIMIT, "settings", cx.api.settings())
        .await
        .ok()
        .and_then(Result::ok);
    let mut out: Vec<(&'static str, Result<(), String>)> = Vec::new();
    macro_rules! case {
        ($($name:ident),* $(,)?) => {$(
            out.push((stringify!($name), support::run_case(stringify!($name), CASE_LIMIT, cases::$name(&cx)).await));
            if let Some(before) = &before {
                support::restore_touched(&cx, before).await;
            }
        )*};
    }
    case!(
        capture_idempotent_by_id,
        cite_key_stable,
        format_insert_every_format,
        resource_cite_key_assigned_once,
        private_entries_send_nothing,
        query_sort_every_variant,
        trashed_visibility,
        inbox_reviewed,
        has_links_filter,
        collections_round_trip,
        folio_by_name,
        record_insertion_houses,
        merge_keeps_alias,
        library_rename_move_trash_keep_docid,
        folders_never_share_a_name,
        folders_take_their_essays_along,
        save_doc_as_moves_docid,
        recent_docs_order,
        recovery_discard,
        snapshot_text,
        secrets_never_echoed,
        settings_changed_event,
        concurrent_settings_edits,
        machine_facts_reflects_calibrate,
        model_inventory_never_offers_27b,
        offline_refuses_downloads,
        retry_unknown_job_fails,
        dialogue_busy_while_streaming,
        answer_question_resumes_waiting_job,
    );
    out.extend(lessons::all(&cx).await);
    out
}

/// Only the cases about folders of essays. They need nothing but a library that can be written to.
pub async fn run_folders(api: Arc<dyn CoreApi>) -> Vec<(&'static str, Result<(), String>)> {
    let cx = support::Ctx::new(api);
    let names = support::run_case("names", CASE_LIMIT, cases::folders_never_share_a_name(&cx)).await;
    let along = support::run_case("along", CASE_LIMIT, cases::folders_take_their_essays_along(&cx)).await;
    vec![("folders_never_share_a_name", names), ("folders_take_their_essays_along", along)]
}

/// The cases about lessons alone, which need no model, for a core without one.
pub async fn run_lessons(api: Arc<dyn CoreApi>) -> Vec<(&'static str, Result<(), String>)> {
    lessons::all(&support::Ctx::new(api)).await
}
