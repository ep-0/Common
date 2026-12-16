//! Quote provenance against FakeScholar's recorded Wikiquote and Wikidata fixtures (§12, §13 scholar-core): sourced,
//! misattributed, conflict and paraphrased quotes; "Quotes about X" never attributes; the model's `author_hint` never
//! becomes an attribution; every request is logged with `QueryTrigger::Provenance`.

#[path = "core_support.rs"]
mod support;

use cb_scholar::{ProvenanceInput, SourceError};
use cb_testkit::{FakeScholar, Fault};
use cb_types::{AttributionStatus, AuthorBasis, EntryId, QueryTrigger, QuoteAttribution, SourceId};
use tokio_util::sync::CancellationToken;

use support::{Rig, config, rig};

const IMAGINATION: &str =
    "\u{201C}We suffer more often in imagination than in reality.\u{201D} \u{2014} Seneca";
const LOVED: &str = "If you wish to be loved, love.";

fn input<'a>(
    quote: &'a str,
    claimed: Option<&'a str>,
    hint: Option<&'a str>,
) -> ProvenanceInput<'a> {
    ProvenanceInput {
        quote,
        claimed_author: claimed,
        author_hint: hint,
        lang: "en",
    }
}

async fn check(r: &Rig, i: ProvenanceInput<'_>) -> Result<QuoteAttribution, SourceError> {
    r.hub
        .quote_provenance(Some(EntryId::new()), i, CancellationToken::new())
        .await
}

