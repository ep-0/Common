//! The request builder (DESIGN §4.7, §7.4): the only place a `ChatRequest` (and, crate-privately, an
//! `EmbedRequest`) is built. Load options and keep_alive always come from the profile.

use cb_ollama::{
    ChatRequest, EmbedRequest, KeepAlive, LoadOptions, SamplingOptions, Think, WireMessage,
};
use cb_types::{ChatMessage, ChatRole, EmbedProfile, ModelProfile, Sampling};

use crate::gate::Placement;

/// Used when a profile's keep_alive is not a finite positive duration (never `-1`, never `0`).
const FALLBACK_KEEP_ALIVE: &str = "10m";
/// The longest keep_alive sent: anything longer is effectively "forever" for §7.4's rule that an external server
/// unloads our models by itself if we crash.
const MAX_KEEP_ALIVE_SECS: f64 = 24.0 * 3600.0;

/// The ONLY builder. Load options and keep_alive (always the profile's finite value) come from the profile; sampling
/// cannot touch them. It is only ever called for a request that `gate::ModelGate::admit` returned Ready or WillLoad
/// for, so it never targets a foreign copy.
#[must_use]
pub fn build_chat(
    profile: &ModelProfile,
    msgs: &[ChatMessage],
    think: Think,
    s: &Sampling,
    format: Option<serde_json::Value>,
) -> ChatRequest {
    let messages = msgs.iter().map(wire_message).collect();
    let req = ChatRequest::new(
        profile.name.clone(),
        messages,
        think,
        &load_options(profile),
    )
    .sampling(sampling_options(s))
    .keep_alive(finite_keep_alive(&profile.keep_alive));
    match format {
        Some(schema) => req.format(schema),
        None => req,
    }
}

/// The embed request for `profile` (always on the CPU: `num_gpu: 0`; `truncate: true` from `EmbedRequest::new`).
pub(crate) fn build_embed(profile: &EmbedProfile, input: Vec<String>) -> EmbedRequest {
    EmbedRequest::new(
        profile.name.clone(),
        input,
        Some(profile.dims),
        &embed_load_options(profile),
    )
    .keep_alive(finite_keep_alive(&profile.keep_alive))
}

/// A chat profile's load-time options (fixed per profile, §7.4).
pub(crate) fn load_options(profile: &ModelProfile) -> LoadOptions {
    LoadOptions::new(
        profile.num_ctx,
        profile.num_gpu,
        profile.num_thread,
        profile.draft_num_predict,
    )
}

/// The embedder's load-time options: CPU only.
pub(crate) fn embed_load_options(profile: &EmbedProfile) -> LoadOptions {
    LoadOptions::new(profile.num_ctx, Some(0), profile.num_thread, None)
}

/// `num_gpu: 0` is a CPU load; anything else (unset included) may use the GPU.
pub(crate) fn placement(profile: &ModelProfile) -> Placement {
    if profile.num_gpu == Some(0) {
        Placement::Cpu
    } else {
        Placement::Gpu
    }
}

/// The profile's keep_alive when it is a finite positive duration of at most 24 hours (Go duration syntax such as
/// `"15m"`, `"1h30m"`, `"90s"`, or plain seconds), else `"10m"`.
pub(crate) fn finite_keep_alive(raw: &str) -> KeepAlive {
    let raw_trimmed = raw.trim();
    match parse_duration_secs(raw_trimmed) {
        // Ollama reads a string with Go's `time.ParseDuration` (a unit is required), a number as seconds.
        Some(secs) if secs > 0.0 && secs <= MAX_KEEP_ALIVE_SECS => match raw_trimmed.parse::<f64>()
        {
            Ok(n) => KeepAlive::Seconds(n),
            Err(_) => KeepAlive::Duration(raw_trimmed.to_owned()),
        },
        _ => {
            tracing::warn!(
                keep_alive = raw,
                "profile keep_alive is not a finite positive duration; using {FALLBACK_KEEP_ALIVE}"
            );
            KeepAlive::Duration(FALLBACK_KEEP_ALIVE.to_owned())
        }
    }
}

/// Seconds of a Go-style duration (`1h2m3.5s`, `500ms`, `-1m`) or a plain number of seconds. `None` if unparseable.
pub(crate) fn parse_duration_secs(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(n) = s.parse::<f64>() {
        return n.is_finite().then_some(n);
    }
    let (sign, mut rest) = match s.strip_prefix('-') {
        Some(r) => (-1.0, r),
        None => (1.0, s.strip_prefix('+').unwrap_or(s)),
    };
    let mut total = 0.0;
    while !rest.is_empty() {
        let num_len = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        if num_len == 0 {
            return None;
        }
        let value: f64 = rest[..num_len].parse().ok()?;
        rest = &rest[num_len..];
        let unit_len = rest
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(rest.len());
        let scale = match &rest[..unit_len] {
            "h" => 3600.0,
            "m" => 60.0,
            "s" => 1.0,
            "ms" => 1e-3,
            "us" | "µs" | "μs" => 1e-6,
            "ns" => 1e-9,
            _ => return None,
        };
        total += value * scale;
        rest = &rest[unit_len..];
    }
    Some(sign * total)
}

