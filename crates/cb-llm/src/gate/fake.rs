//! `FakeAsker`: scripted answers to the lifecycle gate's questions, for tests (enabled for dependents by the `testing`
//! feature: cb-enrich, cb-dialogue, cb-semantic and cb-core list `cb-llm = { workspace = true, features = ["testing"] }`
//! under `[dev-dependencies]`).

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use cb_types::UserQuestion;
use futures::future::BoxFuture;

use super::{CHOICE_ALLOW, CHOICE_DENY};
use crate::seams::Asker;

/// One scripted answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FakeAnswer {
    /// Answers [`CHOICE_ALLOW`]: displacing the foreign model is approved.
    Allow,
    /// Answers [`CHOICE_DENY`].
    Deny,
    /// Dismisses the question (`None`).
    Dismiss,
}

/// Scripted answers per model; records every [`UserQuestion`] asked.
///
/// A question is about the scripted model whose name appears first in its title, then its body (the gate names the
/// foreign model first: "Another app has qwen3.5:4b loaded..."). Each model's answers are used in order and the last
/// one repeats; a question naming no scripted model is dismissed. Tests that approve everything set
/// `allow_evict_foreign = Some(true)` instead and pass the expected models to
/// `cb_testkit::assert_no_unapproved_foreign_eviction` themselves.
#[derive(Debug, Default)]
pub struct FakeAsker {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    scripts: HashMap<String, Script>,
    remember: bool,
    questions: Vec<UserQuestion>,
    approved: Vec<String>,
}

#[derive(Debug)]
struct Script {
    answers: Vec<FakeAnswer>,
    next: usize,
}

impl Script {
    fn take(&mut self) -> FakeAnswer {
        let i = self.next.min(self.answers.len().saturating_sub(1));
        self.next = self.next.saturating_add(1);
        self.answers.get(i).copied().unwrap_or(FakeAnswer::Dismiss)
    }
}

impl FakeAsker {
    /// An asker that dismisses every question until scripted.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Scripts the answers for questions about `model`, in order (the last one repeats).
    #[must_use]
    pub fn with_answers(self, model: &str, answers: impl IntoIterator<Item = FakeAnswer>) -> Self {
        self.set_answers(model, answers);
        self
    }

    /// Ticks "Remember" on every Allow or Deny answer.
    #[must_use]
    pub fn with_remember(self, remember: bool) -> Self {
        self.lock().remember = remember;
        self
    }

    /// Replaces the script for `model` (usable after the asker was handed to the scheduler).
    pub fn set_answers(&self, model: &str, answers: impl IntoIterator<Item = FakeAnswer>) {
        let answers: Vec<FakeAnswer> = answers.into_iter().collect();
        self.lock()
            .scripts
            .insert(model.to_owned(), Script { answers, next: 0 });
    }

    /// Every question asked, in order.
    #[must_use]
    pub fn questions(&self) -> Vec<UserQuestion> {
        self.lock().questions.clone()
    }

    /// Models whose question was answered Allow, without duplicates, in first-approval order: the `approved` argument
    /// of `cb_testkit::assert_no_unapproved_foreign_eviction`.
    #[must_use]
    pub fn approved(&self) -> Vec<String> {
        self.lock().approved.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answer(&self, q: UserQuestion) -> Option<(String, bool)> {
        let mut state = self.lock();
        let text = format!("{}\n{}", q.title, q.body);
        let model = state
            .scripts
            .keys()
            .filter_map(|m| text.find(m.as_str()).map(|at| (at, m.clone())))
            .min_by(|(a, am), (b, bm)| a.cmp(b).then_with(|| bm.len().cmp(&am.len())))
            .map(|(_, m)| m);
        state.questions.push(q);
        let answer = match model.as_deref().and_then(|m| state.scripts.get_mut(m)) {
            Some(script) => script.take(),
            None => FakeAnswer::Dismiss,
        };
        let remember = state.remember;
        match answer {
            FakeAnswer::Allow => {
                if let Some(m) = model
                    && !state.approved.contains(&m)
                {
                    state.approved.push(m);
                }
                Some((CHOICE_ALLOW.to_owned(), remember))
            }
            FakeAnswer::Deny => Some((CHOICE_DENY.to_owned(), remember)),
            FakeAnswer::Dismiss => None,
        }
    }
}

impl Asker for FakeAsker {
    fn ask(&self, q: UserQuestion) -> BoxFuture<'static, Option<(String, bool)>> {
        let answer = self.answer(q);
        Box::pin(futures::future::ready(answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cb_types::QuestionId;

    fn question(body: &str) -> UserQuestion {
        UserQuestion {
            id: QuestionId::new(),
            title: "Another app is using a model".into(),
            body: body.into(),
            choices: vec![
                (CHOICE_ALLOW.into(), "Unload it".into()),
                (CHOICE_DENY.into(), "Keep it".into()),
            ],
            default_choice: CHOICE_DENY.into(),
            offer_remember: true,
        }
    }

    #[test]
    fn scripted_answers_repeat_the_last_and_record_approvals() {
        let asker =
            FakeAsker::new().with_answers("llama3:8b", [FakeAnswer::Deny, FakeAnswer::Allow]);
        let q = || question("Another app has llama3:8b loaded. Unload it and load qwen3.5:9b?");
        assert_eq!(
            futures::executor::block_on(asker.ask(q())),
            Some((CHOICE_DENY.to_owned(), false))
        );
        assert!(asker.approved().is_empty());
        for _ in 0..2 {
            assert_eq!(
                futures::executor::block_on(asker.ask(q())),
                Some((CHOICE_ALLOW.to_owned(), false))
            );
        }
        assert_eq!(asker.approved(), vec!["llama3:8b".to_owned()]);
        assert_eq!(asker.questions().len(), 3);
    }

    #[test]
    fn unscripted_questions_are_dismissed_and_remember_is_reported() {
        let asker = FakeAsker::new().with_remember(true);
        assert_eq!(
            futures::executor::block_on(asker.ask(question("qwen3.5:4b"))),
            None
        );
        assert_eq!(asker.questions().len(), 1);
        asker.set_answers("qwen3.5:4b", [FakeAnswer::Allow]);
        assert_eq!(
            futures::executor::block_on(asker.ask(question("qwen3.5:4b"))),
            Some((CHOICE_ALLOW.to_owned(), true))
        );
        assert_eq!(asker.approved(), vec!["qwen3.5:4b".to_owned()]);
    }

    #[test]
    fn the_first_named_scripted_model_wins() {
        let asker = FakeAsker::new()
            .with_answers("qwen3.5:9b", [FakeAnswer::Deny])
            .with_answers("llama3:8b", [FakeAnswer::Allow]);
        let a = futures::executor::block_on(asker.ask(question(
            "Another app has llama3:8b loaded. Unload it and load qwen3.5:9b?",
        )));
        assert_eq!(a, Some((CHOICE_ALLOW.to_owned(), false)));
        assert_eq!(asker.approved(), vec!["llama3:8b".to_owned()]);
    }
}
