//! Validation of model output: the context validators see, their issues, and the traits structured outputs implement.

use serde::{Deserialize, Serialize};

/// What a validator may check model output against.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ValidationCtx {
    /// The note the output is about; quotes and spans are aligned to it.
    pub original: Option<String>,
    /// IDs the model may cite (for example `r1..rN` for annotate).
    pub allowed_ids: Vec<String>,
    /// (turn number, text) of the author's turns, for harvest `user_words` alignment.
    pub user_turns: Vec<(u32, String)>,
    /// Tags the user removed; never re-added.
    pub blocked_tags: Vec<String>,
    /// The passage under critique.
    pub passage: Option<String>,
}

/// One problem found by a validator. Any fatal issue rejects the output.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ValidationIssue {
    /// JSON-pointer-like location, e.g. `quote.text` or `tags[2]`.
    pub path: String,
    pub message: String,
    pub fatal: bool,
}

impl ValidationIssue {
    /// An issue that rejects the output.
    #[must_use]
    pub fn fatal(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
            fatal: true,
        }
    }

    /// An issue that was fixed or tolerated (recorded, output kept).
    #[must_use]
    pub fn non_fatal(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
            fatal: false,
        }
    }
}

/// Checks (and may normalize) a deserialized model output.
pub trait Validate {
    /// May normalize in place. Returns issues; any fatal issue rejects the output.
    fn validate(&mut self, ctx: &ValidationCtx) -> Vec<ValidationIssue>;
}

/// A model output with a JSON schema, a validator and an optional deterministic fallback.
pub trait StructuredOutput: serde::de::DeserializeOwned + Validate + Send + 'static {
    /// The JSON schema sent as `format`; may depend on ctx (e.g., allowed IDs).
    fn schema(ctx: &ValidationCtx) -> serde_json::Value;

    /// Deterministic degraded output used when every repair failed.
    fn fallback(_ctx: &ValidationCtx) -> Option<Self> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize, PartialEq)]
    struct Out {
        title: String,
    }

    impl Validate for Out {
        fn validate(&mut self, _ctx: &ValidationCtx) -> Vec<ValidationIssue> {
            let trimmed = self.title.trim().to_owned();
            self.title = trimmed;
            if self.title.is_empty() {
                vec![ValidationIssue::fatal("title", "empty")]
            } else {
                Vec::new()
            }
        }
    }

    impl StructuredOutput for Out {
        fn schema(_ctx: &ValidationCtx) -> serde_json::Value {
            serde_json::json!({"type": "object", "properties": {"title": {"type": "string"}}, "required": ["title"]})
        }
    }

    #[test]
    fn traits_are_implementable_and_fallback_defaults_to_none() {
        let ctx = ValidationCtx::default();
        let mut out: Out = serde_json::from_str(r#"{"title": "  Hi  "}"#).expect("parse");
        assert!(out.validate(&ctx).is_empty());
        assert_eq!(out.title, "Hi");
        let mut empty = Out { title: " ".into() };
        let issues = empty.validate(&ctx);
        assert!(issues.iter().any(|i| i.fatal));
        assert!(Out::fallback(&ctx).is_none());
        assert_eq!(Out::schema(&ctx)["required"][0], "title");
        assert!(!ValidationIssue::non_fatal("a", "b").fatal);
    }
}
