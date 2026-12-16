//! [`PullAggregator`]: folds `/api/pull` progress lines (one per layer digest) into one progress bar with speed and ETA
//! (§7.3).

use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

use crate::PullProgress;

/// The speed is measured over (about) this much recent progress.
const SPEED_WINDOW: Duration = Duration::from_secs(5);
/// No speed (and so no ETA) is reported before progress has been observed for this long: a rate over a few
/// milliseconds is noise.
const MIN_SPEED_SPAN: Duration = Duration::from_millis(500);
/// The status of the last line of a successful pull.
const SUCCESS: &str = "success";

/// Aggregates `/api/pull` progress by digest into one completed/total pair, speed and ETA.
///
/// `completed` and `total` sum the latest values of every digest seen so far (Ollama reports cumulative bytes per
/// layer; `completed` may be missing on a layer's first line). The speed counts only bytes downloaded while this
/// aggregator watched: a resumed pull starts a layer at the bytes already on disk, and that first value is the layer's
/// baseline, not download progress. Time is read from `tokio::time::Instant`, so tests can drive it with paused time.
#[derive(Debug, Default)]
pub struct PullAggregator {
    /// Per-digest progress, in order of first appearance.
    per_digest: Vec<Layer>,
    /// The latest `status` line.
    status: String,
    /// `(time, bytes downloaded while watching)` samples covering about [`SPEED_WINDOW`].
    samples: VecDeque<(Instant, u64)>,
    /// The latest speed estimate (bytes per second); `None` until enough progress was seen.
    bytes_per_s: Option<f64>,
}

#[derive(Debug)]
struct Layer {
    digest: String,
    completed: u64,
    total: u64,
    /// `completed` when the layer was first seen (bytes already on disk for a resumed pull).
    baseline: u64,
}

impl PullAggregator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Folds one progress line in and returns the running summary.
    pub fn push(&mut self, p: &PullProgress) -> PullSummary {
        p.status.clone_into(&mut self.status);
        if let Some(digest) = p.digest.as_deref().filter(|d| !d.is_empty()) {
            self.update_layer(digest, p.completed, p.total);
            self.sample(Instant::now());
        }
        self.summary()
    }

    fn update_layer(&mut self, digest: &str, completed: Option<u64>, total: Option<u64>) {
        match self.per_digest.iter_mut().find(|l| l.digest == digest) {
            Some(layer) => {
                if let Some(t) = total {
                    layer.total = t;
                }
                if let Some(c) = completed {
                    layer.completed = c;
                }
            }
            None => {
                let completed = completed.unwrap_or(0);
                self.per_digest.push(Layer {
                    digest: digest.to_owned(),
                    completed,
                    total: total.unwrap_or(0),
                    baseline: completed,
                });
            }
        }
    }

    /// Bytes downloaded since each layer was first seen.
    fn downloaded(&self) -> u64 {
        self.per_digest
            .iter()
            .map(|l| l.completed.saturating_sub(l.baseline))
            .fold(0, u64::saturating_add)
    }

    fn sample(&mut self, now: Instant) {
        let bytes = self.downloaded();
        self.samples.push_back((now, bytes));
        // Keep the newest sample that is at least SPEED_WINDOW old (or the oldest one) as the reference point.
        while self
            .samples
            .get(1)
            .is_some_and(|(t, _)| now.saturating_duration_since(*t) >= SPEED_WINDOW)
        {
            self.samples.pop_front();
        }
        if let Some((t0, b0)) = self.samples.front().copied() {
            let span = now.saturating_duration_since(t0);
            if span >= MIN_SPEED_SPAN {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "byte counts far below 2^52 are exact in f64"
                )]
                let delta = bytes.saturating_sub(b0) as f64;
                self.bytes_per_s = Some(delta / span.as_secs_f64());
            }
        }
    }

    fn summary(&self) -> PullSummary {
        // A layer reporting more than its total (never seen from Ollama) grows its total rather than overflowing
        // the bar.
        let (completed, total) = self.per_digest.iter().fold((0_u64, 0_u64), |(c, t), l| {
            (
                c.saturating_add(l.completed),
                t.saturating_add(l.total.max(l.completed)),
            )
        });
        let done = self.status == SUCCESS;
        let remaining = total.saturating_sub(completed);
        let eta_s = if done {
            Some(0)
        } else {
            match self.bytes_per_s {
                Some(_) if remaining == 0 => Some(0),
                Some(rate) if rate > 0.0 => {
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "byte counts far below 2^52 are exact in f64"
                    )]
                    let secs = (remaining as f64 / rate).ceil();
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "a finite, non-negative number of seconds; `as` saturates"
                    )]
                    Some(secs as u64)
                }
                // Stalled (no bytes over the whole window) or not measured yet.
                _ => None,
            }
        };
        PullSummary {
            status: self.status.clone(),
            completed,
            total,
            bytes_per_s: self.bytes_per_s.unwrap_or(0.0),
            eta_s,
            done,
        }
    }
}

/// One progress-bar state for the whole pull.
#[derive(Debug, Clone, PartialEq)]
pub struct PullSummary {
    /// The latest `status` line ("pulling manifest", "downloading", "verifying sha256 digest", "success", ...).
    pub status: String,
    /// Bytes completed across every digest seen so far.
    pub completed: u64,
    /// Bytes expected across every digest seen so far.
    pub total: u64,
    pub bytes_per_s: f64,
    /// `None` until the speed is known.
    pub eta_s: Option<u64>,
    /// `status == "success"`.
    pub done: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    fn status(s: &str) -> PullProgress {
        PullProgress {
            status: s.to_owned(),
            digest: None,
            total: None,
            completed: None,
        }
    }

