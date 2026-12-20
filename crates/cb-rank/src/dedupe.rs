//! Dedupe keys and the merge of hits from every source into candidates (DESIGN §8.7 "Dedupe").

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use cb_types::{Resource, ResourceKind, SourceHit, SourceId};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// One merged resource and every (source, query) list it appeared in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The merged resource. Field precedence: OpenAlex for citations, OA URL and abstract; Crossref for canonical
    /// bibliographic data; the encyclopedia for its own entries.
    pub resource: Resource,
    /// `(source, query, 1-based rank)` for every list the resource appeared in; feeds [`rrf`](crate::rrf).
    pub ranks: Vec<(SourceId, String, u32)>,
}

/// Minimum Jaro-Winkler similarity of two title keys for the fuzzy pass (§8.7).
const FUZZY_TITLE_MIN: f64 = 0.93;

/// Leading articles removed by [`title_key`] (ASCII-folded; English, French, German, Spanish, Italian, Dutch and
/// Portuguese). "de" and "i" are left out on purpose: Latin titles ("De Anima") and English ones ("I, Robot") keep
/// their first word.
pub(crate) const ARTICLES: &[&str] = &[
    "the", "a", "an", "le", "la", "les", "l", "un", "une", "der", "die", "das", "ein", "eine",
    "el", "los", "las", "il", "lo", "gli", "uno", "una", "het", "een", "o", "os", "um", "uma",
];

/// Name suffixes and editorial markers that are never a surname when they end a name ("King, Jr.", "Burka PhD",
/// "Smith (ed.)").
pub(crate) const NAME_SUFFIXES: &[&str] = &[
    "jr", "sr", "ii", "iii", "iv", "phd", "md", "dphil", "esq", "ed", "eds", "trans", "tr",
];

/// Title keys shared by many unrelated works (front and back matter, editorials, replies). Two such records with
/// different DOIs are never fuzzily merged, and a generic head before a colon ("Introduction: The Problem of Evil")
/// is not cut off, because it does not name the work.
const GENERIC_TITLES: &[&str] = &[
    "abstract",
    "abstracts",
    "acknowledgements",
    "acknowledgments",
    "afterword",
    "appendix",
    "back matter",
    "bibliography",
    "book review",
    "book reviews",
    "comment",
    "commentary",
    "conclusion",
    "conclusions",
    "contents",
    "correction",
    "corrigendum",
    "discussion",
    "editorial",
    "editors introduction",
    "epilogue",
    "erratum",
    "foreword",
    "front matter",
    "index",
    "introduction",
    "letter",
    "letters",
    "notes",
    "notes on contributors",
    "preface",
    "prologue",
    "references",
    "reply",
    "reply to critics",
    "response",
    "review",
    "reviews",
];

/// Spelled-out numbers treated like digits when comparing the numbers of two titles ("Volume Two" = "Volume 2").
const NUMBER_WORDS: [&str; 12] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve",
];

/// At most this many words before a colon are checked against the author names ("Marcus Aurelius: Meditations").
const MAX_AUTHOR_HEAD_WORDS: usize = 4;

/// Normalizes a DOI: lowercase, without a `https://doi.org/` (or `http://dx.doi.org/`, `doi:`) prefix. `None` if the
/// string is not a DOI (no `10.` prefix and suffix).
///
/// Also accepted: `urn:doi:` and `info:doi/` prefixes, `doi` followed by spaces, and percent-encoded `doi.org` URLs
/// (`https://doi.org/10.1234%2Fabc`). A URL on any other host is not a DOI.
#[must_use]
pub fn normalize_doi(s: &str) -> Option<String> {
    let lower = s.trim().to_lowercase();
    let mut rest = lower.as_str();
    let mut from_url = false;
    let had_scheme = if let Some(r) = rest
        .strip_prefix("https://")
        .or_else(|| rest.strip_prefix("http://"))
    {
        rest = r;
        true
    } else {
        false
    };
    if let Some(r) = ["doi.org/", "dx.doi.org/", "www.doi.org/"]
        .iter()
        .find_map(|host| rest.strip_prefix(host))
    {
        rest = r;
        from_url = true;
    } else if had_scheme {
        return None;
    } else if let Some(r) = ["urn:doi:", "info:doi/", "doi:"]
        .iter()
        .find_map(|p| rest.strip_prefix(p))
    {
        rest = r.trim_start();
    } else if let Some(r) = rest.strip_prefix("doi")
        && r.starts_with(char::is_whitespace)
    {
        rest = r.trim_start();
    }
    let doi = if from_url {
        percent_decode(rest)
    } else {
        rest.to_owned()
    };
    let doi = doi.trim();
    is_doi(doi).then(|| doi.to_owned())
}

/// `10.<registrant digits, optionally dotted>/<non-empty suffix>`, without whitespace.
fn is_doi(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("10.") else {
        return false;
    };
    let Some((registrant, suffix)) = rest.split_once('/') else {
        return false;
    };
    let registrant_ok = !registrant.is_empty()
        && registrant
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    registrant_ok && !suffix.is_empty() && !s.chars().any(char::is_whitespace)
}

