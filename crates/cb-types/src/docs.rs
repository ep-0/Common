//! Documents (essays), the library tree, recovery, inserts and citations, suggestions and search hits.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::entry::EntrySummary;
use crate::ids::{DialogueId, DocId, EntryId, ResourceId, Timestamp, TurnId};
use crate::resource::Resource;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DocMeta {
    pub id: DocId,
    pub path: PathBuf,
    pub title: String,
    pub word_count: u32,
    pub updated_at: Timestamp,
}

/// `read_only` is Some(reason) when the file was not valid UTF-8 and `text` is a lossy decode: the editor opens it
/// read-only and offers "Save a UTF-8 copy..." (Save As). `markdown` is false for .txt (no Markdown highlighting).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenedDoc {
    pub meta: DocMeta,
    pub text: String,
    pub recovery: Option<RecoveryItem>,
    pub read_only: Option<String>,
    pub markdown: bool,
    /// It holds the notes on a chapter of a lesson, whose headings were there first: there is room to write under each.
    pub sheet: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveReason {
    Explicit,
    Autosave,
    BeforeClose,
    /// "Keep mine": over what another program wrote, which is kept as a version first.
    KeepMine,
    /// The text of an earlier version. What it takes the place of is kept as a version first.
    Restored,
}

/// What an essay's file holds now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileText {
    pub text: String,
    /// Why it can only be read, as in [`OpenedDoc`].
    pub read_only: Option<String>,
    /// Another program wrote it since the editor's text was last read from the file or written to it.
    pub changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDoc {
    pub meta: DocMeta,
    pub snapshot: bool,
}

/// A recovery journal newer than its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryItem {
    pub doc: DocId,
    pub path: PathBuf,
    pub journal_text: String,
    pub journal_time: Timestamp,
    pub file_time: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SnapshotMeta {
    pub id: i64,
    pub created_at: Timestamp,
    pub reason: String,
    pub words: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryChoice {
    /// Returns the journal text; the journal is cleared by the next successful save.
    Restore,
    /// Deletes `recovery\<doc>.md`.
    Discard,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentDoc {
    pub meta: DocMeta,
    pub last_opened_at: Timestamp,
    /// Missing files are shown dimmed with "Remove from list".
    pub exists: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Markdown,
    Html,
    Docx,
    Pdf,
}

impl ExportFormat {
    /// The extension of its files, without the dot.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Html => "html",
            Self::Docx => "docx",
            Self::Pdf => "pdf",
        }
    }
}

/// Stored kind (`doc_citations.insert_kind`, usage tracking). Derived from `InsertFormat::kind()`. How the save-time
/// reconcile (§4.4) decides a use is still in the text: Quote and Citation -> the cite key appears as `[@key]` (quotes
/// carry their key after the quotation); Link -> a `cb://entry/<id>` link appears; NoteText (OwnWords: the entry's
/// refined or original text inserted as the writer's own prose, with no marks or key) -> the stored paragraph still
/// aligns with some paragraph of the essay (`cb_faithful::align_verbatim` similarity >= 0.8), so light editing keeps it
/// counted and a rewrite beyond recognition releases it. Hand-typed keys and links count like inserted ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsertKind {
    Quote,
    Citation,
    Link,
    NoteText,
}

impl InsertKind {
    /// Every variant, in the order of the `doc_citations.insert_kind` CHECK list.
    pub const ALL: [InsertKind; 4] = [
        InsertKind::Quote,
        InsertKind::Citation,
        InsertKind::Link,
        InsertKind::NoteText,
    ];
}

/// What the Insert picker asks for (F4). Alt+1 BlockQuote, Alt+2 InlineQuote, Alt+3 / Ctrl+Enter CitationKey, Alt+4
/// Link, Alt+5 Footnote (P1), Alt+6 OwnWords{force_original:false}, Shift+Alt+6 OwnWords{force_original:true}.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsertFormat {
    BlockQuote,
    InlineQuote,
    CitationKey,
    Link,
    Footnote,
    OwnWords { force_original: bool },
}

impl InsertFormat {
    /// Every format (OwnWords in both forms).
    pub const ALL: [InsertFormat; 7] = [
        InsertFormat::BlockQuote,
        InsertFormat::InlineQuote,
        InsertFormat::CitationKey,
        InsertFormat::Link,
        InsertFormat::Footnote,
        InsertFormat::OwnWords {
            force_original: false,
        },
        InsertFormat::OwnWords {
            force_original: true,
        },
    ];

