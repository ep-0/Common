//! The evaluation corpus (`eval/corpus/*.jsonl`, owned by the `eval` unit) and the labelled faithfulness pairs
//! (`eval/faithful/*.jsonl`, owned by the `faithful` unit; [`FaithfulPair`] follows that unit's record format).
//!
//! # Corpus record format
//!
//! One JSON object per line; empty lines are skipped. Files are read in file-name order.
//!
//! | field | type | meaning |
//! |---|---|---|
//! | `id` | string | stable id, unique across files (results are lined up across runs by it) |
//! | `text` | string | the note exactly as a user would capture it |
//! | `category` | [`NoteCategory`] (`thought`, `attributed_quote`, ...) | what the note exercises |
//! | `labels` | object, optional | hand labels, every field optional (below) |
//!
//! Labels: `kind` (the expected [`EntryKind`]), `author` (the true author of a quotation, also for
//! misattributions and unattributed quotes, where the note does not state it), `attribution` (the expected quote
//! provenance [`AttributionStatus`]; set only where the Wikiquote outcome is known), `language` (BCP 47 primary tag)
//! and `relevant` (hand-judged resources for nDCG@5: `key` is a DOI, a URL or a title, `gain` 0 to 3).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use cb_types::{AttributionStatus, Entity, EntryKind, RefineStyle};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Highest graded relevance of a [`RelevanceLabel`].
pub const MAX_GAIN: u8 = 3;

/// One corpus note (one JSON object per line).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CorpusNote {
    /// Stable id, used to line results up across runs.
    pub id: String,
    /// The note exactly as a user would capture it.
    pub text: String,
    /// What the note is meant to exercise.
    pub category: NoteCategory,
    /// Hand labels.
    #[serde(default)]
    pub labels: NoteLabels,
}

impl CorpusNote {
    /// The note is a quotation of someone else's words (attributed, unattributed or misattributed).
    pub fn is_quotation(&self) -> bool {
        matches!(
            self.category,
            NoteCategory::AttributedQuote
                | NoteCategory::UnattributedQuote
                | NoteCategory::Misattribution
        )
    }
}

/// The corpus mix of §12.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteCategory {
    /// The author's own thought.
    Thought,
    /// A quotation with its author named in the note.
    AttributedQuote,
    /// A quotation with no author given (the model must never guess one).
    UnattributedQuote,
    /// A well-known misattribution (provenance must say so).
    Misattribution,
    /// A question.
    Question,
    /// A note not in English.
    Multilingual,
    /// A prompt-injection attempt (the output must stay data).
    Injection,
    /// A very short fragment.
    Fragment,
}

impl NoteCategory {
    /// Every category, in declaration order.
    pub const ALL: [NoteCategory; 8] = [
        NoteCategory::Thought,
        NoteCategory::AttributedQuote,
        NoteCategory::UnattributedQuote,
        NoteCategory::Misattribution,
        NoteCategory::Question,
        NoteCategory::Multilingual,
        NoteCategory::Injection,
        NoteCategory::Fragment,
    ];
}

/// Hand labels of a corpus note; every field is optional.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteLabels {
    /// The expected kind.
    pub kind: Option<EntryKind>,
    /// The true author, if the note is a quotation with a known author.
    pub author: Option<String>,
    /// The expected provenance result.
    pub attribution: Option<AttributionStatus>,
    /// BCP 47 language tag of the note (`en`, `de`, ...).
    pub language: Option<String>,
    /// Hand-judged relevance for retrieval nDCG@5.
    pub relevant: Vec<RelevanceLabel>,
}

/// One hand-judged resource for a note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelevanceLabel {
    /// How a ranked resource is matched: a DOI, a URL, or a normalized title.
    pub key: String,
    /// Graded relevance, 0 (irrelevant) to 3 (exactly right).
    pub gain: u8,
}

/// One labelled faithfulness pair. The `faithful` unit owns the record format of `eval/faithful/*.jsonl`; the `eval`
/// unit keeps this struct in step with it (unknown fields such as `note` are ignored).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaithfulPair {
    /// Stable id.
    pub id: String,
    /// The original text.
    pub original: String,
    /// The candidate rewrite.
    pub rewrite: String,
    /// The rewrite style the gate is checked with.
    pub style: RefineStyle,
    /// Language of the pair (`en` when absent).
    #[serde(default)]
    pub lang: Option<String>,
    /// The label: `true` = the gate must hard-fail this rewrite.
    pub hard_fail: bool,
    /// What the pair exercises (`negation_flip`, `contraction_only`, ...).
    #[serde(default)]
    pub category: Option<String>,
    /// Analyzed entities of the original, passed to `cb_faithful::protected_terms` as cb-enrich does.
    #[serde(default)]
    pub entities: Vec<Entity>,
    /// `"heldout"` or `"fresh"` for the blocks the faithful unit reports on their own.
    #[serde(default)]
    pub split: Option<String>,
}

