//! Dialogues: create/load/append/checkpoint/finish/supersede/update_meta/save_state/save_ledger/set_system_prompt/
//! list/repair_interrupted round trips.

use cb_types::{
    Challenge, DialogueId, DialogueMode, DialogueQuery, GenMetrics, Seed, Turn, TurnId, TurnRole,
    TurnStatus,
};

use super::{add, store};
use crate::db::now;
use crate::{DialogueMetaPatch, NewDialogue, StoreError};

pub(super) fn new_dialogue(seed: Seed, title: &str) -> NewDialogue {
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

pub(super) fn turn(n: u32, role: TurnRole, content: &str, status: TurnStatus) -> Turn {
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
        problem: None,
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
        None,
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
        dl.finish_turn(TurnId::new(), "x".into(), None, TurnStatus::Failed, None, None)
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

/// Answer again: the earlier reply stands until the first whole text of the new one is there, also after a crash.
#[tokio::test]
async fn a_reply_gives_way_only_to_a_whole_one() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let ask = async |old: &str, old_status| {
        let id = dl.create(new_dialogue(Seed::None, "again")).await.expect("create");
        let turns = [
            turn(1, TurnRole::User, "What is a heap?", TurnStatus::Complete),
            turn(2, TurnRole::Assistant, "Its grains.", TurnStatus::Complete),
            turn(3, TurnRole::User, "And a pile?", TurnStatus::Complete),
            turn(4, TurnRole::Assistant, old, old_status),
            turn(5, TurnRole::Assistant, "", TurnStatus::Streaming),
        ];
        for t in &turns {
            dl.append_turn(id, t.clone()).await.expect("turn");
        }
        (id, turns[4].id)
    };
    let live = async |id| {
        let rec = dl.load(id).await.expect("load").expect("exists");
        let live = rec.turns.iter().filter(|(t, _)| t.status != TurnStatus::Superseded);
        live.map(|(t, _)| (t.n, t.status)).skip(3).collect::<Vec<_>>()
    };
    let finish = async |t, text: &str, status| {
        dl.finish_turn(t, text.into(), None, status, None, None).await.expect("finished")
    };
    use TurnStatus::{Cancelled, Complete, Failed, Partial};

    let (id, new) = ask("The same.", Complete).await;
    assert_eq!(live(id).await.len(), 2, "both, while the new one is written");
    assert!(finish(new, "A heap again.", Complete).await);
    assert_eq!(live(id).await, [(5, Complete)]);
    assert!(finish(new, "Better said.", Complete).await, "written again");
    assert_eq!(dl.load(id).await.expect("load").expect("exists").turns[3].1, Some(new));

    // Stopped or failed before that, the new one is the one that goes. A reply that was stopped has words in it, too.
    for (old, status) in [(Complete, Cancelled), (Complete, Failed), (Cancelled, Partial)] {
        let (id, new) = ask("The same.", old).await;
        assert!(!finish(new, "Half a", status).await);
        assert_eq!(live(id).await, [(4, old)]);
        let rec = dl.load(id).await.expect("load").expect("exists");
        assert_eq!(rec.turns[4].0.content, "Half a", "and is kept all the same");
    }
    // There was nothing in the earlier one: then the new one says what went wrong.
    let (id, new) = ask(" ", Failed).await;
    assert!(finish(new, "", Failed).await);
    assert_eq!(live(id).await, [(5, Failed)]);

    // The app was closed in the middle: before a whole text, with a saved half, and after one.
    let (before, _) = ask("The same.", Complete).await;
    let (half, new) = ask("The same.", Complete).await;
    dl.checkpoint_turn(new, "Half".into(), None).await.expect("checkpoint");
    let (after, new) = ask("The same.", Complete).await;
    finish(new, "A heap again.", Complete).await;
    dl.repair_interrupted().await.expect("repair");
    assert_eq!((live(before).await, live(half).await), (vec![(4, Complete)], vec![(4, Complete)]));
    assert_eq!(live(after).await, [(5, Complete)]);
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

#[tokio::test]
async fn only_a_dialogue_without_a_turn_is_removed() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let empty = dl.create(new_dialogue(Seed::None, "Nothing said")).await.expect("create");
    let used = dl.create(new_dialogue(Seed::None, "Something said")).await.expect("create");
    dl.append_turn(used, turn(0, TurnRole::User, "Is time real?", TurnStatus::Complete)).await.expect("append");

    assert!(dl.remove_if_empty(empty).await.expect("remove"));
    assert!(!dl.remove_if_empty(empty).await.expect("twice"));
    assert!(!dl.remove_if_empty(used).await.expect("kept"));
    assert!(dl.load(empty).await.expect("load").is_none());
    assert!(dl.load(used).await.expect("load").is_some());
}

fn everything() -> DialogueQuery {
    DialogueQuery {
        text: None,
        include_archived: true,
        offset: 0,
        limit: 0,
    }
}

/// Deleting only marks the dialogue: it leaves the lists and search, and comes back as it was.
#[tokio::test]
async fn a_trashed_dialogue_is_out_of_sight_and_comes_back_whole() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let (gone, kept) = (
        dl.create(new_dialogue(Seed::None, "on persistence")).await.expect("create"),
        dl.create(new_dialogue(Seed::None, "on vagueness")).await.expect("create"),
    );
    for (d, text) in [(gone, "a ship is its perdurance"), (kept, "a heap is its perdurance")] {
        dl.append_turn(d, turn(1, TurnRole::User, text, TurnStatus::Complete)).await.expect("turn");
    }
    let before = dl.load(gone).await.expect("load").expect("exists");
    assert_eq!(dl.trashed().await.expect("trash"), Vec::new());

    dl.trash(gone).await.expect("trash");
    let listed: Vec<_> = dl.list(everything()).await.expect("list").items.iter().map(|d| d.id).collect();
    assert_eq!(listed, vec![kept]);
    let hits = s.search().everything("perdurance".into(), 0).await.expect("search");
    assert_eq!(hits.len(), 1, "search leaves it out: {hits:?}");
    let trash = dl.trashed().await.expect("trash");
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].dialogue, before.summary);
    let rec = dl.load(gone).await.expect("load").expect("still there");
    assert_eq!(rec.deleted_at, Some(trash[0].deleted_at));
    dl.trash(gone).await.expect("again");
    assert_eq!(dl.trashed().await.expect("trash"), trash, "the first time counts");

    dl.restore(gone).await.expect("restore");
    assert_eq!(dl.load(gone).await.expect("load"), Some(before), "nothing of it changed");
    assert_eq!(dl.list(everything()).await.expect("list").items.len(), 2);
    assert_eq!(s.search().everything("perdurance".into(), 0).await.expect("search").len(), 2);
    assert_eq!(dl.trash(DialogueId::new()).await, Err(StoreError::NotFound));
    assert_eq!(dl.restore(DialogueId::new()).await, Err(StoreError::NotFound));
}

