//! `Resources`: deduplicated scholarly resources, their per-entry suggestion state and resource cite keys
//! (DESIGN §4.4, §5.1).

use cb_types::{
    EntryId, RankedResource, Resource, ResourceId, RunId, ScoreFeatures, SourceHit, SuggestionState,
};
use rusqlite::{Connection, OptionalExtension, params};

use super::shared::{allocate_cite_key, require_entry};
use crate::db::{Db, IdBlob, enum_str, fold, from_json, get_id, get_opt_u32, now, to_json, ts};
use crate::{Store, StoreError};

/// Copyrighted encyclopedias keep at most this many characters of snippet (§5.1 CHECK).
const ENCYCLOPEDIA_SNIPPET_MAX: usize = 300;

/// Resource repository; obtained from [`Store::resources`].
#[derive(Clone, Copy, Debug)]
pub struct Resources<'a> {
    pub(crate) store: &'a Store,
}

impl Resources<'_> {
    /// Upserts by dedupe_key, keeps the user's Saved/Dismissed states, supersedes old suggestions of this entry.
    ///
    /// A resource already stored (same id, or the same DOI / URL / title and year) keeps its id, first-seen time and
    /// cite key; the returned ids are the stored ones, in input order. `rank` is the input position. Suggestions of
    /// this entry from other runs that the user never acted on become `superseded` (hidden).
    pub async fn upsert_ranked(
        &self,
        entry: EntryId,
        run: RunId,
        ranked: Vec<RankedResource>,
    ) -> Result<Vec<ResourceId>, StoreError> {
        self.store
            .write("resources.upsert_ranked", move |tx| {
                require_entry(tx, entry)?;
                let at = ts(now());
                let mut ids = Vec::with_capacity(ranked.len());
                for (rank, rr) in ranked.iter().enumerate() {
                    let id = upsert_resource(tx, &rr.resource, &at)?;
                    let state = match rr.state {
                        SuggestionState::Suggested => "suggested",
                        SuggestionState::Saved => "saved",
                        SuggestionState::Dismissed => "dismissed",
                    };
                    let score = if rr.score.is_finite() { f64::from(rr.score) } else { 0.0 };
                    tx.prepare_cached(
                        "INSERT INTO entry_resources(entry_id, resource_id, run_id, score, rank, features, relation,
                           why, state, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                         ON CONFLICT(entry_id, resource_id) DO UPDATE SET run_id = excluded.run_id,
                           score = excluded.score, rank = excluded.rank, features = excluded.features,
                           relation = excluded.relation, why = excluded.why, updated_at = excluded.updated_at,
                           state = CASE WHEN state IN ('saved', 'dismissed') THEN state ELSE excluded.state END",
                    )
                    .and_then(|mut s| {
                        s.execute(params![
                            entry.blob(),
                            id.blob(),
                            run.blob(),
                            score,
                            i64::try_from(rank).unwrap_or(i64::MAX),
                            to_json(&rr.features).ok(),
                            rr.relation.and_then(|r| enum_str(&r).ok()),
                            rr.why,
                            state,
                            at,
                        ])
                    })
                    .db()?;
                    ids.push(id);
                }
                tx.execute(
                    "UPDATE entry_resources SET state = 'superseded', updated_at = ?3
                     WHERE entry_id = ?1 AND state = 'suggested' AND run_id <> ?2",
                    params![entry.blob(), run.blob(), at],
                )
                .db()?;
                Ok(ids)
            })
            .await
    }

    /// The entry's ranked resources with their suggestion states.
    ///
    /// Superseded suggestions are left out; ordered by rank within the latest run.
    pub async fn for_entry(&self, entry: EntryId) -> Result<Vec<RankedResource>, StoreError> {
        self.store
            .read(move |conn| for_entry_conn(conn, entry))
            .await
    }

    /// Sets the user's state for one suggestion (Saved, Dismissed, ...). `NotFound` if the resource was never suggested
    /// for the entry.
    pub async fn set_state(
        &self,
        entry: EntryId,
        res: ResourceId,
        s: SuggestionState,
    ) -> Result<(), StoreError> {
        self.store
            .write("resources.set_state", move |tx| {
                let n = tx
                    .execute(
                        "UPDATE entry_resources SET state = ?3, updated_at = ?4 WHERE entry_id = ?1 AND resource_id = ?2",
                        params![entry.blob(), res.blob(), enum_str(&s)?, ts(now())],
                    )
                    .db()?;
                if n == 0 {
                    return Err(StoreError::NotFound);
                }
                Ok(())
            })
            .await
    }

    /// Returns resources.cite_key, assigning it on first use (base_key(first author's surname, None, None, year, title),
    /// unique across the same namespace as entry keys) and setting the resource Saved for `entry`. Never changed later.
    pub async fn cite_key(&self, entry: EntryId, res: ResourceId) -> Result<String, StoreError> {
        self.store
            .write("resources.cite_key", move |tx| {
                require_entry(tx, entry)?;
                let r = get_conn(tx, res)?.ok_or(StoreError::NotFound)?;
                let existing: Option<String> = tx
                    .query_row("SELECT cite_key FROM resources WHERE id = ?1", [res.blob()], |r| {
                        r.get(0)
                    })
                    .db()?;
                let key = match existing {
                    Some(k) => k,
                    None => {
                        let base = cb_text::cite::base_key(
                            r.authors.first().map(String::as_str),
                            None,
                            None,
                            r.year,
                            &r.title,
                        );
                        let k = allocate_cite_key(tx, &base)?;
                        tx.execute(
                            "UPDATE resources SET cite_key = ?2 WHERE id = ?1",
                            params![res.blob(), k],
                        )
                        .db()?;
                        k
                    }
                };
                let at = ts(now());
                tx.execute(
                    "INSERT INTO entry_resources(entry_id, resource_id, run_id, score, rank, state, updated_at)
                     VALUES (?1, ?2, ?3, 0, 0, 'saved', ?4)
                     ON CONFLICT(entry_id, resource_id) DO UPDATE SET state = 'saved', updated_at = excluded.updated_at",
                    params![entry.blob(), res.blob(), [0u8; 16], at],
                )
                .db()?;
                Ok(key)
            })
            .await
    }

    /// One resource, or `None` if it does not exist.
    pub async fn get(&self, res: ResourceId) -> Result<Option<Resource>, StoreError> {
        self.store.read(move |conn| get_conn(conn, res)).await
    }
}

