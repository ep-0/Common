//! Scholarly resources, their ranking features and quote attributions.

use serde::{Deserialize, Serialize};

use crate::entry::AuthorBasis;
use crate::ids::{ResourceId, Timestamp};

/// Every scholarly source. Declaration order is the canonical order (`sources::registry`, settings, health lists).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceId {
    OpenAlex,
    OpenAlexSemantic,
    Wikipedia,
    Sep,
    Iep,
    Wikiquote,
    Wikidata,
    OpenLibrary,
    Gutenberg,
    Crossref,
    SemanticScholar,
    Core,
    Doaj,
    Arxiv,
    EuropePmc,
}

impl SourceId {
    /// Every source, in declaration (= `Ord`) order.
    pub const ALL: [SourceId; 15] = [
        SourceId::OpenAlex,
        SourceId::OpenAlexSemantic,
        SourceId::Wikipedia,
        SourceId::Sep,
        SourceId::Iep,
        SourceId::Wikiquote,
        SourceId::Wikidata,
        SourceId::OpenLibrary,
        SourceId::Gutenberg,
        SourceId::Crossref,
        SourceId::SemanticScholar,
        SourceId::Core,
        SourceId::Doaj,
        SourceId::Arxiv,
        SourceId::EuropePmc,
    ];

    /// Opt-in sources (P1): off until the user enables them (§2.2, §8.6). The offline Gutenberg catalog is opt-in too,
    /// because it needs a download. Everything else is on by default.
    #[must_use]
    pub fn is_opt_in(self) -> bool {
        matches!(
            self,
            SourceId::Gutenberg
                | SourceId::Crossref
                | SourceId::SemanticScholar
                | SourceId::Core
                | SourceId::Doaj
                | SourceId::Arxiv
                | SourceId::EuropePmc
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Encyclopedia,
    Paper,
    Book,
    PrimaryText,
    Reference,
    QuoteSource,
}

/// One appearance of a resource in one source's results.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceHit {
    pub source: SourceId,
    pub native_id: String,
    pub rank: u32,
    pub query: String,
}

/// A normalized scholarly resource (cached as JSON, never raw HTML).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource {
    pub id: ResourceId,
    pub kind: ResourceKind,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub venue: Option<String>,
    pub doi: Option<String>,
    pub url: String,
    pub oa_url: Option<String>,
    pub snippet: Option<String>,
    pub citations: Option<u32>,
    pub hits: Vec<SourceHit>,
}

/// Ranking features; `None` features are missing and their weight is renormalized away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScoreFeatures {
    pub semantic: Option<f32>,
    pub lexical: f32,
    pub rrf: f32,
    pub llm: Option<f32>,
    pub authority: f32,
    pub impact: f32,
    pub access: f32,
}

/// How a resource relates to the note (annotate stage).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Supports,
    Challenges,
    Context,
    Source,
    None,
}

/// The user's decision on a suggested resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionState {
    Suggested,
    Saved,
    Dismissed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RankedResource {
    pub resource: Resource,
    pub score: f32,
    pub features: ScoreFeatures,
    pub relation: Option<Relation>,
    pub why: Option<String>,
    pub state: SuggestionState,
    /// Checked links for the UI ([`crate::links::resolve_links`] of `resource`); the raw `url`/`oa_url` stay on
    /// `resource` (and in the database) but the UI only opens these, re-checked with [`crate::links::recheck`].
    #[serde(default)]
    pub links: crate::links::SourceLinks,
}

/// Result of quote provenance (Wikiquote and Wikidata; never a model).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttributionStatus {
    Verified,
    AttributedOnly,
    Misattributed,
    Disputed,
    Conflict,
    NotFound,
}

