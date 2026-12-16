//! Dialogues: create/load/append/checkpoint/finish/supersede/update_meta/save_state/save_ledger/set_system_prompt/
//! list/repair_interrupted round trips.

use cb_types::{
    Challenge, DialogueId, DialogueMode, DialogueQuery, GenMetrics, Seed, Turn, TurnId, TurnRole,
    TurnStatus,
};

use super::{add, store};
use crate::db::now;
use crate::{DialogueMetaPatch, NewDialogue, StoreError};

fn new_dialogue(seed: Seed, title: &str) -> NewDialogue {
    NewDialogue {
        id: DialogueId::new(),
        mode: DialogueMode::Socratic,
        title: title.into(),
        seed,
        seed_text: "the seed text".into(),
        system_prompt: "You are a careful interlocutor.\n<record></record>".into(),
        context_block: Some("From my book: ...".into()),
        challenge: Challenge::Firm,
        use_book: true,
        model: Some("qwen3.5:9b".into()),
        state_json: r#"{"phase":0}"#.into(),
    }
}

fn turn(n: u32, role: TurnRole, content: &str, status: TurnStatus) -> Turn {
    Turn {
        id: TurnId::new(),
        n,
        role,
        content: content.into(),
        sent_content: format!("sent: {content}"),
        thinking: None,
        mode: DialogueMode::Socratic,
        move_id: (role == TurnRole::Assistant).then(|| "elenchus".into()),
        status,
        model: (role == TurnRole::Assistant).then(|| "qwen3.5:9b".into()),
        metrics: None,
        created_at: now(),
    }
}

fn metrics() -> GenMetrics {
    GenMetrics {
        prompt_tokens: 900,
        cached_tokens: 800,
        output_tokens: 120,
        load_ms: 0,
        total_ms: 3000,
        tokens_per_s: 40.0,
    }
}