/// Casefolded, NFKD-folded to ASCII, punctuation and a leading article removed, cut at the subtitle colon.
///
/// Letters of scripts without an ASCII form (Greek, Cyrillic, CJK) are kept (lowercased, without diacritics) so
/// such titles do not all collapse to an empty key. Apostrophes are removed ("Plato's" -> "platos"), `&` is spelled
/// "and", every other punctuation character separates words. The colon cut is skipped when nothing would be left
/// before it, and the article is kept when it is the only word.
#[must_use]
pub fn title_key(title: &str) -> String {
    key_of_folded(&fold(title), true)
}

/// [`title_key`] of already [`fold`]ed text; `cut` cuts at the first colon.
fn key_of_folded(folded: &str, cut: bool) -> String {
    let head = if cut {
        folded.split_once(':').map_or(folded, |(h, _)| h)
    } else {
        folded
    };
    let src = if head.chars().any(char::is_alphanumeric) {
        head
    } else {
        folded
    };
    let mut words: Vec<&str> = src
        .split(|c: char| c.is_whitespace() || c == ':')
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() > 1 && ARTICLES.contains(&words[0]) {
        words.remove(0);
    }
    words.join(" ")
}

/// The title part of a `t:` dedupe key: [`title_key`], with two exceptions for a title that has a head before its
/// first colon:
/// - a head made only of words of one author's name ("Kant: Critique of Pure Reason" by Immanuel Kant, "Marcus
///   Aurelius: Meditations") is dropped and the key is taken from the rest, so it names the work, not the author;
/// - a generic head ("Introduction: The Problem of Evil") is not cut off.
///
/// With `cut` false the subtitle is kept (the author-name head is still dropped): the full work title, compared when
/// two records carry different DOIs.
fn work_title_key(title: &str, authors: &[String], cut: bool) -> String {
    let folded = fold(title);
    if let Some((head, rest)) = folded.split_once(':')
        && rest.chars().any(char::is_alphanumeric)
    {
        let head_words: Vec<&str> = head.split_whitespace().collect();
        if !head_words.is_empty()
            && head_words.len() <= MAX_AUTHOR_HEAD_WORDS
            && head_names_an_author(&head_words, authors)
        {
            return key_of_folded(rest, cut);
        }
        if GENERIC_TITLES.contains(&key_of_folded(head, false).as_str()) {
            return key_of_folded(&folded, false);
        }
    }
    key_of_folded(&folded, cut)
}

/// Every word of `head` is a word of one author's (folded) name.
fn head_names_an_author(head: &[&str], authors: &[String]) -> bool {
    authors.iter().any(|a| {
        let name = fold(a);
        let name_words: HashSet<&str> = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        head.iter().all(|w| name_words.contains(w))
    })
}

/// The numbers a title mentions (digits, Roman numerals up to 39 and the number words one to twelve), normalized to
/// digits and sorted: "Collected Works, Volume II" and "Collected Works, Volume 2" both give `["2"]`. The whole title
/// counts, subtitle included, so volumes are told apart even when the key is cut at the colon.
fn title_numbers(title: &str) -> Vec<String> {
    let mut out: Vec<String> = fold(title)
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|w| {
            if !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()) {
                let trimmed = w.trim_start_matches('0');
                return Some(if trimmed.is_empty() { "0" } else { trimmed }.to_owned());
            }
            let n = NUMBER_WORDS
                .iter()
                .position(|n| *n == w)
                .map(|i| i + 1)
                .or_else(|| roman(w))?;
            Some(n.to_string())
        })
        .collect();
    out.sort_unstable();
    out
}

/// The value of a lowercase Roman numeral from 1 to 39 (`i`, `iv`, `xxxix`), in canonical form only.
fn roman(w: &str) -> Option<usize> {
    // "xxxviii" (38) is the longest.
    if w.is_empty() || w.len() > 7 || !w.bytes().all(|b| matches!(b, b'i' | b'v' | b'x')) {
        return None;
    }
    (1..40).find(|&n| to_roman(n) == w)
}

