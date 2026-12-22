//! The Book query (DESIGN §4.1, §4.2, §5.1 "Sorting"): `EntryQuery` -> one SQL statement over `entries`, with every
//! filter, every `EntrySort` in both directions (empty values last, ties on `seq DESC`), and facet counts over the same
//! filter.

use std::collections::BTreeMap;

use cb_types::{
    CollectionId, CollectionRef, EntryKind, EntryQuery, EntrySort, EntryStatus, Facets,
    PlacementFilter, SortDir, Timestamp, Visibility,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params_from_iter};

use crate::StoreError;
use crate::db::{Db, IdBlob, count_u32, enum_str, fold, ts};
use crate::fts;

/// Smart collections may refer to other collections; nesting deeper than this matches nothing (a cycle guard).
const MAX_NESTING: u32 = 3;

/// bm25 column weights: title, original, refined, tags, attribution.
const BM25: &str = "bm25(entry_fts, 4.0, 2.0, 1.5, 2.0, 1.0)";

/// How a text query joins the FTS matches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TextJoin {
    /// No text query.
    #[default]
    None,
    /// Only matching entries: the matches drive the loop (`fts CROSS JOIN entries`), so the FTS query runs once and
    /// each match is a rowid lookup.
    Inner,
    /// Every entry, with `fts.rank` where it matched (trashed entries, which are not in `entry_fts`, are matched by
    /// a fallback filter).
    Left,
}

/// A filter over `entries e` as SQL text plus its positional parameters.
#[derive(Default)]
pub(crate) struct Filter {
    /// The text query's FTS5 MATCH expression, materialized once as the CTE `fts(rid, rank)`.
    text: Option<String>,
    join: TextJoin,
    wheres: Vec<String>,
    params: Vec<Value>,
    /// True when `fts.rank` is available for `EntrySort::Relevance`.
    ranked: bool,
}

impl Filter {
    fn push(&mut self, sql: impl Into<String>) {
        self.wheres.push(sql.into());
    }

    fn push_p(&mut self, sql: impl Into<String>, p: impl Into<Value>) {
        self.wheres.push(sql.into());
        self.params.push(p.into());
    }

    fn where_sql(&self) -> String {
        if self.wheres.is_empty() {
            "1".to_owned()
        } else {
            self.wheres.join(" AND ")
        }
    }

    /// The `WITH` clause that must start the statement (empty without a text query).
    fn with_sql(&self) -> String {
        if self.text.is_some() {
            format!(
                "WITH fts(rid, rank) AS MATERIALIZED (SELECT rowid, {BM25} FROM entry_fts WHERE entry_fts MATCH ?) "
            )
        } else {
            String::new()
        }
    }

    /// `FROM <entries e, joined to the matches> <extra_join> WHERE <filters>`; `extra_join` must only join further
    /// tables to `e`.
    fn sql_from_where(&self, extra_join: &str) -> String {
        let from = match self.join {
            TextJoin::None => "FROM entries e".to_owned(),
            TextJoin::Inner => "FROM fts CROSS JOIN entries e ON e.seq = fts.rid".to_owned(),
            TextJoin::Left => "FROM entries e LEFT JOIN fts ON fts.rid = e.seq".to_owned(),
        };
        format!("{from} {extra_join} WHERE {}", self.where_sql())
    }

    /// The parameters of `with_sql() + sql_from_where(..)`, in the order they appear.
    fn params(&self) -> Vec<Value> {
        let mut out = Vec::with_capacity(self.params.len() + 1);
        if let Some(m) = &self.text {
            out.push(Value::Text(m.clone()));
        }
        out.extend(self.params.iter().cloned());
        out
    }

    /// A whole statement: `WITH .. SELECT <cols> FROM .. WHERE .. <tail>`, with its parameters (`tail` takes none).
    fn select(&self, cols: &str, extra_join: &str, tail: &str) -> (String, Vec<Value>) {
        (
            format!(
                "{}SELECT {cols} {} {tail}",
                self.with_sql(),
                self.sql_from_where(extra_join)
            ),
            self.params(),
        )
    }
}

