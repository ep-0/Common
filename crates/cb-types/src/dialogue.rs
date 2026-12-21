//! Dialogue data: modes, turns, seeds, per-turn options, state views, harvest and critique.

use serde::{Deserialize, Serialize};

use crate::depth::Depth;
use crate::entry::{EntryKind, ModelProvenance, TextAuthor};
use crate::ids::{DialogueId, DocId, EntryId, Timestamp, TurnId};
use crate::llm::GenMetrics;
use crate::working::Working;

/// Dialogue modes (§2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueMode {
    Open,
    Clarify,
    Socratic,
    DevilsAdvocate,
    Steelman,
    Dialectic,
    FiveWhys,
    Feynman,
    PreMortem,
    Analogy,
    EssayCritic,
    Toulmin,
    Crux,
    Quaestio,
    Interlocutor,
}

impl DialogueMode {
    /// Every mode, in declaration order (one `ModeSpec` each in cb-prompts).
    pub const ALL: [DialogueMode; 15] = [
        DialogueMode::Open,
        DialogueMode::Clarify,
        DialogueMode::Socratic,
        DialogueMode::DevilsAdvocate,
        DialogueMode::Steelman,
        DialogueMode::Dialectic,
        DialogueMode::FiveWhys,
        DialogueMode::Feynman,
        DialogueMode::PreMortem,
        DialogueMode::Analogy,
        DialogueMode::EssayCritic,
        DialogueMode::Toulmin,
        DialogueMode::Crux,
        DialogueMode::Quaestio,
        DialogueMode::Interlocutor,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole {
    User,
    Assistant,
    Note,
}

impl TurnRole {
    /// Every variant, in the order of the `dialogue_turns.role` CHECK list.
    pub const ALL: [TurnRole; 3] = [TurnRole::User, TurnRole::Assistant, TurnRole::Note];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    Streaming,
    Complete,
    Partial,
    Cancelled,
    Failed,
    Superseded,
}

impl TurnStatus {
    /// Every variant, in the order of the `dialogue_turns.status` CHECK list.
    pub const ALL: [TurnStatus; 6] = [
        TurnStatus::Streaming,
        TurnStatus::Complete,
        TurnStatus::Partial,
        TurnStatus::Cancelled,
        TurnStatus::Failed,
        TurnStatus::Superseded,
    ];
}

/// One dialogue turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub id: TurnId,
    pub n: u32,
    pub role: TurnRole,
    /// Shown.
    pub content: String,
    /// Exact bytes sent, incl. `<guide>`.
    pub sent_content: String,
    pub thinking: Option<String>,
    pub mode: DialogueMode,
    pub move_id: Option<String>,
    pub status: TurnStatus,
    pub model: Option<String>,
    pub metrics: Option<GenMetrics>,
    /// Why the reply could not be finished, in one plain sentence. Never part of `content`.
    #[serde(default)]
    pub problem: Option<String>,
    pub created_at: Timestamp,
}

/// What a dialogue starts from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seed {
    None,
    Entry(EntryId),
    Selection {
        doc: DocId,
        text: String,
        start: usize,
    },
    Text(String),
    /// An idea from the lessons for a book.
    Lesson(Box<crate::LessonSeed>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartDialogue {
    pub mode: DialogueMode,
    pub seed: Seed,
    pub title: Option<String>,
    pub first_message: Option<String>,
    pub challenge: Challenge,
    pub use_book: bool,
    /// How long the first reply may take; `None`: as it is set.
    pub depth: Option<Depth>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthHint {
    Shorter,
    #[default]
    Normal,
    Longer,
}

/// Options for one reply.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnOptions {
    /// How long the AI may take; `None`: as it is set (`DialogueSettings::depth`).
    pub depth: Option<Depth>,
    pub length: LengthHint,
    pub move_id: Option<String>,
    pub steer: Option<String>,
}

/// Always applied through `control(id, ..)`, so every control carries its DialogueId.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueControl {
    SwitchMode(DialogueMode),
    SetChallenge(Challenge),
    NextPhase,
    Rename(String),
    Archive(bool),
    SetUseBook(bool),
}

/// The app-owned phase machine as the UI sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeStateView {
    pub phase: Option<String>,
    pub phases: Vec<String>,
    pub phase_ix: usize,
    /// (id, label) for Alt+1..4.
    pub moves: Vec<(String, String)>,
    pub card: Vec<(String, String)>,
    pub moves_used: Vec<String>,
    pub turn: u32,
    pub challenge: Challenge,
    pub use_book: bool,
}

