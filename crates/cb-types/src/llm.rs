//! Pure LLM request data shared by cb-prompts, cb-llm, cb-enrich and cb-dialogue.

use serde::{Deserialize, Serialize};

use crate::ids::{DialogueId, DocId, EntryId, JobId, Timestamp};
use crate::validate::ValidationCtx;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    #[must_use]
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
        }
    }

    #[must_use]
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
        }
    }

    #[must_use]
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
        }
    }
}

/// Per-request sampling options (never load-time options; those live in the model profile).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sampling {
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub min_p: f32,
    /// Acts only within `repeat_last_n`.
    pub presence_penalty: f32,
    pub repeat_penalty: f32,
    /// 64.
    pub repeat_last_n: i32,
    pub num_predict: i32,
    pub seed: Option<i64>,
    pub stop: Vec<String>,
}

/// The configured model roles (§4.3 profiles).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    Primary,
    Fast,
    Embedding,
    Deep,
}

/// The scheduler's three concurrent lanes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    Gpu,
    Cpu,
    Embed,
}

/// Job priority; lower is more urgent (`Interactive < UserVisible < Background < Idle`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Interactive = 0,
    UserVisible = 1,
    Background = 2,
    Idle = 3,
}

/// What a model call is for (affinity, sampling presets, audit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Analyze,
    AnalyzeKind,
    AnalyzeTags,
    /// Split strategy.
    AnalyzeQueries,
    Rephrase,
    Gloss,
    Verify,
    Annotate,
    Harvest,
    Ledger,
    Critic,
    SeedBrief,
    ClusterLabel,
    DialogueTurn,
    DialoguePrefill,
    Prewarm,
    Embed,
    Calibrate,
}

/// Who a job belongs to; `Scheduler::cancel_owner` cancels every job of an owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobOwner {
    Entry(EntryId),
    Dialogue(DialogueId),
    Doc(DocId),
    Transient(JobId),
    System,
}

/// Generation metrics derived from Ollama's counters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GenMetrics {
    pub prompt_tokens: u32,
    pub cached_tokens: u32,
    pub output_tokens: u32,
    pub load_ms: u32,
    pub total_ms: u32,
    pub tokens_per_s: f32,
}

/// A fully rendered prompt ready to schedule (built by cb-prompts, executed by cb-llm).
///
/// Serialize-only: `prompt_id` and `family` are `&'static str` names from the prompt catalog.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PromptRequest {
    pub prompt_id: &'static str,
    pub version: u32,
    pub family: &'static str,
    pub task: TaskKind,
    pub messages: Vec<ChatMessage>,
    pub sampling: Sampling,
    pub think: bool,
    pub ctx: ValidationCtx,
}

/// One row of the local `llm_audit` ring (last 500 calls).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LlmAuditRecord {
    pub at: Timestamp,
    pub task: TaskKind,
    pub prompt_id: Option<String>,
    pub prompt_version: Option<u32>,
    pub model: String,
    pub lane: Lane,
    pub attempt: u8,
    pub outcome: String,
    pub issues: Vec<String>,
    pub raw: String,
    pub metrics: Option<GenMetrics>,
    pub owner: Option<JobOwner>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{round_trip, ts};

    #[test]
    fn priority_orders_by_urgency() {
        assert!(Priority::Interactive < Priority::UserVisible);
        assert!(Priority::UserVisible < Priority::Background);
        assert!(Priority::Background < Priority::Idle);
        assert_eq!(Priority::Idle as u8, 3);
        assert_eq!(
            round_trip(&Priority::UserVisible),
            serde_json::json!("user_visible")
        );
    }

    #[test]
    fn chat_message_constructors() {
        assert_eq!(ChatMessage::system("s").role, ChatRole::System);
        assert_eq!(ChatMessage::user("u").content, "u");
        assert_eq!(ChatMessage::assistant("a").role, ChatRole::Assistant);
        assert_eq!(
            round_trip(&ChatMessage::user("hi")),
            serde_json::json!({"role": "user", "content": "hi"})
        );
    }

    #[test]
    fn audit_record_round_trips() {
        let rec = LlmAuditRecord {
            at: ts("2026-12-15T10:00:00Z"),
            task: TaskKind::AnalyzeQueries,
            prompt_id: Some("analyze".into()),
            prompt_version: Some(1),
            model: "qwen3.5:9b".into(),
            lane: Lane::Gpu,
            attempt: 2,
            outcome: "repaired".into(),
            issues: vec!["tags[3]: not in vocabulary".into()],
            raw: "{}".into(),
            metrics: Some(GenMetrics {
                prompt_tokens: 900,
                cached_tokens: 850,
                output_tokens: 120,
                ..GenMetrics::default()
            }),
            owner: Some(JobOwner::Entry(EntryId::new())),
        };
        let json = round_trip(&rec);
        assert_eq!(json["task"], "analyze_queries");
        assert_eq!(json["lane"], "gpu");
        round_trip(&JobOwner::System);
        round_trip(&JobOwner::Transient(JobId::new()));
        assert_eq!(
            round_trip(&ModelRole::Embedding),
            serde_json::json!("embedding")
        );
    }

    #[test]
    fn prompt_request_serializes() {
        let p = PromptRequest {
            prompt_id: "gloss",
            version: 1,
            family: "catalog",
            task: TaskKind::Gloss,
            messages: vec![ChatMessage::system("sys"), ChatMessage::user("note")],
            sampling: Sampling {
                temperature: 0.2,
                top_p: 0.9,
                top_k: 20,
                min_p: 0.0,
                presence_penalty: 0.0,
                repeat_penalty: 1.0,
                repeat_last_n: 64,
                num_predict: 400,
                seed: Some(7),
                stop: vec![],
            },
            think: false,
            ctx: ValidationCtx {
                original: Some("note".into()),
                ..ValidationCtx::default()
            },
        };
        let json = serde_json::to_value(&p).expect("serialize");
        assert_eq!(json["prompt_id"], "gloss");
        assert_eq!(json["ctx"]["original"], "note");
        assert_eq!(p.clone(), p);
    }
}
