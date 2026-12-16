//! Small, pure helpers shared by the fakes and the invariant checkers: Ollama's `keep_alive` grammar, its timestamp
//! formats, a stable hash for deterministic fake data, and the token heuristics FakeOllama uses for its metrics.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use serde_json::Value;

/// A parsed Ollama `keep_alive` (api.Duration): a JSON number is seconds, a string is a Go duration, and any negative
/// value means "keep loaded forever".
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum KeepAlive {
    /// A negative value: the model never expires (`expires_at` is a far-future date).
    Forever,
    /// Seconds; `0` unloads the model once the request is done.
    Secs(f64),
}

impl KeepAlive {
    /// `keep_alive: 0` (or `"0s"`, `"0m"`, ...): the request unloads the model. Ollama 0.40.22's chat and generate
    /// handlers test `req.KeepAlive.Duration == 0`, a whole number of nanoseconds (a JSON number is converted with
    /// `time.Duration(t * float64(time.Second))`, which truncates), so only values below one nanosecond count;
    /// `"500ms"` is a load that expires half a second after the request ends.
    pub(crate) fn is_unload(self) -> bool {
        matches!(self, KeepAlive::Secs(s) if (0.0..1e-9).contains(&s))
    }

    /// How long the model stays resident after the request; `None` = forever.
    pub(crate) fn duration(self) -> Option<Duration> {
        match self {
            KeepAlive::Forever => None,
            KeepAlive::Secs(s) => Duration::try_from_secs_f64(s).ok(),
        }
    }
}

/// Parses a `keep_alive` value the way Ollama's `api.Duration::UnmarshalJSON` does. `Null` means "absent" (the server
/// default applies), which the caller handles, so it is reported as `Ok(None)`.
pub(crate) fn parse_keep_alive(v: &Value) -> Result<Option<KeepAlive>, String> {
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => {
            let secs = n.as_f64().ok_or_else(|| format!("invalid duration {n}"))?;
            Ok(Some(if secs < 0.0 {
                KeepAlive::Forever
            } else {
                KeepAlive::Secs(secs)
            }))
        }
        Value::String(s) => {
            let secs = parse_go_duration(s)?;
            Ok(Some(if secs < 0.0 {
                KeepAlive::Forever
            } else {
                KeepAlive::Secs(secs)
            }))
        }
        _ => Err("invalid duration".to_owned()),
    }
}

/// The largest duration Go represents: `i64::MAX` nanoseconds (about 2562047h47m), in seconds.
const GO_MAX_DURATION_SECS: f64 = 9_223_372_036.854_775;

/// Go's `time.ParseDuration`, returning seconds: `[-+]?([0-9]*(\.[0-9]*)?[a-z]+)+`, or a bare `0`. Units are `ns`,
/// `us` (also `µs`, `μs`), `ms`, `s`, `m` and `h`. Error texts mirror Go's, including `invalid duration` for a total
/// beyond `i64::MAX` nanoseconds (checked in floating point, so within a microsecond of the limit it is approximate).
pub(crate) fn parse_go_duration(input: &str) -> Result<f64, String> {
    let invalid = || format!("time: invalid duration \"{input}\"");
    let (neg, mut rest) = match input.as_bytes().first() {
        Some(b'-') => (true, &input[1..]),
        Some(b'+') => (false, &input[1..]),
        _ => (false, input),
    };
    if rest == "0" {
        return Ok(0.0);
    }
    if rest.is_empty() {
        return Err(invalid());
    }
    let mut total = 0.0_f64;
    while !rest.is_empty() {
        // The number: digits, optionally a dot and more digits; at least one digit overall.
        let num_len = rest
            .char_indices()
            .find(|(_, c)| !(c.is_ascii_digit() || *c == '.'))
            .map_or(rest.len(), |(i, _)| i);
        let number = &rest[..num_len];
        if number.is_empty() || number == "." || number.matches('.').count() > 1 {
            return Err(invalid());
        }
        let value: f64 = number.parse().map_err(|_| invalid())?;
        rest = &rest[num_len..];
        // The unit: everything up to the next digit or dot.
        let unit_len = rest
            .char_indices()
            .find(|(_, c)| c.is_ascii_digit() || *c == '.')
            .map_or(rest.len(), |(i, _)| i);
        let unit = &rest[..unit_len];
        if unit.is_empty() {
            return Err(format!("time: missing unit in duration \"{input}\""));
        }
        let scale = match unit {
            "ns" => 1e-9,
            "us" | "\u{b5}s" | "\u{3bc}s" => 1e-6,
            "ms" => 1e-3,
            "s" => 1.0,
            "m" => 60.0,
            "h" => 3600.0,
            other => {
                return Err(format!(
                    "time: unknown unit \"{other}\" in duration \"{input}\""
                ));
            }
        };
        total += value * scale;
        if !total.is_finite() || total > GO_MAX_DURATION_SECS {
            return Err(invalid());
        }
        rest = &rest[unit_len..];
    }
    Ok(if neg { -total } else { total })
}

