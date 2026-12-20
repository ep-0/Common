//! Append-only prompt assembly within a token budget (§8.9).

use std::ops::Range;

use cb_llm::LlmError;
use cb_types::{ChatMessage, ContextReport, TurnRole, TurnStatus};

/// Token budget of one dialogue prompt (§8.9).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextBudget {
    /// The model's context window.
    pub num_ctx: u32,
    /// Reserved for the reply: 1200; 4096 with think.
    pub reserve_output: u32,
    /// Longer seeds get a head + tail excerpt now and a `seed_brief` at the next fold. 2000.
    pub max_seed: u32,
    /// The "Use my book" `<book>` block. 600.
    pub max_context_block: u32,
    /// The ledger `<record>`. 800.
    pub max_record: u32,
    /// At least this many of the newest turns stay verbatim. 6.
    pub min_verbatim_turns: u32,
    /// Safety margin as a fraction of `num_ctx`. 0.08.
    pub margin: f32,
    /// Fold when the projected next prompt exceeds this fraction of the budget. 0.85.
    pub fold_trigger: f32,
}

impl ContextBudget {
    /// The §8.9 budget for a context of `num_ctx` tokens; `think` reserves 4096 output tokens instead of 1200.
    #[must_use]
    pub fn new(num_ctx: u32, think: bool) -> Self {
        Self {
            num_ctx,
            reserve_output: if think { 4096 } else { 1200 },
            max_seed: 2000,
            max_context_block: 600,
            max_record: 800,
            min_verbatim_turns: 6,
            margin: 0.08,
            fold_trigger: 0.85,
        }
    }

    /// The most tokens a prompt may take: the context without the room for the reply and the safety margin.
    #[must_use]
    pub fn room(&self) -> u32 {
        let margin = (self.num_ctx as f32 * self.margin) as u32;
        self.num_ctx
            .saturating_sub(self.reserve_output)
            .saturating_sub(margin)
    }
}

impl Default for ContextBudget {
    /// `ContextBudget::new(16384, false)`.
    fn default() -> Self {
        Self::new(16384, false)
    }
}

/// The messages to send for the next turn.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptPlan {
    /// Byte-stable: the stored system message, unchanged.
    pub system: String,
    /// Exactly as previously sent (the stored `sent_content` of each kept turn).
    pub history: Vec<ChatMessage>,
    /// The new user message: text + `<guide>`.
    pub new_user: ChatMessage,
    /// Estimated prompt tokens.
    pub estimate: u32,
    pub report: ContextReport,
    /// Turn numbers to fold before the next turn (the projected prompt exceeds `fold_trigger`); `None` if no fold.
    pub needs_fold: Option<Range<u32>>,
}

/// One stored turn as the assembler sees it (from `cb_store::DialogueRecord::turns`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredTurn {
    pub n: u32,
    pub role: TurnRole,
    /// The exact bytes sent (user turns include their original `<guide>`; assistant turns are content only).
    pub sent_content: String,
    /// Superseded turns are skipped.
    pub status: TurnStatus,
    /// Already summarized into the record by a fold (`n <= folded_through`); not re-sent.
    pub folded: bool,
}

/// Pure. The system message is reused byte-for-byte from the dialogue row; history messages are the stored `sent_content`
/// of each turn (user turns include their original `<guide>`), so the prompt is append-only between folds.
///
/// The new user message is `"{new_user_text}\n\n{guide}"` (`guide` = the rendered `<guide>...</guide>`). `est` estimates
/// the tokens of a text (`TokenEstimator::estimate` for the dialogue's model). Fails with
/// `LlmError::ContextOverflow` when the prompt cannot fit the budget.
pub fn assemble(
    stored_system: &str,
    turns: &[StoredTurn],
    new_user_text: &str,
    guide: &str,
    budget: &ContextBudget,
    est: &dyn Fn(&str) -> u32,
) -> Result<PromptPlan, LlmError> {
    let new_user = if guide.is_empty() {
        new_user_text.to_owned()
    } else if new_user_text.is_empty() {
        guide.to_owned()
    } else {
        format!("{new_user_text}\n\n{guide}")
    };
    let live: Vec<&StoredTurn> = turns
        .iter()
        .filter(|t| !t.folded && t.status != TurnStatus::Superseded && t.role != TurnRole::Note)
        .filter(|t| !(t.role == TurnRole::Assistant && t.sent_content.trim().is_empty()))
        .collect();
    let mut costs: Vec<u32> = live.iter().map(|t| est(&t.sent_content)).collect();
    let system_tokens = est(stored_system);
    let new_tokens = est(&new_user);
    let limit = budget.room();
    let mut first = 0usize;
    let total = |first: usize, costs: &[u32]| {
        system_tokens + new_tokens + costs[first..].iter().copied().sum::<u32>()
    };
    // TODO(prototype): fold old turns into a <record> instead of dropping them.
    while total(first, &costs) > limit && live.len() - first > budget.min_verbatim_turns as usize {
        first += 1;
    }
    let estimate = total(first, &costs);
    if estimate > limit {
        return Err(LlmError::ContextOverflow {
            estimated: estimate,
            limit,
        });
    }
    let kept = &live[first..];
    costs.drain(..first);
    let history: Vec<ChatMessage> = kept
        .iter()
        .map(|t| match t.role {
            TurnRole::Assistant => ChatMessage::assistant(t.sent_content.clone()),
            _ => ChatMessage::user(t.sent_content.clone()),
        })
        .collect();
    let needs_fold = (estimate as f32 > limit as f32 * budget.fold_trigger
        && kept.len() > budget.min_verbatim_turns as usize)
        .then(|| {
            let fold_to = kept.len() - budget.min_verbatim_turns as usize;
            kept[0].n..kept[fold_to].n
        });
    let report = ContextReport {
        num_ctx: budget.num_ctx,
        system: system_tokens,
        seed: 0,
        record: 0,
        history: costs.iter().sum::<u32>() + new_tokens,
        reserved: budget.reserve_output,
        folded_turns: turns.iter().filter(|t| t.folded).count() as u32 + first as u32,
    };
    Ok(PromptPlan {
        system: stored_system.to_owned(),
        history,
        new_user: ChatMessage::user(new_user),
        estimate,
        report,
        needs_fold,
    })
}