#[tokio::test]
async fn a_new_name_does_not_move_a_dialogue_in_the_lists() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let old = dl.create(new_dialogue(Seed::None, "first")).await.expect("create");
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let new = dl.create(new_dialogue(Seed::None, "second")).await.expect("create");
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let patch = DialogueMetaPatch {
        title: Some("a better name".into()),
        ..Default::default()
    };
    assert_eq!(dl.update_meta(old, patch).await.expect("rename").title, "a better name");
    let listed: Vec<_> = dl.list(everything()).await.expect("list").items.iter().map(|d| d.id).collect();
    assert_eq!(listed, vec![new, old]);
}

#[tokio::test]
async fn only_a_dialogue_in_the_trash_can_be_purged() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let mut ids = Vec::new();
    for title in ["kept", "gone"] {
        let id = dl.create(new_dialogue(Seed::None, title)).await.expect("create");
        dl.append_turn(id, turn(1, TurnRole::User, "Zeno walks.", TurnStatus::Complete)).await.expect("turn");
        ids.push(id);
    }
    dl.trash(ids[1]).await.expect("trash");
    assert_eq!(dl.purge(ids.clone()).await.expect("purge"), vec![ids[1]]);
    assert!(dl.load(ids[0]).await.expect("load").is_some());
    assert!(dl.load(ids[1]).await.expect("load").is_none());
    assert_eq!(s.search().everything("zeno".into(), 0).await.expect("search").len(), 1);
}

