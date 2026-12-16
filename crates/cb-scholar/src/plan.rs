//! Retrieval planning: which sources get which queries for one entry (DESIGN §4.10, §8.6 "Routing").

use std::time::Duration;

use cb_types::{
    Analysis, Domain, EntityKind, EntryId, QueryTrigger, SemanticQueryPolicy, SourceId,
};

use crate::{QueryKind, ScholarConfig, SourceQuery};

/// When the final rank is due (§8.6).
pub(crate) const FINAL_RANK_DEADLINE: Duration = Duration::from_secs(12);
/// Late results are still merged until this long after the fan-out starts (§8.6).
pub(crate) const LATE_RESULTS_UNTIL: Duration = Duration::from_secs(30);

/// `OriginalIfShort` sends the original as the semantic query when it has at most this many words.
const SHORT_ORIGINAL_WORDS: usize = 40;
/// Instant Wikipedia sends the first this many content words of the original.
const INSTANT_WORDS: usize = 8;

/// Hits requested per source.
const WIKIPEDIA_LIMIT: u32 = 5;
const OPENALEX_LIMIT: u32 = 8;
const SEP_LIMIT: u32 = 5;
const IEP_LIMIT: u32 = 5;
const OPENLIBRARY_LIMIT: u32 = 5;
const GUTENBERG_LIMIT: u32 = 5;
const OPT_IN_LIMIT: u32 = 5;

/// The queries to send for one entry (or one user search), in priority order.
#[derive(Clone, Debug, PartialEq)]
pub struct RetrievalPlan {
    /// The entry the queries are logged against; `None` for searches not tied to an entry.
    pub entry: Option<EntryId>,
    /// At most `ScholarConfig::max_requests_per_entry` items.
    pub queries: Vec<(SourceId, SourceQuery)>,
    /// When the final rank is due (12 s); late results are still merged until 30 s.
    pub deadline: Duration,
    /// Recorded with every query in the query log.
    pub trigger: QueryTrigger,
}