/// Builds the filter of `q` (sort and paging are not part of it).
pub(crate) fn build(
    conn: &Connection,
    q: &EntryQuery,
    now: Timestamp,
) -> Result<Filter, StoreError> {
    let mut f = Filter::default();
    push_filters(conn, &mut f, q, now, 0)?;
    Ok(f)
}

fn visibility(f: &mut Filter, v: Visibility, col_true: &str, col_false: &str) {
    match v {
        Visibility::Exclude => f.push(col_false),
        Visibility::Only => f.push(col_true),
        Visibility::Include => {}
    }
}

fn push_filters(
    conn: &Connection,
    f: &mut Filter,
    q: &EntryQuery,
    now: Timestamp,
    depth: u32,
) -> Result<(), StoreError> {
    let top = depth == 0;
    if top {
        // A nested (smart collection) query inherits the outer visibility.
        visibility(
            f,
            q.trashed,
            "e.deleted_at IS NOT NULL",
            "e.deleted_at IS NULL",
        );
        visibility(f, q.archived, "e.archived = 1", "e.archived = 0");
    }
    if let Some(m) = q.text.as_deref().and_then(fts::sanitize) {
        if top {
            f.text = Some(m);
            f.ranked = true;
            if q.trashed == Visibility::Exclude {
                f.join = TextJoin::Inner;
            } else {
                f.join = TextJoin::Left;
                // Trashed entries are not in entry_fts (the view drops them): match the same columns directly, with
                // the same Unicode casefolding on both sides.
                let terms = fts::folded_tokens(q.text.as_deref().unwrap_or_default());
                f.push_p(
                    format!(
                        "(fts.rid IS NOT NULL OR (e.deleted_at IS NOT NULL AND cb_has_terms({TRASH_TEXT}, ?)))"
                    ),
                    terms.join("\n"),
                );
            }
        } else {
            f.push_p(
                "e.seq IN (SELECT rowid FROM entry_fts WHERE entry_fts MATCH ?)",
                m,
            );
        }
    }
    if !q.kinds.is_empty() {
        let mut marks = Vec::new();
        for k in &q.kinds {
            marks.push("?");
            f.params.push(Value::Text(enum_str(k)?));
        }
        f.push(format!("e.kind IN ({})", marks.join(", ")));
    }
    for t in &q.tags_all {
        if let Some(name) = super::shared::normalize_tag(t) {
            f.push_p(
                "EXISTS (SELECT 1 FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE et.entry_id = e.id AND t.name_key = ?)",
                super::shared::tag_key(&name),
            );
        }
    }
    for t in &q.tags_none {
        if let Some(name) = super::shared::normalize_tag(t) {
            f.push_p(
                "NOT EXISTS (SELECT 1 FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE et.entry_id = e.id AND t.name_key = ?)",
                super::shared::tag_key(&name),
            );
        }
    }
    if q.untagged {
        f.push("NOT EXISTS (SELECT 1 FROM entry_tags et WHERE et.entry_id = e.id)");
    }
    if let Some(a) = q.author.as_deref().map(fold).filter(|a| !a.is_empty()) {
        f.push_p("instr(e.author_fold, ?) > 0", a);
    }
    if let Some(c) = &q.collection {
        push_collection(conn, f, c, now, depth)?;
    }
    if let Some(source) = q.source {
        f.push_p(
            "EXISTS (SELECT 1 FROM entry_resources er JOIN resource_hits rh ON rh.resource_id = er.resource_id
               WHERE er.entry_id = e.id AND er.state IN ('suggested', 'saved') AND rh.source = ?)",
            enum_str(&source)?,
        );
    }
    if !q.statuses.is_empty() {
        let mut marks = Vec::new();
        for s in &q.statuses {
            marks.push("?");
            f.params.push(Value::Text(enum_str(s)?));
        }
        f.push(format!("e.status IN ({})", marks.join(", ")));
    }
    match q.placement {
        PlacementFilter::Any => {}
        PlacementFilter::Homeless => f.push("e.n_used = 0"),
        PlacementFilter::Placed => f.push("e.n_used > 0"),
    }
    if let Some((from, to)) = q.created {
        if from != Timestamp::MIN {
            f.push_p("e.created_at >= ?", ts(from));
        }
        if to != Timestamp::MAX {
            f.push_p("e.created_at < ?", ts(to));
        }
    }
    if let Some(a) = q.attribution {
        f.push_p(
            "EXISTS (SELECT 1 FROM quote_attributions qa WHERE qa.entry_id = e.id AND qa.status = ?)",
            enum_str(&a)?,
        );
    }
    if q.flagged_only {
        f.push(
            "(SELECT r.status FROM refinements r WHERE r.entry_id = e.id AND r.original_version = e.current_version
               ORDER BY r.created_at DESC, r.id DESC LIMIT 1) = 'flagged'",
        );
    }
    if let Some(s) = q.starred {
        f.push_p("e.starred = ?", s);
    }
    if let Some(p) = q.private {
        f.push_p("e.private = ?", p);
    }
    if q.inbox {
        f.push("e.reviewed_at IS NULL");
    }
    match q.has_sources {
        Some(true) => f.push("e.n_sources > 0"),
        Some(false) => f.push("e.n_sources = 0"),
        None => {}
    }
    if let Some(want) = q.has_links {
        let any = "(EXISTS (SELECT 1 FROM entry_links l WHERE l.src = e.id AND l.kind <> 'duplicate')
                    OR EXISTS (SELECT 1 FROM entry_links l WHERE l.dst = e.id AND l.kind <> 'duplicate'))";
        if want {
            f.push(any);
        } else {
            f.push(format!("NOT {any}"));
        }
    }
    Ok(())
}

