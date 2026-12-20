//! The failure ladder of DESIGN §8.10 over FakeOllama: length -> retry with `num_predict` doubled; parse error ->
//! local repair; validator issues -> one feedback repair (never an "invalid JSON" prompt); then the fallback.

use std::sync::{Arc, Mutex};

use cb_llm::{GenEvent, LlmError};
use cb_testkit::{OllamaScript, ScriptedReply};
use cb_types::{
    ChatMessage, JobOwner, ModelRole, Priority, PromptRequest, StructuredOutput, TaskKind,
    Validate, ValidationCtx, ValidationIssue,
};
use serde::Deserialize;

use crate::common::*;

#[derive(Debug, Deserialize)]
struct Title {
    title: String,
}

impl Validate for Title {
    fn validate(&mut self, _ctx: &ValidationCtx) -> Vec<ValidationIssue> {
        if self.title.contains("bad") {
            vec![ValidationIssue::fatal(
                "title",
                "must not repeat the note's first line",
            )]
        } else {
            Vec::new()
        }
    }
}

impl StructuredOutput for Title {
    fn schema(_ctx: &ValidationCtx) -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {"title": {"type": "string"}}, "required": ["title"]})
    }
}

/// The same output with a deterministic fallback.
#[derive(Debug, Deserialize)]
struct TitleOr {
    title: String,
}

impl Validate for TitleOr {
    fn validate(&mut self, ctx: &ValidationCtx) -> Vec<ValidationIssue> {
        Title {
            title: self.title.clone(),
        }
        .validate(ctx)
    }
}

impl StructuredOutput for TitleOr {
    fn schema(ctx: &ValidationCtx) -> serde_json::Value {
        Title::schema(ctx)
    }

    fn fallback(_ctx: &ValidationCtx) -> Option<Self> {
        Some(Self {
            title: "Untitled".into(),
        })
    }
}

fn prompt(id: &'static str) -> PromptRequest {
    PromptRequest {
        prompt_id: id,
        version: 3,
        family: "gloss",
        task: TaskKind::Gloss,
        messages: vec![
            ChatMessage::system(format!("{id}: title the note. Answer with JSON.")),
            ChatMessage::user("A note about rivers."),
        ],
        sampling: sampling(),
        think: false,
        ctx: ValidationCtx::default(),
    }
}

async fn harness(replies: Vec<(&str, Vec<ScriptedReply>)>) -> H {
    start(Setup {
        script: OllamaScript {
            models: installed(),
            replies: replies
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
            ..OllamaScript::default()
        },
        ..Setup::default()
    })
    .await
}

fn chats(h: &H, key: &str) -> Vec<cb_testkit::RecordedRequest> {
    h.fake
        .requests()
        .into_iter()
        .filter(|r| is_generating_chat(r) && system_of(r).contains(key))
        .collect()
}

fn outcomes(h: &H) -> Vec<String> {
    h.audit
        .lock()
        .unwrap()
        .iter()
        .map(|r| r.outcome.clone())
        .collect()
}

#[tokio::test]
async fn length_then_retry_with_num_predict_doubled() {
    let h = harness(vec![(
        "ladder-length",
        vec![
            ScriptedReply::Length("{\"title\": \"Riv".into()),
            ScriptedReply::Content("{\"title\": \"Rivers\"}".into()),
        ],
    )])
    .await;
    let v = h
        .sched
        .structured::<Title>(
            prompt("ladder-length"),
            Priority::Background,
            vec![ModelRole::Fast],
            JobOwner::System,
        )
        .await
        .unwrap();
    assert_eq!(v.value.title, "Rivers");
    assert_eq!((v.attempts, v.repaired, v.degraded), (2, false, false));
    let reqs = chats(&h, "ladder-length");
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        reqs[0].body["options"]["num_predict"],
        serde_json::json!(256)
    );
    assert_eq!(
        reqs[1].body["options"]["num_predict"],
        serde_json::json!(512)
    );
    assert!(
        reqs.iter()
            .all(|r| r.body["format"].is_object() && r.body["think"] == serde_json::json!(false))
    );
    assert_eq!(outcomes(&h), vec!["length", "ok"]);
    let audit = h.audit.lock().unwrap().clone();
    assert_eq!(audit[0].prompt_id.as_deref(), Some("ladder-length"));
    assert_eq!(audit[1].prompt_version, Some(3));
    assert_eq!(audit[1].attempt, 2);
    h.check();
}

#[tokio::test]
async fn parse_error_is_repaired_locally() {
    let h = harness(vec![(
        "ladder-parse",
        vec![ScriptedReply::Content(
            "Here it is:\n```json\n{\"title\": \"Rivers\",}\n```".into(),
        )],
    )])
    .await;
    let v = h
        .sched
        .structured::<Title>(
            prompt("ladder-parse"),
            Priority::Background,
            vec![ModelRole::Fast],
            JobOwner::System,
        )
        .await
        .unwrap();
    assert_eq!(v.value.title, "Rivers");
    assert_eq!((v.attempts, v.repaired, v.degraded), (1, true, false));
    assert_eq!(
        chats(&h, "ladder-parse").len(),
        1,
        "no model call for a syntactic repair"
    );
    assert_eq!(outcomes(&h), vec!["repaired"]);
    h.check();
}