/// Routing by domain and entities (§8.6). SEP/IEP only for philosophy-like domains (philosophy, religion, politics,
/// art); Open Library for person/work entities or literature/history/religion/philosophy; never more than
/// `max_requests_per_entry`. Private entries and Offline mode return an empty plan.
///
/// `user_initiated` plans may use the OpenAlex reserve and are logged as `QueryTrigger::UserSearch`; others as
/// `QueryTrigger::Enrichment`.
///
/// Priority order (the plan is cut at the cap from the end): Wikipedia (a concept or person entity, else
/// `keyword_queries[1]`, else `[0]`); OpenAlex `keyword_queries[0]`; SEP and IEP (`keyword_queries[0]`, else a
/// concept entity); OpenAlex `search.semantic` (per `semantic_query_policy`); Open Library (a work, else a person,
/// else `keyword_queries[0]`); the local Gutenberg catalog (a person entity); OpenAlex `keyword_queries[1]` (the hub's
/// budget sends it only while more than half the daily budget is left); then enabled opt-in sources by domain (arXiv
/// for science/technology, Europe PMC for psychology, Semantic Scholar and CORE only with a key, DOAJ). Wikiquote is
/// not planned here (quote provenance is its own stage) and Crossref only enriches DOIs. Disabled sources are left
/// out. The note itself is never sent, except as the semantic query under `OriginalIfShort`. The plan's `entry` is
/// `None`; the caller sets it.
#[must_use]
pub fn plan_retrieval(
    a: &Analysis,
    original: &str,
    private: bool,
    user_initiated: bool,
    cfg: &ScholarConfig,
) -> RetrievalPlan {
    let trigger = if user_initiated {
        QueryTrigger::UserSearch
    } else {
        QueryTrigger::Enrichment
    };
    let mut plan = RetrievalPlan {
        entry: None,
        queries: Vec::new(),
        deadline: FINAL_RANK_DEADLINE,
        trigger,
    };
    if private || cfg.offline || cfg.max_requests_per_entry == 0 {
        return plan;
    }
    let lang = crate::sources::wiki_lang(&a.language);
    let mut b = Builder {
        cfg,
        lang: &lang,
        out: Vec::new(),
    };
    let kq = |i: usize| {
        a.keyword_queries
            .get(i)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    };
    let entity = |kinds: &[EntityKind]| {
        kinds.iter().find_map(|k| {
            a.entities
                .iter()
                .find(|e| e.kind == *k && !e.name.trim().is_empty())
                .map(|e| e.name.trim())
        })
    };
    let first_entity = a
        .entities
        .iter()
        .find(|e| {
            matches!(e.kind, EntityKind::Concept | EntityKind::Person) && !e.name.trim().is_empty()
        })
        .map(|e| e.name.trim());
    let has = |d: &[Domain]| a.domains.iter().any(|x| d.contains(x));

    // 1. Wikipedia, always.
    if let Some(text) = first_entity.or_else(|| kq(1)).or_else(|| kq(0)) {
        let kind = if first_entity.is_some() {
            QueryKind::Entity
        } else {
            QueryKind::Keyword
        };
        b.push(SourceId::Wikipedia, text, kind, WIKIPEDIA_LIMIT);
    }
    // 2. OpenAlex keyword.
    if let Some(text) = kq(0) {
        b.push(SourceId::OpenAlex, text, QueryKind::Keyword, OPENALEX_LIMIT);
    }
    // 3. SEP and IEP for philosophy-like domains.
    if has(&[
        Domain::Philosophy,
        Domain::Religion,
        Domain::Politics,
        Domain::Art,
    ]) {
        let concept = entity(&[EntityKind::Concept]);
        if let Some(text) = kq(0).or(concept) {
            let kind = if kq(0).is_some() {
                QueryKind::Keyword
            } else {
                QueryKind::Entity
            };
            b.push(SourceId::Sep, text, kind, SEP_LIMIT);
            b.push(SourceId::Iep, text, kind, IEP_LIMIT);
        }
    }
    // 4. OpenAlex semantic search.
    let semantic = match cfg.semantic_query_policy {
        SemanticQueryPolicy::Never => None,
        SemanticQueryPolicy::GeneratedOnly => Some(a.semantic_query.trim()),
        SemanticQueryPolicy::OriginalIfShort => {
            let o = original.trim();
            if !o.is_empty() && cb_text::tokens::words(o).len() <= SHORT_ORIGINAL_WORDS {
                Some(o)
            } else {
                Some(a.semantic_query.trim())
            }
        }
    };
    if let Some(text) = semantic.filter(|s| !s.is_empty()) {
        b.push(
            SourceId::OpenAlexSemantic,
            text,
            QueryKind::Semantic,
            OPENALEX_LIMIT,
        );
    }
    // 5. Open Library.
    let person = entity(&[EntityKind::Person]);
    let work = entity(&[EntityKind::Work]);
    if person.is_some()
        || work.is_some()
        || has(&[
            Domain::Literature,
            Domain::History,
            Domain::Religion,
            Domain::Philosophy,
        ])
    {
        if let Some(text) = work.or(person) {
            b.push(
                SourceId::OpenLibrary,
                text,
                QueryKind::Entity,
                OPENLIBRARY_LIMIT,
            );
        } else if let Some(text) = kq(0) {
            b.push(
                SourceId::OpenLibrary,
                text,
                QueryKind::Keyword,
                OPENLIBRARY_LIMIT,
            );
        }
    }
    // 6. The local Gutenberg catalog (no network).
    if let Some(name) = person {
        b.push(
            SourceId::Gutenberg,
            name,
            QueryKind::Entity,
            GUTENBERG_LIMIT,
        );
    }
    // 7. A second OpenAlex keyword query.
    if let Some(text) = kq(1) {
        b.push(SourceId::OpenAlex, text, QueryKind::Keyword, OPENALEX_LIMIT);
    }
    // 8. Opt-in sources (each only when the user turned it on).
    if let Some(text) = kq(0) {
        if has(&[Domain::Science, Domain::Technology]) {
            b.push(SourceId::Arxiv, text, QueryKind::Keyword, OPT_IN_LIMIT);
        }
        if has(&[Domain::Psychology]) {
            b.push(SourceId::EuropePmc, text, QueryKind::Keyword, OPT_IN_LIMIT);
        }
        if cfg
            .keys
            .semantic_scholar_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
        {
            b.push(
                SourceId::SemanticScholar,
                text,
                QueryKind::Keyword,
                OPT_IN_LIMIT,
            );
        }
        if cfg
            .keys
            .core_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
        {
            b.push(SourceId::Core, text, QueryKind::Keyword, OPT_IN_LIMIT);
        }
        b.push(SourceId::Doaj, text, QueryKind::Keyword, OPT_IN_LIMIT);
    }
    plan.queries = b.out;
    let cap = usize::try_from(cfg.max_requests_per_entry).unwrap_or(usize::MAX);
    plan.queries.truncate(cap);
    plan
}

