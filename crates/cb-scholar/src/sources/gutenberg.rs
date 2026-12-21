//! Project Gutenberg, offline: searches the local catalog (`gutenberg_books` + `gutenberg_fts` in cb-store) through
//! [`GutenbergIndex`] by author and work names; never touches the network (§8.6).
//!
//! The hub treats `SourceId::Gutenberg` as local: it is not blocked by Offline mode and not written to the query log
//! (nothing leaves the machine). Until there is a catalog (`GutenbergIndex::is_loaded`), every search answers an empty
//! list. Not used at present: the app supplies no index (see [`GutenbergIndex`]).

use std::sync::Arc;
use std::time::Duration;

use cb_types::{GutenbergRow, Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::parse::{SNIPPET_CHARS, cut_snippet};
use crate::{
    GutenbergIndex, Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse,
};

/// At most this many rows per search.
const MAX_LIMIT: u32 = 20;

/// The local Gutenberg catalog source (`SourceId::Gutenberg`; opt-in, needs the catalog download).
#[must_use]
pub fn source(index: Arc<dyn GutenbergIndex>) -> Arc<dyn Source> {
    Arc::new(Gutenberg {
        index,
        policy: SourcePolicy {
            min_interval: Duration::ZERO,
            max_concurrency: 4,
            timeout: Duration::from_secs(2),
            cost_usd: None,
            cache_ttl: Duration::ZERO,
            host_group: None,
        },
    })
}

struct Gutenberg {
    index: Arc<dyn GutenbergIndex>,
    policy: SourcePolicy,
}

impl Gutenberg {
    async fn run(&self, q: &SourceQuery) -> Result<SourceResponse, SourceError> {
        let terms = q.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if terms.is_empty() || q.limit == 0 || !self.index.is_loaded().await {
            return Ok(SourceResponse::default());
        }
        let limit = q.limit.min(MAX_LIMIT);
        let mut rows = self.index.search(terms, limit).await;
        rows.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        let hits = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| resource(row, u32::try_from(i + 1).unwrap_or(u32::MAX)))
            .collect();
        Ok(SourceResponse {
            hits,
            remaining_budget_usd: None,
        })
    }
}

impl Source for Gutenberg {
    fn id(&self) -> SourceId {
        SourceId::Gutenberg
    }

    fn policy(&self) -> SourcePolicy {
        self.policy
    }

    fn search<'a>(
        &'a self,
        q: &'a SourceQuery,
        _cx: &'a SourceCtx,
    ) -> BoxFuture<'a, Result<SourceResponse, SourceError>> {
        self.run(q).boxed()
    }
}

/// One catalog row as a resource: a public-domain primary text at `https://www.gutenberg.org/ebooks/<id>` (also its
/// `oa_url`), authors cleaned of life dates and roles, subjects as the snippet. `issued` is the date of the Gutenberg
/// release, not of the work, so `year` stays empty. (The same mapping as `ScholarHub::search_gutenberg_local`.)
fn resource(row: GutenbergRow, rank: u32) -> Resource {
    let url = format!("https://www.gutenberg.org/ebooks/{}", row.id);
    let mut authors: Vec<String> = Vec::new();
    for name in row.authors.split(';').filter_map(clean_author) {
        if !authors.contains(&name) {
            authors.push(name);
        }
    }
    let subjects = row
        .subjects
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    Resource {
        id: ResourceId::new(),
        kind: ResourceKind::PrimaryText,
        title: row.title.split_whitespace().collect::<Vec<_>>().join(" "),
        authors,
        year: None,
        venue: Some("Project Gutenberg".to_owned()),
        doi: None,
        oa_url: Some(url.clone()),
        url,
        snippet: (!subjects.is_empty()).then(|| cut_snippet(&subjects, SNIPPET_CHARS)),
        citations: None,
        hits: vec![SourceHit {
            source: SourceId::Gutenberg,
            native_id: row.id.to_string(),
            rank,
            query: String::new(),
        }],
    }
}

/// `"Seneca, Lucius Annaeus, 4? BCE-65 [Translator]"` -> `"Seneca, Lucius Annaeus"`: the role in brackets and every
/// comma part holding a digit (life dates: `1878-1965`, `4? BCE-65`, `fl. 1500`) dropped.
fn clean_author(raw: &str) -> Option<String> {
    let s = raw.split('[').next().unwrap_or_default().trim();
    let name = s
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.chars().any(|c| c.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join(", ");
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_become_primary_texts() {
        let r = resource(
            GutenbergRow {
                id: 3794,
                title: "L. Annaeus Seneca\non Benefits".into(),
                authors:
                    "Seneca, Lucius Annaeus, 4? BCE-65; Stewart, Aubrey, 1844-1918 [Translator]"
                        .into(),
                subjects: "Ethics; ; Stoics".into(),
                language: "en".into(),
                issued: "2003-03-01".into(),
            },
            2,
        );
        assert_eq!(r.title, "L. Annaeus Seneca on Benefits");
        assert_eq!(r.authors, ["Seneca, Lucius Annaeus", "Stewart, Aubrey"]);
        assert_eq!(r.url, "https://www.gutenberg.org/ebooks/3794");
        assert_eq!(r.oa_url.as_deref(), Some(r.url.as_str()));
        assert_eq!(r.kind, ResourceKind::PrimaryText);
        assert_eq!(r.snippet.as_deref(), Some("Ethics; Stoics"));
        assert_eq!(r.year, None);
        assert_eq!(r.hits[0].native_id, "3794");
        assert_eq!(r.hits[0].rank, 2);
        assert_eq!(clean_author("  [Editor]"), None);
        assert_eq!(
            clean_author("Epictetus, 55?-135?"),
            Some("Epictetus".into())
        );
    }
}
