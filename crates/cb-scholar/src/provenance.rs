//! Quote provenance without a model (DESIGN §4.10, §8.6 "Quote provenance"): Wikiquote phrase search, section
//! classification of the enclosing heading, comparison with the claimed author, Wikidata author normalization.
//! `ScholarHub::quote_provenance` is the entry point.
//!
//! Steps:
//! 1. Normalize the quote (straight quotes, collapsed whitespace, surrounding quotation marks and a trailing
//!    "— Author" attribution stripped).
//! 2. Search Wikiquote for the most distinctive 6–10-word window as an exact phrase; when that finds nothing, for the
//!    six longest content words. The claimed author (or, failing that, the model's `author_hint`) adds its own pages
//!    from a title search: the hint only chooses pages to read.
//! 3. Read at most five pages (`action=parse&prop=sections|wikitext|properties`; the verdict per page and quote is
//!    cached for a year), find the quote by sliding-window token similarity (>= 0.85) and classify the enclosing
//!    level-2 heading.
//! 4. Compare the page's author with the claimed author: Verified, AttributedOnly, Misattributed, Disputed, Conflict
//!    or NotFound. "Quotes about X" sections never attribute a quote to X.
//! 5. The found author's Wikidata Q-ID: the author page's own `wikibase_item`, else the first `wbsearchentities` hit
//!    whose label names the author and whose description reads like a person's (life dates or an occupation); none
//!    otherwise, since a bare name ("Seneca") also matches cities, peoples and given names.
//!
//! The model's `author_hint` never becomes `claimed_author` or `found_author`: a found author always comes from a
//! Wikiquote page (its subject or the author a work page credits) or, when the page's reference line names the claimed
//! author, from the claim itself.

use std::sync::Arc;
use std::time::Duration;

use cb_types::{
    AttributionStatus, AuthorBasis, EntryId, QueryTrigger, QuoteAttribution, Resource, ResourceId,
    ResourceKind, SourceHit, SourceId, Timestamp,
};
use futures::FutureExt as _;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::hub::{Inner, LogCtx, Sent, Snapshot};
use crate::parse::{
    SectionInfo, WikiquotePage, WikiquoteSection, locate_quote, match_tokens, page_facts,
};
use crate::sources::{wiki_lang, wikiquote};
use crate::{QueryKind, SourceError, SourceQuery};

/// The quotation to check.
///
/// There is no privacy flag (frozen signature): the quotation and the claimed author are sent to Wikiquote and
/// Wikidata, so callers must never build one for a private entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvenanceInput<'a> {
    /// The quotation as it appears in the entry (normalized by the checker: straight quotes, collapsed whitespace,
    /// attribution stripped).
    pub quote: &'a str,
    /// The author the user stated or the text names; compared with the page's author (Conflict when they differ).
    pub claimed_author: Option<&'a str>,
    /// Model guess: a search hint only, used to choose which pages to search. Never becomes an attribution.
    pub author_hint: Option<&'a str>,
    /// Language of the entry; selects the Wikiquote wiki.
    pub lang: &'a str,
}

/// Pages read per check.
const MAX_PAGES: usize = 5;
/// Pages taken from the phrase (or keyword) search.
const PHRASE_PAGES: usize = 3;
/// Pages taken from the author search.
const AUTHOR_PAGES: usize = 2;
/// Hits requested per Wikiquote search.
const SEARCH_LIMIT: u32 = 5;
const PHRASE_MIN_WORDS: usize = 6;
const PHRASE_MAX_WORDS: usize = 10;
const FALLBACK_WORDS: usize = 6;
/// Section verdicts are entity data (§8.6): cached for a year.
const EVIDENCE_TTL: Duration = Duration::from_secs(365 * 86_400);
/// Missing pages are remembered for a month.
const MISSING_TTL: Duration = Duration::from_secs(30 * 86_400);
/// Jaro-Winkler similarity at which two name tokens are the same name (spelling variants).
const NAME_TOKEN_SIMILARITY: f64 = 0.92;

/// The class of the level-2 heading enclosing the quote on a page, as cached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Section {
    Sourced,
    Attributed,
    Misattributed,
    Disputed,
    /// "Quotes about X": quotations by other people.
    About,
    Other,
}

impl Section {
    fn of(s: &WikiquoteSection) -> Self {
        match s {
            WikiquoteSection::Sourced => Self::Sourced,
            WikiquoteSection::Attributed => Self::Attributed,
            WikiquoteSection::Misattributed => Self::Misattributed,
            WikiquoteSection::Disputed => Self::Disputed,
            WikiquoteSection::Other(h) => {
                let h = h.trim().to_lowercase();
                if h.starts_with("quotes about")
                    || h.starts_with("quotations about")
                    || h.starts_with("about ")
                    || h.starts_with("said about")
                {
                    Self::About
                } else {
                    Self::Other
                }
            }
        }
    }
}

/// Where the quote is on a page (cached).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Found {
    section: Section,
    similarity: f32,
    citation_line: Option<String>,
    headings: Vec<String>,
    work: Option<String>,
    anchor: Option<String>,
}