fn to_roman(mut n: usize) -> String {
    let mut out = String::new();
    for (value, symbol) in [(10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while n >= value {
            out.push_str(symbol);
            n -= value;
        }
    }
    out
}

/// `doi:{normalized doi}` | `enc:{source}:{slug}` for encyclopedia entries | `t:{title key}|{first-author
/// surname}|{year}`. SEP "Stoicism" and IEP "Stoicism" get different keys on purpose.
///
/// - The DOI comes from `doi`, else from a `doi.org` `url`.
/// - Encyclopedia entries are those of kind `Encyclopedia`, those whose first hit is SEP, IEP or Wikipedia, and those
///   whose URL is on an encyclopedia's host (`plato.stanford.edu`, `iep.utm.edu`, `*.wikipedia.org`), so an index
///   record of an SEP entry merges with the SEP hit. `source` is the first hit's source when that is SEP, IEP or
///   Wikipedia, else the encyclopedia of the URL host, else the first hit's source (the URL host without hits);
///   `slug` is taken from the URL, lowercased: the whole title after `/wiki/` for Wikipedia (titles may contain `/`;
///   the language is kept: `en:stoicism`), the segment after `/entries/` for SEP, else the last path segment. Without
///   a usable URL it is the first hit's native ID, else the title key.
/// - The title key is [`title_key`], except for titles whose head before the colon is the author's name ("Kant:
///   Critique of Pure Reason" by Immanuel Kant is keyed `critique of pure reason`, so two Cambridge editions of
///   different works do not collide) or a generic word such as "Introduction" (not cut off).
/// - When the title mentions numbers that the title key lost (cut off with the subtitle: "Capital: Volume I"), they
///   are appended as `|n:{numbers}` (`t:capital|marx|1992|n:1`), so volumes without a DOI keep apart here as they do
///   in the fuzzy pass of [`dedupe`].
/// - A resource whose title key is empty cannot be keyed by title: it gets `u:{url}` (or `id:{resource id}`), so
///   untitled hits never merge with each other.
#[must_use]
pub fn dedupe_key(r: &Resource) -> String {
    if let Some(doi) = resource_doi(r) {
        return format!("doi:{doi}");
    }
    if is_encyclopedia(r) {
        return format!("enc:{}:{}", enc_source(r), enc_slug(r));
    }
    let tk = work_title_key(&r.title, &r.authors, true);
    if tk.is_empty() {
        let url = r.url.trim();
        return if url.is_empty() {
            format!("id:{}", r.id)
        } else {
            format!("u:{}", url.to_lowercase())
        };
    }
    let year = r.year.map(|y| y.to_string()).unwrap_or_default();
    let surname = first_author_surname(&r.authors);
    let numbers = title_numbers(&r.title);
    if numbers == title_numbers(&tk) {
        format!("t:{tk}|{surname}|{year}")
    } else {
        format!("t:{tk}|{surname}|{year}|n:{}", numbers.join(","))
    }
}

/// The normalized DOI of a resource: its `doi`, else a `doi.org` `url`.
fn resource_doi(r: &Resource) -> Option<String> {
    r.doi
        .as_deref()
        .and_then(normalize_doi)
        .or_else(|| normalize_doi(&r.url))
}

/// Merges hits by exact [`dedupe_key`], then by Jaro-Winkler >= 0.93 on the title key with the same first-author
/// surname and year within +-1 (collapses edition duplicates and OpenAlex/Crossref/S2/CORE overlaps). Encyclopedia
/// entries are never fuzzily merged. Order: first appearance.
///
/// The fuzzy pass is complete-linkage and does not depend on the input (= source arrival) order:
/// - The exact groups are visited in the order of their keys (DOI groups first); each joins the first earlier
///   surviving group it is compatible with, so the same set of hits always gives the same candidates.
/// - Joining needs one pair of members that matches: a non-empty surname and title key on both sides, the same
///   surname, either both years (within one of each other) or neither, and Jaro-Winkler >= 0.93.
/// - And every pair of members of the two groups must be compatible, so no chain of pairwise matches can bridge a
///   guard: known years at most one apart, known surnames equal, non-empty title keys within the Jaro-Winkler
///   threshold, the same numbers in the titles ("Collected Works, Volume 2" and "Volume 3" never merge; digits, Roman
///   numerals and number words compared alike), and two records with different DOIs only when neither title is
///   generic (such as "Introduction") and their full titles, subtitles included, are within the threshold.
///
/// A merged candidate keeps the ID of its first appearance and the union of every member's hits (in order of first
/// appearance); `ranks` holds each (source, query) list once, at its best rank. Fields are merged by source
/// precedence (§8.7); members of equal precedence are tried in the order of their exact keys, so the merged fields do
/// not depend on arrival order either. The merged DOI is normalized ([`normalize_doi`]; a DOI that does not parse is
/// kept as given only when no member has a valid one).
#[must_use]
pub fn dedupe(hits: Vec<Resource>) -> Vec<Candidate> {
    let mut groups: Vec<Group> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    for (index, r) in hits.into_iter().enumerate() {
        let key = dedupe_key(&r);
        match by_key.entry(key) {
            Entry::Occupied(e) => {
                let g = *e.get();
                let member = Member::new(r, index, e.key().clone());
                groups[g].push(member);
            }
            Entry::Vacant(e) => {
                let member = Member::new(r, index, e.key().clone());
                e.insert(groups.len());
                groups.push(Group::new(member));
            }
        }
    }

    // Fuzzy pass, in key order (keys are unique per group, so the order is total and independent of the input order).
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by(|&a, &b| groups[a].key().cmp(groups[b].key()));
    let mut roots: Vec<usize> = Vec::with_capacity(groups.len());
    for i in order {
        let target = if groups[i].encyclopedia {
            None
        } else {
            roots
                .iter()
                .copied()
                .find(|&j| !groups[j].encyclopedia && groups[j].can_absorb(&groups[i]))
        };
        match target {
            Some(j) => {
                let absorbed = std::mem::take(&mut groups[i].members);
                groups[j].members.extend(absorbed);
            }
            None => roots.push(i),
        }
    }

    let mut out: Vec<(usize, Candidate)> = roots
        .into_iter()
        .filter_map(|j| {
            let mut members = std::mem::take(&mut groups[j].members);
            members.sort_by_key(|m| m.index);
            let first = members.first()?.index;
            let resource = merge(members)?;
            let ranks = list_ranks(&resource.hits);
            Some((first, Candidate { resource, ranks }))
        })
        .collect();
    out.sort_by_key(|(first, _)| *first);
    out.into_iter().map(|(_, c)| c).collect()
}

/// One resource of a dedupe group with its fuzzy-match signature.
struct Member {
    resource: Resource,
    /// Position in the input (arrival order).
    index: usize,
    /// The exact [`dedupe_key`].
    key: String,
    /// The work title key, cut at the subtitle colon.
    title_key: String,
    /// The work title key with its subtitle.
    full_title_key: String,
    numbers: Vec<String>,
    surname: String,
    doi: Option<String>,
    encyclopedia: bool,
}

impl Member {
    fn new(resource: Resource, index: usize, key: String) -> Self {
        Self {
            index,
            key,
            title_key: work_title_key(&resource.title, &resource.authors, true),
            full_title_key: work_title_key(&resource.title, &resource.authors, false),
            numbers: title_numbers(&resource.title),
            surname: first_author_surname(&resource.authors),
            doi: resource_doi(&resource),
            encyclopedia: is_encyclopedia(&resource),
            resource,
        }
    }

    /// Positive evidence that two members are one work (one such pair lets two groups merge).
    fn fuzzy_matches(&self, other: &Member) -> bool {
        !self.surname.is_empty()
            && self.surname == other.surname
            && years_close(self.resource.year, other.resource.year)
            && !self.title_key.is_empty()
            && !other.title_key.is_empty()
            && similar_titles(&self.title_key, &other.title_key)
    }

    /// Nothing tells the two members apart (every pair of two merging groups must pass).
    fn compatible(&self, other: &Member) -> bool {
        let years_apart = matches!(
            (self.resource.year, other.resource.year),
            (Some(a), Some(b)) if (i64::from(a) - i64::from(b)).abs() > 1
        );
        let other_author =
            !self.surname.is_empty() && !other.surname.is_empty() && self.surname != other.surname;
        let other_title = !self.title_key.is_empty()
            && !other.title_key.is_empty()
            && !similar_titles(&self.title_key, &other.title_key);
        let other_doi_work = self.distinct_doi(other)
            && (self.is_generic()
                || other.is_generic()
                || !similar_titles(&self.full_title_key, &other.full_title_key));
        self.numbers == other.numbers
            && !years_apart
            && !other_author
            && !other_title
            && !other_doi_work
    }

    /// Both members have a DOI and the DOIs differ.
    fn distinct_doi(&self, other: &Member) -> bool {
        matches!((&self.doi, &other.doi), (Some(a), Some(b)) if a != b)
    }

    fn is_generic(&self) -> bool {
        GENERIC_TITLES.contains(&self.title_key.as_str())
    }
}

fn similar_titles(a: &str, b: &str) -> bool {
    strsim::jaro_winkler(a, b) >= FUZZY_TITLE_MIN
}

/// Resources with the same exact dedupe key (and, after the fuzzy pass, the groups they absorbed).
struct Group {
    members: Vec<Member>,
    /// Any member is an encyclopedia entry: the group never takes part in the fuzzy pass.
    encyclopedia: bool,
}

impl Group {
    fn new(member: Member) -> Self {
        Self {
            encyclopedia: member.encyclopedia,
            members: vec![member],
        }
    }

    /// The exact key of the group (that of its founding member; read before the fuzzy pass moves members).
    fn key(&self) -> &str {
        self.members.first().map_or("", |m| m.key.as_str())
    }

    fn push(&mut self, member: Member) {
        self.encyclopedia |= member.encyclopedia;
        self.members.push(member);
    }

    /// Complete linkage: every cross pair is compatible and at least one pair matches.
    fn can_absorb(&self, other: &Group) -> bool {
        let pairs = || {
            self.members
                .iter()
                .flat_map(|a| other.members.iter().map(move |b| (a, b)))
        };
        pairs().all(|(a, b)| a.compatible(b)) && pairs().any(|(a, b)| a.fuzzy_matches(b))
    }
}

fn years_close(a: Option<i32>, b: Option<i32>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (i64::from(a) - i64::from(b)).abs() <= 1,
        (None, None) => true,
        _ => false,
    }
}