    /// BlockQuote | InlineQuote -> Quote, CitationKey | Footnote -> Citation, Link -> Link, OwnWords -> NoteText.
    #[must_use]
    pub fn kind(self) -> InsertKind {
        match self {
            InsertFormat::BlockQuote | InsertFormat::InlineQuote => InsertKind::Quote,
            InsertFormat::CitationKey | InsertFormat::Footnote => InsertKind::Citation,
            InsertFormat::Link => InsertKind::Link,
            InsertFormat::OwnWords { .. } => InsertKind::NoteText,
        }
    }

    /// Formats a `InsertTarget::Resource` accepts: CitationKey, Footnote and Link (to the source's URL).
    #[must_use]
    pub fn allowed_for_resource(self) -> bool {
        matches!(
            self,
            InsertFormat::CitationKey | InsertFormat::Footnote | InsertFormat::Link
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiteStyle {
    AuthorYear,
    Chicago,
    Apa,
    Mla,
    Pandoc,
}

/// What an insert refers to. A Resource target (a source on an entry page) allows CitationKey, Footnote and Link (to
/// the source's URL) only; other formats resolve with a CoreError. The resource gets its cite key the first time it
/// is cited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsertTarget {
    Entry(EntryId),
    Resource {
        /// The entry it was found for.
        entry: EntryId,
        resource: ResourceId,
    },
}

/// What a `[@key]` resolves to (`CoreApi::resolve_cite_key`): an entry (also through a merge alias) or a cited source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiteTargetView {
    Entry(EntrySummary),
    Resource { resource: Resource, entry: EntryId },
}

/// `footnote_definition` is Some only for `InsertFormat::Footnote`: the editor inserts `text` ("[^n]") at the caret
/// and the definition at the end of the document (two undo steps). `n` is chosen by the editor from cb_text::md
/// footnote labels. The editor hands the same payload back to `CoreApi::record_insertion` after inserting it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InsertPayload {
    pub target: InsertTarget,
    pub format: InsertFormat,
    pub text: String,
    pub cite_key: Option<String>,
    pub footnote_definition: Option<String>,
    pub warning: Option<String>,
}

/// The bibliography of an essay (`CoreApi::bibliography`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bibliography {
    /// The works it cites, in order.
    pub works: Vec<WorkCited>,
    /// Every entry the app made for this essay so far. Anything else under the heading was written by the person.
    pub written: Vec<String>,
}

/// One work in a bibliography.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkCited {
    /// Its entry, in Markdown.
    pub text: String,
    /// The last name of its first author and its title: an entry that has both is about this work.
    pub known_by: Vec<String>,
}

/// Which spelling dictionary the editor loads. `dictionary: None` = the en_US dictionary embedded in cb-spell.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpellConfig {
    pub language: String,
    /// (.aff, .dic).
    pub dictionary: Option<(PathBuf, PathBuf)>,
    pub user_dict: PathBuf,
}