#[tokio::test]
async fn a_dialogue_round_trips_through_every_method() {
    let (s, _dir) = store();
    let seed_entry = add(&s, "what is courage?").await;
    let dl = s.dialogues();
    let nd = new_dialogue(Seed::Entry(seed_entry.id), "On courage");
    let id = dl.create(nd.clone()).await.expect("create");
    assert_eq!(id, nd.id);
    let rec = dl.load(id).await.expect("load").expect("exists");
    assert_eq!(rec.seed, Seed::Entry(seed_entry.id));
    assert_eq!(rec.seed_text, nd.seed_text);
    assert_eq!(rec.system_prompt, nd.system_prompt);
    assert_eq!(rec.context_block, nd.context_block);
    assert_eq!(rec.challenge, Challenge::Firm);
    assert!(rec.use_book && !rec.archived);
    assert_eq!(rec.model, nd.model);
    assert_eq!(rec.state_json, nd.state_json);
    assert_eq!((rec.ledger_through, rec.folded_through), (0, 0));
    assert_eq!(rec.summary.turns, 0);
    assert_eq!(rec.summary.title, "On courage");

    // Turns: a user turn, a streaming assistant turn with checkpoints, then its final state.
    let u1 = turn(
        1,
        TurnRole::User,
        "Is courage knowledge?",
        TurnStatus::Complete,
    );
    dl.append_turn(id, u1.clone()).await.expect("u1");
    let a1 = turn(2, TurnRole::Assistant, "", TurnStatus::Streaming);
    dl.append_turn(id, a1.clone()).await.expect("a1");
    dl.checkpoint_turn(a1.id, "Perhaps".into(), Some("thinking...".into()))
        .await
        .expect("checkpoint");
    let rec = dl.load(id).await.expect("load").expect("exists");
    assert_eq!(rec.turns[1].0.status, TurnStatus::Partial);
    assert_eq!(rec.turns[1].0.content, "Perhaps");
    dl.finish_turn(
        a1.id,
        "Perhaps it is.".into(),
        None,
        TurnStatus::Complete,
        Some(metrics()),
    )
    .await
    .expect("finish");
    // A checkpoint queued behind finish_turn never overwrites the final state.
    dl.checkpoint_turn(a1.id, "late".into(), None)
        .await
        .expect("late checkpoint");
    let rec = dl.load(id).await.expect("load").expect("exists");
    let (t, by) = &rec.turns[1];
    assert_eq!(
        (t.content.as_str(), t.status, t.metrics.clone(), *by),
        (
            "Perhaps it is.",
            TurnStatus::Complete,
            Some(metrics()),
            None
        )
    );
    assert_eq!(rec.turns[0].0, u1, "turns read back exactly");
    assert_eq!(rec.summary.turns, 2);
    assert_eq!(
        dl.append_turn(id, turn(2, TurnRole::User, "dup n", TurnStatus::Complete))
            .await
            .map_err(|e| matches!(e, StoreError::Sqlite(_))),
        Err(true),
        "(dialogue, n) is unique"
    );
    assert_eq!(
        dl.append_turn(
            DialogueId::new(),
            turn(1, TurnRole::User, "x", TurnStatus::Complete)
        )
        .await,
        Err(StoreError::NotFound)
    );
    assert_eq!(
        dl.checkpoint_turn(TurnId::new(), "x".into(), None).await,
        Err(StoreError::NotFound)
    );
    assert_eq!(
        dl.finish_turn(TurnId::new(), "x".into(), None, TurnStatus::Failed, None)
            .await,
        Err(StoreError::NotFound)
    );

    // Regenerate: supersede the assistant turn, append its replacement and point the old one at it.
    let a1b = turn(
        3,
        TurnRole::Assistant,
        "Courage is endurance.",
        TurnStatus::Complete,
    );
    assert_eq!(
        dl.supersede(id, 2, Some(a1b.id)).await.expect("supersede"),
        1
    );
    dl.append_turn(id, a1b.clone()).await.expect("a1b");
    assert_eq!(
        dl.supersede(id, 2, Some(a1b.id)).await.expect("again"),
        1,
        "only the replacement is left to supersede"
    );
    let rec = dl.load(id).await.expect("load").expect("exists");
    assert_eq!(rec.turns[1].0.status, TurnStatus::Superseded);
    assert_eq!(
        rec.turns[1].1,
        Some(a1b.id),
        "already-superseded turns keep their superseded_by"
    );
    assert_eq!(rec.turns[2].1, Some(a1b.id));
    assert_eq!(rec.summary.turns, 1, "superseded turns are not counted");

    // Metadata, state, ledger and fold.
    let sm = dl
        .update_meta(
            id,
            DialogueMetaPatch {
                title: Some("Courage, again".into()),
                archived: Some(true),
                challenge: Some(Challenge::Relentless),
                use_book: Some(false),
                mode: Some(DialogueMode::Steelman),
            },
        )
        .await
        .expect("meta");
    assert_eq!(
        (sm.title.as_str(), sm.mode),
        ("Courage, again", DialogueMode::Steelman)
    );
    dl.save_state(id, DialogueMode::Dialectic, r#"{"phase":2}"#.into())
        .await
        .expect("state");
    dl.save_ledger(id, r#"{"claims":[]}"#.into(), 3)
        .await
        .expect("ledger");
    dl.set_system_prompt(id, "New system\n<record>folded</record>".into(), None, 2)
        .await
        .expect("fold");
    let rec = dl.load(id).await.expect("load").expect("exists");
    assert!(rec.archived && !rec.use_book);
    assert_eq!(rec.challenge, Challenge::Relentless);
    assert_eq!(rec.summary.mode, DialogueMode::Dialectic);
    assert_eq!(rec.state_json, r#"{"phase":2}"#);
    assert_eq!(
        (rec.ledger_json.as_str(), rec.ledger_through),
        (r#"{"claims":[]}"#, 3)
    );
    assert_eq!(
        (
            rec.system_prompt.as_str(),
            rec.context_block.clone(),
            rec.folded_through
        ),
        ("New system\n<record>folded</record>", None, 2)
    );
    for r in [
        dl.save_state(DialogueId::new(), DialogueMode::Open, "{}".into())
            .await,
        dl.save_ledger(DialogueId::new(), "{}".into(), 1).await,
        dl.set_system_prompt(DialogueId::new(), "x".into(), None, 1)
            .await,
    ] {
        assert_eq!(r, Err(StoreError::NotFound));
    }
    assert_eq!(
        dl.update_meta(DialogueId::new(), DialogueMetaPatch::default())
            .await,
        Err(StoreError::NotFound)
    );
    assert!(dl.load(DialogueId::new()).await.expect("load").is_none());
}

#[tokio::test]
async fn seeds_round_trip_even_when_the_seed_entry_is_gone() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let doc = cb_types::DocId::new();
    for seed in [
        Seed::None,
        Seed::Text("a pasted passage".into()),
        Seed::Selection {
            doc,
            text: "selected words".into(),
            start: 42,
        },
        Seed::Entry(cb_types::EntryId::new()),
    ] {
        let id = dl
            .create(new_dialogue(seed.clone(), "seeded"))
            .await
            .expect("create");
        assert_eq!(dl.load(id).await.expect("load").expect("exists").seed, seed);
    }
}

#[tokio::test]
async fn list_filters_and_orders() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let a = dl
        .create(new_dialogue(Seed::None, "About virtue"))
        .await
        .expect("a");
    let b = dl
        .create(new_dialogue(Seed::None, "Second"))
        .await
        .expect("b");
    let c = dl
        .create(new_dialogue(Seed::None, "Archived one"))
        .await
        .expect("c");
    dl.append_turn(
        b,
        turn(
            1,
            TurnRole::User,
            "Let us talk about friendship",
            TurnStatus::Complete,
        ),
    )
    .await
    .expect("turn");
    let old = turn(
        2,
        TurnRole::Assistant,
        "an obsolete answer about rhubarb",
        TurnStatus::Complete,
    );
    dl.append_turn(b, old).await.expect("turn");
    dl.supersede(b, 2, None).await.expect("supersede");
    dl.update_meta(
        c,
        DialogueMetaPatch {
            archived: Some(true),
            ..Default::default()
        },
    )
    .await
    .expect("archive");
    let q = |text: Option<&str>, include_archived| DialogueQuery {
        text: text.map(str::to_owned),
        include_archived,
        offset: 0,
        limit: 0,
    };
    let page = dl.list(q(None, false)).await.expect("list");
    assert_eq!(
        page.items.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![b, a],
        "most recently updated first"
    );
    assert_eq!(page.total, 2);
    assert_eq!(dl.list(q(None, true)).await.expect("list").total, 3);
    let by_turn = dl.list(q(Some("friendship"), false)).await.expect("text");
    assert_eq!(
        by_turn.items.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![b]
    );
    let by_title = dl.list(q(Some("VIRTUE"), false)).await.expect("title");
    assert_eq!(
        by_title.items.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![a]
    );
    assert!(
        dl.list(q(Some("rhubarb"), true))
            .await
            .expect("superseded")
            .items
            .is_empty(),
        "superseded turns are not searched"
    );
    assert!(
        dl.list(q(Some("\"unbalanced OR ("), true)).await.is_ok(),
        "user text never breaks FTS"
    );
    let paged = dl
        .list(DialogueQuery {
            text: None,
            include_archived: true,
            offset: 1,
            limit: 1,
        })
        .await
        .expect("page");
    assert_eq!((paged.items.len(), paged.total, paged.offset), (1, 3, 1));
}

#[tokio::test]
async fn repair_interrupted_turns_streaming_into_partial() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let id = dl
        .create(new_dialogue(Seed::None, "crash"))
        .await
        .expect("create");
    let t = turn(
        1,
        TurnRole::Assistant,
        "half an answ",
        TurnStatus::Streaming,
    );
    dl.append_turn(id, t.clone()).await.expect("turn");
    dl.append_turn(id, turn(2, TurnRole::User, "done", TurnStatus::Complete))
        .await
        .expect("turn");
    assert_eq!(dl.repair_interrupted().await.expect("repair"), 1);
    assert_eq!(dl.repair_interrupted().await.expect("repair"), 0);
    let rec = dl.load(id).await.expect("load").expect("exists");
    assert_eq!(rec.turns[0].0.status, TurnStatus::Partial);
    assert_eq!(rec.turns[0].0.content, "half an answ");
    assert_eq!(rec.turns[1].0.status, TurnStatus::Complete);
}