impl AttributionStatus {
    /// Every variant, in the order of the `quote_attributions.status` CHECK list.
    pub const ALL: [AttributionStatus; 6] = [
        AttributionStatus::Verified,
        AttributionStatus::AttributedOnly,
        AttributionStatus::Misattributed,
        AttributionStatus::Disputed,
        AttributionStatus::Conflict,
        AttributionStatus::NotFound,
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuoteAttribution {
    pub claimed_author: Option<String>,
    pub found_author: Option<String>,
    /// Stored in `quote_attributions.author_basis`; shown on the entry page.
    pub author_basis: Option<AuthorBasis>,
    pub work: Option<String>,
    pub status: AttributionStatus,
    pub similarity: f32,
    pub evidence_url: Option<String>,
    pub citation_text: Option<String>,
    pub wikidata_qid: Option<String>,
    pub checked_at: Timestamp,
}

/// One row of the offline Project Gutenberg catalog (here so cb-store and cb-scholar share it without depending on
/// each other).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GutenbergRow {
    pub id: u32,
    pub title: String,
    pub authors: String,
    pub subjects: String,
    pub language: String,
    pub issued: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{assert_db_strings, round_trip, ts};

    #[test]
    fn source_id_ordering_is_declaration_order() {
        let mut sorted = SourceId::ALL;
        sorted.sort();
        assert_eq!(sorted, SourceId::ALL);
        assert!(SourceId::OpenAlex < SourceId::OpenAlexSemantic);
        assert!(SourceId::OpenLibrary < SourceId::Gutenberg);
        assert!(SourceId::Arxiv < SourceId::EuropePmc);
        for s in SourceId::ALL {
            match s {
                SourceId::OpenAlex
                | SourceId::OpenAlexSemantic
                | SourceId::Wikipedia
                | SourceId::Sep
                | SourceId::Iep
                | SourceId::Wikiquote
                | SourceId::Wikidata
                | SourceId::OpenLibrary
                | SourceId::Gutenberg
                | SourceId::Crossref
                | SourceId::SemanticScholar
                | SourceId::Core
                | SourceId::Doaj
                | SourceId::Arxiv
                | SourceId::EuropePmc => {}
            }
        }
    }

    #[test]
    fn source_id_db_strings() {
        assert_db_strings(
            &SourceId::ALL,
            &[
                "open_alex",
                "open_alex_semantic",
                "wikipedia",
                "sep",
                "iep",
                "wikiquote",
                "wikidata",
                "open_library",
                "gutenberg",
                "crossref",
                "semantic_scholar",
                "core",
                "doaj",
                "arxiv",
                "europe_pmc",
            ],
        );
    }

    #[test]
    fn opt_in_sources() {
        let default_on: Vec<SourceId> = SourceId::ALL
            .into_iter()
            .filter(|s| !s.is_opt_in())
            .collect();
        assert_eq!(
            default_on,
            [
                SourceId::OpenAlex,
                SourceId::OpenAlexSemantic,
                SourceId::Wikipedia,
                SourceId::Sep,
                SourceId::Iep,
                SourceId::Wikiquote,
                SourceId::Wikidata,
                SourceId::OpenLibrary
            ]
        );
    }

    #[test]
    fn attribution_status_all_matches_db() {
        for s in AttributionStatus::ALL {
            match s {
                AttributionStatus::Verified
                | AttributionStatus::AttributedOnly
                | AttributionStatus::Misattributed
                | AttributionStatus::Disputed
                | AttributionStatus::Conflict
                | AttributionStatus::NotFound => {}
            }
        }
        assert_db_strings(
            &AttributionStatus::ALL,
            &[
                "verified",
                "attributed_only",
                "misattributed",
                "disputed",
                "conflict",
                "not_found",
            ],
        );
    }

    #[test]
    fn resource_round_trips() {
        let r = RankedResource {
            resource: Resource {
                id: ResourceId::new(),
                kind: ResourceKind::Encyclopedia,
                title: "Stoicism".into(),
                authors: vec!["Baltzly, Dirk".into()],
                year: Some(2023),
                venue: Some("SEP".into()),
                doi: None,
                url: "https://plato.stanford.edu/entries/stoicism/".into(),
                oa_url: None,
                snippet: Some("Stoicism was one of the new philosophical movements".into()),
                citations: None,
                hits: vec![SourceHit {
                    source: SourceId::Sep,
                    native_id: "stoicism".into(),
                    rank: 1,
                    query: "stoic".into(),
                }],
            },
            score: 0.81,
            features: ScoreFeatures {
                semantic: Some(0.7),
                lexical: 0.2,
                rrf: 0.03,
                llm: None,
                authority: 0.9,
                impact: 0.0,
                access: 1.0,
            },
            relation: Some(Relation::Context),
            why: None,
            state: SuggestionState::Saved,
            links: crate::links::SourceLinks::default(),
        };
        round_trip(&r);
        round_trip(&QuoteAttribution {
            claimed_author: Some("Seneca".into()),
            found_author: Some("Seneca the Younger".into()),
            author_basis: Some(AuthorBasis::WikiquoteVerified),
            work: Some("Letters".into()),
            status: AttributionStatus::Verified,
            similarity: 0.97,
            evidence_url: Some("https://en.wikiquote.org/wiki/Seneca_the_Younger".into()),
            citation_text: Some("Letter 13".into()),
            wikidata_qid: Some("Q2054".into()),
            checked_at: ts("2026-12-15T10:00:00Z"),
        });
        round_trip(&GutenbergRow {
            id: 2680,
            title: "Meditations".into(),
            authors: "Marcus Aurelius".into(),
            subjects: "Ethics".into(),
            language: "en".into(),
            issued: "2001-07-01".into(),
        });
        assert_eq!(round_trip(&Relation::None), serde_json::json!("none"));
    }
}