/// What one page says about one quote (cached as the snippet of a `QuoteSource` resource).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Evidence {
    exists: bool,
    title: String,
    url: String,
    is_person: bool,
    subject: Option<String>,
    /// The name the lead gives an author page ("Lucius Annaeus Seneca").
    lead_name: Option<String>,
    credited: Option<String>,
    qid: Option<String>,
    found: Option<Found>,
}

/// One possible verdict, ranked by `priority` then similarity.
#[derive(Clone, Debug)]
struct Candidate {
    priority: u8,
    status: AttributionStatus,
    found_author: Option<String>,
    work: Option<String>,
    similarity: f32,
    evidence_url: String,
    citation_text: Option<String>,
    /// The Q-ID the page itself gives the found author.
    qid: Option<String>,
}

/// Runs the check; see the module docs.
pub(crate) async fn check(
    inner: &Arc<Inner>,
    entry: Option<EntryId>,
    input: ProvenanceInput<'_>,
    cancel: &CancellationToken,
) -> Result<QuoteAttribution, SourceError> {
    let snap = inner.snapshot();
    if snap.cfg.offline {
        return Err(SourceError::Offline);
    }
    if !snap.cfg.enabled.contains(&SourceId::Wikiquote) {
        return Err(SourceError::Disabled);
    }
    let log = LogCtx {
        entry,
        trigger: QueryTrigger::Provenance,
    };
    let lang = wiki_lang(input.lang);
    let quote = normalize_quote(input.quote);
    let claimed = input
        .claimed_author
        .map(normalize_name)
        .filter(|s| !s.is_empty());
    let hint = input
        .author_hint
        .map(normalize_name)
        .filter(|s| !s.is_empty());
    let mut out = QuoteAttribution {
        claimed_author: claimed.clone(),
        found_author: None,
        author_basis: None,
        work: None,
        status: AttributionStatus::NotFound,
        similarity: 0.0,
        evidence_url: None,
        citation_text: None,
        wikidata_qid: None,
        checked_at: Timestamp::now(),
    };
    if match_tokens(&quote).is_empty() {
        return Ok(out);
    }
    let mut first_error: Option<SourceError> = None;
    let mut note = |e: SourceError| {
        tracing::debug!(error = %e, "a provenance request failed");
        first_error.get_or_insert(e);
    };

    // 2. Candidate pages.
    let mut titles: Vec<String> = Vec::new();
    let phrase = SourceQuery {
        text: distinctive_phrase(&quote, &lang),
        kind: QueryKind::Phrase,
        limit: SEARCH_LIMIT,
        lang: lang.clone(),
    };
    match search_titles(inner, &snap, &phrase, log, cancel).await {
        Ok(found) => titles.extend(found.into_iter().take(PHRASE_PAGES)),
        Err(e) => note(e),
    }
    if cancel.is_cancelled() {
        return Err(SourceError::Timeout);
    }
    if titles.is_empty()
        && let Some(words) = fallback_keywords(&quote, &lang)
        && words != phrase.text
    {
        let q = SourceQuery {
            text: words,
            kind: QueryKind::Keyword,
            limit: SEARCH_LIMIT,
            lang: lang.clone(),
        };
        match search_titles(inner, &snap, &q, log, cancel).await {
            Ok(found) => titles.extend(found.into_iter().take(PHRASE_PAGES)),
            Err(e) => note(e),
        }
    }
    if let Some(author) = claimed.as_deref().or(hint.as_deref()) {
        let q = SourceQuery {
            text: author.to_owned(),
            kind: QueryKind::Keyword,
            limit: SEARCH_LIMIT,
            lang: lang.clone(),
        };
        match search_titles(inner, &snap, &q, log, cancel).await {
            Ok(found) => titles.extend(
                found
                    .into_iter()
                    .filter(|t| names_match(author, page_name(t)))
                    .take(AUTHOR_PAGES),
            ),
            Err(e) => note(e),
        }
    }
    if cancel.is_cancelled() {
        return Err(SourceError::Timeout);
    }
    let mut seen = std::collections::HashSet::new();
    titles.retain(|t| seen.insert(t.to_lowercase()));
    titles.truncate(MAX_PAGES);

    // 3–4. Read the pages and judge.
    let mut best: Option<Candidate> = None;
    for title in &titles {
        let ev = match evidence(inner, &snap, &lang, title, &quote, log, cancel).await {
            Ok(ev) => ev,
            Err(e) => {
                if cancel.is_cancelled() {
                    return Err(SourceError::Timeout);
                }
                note(e);
                continue;
            }
        };
        if let Some(c) = judge(&ev, claimed.as_deref())
            && best
                .as_ref()
                .is_none_or(|b| (c.priority, c.similarity) > (b.priority, b.similarity))
        {
            best = Some(c);
        }
        if best.as_ref().is_some_and(|b| b.priority >= 5) {
            break;
        }
    }
    if cancel.is_cancelled() {
        return Err(SourceError::Timeout);
    }
    let Some(best) = best else {
        return match first_error {
            Some(e) => Err(e),
            None => Ok(out),
        };
    };
    out.status = best.status;
    out.similarity = best.similarity;
    out.work = best.work;
    out.evidence_url = Some(best.evidence_url);
    out.citation_text = best.citation_text;
    out.author_basis =
        (best.status == AttributionStatus::Verified).then_some(AuthorBasis::WikiquoteVerified);
    // 5. The found author's Q-ID.
    if let Some(author) = best.found_author.as_deref() {
        out.wikidata_qid = match best.qid {
            Some(q) => Some(q),
            None => wikidata_qid(inner, &snap, &lang, author, log, cancel).await,
        };
    }
    out.found_author = best.found_author;
    Ok(out)
}