/// The searchable text of a trashed entry (`e`), the columns of the `entry_fts_src` view: title, every original,
/// the ok refinements, tags, and attribution (found author and user source).
const TRASH_TEXT: &str = "ifnull(e.title, '') || ' ' || ifnull(e.user_source, '') || ' ' || \
    ifnull((SELECT group_concat(o.text, ' ') FROM entry_originals o WHERE o.entry_id = e.id), '') || ' ' || \
    ifnull((SELECT group_concat(r.text, ' ') FROM refinements r WHERE r.entry_id = e.id AND r.status = 'ok'), '') || ' ' || \
    ifnull((SELECT group_concat(t.name, ' ') FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE et.entry_id = e.id), '') || ' ' || \
    ifnull((SELECT qa.found_author FROM quote_attributions qa WHERE qa.entry_id = e.id), '')";

/// A resolved collection row.
pub(crate) struct CollectionRow {
    pub(crate) id: CollectionId,
    pub(crate) kind: String,
    pub(crate) query: Option<String>,
}

/// Resolves a collection reference: by id, or by name case-insensitively (the oldest collection wins a tie).
pub(crate) fn resolve_collection(
    conn: &Connection,
    c: &CollectionRef,
) -> Result<Option<CollectionRow>, StoreError> {
    match c {
        CollectionRef::Id(id) => conn
            .prepare_cached("SELECT kind, query FROM collections WHERE id = ?1")
            .and_then(|mut s| {
                s.query_row([id.blob()], |r| {
                    Ok(CollectionRow {
                        id: *id,
                        kind: r.get(0)?,
                        query: r.get(1)?,
                    })
                })
                .optional()
            })
            .db(),
        CollectionRef::Name(name) => {
            let want = fold(name);
            let mut stmt = conn
                .prepare_cached(
                    "SELECT id, name, kind, query FROM collections ORDER BY created_at, id",
                )
                .db()?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        crate::db::get_id::<CollectionId>(r, 0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                })
                .db()?;
            for row in rows {
                let (id, n, kind, query) = row.db()?;
                if fold(&n) == want {
                    return Ok(Some(CollectionRow { id, kind, query }));
                }
            }
            Ok(None)
        }
    }
}

