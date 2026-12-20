//! Adversarial review tests (documents and dialogues). Each test states the behaviour the design requires; a failure is
//! a finding, not a broken test.

use std::time::Duration;

use cb_store::{NewDialogue, Store};

// `Store::open_temp` comes from the crate's own `test-util` dev-dependency feature.
const _: fn() -> Result<(Store, tempfile::TempDir), cb_store::StoreError> = Store::open_temp;
use cb_types::{
    Challenge, DialogueId, DialogueMode, SearchHitKind, Seed, Timestamp, Turn, TurnId, TurnRole,
    TurnStatus,
};

/// Windows accepts both separators. A document first recorded with `/` (a command-line path, a path built by string
/// joining) and later looked up / saved with `\` must keep one DocId (§5.1: "documents rows are keyed by DocId ...
/// so doc_citations, the folio and the recovery journal never orphan").
#[tokio::test]
async fn review_one_file_one_doc_id_whatever_the_separator() {
    let (s, _dir) = Store::open_temp().expect("store");
    let d = s.docs();
    let a = d
        .upsert("C:/Essays/On Anger.md".into(), "On Anger".into(), 10)
        .await
        .expect("insert with forward slashes");
    let by_back = d
        .by_path(r"C:\Essays\On Anger.md".into())
        .await
        .expect("by_path");
    let b = d
        .upsert(r"C:\Essays\On Anger.md".into(), "On Anger".into(), 12)
        .await
        .expect("upsert with backslashes");
    s.close(Duration::from_secs(10)).await.expect("close");
    assert_eq!(
        by_back.map(|m| m.id),
        Some(a.id),
        "by_path with backslashes misses a row stored with forward slashes"
    );
    assert_eq!(
        b.id, a.id,
        "the same file got a second DocId: citations and the folio are split between two rows"
    );
}

/// Save As over another known document deletes that document's row (move_path), but its `doc_fts` row is left
/// behind. `documents.seq` is an INTEGER PRIMARY KEY without AUTOINCREMENT, so the next document can reuse the seq and
/// inherit the deleted document's full-text row: searching for the old text returns the wrong document.
#[tokio::test]
async fn review_replaced_document_text_never_shows_up_under_another_document() {
    let (s, _dir) = Store::open_temp().expect("store");
    let d = s.docs();
    let keep = d
        .upsert(r"C:\Lib\draft.md".into(), "Draft".into(), 3)
        .await
        .expect("draft");
    let old = d
        .upsert(r"C:\Lib\old.md".into(), "Old".into(), 3)
        .await
        .expect("old");
    d.index_text(old.id, "Old".into(), "the zanzibar manuscript".into())
        .await
        .expect("index old");
    // Save As: draft.md is written over old.md; the store keeps draft's DocId and drops old's row.
    d.move_path(r"C:\Lib\draft.md".into(), r"C:\Lib\old.md".into())
        .await
        .expect("save as");
    // A brand-new, never-indexed document.
    let fresh = d
        .upsert(r"C:\Lib\fresh.md".into(), "Fresh".into(), 0)
        .await
        .expect("fresh");
    let hits = s
        .search()
        .everything("zanzibar".into(), 0)
        .await
        .expect("search");
    s.close(Duration::from_secs(10)).await.expect("close");
    let wrong: Vec<_> = hits
        .iter()
        .filter(|h| matches!(h.kind, SearchHitKind::Doc(id) if id == fresh.id || id == keep.id))
        .collect();
    assert!(
        wrong.is_empty(),
        "text of the replaced document is attributed to another document: {wrong:?}"
    );
}

fn turn(n: u32, role: TurnRole, status: TurnStatus) -> Turn {
    Turn {
        id: TurnId::new(),
        n,
        role,
        content: format!("turn {n}"),
        sent_content: format!("turn {n}"),
        thinking: None,
        mode: DialogueMode::Socratic,
        move_id: None,
        status,
        model: None,
        metrics: None,
        problem: None,
        created_at: Timestamp::now(),
    }
}

/// Regenerate / Stop race: the user stops a streaming reply and regenerates at once. `supersede` lands first, then
/// the stream task's `finish_turn(.., Cancelled, ..)`. checkpoint_turn is guarded so it never overwrites a final
/// status; finish_turn is not, so the superseded turn comes back (status 'cancelled' but still `superseded_by`) and the
/// rebuilt prompt / turn count include a turn the user replaced.
#[tokio::test]
async fn review_finish_turn_never_revives_a_superseded_turn() {
    let (s, _dir) = Store::open_temp().expect("store");
    let dl = s.dialogues();
    let id = dl
        .create(NewDialogue {
            id: DialogueId::new(),
            mode: DialogueMode::Socratic,
            title: "race".into(),
            seed: Seed::None,
            seed_text: String::new(),
            system_prompt: "sys".into(),
            context_block: None,
            challenge: Challenge::Firm,
            use_book: false,
            model: None,
            state_json: "{}".into(),
        })
        .await
        .expect("create");
    dl.append_turn(id, turn(1, TurnRole::User, TurnStatus::Complete))
        .await
        .expect("user");
    let a = turn(2, TurnRole::Assistant, TurnStatus::Streaming);
    dl.append_turn(id, a.clone()).await.expect("assistant");
    let replacement = turn(3, TurnRole::Assistant, TurnStatus::Streaming);
    // Regenerate supersedes turn 2 ...
    dl.supersede(id, 2, Some(replacement.id))
        .await
        .expect("supersede");
    dl.append_turn(id, replacement.clone())
        .await
        .expect("replacement");
    // ... and the cancelled stream's final write arrives afterwards.
    dl.finish_turn(
        a.id,
        "partial reply".into(),
        None,
        TurnStatus::Cancelled,
        None,
        None,
    )
    .await
    .expect("finish");
    let rec = dl.load(id).await.expect("load").expect("exists");
    s.close(Duration::from_secs(10)).await.expect("close");
    let (t2, by) = rec
        .turns
        .iter()
        .find(|(t, _)| t.id == a.id)
        .cloned()
        .expect("turn 2");
    assert_eq!(by, Some(replacement.id));
    assert_eq!(
        t2.status,
        TurnStatus::Superseded,
        "finish_turn overwrote 'superseded' (now {:?}); live turns = {}",
        t2.status,
        rec.summary.turns
    );
}