/// Titles of a Wikiquote search, in rank order.
async fn search_titles(
    inner: &Inner,
    snap: &Snapshot,
    q: &SourceQuery,
    log: LogCtx,
    cancel: &CancellationToken,
) -> Result<Vec<String>, SourceError> {
    if q.text.trim().is_empty() {
        return Ok(Vec::new());
    }
    match inner
        .search(snap, SourceId::Wikiquote, q, log, cancel)
        .await
    {
        Sent::Ok(hits) => Ok(hits
            .into_iter()
            .filter_map(|r| {
                r.hits
                    .into_iter()
                    .find(|h| h.source == SourceId::Wikiquote)
                    .map(|h| h.native_id)
            })
            .filter(|t| !t.trim().is_empty())
            .collect()),
        Sent::Blocked(e) | Sent::Failed(e) => Err(e),
        Sent::Cancelled => Err(SourceError::Timeout),
    }
}

/// What one page says about the quote: from the cache, else fetched and classified (and cached).
async fn evidence(
    inner: &Inner,
    snap: &Snapshot,
    lang: &str,
    title: &str,
    quote: &str,
    log: LogCtx,
    cancel: &CancellationToken,
) -> Result<Evidence, SourceError> {
    let key = format!(
        "prov:v1:{lang}:{}:{}",
        title.trim(),
        match_tokens(quote).join(" ")
    );
    let log_query = format!("page: {}", title.trim());
    if let Some(cached) = inner.cache.get(SourceId::Wikiquote, key.clone()).await
        && let Some(ev) = cached
            .first()
            .and_then(|r| r.snippet.as_deref())
            .and_then(|s| serde_json::from_str::<Evidence>(s).ok())
    {
        inner.log_cached(SourceId::Wikiquote, &log_query, log, u32::from(ev.exists));
        return Ok(ev);
    }
    let sent = inner
        .guarded(
            snap,
            SourceId::Wikiquote,
            &log_query,
            log,
            cancel,
            |_, cx| wikiquote::fetch_page(cx, lang, title).boxed(),
            |p: &Option<WikiquotePage>| u32::from(p.is_some()),
        )
        .await;
    let page = match sent {
        Sent::Ok(page) => page,
        Sent::Blocked(e) | Sent::Failed(e) => return Err(e),
        Sent::Cancelled => return Err(SourceError::Timeout),
    };
    let ev = match page {
        None => Evidence {
            exists: false,
            title: title.trim().to_owned(),
            url: wikiquote::page_url(&snap.ctx, lang, title),
            is_person: false,
            subject: None,
            lead_name: None,
            credited: None,
            qid: None,
            found: None,
        },
        Some(page) => {
            // Locating the quote is CPU work proportional to the page (up to 2 MiB): off the async workers.
            let url = wikiquote::page_url(&snap.ctx, lang, &page.title);
            let quote = quote.to_owned();
            match tokio::task::spawn_blocking(move || classify_page(&page, &quote, url)).await {
                Ok(ev) => ev,
                Err(e) => {
                    tracing::error!(error = %e, "classifying a Wikiquote page failed");
                    return Err(SourceError::Parse("internal error".to_owned()));
                }
            }
        }
    };
    let ttl = if ev.exists { EVIDENCE_TTL } else { MISSING_TTL };
    match serde_json::to_string(&ev) {
        Ok(json) => {
            let resource = Resource {
                id: ResourceId::new(),
                kind: ResourceKind::QuoteSource,
                title: ev.title.clone(),
                authors: ev.subject.iter().cloned().collect(),
                year: None,
                venue: Some("Wikiquote".to_owned()),
                doi: None,
                url: ev.url.clone(),
                oa_url: None,
                snippet: Some(json),
                citations: None,
                hits: vec![SourceHit {
                    source: SourceId::Wikiquote,
                    native_id: ev.title.clone(),
                    rank: 1,
                    query: log_query,
                }],
            };
            inner
                .cache
                .put(SourceId::Wikiquote, key, vec![resource], ttl)
                .await;
        }
        Err(e) => tracing::warn!(error = %e, "could not cache a provenance verdict"),
    }
    Ok(ev)
}