fn push_collection(
    conn: &Connection,
    f: &mut Filter,
    c: &CollectionRef,
    now: Timestamp,
    depth: u32,
) -> Result<(), StoreError> {
    let Some(row) = resolve_collection(conn, c)? else {
        // An unknown collection matches nothing.
        f.push("0");
        return Ok(());
    };
    if row.kind == "smart" {
        if depth >= MAX_NESTING {
            f.push("0");
            return Ok(());
        }
        let (sub, _) = cb_text::query::parse_query(row.query.as_deref().unwrap_or_default(), now);
        let mut inner = Filter::default();
        push_filters(conn, &mut inner, &sub, now, depth + 1)?;
        f.push(format!("({})", inner.where_sql()));
        f.params.extend(inner.params);
    } else {
        f.push_p(
            "EXISTS (SELECT 1 FROM collection_entries ce WHERE ce.collection_id = ? AND ce.entry_id = e.id)",
            row.id.blob().to_vec(),
        );
    }
    Ok(())
}

/// The ORDER BY key of `sort` (NULL = no value, sorted last in both directions).
fn sort_key(sort: EntrySort, ranked: bool) -> String {
    match sort {
        EntrySort::Created => "e.created_at".to_owned(),
        EntrySort::Updated => "e.updated_at".to_owned(),
        EntrySort::Relevance if ranked => "-fts.rank".to_owned(),
        EntrySort::Relevance => "e.created_at".to_owned(),
        EntrySort::Title => "NULLIF(e.title_fold, '')".to_owned(),
        EntrySort::Kind => {
            let arms: Vec<String> = EntryKind::ALL
                .iter()
                .enumerate()
                .filter_map(|(i, k)| enum_str(k).ok().map(|s| format!("WHEN '{s}' THEN {i}")))
                .collect();
            format!("CASE e.kind {} END", arms.join(" "))
        }
        EntrySort::Tags => "e.tag_first".to_owned(),
        EntrySort::Author => "e.author_fold".to_owned(),
        EntrySort::Sources => "e.n_sources".to_owned(),
        EntrySort::Used => "e.n_used".to_owned(),
        EntrySort::Status => {
            let arms: Vec<String> = EntryStatus::ALL
                .iter()
                .filter_map(|s| {
                    enum_str(s)
                        .ok()
                        .map(|v| format!("WHEN '{v}' THEN {}", s.sort_rank()))
                })
                .collect();
            format!("CASE e.status {} END", arms.join(" "))
        }
        // Never-seen entries count as the oldest.
        EntrySort::Stale => "COALESCE(e.last_seen_at, '')".to_owned(),
    }
}

/// One page of matching entry seqs, in order, and the total number of matches.
pub(crate) fn page(
    conn: &Connection,
    q: &EntryQuery,
    now: Timestamp,
) -> Result<(Vec<i64>, u64), StoreError> {
    let f = build(conn, q, now)?;
    let total = count_filter(conn, &f)?;
    let dir = match q.dir {
        SortDir::Asc => "ASC",
        SortDir::Desc => "DESC",
    };
    let key = sort_key(q.sort, f.ranked);
    let limit = if q.limit == 0 {
        EntryQuery::DEFAULT_LIMIT
    } else {
        q.limit
    };
    let pin = if q.pinned_first && !(q.sort == EntrySort::Relevance && f.ranked) {
        "e.pinned DESC, "
    } else {
        ""
    };
    let (sql, mut all) = f.select(
        "e.seq",
        "",
        &format!("ORDER BY {pin}{key} {dir} NULLS LAST, e.seq DESC LIMIT ? OFFSET ?"),
    );
    all.push(Value::Integer(i64::from(limit)));
    all.push(Value::Integer(i64::from(q.offset)));
    let mut stmt = conn.prepare_cached(&sql).db()?;
    let seqs = stmt
        .query_map(params_from_iter(all.iter()), |r| r.get::<_, i64>(0))
        .db()?
        .collect::<rusqlite::Result<Vec<i64>>>()
        .db()?;
    Ok((seqs, u64::try_from(total.max(0)).unwrap_or(0)))
}

