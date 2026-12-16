//! The OpenAlex budget (DESIGN §8.6): `X-RateLimit-Remaining-USD` recorded per UTC day through
//! [`SourceCache::record_spend`](crate::SourceCache::record_spend); background enrichment stops using OpenAlex once
//! less than `openalex_reserve_frac` remains (semantic search is dropped first); below `openalex_floor_usd` OpenAlex is
//! skipped entirely until midnight UTC.
//!
//! Crate-private. Amounts are kept in whole micro-dollars so the thresholds compare exactly. Both OpenAlex sources
//! (keyword and `search.semantic`) draw on one budget (it is per key, or per IP without a key), recorded under
//! `SourceId::OpenAlex`.

use std::sync::{Mutex, MutexGuard, PoisonError};

use cb_types::Timestamp;

/// The keyless daily budget (shared by everyone on the same IP).
pub(crate) const KEYLESS_DAILY_USD: f64 = 0.10;
/// The daily budget with a free API key.
pub(crate) const KEYED_DAILY_USD: f64 = 1.00;
/// Above this share of the daily budget remaining, a second OpenAlex keyword query is allowed.
const SECOND_KEYWORD_SHARE: f64 = 0.50;

const SECONDS_PER_DAY: i64 = 86_400;

/// The largest amount, in USD, the budget arithmetic accepts (anything beyond is clamped): far above any real daily
/// budget, far below where micro-dollar arithmetic could overflow.
const MAX_USD: f64 = 1_000_000.0;

/// Micro-dollars, clamped to +-[`MAX_USD`] (so sums and differences of a few amounts never overflow).
fn micros(usd: f64) -> i64 {
    if usd.is_finite() {
        (usd.clamp(-MAX_USD, MAX_USD) * 1_000_000.0).round() as i64
    } else {
        0
    }
}

fn usd(micros: i64) -> f64 {
    micros as f64 / 1_000_000.0
}

/// The UTC day number of `ts`.
pub(crate) fn utc_day(ts: Timestamp) -> i64 {
    ts.as_second().div_euclid(SECONDS_PER_DAY)
}

/// The next midnight UTC after `ts`.
pub(crate) fn next_midnight_utc(ts: Timestamp) -> Timestamp {
    let secs = (utc_day(ts) + 1).saturating_mul(SECONDS_PER_DAY);
    Timestamp::from_second(secs).unwrap_or(Timestamp::MAX)
}

/// Which planned OpenAlex query a budget decision is about, in the order the budget serves them: the first keyword
/// query, then semantic search, then any further keyword query (which also needs more than 50% left).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Want {
    FirstKeyword,
    Semantic,
    MoreKeyword,
}

/// Why the budget refused a query.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Refusal {
    /// Below the floor: OpenAlex is skipped entirely until `until` (midnight UTC).
    Exhausted { until: Timestamp },
    /// Background work may not touch the reserve kept for user-initiated searches.
    Reserve,
    /// A further keyword query needs more than half of the daily budget left.
    HalfBudget,
}

impl Refusal {
    /// The reason shown in `SourceEvent::Skipped`.
    pub(crate) fn reason(&self) -> String {
        match self {
            Self::Exhausted { until } => crate::SourceError::BudgetExhausted { until: *until }.to_string(),
            Self::Reserve => {
                "the rest of today's OpenAlex budget is kept for your own searches".to_owned()
            }
            Self::HalfBudget => {
                "less than half of today's OpenAlex budget is left, so only one keyword query is sent".to_owned()
            }
        }
    }
}

/// The rules of one allocation (from `ScholarConfig`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rules {
    pub daily_usd: f64,
    pub reserve_frac: f64,
    pub floor_usd: f64,
    pub user_initiated: bool,
}

/// Money set aside for one in-flight request; settle it with [`Budget::settle`] or [`Budget::release`].
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub(crate) struct Ticket {
    micros: i64,
}

#[derive(Debug)]
struct State {
    /// The UTC day the state belongs to; `None` until loaded.
    day: Option<i64>,
    spent: i64,
    /// The last `X-RateLimit-Remaining-USD` seen today.
    remaining: Option<i64>,
    /// Set aside for requests in flight.
    reserved: i64,
}

/// The shared OpenAlex budget.
#[derive(Debug)]
pub(crate) struct Budget {
    state: Mutex<State>,
}

