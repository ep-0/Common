//! Adversarial review tests for FakeCore (api-fake review). Each test states the behaviour the contract or the
//! design asks for; a failure documents a defect found in review.

mod common;

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use cb_api::fake;
use cb_types::{
    Challenge, CiteStyle, CiteTargetView, CoreEvent, DialogueMode, EntryStatus, InsertFormat,
    InsertTarget, LibraryNodeView, Seed, StageSet, StartDialogue, TurnOptions, TurnRole,
    TurnStatus,
};
use common::{capture, capture_of, empty_script, err, get, start_empty, until, wait, wait_for};

const LONG: Duration = Duration::from_secs(10);

fn paths(nodes: &[LibraryNodeView], out: &mut Vec<PathBuf>) {
    for n in nodes {
        out.push(n.path.clone());
        paths(&n.children, out);
    }
}

/// A request outstanding when `emergency_stop` runs must resolve ("core stopped") while the core handle is still
/// alive, and after `emergency_stop` + `shutdown` the event stream must end. Nothing may hang.
#[test]
fn review_emergency_stop_resolves_outstanding_requests_and_ends_events() {
    let mut script = empty_script();
    script.latency = Duration::from_millis(200);
    let api = fake::start(script);
    let events = api.subscribe();
    let pending = api.settings();
    api.emergency_stop();

    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let r = futures::executor::block_on(pending);
        let _ = tx.send(r.is_err());
    });
    let resolved = rx.recv_timeout(Duration::from_secs(3)).is_ok();

    let _ = get(api.shutdown(Duration::from_millis(100)));
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        while futures::executor::block_on(events.next()).is_some() {}
        let _ = tx.send(());
    });
    let ended = rx.recv_timeout(Duration::from_secs(3)).is_ok();

    // The UI keeps its Arc<dyn CoreApi> until the process exits; keep ours alive across both waits.
    drop(api);
    assert!(
        resolved && ended,
        "after emergency_stop: outstanding Pending resolved = {resolved}; event stream ended after shutdown = {ended}"
    );
}

/// A refused edit-and-resend (empty text) must change nothing: the history must not be superseded.
#[test]
fn review_refused_edit_and_resend_changes_nothing() {
    let mut script = empty_script();
    script.tokens_per_s = 0.0;
    let api = fake::start(script);
    let view = get(api.start_dialogue(StartDialogue {
        mode: DialogueMode::Socratic,
        seed: Seed::Text("Attention".into()),
        title: None,
        first_message: Some("Is attention a habit?".into()),
        challenge: Challenge::Gentle,
        use_book: false,
        think_deeper: false,
    }));
    let id = view.id;
    until("reply to finish", LONG, || {
        let v = get(api.dialogue(id));
        v.turns
            .iter()
            .all(|t| t.status != TurnStatus::Streaming)
            .then_some(())
    });
    let user_turn = view
        .turns
        .iter()
        .find(|t| t.role == TurnRole::User)
        .map(|t| t.id)
        .expect("a user turn");
    let e = err(api.edit_and_resend(id, user_turn, "   ".into(), TurnOptions::default()));
    let after = get(api.dialogue(id));
    let superseded: Vec<_> = after
        .turns
        .iter()
        .filter(|t| t.status == TurnStatus::Superseded)
        .map(|t| (t.role, t.content.clone()))
        .collect();
    assert!(
        superseded.is_empty(),
        "edit_and_resend failed ({}) but superseded {superseded:?}",
        e.title
    );
}

/// Renaming a folder to ".trash" must not turn it into the library's trash (it would vanish from the tree while
/// its documents get `DocMoved { trashed: false }`).
#[test]
fn review_folder_renamed_to_dot_trash_stays_in_the_library() {
    let api = start_empty();
    let root = get(api.settings()).library_dir;
    let folder = get(api.create_folder(root, "Keep".into()));
    let doc = get(api.new_doc(Some(folder.clone()), "Essay".into()));
    let events = api.subscribe();
    match wait(api.rename_path(folder, ".trash".into())) {
        Err(_) => {} // refusing the reserved name is fine
        Ok(to) => {
            let mut all = Vec::new();
            paths(&get(api.library_tree()), &mut all);
            let moved = wait_for(
                &events,
                LONG,
                |e| matches!(e, CoreEvent::DocMoved { doc: d, .. } if *d == doc.meta.id),
            );
            assert!(
                all.contains(&to),
                "the renamed folder {} vanished from library_tree (it became the trash); event: {moved:?}",
                to.display()
            );
        }
    }
}

/// After a merge, a source key cited from the absorbed entry must resolve with the keeper as its entry (the absorbed
/// entry is in the trash).
#[test]
fn review_source_key_follows_the_keeper_after_merge() {
    let api = start_empty();
    let absorbed = capture(&api, "Stoicism and the training of attention");
    get(api.enrich(absorbed.id, StageSet::SOURCES, true));
    let detail = until("sources", LONG, || {
        get(api.entry_detail(absorbed.id)).filter(|d| !d.resources.is_empty())
    });
    let res = detail.resources[0].resource.id;
    let key = get(api.format_insert(
        InsertTarget::Resource {
            entry: absorbed.id,
            resource: res,
        },
        InsertFormat::CitationKey,
        CiteStyle::AuthorYear,
    ))
    .cite_key
    .expect("a source key");
    let keeper = capture(&api, "Another note on attention");
    get(api.resolve_duplicate(keeper.id, absorbed.id, true));
    match get(api.resolve_cite_key(key.clone())) {
        Some(CiteTargetView::Resource { entry, .. }) => assert_eq!(
            entry, keeper.id,
            "[@{key}] resolves to the absorbed (trashed) entry, not the keeper"
        ),
        other => panic!("[@{key}] resolved to {other:?}"),
    }
}

/// §0.3: private entries send nothing to the internet; enrichment of a private entry must log no queries and fetch
/// no sources.
#[test]
fn review_private_entries_send_nothing() {
    let api = start_empty();
    let mut c = capture_of("A private worry about attention and work");
    c.private = true;
    let s = get(api.capture(c));
    get(api.enrich(s.id, StageSet::ALL, true));
    let d = until("enrichment to finish", LONG, || {
        get(api.entry_detail(s.id)).filter(|d| {
            matches!(
                d.summary.status,
                EntryStatus::Ready | EntryStatus::Partial | EntryStatus::Failed
            )
        })
    });
    assert!(
        d.sent_to_internet.is_empty() && d.resources.is_empty(),
        "a private entry sent {} queries and got {} sources",
        d.sent_to_internet.len(),
        d.resources.len()
    );
}
