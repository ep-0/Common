//! FakeCore system behaviour: latency, executors, lifecycle (shutdown, emergency_stop, drop), settings and secrets,
//! models and pulls, calibration, questions.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use cb_api::{CoreError, fake};
use cb_types::{
    Attention, CoreEvent, EntryStatus, HostState, ModelRole, NoticeAction, QuestionId, RefineStyle,
    SecretsPatch, SettingsEdit, SettingsOp, Stage, StageState, UserNotice, UserQuestion,
    WaitReason,
};
use common::{capture, collect, empty_script, err, get, start_empty, until, wait_for};
use serde_json::json;

const LONG: Duration = Duration::from_secs(10);

#[test]
fn pending_resolves_after_the_scripted_latency_on_any_thread() {
    let mut script = empty_script();
    script.latency = Duration::from_millis(300);
    let api = fake::start(script);
    let began = Instant::now();
    let p = api.settings();
    assert!(
        began.elapsed() < Duration::from_millis(150),
        "calls never block the caller"
    );
    let s = futures::executor::block_on(p).expect("settings");
    assert!(
        began.elapsed() >= Duration::from_millis(300),
        "answered after {:?}",
        began.elapsed()
    );
    assert!(s.enrichment.auto_enrich);
    // Resolved from another thread's executor.
    let api2 = Arc::clone(&api);
    let handle =
        std::thread::spawn(move || futures::executor::block_on(api2.secrets_status()).is_ok());
    assert!(handle.join().expect("thread"));
    // No latency: ready at once.
    let quick = start_empty();
    let answered = futures::FutureExt::now_or_never(quick.settings());
    assert!(
        answered.is_some_and(|r| r.is_ok()),
        "zero latency answers before the first poll"
    );
    let delayed = futures::FutureExt::now_or_never(api.settings());
    assert!(delayed.is_none(), "with latency the answer comes later");
}

#[test]
fn shutdown_stops_answering_and_ends_streams() {
    let api = start_empty();
    let events = api.subscribe();
    capture(&api, "before shutdown");
    let report = get(api.shutdown(Duration::from_millis(1_500)));
    assert_eq!(report.mode, "external");
    assert!(
        !report.killed && report.unloaded.is_empty(),
        "never unloads another app's models"
    );
    let e = err(api.settings());
    assert_eq!(e.title, CoreError::CORE_STOPPED_TITLE);
    assert_eq!(
        err(api.capture(common::capture_of("after"))).title,
        CoreError::CORE_STOPPED_TITLE
    );
    // Buffered events are still delivered; then the stream ends.
    let mut n = 0;
    while futures::executor::block_on(events.next()).is_some() {
        n += 1;
    }
    assert!(n >= 1);
    assert!(futures::executor::block_on(api.subscribe().next()).is_none());
    assert!(futures::executor::block_on(api.pull_model("x".into()).next()).is_none());
    api.mark_seen(cb_types::EntryId::new());
    api.set_attention(Attention::Writing);
    let again = get(api.shutdown(Duration::from_millis(10)));
    assert!(!again.killed, "shutdown is idempotent");
}

#[test]
fn emergency_stop_is_fast_idempotent_and_flushes_recovery() {
    let mut script = empty_script();
    script.host = HostState::Owned {
        version: "0.40.14".into(),
        pid: 7,
    };
    let api = fake::start(script);
    let doc = get(api.new_doc(None, "Unsaved".into()));
    api.recovery().update(
        doc.meta.id,
        doc.meta.path.clone(),
        Arc::from("words at risk"),
        1,
    );
    let began = Instant::now();
    api.emergency_stop();
    api.emergency_stop();
    assert!(
        began.elapsed() < Duration::from_millis(150),
        "emergency_stop took {:?}",
        began.elapsed()
    );
    assert_eq!(
        err(api.recovery_items()).title,
        CoreError::CORE_STOPPED_TITLE
    );
    assert_eq!(
        api.recovery().flush_all_sync(),
        0,
        "the slot was already journaled by emergency_stop"
    );
    let report = get(api.shutdown(Duration::from_millis(100)));
    assert_eq!(report.mode, "owned");
}