/// A way to discuss was chosen, its opening line stands there, and nothing was said: that is not a dialogue yet.
#[tokio::test]
async fn a_dialogue_counts_once_something_was_said() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let id = dl.create(new_dialogue(Seed::None, "Socratic")).await.expect("create");
    for t in [
        turn(1, TurnRole::User, "", TurnStatus::Complete),
        turn(2, TurnRole::Assistant, "What do you hold?", TurnStatus::Complete),
    ] {
        dl.append_turn(id, t).await.expect("turn");
    }
    assert_eq!(dl.list(everything()).await.expect("list").items, Vec::new());
    assert_eq!(s.search().everything("hold".into(), 0).await.expect("search"), Vec::new());
    dl.append_turn(id, turn(3, TurnRole::User, "That heaps exist.", TurnStatus::Complete)).await.expect("turn");
    assert_eq!(dl.list(everything()).await.expect("list").items.len(), 1);
    assert_eq!(s.search().everything("hold".into(), 0).await.expect("search").len(), 1);

    // About a passage, the opening is the model's own work on it: that is kept in sight.
    let seeded = dl.create(new_dialogue(Seed::Text("a passage".into()), "A passage")).await.expect("create");
    dl.append_turn(seeded, turn(1, TurnRole::User, "", TurnStatus::Complete)).await.expect("turn");
    assert_eq!(dl.list(everything()).await.expect("list").items.len(), 2);
}

#[tokio::test]
async fn a_failed_reply_keeps_its_text_and_says_why_beside_it() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let id = dl.create(new_dialogue(Seed::None, "t")).await.expect("create");
    let a = turn(1, TurnRole::Assistant, "", TurnStatus::Streaming);
    dl.append_turn(id, a.clone()).await.expect("turn");
    dl.finish_turn(a.id, "Half of it".into(), None, TurnStatus::Failed, None, Some("It stopped.".into()))
        .await
        .expect("finish");
    let t = dl.load(id).await.expect("load").expect("exists").turns[0].0.clone();
    assert_eq!((t.content.as_str(), t.problem.as_deref(), t.status), ("Half of it", Some("It stopped."), TurnStatus::Failed));
    dl.reopen_turn(a.id).await.expect("reopen");
    let t = dl.load(id).await.expect("load").expect("exists").turns[0].0.clone();
    assert_eq!((t.content.as_str(), t.problem, t.status), ("Half of it", None, TurnStatus::Streaming));
}

#[tokio::test]
async fn a_changed_message_replaces_the_old_exchange_or_nothing_at_all() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    let id = dl.create(new_dialogue(Seed::None, "Holes")).await.expect("create");
    let said = [
        turn(1, TurnRole::User, "Are holes things?", TurnStatus::Complete),
        turn(2, TurnRole::Assistant, "What would one be made of?", TurnStatus::Complete),
        turn(3, TurnRole::User, "Of nothing.", TurnStatus::Complete),
        turn(4, TurnRole::Assistant, "Then is it one?", TurnStatus::Complete),
    ];
    for t in &said {
        dl.append_turn(id, t.clone()).await.expect("append");
    }
    let live = |rec: &crate::DialogueRecord| -> Vec<String> {
        let live = rec.turns.iter().filter(|(t, _)| t.status != TurnStatus::Superseded);
        live.map(|(t, _)| t.content.clone()).collect()
    };

    // A turn whose number is taken can't be stored, and then the old exchange stands as it was.
    let clash = turn(4, TurnRole::User, "Of absence.", TurnStatus::Complete);
    assert!(dl.replace_from(id, 3, clash).await.is_err());
    assert_eq!(live(&dl.load(id).await.expect("load").expect("exists")).len(), 4);

    let new = turn(5, TurnRole::User, "Of absence.", TurnStatus::Complete);
    dl.replace_from(id, 3, new.clone()).await.expect("replace");
    let rec = dl.load(id).await.expect("load").expect("exists");
    assert_eq!(live(&rec), ["Are holes things?", "What would one be made of?", "Of absence."]);
    let old: Vec<_> = rec.turns.iter().filter(|(t, _)| t.status == TurnStatus::Superseded).collect();
    assert_eq!(old.len(), 2, "what was said before is still there");
    assert_eq!(old[0].0.content, "Of nothing.");
    assert!(old.iter().all(|(_, by)| *by == Some(new.id)));
}