fn wire_message(m: &ChatMessage) -> WireMessage {
    let role = match m.role {
        ChatRole::System => "system",
        ChatRole::User => "user",
        ChatRole::Assistant => "assistant",
    };
    WireMessage {
        role: role.to_owned(),
        content: m.content.clone(),
    }
}

fn sampling_options(s: &Sampling) -> SamplingOptions {
    SamplingOptions {
        temperature: Some(s.temperature),
        top_p: Some(s.top_p),
        top_k: Some(s.top_k),
        min_p: Some(s.min_p),
        presence_penalty: Some(s.presence_penalty),
        frequency_penalty: None,
        repeat_penalty: Some(s.repeat_penalty),
        repeat_last_n: Some(s.repeat_last_n),
        seed: s.seed,
        num_predict: Some(s.num_predict),
        stop: (!s.stop.is_empty()).then(|| s.stop.clone()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sampling() -> Sampling {
        Sampling {
            temperature: 0.25,
            top_p: 0.75,
            top_k: 20,
            min_p: 0.0,
            presence_penalty: 0.0,
            repeat_penalty: 1.0,
            repeat_last_n: 64,
            num_predict: 450,
            seed: None,
            stop: vec![],
        }
    }

    #[test]
    fn golden_chat_request_takes_load_options_and_keep_alive_from_the_profile() {
        let profile = ModelProfile::recommended_fast();
        let req = build_chat(
            &profile,
            &[
                ChatMessage::system("You index entries. Answer with JSON."),
                ChatMessage::user("<entry>x</entry>"),
            ],
            Think::Bool(false),
            &sampling(),
            Some(json!({"type": "object"})),
        );
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(
            v,
            json!({
                "model": "qwen3.5:4b",
                "messages": [
                    {"role": "system", "content": "You index entries. Answer with JSON."},
                    {"role": "user", "content": "<entry>x</entry>"}
                ],
                "stream": true,
                "think": false,
                "format": {"type": "object"},
                "options": {
                    "num_ctx": 8192, "num_gpu": 0, "num_thread": 8,
                    "temperature": 0.25, "top_p": 0.75, "top_k": 20, "min_p": 0.0, "presence_penalty": 0.0,
                    "repeat_penalty": 1.0, "repeat_last_n": 64, "num_predict": 450
                },
                "keep_alive": "10m",
                "truncate": false,
                "shift": false
            })
        );
        assert_eq!(req.load_options(), &load_options(&profile));
    }

    #[test]
    fn deep_profile_keeps_draft_num_predict_and_never_sets_num_gpu() {
        let deep = ModelProfile::recommended_deep();
        let mut s = sampling();
        s.stop = vec!["</x>".into()];
        s.seed = Some(7);
        let v = serde_json::to_value(build_chat(&deep, &[], Think::Bool(true), &s, None)).unwrap();
        assert_eq!(v["options"]["draft_num_predict"], 0);
        assert_eq!(v["options"]["num_ctx"], 8192);
        assert!(v["options"].get("num_gpu").is_none());
        assert!(v["options"].get("num_thread").is_none());
        assert_eq!(v["options"]["stop"], json!(["</x>"]));
        assert_eq!(v["options"]["seed"], 7);
        assert_eq!(v["think"], true);
        assert!(v.get("format").is_none());
        assert_eq!(v["keep_alive"], "10m");
        assert_eq!(placement(&deep), Placement::Gpu);
        assert_eq!(placement(&ModelProfile::recommended_fast()), Placement::Cpu);
    }

    #[test]
    fn embed_request_is_cpu_only_with_truncate_and_finite_keep_alive() {
        let v = serde_json::to_value(build_embed(&EmbedProfile::recommended(), vec!["a".into()]))
            .unwrap();
        assert_eq!(
            v,
            json!({
                "model": "qwen3-embedding:0.6b",
                "input": ["a"],
                "dimensions": 512,
                "truncate": true,
                "options": {"num_ctx": 2048, "num_gpu": 0, "num_thread": 4},
                "keep_alive": "30m"
            })
        );
    }

    #[test]
    fn keep_alive_is_always_finite() {
        let ka = |s: &str| finite_keep_alive(s);
        assert_eq!(ka("15m"), KeepAlive::Duration("15m".into()));
        assert_eq!(ka(" 1h30m "), KeepAlive::Duration("1h30m".into()));
        assert_eq!(ka("600"), KeepAlive::Seconds(600.0));
        for bad in ["-1", "-1m", "0", "0s", "", "forever", "48h", "1e9"] {
            assert_eq!(ka(bad), KeepAlive::Duration("10m".into()), "{bad}");
        }
        assert_eq!(parse_duration_secs("1h2m3.5s"), Some(3723.5));
        assert_eq!(parse_duration_secs("500ms"), Some(0.5));
        assert_eq!(parse_duration_secs("-5m"), Some(-300.0));
        assert_eq!(parse_duration_secs("5x"), None);
        assert_eq!(parse_duration_secs("m"), None);
    }
}