/// Classifies one fetched page for one quote.
fn classify_page(page: &WikiquotePage, quote: &str, url: String) -> Evidence {
    let facts = page_facts(&page.title, &page.wikitext);
    let found = locate_quote(&page.wikitext, quote).map(|loc| Found {
        section: Section::of(&loc.section),
        similarity: loc.similarity,
        citation_line: loc.citation_line,
        headings: loc.headings,
        work: loc.work,
        anchor: loc
            .deepest_heading
            .as_ref()
            .map(|(level, text)| anchor_for(&page.sections, *level, text)),
    });
    let lead_name = facts
        .lead
        .split(" (")
        .next()
        .map(str::trim)
        .filter(|n| {
            facts.is_person
                && !n.is_empty()
                && n.split_whitespace().count() <= 6
                && n.len() < facts.lead.len()
        })
        .map(str::to_owned);
    Evidence {
        exists: true,
        title: page.title.clone(),
        url,
        is_person: facts.is_person,
        subject: facts.subject,
        lead_name,
        credited: facts.credited,
        qid: page.wikibase_item.clone(),
        found,
    }
}

/// The anchor of the section with this heading (MediaWiki's own when `sections` lists it).
fn anchor_for(sections: &[SectionInfo], level: u8, text: &str) -> String {
    sections
        .iter()
        .find(|s| s.level == level && s.line == text)
        .or_else(|| sections.iter().find(|s| s.line == text))
        .map(|s| s.anchor.clone())
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| crate::sources::wiki_title_path(text))
}

/// The verdict one page supports, if any.
fn judge(ev: &Evidence, claimed: Option<&str>) -> Option<Candidate> {
    use AttributionStatus as S;
    let found = ev.found.as_ref()?;
    if !ev.exists || found.section == Section::About {
        return None;
    }
    let mut c = Candidate {
        priority: 0,
        status: S::NotFound,
        found_author: None,
        work: found.work.clone(),
        similarity: found.similarity,
        evidence_url: match &found.anchor {
            Some(a) => format!("{}#{a}", ev.url),
            None => ev.url.clone(),
        },
        citation_text: citation_text(found),
        qid: None,
    };
    let section = found.section;
    if ev.is_person {
        let subject = ev.subject.clone()?;
        let is_claimed = claimed.map(|c| {
            names_match(c, &subject) || ev.lead_name.as_deref().is_some_and(|l| names_match(c, l))
        });
        let (priority, status, credit) = match (is_claimed, section) {
            (Some(true), Section::Sourced) => (6, S::Verified, true),
            (Some(true), Section::Attributed) => (6, S::AttributedOnly, true),
            (Some(true), Section::Misattributed) => (6, S::Misattributed, false),
            (Some(true), Section::Disputed) => (6, S::Disputed, true),
            (Some(true), Section::Other) => (4, S::AttributedOnly, true),
            (Some(false), Section::Sourced | Section::Attributed) => (2, S::Conflict, true),
            (None, Section::Sourced) => (5, S::Verified, true),
            (None, Section::Attributed) => (3, S::AttributedOnly, true),
            (None, Section::Disputed) => (3, S::Disputed, true),
            (None, Section::Misattributed) => (3, S::Misattributed, false),
            (None, Section::Other) => (2, S::AttributedOnly, true),
            _ => return None,
        };
        c.priority = priority;
        c.status = status;
        if credit {
            c.found_author = Some(subject);
            c.qid = ev.qid.clone();
        }
        return Some(c);
    }
    // A work or theme page.
    let credited = ev.credited.as_deref();
    match claimed {
        Some(claim) => {
            let cited = found
                .citation_line
                .as_deref()
                .is_some_and(|line| name_mentioned(claim, line));
            if let Some(a) = credited.filter(|a| names_match(claim, a)) {
                let (status, credit) = match section {
                    Section::Sourced => (S::Verified, true),
                    Section::Misattributed => (S::Misattributed, false),
                    Section::Disputed => (S::Disputed, true),
                    _ => (S::AttributedOnly, true),
                };
                c.priority = 4;
                c.status = status;
                c.found_author = credit.then(|| a.to_owned());
            } else if cited {
                let (status, credit) = match section {
                    Section::Misattributed => (S::Misattributed, false),
                    Section::Disputed => (S::Disputed, true),
                    _ => (S::AttributedOnly, true),
                };
                c.priority = 4;
                c.status = status;
                c.found_author = credit.then(|| claim.to_owned());
            } else if let Some(a) = credited
                && matches!(
                    section,
                    Section::Sourced | Section::Attributed | Section::Other
                )
            {
                c.priority = 1;
                c.status = S::Conflict;
                c.found_author = Some(a.to_owned());
            } else {
                return None;
            }
        }
        None => {
            let a = credited?;
            if !matches!(
                section,
                Section::Sourced | Section::Attributed | Section::Other
            ) {
                return None;
            }
            c.priority = 1;
            c.status = S::AttributedOnly;
            c.found_author = Some(a.to_owned());
        }
    }
    Some(c)
}