    fn layer(digest: &str, completed: Option<u64>, total: u64) -> PullProgress {
        PullProgress {
            status: format!("pulling {}", &digest[7..19]),
            digest: Some(digest.to_owned()),
            total: Some(total),
            completed,
        }
    }

    const A: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[tokio::test(start_paused = true)]
    async fn sums_digests_and_measures_speed_and_eta() {
        let mut agg = PullAggregator::new();
        let s = agg.push(&status("pulling manifest"));
        assert_eq!(
            s,
            PullSummary {
                status: "pulling manifest".into(),
                completed: 0,
                total: 0,
                bytes_per_s: 0.0,
                eta_s: None,
                done: false,
            }
        );

        // First line of a layer: total only.
        let s = agg.push(&layer(A, None, 100 * MB));
        assert_eq!((s.completed, s.total, s.eta_s), (0, 100 * MB, None));
        assert!(s.status.starts_with("pulling aaaa"));

        // 10 MB/s for a second: the speed and the ETA are known.
        tokio::time::advance(Duration::from_millis(500)).await;
        agg.push(&layer(A, Some(5 * MB), 100 * MB));
        tokio::time::advance(Duration::from_millis(500)).await;
        let s = agg.push(&layer(A, Some(10 * MB), 100 * MB));
        assert_eq!((s.completed, s.total), (10 * MB, 100 * MB));
        assert!((s.bytes_per_s - 10.0 * MB as f64).abs() < 1.0, "{s:?}");
        assert_eq!(s.eta_s, Some(9));

        // A second layer joins the total; the ETA covers both.
        let s = agg.push(&layer(B, None, 20 * MB));
        assert_eq!((s.completed, s.total), (10 * MB, 120 * MB));
        assert_eq!(s.eta_s, Some(11));

        // Over a longer run the speed follows the recent window, not the whole history.
        for _ in 0..10 {
            tokio::time::advance(Duration::from_secs(1)).await;
            let c = agg.per_digest[0].completed + 2 * MB;
            agg.push(&layer(A, Some(c), 100 * MB));
        }
        let s = agg.push(&layer(B, Some(0), 20 * MB));
        assert!((s.bytes_per_s - 2.0 * MB as f64).abs() < 1.0, "{s:?}");
        assert_eq!((s.completed, s.total), (30 * MB, 120 * MB));
        assert_eq!(s.eta_s, Some(45));

        // Status lines after the download keep the totals.
        agg.push(&layer(A, Some(100 * MB), 100 * MB));
        agg.push(&layer(B, Some(20 * MB), 20 * MB));
        let s = agg.push(&status("verifying sha256 digest"));
        assert_eq!(
            (s.completed, s.total, s.eta_s, s.done),
            (120 * MB, 120 * MB, Some(0), false)
        );
        let s = agg.push(&status("writing manifest"));
        assert!(!s.done);
        let s = agg.push(&status("success"));
        assert!(s.done);
        assert_eq!(
            (s.completed, s.total, s.eta_s),
            (120 * MB, 120 * MB, Some(0))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_resumed_layer_does_not_count_bytes_already_on_disk() {
        let mut agg = PullAggregator::new();
        // 60 MB were downloaded by an earlier, cancelled pull.
        let s = agg.push(&layer(A, Some(60 * MB), 100 * MB));
        assert_eq!((s.completed, s.total), (60 * MB, 100 * MB));
        tokio::time::advance(Duration::from_secs(1)).await;
        let s = agg.push(&layer(A, Some(64 * MB), 100 * MB));
        assert!((s.bytes_per_s - 4.0 * MB as f64).abs() < 1.0, "{s:?}");
        assert_eq!(s.eta_s, Some(9));
    }

    #[tokio::test(start_paused = true)]
    async fn no_speed_before_half_a_second_and_none_when_stalled() {
        let mut agg = PullAggregator::new();
        agg.push(&layer(A, Some(0), 10 * MB));
        tokio::time::advance(Duration::from_millis(100)).await;
        let s = agg.push(&layer(A, Some(MB), 10 * MB));
        assert_eq!((s.bytes_per_s, s.eta_s), (0.0, None));

        // Stalled for longer than the window: speed 0, no ETA.
        let mut agg = PullAggregator::new();
        agg.push(&layer(A, Some(0), 10 * MB));
        for _ in 0..8 {
            tokio::time::advance(Duration::from_secs(1)).await;
            agg.push(&layer(A, Some(MB), 10 * MB));
        }
        let s = agg.push(&layer(A, Some(MB), 10 * MB));
        assert_eq!((s.bytes_per_s, s.eta_s), (0.0, None));
    }

    #[test]
    fn works_without_a_runtime_and_clamps_odd_values() {
        let mut agg = PullAggregator::new();
        // completed beyond total: the total grows to match.
        let s = agg.push(&layer(A, Some(12), 10));
        assert_eq!((s.completed, s.total), (12, 12));
        // An empty digest is a status line.
        let s = agg.push(&PullProgress {
            status: "downloading".into(),
            digest: Some(String::new()),
            total: Some(5),
            completed: Some(5),
        });
        assert_eq!(
            (s.status.as_str(), s.completed, s.total),
            ("downloading", 12, 12)
        );
    }
}