/// Token budget of the current prompt, by part.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ContextReport {
    pub num_ctx: u32,
    pub system: u32,
    pub seed: u32,
    pub record: u32,
    pub history: u32,
    pub reserved: u32,
    pub folded_turns: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DialogueView {
    pub id: DialogueId,
    pub mode: DialogueMode,
    pub title: String,
    pub seed: Seed,
    /// The note or passage the dialogue began with, as the model was given it (only a very long one lacks its middle);
    /// empty if it began with nothing.
    pub seed_text: String,
    pub turns: Vec<Turn>,
    pub state: ModeStateView,
    pub context: ContextReport,
    /// The reply being written now, if any.
    #[serde(default)]
    pub writing: Option<Working>,
    /// What the lesson offers now, in a dialogue about an idea from a book.
    #[serde(default)]
    pub lesson: Option<crate::LessonNow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueSummary {
    pub id: DialogueId,
    pub mode: DialogueMode,
    pub title: String,
    pub turns: u32,
    pub updated_at: Timestamp,
}

/// A dialogue in the trash. Nothing of it is gone: `restore_dialogue` brings it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashedDialogue {
    pub dialogue: DialogueSummary,
    pub deleted_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueQuery {
    pub text: Option<String>,
    pub include_archived: bool,
    pub offset: u32,
    pub limit: u32,
}

/// Kinds of harvested insight (`entries.insight_kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsightKind {
    Claim,
    Definition,
    Distinction,
    Objection,
    Question,
    Analogy,
    Example,
    ReadingLead,
}

impl InsightKind {
    /// Every variant, in the order of the `entries.insight_kind` CHECK list.
    pub const ALL: [InsightKind; 8] = [
        InsightKind::Claim,
        InsightKind::Definition,
        InsightKind::Distinction,
        InsightKind::Objection,
        InsightKind::Question,
        InsightKind::Analogy,
        InsightKind::Example,
        InsightKind::ReadingLead,
    ];

    /// Fixes the DistillOut/EntryKind mismatch: Question -> EntryKind::Question; every other insight kind (claim,
    /// definition, distinction, objection, analogy, example, reading_lead) -> EntryKind::Insight, with the InsightKind
    /// kept in entries.insight_kind.
    #[must_use]
    pub fn entry_kind(self) -> EntryKind {
        match self {
            InsightKind::Question => EntryKind::Question,
            InsightKind::Claim
            | InsightKind::Definition
            | InsightKind::Distinction
            | InsightKind::Objection
            | InsightKind::Analogy
            | InsightKind::Example
            | InsightKind::ReadingLead => EntryKind::Insight,
        }
    }
}

/// One insight proposed by harvest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsightCandidate {
    pub statement: String,
    pub kind: InsightKind,
    pub turns: Vec<u32>,
    /// The author's exact words (aligned to an author turn), if any.
    pub user_words: Option<String>,
}

impl InsightCandidate {
    /// `user_words` present (and not blank) -> `TextAuthor::User`, else `TextAuthor::Model`. The candidate does not
    /// record which model distilled it, so the model name here is empty; callers that know it use
    /// [`InsightCandidate::author_with`].
    #[must_use]
    pub fn author(&self) -> TextAuthor {
        self.author_with("")
    }

    /// Like [`InsightCandidate::author`], naming `model` as the author when the statement is model-authored.
    #[must_use]
    pub fn author_with(&self, model: &str) -> TextAuthor {
        match self.user_words.as_deref() {
            Some(words) if !words.trim().is_empty() => TextAuthor::User,
            _ => TextAuthor::Model {
                model: model.to_owned(),
            },
        }
    }

    /// Whether one of these texts says the point already, in the same words.
    #[must_use]
    pub fn is_among(&self, texts: &[String]) -> bool {
        let words = |t: &str| -> Vec<String> {
            t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
        };
        let said: Vec<_> = [Some(&self.statement), self.user_words.as_ref()].into_iter().flatten().map(|t| words(t)).collect();
        texts.iter().map(|t| words(t)).any(|t| !t.is_empty() && said.contains(&t))
    }
}

/// What a critical reader asks about: the reasoning, never the style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CritiqueIssue {
    /// The step needs something that is not said.
    Premise,
    /// A word is used in two senses.
    Ambiguity,
    /// The conclusion does not follow.
    Inference,
    /// A case in which the claim is false.
    Counterexample,
    /// A claim that is neither argued for nor obvious.
    Support,
}