#[tokio::test]
async fn validator_issues_get_one_feedback_repair() {
    let h = harness(vec![(
        "ladder-feedback",
        vec![
            ScriptedReply::Content("{\"title\": \"bad title\"}".into()),
            ScriptedReply::Content("{\"title\": \"Rivers\"}".into()),
        ],
    )])
    .await;
    let v = h
        .sched
        .structured::<Title>(
            prompt("ladder-feedback"),
            Priority::Background,
            vec![ModelRole::Fast],
            JobOwner::System,
        )
        .await
        .unwrap();
    assert_eq!(v.value.title, "Rivers");
    assert_eq!((v.attempts, v.repaired, v.degraded), (2, true, false));
    let reqs = chats(&h, "ladder-feedback");
    assert_eq!(reqs.len(), 2);
    let msgs = reqs[1].body["messages"].as_array().unwrap();
    let n = msgs.len();
    assert_eq!(msgs[n - 2]["role"], "assistant");
    assert_eq!(msgs[n - 2]["content"], "{\"title\": \"bad title\"}");
    let feedback = msgs[n - 1]["content"].as_str().unwrap();
    assert_eq!(msgs[n - 1]["role"], "user");
    assert!(
        feedback.contains("`title`: must not repeat the note's first line"),
        "{feedback}"
    );
    assert!(
        !feedback.to_lowercase().contains("invalid json"),
        "{feedback}"
    );
    assert_eq!(outcomes(&h), vec!["invalid", "repaired"]);
    h.check();
}

#[tokio::test]
async fn invalid_twice_falls_back_or_fails() {
    let h = harness(vec![(
        "ladder-fallback",
        vec![ScriptedReply::Content("{\"title\": \"bad\"}".into())],
    )])
    .await;
    let v = h
        .sched
        .structured::<TitleOr>(
            prompt("ladder-fallback"),
            Priority::Background,
            vec![ModelRole::Fast],
            JobOwner::System,
        )
        .await
        .unwrap();
    assert_eq!(v.value.title, "Untitled");
    assert_eq!((v.attempts, v.repaired, v.degraded), (2, false, true));
    assert_eq!(outcomes(&h), vec!["invalid", "degraded"]);

    let err = h
        .sched
        .structured::<Title>(
            prompt("ladder-fallback"),
            Priority::Background,
            vec![ModelRole::Fast],
            JobOwner::System,
        )
        .await
        .unwrap_err();
    match err {
        LlmError::Invalid { issues, raw } => {
            assert_eq!(issues[0].path, "title");
            assert_eq!(raw, "{\"title\": \"bad\"}");
        }
        other => panic!("{other:?}"),
    }
    h.check();
}

#[tokio::test]
async fn truncated_twice_without_fallback_is_truncated() {
    let h = harness(vec![(
        "ladder-trunc",
        vec![ScriptedReply::Length("{\"title\": \"Riv".into())],
    )])
    .await;
    let err = h
        .sched
        .structured::<Title>(
            prompt("ladder-trunc"),
            Priority::Background,
            vec![ModelRole::Fast],
            JobOwner::System,
        )
        .await
        .unwrap_err();
    assert_eq!(err, LlmError::Truncated);
    assert_eq!(chats(&h, "ladder-trunc").len(), 2);
    h.check();
}

#[tokio::test]
async fn streaming_one_field() {
    let h = harness(vec![(
        "ladder-stream",
        vec![ScriptedReply::Content(
            "{\"title\": \"Rivers and the sea\"}".into(),
        )],
    )])
    .await;
    let seen = Arc::new(Mutex::new(String::new()));
    let sink = Arc::clone(&seen);
    let v = h
        .sched
        .structured_streaming::<Title>(
            prompt("ladder-stream"),
            Priority::Interactive,
            vec![ModelRole::Primary],
            JobOwner::System,
            "title",
            Box::new(move |t| sink.lock().unwrap().push_str(t)),
        )
        .await
        .unwrap();
    assert_eq!(v.value.title, "Rivers and the sea");
    assert_eq!(*seen.lock().unwrap(), "Rivers and the sea");
    h.check();
}

/// Whoever waits for a structured answer hears of every attempt, from the queue to the end.
#[tokio::test]
async fn a_watched_call_tells_what_comes() {
    let h = harness(vec![(
        "ladder-watch",
        vec![
            ScriptedReply::WithThinking { thinking: "hm".into(), content: "{\"title\": \"bad\"}".into() },
            ScriptedReply::Content("{\"title\": \"Rivers\"}".into()),
        ],
    )])
    .await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let v = h
        .sched
        .structured_watched::<Title>(
            prompt("ladder-watch"),
            Priority::Interactive,
            vec![ModelRole::Deep, ModelRole::Primary],
            JobOwner::System,
            Box::new(move |ev| {
                let name = match ev {
                    GenEvent::Queued { .. } => "queued",
                    GenEvent::Loading { .. } => "loading",
                    GenEvent::Started { .. } => "started",
                    GenEvent::Restarted { .. } => "restarted",
                    GenEvent::Thinking(_) => "thinking",
                    GenEvent::Content(_) => "content",
                    GenEvent::Done(_) => "done",
                };
                let mut seen = sink.lock().unwrap();
                if seen.last() != Some(&name) {
                    seen.push(name);
                }
            }),
        )
        .await
        .unwrap();
    assert_eq!((v.value.title.as_str(), v.attempts), ("Rivers", 2));
    let once = ["queued", "loading", "started", "thinking", "content", "done", "queued", "started", "content", "done"];
    assert_eq!(*seen.lock().unwrap(), once);
    h.check();
}