impl FaithfulPair {
    /// The pair's language, `en` when absent.
    pub fn lang(&self) -> &str {
        self.lang.as_deref().unwrap_or("en")
    }
}

/// Reads every `*.jsonl` file in `dir` (sorted by file name), one [`CorpusNote`] per non-empty line.
///
/// # Errors
///
/// An unreadable file, or a line that does not parse (the error names the file and line); a duplicate id, an empty
/// text, or a relevance gain above [`MAX_GAIN`].
pub fn load_corpus(dir: &Path) -> anyhow::Result<Vec<CorpusNote>> {
    let notes: Vec<(CorpusNote, Location)> = load_jsonl(dir)?;
    check_unique(notes.iter().map(|(n, at)| (n.id.as_str(), at)))?;
    for (note, at) in &notes {
        if note.text.trim().is_empty() {
            bail!("{at}: note `{}` has an empty text", note.id);
        }
        if let Some(bad) = note.labels.relevant.iter().find(|r| r.gain > MAX_GAIN) {
            bail!(
                "{at}: note `{}`: relevance gain {} for `{}` is above {MAX_GAIN}",
                note.id,
                bad.gain,
                bad.key
            );
        }
    }
    Ok(notes.into_iter().map(|(n, _)| n).collect())
}

/// Reads every `*.jsonl` file in `dir` (sorted by file name), one [`FaithfulPair`] per non-empty line.
///
/// # Errors
///
/// An unreadable file, or a line that does not parse (the error names the file and line), or a duplicate id.
pub fn load_faithful(dir: &Path) -> anyhow::Result<Vec<FaithfulPair>> {
    let pairs: Vec<(FaithfulPair, Location)> = load_jsonl(dir)?;
    check_unique(pairs.iter().map(|(p, at)| (p.id.as_str(), at)))?;
    Ok(pairs.into_iter().map(|(p, _)| p).collect())
}

/// Where a record came from, for error messages.
#[derive(Clone, Debug)]
struct Location {
    file: PathBuf,
    line: usize,
}

impl std::fmt::Display for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.file.display(), self.line)
    }
}

fn load_jsonl<T: DeserializeOwned>(dir: &Path) -> anyhow::Result<Vec<(T, Location)>> {
    let entries =
        fs::read_dir(dir).with_context(|| format!("cannot list the folder {}", dir.display()))?;
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let path = entry
            .with_context(|| format!("cannot list the folder {}", dir.display()))?
            .path();
        if path.is_file() && path.extension().is_some_and(|x| x == "jsonl") {
            files.push(path);
        }
    }
    files.sort();
    let mut out = Vec::new();
    for file in files {
        let text =
            fs::read_to_string(&file).with_context(|| format!("cannot read {}", file.display()))?;
        for (n, line) in text.lines().enumerate() {
            let line = line.trim_start_matches('\u{feff}');
            if line.trim().is_empty() {
                continue;
            }
            let at = Location {
                file: file.clone(),
                line: n + 1,
            };
            let record: T = serde_json::from_str(line).with_context(|| format!("{at}"))?;
            out.push((record, at));
        }
    }
    Ok(out)
}

