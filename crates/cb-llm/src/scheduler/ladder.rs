//! The failure ladder for structured calls (DESIGN §8.10):
//! 1. `done_reason == length`: retry once with `num_predict` doubled;
//! 2. parse error: local syntactic repair (`local_json_repair`), no model call;
//! 3. validator issues: ONE repair call that appends the specific issues as feedback (never a generic "your JSON was
//!    invalid" prompt: with schema-constrained output the problem is semantic);
//! 4. the deterministic fallback (`StructuredOutput::fallback`), reported as `degraded`.
//!
//! Every attempt is written to the `llm_audit` sink.

use std::sync::Arc;

use cb_types::{
    ChatMessage, GenMetrics, JobOwner, Lane, ModelRole, Priority, PromptRequest, StructuredOutput,
    ValidationIssue,
};

use super::state::{Inner, JobOpts};
use crate::error::LlmError;
use crate::job::{DoneReasonT, GenEvent, GenOutcome, GenRequest, Validated};
use crate::partial_json::PartialJsonString;
use crate::repair::local_json_repair;

/// The streamed field and its callback (`structured_streaming`).
pub(super) type TextSink = (&'static str, Box<dyn Fn(&str) + Send + Sync>);

/// The feedback message of rung 3: the validator's specific issues, nothing generic.
pub(crate) fn feedback_message(issues: &[ValidationIssue]) -> String {
    let mut out = String::from("Your previous answer needs these corrections:\n");
    for i in issues {
        if i.path.is_empty() {
            out.push_str(&format!("- {}\n", i.message));
        } else {
            out.push_str(&format!("- `{}`: {}\n", i.path, i.message));
        }
    }
    out.push_str("Reply again with the complete corrected answer, in the same format.");
    out
}

/// Parses `raw` as `T`, trying the local repair when it does not parse as it is. `Ok((value, repaired))`, or the
/// parse problem as one issue.
fn parse<T: StructuredOutput>(raw: &str) -> Result<(T, bool), ValidationIssue> {
    match serde_json::from_str::<T>(raw) {
        Ok(v) => Ok((v, false)),
        Err(first) => match local_json_repair(raw).map(|fixed| serde_json::from_str::<T>(&fixed)) {
            Some(Ok(v)) => Ok((v, true)),
            Some(Err(e)) => Err(ValidationIssue::fatal(
                "",
                format!("the answer could not be read: {e}"),
            )),
            None => Err(ValidationIssue::fatal(
                "",
                format!("the answer could not be read: {first}"),
            )),
        },
    }
}

fn add_metrics(acc: &mut GenMetrics, m: &GenMetrics) {
    acc.prompt_tokens = acc.prompt_tokens.saturating_add(m.prompt_tokens);
    acc.cached_tokens = acc.cached_tokens.saturating_add(m.cached_tokens);
    acc.output_tokens = acc.output_tokens.saturating_add(m.output_tokens);
    acc.load_ms = acc.load_ms.saturating_add(m.load_ms);
    acc.total_ms = acc.total_ms.saturating_add(m.total_ms);
    acc.tokens_per_s = m.tokens_per_s;
}

fn issue_strings(issues: &[ValidationIssue]) -> Vec<String> {
    issues
        .iter()
        .map(|i| {
            if i.path.is_empty() {
                i.message.clone()
            } else {
                format!("{}: {}", i.path, i.message)
            }
        })
        .collect()
}

impl Inner {
    /// Submits one attempt and waits for it; with `sink`, streams the field while it is generated (a `Restarted`
    /// job stops streaming: the final value arrives with the result).
    async fn attempt(
        self: &Arc<Self>,
        req: GenRequest,
        opts: JobOpts,
        sink: Option<&TextSink>,
    ) -> Result<GenOutcome, LlmError> {
        let handle = self.submit(req, opts);
        if let Some((field, on_text)) = sink {
            let mut extractor = PartialJsonString::new(field);
            let mut live = true;
            while let Ok(ev) = handle.events.recv().await {
                match ev {
                    GenEvent::Content(d) if live => {
                        if let Some(text) = extractor.push(&d) {
                            on_text(&text);
                        }
                    }
                    GenEvent::Restarted { .. } => live = false,
                    GenEvent::Done(_) => break,
                    _ => {}
                }
            }
        }
        handle.finish().await
    }

    pub(super) async fn structured<T: StructuredOutput>(
        self: &Arc<Self>,
        p: PromptRequest,
        priority: Priority,
        models: Vec<ModelRole>,
        owner: JobOwner,
        sink: Option<TextSink>,
    ) -> Result<Validated<T>, LlmError> {
        let schema = T::schema(&p.ctx);
        let opts = JobOpts {
            audited_by_caller: true,
            prompt_id: Some(p.prompt_id),
            prompt_version: Some(p.version),
        };
        let mut messages = p.messages.clone();
        let mut sampling = p.sampling.clone();
        let mut attempts: u8 = 0;
        let mut length_retried = false;
        let mut feedback_sent = false;
        let mut metrics = GenMetrics::default();
        let mut sink = sink;
        let fallback_model = self.state().profiles.fast.name.clone();
        loop {
            attempts = attempts.saturating_add(1);
            let req = GenRequest {
                task: p.task,
                priority,
                models: models.clone(),
                messages: messages.clone(),
                think: p.think,
                sampling: sampling.clone(),
                format: Some(schema.clone()),
                family: p.family,
                owner,
            };
            // Only the first attempt streams: later attempts would re-send text the consumer already has.
            let out = match self.attempt(req, opts, sink.as_ref()).await {
                Ok(o) => o,
                Err(e) => {
                    self.audit_attempt(
                        p.task,
                        opts,
                        &fallback_model,
                        Lane::Cpu,
                        attempts,
                        format!("error: {e}"),
                        Vec::new(),
                        String::new(),
                        None,
                        owner,
                    );
                    return Err(e);
                }
            };
            sink = None;
            add_metrics(&mut metrics, &out.metrics);
            let audit = |outcome: &str, issues: Vec<String>| {
                self.audit_attempt(
                    p.task,
                    opts,
                    &out.model,
                    out.lane,
                    attempts,
                    outcome,
                    issues,
                    out.text.clone(),
                    Some(out.metrics.clone()),
                    owner,
                );
            };
            let truncated = out.done_reason == DoneReasonT::Length;
            if truncated && !length_retried {
                // Rung 1.
                audit("length", Vec::new());
                length_retried = true;
                sampling.num_predict = sampling.num_predict.saturating_mul(2);
                continue;
            }
            let issues = match parse::<T>(&out.text) {
                Ok((mut value, locally_repaired)) => {
                    let issues = value.validate(&p.ctx);
                    if !issues.iter().any(|i| i.fatal) {
                        let repaired = locally_repaired || feedback_sent;
                        audit(
                            if repaired { "repaired" } else { "ok" },
                            issue_strings(&issues),
                        );
                        return Ok(Validated {
                            value,
                            model: out.model.clone(),
                            lane: out.lane,
                            attempts,
                            repaired,
                            degraded: false,
                            raw: out.text.clone(),
                            metrics,
                        });
                    }
                    issues.into_iter().filter(|i| i.fatal).collect::<Vec<_>>()
                }
                Err(issue) => vec![issue],
            };
            if !feedback_sent && !truncated {
                // Rung 3: one repair call with the specific issues.
                audit("invalid", issue_strings(&issues));
                feedback_sent = true;
                messages = p.messages.clone();
                messages.push(ChatMessage::assistant(out.text.clone()));
                messages.push(ChatMessage::user(feedback_message(&issues)));
                continue;
            }
            // Rung 4.
            if let Some(value) = T::fallback(&p.ctx) {
                audit("degraded", issue_strings(&issues));
                return Ok(Validated {
                    value,
                    model: out.model.clone(),
                    lane: out.lane,
                    attempts,
                    repaired: false,
                    degraded: true,
                    raw: out.text.clone(),
                    metrics,
                });
            }
            audit(
                if truncated { "length" } else { "invalid" },
                issue_strings(&issues),
            );
            return Err(if truncated {
                LlmError::Truncated
            } else {
                LlmError::Invalid {
                    issues,
                    raw: out.text.clone(),
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_lists_the_issues_and_never_says_invalid_json() {
        let msg = feedback_message(&[
            ValidationIssue::fatal("tags", "has 7 items; at most 5 are allowed"),
            ValidationIssue::fatal("", "r4 was judged twice"),
        ]);
        assert!(msg.contains("- `tags`: has 7 items; at most 5 are allowed"));
        assert!(msg.contains("- r4 was judged twice"));
        assert!(!msg.to_lowercase().contains("invalid json"));
        assert!(!msg.to_lowercase().contains("json"));
    }
}