/// The source of a resource's first hit (the source that produced it).
pub(crate) fn primary_source(r: &Resource) -> Option<SourceId> {
    r.hits.first().map(|h| h.source)
}

fn is_encyclopedia_source(s: SourceId) -> bool {
    matches!(s, SourceId::Sep | SourceId::Iep | SourceId::Wikipedia)
}

/// The encyclopedia whose host serves `url` (SEP, IEP or a Wikipedia).
fn encyclopedia_of_url(url: &str) -> Option<SourceId> {
    let host = url_host(url)?;
    let host = host.strip_prefix("www.").unwrap_or(&host);
    match host {
        "plato.stanford.edu" => Some(SourceId::Sep),
        "iep.utm.edu" => Some(SourceId::Iep),
        h if h == "wikipedia.org" || h.ends_with(".wikipedia.org") => Some(SourceId::Wikipedia),
        _ => None,
    }
}

fn is_encyclopedia(r: &Resource) -> bool {
    r.kind == ResourceKind::Encyclopedia
        || primary_source(r).is_some_and(is_encyclopedia_source)
        || encyclopedia_of_url(&r.url).is_some()
}

/// The database string of a source (the same text serde writes).
pub(crate) fn source_str(s: SourceId) -> &'static str {
    match s {
        SourceId::OpenAlex => "open_alex",
        SourceId::OpenAlexSemantic => "open_alex_semantic",
        SourceId::Wikipedia => "wikipedia",
        SourceId::Sep => "sep",
        SourceId::Iep => "iep",
        SourceId::Wikiquote => "wikiquote",
        SourceId::Wikidata => "wikidata",
        SourceId::OpenLibrary => "open_library",
        SourceId::Gutenberg => "gutenberg",
        SourceId::Crossref => "crossref",
        SourceId::SemanticScholar => "semantic_scholar",
        SourceId::Core => "core",
        SourceId::Doaj => "doaj",
        SourceId::Arxiv => "arxiv",
        SourceId::EuropePmc => "europe_pmc",
    }
}