#[test]
fn dropping_the_core_resolves_outstanding_requests() {
    let mut script = empty_script();
    script.latency = Duration::from_secs(30);
    let api = fake::start(script);
    let pending = api.settings();
    drop(api);
    let began = Instant::now();
    let e = futures::executor::block_on(pending).expect_err("a dropped core never answers");
    assert_eq!(e.title, CoreError::CORE_STOPPED_TITLE);
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn settings_edits_apply_one_by_one_and_emit_settings_changed() {
    let api = start_empty();
    let events = api.subscribe();
    let next = get(
        api.update_settings(SettingsEdit::set("/editor/font_size", json!(19.0)).then(
            SettingsOp::Set {
                pointer: "/editor/cite_style".into(),
                value: json!("mla"),
            },
        )),
    );
    assert!((next.editor.font_size - 19.0).abs() < f32::EPSILON);
    let changed = wait_for(&events, LONG, |e| {
        matches!(e, CoreEvent::SettingsChanged(_))
    });
    let Some(CoreEvent::SettingsChanged(s)) = changed else {
        panic!("no SettingsChanged")
    };
    assert!(Arc::ptr_eq(&s, &next), "the event carries the new settings");
    let reset = get(api.update_settings(SettingsEdit::reset("/editor/font_size")));
    assert!((reset.editor.font_size - 17.0).abs() < f32::EPSILON);
    assert_eq!(reset.editor.cite_style, cb_types::CiteStyle::Mla);
    let before = get(api.settings());
    assert!(
        err(api.update_settings(SettingsEdit::set("/editor/font_size", json!(400.0))))
            .title
            .contains("Setting")
    );
    assert_eq!(
        get(api.settings()),
        before,
        "a refused edit changes nothing"
    );
    assert!(
        collect(&events, Duration::from_millis(50))
            .iter()
            .filter(|e| matches!(e, CoreEvent::SettingsChanged(_)))
            .count()
            == 1,
        "only successful edits emit"
    );

    // Concurrent edits from many threads all survive.
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let api = Arc::clone(&api);
            std::thread::spawn(move || {
                let pointer = if i % 2 == 0 {
                    "/ui/reduce_motion"
                } else {
                    "/editor/typewriter"
                };
                futures::executor::block_on(
                    api.update_settings(SettingsEdit::set(pointer, json!(true))),
                )
                .is_ok()
            })
        })
        .collect();
    assert!(handles.into_iter().all(|h| h.join().expect("thread")));
    let s = get(api.settings());
    assert!(s.ui.reduce_motion && s.editor.typewriter);
}

#[test]
fn secrets_report_status_only() {
    let api = start_empty();
    assert!(!get(api.secrets_status()).openalex);
    let status = get(api.update_secrets(SecretsPatch {
        openalex: Some(Some(" key-123 ".into())),
        ..SecretsPatch::default()
    }));
    assert!(status.openalex && !status.core);
    let shown = format!("{status:?}{:?}", get(api.settings()));
    assert!(!shown.contains("key-123"));
    let cleared = get(api.update_secrets(SecretsPatch {
        openalex: Some(Some("   ".into())),
        ..SecretsPatch::default()
    }));
    assert!(!cleared.openalex, "a blank key clears it");
}

#[test]
fn models_pulls_and_the_catalog() {
    let api = start_empty();
    let events = api.subscribe();
    let inventory = get(api.model_inventory());
    let primary = inventory
        .iter()
        .find(|m| m.role == Some(ModelRole::Primary))
        .expect("primary");
    assert!(
        primary.installed && primary.name == "qwen3.5:9b" && primary.size == Some(6_690_000_000)
    );
    assert!(
        inventory
            .iter()
            .any(|m| m.role == Some(ModelRole::Embedding))
    );

    let pull = api.pull_model("qwen3.6:35b-a3b".into());
    let mut items = Vec::new();
    while let Some(p) = futures::executor::block_on(pull.next()) {
        items.push(p);
    }
    let last = items.last().expect("progress");
    assert!(last.done && last.error.is_none() && last.completed == last.total);
    assert!(items.windows(2).all(|w| w[0].completed <= w[1].completed));
    assert!(wait_for(&events, LONG, |e| matches!(e, CoreEvent::Pull { model, progress, .. } if model == "qwen3.6:35b-a3b" && progress.done)).is_some());
    assert!(
        get(api.model_inventory())
            .iter()
            .any(|m| m.name == "qwen3.6:35b-a3b" && m.installed && m.role.is_none())
    );
    let bench = get(api.benchmark("qwen3.6:35b-a3b".into()));
    assert_eq!(bench.model, "qwen3.6:35b-a3b");
    assert!(
        err(api.benchmark("qwen4:35b-a3b".into()))
            .detail
            .contains("downloaded")
    );
    // The 27B is installed (as on the reference machine) but never offered for a role.
    assert!(
        get(api.model_inventory())
            .iter()
            .any(|m| m.name == "qwen3.8:27b" && m.installed && m.role.is_none())
    );

    // Dropping the stream cancels the pull.
    let cancelled = api.pull_model("qwen4:35b-a3b".into());
    drop(cancelled);
    std::thread::sleep(Duration::from_millis(600));
    assert!(
        !get(api.model_inventory())
            .iter()
            .any(|m| m.name == "qwen4:35b-a3b")
    );

    let catalog = api.download_gutenberg_catalog();
    let mut last = None;
    while let Some(p) = futures::executor::block_on(catalog.next()) {
        last = Some(p);
    }
    assert!(last.is_some_and(|p| p.done && p.error.is_none()));

    get(api.update_settings(SettingsEdit::set("/network/offline", json!(true))));
    let refused = futures::executor::block_on(api.pull_model("qwen3.5:4b".into()).next())
        .expect("an error item");
    assert!(refused.error.is_some_and(|e| e.contains("Offline")));
    let refused = futures::executor::block_on(api.download_gutenberg_catalog().next())
        .expect("an error item");
    assert!(refused.error.is_some());
    assert!(!get(api.system_status()).network_enabled);
    let found = api.find_sources_for_text("stoicism".into());
    assert!(
        futures::executor::block_on(found.next()).is_none(),
        "no source search offline"
    );
}

