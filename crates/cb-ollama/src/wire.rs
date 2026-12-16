//! Request types. Load-time options are mandatory by construction: [`ChatRequest`] and [`EmbedRequest`] have private
//! fields and a single constructor that takes a [`LoadOptions`], which in turn is only built from a model profile.

use serde::Serialize;

/// The `think` field, always sent explicitly (`think:false` for every JSON task, §7.2). Only values listed in
/// `/api/show`'s `thinking.values` are sent: booleans for qwen3.5 and qwen3.6, levels for models that list them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Think {
    Bool(bool),
    Level(String),
}

/// The `keep_alive` field: seconds as a number, or a Go duration string ("15m"). Our values are always finite and above
/// zero (§7.4): chat, embed and load requests carrying a zero keep-alive (which makes Ollama unload the model), a
/// negative one (keep it forever) or one that is not a finite duration are refused before anything is sent. Unloading
/// is [`OllamaClient::unload`](crate::OllamaClient::unload), which only `cb_llm::gate` calls.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum KeepAlive {
    Seconds(f64),
    Duration(String),
}

/// The longest duration Go represents (`i64::MAX` nanoseconds), in seconds. Ollama keeps `keep_alive` in a Go
/// `time.Duration`, so a longer value does not survive the trip.
const GO_MAX_DURATION_SECS: f64 = 9_223_372_036.854_775;

/// The shortest keep-alive Ollama does not read as "unload now": one nanosecond. It converts a number of seconds with
/// `time.Duration(secs * 1e9)` (truncating) and parses a string with `time.ParseDuration` (also whole nanoseconds), then
/// unloads when the result is exactly 0.
const ONE_NANOSECOND: f64 = 1e-9;

impl KeepAlive {
    /// `Err(reason)` unless Ollama reads this value as a finite keep-alive above zero (§7.4).
    pub(crate) fn check(&self) -> Result<(), String> {
        let secs = match self {
            Self::Seconds(s) => *s,
            Self::Duration(d) => parse_go_duration(d)
                .ok_or_else(|| format!("keep_alive {d:?} is not a Go duration"))?,
        };
        let shown = match self {
            Self::Seconds(s) => s.to_string(),
            Self::Duration(d) => format!("{d:?}"),
        };
        if secs.is_nan() {
            Err("keep_alive is not a number".to_owned())
        } else if secs < 0.0 {
            Err(format!(
                "keep_alive {shown} is negative, which keeps the model loaded forever"
            ))
        } else if secs < ONE_NANOSECOND {
            Err(format!("keep_alive {shown} would unload the model"))
        } else if secs > GO_MAX_DURATION_SECS {
            Err(format!("keep_alive {shown} is not a finite duration"))
        } else {
            Ok(())
        }
    }
}

/// Go's `time.ParseDuration`, in seconds (negative allowed): `[-+]?([0-9]*(\.[0-9]*)?[a-z]+)+` or a bare `0`, with the
/// units `ns`, `us` (also `µs`, `μs`), `ms`, `s`, `m` and `h`. `None` when Go would reject it, including a total beyond
/// `i64::MAX` nanoseconds.
fn parse_go_duration(input: &str) -> Option<f64> {
    let (negative, mut rest) = match input.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, input.strip_prefix('+').unwrap_or(input)),
    };
    if rest == "0" {
        return Some(0.0);
    }
    if rest.is_empty() {
        return None;
    }
    let mut total = 0.0_f64;
    while !rest.is_empty() {
        let number_len = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let (number, tail) = rest.split_at(number_len);
        // At least one digit, at most one dot ("5", "5.", ".5", "1.5").
        if !number.bytes().any(|b| b.is_ascii_digit()) || number.matches('.').count() > 1 {
            return None;
        }
        let value: f64 = number.parse().ok()?;
        let unit_len = tail
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(tail.len());
        let (unit, tail) = tail.split_at(unit_len);
        let scale = match unit {
            "ns" => 1e-9,
            "us" | "\u{b5}s" | "\u{3bc}s" => 1e-6,
            "ms" => 1e-3,
            "s" => 1.0,
            "m" => 60.0,
            "h" => 3600.0,
            _ => return None,
        };
        total += value * scale;
        if !total.is_finite() || total > GO_MAX_DURATION_SECS {
            return None;
        }
        rest = tail;
    }
    Some(if negative { -total } else { total })
}

/// Load-time options. Only constructible from a profile; identical on every request for a model between two unloads
/// of it (a change makes Ollama reload the model, §7.4). Serialized flattened into `options`; `None` fields are omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoadOptions {
    num_ctx: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_gpu: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_thread: Option<u32>,
    /// Deep only: 0, or qwen3.6:35b-a3b fails to load.
    #[serde(skip_serializing_if = "Option::is_none")]
    draft_num_predict: Option<i32>,
}