/// The encyclopedia an entry belongs to: the first hit's source when it is an encyclopedia (so entries of two
/// encyclopedias never share a key), else the encyclopedia of the URL host (an index record of an SEP entry), else the
/// first hit's source, else the URL host.
fn enc_source(r: &Resource) -> String {
    let primary = primary_source(r);
    if let Some(s) = primary.filter(|&s| is_encyclopedia_source(s)) {
        return source_str(s).to_owned();
    }
    if let Some(s) = encyclopedia_of_url(&r.url).or(primary) {
        return source_str(s).to_owned();
    }
    match url_host(&r.url) {
        Some(h) if !h.is_empty() => h,
        _ => "unknown".to_owned(),
    }
}

fn enc_slug(r: &Resource) -> String {
    if let Some(slug) = url_slug(&r.url) {
        return slug;
    }
    if let Some(h) = r.hits.first() {
        let native = h.native_id.trim();
        if !native.is_empty() {
            return native.to_lowercase();
        }
    }
    let tk = title_key(&r.title);
    if tk.is_empty() { r.id.to_string() } else { tk }
}

/// Lowercase host of an absolute URL.
fn url_host(url: &str) -> Option<String> {
    let (_, rest) = url.trim().split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    Some(host.to_ascii_lowercase())
}

/// The entry slug of an absolute URL, percent-decoded and lowercased, spaces as `_`; `None` for URLs with a query
/// string (`index.php?curid=..`) or without a path.
///
/// - Wikipedia (`/wiki/{title}`): the whole title, which may contain `/` ("Either/Or", "AC/DC"), prefixed with the
///   language (`en:stoicism`) because the same title names different pages in different wikis.
/// - A path with an `entries` segment (SEP, also its archives: `/archives/fall2023/entries/weakness-will/`): the
///   segment after it.
/// - Otherwise the last non-empty segment that is not an `index.*` file (IEP: `/stoicism/`).
fn url_slug(url: &str) -> Option<String> {
    let (_, rest) = url.trim().split_once("://")?;
    let rest = rest.split('#').next()?;
    if rest.contains('?') {
        return None;
    }
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    let lang = host
        .strip_suffix(".wikipedia.org")
        .and_then(|sub| sub.split('.').next())
        .filter(|l| !l.is_empty() && *l != "www" && *l != "m");
    let wikipedia = host == "wikipedia.org" || host.ends_with(".wikipedia.org");
    let segments: Vec<&str> = path.split('/').collect();
    let seg = if wikipedia && let Some(title) = path.strip_prefix("wiki/") {
        title
    } else if let Some(pos) = segments.iter().position(|s| *s == "entries")
        && let Some(entry) = segments.get(pos + 1).filter(|s| !s.is_empty())
    {
        entry
    } else {
        segments
            .iter()
            .rfind(|p| !p.is_empty() && !p.to_ascii_lowercase().starts_with("index."))?
    };
    let slug = percent_decode(seg).trim().to_lowercase().replace(' ', "_");
    if slug.is_empty() {
        return None;
    }
    Some(match lang {
        Some(lang) => format!("{lang}:{slug}"),
        None => slug,
    })
}

/// Decodes `%XX` escapes (invalid escapes are kept as they are; invalid UTF-8 is replaced).
fn percent_decode(s: &str) -> String {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && let (Some(h), Some(l)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(h * 16 + l);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The folded surname of the first author that has one.
pub(crate) fn first_author_surname(authors: &[String]) -> String {
    authors.iter().find_map(|a| surname(a)).unwrap_or_default()
}

/// The folded surname of one author name: the part before the first comma ("Baltzly, Dirk", "King, Jr." forms), else
/// the whole name, then its last word. Trailing suffixes ("Jr.", "PhD", "(ed.)") are ignored, and so are trailing
/// initials after a mixed-case name ("Steel P", "Mill JS", the Medline form), so "Steel P" and "Piers Steel" agree.
fn surname(author: &str) -> Option<String> {
    let before_comma = author.split(',').next().unwrap_or_default();
    [before_comma, author].into_iter().find_map(|part| {
        let mut words: Vec<(&str, String)> = part
            .split(|c: char| {
                !(c.is_alphanumeric() || is_combining_mark(c) || c == '\'' || is_apostrophe(c))
            })
            .map(|raw| (raw, fold_term(raw)))
            .filter(|(_, folded)| !folded.is_empty())
            .collect();
        while words.len() > 1 {
            let Some((raw, folded)) = words.last() else {
                break;
            };
            let suffix = NAME_SUFFIXES.contains(&folded.as_str());
            let initials = is_initials(raw)
                && words[..words.len() - 1]
                    .iter()
                    .any(|(r, _)| r.chars().any(char::is_lowercase));
            if !(suffix || initials) {
                break;
            }
            words.pop();
        }
        words.pop().map(|(_, folded)| folded)
    })
}

/// One to three uppercase letters ("P", "JS", "JRR"); letters of uncased scripts never count.
fn is_initials(raw: &str) -> bool {
    (1..=3).contains(&raw.chars().count()) && raw.chars().all(char::is_uppercase)
}

/// Folds text for keys: lowercase, NFKD-folded to ASCII (diacritics dropped, a few letters transliterated),
/// apostrophes removed, `&` spelled " and ", every other ASCII punctuation character but `:` turned into a space.
/// Letters of scripts without an ASCII form are kept, lowercased and without diacritics.
pub(crate) fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            push_ascii(&mut out, c);
            continue;
        }
        if is_apostrophe(c) {
            continue;
        }
        for lc in c.to_lowercase() {
            if lc.is_ascii() {
                push_ascii(&mut out, lc);
            } else if let Some(t) = transliterate(lc) {
                out.push_str(t);
            } else {
                for d in lc.nfkd() {
                    if d.is_ascii() {
                        push_ascii(&mut out, d);
                    } else if is_combining_mark(d) {
                        // Diacritics are dropped.
                    } else if d.is_alphanumeric() {
                        out.extend(d.to_lowercase());
                    } else {
                        out.push(' ');
                    }
                }
            }
        }
    }
    out
}