/// The headings below the category and the reference line, joined: "Epistulae Morales ad Lucilium, Letter XIII: On
/// Groundless Fears, Line 5."
fn citation_text(found: &Found) -> Option<String> {
    let mut parts: Vec<&str> = found.headings.iter().map(String::as_str).collect();
    if let Some(line) = found.citation_line.as_deref() {
        parts.push(line);
    }
    let text = parts.join(", ");
    (!text.is_empty()).then_some(text)
}

/// The found author's Q-ID from Wikidata `wbsearchentities`: the first hit whose label names the author and whose
/// description reads like a person's; failures are ignored.
async fn wikidata_qid(
    inner: &Inner,
    snap: &Snapshot,
    lang: &str,
    author: &str,
    log: LogCtx,
    cancel: &CancellationToken,
) -> Option<String> {
    if !snap.cfg.enabled.contains(&SourceId::Wikidata) || cancel.is_cancelled() {
        return None;
    }
    let q = SourceQuery {
        text: author.to_owned(),
        kind: QueryKind::Entity,
        limit: SEARCH_LIMIT,
        lang: lang.to_owned(),
    };
    match inner
        .search(snap, SourceId::Wikidata, &q, log, cancel)
        .await
    {
        Sent::Ok(hits) => hits
            .into_iter()
            .filter(|r| {
                names_match(author, &r.title)
                    && r.snippet.as_deref().is_some_and(describes_a_person)
            })
            .find_map(|r| {
                r.hits
                    .into_iter()
                    .find(|h| h.source == SourceId::Wikidata && crate::parse::is_qid(&h.native_id))
                    .map(|h| h.native_id)
            }),
        Sent::Blocked(e) | Sent::Failed(e) => {
            tracing::debug!(error = %e, "Wikidata lookup failed");
            None
        }
        Sent::Cancelled => None,
    }
}

// ------------------------------------------------------------------------------------------------------------------
// Text helpers

/// Words that make a Wikidata description a person's ("Roman Stoic philosopher, statesman and dramatist").
const OCCUPATIONS: &[&str] = &[
    "philosopher",
    "writer",
    "author",
    "poet",
    "poetess",
    "novelist",
    "playwright",
    "dramatist",
    "essayist",
    "journalist",
    "critic",
    "historian",
    "theologian",
    "scholar",
    "scientist",
    "physicist",
    "chemist",
    "biologist",
    "mathematician",
    "astronomer",
    "economist",
    "psychologist",
    "psychiatrist",
    "sociologist",
    "anthropologist",
    "linguist",
    "physician",
    "lawyer",
    "jurist",
    "politician",
    "statesman",
    "stateswoman",
    "diplomat",
    "emperor",
    "empress",
    "king",
    "queen",
    "pharaoh",
    "president",
    "minister",
    "senator",
    "general",
    "soldier",
    "activist",
    "revolutionary",
    "reformer",
    "orator",
    "rhetorician",
    "teacher",
    "professor",
    "educator",
    "priest",
    "monk",
    "nun",
    "bishop",
    "pope",
    "rabbi",
    "imam",
    "saint",
    "mystic",
    "prophet",
    "preacher",
    "actor",
    "actress",
    "comedian",
    "singer",
    "musician",
    "composer",
    "songwriter",
    "lyricist",
    "painter",
    "sculptor",
    "artist",
    "architect",
    "director",
    "filmmaker",
    "screenwriter",
    "inventor",
    "engineer",
    "entrepreneur",
    "businessman",
    "businesswoman",
    "industrialist",
    "philanthropist",
    "explorer",
    "aviator",
    "athlete",
    "naturalist",
    "translator",
    "aphorist",
    "humorist",
    "satirist",
    "cartoonist",
    "photographer",
    "monarch",
    "ruler",
    "leader",
    "sage",
    "person",
    "human",
];

/// Words that make a description something other than a person (a name, a place, a work, a group).
const NOT_A_PERSON: &[&str] = &[
    "name",
    "surname",
    "cognomen",
    "disambiguation",
    "city",
    "town",
    "village",
    "county",
    "commune",
    "municipality",
    "river",
    "lake",
    "mountain",
    "island",
    "asteroid",
    "crater",
    "genus",
    "species",
    "people",
    "tribe",
    "family",
    "film",
    "album",
    "song",
    "single",
    "novel",
    "book",
    "play",
    "poem",
    "painting",
    "magazine",
    "journal",
    "newspaper",
    "company",
    "band",
    "ship",
    "episode",
    "series",
    "game",
    "station",
    "street",
];

/// Whether a Wikidata description reads like a person's: life dates ("1878–1965", "born 1946", "c. 4 BCE–65 CE") or
/// an occupation, and nothing that marks a name, place, work or group.
fn describes_a_person(description: &str) -> bool {
    let words = match_tokens(description);
    if words.iter().any(|w| NOT_A_PERSON.contains(&w.as_str())) {
        return false;
    }
    let years = words
        .iter()
        .filter(|w| (1..=4).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_digit()))
        .count();
    let dated = (years >= 2 && description.contains(['\u{2013}', '\u{2014}', '-']))
        || (years >= 1 && words.iter().any(|w| w == "born" || w == "died"));
    dated || words.iter().any(|w| OCCUPATIONS.contains(&w.as_str()))
}