/// Ollama's default `num_ctx` on the target PC (VRAM-based default for 8 GiB).
pub(crate) const DEFAULT_NUM_CTX: u32 = 4096;

/// The load-time options of a request, with Ollama's defaults filled in (api.DefaultOptions), so an absent option and
/// its default compare equal exactly like the server's reload check. FakeOllama reloads on a difference, and
/// `assert_ollama_invariants` compares the same normalized values, so the two always agree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoadOpts {
    pub num_ctx: u32,
    pub num_gpu: i64,
    pub num_thread: i64,
    pub draft_num_predict: i64,
}

impl LoadOpts {
    /// The option names, in the order of [`LoadOpts::values`].
    pub(crate) const KEYS: [&'static str; 4] =
        ["num_ctx", "num_gpu", "num_thread", "draft_num_predict"];

    pub(crate) fn from_options(options: Option<&Value>) -> Self {
        // `as` saturates: out-of-range JSON numbers clamp into the option types.
        let get = |key: &str| as_number(options.and_then(|o| o.get(key)));
        Self {
            num_ctx: get("num_ctx").map_or(DEFAULT_NUM_CTX, |v| {
                v.clamp(0.0, f64::from(u32::MAX)) as u32
            }),
            num_gpu: get("num_gpu").map_or(-1, |v| v as i64),
            num_thread: get("num_thread").map_or(0, |v| v as i64),
            draft_num_predict: get("draft_num_predict").map_or(4, |v| v as i64),
        }
    }

    /// The normalized values, in the order of [`LoadOpts::KEYS`].
    pub(crate) fn values(self) -> [i64; 4] {
        [
            i64::from(self.num_ctx),
            self.num_gpu,
            self.num_thread,
            self.draft_num_predict,
        ]
    }

    /// `num_gpu: 0` pins the model to the CPU; anything else lets Ollama offload to the GPU.
    pub(crate) fn on_gpu(self) -> bool {
        self.num_gpu != 0
    }
}

/// `created_at` as Ollama writes it: UTC with 7 fractional digits and `Z` (`2026-12-16T01:41:52.5463102Z`).
pub(crate) fn created_at() -> String {
    Timestamp::now()
        .strftime("%Y-%m-%dT%H:%M:%S%.7fZ")
        .to_string()
}

/// A `modified_at` / `expires_at` style timestamp in the local zone with 7 fractional digits and an offset
/// (`2026-12-15T19:43:13.3796192-06:00`), `ahead` from now. `None` = forever (Ollama shows a date about 292 years
/// ahead for a negative keep_alive).
pub(crate) fn local_time_in(ahead: Option<Duration>) -> String {
    const FOREVER: SignedDuration = SignedDuration::from_hours(292 * 8766);
    let now = ZonedDateTime::now();
    let delta = match ahead {
        Some(d) => SignedDuration::try_from(d).unwrap_or(FOREVER),
        None => FOREVER,
    };
    let at = now.checked_add(delta).unwrap_or(now);
    at.strftime("%Y-%m-%dT%H:%M:%S%.7f%:z").to_string()
}

/// 64-bit FNV-1a: a stable hash (unlike std's `RandomState`) for deterministic digests and embeddings.
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// SplitMix64: a tiny deterministic PRNG step.
pub(crate) fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A deterministic 64-hex-digit digest for `name` (fake model blobs and manifests).
pub(crate) fn digest_hex(name: &str) -> String {
    let mut state = fnv1a(name.as_bytes());
    (0..4)
        .map(|_| format!("{:016x}", splitmix64(&mut state)))
        .collect()
}

/// Ollama-ish tokenization for streaming: words with their trailing whitespace, and long words cut into pieces of at
/// most 4 characters. Concatenating the pieces gives back `text` exactly.
pub(crate) fn split_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split_inclusive(char::is_whitespace) {
        let chars: Vec<char> = word.chars().collect();
        if chars.len() <= 8 {
            out.push(word.to_owned());
        } else {
            out.extend(chars.chunks(4).map(|c| c.iter().collect::<String>()));
        }
    }
    out
}

/// The token estimate FakeOllama uses for prompts: one token per 4 characters, rounded up.
pub(crate) fn estimate_tokens(text: &str) -> u32 {
    let chars = text.chars().count();
    u32::try_from(chars.div_ceil(4)).unwrap_or(u32::MAX)
}