/// A folded term: [`fold`] with everything that is not alphanumeric removed (for single words).
pub(crate) fn fold_term(w: &str) -> String {
    fold(w).chars().filter(|c| c.is_alphanumeric()).collect()
}

fn push_ascii(out: &mut String, c: char) {
    match c.to_ascii_lowercase() {
        c @ ('a'..='z' | '0'..='9' | ':') => out.push(c),
        '&' => out.push_str(" and "),
        '\'' | '`' => {}
        _ => out.push(' '),
    }
}

fn is_apostrophe(c: char) -> bool {
    matches!(
        c,
        '\u{2019}' | '\u{2018}' | '\u{02BC}' | '\u{02B9}' | '\u{2032}'
    )
}

/// Lowercase letters that NFKD does not reduce to ASCII.
fn transliterate(c: char) -> Option<&'static str> {
    Some(match c {
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'ø' => "o",
        'đ' | 'ð' => "d",
        'þ' => "th",
        'ł' => "l",
        'ı' => "i",
        'ŋ' => "n",
        'ħ' => "h",
        'ĸ' => "k",
        'ſ' => "s",
        'ς' => "σ",
        _ => return None,
    })
}

/// Bibliographic precedence (title, authors, year, venue, DOI, URL, kind): the encyclopedia for its own entries,
/// then Crossref, then OpenAlex, then everything else.
fn biblio_rank(s: Option<SourceId>) -> u8 {
    match s {
        Some(SourceId::Sep | SourceId::Iep | SourceId::Wikipedia) => 0,
        Some(SourceId::Crossref) => 1,
        Some(SourceId::OpenAlex | SourceId::OpenAlexSemantic) => 2,
        Some(_) => 3,
        None => 4,
    }
}

/// Precedence for citations, the OA URL and the abstract (snippet): the encyclopedia for its own entries, then
/// OpenAlex, then Semantic Scholar, then everything else.
fn metric_rank(s: Option<SourceId>) -> u8 {
    match s {
        Some(SourceId::Sep | SourceId::Iep | SourceId::Wikipedia) => 0,
        Some(SourceId::OpenAlex | SourceId::OpenAlexSemantic) => 1,
        Some(SourceId::SemanticScholar) => 2,
        Some(_) => 3,
        None => 4,
    }
}

fn non_empty(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.to_owned())
}

fn non_empty_opt(s: Option<&String>) -> Option<String> {
    s.and_then(|s| non_empty(s))
}

/// The first value `f` finds, trying the members in `order`.
fn pick<T>(members: &[Resource], order: &[usize], f: impl Fn(&Resource) -> Option<T>) -> Option<T> {
    order.iter().find_map(|&i| members.get(i).and_then(&f))
}

/// Merges the members of one group (sorted by arrival) into one resource: field precedence of §8.7, members of equal
/// precedence in the order of their exact keys, then of arrival; a field missing from the preferred member is filled
/// from the next one that has it. The ID is the first member's. `None` for an empty group.
fn merge(members: Vec<Member>) -> Option<Resource> {
    let (keys, members): (Vec<String>, Vec<Resource>) =
        members.into_iter().map(|m| (m.key, m.resource)).unzip();
    let id = members.first()?.id;
    let by = |rank: fn(Option<SourceId>) -> u8| {
        let mut order: Vec<usize> = (0..members.len()).collect();
        // Stable: members with the same rank and key keep their arrival order.
        order.sort_by(|&a, &b| {
            rank(primary_source(&members[a]))
                .cmp(&rank(primary_source(&members[b])))
                .then_with(|| keys[a].cmp(&keys[b]))
        });
        order
    };
    let biblio = by(biblio_rank);
    let metric = by(metric_rank);

    let kind = pick(&members, &biblio, |r| Some(r.kind)).unwrap_or(ResourceKind::Reference);
    let title = pick(&members, &biblio, |r| non_empty(&r.title)).unwrap_or_default();
    let authors = pick(&members, &biblio, |r| {
        (!r.authors.is_empty()).then(|| r.authors.clone())
    })
    .unwrap_or_default();
    let year = pick(&members, &biblio, |r| r.year);
    let venue = pick(&members, &biblio, |r| non_empty_opt(r.venue.as_ref()));
    // The canonical (normalized) DOI, also from a doi.org URL; a DOI that does not parse only when nothing else has one.
    let doi = pick(&members, &biblio, |r| {
        r.doi.as_deref().and_then(normalize_doi)
    })
    .or_else(|| pick(&members, &biblio, |r| normalize_doi(&r.url)))
    .or_else(|| pick(&members, &biblio, |r| non_empty_opt(r.doi.as_ref())));
    let url = pick(&members, &biblio, |r| non_empty(&r.url)).unwrap_or_default();
    let oa_url = pick(&members, &metric, |r| non_empty_opt(r.oa_url.as_ref()));
    let snippet = pick(&members, &metric, |r| non_empty_opt(r.snippet.as_ref()));
    let citations = pick(&members, &metric, |r| r.citations);
    let hits = merge_hits(members.into_iter().flat_map(|r| r.hits).collect());
    Some(Resource {
        id,
        kind,
        title,
        authors,
        year,
        venue,
        doi,
        url,
        oa_url,
        snippet,
        citations,
        hits,
    })
}