/// The dedupe key of a resource: its DOI, else its URL, else its casefolded title and year.
pub(crate) fn dedupe_key(r: &Resource) -> String {
    dedupe_key_of(r.doi.as_deref(), &r.url, &r.title, r.year)
}

/// [`dedupe_key`] from the stored columns (also used by the migration that recomputes the keys).
pub(crate) fn dedupe_key_of(
    doi: Option<&str>,
    url: &str,
    title: &str,
    year: Option<i32>,
) -> String {
    if let Some(doi) = doi.map(normalize_doi).filter(|d| !d.is_empty()) {
        return format!("doi:{doi}");
    }
    let url = normalize_url(url);
    if !url.is_empty() {
        return format!("url:{url}");
    }
    let year = year.map(|y| y.to_string()).unwrap_or_default();
    format!("t:{}|{year}", fold(title))
}

fn normalize_doi(doi: &str) -> String {
    let d = doi.trim().to_ascii_lowercase();
    let d = d
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("http://doi.org/")
        .trim_start_matches("https://dx.doi.org/")
        .trim_start_matches("http://dx.doi.org/")
        .trim_start_matches("doi:");
    d.trim().to_owned()
}

/// The URL part of a dedupe key: without the `http(s)://` scheme and a leading `www.`, the host lowercased, the path
/// and query kept exactly as given (they are case-sensitive: YouTube ids, Wikipedia titles, GitHub paths), and
/// trailing `/` removed.
fn normalize_url(url: &str) -> String {
    let u = url.trim();
    let u = strip_prefix_ignore_case(u, "https://")
        .or_else(|| strip_prefix_ignore_case(u, "http://"))
        .unwrap_or(u);
    let (host, rest) = match u.find(['/', '?', '#']) {
        Some(i) => u.split_at(i),
        None => (u, ""),
    };
    let host = host.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    format!("{host}{rest}").trim_end_matches('/').to_owned()
}