/// Number of leading characters `a` and `b` share.
pub(crate) fn common_prefix_chars(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// `value` as `f64` when it is a JSON number.
pub(crate) fn as_number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn go_durations_parse_like_go() {
        assert_eq!(parse_go_duration("0"), Ok(0.0));
        assert_eq!(parse_go_duration("0s"), Ok(0.0));
        assert_eq!(parse_go_duration("15m"), Ok(900.0));
        assert_eq!(parse_go_duration("1h30m"), Ok(5400.0));
        assert_eq!(parse_go_duration("1.5h"), Ok(5400.0));
        assert_eq!(parse_go_duration("500ms"), Ok(0.5));
        assert_eq!(parse_go_duration("-1m"), Ok(-60.0));
        assert_eq!(parse_go_duration("+30s"), Ok(30.0));
        assert!(
            parse_go_duration("abc")
                .unwrap_err()
                .contains("invalid duration")
        );
        assert!(
            parse_go_duration("10")
                .unwrap_err()
                .contains("missing unit")
        );
        assert!(
            parse_go_duration("10x")
                .unwrap_err()
                .contains("unknown unit")
        );
        assert!(parse_go_duration("").is_err());
        assert!(parse_go_duration("-").is_err());
        assert!(parse_go_duration("1..5s").is_err());
        // Go's limit is i64::MAX nanoseconds (2562047h47m16.854775807s).
        assert_eq!(parse_go_duration("2562047h"), Ok(2_562_047.0 * 3600.0));
        assert!(
            parse_go_duration("2562048h")
                .unwrap_err()
                .contains("invalid duration")
        );
        assert!(parse_go_duration("-2562048h").is_err());
        assert!(parse_go_duration("1e400h").is_err());
    }

    #[test]
    fn load_opts_fill_ollamas_defaults() {
        let a = LoadOpts::from_options(None);
        let b = LoadOpts::from_options(Some(
            &json!({"num_ctx": 4096, "num_gpu": -1, "num_thread": 0, "draft_num_predict": 4}),
        ));
        assert_eq!(a, b);
        assert_eq!(a.values(), [4096, -1, 0, 4]);
        assert!(a.on_gpu());
        assert!(!LoadOpts::from_options(Some(&json!({"num_gpu": 0}))).on_gpu());
    }

    #[test]
    fn keep_alive_values() {
        assert_eq!(parse_keep_alive(&json!(null)), Ok(None));
        assert_eq!(parse_keep_alive(&json!(0)), Ok(Some(KeepAlive::Secs(0.0))));
        assert_eq!(parse_keep_alive(&json!(-1)), Ok(Some(KeepAlive::Forever)));
        assert_eq!(
            parse_keep_alive(&json!("-1m")),
            Ok(Some(KeepAlive::Forever))
        );
        assert_eq!(
            parse_keep_alive(&json!("10m")),
            Ok(Some(KeepAlive::Secs(600.0)))
        );
        assert_eq!(
            parse_keep_alive(&json!(600.5)),
            Ok(Some(KeepAlive::Secs(600.5)))
        );
        assert!(parse_keep_alive(&json!(true)).is_err());
        assert!(parse_keep_alive(&json!("abc")).is_err());
        assert!(KeepAlive::Secs(0.0).is_unload());
        assert!(KeepAlive::Secs(1e-10).is_unload(), "truncates to 0 ns");
        assert!(!KeepAlive::Secs(0.5).is_unload(), "Duration != 0");
        assert!(!KeepAlive::Secs(1.0).is_unload());
        assert!(!KeepAlive::Forever.is_unload());
        assert_eq!(KeepAlive::Forever.duration(), None);
        assert_eq!(
            KeepAlive::Secs(2.0).duration(),
            Some(Duration::from_secs(2))
        );
    }

    #[test]
    fn timestamps_have_seven_fraction_digits() {
        let c = created_at();
        assert!(c.ends_with('Z'), "{c}");
        let frac = c.split('.').nth(1).unwrap_or_default();
        assert_eq!(frac.len(), 8, "{c}"); // 7 digits + 'Z'
        let local = local_time_in(Some(Duration::from_secs(600)));
        assert!(
            local.contains('.') && (local.contains('+') || local.matches('-').count() >= 3),
            "{local}"
        );
        let forever = local_time_in(None);
        let year: i32 = forever[..4].parse().unwrap_or_default();
        assert!(
            year > Timestamp::now()
                .strftime("%Y")
                .to_string()
                .parse::<i32>()
                .unwrap_or(0)
                + 200
        );
    }

    #[test]
    fn tokens_round_trip_and_estimate() {
        let text = "Hello there friend. Incomprehensibilities abound — “quoted” ünïcödé";
        let toks = split_tokens(text);
        assert_eq!(toks.concat(), text);
        assert!(toks.iter().all(|t| t.chars().count() <= 8));
        assert!(split_tokens("").is_empty());
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(common_prefix_chars("abcdef", "abcxyz"), 3);
    }

    #[test]
    fn hashes_are_stable() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        let d = digest_hex("qwen3.5:9b");
        assert_eq!(d.len(), 64);
        assert_eq!(d, digest_hex("qwen3.5:9b"));
        assert_ne!(d, digest_hex("qwen3.5:4b"));
    }
}