#[test]
fn source_search_streams_two_batches() {
    let api = start_empty();
    let stream = api.find_sources_for_text("stoicism and attention".into());
    let first = futures::executor::block_on(stream.next()).expect("first batch");
    let second = futures::executor::block_on(stream.next()).expect("final batch");
    assert!(first.len() < second.len());
    assert!(futures::executor::block_on(stream.next()).is_none());
}

#[test]
fn calibration_is_stored_in_machine_facts() {
    let api = start_empty();
    assert!(get(api.machine_facts()).calibration.is_none());
    let c = get(api.calibrate());
    assert_eq!((c.model.as_str(), c.chosen_num_ctx), ("qwen3.5:9b", 16_384));
    assert!((c.tokens_per_s - 33.5).abs() < 0.01 && (c.vram_ratio - 0.837).abs() < 0.001);
    let facts = get(api.machine_facts());
    assert_eq!(facts.calibration, Some(c));
    assert!(facts.co_residency.is_some_and(|r| r.ok));
    assert!(
        get(api.system_status())
            .lanes
            .iter()
            .any(|l| l.tokens_per_s == Some(33.5))
    );
    api.prewarm(ModelRole::Fast);
}

#[test]
fn scripted_questions_arrive_after_start_and_remember_answers() {
    let mut script = empty_script();
    let q = UserQuestion {
        id: QuestionId::new(),
        title: "Unload another app's model?".into(),
        body: "Another program has a model loaded.".into(),
        choices: vec![
            ("allow".into(), "Unload and continue".into()),
            ("deny".into(), "Not now".into()),
        ],
        default_choice: "deny".into(),
        offer_remember: true,
    };
    script.questions = vec![q.clone()];
    let api = fake::start(script);
    let events = api.subscribe();
    let began = Instant::now();
    assert!(
        err(api.answer_question(q.id, "allow".into(), true))
            .title
            .contains("Not found"),
        "not raised yet"
    );
    let raised = wait_for(
        &events,
        LONG,
        |e| matches!(e, CoreEvent::Question(x) if x.id == q.id),
    );
    assert!(raised.is_some());
    assert!(
        began.elapsed() >= Duration::from_millis(1_500),
        "raised a few seconds after start"
    );
    assert!(
        err(api.answer_question(q.id, "maybe".into(), false))
            .title
            .contains("Not answered")
    );
    get(api.answer_question(q.id, "allow".into(), true));
    assert_eq!(
        get(api.settings()).models.allow_evict_foreign,
        Some(true),
        "remembered"
    );
    assert!(
        wait_for(
            &events,
            LONG,
            |e| matches!(e, CoreEvent::Notice(n) if n.title == "Continuing")
        )
        .is_some()
    );
    assert!(
        err(api.answer_question(q.id, "allow".into(), true))
            .title
            .contains("Not found")
    );
}

fn question(choices: &[&str], offer_remember: bool) -> UserQuestion {
    UserQuestion {
        id: QuestionId::new(),
        title: "Another app has qwen3.5:4b loaded. Unload it?".into(),
        body: "Unloading it lets the rewrite run.".into(),
        choices: choices
            .iter()
            .map(|c| ((*c).to_owned(), format!("Choose {c}")))
            .collect(),
        default_choice: choices.last().map(|c| (*c).to_owned()).unwrap_or_default(),
        offer_remember,
    }
}