impl LoadOptions {
    /// Load options of one profile (`ModelProfile` / `EmbedProfile` in cb-types; `cb_llm::build_chat` is the caller).
    pub fn new(
        num_ctx: u32,
        num_gpu: Option<i32>,
        num_thread: Option<u32>,
        draft_num_predict: Option<i32>,
    ) -> Self {
        Self {
            num_ctx,
            num_gpu,
            num_thread,
            draft_num_predict,
        }
    }

    /// The context length every request to this model carries.
    pub fn num_ctx(&self) -> u32 {
        self.num_ctx
    }

    /// `Err(reason)` for options no profile has: `num_ctx` 0 would overflow every prompt, or make Ollama fall back to
    /// its own default and reload the model with options other than the profile's (§7.4). Checked when a request is
    /// sent (the constructor's signature is frozen and cannot reject it).
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.num_ctx == 0 {
            Err("num_ctx 0 (every request carries the profile's context length)".to_owned())
        } else {
            Ok(())
        }
    }
}

/// Per-request sampling options (mirrors `cb_types::Sampling`). They cannot touch load options: the two are separate
/// types, flattened side by side into `options`. `None` fields are omitted, so Ollama's (or the Modelfile's) value applies.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SamplingOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_p: Option<f32>,
    /// Acts only within `repeat_last_n`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presence_penalty: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frequency_penalty: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_penalty: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_last_n: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<i64>,
    /// Includes thinking tokens: a small budget with thinking on can end with `done_reason: "length"` and no content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num_predict: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<Vec<String>>,
}

/// One chat message on the wire. Thinking is never sent back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WireMessage {
    pub role: String,
    pub content: String,
}

/// The `options` object: load options and sampling options flattened together.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct WireOptions {
    #[serde(flatten)]
    load: LoadOptions,
    #[serde(flatten)]
    sampling: SamplingOptions,
}

impl WireOptions {
    fn new(load: &LoadOptions) -> Self {
        Self {
            load: load.clone(),
            sampling: SamplingOptions::default(),
        }
    }
}

/// Ollama's own default keep-alive, used until the caller sets the profile's value with `keep_alive(..)`.
fn default_keep_alive() -> KeepAlive {
    KeepAlive::Duration("5m".to_owned())
}

/// `POST /api/chat`. `think`, `options.num_ctx`, `truncate:false` and `shift:false` are mandatory at the type level:
/// the only constructor takes them, fields are private, and serialization always writes them.
///
/// ```
/// use cb_ollama::{ChatRequest, LoadOptions, Think, WireMessage};
///
/// let load = LoadOptions::new(8192, Some(0), Some(8), None);
/// let msg = WireMessage { role: "user".into(), content: "Hi".into() };
/// let req = ChatRequest::new("qwen3.5:4b", vec![msg], Think::Bool(false), &load);
/// let json = serde_json::to_value(&req).unwrap();
/// assert_eq!(json["think"], false);
/// assert_eq!(json["options"]["num_ctx"], 8192);
/// assert_eq!((&json["truncate"], &json["shift"]), (&false.into(), &false.into()));
/// ```
///
/// A request cannot be built without `think` and the load options (the compile-fail cases below are doc tests):
///
/// ```compile_fail,E0061
/// // No `think`: the constructor takes it.
/// let load = cb_ollama::LoadOptions::new(8192, None, None, None);
/// let _ = cb_ollama::ChatRequest::new("m", Vec::new(), &load);
/// ```
///
/// ```compile_fail,E0061
/// // No load options (so no `num_ctx`).
/// let _ = cb_ollama::ChatRequest::new("m", Vec::new(), cb_ollama::Think::Bool(false));
/// ```
///
/// ```compile_fail,E0061
/// // `LoadOptions` has no constructor without `num_ctx`.
/// let load = cb_ollama::LoadOptions::new(None, None, None);
/// ```
///
/// ```compile_fail,E0599
/// // No `Default` for the request or its load options.
/// let _ = cb_ollama::LoadOptions::default();
/// ```
///
/// ```compile_fail,E0599
/// let _ = cb_ollama::ChatRequest::default();
/// ```
///
/// ```compile_fail,E0451
/// // Fields are private: no struct literal, so no request without `think`, `truncate` or `shift`.
/// let _ = cb_ollama::ChatRequest { model: String::new(), messages: Vec::new(), stream: true,
///     think: cb_ollama::Think::Bool(false), format: None, options: todo!(),
///     keep_alive: cb_ollama::KeepAlive::Seconds(60.0), truncate: false, shift: false };
/// ```
///
/// ```compile_fail,E0616
/// // `truncate` and `shift` cannot be switched back on after construction.
/// let load = cb_ollama::LoadOptions::new(8192, None, None, None);
/// let mut req = cb_ollama::ChatRequest::new("m", Vec::new(), cb_ollama::Think::Bool(false), &load);
/// req.truncate = true;
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatRequest {
    model: String,
    messages: Vec<WireMessage>,
    stream: bool,
    think: Think,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<serde_json::Value>,
    options: WireOptions,
    keep_alive: KeepAlive,
    truncate: bool,
    shift: bool,
}