/// A Nearby suggestion while writing (retrieval only).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub entry: EntrySummary,
    pub score: f32,
    pub why: SuggestionWhy,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionWhy {
    Semantic,
    Keyword(Vec<String>),
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchHitKind {
    Entry(EntryId),
    Doc(DocId),
    Turn { dialogue: DialogueId, turn: TurnId },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub kind: SearchHitKind,
    pub title: String,
    pub snippet: String,
    pub score: f32,
}

/// Built from directory entries and file attributes only, never file contents: `words` comes from
/// documents.word_count (None if the file was never opened); `cloud_only` = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
/// (OneDrive Files-On-Demand).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LibraryNodeView {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub words: Option<u32>,
    pub cloud_only: bool,
    pub children: Vec<LibraryNodeView>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{assert_db_strings, round_trip, ts};

    #[test]
    fn insert_kind_all_matches_db() {
        for k in InsertKind::ALL {
            match k {
                InsertKind::Quote
                | InsertKind::Citation
                | InsertKind::Link
                | InsertKind::NoteText => {}
            }
        }
        assert_db_strings(
            &InsertKind::ALL,
            &["quote", "citation", "link", "note_text"],
        );
    }

    #[test]
    fn insert_format_kind_table() {
        let table = [
            (InsertFormat::BlockQuote, InsertKind::Quote),
            (InsertFormat::InlineQuote, InsertKind::Quote),
            (InsertFormat::CitationKey, InsertKind::Citation),
            (InsertFormat::Link, InsertKind::Link),
            (InsertFormat::Footnote, InsertKind::Citation),
            (
                InsertFormat::OwnWords {
                    force_original: false,
                },
                InsertKind::NoteText,
            ),
            (
                InsertFormat::OwnWords {
                    force_original: true,
                },
                InsertKind::NoteText,
            ),
        ];
        assert_eq!(table.len(), InsertFormat::ALL.len());
        for ((format, kind), listed) in table.into_iter().zip(InsertFormat::ALL) {
            assert_eq!(format, listed);
            assert_eq!(format.kind(), kind, "{format:?}");
            // Exhaustiveness: a new format must be added to the table above.
            match format {
                InsertFormat::BlockQuote
                | InsertFormat::InlineQuote
                | InsertFormat::CitationKey
                | InsertFormat::Link
                | InsertFormat::Footnote
                | InsertFormat::OwnWords { .. } => {}
            }
        }
        let resource_ok: Vec<InsertFormat> = InsertFormat::ALL
            .into_iter()
            .filter(|f| f.allowed_for_resource())
            .collect();
        assert_eq!(
            resource_ok,
            [
                InsertFormat::CitationKey,
                InsertFormat::Link,
                InsertFormat::Footnote
            ]
        );
        assert_eq!(
            round_trip(&InsertFormat::OwnWords {
                force_original: true
            }),
            serde_json::json!({"own_words": {"force_original": true}})
        );
        assert_eq!(
            round_trip(&InsertFormat::CitationKey),
            serde_json::json!("citation_key")
        );
    }

    #[test]
    fn doc_types_round_trip() {
        let meta = DocMeta {
            id: DocId::new(),
            path: PathBuf::from(r"C:\Users\me\Documents\Common\essay.md"),
            title: "Essay".into(),
            word_count: 1200,
            updated_at: ts("2026-12-15T10:00:00Z"),
        };
        round_trip(&OpenedDoc {
            meta: meta.clone(),
            text: "# Essay".into(),
            recovery: Some(RecoveryItem {
                doc: meta.id,
                path: meta.path.clone(),
                journal_text: "# Essay\nmore".into(),
                journal_time: ts("2026-12-15T10:05:00Z"),
                file_time: None,
            }),
            read_only: Some("not UTF-8".into()),
            markdown: true,
            sheet: true,
        });
        round_trip(&SavedDoc {
            meta: meta.clone(),
            snapshot: true,
        });
        round_trip(&RecentDoc {
            meta: meta.clone(),
            last_opened_at: ts("2026-12-15T11:00:00Z"),
            exists: false,
        });
        round_trip(&SnapshotMeta {
            id: 7,
            created_at: ts("2026-12-15T11:00:00Z"),
            reason: "manual".into(),
            words: 3,
        });
        let entry = EntryId::new();
        for target in [
            InsertTarget::Entry(entry),
            InsertTarget::Resource {
                entry,
                resource: ResourceId::new(),
            },
        ] {
            round_trip(&InsertPayload {
                target,
                format: InsertFormat::Footnote,
                text: "[^1]".into(),
                cite_key: Some("seneca-letters-13".into()),
                footnote_definition: Some("[^1]: Seneca, Letters 13.".into()),
                warning: None,
            });
        }
        round_trip(&SpellConfig {
            language: "en_US".into(),
            dictionary: Some((PathBuf::from("en_GB.aff"), PathBuf::from("en_GB.dic"))),
            user_dict: PathBuf::from("user.dic"),
        });
        round_trip(&LibraryNodeView {
            path: PathBuf::from("lib"),
            name: "lib".into(),
            is_dir: true,
            words: None,
            cloud_only: false,
            children: vec![LibraryNodeView {
                path: PathBuf::from(r"lib\a.md"),
                name: "a.md".into(),
                is_dir: false,
                words: Some(10),
                cloud_only: true,
                children: vec![],
            }],
        });
        for kind in [
            SearchHitKind::Entry(entry),
            SearchHitKind::Doc(meta.id),
            SearchHitKind::Turn {
                dialogue: DialogueId::new(),
                turn: TurnId::new(),
            },
        ] {
            round_trip(&SearchHit {
                kind,
                title: "t".into(),
                snippet: "s".into(),
                score: 1.5,
            });
        }
        for why in [
            SuggestionWhy::Semantic,
            SuggestionWhy::Keyword(vec!["virtue".into()]),
            SuggestionWhy::Both,
        ] {
            round_trip(&why);
        }
        assert_eq!(
            round_trip(&CiteStyle::AuthorYear),
            serde_json::json!("author_year")
        );
        assert_eq!(
            round_trip(&SaveReason::BeforeClose),
            serde_json::json!("before_close")
        );
    }
}