fn refine_state(api: &Arc<dyn cb_api::CoreApi>, id: cb_types::EntryId) -> Option<StageState> {
    get(api.entry_detail(id))?
        .stages
        .into_iter()
        .find(|v| v.stage == Stage::Refine)
        .map(|v| v.state)
}

/// §7.4 in FakeCore: while a gate question (choices allow/deny) is open, a rewrite waits as Waiting(ForeignModel);
/// the answer runs or fails it; Remember is honoured only when offered, and only for gate questions.
#[test]
fn gate_questions_hold_rewrites_until_answered() {
    let mut script = empty_script();
    let not_offered = question(&["allow", "deny"], false);
    let offered = question(&["allow", "deny"], true);
    let other = question(&["keep", "discard"], true);
    script.questions = vec![not_offered.clone(), offered.clone(), other.clone()];
    let api = fake::start(script);
    let events = api.subscribe();
    let raised = |q: &UserQuestion| {
        wait_for(
            &events,
            LONG,
            |e| matches!(e, CoreEvent::Question(x) if x.id == q.id),
        )
        .is_some()
    };
    let a = capture(&api, "i don't really know why habits hold");
    let b = capture(&api, "i really think boredom is useful");

    assert!(raised(&not_offered));
    get(api.refine(a.id, RefineStyle::Concise));
    assert_eq!(
        refine_state(&api, a.id),
        Some(StageState::Waiting(WaitReason::ForeignModel {
            model: "qwen3.5:4b".into()
        })),
        "the rewrite waits for the answer"
    );
    assert_eq!(
        get(api.entry_detail(a.id)).expect("a").summary.status,
        EntryStatus::Waiting
    );
    get(api.answer_question(not_offered.id, "allow".into(), true));
    assert_eq!(
        get(api.settings()).models.allow_evict_foreign,
        None,
        "Remember was not offered, so nothing is remembered"
    );
    until("the approved rewrite", LONG, || {
        (refine_state(&api, a.id) == Some(StageState::Done)).then_some(())
    });

    assert!(raised(&offered));
    get(api.refine(b.id, RefineStyle::Concise));
    assert!(matches!(
        refine_state(&api, b.id),
        Some(StageState::Waiting(WaitReason::ForeignModel { .. }))
    ));
    get(api.answer_question(offered.id, "deny".into(), true));
    assert_eq!(get(api.settings()).models.allow_evict_foreign, Some(false));
    assert!(matches!(
        refine_state(&api, b.id),
        Some(StageState::Failed {
            retryable: true,
            ..
        })
    ));
    let retry = wait_for(
        &events,
        LONG,
        |e| matches!(e, CoreEvent::Notice(n) if matches!(n.action, Some(NoticeAction::Retry(_)))),
    );
    let Some(CoreEvent::Notice(UserNotice {
        action: Some(NoticeAction::Retry(job)),
        ..
    })) = retry
    else {
        panic!("a refused rewrite offers a Retry: {retry:?}");
    };
    get(api.retry(job));
    until("the retried rewrite", LONG, || {
        (refine_state(&api, b.id) == Some(StageState::Done)).then_some(())
    });

    assert!(raised(&other));
    let c = capture(&api, "i just want one more note");
    get(api.refine(c.id, RefineStyle::Concise));
    assert!(
        !matches!(refine_state(&api, c.id), Some(StageState::Waiting(_))),
        "only a gate question holds rewrites"
    );
    get(api.answer_question(other.id, "keep".into(), true));
    assert_eq!(
        get(api.settings()).models.allow_evict_foreign,
        Some(false),
        "another question's Remember does not touch allow_evict_foreign"
    );
}

#[test]
fn drafts_attention_and_status() {
    let api = start_empty();
    assert_eq!(get(api.load_draft()), None);
    let draft = cb_types::DraftCapture {
        text: "half a thought".into(),
        kind: None,
        private: false,
        context: None,
        pending_id: None,
        source: None,
        passage: None,
        lesson: None,
        updated_at: cb_types::Timestamp::now(),
    };
    get(api.save_draft(Some(draft.clone())));
    assert_eq!(get(api.load_draft()), Some(draft));
    get(api.save_draft(None));
    assert_eq!(get(api.load_draft()), None);
    api.set_attention(Attention::Writing);
    let status = get(api.system_status());
    assert!(status.network_enabled && !status.dialogue_active);
    assert_eq!(status.lanes.len(), 3);
    assert!(matches!(status.host, HostState::External { .. }));
}
