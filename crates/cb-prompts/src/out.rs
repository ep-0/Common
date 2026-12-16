//! Wire shapes of model output shared by several schemas (schema property names, §8.4 and §8.9).
//!
//! Empty strings mean "absent". The validators turn them into `Option`, enums and exact substrings before anything
//! leaves cb-prompts; these types never reach the store as they are.

use serde::{Deserialize, Serialize};

/// The `quote` object of the analyze schema. For non-quote kinds every field is `""`.
///
/// The validator replaces `text` with the exact substring of the original it aligns to (`align_verbatim`, similarity
/// 0.9 or more) and keeps `author` as an attribution only with a basis (in the text, or user-stated); otherwise the
/// name becomes an `author_hint` (§8.2 rule 9).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteOut {
    pub text: String,
    pub author: String,
    pub work: String,
    pub locator: String,
}

/// One item of the analyze `entities` array.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityOut {
    /// Copied as written in the entry; must appear in the original unless `kind` is `concept`.
    pub name: String,
    /// `person|work|concept|place|organization|event` (schema enum); the JSON property is `type`.
    #[serde(rename = "type")]
    pub kind: String,
}

/// One item of the harvest `insights` array.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsightOut {
    /// One self-contained sentence.
    pub statement: String,
    /// `claim|definition|distinction|objection|question|analogy|example|reading_lead` (schema enum).
    pub kind: String,
    /// Numbers of the dialogue turns the insight comes from (at most 6; each must fall inside the dialogue).
    pub turns: Vec<u32>,
    /// An exact excerpt (at most 40 words) of an AUTHOR turn, or `""` if it came from the assistant.
    pub user_words: String,
}

/// One item of the critic `comments` array.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentOut {
    /// The exact words of the passage the comment is about (at most 25 words); aligned to the passage or dropped.
    pub quote: String,
    /// `thesis|evidence|logic|structure|counterargument|clarity|concision|style` (schema enum).
    pub issue: String,
    /// One or two sentences explaining the issue.
    pub comment: String,
    /// A direction for fixing it, not a rewrite.
    pub suggestion: String,
}
