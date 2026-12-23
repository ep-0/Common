//! `conformance::run_all` against FakeCore: with the sample script (60 entries, latency, two dialogues, a library and
//! a question) and with an empty script that only raises one question. Runs on `futures::executor::block_on`.

mod common;

use std::time::{Duration, Instant};

use cb_api::{conformance, fake};
use cb_types::{QuestionId, UserQuestion};

fn assert_all_pass(label: &str, results: &[(&'static str, Result<(), String>)]) {
    let failures: Vec<String> = results
        .iter()
        .filter_map(|(name, r)| r.as_ref().err().map(|e| format!("  {name}: {e}")))
        .collect();
    assert!(
        failures.is_empty(),
        "{label}: {} of {} cases failed:\n{}",
        failures.len(),
        results.len(),
        failures.join("\n")
    );
}

fn question() -> UserQuestion {
    UserQuestion {
        id: QuestionId::new(),
        title: "Unload another app's model?".to_owned(),
        body: "Another program has a model loaded.".to_owned(),
        choices: vec![
            ("allow".to_owned(), "Unload".to_owned()),
            ("deny".to_owned(), "Not now".to_owned()),
        ],
        default_choice: "deny".to_owned(),
        offer_remember: true,
    }
}

const CASES: [&str; 34] = [
    "capture_idempotent_by_id",
    "cite_key_stable",
    "format_insert_every_format",
    "resource_cite_key_assigned_once",
    "private_entries_send_nothing",
    "query_sort_every_variant",
    "trashed_visibility",
    "inbox_reviewed",
    "has_links_filter",
    "collections_round_trip",
    "folio_by_name",
    "record_insertion_houses",
    "merge_keeps_alias",
    "library_rename_move_trash_keep_docid",
    "folders_never_share_a_name",
    "folders_take_their_essays_along",
    "save_doc_as_moves_docid",
    "recent_docs_order",
    "recovery_discard",
    "snapshot_text",
    "secrets_never_echoed",
    "settings_changed_event",
    "concurrent_settings_edits",
    "model_inventory_never_offers_27b",
    "offline_refuses_downloads",
    "retry_unknown_job_fails",
    "dialogue_busy_while_streaming",
    "answer_question_resumes_waiting_job",
    "lessons_are_updated_and_put_back",
    "lessons_removed_leave_what_was_made",
    "an_idea_begins_with_its_question",
    "an_essay_begins_from_a_chapter",
    "the_notes_on_a_lesson_begin_with_its_topics",
    "the_steps_of_a_lesson_are_marked",
];

#[test]
fn passes_against_the_sample_script() {
    let api = fake::start(fake::sample_script());
    let started = Instant::now();
    let results = futures::executor::block_on(conformance::run_all(api));
    assert_eq!(
        results.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        CASES,
        "every case runs, in order"
    );
    assert_all_pass("sample script", &results);
    assert!(
        started.elapsed() < Duration::from_secs(120),
        "the suite took {:?}",
        started.elapsed()
    );
}

#[test]
fn passes_against_an_empty_script_with_failures_and_latency() {
    let mut script = common::empty_script();
    script.questions = vec![question()];
    script.latency = Duration::from_millis(5);
    // CaptureBar behaviour: the first captures fail with a retryable error; the suite retries like the bar does.
    script.fail_captures = 2;
    let results = futures::executor::block_on(conformance::run_all(fake::start(script)));
    assert_all_pass("empty script", &results);
}

#[test]
fn runs_twice_against_the_same_core() {
    let mut script = common::empty_script();
    // One question a second from 2 s on: whenever the second run subscribes, a question still comes after it (the
    // first run's answer releases every rewrite waiting on the gate, so the questions it leaves open do no harm).
    script.questions = (0..8).map(|_| question()).collect();
    let api = fake::start(script);
    let first = futures::executor::block_on(conformance::run_all(api.clone()));
    assert_all_pass("first run", &first);
    let second = futures::executor::block_on(conformance::run_all(api));
    assert_all_pass("second run", &second);
}

#[test]
fn reports_failures_instead_of_hanging_when_no_question_comes() {
    let api = fake::start(common::empty_script());
    let results = futures::executor::block_on(conformance::run_all(api));
    let failed: Vec<&str> = results
        .iter()
        .filter(|(_, r)| r.is_err())
        .map(|(n, _)| *n)
        .collect();
    assert_eq!(
        failed,
        ["answer_question_resumes_waiting_job"],
        "only the question case needs the harness's help"
    );
}

#[test]
fn a_stopped_core_fails_every_case_cleanly() {
    let api = fake::start(common::empty_script());
    let _ = common::get(api.shutdown(Duration::from_secs(1)));
    let started = Instant::now();
    let results = futures::executor::block_on(conformance::run_all(api));
    assert_eq!(results.len(), CASES.len());
    let passed: Vec<&str> = results
        .iter()
        .filter(|(_, r)| r.is_ok())
        .map(|(n, _)| *n)
        .collect();
    assert!(
        passed.is_empty(),
        "cases passed against a stopped core: {passed:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "failing took {:?}",
        started.elapsed()
    );
}