/// Migration 3 post-step: recomputes every resource's dedupe key with the current [`normalize_url`] (which keeps the
/// case of URL paths). A key that would collide with another row's keeps its old value.
pub(crate) fn recompute_dedupe_keys(conn: &Connection) -> Result<(), StoreError> {
    type Row = (
        ResourceId,
        Option<String>,
        String,
        String,
        Option<i32>,
        String,
    );
    let rows: Vec<Row> = {
        let mut stmt = conn
            .prepare("SELECT id, doi, url, title, year, dedupe_key FROM resources")
            .db()?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    get_id(r, 0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    for (id, doi, url, title, year, old) in rows {
        let new = dedupe_key_of(doi.as_deref(), &url, &title, year);
        if new != old {
            conn.execute(
                "UPDATE OR IGNORE resources SET dedupe_key = ?2 WHERE id = ?1",
                params![id.blob(), new],
            )
            .db()?;
        }
    }
    Ok(())
}

/// `s` without `prefix` (ASCII case-insensitive), or `None` when it does not start with it.
fn strip_prefix_ignore_case<'s>(s: &'s str, prefix: &str) -> Option<&'s str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// Inserts or refreshes one resource; returns the id it is stored under.
pub(super) fn upsert_resource(conn: &Connection, r: &Resource, at: &str) -> Result<ResourceId, StoreError> {
    let key = dedupe_key(r);
    let existing: Option<(ResourceId, Option<String>)> = conn
        .prepare_cached(
            "SELECT id, extra FROM resources WHERE id = ?1
             UNION ALL SELECT id, extra FROM resources WHERE dedupe_key = ?2 LIMIT 1",
        )
        .and_then(|mut s| {
            s.query_row(params![r.id.blob(), key], |row| {
                Ok((get_id(row, 0)?, row.get(1)?))
            })
            .optional()
        })
        .db()?;
    let primary = r
        .hits
        .first()
        .map(|h| enum_str(&h.source))
        .transpose()?
        .unwrap_or_else(|| "none".to_owned());
    let mut hits: Vec<SourceHit> = existing
        .as_ref()
        .and_then(|(_, extra)| extra.as_deref())
        .and_then(|e| from_json::<Vec<SourceHit>>(e).ok())
        .unwrap_or_default();
    for h in &r.hits {
        if !hits
            .iter()
            .any(|o| o.source == h.source && o.native_id == h.native_id)
        {
            hits.push(h.clone());
        }
    }
    // SEP and IEP snippets are capped whenever either encyclopedia is among the merged hits (old or new), so a merged
    // row never keeps an untruncated encyclopedia text because another source came first this time.
    let mut encyclopedia = primary == "sep" || primary == "iep";
    for h in &hits {
        let source = enum_str(&h.source)?;
        encyclopedia |= source == "sep" || source == "iep";
    }
    let snippet = r.snippet.as_deref().map(|s| {
        if encyclopedia && s.chars().count() > ENCYCLOPEDIA_SNIPPET_MAX {
            s.chars().take(ENCYCLOPEDIA_SNIPPET_MAX).collect::<String>()
        } else {
            s.to_owned()
        }
    });
    let id = match existing {
        Some((id, _)) => {
            conn.prepare_cached(
                "UPDATE resources SET kind = ?2, title = ?3, authors = ?4, year = ?5, venue = ?6, doi = ?7, url = ?8,
                   oa_url = ?9, snippet = ?10, citations = ?11, extra = ?12, refreshed_at = ?13, primary_source = ?14
                 WHERE id = ?1",
            )
            .and_then(|mut s| {
                s.execute(params![
                    id.blob(),
                    enum_str(&r.kind).map_err(boxed)?,
                    r.title,
                    to_json(&r.authors).map_err(boxed)?,
                    r.year,
                    r.venue,
                    r.doi,
                    r.url,
                    r.oa_url,
                    snippet,
                    r.citations,
                    to_json(&hits).map_err(boxed)?,
                    at,
                    primary,
                ])
            })
            .db()?;
            id
        }
        None => {
            conn.prepare_cached(
                "INSERT INTO resources(id, dedupe_key, kind, title, authors, year, venue, doi, url, oa_url, snippet,
                   citations, extra, first_seen, refreshed_at, primary_source)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14, ?15)",
            )
            .and_then(|mut s| {
                s.execute(params![
                    r.id.blob(),
                    key,
                    enum_str(&r.kind).map_err(boxed)?,
                    r.title,
                    to_json(&r.authors).map_err(boxed)?,
                    r.year,
                    r.venue,
                    r.doi,
                    r.url,
                    r.oa_url,
                    snippet,
                    r.citations,
                    to_json(&hits).map_err(boxed)?,
                    at,
                    primary,
                ])
            })
            .db()?;
            r.id
        }
    };
    for h in &r.hits {
        conn.prepare_cached(
            "INSERT INTO resource_hits(resource_id, source, native_id) VALUES (?1, ?2, ?3)
             ON CONFLICT(source, native_id) DO NOTHING",
        )
        .and_then(|mut s| {
            s.execute(params![
                id.blob(),
                enum_str(&h.source).map_err(boxed)?,
                h.native_id
            ])
        })
        .db()?;
    }
    Ok(id)
}