/// One question or objection about an exact range of the essay. It never holds words to put there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CritiqueComment {
    /// Byte range in the document (passage offsets + base offset).
    pub range: (usize, usize),
    pub quote: String,
    pub issue: CritiqueIssue,
    pub comment: String,
}

/// Stance of the dialogue partner (the guide's stance line).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Challenge {
    Gentle,
    Firm,
    Relentless,
}

/// What the user is doing; feeds the scheduler's GPU reservation and yields (§6.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    #[default]
    Idle,
    Writing,
    Composing {
        dialogue: DialogueId,
    },
    AwaitingReply {
        dialogue: DialogueId,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarvestResult {
    pub insights: Vec<InsightCandidate>,
    pub thesis_suggestion: Option<String>,
    pub open_questions: Vec<String>,
    pub strongest_unanswered_objection: Option<String>,
}

/// What save_insights hands to `cb_store::Entries::create_insights`. Capture cannot express model authorship or
/// insight_kind, so insights get their own constructor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsightCapture {
    pub dialogue: DialogueId,
    pub turns: Vec<TurnId>,
    pub kind: InsightKind,
    /// The author's exact words (author User) or the distilled statement (author Model).
    pub original: String,
    pub author: TextAuthor,
    /// (statement, provenance): stored as a `RefinementKind::Distilled` refinement, status ok, when `original` is the
    /// author's words.
    pub distilled: Option<(String, ModelProvenance)>,
    pub tags: Vec<String>,
    /// Adds `entry_links(kind = 'derived_from')`.
    pub seed: Option<EntryId>,
    pub private: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{assert_db_strings, round_trip, ts};

    #[test]
    fn turn_role_and_status_all_match_db() {
        for r in TurnRole::ALL {
            match r {
                TurnRole::User | TurnRole::Assistant | TurnRole::Note => {}
            }
        }
        assert_db_strings(&TurnRole::ALL, &["user", "assistant", "note"]);
        for s in TurnStatus::ALL {
            match s {
                TurnStatus::Streaming
                | TurnStatus::Complete
                | TurnStatus::Partial
                | TurnStatus::Cancelled
                | TurnStatus::Failed
                | TurnStatus::Superseded => {}
            }
        }
        assert_db_strings(
            &TurnStatus::ALL,
            &[
                "streaming",
                "complete",
                "partial",
                "cancelled",
                "failed",
                "superseded",
            ],
        );
    }

    #[test]
    fn insight_kind_all_matches_db_and_maps_to_entry_kind() {
        for k in InsightKind::ALL {
            match k {
                InsightKind::Claim
                | InsightKind::Definition
                | InsightKind::Distinction
                | InsightKind::Objection
                | InsightKind::Question
                | InsightKind::Analogy
                | InsightKind::Example
                | InsightKind::ReadingLead => {}
            }
        }
        assert_db_strings(
            &InsightKind::ALL,
            &[
                "claim",
                "definition",
                "distinction",
                "objection",
                "question",
                "analogy",
                "example",
                "reading_lead",
            ],
        );
        for k in InsightKind::ALL {
            let expected = if k == InsightKind::Question {
                EntryKind::Question
            } else {
                EntryKind::Insight
            };
            assert_eq!(k.entry_kind(), expected, "{k:?}");
        }
    }

    #[test]
    fn dialogue_modes_are_distinct() {
        for m in DialogueMode::ALL {
            match m {
                DialogueMode::Open
                | DialogueMode::Clarify
                | DialogueMode::Socratic
                | DialogueMode::DevilsAdvocate
                | DialogueMode::Steelman
                | DialogueMode::Dialectic
                | DialogueMode::FiveWhys
                | DialogueMode::Feynman
                | DialogueMode::PreMortem
                | DialogueMode::Analogy
                | DialogueMode::EssayCritic
                | DialogueMode::Toulmin
                | DialogueMode::Crux
                | DialogueMode::Quaestio
                | DialogueMode::Interlocutor => {}
            }
        }
        let strings: Vec<String> = DialogueMode::ALL
            .iter()
            .map(crate::test_util::serde_str)
            .collect();
        assert_eq!(strings[3], "devils_advocate");
        assert_eq!(strings[6], "five_whys");
        let mut unique = strings.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), DialogueMode::ALL.len());
    }

    #[test]
    fn insight_candidate_author() {
        let mut c = InsightCandidate {
            statement: "Habits are votes for an identity.".into(),
            kind: InsightKind::Claim,
            turns: vec![3],
            user_words: Some("every habit is a vote".into()),
        };
        assert_eq!(c.author(), TextAuthor::User);
        c.user_words = Some("  ".into());
        assert_eq!(
            c.author(),
            TextAuthor::Model {
                model: String::new()
            }
        );
        c.user_words = None;
        assert_eq!(
            c.author_with("qwen3.5:9b"),
            TextAuthor::Model {
                model: "qwen3.5:9b".into()
            }
        );
    }

    #[test]
    fn dialogue_types_round_trip() {
        let id = DialogueId::new();
        let turn = Turn {
            id: TurnId::new(),
            n: 1,
            role: TurnRole::User,
            content: String::new(),
            sent_content: "Please begin.\n\n<guide>Mode: Socratic</guide>".into(),
            thinking: None,
            mode: DialogueMode::Socratic,
            move_id: Some("hint".into()),
            status: TurnStatus::Complete,
            model: Some("qwen3.5:9b".into()),
            metrics: Some(GenMetrics::default()),
            problem: None,
            created_at: ts("2026-12-15T10:00:00Z"),
        };
        let view = DialogueView {
            id,
            mode: DialogueMode::Socratic,
            title: "On habits".into(),
            seed: Seed::Selection {
                doc: DocId::new(),
                text: "habits".into(),
                start: 10,
            },
            seed_text: "habits".into(),
            turns: vec![turn],
            state: ModeStateView {
                phase: Some("terms".into()),
                phases: vec!["terms".into(), "counterexamples".into()],
                phase_ix: 0,
                moves: vec![("hint".into(), "Hint".into())],
                card: vec![],
                moves_used: vec![],
                turn: 1,
                challenge: Challenge::Firm,
                use_book: true,
            },
            context: ContextReport {
                num_ctx: 16384,
                system: 900,
                ..ContextReport::default()
            },
            writing: Some(Working { step: crate::WorkStep::Testing, expected_ms: Some(61_000), ..Working::default() }),
            lesson: None,
        };
        round_trip(&view);
        for seed in [
            Seed::None,
            Seed::Entry(EntryId::new()),
            Seed::Text("free".into()),
        ] {
            round_trip(&seed);
        }
        round_trip(&StartDialogue {
            mode: DialogueMode::DevilsAdvocate,
            seed: Seed::None,
            title: None,
            first_message: Some("Habits beat goals.".into()),
            challenge: Challenge::Relentless,
            use_book: false,
            depth: Some(Depth::ThinkTwice),
        });
        for c in [
            DialogueControl::SwitchMode(DialogueMode::Steelman),
            DialogueControl::SetChallenge(Challenge::Gentle),
            DialogueControl::NextPhase,
            DialogueControl::Rename("x".into()),
            DialogueControl::Archive(true),
            DialogueControl::SetUseBook(false),
        ] {
            round_trip(&c);
        }
        round_trip(&TurnOptions::default());
        assert_eq!(TurnOptions::default().length, LengthHint::Normal);
        round_trip(&Attention::Composing { dialogue: id });
        round_trip(&HarvestResult::default());
        round_trip(&InsightCapture {
            dialogue: id,
            turns: vec![TurnId::new()],
            kind: InsightKind::Distinction,
            original: "a habit is not a goal".into(),
            author: TextAuthor::User,
            distilled: Some((
                "Habits and goals differ.".into(),
                ModelProvenance {
                    model: "qwen3.5:9b".into(),
                    digest: None,
                    prompt_id: "harvest".into(),
                    prompt_version: 1,
                },
            )),
            tags: vec!["habits".into()],
            seed: Some(EntryId::new()),
            private: false,
        });
        round_trip(&CritiqueComment {
            range: (10, 42),
            quote: "it is obvious that".into(),
            issue: CritiqueIssue::Support,
            comment: "To whom is it obvious?".into(),
        });
        round_trip(&DialogueSummary {
            id,
            mode: DialogueMode::Open,
            title: "t".into(),
            turns: 4,
            updated_at: ts("2026-12-15T10:00:00Z"),
        });
        round_trip(&TrashedDialogue {
            dialogue: DialogueSummary {
                id,
                mode: DialogueMode::Open,
                title: "t".into(),
                turns: 4,
                updated_at: ts("2026-12-15T10:00:00Z"),
            },
            deleted_at: ts("2026-12-16T10:00:00Z"),
        });
        round_trip(&DialogueQuery {
            text: None,
            include_archived: true,
            offset: 0,
            limit: 20,
        });
    }
}