struct Builder<'c> {
    cfg: &'c ScholarConfig,
    lang: &'c str,
    out: Vec<(SourceId, SourceQuery)>,
}

impl Builder<'_> {
    fn push(&mut self, source: SourceId, text: &str, kind: QueryKind, limit: u32) {
        let text = collapse(text);
        if text.is_empty() || !self.cfg.enabled.contains(&source) {
            return;
        }
        if self
            .out
            .iter()
            .any(|(s, q)| *s == source && q.text.eq_ignore_ascii_case(&text))
        {
            return;
        }
        self.out.push((
            source,
            SourceQuery {
                text,
                kind,
                limit,
                lang: self.lang.to_owned(),
            },
        ));
    }
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The languages instant lookups can guess between (cb-text's stopword lists).
const GUESS_LANGS: [&str; 7] = ["en", "de", "fr", "es", "it", "pt", "nl"];

/// Opt-in only (`instant_wikipedia`): a raw-keyword Wikipedia lookup (the first 8 content words of the original)
/// before analysis; logged with `QueryTrigger::InstantWikipedia`. `None` when the option is off or Offline mode is on.
///
/// Before analysis the language is unknown, so it is guessed from stopword counts (English when nothing stands out);
/// the content words are the original's words minus that language's stopwords, unstemmed. `None` too when Wikipedia
/// is turned off or the original has no content words. The caller sets `entry`.
///
/// Privacy: the plan sends words of the original itself, and this function has no `private` flag (frozen signature),
/// so callers must never call it for a private entry.
#[must_use]
pub fn plan_instant(original: &str, cfg: &ScholarConfig) -> Option<RetrievalPlan> {
    if !cfg.instant_wikipedia
        || cfg.offline
        || cfg.max_requests_per_entry == 0
        || !cfg.enabled.contains(&SourceId::Wikipedia)
    {
        return None;
    }
    let words = cb_text::tokens::words(original);
    let lowered: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let lang = guess_language(&lowered);
    let stops = cb_text::tokens::stopwords(lang);
    let content: Vec<&str> = words
        .iter()
        .zip(&lowered)
        .filter(|(_, l)| !stops.contains(&l.as_str()) && l.chars().any(char::is_alphanumeric))
        .map(|(w, _)| *w)
        .take(INSTANT_WORDS)
        .collect();
    if content.is_empty() {
        return None;
    }
    Some(RetrievalPlan {
        entry: None,
        queries: vec![(
            SourceId::Wikipedia,
            SourceQuery {
                text: content.join(" "),
                kind: QueryKind::Keyword,
                limit: WIKIPEDIA_LIMIT,
                lang: lang.to_owned(),
            },
        )],
        deadline: FINAL_RANK_DEADLINE,
        trigger: QueryTrigger::InstantWikipedia,
    })
}

/// The language whose stopwords are most frequent in `lowered` (ties and no stopwords at all: English).
fn guess_language(lowered: &[String]) -> &'static str {
    let mut best = ("en", 0usize);
    for lang in GUESS_LANGS {
        let stops = cb_text::tokens::stopwords(lang);
        let n = lowered
            .iter()
            .filter(|w| stops.contains(&w.as_str()))
            .count();
        if n > best.1 {
            best = (lang, n);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use cb_types::{Entity, EntryKind, ModelProvenance, NetworkSettings, Secrets};

    use super::*;
    use crate::Endpoints;

    fn cfg() -> ScholarConfig {
        ScholarConfig::from_settings(
            &NetworkSettings::default(),
            Secrets::default(),
            "ua".into(),
            Endpoints::default(),
        )
    }

    fn analysis(domains: &[Domain], entities: &[(&str, EntityKind)]) -> Analysis {
        Analysis {
            original_version: 1,
            language: "en".into(),
            kind: EntryKind::Thought,
            title: "t".into(),
            quote: None,
            entities: entities
                .iter()
                .map(|(n, k)| Entity {
                    name: (*n).into(),
                    kind: *k,
                })
                .collect(),
            tags: Vec::new(),
            domains: domains.to_vec(),
            keyword_queries: vec!["procrastination anxiety".into(), "delay avoidance".into()],
            semantic_query: "Why do people put off important work?".into(),
            degraded: false,
            provenance: ModelProvenance {
                model: "m".into(),
                digest: None,
                prompt_id: "analyze".into(),
                prompt_version: 1,
            },
        }
    }

    fn sources(p: &RetrievalPlan) -> Vec<SourceId> {
        p.queries.iter().map(|(s, _)| *s).collect()
    }

    #[test]
    fn plain_note_routes_to_the_default_sources() {
        let p = plan_retrieval(
            &analysis(&[Domain::Psychology], &[]),
            "orig",
            false,
            false,
            &cfg(),
        );
        assert_eq!(
            sources(&p),
            [
                SourceId::Wikipedia,
                SourceId::OpenAlex,
                SourceId::OpenAlexSemantic,
                SourceId::OpenAlex
            ]
        );
        assert_eq!(p.trigger, QueryTrigger::Enrichment);
        assert_eq!(p.deadline, Duration::from_secs(12));
        assert_eq!(p.entry, None);
        // Wikipedia gets keyword_queries[1] when there is no concept/person entity.
        assert_eq!(p.queries[0].1.text, "delay avoidance");
        assert_eq!(p.queries[1].1.text, "procrastination anxiety");
        assert_eq!(p.queries[2].1.text, "Why do people put off important work?");
        assert_eq!(p.queries[2].1.kind, QueryKind::Semantic);
        assert!(p.queries.iter().all(|(_, q)| q.lang == "en"));
    }

    #[test]
    fn sep_and_iep_only_for_philosophy_like_domains() {
        for d in [
            Domain::Philosophy,
            Domain::Religion,
            Domain::Politics,
            Domain::Art,
        ] {
            let p = plan_retrieval(&analysis(&[d], &[]), "", false, false, &cfg());
            assert!(sources(&p).contains(&SourceId::Sep), "{d:?}");
            assert!(sources(&p).contains(&SourceId::Iep), "{d:?}");
        }
        for d in [
            Domain::Literature,
            Domain::History,
            Domain::Psychology,
            Domain::Science,
            Domain::Technology,
            Domain::Economics,
            Domain::Education,
            Domain::Personal,
            Domain::Other,
        ] {
            let p = plan_retrieval(
                &analysis(&[d], &[("Stoicism", EntityKind::Concept)]),
                "",
                false,
                false,
                &cfg(),
            );
            assert!(!sources(&p).contains(&SourceId::Sep), "{d:?}");
            assert!(!sources(&p).contains(&SourceId::Iep), "{d:?}");
        }
    }

    #[test]
    fn open_library_for_people_works_and_book_domains() {
        let p = plan_retrieval(
            &analysis(&[Domain::Psychology], &[]),
            "",
            false,
            false,
            &cfg(),
        );
        assert!(!sources(&p).contains(&SourceId::OpenLibrary));
        let p = plan_retrieval(
            &analysis(&[Domain::Psychology], &[("Seneca", EntityKind::Person)]),
            "",
            false,
            false,
            &cfg(),
        );
        let ol = p
            .queries
            .iter()
            .find(|(s, _)| *s == SourceId::OpenLibrary)
            .unwrap();
        assert_eq!(ol.1.text, "Seneca");
        // Wikipedia prefers the person entity, too.
        assert_eq!(p.queries[0].1.text, "Seneca");
        assert_eq!(p.queries[0].1.kind, QueryKind::Entity);
        // A work wins over a person.
        let p = plan_retrieval(
            &analysis(
                &[],
                &[
                    ("Seneca", EntityKind::Person),
                    ("Letters to Lucilius", EntityKind::Work),
                ],
            ),
            "",
            false,
            false,
            &cfg(),
        );
        let ol = p
            .queries
            .iter()
            .find(|(s, _)| *s == SourceId::OpenLibrary)
            .unwrap();
        assert_eq!(ol.1.text, "Letters to Lucilius");
        for d in [
            Domain::Literature,
            Domain::History,
            Domain::Religion,
            Domain::Philosophy,
        ] {
            let p = plan_retrieval(&analysis(&[d], &[]), "", false, false, &cfg());
            let ol = p.queries.iter().find(|(s, _)| *s == SourceId::OpenLibrary);
            assert_eq!(
                ol.map(|q| q.1.text.as_str()),
                Some("procrastination anxiety"),
                "{d:?}"
            );
        }
    }

    #[test]
    fn never_more_than_the_cap() {
        let mut c = cfg();
        c.enabled = SourceId::ALL.into_iter().collect();
        c.keys.semantic_scholar_key = Some("k".into());
        c.keys.core_key = Some("k".into());
        let a = analysis(
            &[Domain::Philosophy, Domain::Science, Domain::Psychology],
            &[
                ("Seneca", EntityKind::Person),
                ("Stoicism", EntityKind::Concept),
            ],
        );
        let full = plan_retrieval(&a, "", false, false, &c);
        assert_eq!(full.queries.len(), 8);
        assert_eq!(
            sources(&full),
            [
                SourceId::Wikipedia,
                SourceId::OpenAlex,
                SourceId::Sep,
                SourceId::Iep,
                SourceId::OpenAlexSemantic,
                SourceId::OpenLibrary,
                SourceId::Gutenberg,
                SourceId::OpenAlex,
            ]
        );
        for cap in [0, 1, 3, 20] {
            c.max_requests_per_entry = cap;
            let p = plan_retrieval(&a, "", false, true, &c);
            assert!(p.queries.len() <= cap as usize);
            assert_eq!(p.trigger, QueryTrigger::UserSearch);
        }
        c.max_requests_per_entry = 20;
        let p = plan_retrieval(&a, "", false, true, &c);
        assert_eq!(
            sources(&p)[8..],
            [
                SourceId::Arxiv,
                SourceId::EuropePmc,
                SourceId::SemanticScholar,
                SourceId::Core,
                SourceId::Doaj
            ]
        );
    }

    #[test]
    fn opt_ins_need_the_switch_and_keys() {
        let a = analysis(&[Domain::Science, Domain::Psychology], &[]);
        let mut c = cfg();
        c.max_requests_per_entry = 20;
        let p = plan_retrieval(&a, "", false, false, &c);
        assert!(sources(&p).iter().all(|s| !s.is_opt_in()));
        c.enabled = SourceId::ALL.into_iter().collect();
        let p = plan_retrieval(&a, "", false, false, &c);
        let s = sources(&p);
        assert!(
            s.contains(&SourceId::Arxiv)
                && s.contains(&SourceId::EuropePmc)
                && s.contains(&SourceId::Doaj)
        );
        assert!(!s.contains(&SourceId::SemanticScholar) && !s.contains(&SourceId::Core));
        assert!(!s.contains(&SourceId::Crossref) && !s.contains(&SourceId::Wikiquote));
    }

    #[test]
    fn private_and_offline_plans_are_empty() {
        let a = analysis(&[Domain::Philosophy], &[("Seneca", EntityKind::Person)]);
        assert!(
            plan_retrieval(&a, "x", true, true, &cfg())
                .queries
                .is_empty()
        );
        let mut c = cfg();
        c.offline = true;
        let p = plan_retrieval(&a, "x", false, true, &c);
        assert!(p.queries.is_empty());
        assert_eq!(p.trigger, QueryTrigger::UserSearch);
    }

    #[test]
    fn disabled_sources_are_left_out() {
        let mut c = cfg();
        c.enabled.remove(&SourceId::Wikipedia);
        c.enabled.remove(&SourceId::OpenAlexSemantic);
        let p = plan_retrieval(&analysis(&[], &[]), "", false, false, &c);
        assert_eq!(sources(&p), [SourceId::OpenAlex, SourceId::OpenAlex]);
    }

    #[test]
    fn semantic_policy() {
        let a = analysis(&[], &[]);
        let short = "We suffer more often in imagination than in reality.";
        let long = "word ".repeat(41);
        let semantic = |c: &ScholarConfig, original: &str| {
            plan_retrieval(&a, original, false, false, c)
                .queries
                .into_iter()
                .find(|(s, _)| *s == SourceId::OpenAlexSemantic)
                .map(|(_, q)| q.text)
        };
        let mut c = cfg();
        assert_eq!(
            semantic(&c, short).as_deref(),
            Some("Why do people put off important work?"),
            "GeneratedOnly never sends the note"
        );
        c.semantic_query_policy = SemanticQueryPolicy::OriginalIfShort;
        assert_eq!(semantic(&c, short).as_deref(), Some(short));
        assert_eq!(
            semantic(&c, &long).as_deref(),
            Some("Why do people put off important work?")
        );
        c.semantic_query_policy = SemanticQueryPolicy::Never;
        assert_eq!(semantic(&c, short), None);
    }

    #[test]
    fn the_language_comes_from_the_analysis_and_is_validated() {
        let mut a = analysis(&[], &[]);
        a.language = "de-AT".into();
        let p = plan_retrieval(&a, "", false, false, &cfg());
        assert!(p.queries.iter().all(|(_, q)| q.lang == "de"));
        a.language = "evil.example.com/".into();
        let p = plan_retrieval(&a, "", false, false, &cfg());
        assert!(p.queries.iter().all(|(_, q)| q.lang == "en"));
    }

    #[test]
    fn instant_wikipedia_is_opt_in() {
        let mut c = cfg();
        let text = "Why do we suffer more often in imagination than in reality, asked Seneca and his friends today";
        assert_eq!(plan_instant(text, &c), None);
        c.instant_wikipedia = true;
        let p = plan_instant(text, &c).unwrap();
        assert_eq!(p.trigger, QueryTrigger::InstantWikipedia);
        assert_eq!(p.queries.len(), 1);
        let (s, q) = &p.queries[0];
        assert_eq!(*s, SourceId::Wikipedia);
        assert_eq!(
            q.text,
            "suffer often imagination reality asked Seneca friends today"
        );
        assert_eq!(q.lang, "en");
        let p = plan_instant(
            "Warum leiden wir öfter in der Vorstellung als in der Wirklichkeit und nicht",
            &c,
        )
        .unwrap();
        assert_eq!(p.queries[0].1.lang, "de");
        assert_eq!(plan_instant("the and of", &c), None);
        c.offline = true;
        assert_eq!(plan_instant(text, &c), None);
        c.offline = false;
        c.enabled.remove(&SourceId::Wikipedia);
        assert_eq!(plan_instant(text, &c), None);
    }
}
