//! Decoded replies: chat stream deltas with Ollama's own metrics, `/api/tags`, `/api/ps`, `/api/show` and `/api/pull`.

use std::pin::Pin;
use std::time::Duration;

use crate::OllamaError;

/// Why a generation ended (`done_reason`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoneReason {
    Stop,
    /// `num_predict` reached (thinking tokens count): the content may be cut off or empty.
    Length,
    /// An empty-messages chat finished loading the model.
    Load,
    /// A `keep_alive: 0` request finished unloading the model.
    Unload,
    Other(String),
}

/// Ollama's counters from the final `done` line. Every field is `omitempty` on the wire; durations are nanoseconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawMetrics {
    pub total_duration: Option<u64>,
    pub load_duration: Option<u64>,
    pub prompt_eval_count: Option<u32>,
    pub prompt_eval_cached_count: Option<u32>,
    pub prompt_eval_duration: Option<u64>,
    pub eval_count: Option<u32>,
    pub eval_duration: Option<u64>,
}

/// One decoded item of a chat stream. `Done` is always the last item of a stream that completed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatDelta {
    Thinking(String),
    Content(String),
    Done {
        reason: DoneReason,
        metrics: RawMetrics,
    },
}

/// A chat stream: deltas, then `Done`, or an error (`StreamError`, `Incomplete`, `Cancelled`, ...). Dropping it drops
/// the connection, which makes Ollama abort the request.
pub type ChatStream = Pin<Box<dyn futures::Stream<Item = Result<ChatDelta, OllamaError>> + Send>>;

/// One installed model (`/api/tags`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub name: String,
    pub digest: String,
    pub size: u64,
    pub family: String,
    pub parameter_size: String,
    pub quantization: String,
    pub context_length: Option<u32>,
    pub capabilities: Vec<String>,
}

/// One resident model (`/api/ps`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningModel {
    pub name: String,
    pub size: u64,
    pub size_vram: u64,
    pub context_length: u32,
    /// As Ollama sends it: 7 fractional digits and the server's local offset; a far-future date means keep_alive -1.
    pub expires_at: String,
}

impl RunningModel {
    /// `size_vram / size`, the share of the model on the GPU (0 when `size` is 0).
    pub fn vram_ratio(&self) -> f32 {
        if self.size == 0 {
            0.0
        } else {
            self.size_vram as f32 / self.size as f32
        }
    }

    /// Lenient parse of `expires_at` (7 fractional digits, local offset). `None` = unparseable; a date more than a year
    /// ahead means keep_alive -1 ([`Expiry::Never`]). Used by the lifecycle gate to decide how long background work
    /// defers.
    ///
    /// Accepted: RFC 3339 / ISO 8601 instants with any number of fractional digits (Go's `RFC3339Nano` trims
    /// trailing zeros; more than 9 digits are cut to nanoseconds), a `Z` or numeric offset, and a space or `t` in
    /// place of `T`. A date in the past (including Go's zero time `0001-01-01T00:00:00Z`) is `In(0)`.
    pub fn remaining(&self, now: jiff::Timestamp) -> Option<Expiry> {
        let expires = parse_instant(&self.expires_at)?;
        let left = expires.duration_since(now);
        if left > NEVER_AFTER {
            Some(Expiry::Never)
        } else if left.is_negative() {
            Some(Expiry::In(Duration::ZERO))
        } else {
            Some(Expiry::In(left.unsigned_abs()))
        }
    }
}

/// An expiry further ahead than this means keep_alive -1 (Ollama shows a date about 292 years ahead).
const NEVER_AFTER: jiff::SignedDuration = jiff::SignedDuration::from_hours(365 * 24);

/// Parses an Ollama timestamp leniently (see [`RunningModel::remaining`]).
fn parse_instant(raw: &str) -> Option<jiff::Timestamp> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(t) = s.parse::<jiff::Timestamp>() {
        return Some(t);
    }
    // More than nine fractional digits: keep the first nine.
    let dot = s.find('.')?;
    let digits = s[dot + 1..].bytes().take_while(u8::is_ascii_digit).count();
    if digits <= 9 {
        return None;
    }
    let mut cut = String::with_capacity(s.len());
    cut.push_str(&s[..dot + 10]);
    cut.push_str(&s[dot + 1 + digits..]);
    cut.parse::<jiff::Timestamp>().ok()
}