fn boxed(e: StoreError) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(e))
}

pub(super) const RESOURCE_COLS: &str = "r.id, r.kind, r.title, r.authors, r.year, r.venue, r.doi, r.url, r.oa_url, r.snippet, r.citations, r.extra";

pub(super) fn resource_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Resource> {
    let authors: String = row.get(3)?;
    let extra: Option<String> = row.get(11)?;
    Ok(Resource {
        id: get_id(row, 0)?,
        kind: crate::db::get_enum(row, 1)?,
        title: row.get(2)?,
        authors: from_json(&authors).unwrap_or_default(),
        year: row.get(4)?,
        venue: row.get(5)?,
        doi: row.get(6)?,
        url: row.get(7)?,
        oa_url: row.get(8)?,
        snippet: row.get(9)?,
        citations: get_opt_u32(row, 10)?,
        hits: extra
            .as_deref()
            .and_then(|e| from_json::<Vec<SourceHit>>(e).ok())
            .unwrap_or_default(),
    })
}

/// One resource by id.
pub(crate) fn get_conn(conn: &Connection, res: ResourceId) -> Result<Option<Resource>, StoreError> {
    conn.prepare_cached(&format!(
        "SELECT {RESOURCE_COLS} FROM resources r WHERE r.id = ?1"
    ))
    .and_then(|mut s| s.query_row([res.blob()], resource_row).optional())
    .db()
}

/// The entry's resources (superseded suggestions excluded), by rank.
pub(crate) fn for_entry_conn(
    conn: &Connection,
    entry: EntryId,
) -> Result<Vec<RankedResource>, StoreError> {
    let mut stmt = conn
        .prepare_cached(&format!(
            "SELECT {RESOURCE_COLS}, er.score, er.features, er.relation, er.why, er.state
             FROM entry_resources er JOIN resources r ON r.id = er.resource_id
             WHERE er.entry_id = ?1 AND er.state <> 'superseded'
             ORDER BY er.rank, er.score DESC, r.id"
        ))
        .db()?;
    let rows = stmt
        .query_map([entry.blob()], |row| {
            let resource = resource_row(row)?;
            let score: f64 = row.get(12)?;
            let features: Option<String> = row.get(13)?;
            let relation: Option<String> = row.get(14)?;
            let state: String = row.get(16)?;
            Ok(RankedResource {
                links: cb_types::links::resolve_links(&resource),
                resource,
                score: score as f32,
                features: features
                    .as_deref()
                    .and_then(|f| from_json(f).ok())
                    .unwrap_or_else(no_features),
                relation: relation.and_then(|r| crate::db::parse_enum(&r).ok()),
                why: row.get(15)?,
                state: match state.as_str() {
                    "saved" => SuggestionState::Saved,
                    "dismissed" => SuggestionState::Dismissed,
                    _ => SuggestionState::Suggested,
                },
            })
        })
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}

fn no_features() -> ScoreFeatures {
    ScoreFeatures {
        semantic: None,
        lexical: 0.0,
        rrf: 0.0,
        llm: None,
        authority: 0.0,
        impact: 0.0,
        access: 0.0,
    }
}