impl Budget {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(State {
                day: None,
                spent: 0,
                remaining: None,
                reserved: 0,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether today's ledger still has to be read from the cache.
    pub(crate) fn needs_load(&self, now: Timestamp) -> bool {
        self.lock().day != Some(utc_day(now))
    }

    /// Adopts today's ledger from the cache (`budget_today`); a newer in-memory state for the same day wins.
    ///
    /// The ledger does not record which key its amounts belong to (the keyless per-IP pool or a key), so a reported
    /// `remaining` is adopted only when it fits the current one: with a key, a `remaining` within the keyless budget
    /// may be the keyless pool's, so it is ignored and the estimate is the keyed budget minus today's own spend until
    /// the first response reports the key's own amount; without a key, a `remaining` above the keyless budget can only
    /// be a key's, so the whole ledger is ignored and the estimate starts from the keyless budget.
    pub(crate) fn load(&self, now: Timestamp, today: Option<(f64, Option<f64>)>, has_key: bool) {
        let day = utc_day(now);
        let mut s = self.lock();
        if s.day == Some(day) {
            return;
        }
        s.day = Some(day);
        let keyless = micros(KEYLESS_DAILY_USD);
        let spent = today.map_or(0, |(spent, _)| micros(spent).max(0));
        let remaining = today.and_then(|(_, r)| r).map(micros);
        (s.spent, s.remaining) = match remaining {
            Some(r) if has_key && r <= keyless => (spent, None),
            Some(r) if !has_key && r > keyless => (0, None),
            r => (spent, r),
        };
        // In-flight tickets from yesterday stay reserved until they settle.
    }

    /// Starts a fresh budget for today (the API key changed: the remaining amount and the spend belonged to the old
    /// key or the keyless pool). The cached ledger is not read again today; the next response reports the new key's
    /// remaining amount.
    pub(crate) fn reset(&self, now: Timestamp) {
        let mut s = self.lock();
        s.day = Some(utc_day(now));
        s.spent = 0;
        s.remaining = None;
    }

    /// Today's estimated remaining amount: the last reported value (or the daily budget minus our own spend), minus
    /// what in-flight requests have set aside.
    fn estimate(s: &State, daily: i64) -> i64 {
        s.remaining
            .unwrap_or_else(|| daily.saturating_sub(s.spent))
            .saturating_sub(s.reserved)
    }

    /// Today's remaining USD for health, if known for today.
    pub(crate) fn left_usd(&self, now: Timestamp, daily_usd: f64) -> Option<f64> {
        let s = self.lock();
        (s.day == Some(utc_day(now))).then(|| usd(Self::estimate(&s, micros(daily_usd)).max(0)))
    }

    /// Decides, in [`Want`] order, which of `wants` (each with its cost) may be sent, setting money aside for the
    /// accepted ones. The result is in the order of `wants`.
    pub(crate) fn allocate(
        &self,
        now: Timestamp,
        rules: Rules,
        wants: &[(Want, f64)],
    ) -> Vec<Result<Ticket, Refusal>> {
        let daily = micros(rules.daily_usd);
        let floor = micros(rules.floor_usd);
        let reserve = (rules.reserve_frac.clamp(0.0, 1.0) * daily as f64).round() as i64;
        let half = (SECOND_KEYWORD_SHARE * daily as f64).round() as i64;
        let mut order: Vec<usize> = (0..wants.len()).collect();
        order.sort_by_key(|&i| (wants[i].0, i));
        let mut out: Vec<Option<Result<Ticket, Refusal>>> =
            (0..wants.len()).map(|_| None).collect();
        let mut s = self.lock();
        if s.day != Some(utc_day(now)) {
            // Not loaded for today (the cache could not be read): start from the full budget.
            s.day = Some(utc_day(now));
            s.spent = 0;
            s.remaining = None;
        }
        for i in order {
            let (want, cost) = wants[i];
            let cost = micros(cost).max(0);
            let left = Self::estimate(&s, daily);
            let verdict = if left < floor {
                Err(Refusal::Exhausted {
                    until: next_midnight_utc(now),
                })
            } else if want == Want::MoreKeyword && left <= half {
                Err(Refusal::HalfBudget)
            } else if !rules.user_initiated && left.saturating_sub(cost) < reserve {
                Err(Refusal::Reserve)
            } else if left.saturating_sub(cost) < 0 {
                Err(Refusal::Exhausted {
                    until: next_midnight_utc(now),
                })
            } else {
                s.reserved = s.reserved.saturating_add(cost);
                Ok(Ticket { micros: cost })
            };
            out[i] = Some(verdict);
        }
        out.into_iter()
            .map(|v| v.unwrap_or(Err(Refusal::Reserve)))
            .collect()
    }

    /// The request was sent and answered: its cost is spent, and the reported remaining amount (if any) replaces the
    /// estimate.
    pub(crate) fn settle(&self, now: Timestamp, ticket: Ticket, remaining: Option<f64>) {
        let mut s = self.lock();
        s.reserved = s.reserved.saturating_sub(ticket.micros).max(0);
        if s.day != Some(utc_day(now)) {
            s.day = Some(utc_day(now));
            s.spent = 0;
            s.remaining = None;
        }
        s.spent = s.spent.saturating_add(ticket.micros);
        match remaining {
            Some(r) => s.remaining = Some(micros(r)),
            None => {
                if let Some(r) = s.remaining.as_mut() {
                    *r = r.saturating_sub(ticket.micros);
                }
            }
        }
    }

    /// The request was not answered (failed, cancelled, skipped): give the money back.
    pub(crate) fn release(&self, ticket: Ticket) {
        let mut s = self.lock();
        s.reserved = s.reserved.saturating_sub(ticket.micros).max(0);
    }
}

/// The daily budget of the configured key.
pub(crate) fn daily_usd(has_key: bool) -> f64 {
    if has_key {
        KEYED_DAILY_USD
    } else {
        KEYLESS_DAILY_USD
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COST: f64 = 0.001;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn rules(user: bool) -> Rules {
        Rules {
            daily_usd: KEYLESS_DAILY_USD,
            reserve_frac: 0.20,
            floor_usd: 0.005,
            user_initiated: user,
        }
    }

    fn budget_with(now: Timestamp, remaining: f64) -> Budget {
        let b = Budget::new();
        b.load(now, Some((0.0, Some(remaining))), false);
        b
    }

    fn verdicts(
        b: &Budget,
        now: Timestamp,
        user: bool,
        wants: &[Want],
    ) -> Vec<Result<(), Refusal>> {
        let w: Vec<(Want, f64)> = wants.iter().map(|&w| (w, COST)).collect();
        b.allocate(now, rules(user), &w)
            .into_iter()
            .map(|r| r.map(|t| b.release(t)))
            .collect()
    }

    #[test]
    fn midnight_utc() {
        assert_eq!(
            next_midnight_utc(ts("2026-12-16T06:26:36Z")),
            ts("2026-12-17T00:00:00Z")
        );
        assert_eq!(
            next_midnight_utc(ts("2026-12-16T00:00:00Z")),
            ts("2026-12-17T00:00:00Z")
        );
        assert_eq!(utc_day(ts("1970-01-02T00:00:00Z")), 1);
    }

    #[test]
    fn plenty_of_budget_allows_everything_but_more_keywords_need_half() {
        let now = ts("2026-12-16T10:00:00Z");
        let all = [Want::FirstKeyword, Want::Semantic, Want::MoreKeyword];
        assert_eq!(
            verdicts(&budget_with(now, 0.09), now, false, &all),
            [Ok(()), Ok(()), Ok(())]
        );
        // 0.050 left: the second keyword query needs more than half.
        assert_eq!(
            verdicts(&budget_with(now, 0.050), now, false, &all),
            [Ok(()), Ok(()), Err(Refusal::HalfBudget)]
        );
    }

    #[test]
    fn background_keeps_the_20_percent_reserve_and_drops_semantic_first() {
        let now = ts("2026-12-16T10:00:00Z");
        let wants = [Want::Semantic, Want::FirstKeyword];
        // 0.0215 left: one request fits above the 0.020 reserve; the keyword query gets it.
        assert_eq!(
            verdicts(&budget_with(now, 0.0215), now, false, &wants),
            [Err(Refusal::Reserve), Ok(())]
        );
        // 0.020 left: nothing for background work...
        assert_eq!(
            verdicts(&budget_with(now, 0.020), now, false, &wants),
            [Err(Refusal::Reserve), Err(Refusal::Reserve)]
        );
        // ...but a user-initiated search may use the reserve.
        assert_eq!(
            verdicts(&budget_with(now, 0.020), now, true, &wants),
            [Ok(()), Ok(())]
        );
    }

    #[test]
    fn below_the_floor_everything_waits_for_midnight() {
        let now = ts("2026-12-16T10:00:00Z");
        let until = ts("2026-12-17T00:00:00Z");
        for user in [false, true] {
            assert_eq!(
                verdicts(&budget_with(now, 0.0049), now, user, &[Want::FirstKeyword]),
                [Err(Refusal::Exhausted { until })]
            );
        }
        assert_eq!(
            verdicts(&budget_with(now, 0.005), now, true, &[Want::FirstKeyword]),
            [Ok(())]
        );
        assert!(
            Refusal::Exhausted { until }
                .reason()
                .contains("2026-12-17T00:00:00Z")
        );
    }

    #[test]
    fn in_flight_tickets_count_and_settling_adopts_the_header() {
        let now = ts("2026-12-16T10:00:00Z");
        let b = budget_with(now, 0.0225);
        let first = b.allocate(now, rules(false), &[(Want::FirstKeyword, COST)]);
        assert!(first[0].is_ok());
        // 0.0225 - 0.001 reserved = 0.0215: one more fits.
        let second = b.allocate(now, rules(false), &[(Want::FirstKeyword, COST)]);
        assert!(second[0].is_ok());
        let third = b.allocate(now, rules(false), &[(Want::FirstKeyword, COST)]);
        assert_eq!(third[0], Err(Refusal::Reserve));
        let mut tickets = first.into_iter().chain(second).flatten();
        b.settle(now, tickets.next().unwrap(), Some(0.050));
        b.release(tickets.next().unwrap());
        assert_eq!(b.left_usd(now, KEYLESS_DAILY_USD), Some(0.050));
        // Without a header, the cost comes off the last reported value.
        let t = b.allocate(now, rules(true), &[(Want::FirstKeyword, COST)]);
        b.settle(now, t.into_iter().next().unwrap().unwrap(), None);
        assert_eq!(b.left_usd(now, KEYLESS_DAILY_USD), Some(0.049));
    }

    #[test]
    fn a_new_day_starts_fresh() {
        let day1 = ts("2026-12-16T23:59:00Z");
        let day2 = ts("2026-12-17T00:01:00Z");
        let b = budget_with(day1, 0.001);
        assert!(!b.needs_load(day1));
        assert!(b.needs_load(day2));
        b.load(day2, None, false);
        assert_eq!(b.left_usd(day2, KEYLESS_DAILY_USD), Some(0.10));
        assert_eq!(verdicts(&b, day2, false, &[Want::FirstKeyword]), [Ok(())]);
        // The keyed budget is larger.
        let b = Budget::new();
        b.load(day2, Some((0.5, None)), true);
        assert_eq!(b.left_usd(day2, daily_usd(true)), Some(0.5));
        // A new key starts a fresh budget for the rest of the day; the ledger is not read again.
        b.reset(day2);
        assert!(!b.needs_load(day2));
        assert_eq!(b.left_usd(day2, daily_usd(true)), Some(1.0));
    }

    #[test]
    fn a_ledger_of_the_other_kind_of_key_is_not_adopted() {
        let now = ts("2026-12-16T10:00:00Z");
        // Keyed: a remaining amount within the keyless budget may be the keyless pool's; today's spend still counts.
        let b = Budget::new();
        b.load(now, Some((0.0955, Some(0.0045))), true);
        assert_eq!(b.left_usd(now, daily_usd(true)), Some(0.9045));
        // Keyed: a remaining amount above the keyless budget is the key's own.
        let b = Budget::new();
        b.load(now, Some((0.3, Some(0.65))), true);
        assert_eq!(b.left_usd(now, daily_usd(true)), Some(0.65));
        // Keyless: a remaining amount above the keyless budget was a key's; the ledger is ignored.
        let b = Budget::new();
        b.load(now, Some((0.5, Some(0.5))), false);
        assert_eq!(b.left_usd(now, KEYLESS_DAILY_USD), Some(0.10));
        // Keyless: the keyless pool's own record is adopted.
        let b = Budget::new();
        b.load(now, Some((0.0955, Some(0.0045))), false);
        assert_eq!(b.left_usd(now, KEYLESS_DAILY_USD), Some(0.0045));
    }

    #[test]
    fn absurd_amounts_cannot_overflow() {
        let now = ts("2026-12-16T10:00:00Z");
        for remaining in [-1e300, 1e300, f64::MIN, f64::MAX] {
            let b = Budget::new();
            b.load(now, Some((f64::MAX, Some(remaining))), false);
            let mut tickets: Vec<Ticket> = b
                .allocate(now, rules(true), &[(Want::FirstKeyword, 1e300)])
                .into_iter()
                .flatten()
                .collect();
            tickets.extend(
                b.allocate(now, rules(false), &[(Want::Semantic, COST)])
                    .into_iter()
                    .flatten(),
            );
            let _ = b.left_usd(now, KEYLESS_DAILY_USD);
            for t in tickets {
                b.settle(now, t, Some(remaining));
            }
            let _ = b.left_usd(now, KEYLESS_DAILY_USD);
        }
        assert_eq!(micros(1e300), 1_000_000_000_000);
        assert_eq!(micros(-1e300), -1_000_000_000_000);
    }
}