fn page(fake: &FakeScholar) -> String {
    let wq = &fake.base_urls()[&SourceId::Wikiquote];
    format!(
        "{}/wiki/Seneca_the_Younger",
        wq.replace("{lang}", "en").trim_end_matches("/w/api.php")
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sourced_quote_is_verified() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    let a = check(&r, input(IMAGINATION, Some("Seneca"), None))
        .await
        .unwrap();
    assert_eq!(a.status, AttributionStatus::Verified);
    assert_eq!(a.claimed_author.as_deref(), Some("Seneca"));
    assert_eq!(a.found_author.as_deref(), Some("Seneca the Younger"));
    assert_eq!(a.author_basis, Some(AuthorBasis::WikiquoteVerified));
    assert!(a.similarity > 0.99, "{}", a.similarity);
    assert_eq!(a.work.as_deref(), Some("Epistulae Morales ad Lucilium"));
    assert_eq!(
        a.citation_text.as_deref(),
        Some(
            "Epistulae Morales ad Lucilium (Moral Letters to Lucilius), Letter XIII: On Groundless Fears"
        )
    );
    assert_eq!(
        a.evidence_url,
        Some(format!("{}#Letter_XIII:_On_Groundless_Fears", page(&fake)))
    );
    assert_eq!(a.wikidata_qid.as_deref(), Some("Q2054"));

    // The phrase search used the distinctive window, quoted; every request is in the log.
    let hits = fake.hits();
    assert!(
        hits.iter()
            .any(|(s, path)| *s == SourceId::Wikiquote && path.contains("srsearch=%22suffer")),
        "{hits:?}"
    );
    let log = r.log.entries();
    assert_eq!(log.len(), hits.len());
    assert!(
        log.iter().all(|(e, rec)| e.is_some()
            && rec.trigger == QueryTrigger::Provenance
            && !rec.from_cache)
    );
    assert!(
        log.iter()
            .any(|(_, rec)| rec.query == "suffer more often in imagination than in reality")
    );
    assert!(
        log.iter()
            .any(|(_, rec)| rec.query == "page: Seneca the Younger" && rec.results == Some(1))
    );

    // Checking the same quote again reads the cached verdicts: nothing is sent, everything is logged.
    let before = fake.hits().len();
    let again = check(&r, input(IMAGINATION, Some("Seneca"), None))
        .await
        .unwrap();
    assert_eq!(again.status, AttributionStatus::Verified);
    assert_eq!(again.found_author, a.found_author);
    assert_eq!(again.evidence_url, a.evidence_url);
    assert_eq!(fake.hits().len(), before);
    let log = r.log.records();
    assert!(log[before..].iter().all(|r| r.from_cache));
    assert!(log.len() > before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_different_claimed_author_is_a_conflict() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    let a = check(&r, input(IMAGINATION, Some("Marcus Aurelius"), None))
        .await
        .unwrap();
    assert_eq!(a.status, AttributionStatus::Conflict);
    assert_eq!(a.claimed_author.as_deref(), Some("Marcus Aurelius"));
    assert_eq!(a.found_author.as_deref(), Some("Seneca the Younger"));
    assert_eq!(a.author_basis, None);
    assert_eq!(a.wikidata_qid.as_deref(), Some("Q2054"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_misattributed_quote_is_flagged() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    // The phrase is not in the search index, so the claimed author's pages are read.
    let a = check(&r, input(LOVED, Some("Seneca"), None)).await.unwrap();
    assert_eq!(a.status, AttributionStatus::Misattributed);
    assert_eq!(a.claimed_author.as_deref(), Some("Seneca"));
    assert_eq!(a.found_author, None);
    assert_eq!(a.author_basis, None);
    assert!(
        a.citation_text
            .as_deref()
            .unwrap_or_default()
            .contains("Hecato"),
        "{a:?}"
    );
    assert_eq!(
        a.evidence_url,
        Some(format!("{}#Misattributed", page(&fake)))
    );
    // A missing page ("Seneca" is a disambiguation title FakeScholar does not have) is not an error.
    assert!(
        fake.hits()
            .iter()
            .any(|(_, p)| p.contains("action=parse") && p.contains("page=Seneca&"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paraphrase_still_matches_above_the_threshold() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    let a = check(
        &r,
        input(
            "We suffer more often in imagination than in fact.",
            Some("Seneca"),
            None,
        ),
    )
    .await
    .unwrap();
    assert_eq!(a.status, AttributionStatus::Verified);
    assert!((0.85..0.95).contains(&a.similarity), "{}", a.similarity);
    // A loose paraphrase is not found.
    let b = check(
        &r,
        input(
            "Imagination makes us suffer far more than real life ever does.",
            Some("Seneca"),
            None,
        ),
    )
    .await
    .unwrap();
    assert_eq!(b.status, AttributionStatus::NotFound);
    assert_eq!(b.found_author, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_author_hint_never_becomes_an_attribution() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    // The hint only chooses pages: an unknown quote stays unattributed.
    let a = check(
        &r,
        input(
            "Nobody ever wrote this sentence down anywhere.",
            None,
            Some("Seneca"),
        ),
    )
    .await
    .unwrap();
    assert_eq!(a.status, AttributionStatus::NotFound);
    assert_eq!(a.claimed_author, None);
    assert_eq!(a.found_author, None);
    assert_eq!(a.author_basis, None);
    assert_eq!(a.wikidata_qid, None);
    // The hint led to Seneca's page, but what is reported is what that page says, not the hint.
    let b = check(&r, input(LOVED, None, Some("Seneca"))).await.unwrap();
    assert_eq!(b.status, AttributionStatus::Misattributed);
    assert_eq!(b.claimed_author, None);
    assert_eq!(b.found_author, None);
    let c = check(
        &r,
        input(
            "Luck is what happens when preparation meets opportunity.",
            None,
            Some("Seneca"),
        ),
    )
    .await
    .unwrap();
    assert_eq!(c.status, AttributionStatus::Disputed);
    assert_eq!(c.claimed_author, None);
    assert_eq!(c.author_basis, None);
    let d = check(&r, input(IMAGINATION, None, Some("Seneca")))
        .await
        .unwrap();
    assert_eq!(d.status, AttributionStatus::Verified);
    assert_eq!(d.claimed_author, None);
    assert_eq!(d.found_author.as_deref(), Some("Seneca the Younger"));
    assert_ne!(d.found_author.as_deref(), Some("Seneca"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quotes_about_someone_are_not_theirs() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    let a = check(
        &r,
        input(
            "Caligula used to say that Seneca, who was very popular just then, composed mere school exercises",
            Some("Seneca"),
            None,
        ),
    )
    .await
    .unwrap();
    assert_eq!(a.status, AttributionStatus::NotFound);
    assert_eq!(a.found_author, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn errors_are_not_reported_as_not_found() {
    let fake = FakeScholar::start().await;
    fake.inject(SourceId::Wikiquote, Fault::ServerError);
    let r = rig(config(&fake));
    assert_eq!(
        check(&r, input(IMAGINATION, Some("Seneca"), None)).await,
        Err(SourceError::Http(500))
    );
    let log = r.log.records();
    assert!(!log.is_empty());
    assert!(log.iter().all(|r| r.results.is_none()));

    // Wikiquote turned off.
    let mut cfg = config(&fake);
    cfg.enabled.remove(&SourceId::Wikiquote);
    let r = rig(cfg);
    assert_eq!(
        check(&r, input(IMAGINATION, Some("Seneca"), None)).await,
        Err(SourceError::Disabled)
    );

    // Offline.
    let mut cfg = config(&fake);
    cfg.offline = true;
    let r = rig(cfg);
    let before = fake.hits().len();
    assert_eq!(
        check(&r, input(IMAGINATION, Some("Seneca"), None)).await,
        Err(SourceError::Offline)
    );
    assert_eq!(fake.hits().len(), before);
    assert!(r.log.records().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_ends_the_check() {
    let fake = FakeScholar::start().await;
    fake.inject(
        SourceId::Wikiquote,
        Fault::Latency(std::time::Duration::from_secs(3)),
    );
    let r = rig(config(&fake));
    let cancel = CancellationToken::new();
    let c = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        c.cancel();
    });
    let started = std::time::Instant::now();
    let res = r
        .hub
        .quote_provenance(None, input(IMAGINATION, Some("Seneca"), None), cancel)
        .await;
    assert_eq!(res, Err(SourceError::Timeout));
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    // The abandoned request is still in the log.
    assert_eq!(r.log.records().len(), 1);
    assert_eq!(r.log.records()[0].results, None);
}