impl ChatRequest {
    /// A streaming chat request: `stream=true`, `truncate=false`, `shift=false`, default sampling, no `format`, and
    /// Ollama's default keep-alive until [`ChatRequest::keep_alive`] sets the profile's finite value.
    pub fn new(
        model: impl Into<String>,
        messages: Vec<WireMessage>,
        think: Think,
        load: &LoadOptions,
    ) -> Self {
        Self {
            model: model.into(),
            messages,
            stream: true,
            think,
            format: None,
            options: WireOptions::new(load),
            keep_alive: default_keep_alive(),
            truncate: false,
            shift: false,
        }
    }

    /// Structured output: a JSON schema (or `"json"`).
    pub fn format(mut self, schema: serde_json::Value) -> Self {
        self.format = Some(schema);
        self
    }

    /// Replaces the sampling options; the load options are untouched.
    pub fn sampling(mut self, s: SamplingOptions) -> Self {
        self.options.sampling = s;
        self
    }

    pub fn keep_alive(mut self, k: KeepAlive) -> Self {
        self.keep_alive = k;
        self
    }

    /// Read by invariant tests.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Read by invariant tests.
    pub fn load_options(&self) -> &LoadOptions {
        &self.options.load
    }

    /// `Err(reason)` when this request must not be sent (§7.4, §0.6): no messages (Ollama answers a load-only request,
    /// which goes through `OllamaClient::load` and its lifecycle-gate guard instead), `num_ctx` 0, or a keep-alive
    /// that unloads the model, keeps it forever or is not a finite duration.
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.messages.is_empty() {
            return Err(format!(
                "a chat with {} without messages only loads or unloads the model",
                self.model
            ));
        }
        self.options.load.check()?;
        self.keep_alive.check()
    }
}

/// `POST /api/embed`. `truncate:true` always (inputs longer than `num_ctx` are cut server-side); callers chunk
/// documents over 1,500 words. Vectors come back L2-normalized.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EmbedRequest {
    model: String,
    input: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dimensions: Option<u32>,
    truncate: bool,
    options: WireOptions,
    keep_alive: KeepAlive,
}

impl EmbedRequest {
    /// An embed request with `truncate=true` and Ollama's default keep-alive until [`EmbedRequest::keep_alive`] sets
    /// the embed profile's finite value.
    pub fn new(
        model: impl Into<String>,
        input: Vec<String>,
        dimensions: Option<u32>,
        load: &LoadOptions,
    ) -> Self {
        Self {
            model: model.into(),
            input,
            dimensions,
            truncate: true,
            options: WireOptions::new(load),
            keep_alive: default_keep_alive(),
        }
    }

    /// Additive (not in §4.5): the embed profile's finite keep-alive (§7.4), mirroring [`ChatRequest::keep_alive`].
    pub fn keep_alive(mut self, k: KeepAlive) -> Self {
        self.keep_alive = k;
        self
    }

    /// Additive (not in §4.5): read by the lifecycle gate and invariant tests, mirroring [`ChatRequest::model`].
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Additive (not in §4.5): read by the lifecycle gate and invariant tests, mirroring [`ChatRequest::load_options`].
    pub fn load_options(&self) -> &LoadOptions {
        &self.options.load
    }

    /// How many vectors the reply must carry.
    pub(crate) fn input_count(&self) -> usize {
        self.input.len()
    }

    /// The requested vector length, if any (sizes the reply limit).
    pub(crate) fn dimensions(&self) -> Option<u32> {
        self.dimensions
    }