/// Hits in first-appearance order, one per (source, native ID, query), at the best rank.
fn merge_hits(hits: Vec<SourceHit>) -> Vec<SourceHit> {
    let mut out: Vec<SourceHit> = Vec::with_capacity(hits.len());
    for h in hits {
        if let Some(seen) = out
            .iter_mut()
            .find(|o| o.source == h.source && o.native_id == h.native_id && o.query == h.query)
        {
            seen.rank = seen.rank.min(h.rank);
        } else {
            out.push(h);
        }
    }
    out
}

/// One entry per (source, query) list, at the best rank, in first-appearance order.
fn list_ranks(hits: &[SourceHit]) -> Vec<(SourceId, String, u32)> {
    let mut out: Vec<(SourceId, String, u32)> = Vec::with_capacity(hits.len());
    for h in hits {
        if let Some(seen) = out.iter_mut().find(|o| o.0 == h.source && o.1 == h.query) {
            seen.2 = seen.2.min(h.rank);
        } else {
            out.push((h.source, h.query.clone(), h.rank));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_strings_match_serde_names() {
        // The db strings asserted by cb-types (`source_id_db_strings`), in declaration order.
        let expected = [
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
        ];
        let got: Vec<&str> = SourceId::ALL.into_iter().map(source_str).collect();
        assert_eq!(got, expected);
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("10.1234%2Fabc"), "10.1234/abc");
        assert_eq!(percent_decode("Free%20will"), "Free will");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
        assert_eq!(percent_decode("Ren%C3%A9"), "René");
    }

    #[test]
    fn url_slugs() {
        assert_eq!(
            url_slug("https://plato.stanford.edu/entries/stoicism/").as_deref(),
            Some("stoicism")
        );
        assert_eq!(
            url_slug(
                "https://plato.stanford.edu/archives/fall2023/entries/weakness-will/index.html"
            )
            .as_deref(),
            Some("weakness-will")
        );
        assert_eq!(
            url_slug("https://iep.utm.edu/stoicism/").as_deref(),
            Some("stoicism")
        );
        assert_eq!(
            url_slug("https://en.wikipedia.org/wiki/Free_will#History").as_deref(),
            Some("en:free_will")
        );
        assert_eq!(
            url_slug("https://de.m.wikipedia.org/wiki/Freier%20Wille").as_deref(),
            Some("de:freier_wille")
        );
        assert_eq!(
            url_slug("https://en.wikipedia.org/w/index.php?curid=1"),
            None
        );
        assert_eq!(url_slug("https://iep.utm.edu/"), None);
        assert_eq!(url_slug("stoicism"), None);
        // Wikipedia titles may contain '/': the whole title is the slug.
        assert_eq!(
            url_slug("https://en.wikipedia.org/wiki/Either/Or").as_deref(),
            Some("en:either/or")
        );
        assert_eq!(
            url_slug("https://en.wikipedia.org/wiki/AC%2FDC").as_deref(),
            Some("en:ac/dc")
        );
        assert_eq!(url_slug("https://en.wikipedia.org/wiki/"), None);
        // SEP: the segment after `entries`, whatever follows it.
        assert_eq!(
            url_slug("https://plato.stanford.edu/entries/stoicism/notes.html").as_deref(),
            Some("stoicism")
        );
    }

    #[test]
    fn encyclopedia_hosts() {
        assert_eq!(
            encyclopedia_of_url("https://plato.stanford.edu/entries/stoicism/"),
            Some(SourceId::Sep)
        );
        assert_eq!(
            encyclopedia_of_url("https://www.iep.utm.edu/stoicism/"),
            Some(SourceId::Iep)
        );
        assert_eq!(
            encyclopedia_of_url("https://de.m.wikipedia.org/wiki/Stoa"),
            Some(SourceId::Wikipedia)
        );
        assert_eq!(
            encyclopedia_of_url("https://notwikipedia.org/wiki/Stoa"),
            None
        );
        assert_eq!(encyclopedia_of_url("https://openalex.org/W1"), None);
        assert_eq!(encyclopedia_of_url(""), None);
    }

    #[test]
    fn surnames() {
        let s = |a: &[&str]| {
            first_author_surname(&a.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(s(&["Baltzly, Dirk"]), "baltzly");
        assert_eq!(s(&["Dirk Baltzly"]), "baltzly");
        assert_eq!(s(&["Martin Luther King, Jr."]), "king");
        assert_eq!(s(&["Martin Luther King Jr."]), "king");
        assert_eq!(s(&["Jane B. Burka, PhD"]), "burka");
        assert_eq!(s(&["van Beethoven, Ludwig"]), "beethoven");
        assert_eq!(s(&["Ludwig van Beethoven"]), "beethoven");
        assert_eq!(s(&["J.R.R. Tolkien"]), "tolkien");
        assert_eq!(s(&["Smith (ed.)"]), "smith");
        assert_eq!(s(&["Gabriel García Márquez"]), "marquez");
        assert_eq!(s(&["Plato"]), "plato");
        assert_eq!(s(&["", "  ", "Seneca"]), "seneca");
        assert_eq!(s(&[", Anonymous"]), "anonymous");
        assert_eq!(s(&[]), "");
        // Medline form: trailing initials after a mixed-case name.
        assert_eq!(s(&["Steel P"]), "steel");
        assert_eq!(s(&["Steel PD"]), "steel");
        assert_eq!(s(&["Mill JS"]), "mill");
        assert_eq!(s(&["da Vinci L"]), "vinci");
        // All-caps names have no initials to strip; short real surnames stay.
        assert_eq!(s(&["PLATO"]), "plato");
        assert_eq!(s(&["JOHN SMITH"]), "smith");
        assert_eq!(s(&["Andrew Ng"]), "ng");
        assert_eq!(s(&["O'Brien, Flann"]), "obrien");
        assert_eq!(s(&["Flann O\u{2019}Brien"]), "obrien");
        assert_eq!(s(&["Jean-Paul Sartre"]), "sartre");
        assert_eq!(s(&["Gabriel Garci\u{301}a Ma\u{301}rquez"]), "marquez");
    }

    #[test]
    fn work_title_keys() {
        let k = |t: &str, a: &[&str]| {
            work_title_key(
                t,
                &a.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>(),
                true,
            )
        };
        let full = |t: &str, a: &[&str]| {
            work_title_key(
                t,
                &a.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>(),
                false,
            )
        };
        // Uncut: the subtitle stays, the author-name head is still dropped.
        assert_eq!(
            full("Moral Luck: A Defense", &["Jane Doe"]),
            "moral luck a defense"
        );
        assert_eq!(
            full(
                "Kant: Groundwork of the Metaphysics of Morals: A German-English Edition",
                &["Kant, Immanuel"]
            ),
            "groundwork of the metaphysics of morals a german english edition"
        );
        // An author-name head is dropped; the key names the work.
        assert_eq!(
            k("Kant: Critique of Pure Reason", &["Immanuel Kant"]),
            "critique of pure reason"
        );
        assert_eq!(
            k(
                "Kant: Groundwork of the Metaphysics of Morals: A German-English Edition",
                &["Kant, Immanuel"]
            ),
            "groundwork of the metaphysics of morals"
        );
        assert_eq!(
            k("Marcus Aurelius: Meditations", &["Marcus Aurelius"]),
            "meditations"
        );
        assert_eq!(
            k("Gandhi: An Autobiography", &["Mohandas K. Gandhi"]),
            "autobiography"
        );
        // A head that is not the author's name is the title, as in `title_key`.
        assert_eq!(k("Hegel: A Biography", &["Terry Pinkard"]), "hegel");
        assert_eq!(
            k("Meditations: A New Translation", &["Marcus Aurelius"]),
            "meditations"
        );
        assert_eq!(k("Kant: Critique of Pure Reason", &[]), "kant");
        // Generic heads are not cut off.
        assert_eq!(
            k("Introduction: The Problem of Evil", &["Kane"]),
            "introduction the problem of evil"
        );
        assert_eq!(
            k("An Introduction: Free Will", &["Kane"]),
            "introduction free will"
        );
        // Nothing after the colon: the head stays.
        assert_eq!(k("Kant:", &["Immanuel Kant"]), "kant");
        assert_eq!(k("Plain title", &["Kant"]), "plain title");
    }

    #[test]
    fn numbers_in_titles() {
        assert_eq!(title_numbers("Collected Works, Volume 2"), ["2"]);
        assert_eq!(title_numbers("Collected Works: Volume II"), ["2"]);
        assert_eq!(title_numbers("Collected Works, Volume Two"), ["2"]);
        assert_eq!(title_numbers("Part 007 of 10"), ["10", "7"]);
        assert_eq!(title_numbers("Being and Time"), Vec::<String>::new());
        // Ordinals (edition markers) are not numbers, so editions still merge.
        assert_eq!(title_numbers("Thinking, 2nd edition"), Vec::<String>::new());
        assert_eq!(roman("xxxix"), Some(39));
        assert_eq!(roman("xxxviii"), Some(38));
        assert!((1..40).all(|n| roman(&to_roman(n)) == Some(n)));
        assert_eq!(roman("iiii"), None);
        assert_eq!(roman("xl"), None);
        assert_eq!(roman("vix"), None);
        assert_eq!(roman(""), None);
        assert_eq!(to_roman(14), "xiv");
    }

    #[test]
    fn folding() {
        assert_eq!(fold("Ça va, Ærø?"), "ca va  aero ");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold("Ｆｕｌｌ：ｗｉｄｔｈ"), "full:width");
        assert_eq!(fold("L’Être"), "letre");
        assert_eq!(fold("Pride & Prejudice"), "pride  and  prejudice");
        assert_eq!(fold("Ἠθικὰ"), "ηθικα");
        assert_eq!(fold("ΟΔΥΣΣΕΥΣ"), "οδυσσευσ");
        assert_eq!(fold("Война и мир"), "воина и мир");
        assert_eq!(fold_term("naïve"), "naive");
    }
}