/// Straight quotes, collapsed whitespace, surrounding quotation marks and a trailing attribution removed.
pub(crate) fn normalize_quote(raw: &str) -> String {
    let straight: String = raw
        .chars()
        .map(|c| match c {
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{00AB}' | '\u{00BB}'
            | '\u{2033}' => '"',
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' => '\'',
            c => c,
        })
        .collect();
    let mut s = straight.split_whitespace().collect::<Vec<_>>().join(" ");
    // A trailing attribution: `... reality." — Seneca`, `... - Seneca, Letters`, `~ Seneca`.
    for sep in [
        " \u{2014} ",
        " \u{2013} ",
        " \u{2015} ",
        " -- ",
        " - ",
        " ~ ",
        "\u{2014}",
        "\u{2015}",
    ] {
        if let Some(pos) = s.rfind(sep) {
            let (body, tail) = (&s[..pos], &s[pos + sep.len()..]);
            let tail_words = tail.split_whitespace().count();
            let body_words = body.split_whitespace().count();
            if (1..=8).contains(&tail_words)
                && body_words >= 3
                && !tail.contains(['.', '!', '?', '"'])
                && tail.chars().next().is_some_and(char::is_uppercase)
            {
                s = body.trim_end().to_owned();
                break;
            }
        }
    }
    let trimmed = s.trim_matches(|c: char| c == '"' || c.is_whitespace());
    let trimmed = match (trimmed.strip_prefix('\''), trimmed.strip_suffix('\'')) {
        (Some(_), Some(_)) if trimmed.len() >= 2 => &trimmed[1..trimmed.len() - 1],
        _ => trimmed,
    };
    trimmed.trim().to_owned()
}

/// A name as given, without surrounding punctuation and with collapsed whitespace.
fn normalize_name(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != ')')
        .to_owned()
}

fn is_content(word_lower: &str, stops: &[&str]) -> bool {
    word_lower.chars().any(char::is_alphanumeric) && !stops.contains(&word_lower)
}

/// The most distinctive window of 6 to 10 words that starts and ends on a content word (the most content characters,
/// then the longest, then the earliest); the whole quote when it is shorter, the first 10 words when no window
/// qualifies.
pub(crate) fn distinctive_phrase(quote: &str, lang: &str) -> String {
    let words = cb_text::tokens::words(quote);
    let lowered: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let stops = cb_text::tokens::stopwords(lang);
    let content: Vec<bool> = lowered.iter().map(|w| is_content(w, stops)).collect();
    let n = words.len();
    let mut best: Option<(usize, usize, usize)> = None; // (score, len, start)
    for start in 0..n {
        if !content[start] {
            continue;
        }
        for len in PHRASE_MIN_WORDS..=PHRASE_MAX_WORDS {
            let end = start + len;
            if end > n {
                break;
            }
            if !content[end - 1] {
                continue;
            }
            let score: usize = (start..end)
                .filter(|&i| content[i])
                .map(|i| lowered[i].chars().count())
                .sum();
            let better = best.is_none_or(|(bs, bl, _)| score > bs || (score == bs && len > bl));
            if better {
                best = Some((score, len, start));
            }
        }
    }
    let range = match best {
        Some((_, len, start)) => start..start + len,
        None => 0..n.min(PHRASE_MAX_WORDS),
    };
    words[range].join(" ")
}

