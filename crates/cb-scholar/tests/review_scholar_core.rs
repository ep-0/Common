//! Adversarial review tests for scholar-core (cb-scholar). Each test states the behaviour DESIGN §4.10/§8.6 requires;
//! a failing test documents a defect found in review. FakeScholar serves real loopback HTTP, so these run on real time.

#[path = "core_support.rs"]
mod support;

use std::time::{Duration, Instant};

use cb_scholar::{ProvenanceInput, QueryKind, RetrievalPlan, SourceEvent, SourceQuery};
use cb_testkit::{FakeScholar, Fault};
use cb_types::{QueryTrigger, SourceId};
use tokio_util::sync::CancellationToken;

use support::{collect, config, rig};

fn one(source: SourceId, text: &str, trigger: QueryTrigger) -> RetrievalPlan {
    RetrievalPlan {
        entry: None,
        queries: vec![(
            source,
            SourceQuery {
                text: text.into(),
                kind: QueryKind::Keyword,
                limit: 8,
                lang: "en".into(),
            },
        )],
        deadline: Duration::from_secs(12),
        trigger,
    }
}

fn is_exhausted(e: &SourceEvent) -> bool {
    matches!(e, SourceEvent::Skipped { reason, .. } if reason.starts_with("the daily budget for this source is used up"))
}

/// §8.6: below $0.005 OpenAlex is skipped until midnight and "a one-time notice suggests a free API key". Adding the
/// key must give the new key's own budget ($1/day). The hub resets its in-memory budget on a key change, but the reset
/// re-reads today's keyless ledger from `SourceCache::budget_today` (which has no notion of keys), so the old key's
/// $0.0045 is adopted again and OpenAlex stays off until midnight UTC.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adding_an_openalex_key_lifts_the_keyless_floor() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    *support::lock(&r.cache.today) = Some((0.0955, Some(0.0045)));
    let before = collect(r.hub.fan_out(
        one(
            SourceId::OpenAlex,
            "procrastination",
            QueryTrigger::UserSearch,
        ),
        CancellationToken::new(),
    ))
    .await;
    assert!(
        is_exhausted(&before[0]),
        "sanity: keyless is below the floor: {before:?}"
    );

    let mut cfg = config(&fake);
    cfg.keys.openalex_key = Some("a-free-key".into());
    r.hub.set_config(cfg);
    let after = collect(r.hub.fan_out(
        one(SourceId::OpenAlex, "akrasia", QueryTrigger::UserSearch),
        CancellationToken::new(),
    ))
    .await;
    let floor_ok = matches!(after[0], SourceEvent::Results { .. });

    // Same root cause, worse effect: with $0.03 keyless left, background enrichment may use OpenAlex (0.03 > 20% of
    // $0.10). After adding a key the reserve becomes 20% of $1.00 = $0.20 while the stale keyless `remaining` ($0.03)
    // is still used, so adding a key turns background OpenAlex OFF for the rest of the UTC day.
    let keyless = rig(config(&fake));
    *support::lock(&keyless.cache.today) = Some((0.07, Some(0.03)));
    let ev = collect(keyless.hub.fan_out(
        one(
            SourceId::OpenAlex,
            "procrastination",
            QueryTrigger::Enrichment,
        ),
        CancellationToken::new(),
    ))
    .await;
    assert!(
        matches!(ev[0], SourceEvent::Results { .. }),
        "sanity: keyless background is allowed: {ev:?}"
    );

    let r2 = rig(config(&fake));
    *support::lock(&r2.cache.today) = Some((0.07, Some(0.03)));
    let mut cfg = config(&fake);
    cfg.keys.openalex_key = Some("a-free-key".into());
    r2.hub.set_config(cfg);
    let ev = collect(r2.hub.fan_out(
        one(
            SourceId::OpenAlex,
            "procrastination",
            QueryTrigger::Enrichment,
        ),
        CancellationToken::new(),
    ))
    .await;
    let reserve_ok = matches!(ev[0], SourceEvent::Results { .. });
    assert!(
        floor_ok && reserve_ok,
        "with a new key OpenAlex must be usable again: user search {after:?}; background {ev:?}"
    );
}

/// `budget::micros` saturates an absurd (but finite) `X-RateLimit-Remaining-USD` such as `-1e300` to `i64::MIN`;
/// `Budget::estimate` then computes `remaining - reserved`, which overflows as soon as another OpenAlex request is in
/// flight: a panic in debug builds (here inside the sync `health()`, which the UI calls) and a wrap to ~`i64::MAX`
/// ("unlimited budget", floor and reserve ignored) in release builds (overflow-checks off).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_absurd_remaining_usd_header_cannot_overflow_the_budget() {
    let fake = FakeScholar::start().await;
    fake.set_header(SourceId::OpenAlex, "X-RateLimit-Remaining-USD", "-1e300");
    fake.inject(
        SourceId::OpenAlexSemantic,
        Fault::Latency(Duration::from_secs(3)),
    );
    let r = rig(config(&fake));
    let plan = RetrievalPlan {
        entry: None,
        queries: vec![
            (
                SourceId::OpenAlex,
                SourceQuery {
                    text: "procrastination".into(),
                    kind: QueryKind::Keyword,
                    limit: 8,
                    lang: "en".into(),
                },
            ),
            (
                SourceId::OpenAlexSemantic,
                SourceQuery {
                    text: "why do people delay".into(),
                    kind: QueryKind::Semantic,
                    limit: 8,
                    lang: "en".into(),
                },
            ),
        ],
        deadline: Duration::from_secs(12),
        trigger: QueryTrigger::UserSearch,
    };
    let rx = r.hub.fan_out(plan, CancellationToken::new());
    // The keyword answer (with the absurd header) arrives while the semantic request still holds its ticket.
    let first = rx.recv().await;
    assert!(
        matches!(
            first,
            Ok(SourceEvent::Results {
                source: SourceId::OpenAlex,
                ..
            })
        ),
        "{first:?}"
    );
    let health = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| r.hub.health()));
    assert!(health.is_ok(), "health() panicked on budget arithmetic");
}