    /// `Err(reason)` for `num_ctx` 0 or a keep-alive that unloads the model, keeps it forever or is not a finite
    /// duration (§7.4). An empty input list is allowed: [`OllamaClient::embed`](crate::OllamaClient::embed) answers it
    /// without sending anything.
    pub(crate) fn check(&self) -> Result<(), String> {
        self.options.load.check()?;
        self.keep_alive.check()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_durations_parse_like_go() {
        let cases: &[(&str, Option<f64>)] = &[
            ("0", Some(0.0)),
            ("-0", Some(0.0)),
            ("+0", Some(0.0)),
            ("0s", Some(0.0)),
            ("15m", Some(900.0)),
            ("30m", Some(1800.0)),
            ("1h30m", Some(5400.0)),
            ("1h30m15.5s", Some(5415.5)),
            ("-1", None),
            ("-1m", Some(-60.0)),
            ("-1s", Some(-1.0)),
            ("+5s", Some(5.0)),
            ("5.s", Some(5.0)),
            (".5s", Some(0.5)),
            ("500ms", Some(0.5)),
            ("2us", Some(2e-6)),
            ("2\u{b5}s", Some(2e-6)),
            ("2\u{3bc}s", Some(2e-6)),
            ("3ns", Some(3e-9)),
            ("", None),
            ("-", None),
            ("s", None),
            (".s", None),
            ("1.2.3s", None),
            ("10", None),
            ("abc", None),
            ("5 m", None),
            ("5d", None),
            ("1M", None),
            ("3000000h", None),
        ];
        for (input, want) in cases {
            let got = parse_go_duration(input);
            match (got, want) {
                (Some(g), Some(w)) => assert!((g - w).abs() < 1e-12, "{input:?}: {g} != {w}"),
                (None, None) => {}
                _ => panic!("{input:?}: got {got:?}, want {want:?}"),
            }
        }
    }

    #[test]
    fn only_finite_positive_keep_alives_pass() {
        let ok = [
            KeepAlive::Duration("15m".into()),
            KeepAlive::Duration("10m".into()),
            KeepAlive::Duration("30m".into()),
            KeepAlive::Duration("1ns".into()),
            KeepAlive::Duration("500ms".into()),
            KeepAlive::Seconds(1800.0),
            KeepAlive::Seconds(0.5),
            KeepAlive::Seconds(1e-9),
        ];
        for k in ok {
            assert_eq!(k.check(), Ok(()), "{k:?}");
        }
        let refused = [
            (KeepAlive::Seconds(0.0), "unload"),
            (KeepAlive::Seconds(-0.0), "unload"),
            (KeepAlive::Seconds(1e-10), "unload"),
            (KeepAlive::Duration("0".into()), "unload"),
            (KeepAlive::Duration("0s".into()), "unload"),
            (KeepAlive::Duration("0.5ns".into()), "unload"),
            (KeepAlive::Seconds(-1.0), "forever"),
            (KeepAlive::Duration("-1m".into()), "forever"),
            (KeepAlive::Seconds(f64::NEG_INFINITY), "forever"),
            (KeepAlive::Seconds(f64::NAN), "not a number"),
            (KeepAlive::Seconds(f64::INFINITY), "not a finite duration"),
            (KeepAlive::Seconds(1e12), "not a finite duration"),
            (KeepAlive::Duration("-1".into()), "not a Go duration"),
            (KeepAlive::Duration("abc".into()), "not a Go duration"),
            (KeepAlive::Duration(String::new()), "not a Go duration"),
        ];
        for (k, why) in refused {
            let err = k.check().unwrap_err();
            assert!(err.contains(why), "{k:?}: {err}");
        }
    }

    #[test]
    fn requests_that_must_not_be_sent() {
        let load = LoadOptions::new(8192, Some(0), Some(8), None);
        let msg = || WireMessage {
            role: "user".into(),
            content: "hi".into(),
        };
        let chat = |messages, load: &LoadOptions| {
            ChatRequest::new("qwen3.5:4b", messages, Think::Bool(false), load)
        };
        // The default keep-alive ("5m") and the profile's values pass.
        assert_eq!(chat(vec![msg()], &load).check(), Ok(()));
        assert_eq!(
            chat(vec![msg()], &load)
                .keep_alive(KeepAlive::Duration("10m".into()))
                .check(),
            Ok(())
        );
        assert!(
            chat(Vec::new(), &load)
                .check()
                .unwrap_err()
                .contains("without messages")
        );
        let zero_ctx = LoadOptions::new(0, None, None, None);
        assert!(
            chat(vec![msg()], &zero_ctx)
                .check()
                .unwrap_err()
                .contains("num_ctx 0")
        );
        assert!(
            chat(vec![msg()], &load)
                .keep_alive(KeepAlive::Seconds(0.0))
                .check()
                .unwrap_err()
                .contains("unload")
        );

        let embed =
            |input: Vec<String>, load: &LoadOptions| EmbedRequest::new("e", input, None, load);
        assert_eq!(embed(vec!["a".into()], &load).check(), Ok(()));
        assert_eq!(embed(Vec::new(), &load).check(), Ok(()));
        assert!(embed(vec!["a".into()], &zero_ctx).check().is_err());
        assert!(
            embed(vec!["a".into()], &load)
                .keep_alive(KeepAlive::Duration("-1m".into()))
                .check()
                .unwrap_err()
                .contains("forever")
        );
    }
}