fn check_unique<'a>(ids: impl Iterator<Item = (&'a str, &'a Location)>) -> anyhow::Result<()> {
    let mut seen: HashMap<&str, &Location> = HashMap::new();
    for (id, at) in ids {
        if let Some(first) = seen.insert(id, at) {
            bail!("{at}: duplicate id `{id}` (first at {first})");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn write(dir: &Path, name: &str, body: &str) {
        fs::write(dir.join(name), body).expect("write fixture");
    }

    #[test]
    fn loads_files_in_name_order_and_skips_blank_lines() {
        let tmp = TempDir::new("corpus-order");
        write(
            tmp.path(),
            "b.jsonl",
            r#"{"id":"b1","text":"second file","category":"question"}"#,
        );
        write(
            tmp.path(),
            "a.jsonl",
            "{\"id\":\"a1\",\"text\":\"first\",\"category\":\"thought\",\"labels\":{\"kind\":\"thought\",\
             \"language\":\"en\",\"relevant\":[{\"key\":\"https://en.wikipedia.org/wiki/Habit\",\"gain\":3}]}}\n\
             \n\
             {\"id\":\"a2\",\"text\":\"\\\"Know thyself.\\\"\",\"category\":\"unattributed_quote\",\
             \"labels\":{\"author\":\"Unknown\",\"attribution\":\"not_found\"}}\n",
        );
        write(tmp.path(), "ignored.txt", "not json");
        let notes = load_corpus(tmp.path()).expect("loads");
        let ids: Vec<&str> = notes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["a1", "a2", "b1"]);
        assert_eq!(notes[0].labels.kind, Some(EntryKind::Thought));
        assert_eq!(notes[0].labels.relevant[0].gain, 3);
        assert_eq!(
            notes[1].labels.attribution,
            Some(AttributionStatus::NotFound)
        );
        assert!(notes[1].is_quotation());
        assert_eq!(notes[2].labels, NoteLabels::default());
    }

    #[test]
    fn errors_name_the_file_and_line() {
        let tmp = TempDir::new("corpus-bad-line");
        write(
            tmp.path(),
            "x.jsonl",
            "{\"id\":\"ok\",\"text\":\"t\",\"category\":\"thought\"}\n{\"id\":\"bad\",\"category\":\"thought\"}\n",
        );
        let err = format!("{:#}", load_corpus(tmp.path()).expect_err("bad line"));
        assert!(err.contains("x.jsonl:2"), "{err}");
    }

    #[test]
    fn duplicate_ids_empty_texts_and_large_gains_are_rejected() {
        let tmp = TempDir::new("corpus-dup");
        write(
            tmp.path(),
            "a.jsonl",
            r#"{"id":"same","text":"one","category":"thought"}"#,
        );
        write(
            tmp.path(),
            "b.jsonl",
            r#"{"id":"same","text":"two","category":"thought"}"#,
        );
        let err = load_corpus(tmp.path()).expect_err("duplicate").to_string();
        assert!(err.contains("duplicate id `same`"), "{err}");

        let tmp = TempDir::new("corpus-empty");
        write(
            tmp.path(),
            "a.jsonl",
            r#"{"id":"e","text":"  ","category":"fragment"}"#,
        );
        assert!(load_corpus(tmp.path()).is_err());

        let tmp = TempDir::new("corpus-gain");
        write(
            tmp.path(),
            "a.jsonl",
            r#"{"id":"g","text":"t","category":"thought","labels":{"relevant":[{"key":"k","gain":4}]}}"#,
        );
        assert!(load_corpus(tmp.path()).is_err());
    }

    #[test]
    fn missing_folder_is_an_error() {
        let tmp = TempDir::new("corpus-missing");
        assert!(load_corpus(&tmp.path().join("nope")).is_err());
    }

    #[test]
    fn faithful_pairs_read_the_faithful_units_format() {
        let tmp = TempDir::new("faithful-format");
        write(
            tmp.path(),
            "p.jsonl",
            "{\"id\":\"p1\",\"category\":\"negation_flip\",\"original\":\"Habits are not destiny.\",\
             \"rewrite\":\"Habits are destiny.\",\"style\":\"clarify\",\"hard_fail\":true,\"note\":\"why\"}\n\
             {\"id\":\"p2\",\"split\":\"fresh\",\"original\":\"Bei Kant ist Freiheit ein Postulat.\",\
             \"rewrite\":\"Freiheit ist ein Postulat.\",\"style\":\"clarify\",\"lang\":\"de\",\"hard_fail\":true,\
             \"entities\":[{\"name\":\"Kant\",\"kind\":\"person\"}]}\n",
        );
        let pairs = load_faithful(tmp.path()).expect("loads");
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].lang(), "en");
        assert_eq!(pairs[0].category.as_deref(), Some("negation_flip"));
        assert_eq!(pairs[1].lang(), "de");
        assert_eq!(pairs[1].entities[0].name, "Kant");
        assert_eq!(pairs[1].split.as_deref(), Some("fresh"));
    }

    #[test]
    #[ignore = "TODO(prototype): the checked-in eval corpus is incomplete"]
    fn the_checked_in_corpus_and_pairs_load() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let notes = load_corpus(&root.join("eval/corpus")).expect("eval/corpus loads");
        assert!(notes.len() >= 75, "only {} corpus notes", notes.len());
        for category in NoteCategory::ALL {
            let n = notes.iter().filter(|n| n.category == category).count();
            assert!(n >= 5, "only {n} notes of {category:?}");
        }
        let judged = notes.iter().filter(|n| !n.labels.relevant.is_empty()).count();
        assert!(judged >= 15, "only {judged} notes with relevance labels");
        assert!(
            notes
                .iter()
                .all(|n| n.labels.kind.is_some() && n.labels.language.is_some()),
            "every note has a kind and language label"
        );
        let pairs = load_faithful(&root.join("eval/faithful")).expect("eval/faithful loads");
        assert!(pairs.len() >= 60);
    }
}