/// §8.6: a breaker is "opened by a single 429 (honoring Retry-After)". A request that was already in flight when the
/// 429 arrived and then succeeds calls `Breaker::on_success`, which clears `open_until` unconditionally. The 429's
/// Retry-After is then no longer honoured by the breaker; the pacer and the Wikimedia gate are still deferred, so the
/// next query is neither skipped nor sent: it silently waits (here 600 s; up to 24 h) instead of failing fast.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_success_does_not_close_a_breaker_opened_by_a_429() {
    let fake = FakeScholar::start().await;
    fake.inject(
        SourceId::Wikipedia,
        Fault::Latency(Duration::from_millis(1500)),
    );
    let r = rig(config(&fake));
    // A: in flight, will succeed after 1.5 s.
    let a = r.hub.fan_out(
        one(
            SourceId::Wikipedia,
            "procrastination",
            QueryTrigger::UserSearch,
        ),
        CancellationToken::new(),
    );
    let t0 = Instant::now();
    while fake.hits().is_empty() && t0.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // B: answered with a 429 while A is still in flight.
    fake.clear_faults(SourceId::Wikipedia);
    fake.inject(
        SourceId::Wikipedia,
        Fault::RateLimited { retry_after_s: 600 },
    );
    let b = collect(r.hub.fan_out(
        one(SourceId::Wikipedia, "stoicism", QueryTrigger::UserSearch),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(b[0], SourceEvent::Failed { .. }), "{b:?}");
    assert!(r.hub.health()[SourceId::Wikipedia as usize].circuit_open);
    let a = collect(a).await;
    assert!(matches!(a[0], SourceEvent::Results { .. }), "{a:?}");
    assert!(
        r.hub.health()[SourceId::Wikipedia as usize].circuit_open,
        "a late success must not shorten the Retry-After of a 429"
    );
    // Consequence: the next query is not skipped promptly.
    let cancel = CancellationToken::new();
    let c = r.hub.fan_out(
        one(SourceId::Wikipedia, "seneca", QueryTrigger::UserSearch),
        cancel.clone(),
    );
    let first = tokio::time::timeout(Duration::from_secs(3), c.recv()).await;
    cancel.cancel();
    assert!(
        matches!(first, Ok(Ok(SourceEvent::Skipped { .. }))),
        "expected an immediate Skipped (breaker open), got {first:?}"
    );
}

/// A 429 from one Wikimedia source defers the whole Wikimedia gate by its Retry-After (up to 24 h), but only that
/// source's breaker opens. `quote_provenance` has no deadline of its own and the per-source timeout covers only the
/// request, not the pacer/gate wait, so a Wikipedia 429 makes the next provenance check (Wikiquote) hang for the full
/// Retry-After instead of failing fast.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wikipedia_429_cannot_stall_quote_provenance() {
    let fake = FakeScholar::start().await;
    fake.inject(
        SourceId::Wikipedia,
        Fault::RateLimited { retry_after_s: 600 },
    );
    let r = rig(config(&fake));
    let ev = collect(r.hub.fan_out(
        one(
            SourceId::Wikipedia,
            "procrastination",
            QueryTrigger::Enrichment,
        ),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(ev[0], SourceEvent::Failed { .. }), "{ev:?}");
    let input = ProvenanceInput {
        quote: "We suffer more often in imagination than in reality.",
        claimed_author: Some("Seneca"),
        author_hint: None,
        lang: "en",
    };
    let res = tokio::time::timeout(
        Duration::from_secs(8),
        r.hub
            .quote_provenance(None, input, CancellationToken::new()),
    )
    .await;
    assert!(
        res.is_ok(),
        "quote_provenance must answer (or fail fast) while another Wikimedia source is rate limited; it hung"
    );
}

/// `locate_quote`'s `best_window` runs a word-level Levenshtein (O(80 x 94)) for every window position of every
/// window length (27 lengths for an 80-token quote) whose multiset overlap reaches the threshold. A Wikiquote bullet
/// that repeats the quote (Wikiquote is publicly editable; ~25 KB here, the body cap is 8 MiB) makes nearly every
/// window qualify. This runs synchronously inside `evidence()` on a tokio worker (no spawn_blocking, no hub timeout).
#[test]
fn locating_a_quote_on_a_long_repetitive_bullet_is_bounded() {
    let quote: Vec<String> = (0..80).map(|i| format!("word{i}")).collect();
    let quote = quote.join(" ");
    let bullet = std::iter::repeat_n(quote.as_str(), 40)
        .collect::<Vec<_>>()
        .join(" ");
    let wikitext = format!("Lead.\n== Quotes ==\n* {bullet}\n");
    let t0 = Instant::now();
    let found = cb_scholar::parse::wikiquote_section_of(&wikitext, &quote);
    let took = t0.elapsed();
    assert!(found.is_some());
    eprintln!(
        "wikiquote_section_of on a {} KB page took {took:?}",
        wikitext.len() / 1024
    );
    assert!(
        took < Duration::from_secs(1),
        "locating one quote on a {} KB page took {took:?}",
        wikitext.len() / 1024
    );
}