/// The six longest distinct content words, in their order in the quote.
pub(crate) fn fallback_keywords(quote: &str, lang: &str) -> Option<String> {
    let stops = cb_text::tokens::stopwords(lang);
    let mut words: Vec<(usize, String)> = Vec::new();
    for (i, w) in cb_text::tokens::words(quote).into_iter().enumerate() {
        let lower = w.to_lowercase();
        if is_content(&lower, stops) && !words.iter().any(|(_, x)| *x == lower) {
            words.push((i, lower));
        }
    }
    let mut by_len = words.clone();
    by_len.sort_by(|a, b| {
        b.1.chars()
            .count()
            .cmp(&a.1.chars().count())
            .then(a.0.cmp(&b.0))
    });
    by_len.truncate(FALLBACK_WORDS);
    by_len.sort_by_key(|(i, _)| *i);
    let text = by_len
        .into_iter()
        .map(|(_, w)| w)
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

/// A page title without a disambiguation suffix ("Apology (Plato)" -> "Apology").
fn page_name(title: &str) -> &str {
    match title
        .trim()
        .strip_suffix(')')
        .and_then(|t| t.rfind(" (").map(|i| &title.trim()[..i]))
    {
        Some(base) => base.trim(),
        None => title.trim(),
    }
}

/// Name tokens: folded, lowercase, without articles.
fn name_tokens(name: &str) -> Vec<String> {
    match_tokens(name)
        .into_iter()
        .filter(|t| {
            !matches!(
                t.as_str(),
                "the" | "of" | "von" | "van" | "de" | "der" | "la" | "le"
            )
        })
        .collect()
}

fn token_matches(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    // An initial ("J." for "John").
    if a.chars().count() == 1 || b.chars().count() == 1 {
        return a.chars().next() == b.chars().next();
    }
    a.chars().count() >= 4
        && b.chars().count() >= 4
        && strsim::jaro_winkler(a, b) >= NAME_TOKEN_SIMILARITY
}

/// Every token of `small` matches a distinct token of `big`.
fn tokens_within(small: &[String], big: &[String]) -> bool {
    let mut used = vec![false; big.len()];
    small.iter().all(|s| {
        // Whole names first, initials last.
        let pick = big
            .iter()
            .enumerate()
            .filter(|(i, _)| !used[*i])
            .find(|(_, b)| *b == s)
            .or_else(|| {
                big.iter()
                    .enumerate()
                    .filter(|(i, _)| !used[*i])
                    .find(|(_, b)| token_matches(s, b))
            })
            .map(|(i, _)| i);
        match pick {
            Some(i) => {
                used[i] = true;
                true
            }
            None => false,
        }
    })
}

/// Whether two names denote the same person as far as the names go: one's tokens all appear in the other ("Seneca"
/// and "Seneca the Younger", "M. Aurelius" and "Marcus Aurelius").
pub(crate) fn names_match(a: &str, b: &str) -> bool {
    let (ta, tb) = (name_tokens(a), name_tokens(b));
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    // Initials alone never establish a match.
    let substantial = |t: &[String]| t.iter().any(|x| x.chars().count() > 1);
    substantial(&ta) && substantial(&tb) && (tokens_within(&ta, &tb) || tokens_within(&tb, &ta))
}

/// Whether a reference line names `name` (all of its tokens, in a window of the line).
fn name_mentioned(name: &str, line: &str) -> bool {
    let tn = name_tokens(name);
    if tn.is_empty() || !tn.iter().any(|x| x.chars().count() > 1) {
        return false;
    }
    let tl = name_tokens(line);
    tokens_within(&tn, &tl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_are_normalized() {
        assert_eq!(
            normalize_quote(
                "  \u{201C}We suffer more often in   imagination than in reality.\u{201D} \u{2014} Seneca "
            ),
            "We suffer more often in imagination than in reality."
        );
        assert_eq!(
            normalize_quote("\"If you wish to be loved, love.\" - Seneca, Letters"),
            "If you wish to be loved, love."
        );
        assert_eq!(
            normalize_quote("\u{2018}Tis but a scratch\u{2019}"),
            "Tis but a scratch"
        );
        // A dash inside the quote is not an attribution.
        assert_eq!(
            normalize_quote("Know thyself - and the rest will follow."),
            "Know thyself - and the rest will follow."
        );
        assert_eq!(normalize_quote("Don\u{2019}t panic."), "Don't panic.");
    }

    #[test]
    fn the_phrase_is_the_most_distinctive_window() {
        assert_eq!(
            distinctive_phrase("We suffer more often in imagination than in reality.", "en"),
            "suffer more often in imagination than in reality"
        );
        // Short quotes are sent whole (without punctuation).
        assert_eq!(
            distinctive_phrase("If you wish to be loved, love.", "en"),
            "If you wish to be loved love"
        );
        let long = "It is not that we have a short time to live, but that we waste a lot of it.";
        let p = distinctive_phrase(long, "en");
        let n = p.split_whitespace().count();
        assert!((6..=10).contains(&n), "{p}");
        assert_eq!(
            fallback_keywords("We suffer more often in imagination than in reality.", "en")
                .as_deref(),
            Some("suffer often imagination reality")
        );
        assert_eq!(fallback_keywords("the and of", "en"), None);
    }

    #[test]
    fn names() {
        assert!(names_match("Seneca", "Seneca the Younger"));
        assert!(names_match("Seneca the Younger", "Seneca"));
        assert!(names_match(
            "Lucius Annaeus Seneca",
            "Lucius Annaeus Seneca"
        ));
        assert!(names_match("M. Aurelius", "Marcus Aurelius"));
        assert!(names_match("Sénèque", "Seneque"));
        assert!(!names_match("Marcus Aurelius", "Seneca the Younger"));
        assert!(!names_match("Seneca the Elder", "Seneca the Younger"));
        assert!(!names_match("M.", "Marcus Aurelius"));
        assert!(!names_match("", "Seneca"));
        assert!(name_mentioned(
            "Seneca",
            "Seneca, Epistulae morales ad Lucilium 9.6"
        ));
        assert!(!name_mentioned("Seneca", "Hecato, as quoted by others"));
        assert_eq!(page_name("Apology (Plato)"), "Apology");
        assert_eq!(page_name("Seneca the Younger"), "Seneca the Younger");
    }

    fn ev(
        is_person: bool,
        section: Section,
        credited: Option<&str>,
        line: Option<&str>,
    ) -> Evidence {
        Evidence {
            exists: true,
            title: "Seneca the Younger".into(),
            url: "https://en.wikiquote.org/wiki/Seneca_the_Younger".into(),
            is_person,
            subject: is_person.then(|| "Seneca the Younger".into()),
            lead_name: is_person.then(|| "Lucius Annaeus Seneca".into()),
            credited: credited.map(Into::into),
            qid: Some("Q2054".into()),
            found: Some(Found {
                section,
                similarity: 1.0,
                citation_line: line.map(Into::into),
                headings: vec!["Letters".into()],
                work: Some("Epistulae".into()),
                anchor: Some("Letters".into()),
            }),
        }
    }

    #[test]
    fn verdicts() {
        use AttributionStatus as S;
        let v = |e: &Evidence, c: Option<&str>| {
            judge(e, c).map(|c| (c.status, c.found_author, c.priority))
        };
        let sourced = ev(true, Section::Sourced, None, None);
        assert_eq!(
            v(&sourced, Some("Seneca")),
            Some((S::Verified, Some("Seneca the Younger".into()), 6))
        );
        assert_eq!(
            v(&sourced, Some("Lucius Annaeus Seneca")),
            Some((S::Verified, Some("Seneca the Younger".into()), 6))
        );
        assert_eq!(
            v(&sourced, Some("Marcus Aurelius")),
            Some((S::Conflict, Some("Seneca the Younger".into()), 2))
        );
        assert_eq!(
            v(&sourced, None),
            Some((S::Verified, Some("Seneca the Younger".into()), 5))
        );
        let mis = ev(true, Section::Misattributed, None, Some("Hecato"));
        assert_eq!(v(&mis, Some("Seneca")), Some((S::Misattributed, None, 6)));
        assert_eq!(v(&mis, Some("Marcus Aurelius")), None);
        let disputed = ev(true, Section::Disputed, None, None);
        assert_eq!(
            v(&disputed, Some("Seneca")),
            Some((S::Disputed, Some("Seneca the Younger".into()), 6))
        );
        let attributed = ev(true, Section::Attributed, None, None);
        assert_eq!(
            v(&attributed, Some("Seneca")),
            Some((S::AttributedOnly, Some("Seneca the Younger".into()), 6))
        );
        // "Quotes about Seneca" never attributes the quote to Seneca.
        let about = ev(true, Section::About, None, Some("Suetonius"));
        assert_eq!(v(&about, Some("Seneca")), None);
        assert_eq!(v(&about, None), None);
        // Work pages credit their author; theme pages rely on the reference line.
        let work = ev(false, Section::Sourced, Some("Plato"), None);
        assert_eq!(
            v(&work, Some("Plato")),
            Some((S::Verified, Some("Plato".into()), 4))
        );
        assert_eq!(
            v(&work, Some("Socrates")),
            Some((S::Conflict, Some("Plato".into()), 1))
        );
        assert_eq!(
            v(&work, None),
            Some((S::AttributedOnly, Some("Plato".into()), 1))
        );
        let theme = ev(false, Section::Sourced, None, Some("Seneca, De Beneficiis"));
        assert_eq!(
            v(&theme, Some("Seneca")),
            Some((S::AttributedOnly, Some("Seneca".into()), 4))
        );
        assert_eq!(v(&theme, None), None);
        assert_eq!(v(&theme, Some("Cicero")), None);
        // Verified carries the page's own Q-ID for its subject.
        assert_eq!(
            judge(&sourced, Some("Seneca")).unwrap().qid.as_deref(),
            Some("Q2054")
        );
        assert_eq!(
            judge(&sourced, Some("Seneca")).unwrap().evidence_url,
            "https://en.wikiquote.org/wiki/Seneca_the_Younger#Letters"
        );
    }

    #[test]
    fn person_descriptions() {
        assert!(describes_a_person(
            "Roman Stoic philosopher, statesman and dramatist (c. 4 BCE\u{2013}65 CE)"
        ));
        assert!(describes_a_person("American writer"));
        assert!(describes_a_person("(1878\u{2013}1965)"));
        assert!(describes_a_person("born 1946"));
        assert!(!describes_a_person("male given name"));
        assert!(!describes_a_person("ancient Roman cognomen"));
        assert!(!describes_a_person("indigenous people of North America"));
        assert!(!describes_a_person(
            "city in Oconee County, South Carolina, United States"
        ));
        assert!(!describes_a_person("1599 play by William Shakespeare"));
        assert!(!describes_a_person("album by American singer Ann Example"));
        assert!(!describes_a_person(""));
    }

    #[test]
    fn evidence_round_trips_through_json() {
        let e = ev(true, Section::About, Some("x"), Some("y"));
        let json = serde_json::to_string(&e).unwrap();
        assert!(json.contains("\"about\""));
        assert_eq!(serde_json::from_str::<Evidence>(&json).unwrap(), e);
    }
}