/// `count(*)` of a built filter.
fn count_filter(conn: &Connection, f: &Filter) -> Result<i64, StoreError> {
    let (sql, params) = f.select("count(*)", "", "");
    conn.prepare_cached(&sql)
        .and_then(|mut s| s.query_row(params_from_iter(params.iter()), |r| r.get(0)))
        .db()
}

/// Number of entries matching `q` (paging ignored).
pub(crate) fn count(conn: &Connection, q: &EntryQuery, now: Timestamp) -> Result<u32, StoreError> {
    let f = build(conn, q, now)?;
    Ok(count_u32(count_filter(conn, &f)?))
}

/// Facet counts over the entries matching `q`.
pub(crate) fn facets(
    conn: &Connection,
    q: &EntryQuery,
    now: Timestamp,
) -> Result<Facets, StoreError> {
    let f = build(conn, q, now)?;
    let params = f.params();

    let mut kinds_n: BTreeMap<String, u32> = BTreeMap::new();
    let mut statuses_n: BTreeMap<String, u32> = BTreeMap::new();
    let mut homeless = 0u32;
    {
        let (sql, _) = f.select(
            "e.kind, e.status, e.n_used = 0, count(*)",
            "",
            "GROUP BY 1, 2, 3",
        );
        let mut stmt = conn.prepare_cached(&sql).db()?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .db()?;
        for row in rows {
            let (k, s, h, n) = row.db()?;
            let n = count_u32(n);
            *kinds_n.entry(k).or_default() += n;
            *statuses_n.entry(s).or_default() += n;
            if h {
                homeless += n;
            }
        }
    }
    let mut kinds = Vec::new();
    for k in EntryKind::ALL {
        if let Some(n) = kinds_n.get(&enum_str(&k)?).copied().filter(|n| *n > 0) {
            kinds.push((k, n));
        }
    }
    let mut statuses = Vec::new();
    for s in EntryStatus::ALL {
        if let Some(n) = statuses_n.get(&enum_str(&s)?).copied().filter(|n| *n > 0) {
            statuses.push((s, n));
        }
    }

    let mut tags: BTreeMap<String, (String, u32)> = BTreeMap::new();
    {
        let sql = format!(
            "{}SELECT t.name, count(*) FROM entry_tags et JOIN tags t ON t.id = et.tag_id
             WHERE et.entry_id IN (SELECT e.id {}) GROUP BY t.id",
            f.with_sql(),
            f.sql_from_where("")
        );
        let mut stmt = conn.prepare_cached(&sql).db()?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .db()?;
        for row in rows {
            let (name, n) = row.db()?;
            let e = tags.entry(fold(&name)).or_insert_with(|| (name, 0));
            e.1 += count_u32(n);
        }
    }
    let mut authors: BTreeMap<String, (String, u32)> = BTreeMap::new();
    {
        let (sql, _) = f.select(
            "COALESCE(NULLIF(trim(qa.found_author), ''), e.stated_author), count(*)",
            "LEFT JOIN quote_attributions qa ON qa.entry_id = e.id",
            "AND e.author_fold IS NOT NULL GROUP BY 1",
        );
        let mut stmt = conn.prepare_cached(&sql).db()?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
            })
            .db()?;
        for row in rows {
            let (name, n) = row.db()?;
            let Some(name) = name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()) else {
                continue;
            };
            let e = authors.entry(fold(&name)).or_insert_with(|| (name, 0));
            e.1 += count_u32(n);
        }
    }
    Ok(Facets {
        kinds,
        tags: ranked(tags),
        authors: ranked(authors),
        statuses,
        homeless,
    })
}

/// Facet values by count (descending), then casefolded name.
fn ranked(m: BTreeMap<String, (String, u32)>) -> Vec<(String, u32)> {
    let mut v: Vec<(String, (String, u32))> = m.into_iter().collect();
    v.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(&b.0)));
    v.into_iter().map(|(_, (name, n))| (name, n)).collect()
}