/// How long a resident model stays loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    /// keep_alive -1: loaded until someone unloads it.
    Never,
    /// Expires after this long (zero if already past).
    In(Duration),
}

/// The parts of `/api/show` the app reads (cached by digest, §7.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowInfo {
    pub capabilities: Vec<String>,
    /// `thinking.values`: only these are ever sent as `think`.
    pub thinking_values: Vec<serde_json::Value>,
    pub thinking_default: Option<serde_json::Value>,
    pub parameters: String,
    pub requires: Option<String>,
    pub context_length: Option<u32>,
    pub embedding_length: Option<u32>,
}

/// One `/api/pull` progress line (per layer digest).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullProgress {
    pub status: String,
    pub digest: Option<String>,
    pub total: Option<u64>,
    pub completed: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(expires_at: &str) -> RunningModel {
        RunningModel {
            name: "qwen3.5:4b".into(),
            size: 3_071_289_588,
            size_vram: 3_071_289_588,
            context_length: 2048,
            expires_at: expires_at.into(),
        }
    }

    fn now() -> jiff::Timestamp {
        // 2026-12-16T01:33:13Z = 2026-12-15T19:33:13-06:00
        "2026-12-16T01:33:13Z".parse().unwrap()
    }

    #[test]
    fn vram_ratio_is_the_gpu_share() {
        let mut m = running("");
        assert!((m.vram_ratio() - 1.0).abs() < f32::EPSILON);
        m.size = 6_690_000_000;
        m.size_vram = 5_599_530_000;
        assert!((m.vram_ratio() - 0.837).abs() < 0.001);
        m.size_vram = 0;
        assert!(m.vram_ratio().abs() < f32::EPSILON);
        m.size = 0;
        assert!(m.vram_ratio().abs() < f32::EPSILON, "0 when size is 0");
    }

    #[test]
    fn remaining_parses_ollamas_local_offset_format() {
        // The observed shape: 7 fractional digits, local offset; 10 minutes after `now`.
        let m = running("2026-12-15T19:43:13.3796192-06:00");
        let Some(Expiry::In(d)) = m.remaining(now()) else {
            panic!("{:?}", m.remaining(now()));
        };
        assert_eq!(d, Duration::new(600, 379_619_200));

        let cases = [
            (
                "2026-12-16T01:38:13Z",
                Some(Expiry::In(Duration::from_secs(300))),
            ),
            (
                "2026-12-16T01:38:13.5Z",
                Some(Expiry::In(Duration::from_millis(300_500))),
            ),
            (
                "2026-12-16 01:38:13Z",
                Some(Expiry::In(Duration::from_secs(300))),
            ),
            (
                "  2026-12-16T03:38:13+02:00  ",
                Some(Expiry::In(Duration::from_secs(300))),
            ),
            (
                "2026-12-16T01:38:13.12345678912Z",
                Some(Expiry::In(Duration::new(300, 123_456_789))),
            ),
            // Already past, and Go's zero time.
            ("2026-12-16T01:00:00Z", Some(Expiry::In(Duration::ZERO))),
            ("0001-01-01T00:00:00Z", Some(Expiry::In(Duration::ZERO))),
            // keep_alive -1: about 292 years ahead.
            ("2318-12-15T19:43:13.3796192-06:00", Some(Expiry::Never)),
            ("2027-12-17T01:33:13Z", Some(Expiry::Never)),
            (
                "2027-12-15T01:33:13Z",
                Some(Expiry::In(Duration::from_secs(364 * 86_400))),
            ),
            // Unparseable.
            ("", None),
            ("soon", None),
            ("2026-12-16T01:38:13", None),
            ("2026-13-16T01:38:13Z", None),
            ("2026-12-16T01:38:13.Z", None),
        ];
        for (raw, want) in cases {
            assert_eq!(running(raw).remaining(now()), want, "{raw:?}");
        }
    }
}
