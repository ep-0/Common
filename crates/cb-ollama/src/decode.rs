//! Decoding Ollama's replies into the public response types, through private wire structs (`/api/tags` nests
//! `family`, `parameter_size` and `quantization_level` under `details`), and mapping its error messages onto
//! [`OllamaError`].
//!
//! Every field is optional on the wire (Go's `omitempty`) and may be `null`; unknown fields are ignored, so newer
//! servers (for example `/api/show`'s `serving_context_length` in 0.40.22) decode unchanged.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::{
    ChatDelta, DoneReason, ModelInfo, NdjsonDecoder, OllamaError, PullProgress, RawMetrics,
    RunningModel, ShowInfo,
};

/// The longest server message carried into an error (characters).
const MAX_MESSAGE_CHARS: usize = 300;

/// `null` and a missing field both become the type's default.
fn nullable<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Decodes a reply that must be one JSON object (serde's derived structs would also accept an array).
fn decode_json<'a, T: Deserialize<'a>>(bytes: &'a [u8], what: &str) -> Result<T, OllamaError> {
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(OllamaError::Decode(format!(
            "{what}: the reply is not a JSON object"
        )));
    }
    serde_json::from_slice(bytes).map_err(|e| OllamaError::Decode(format!("{what}: {e}")))
}

// ---- /api/version -------------------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct VersionResponse {
    #[serde(default, deserialize_with = "nullable")]
    version: String,
}

pub(crate) fn version(bytes: &[u8]) -> Result<String, OllamaError> {
    let v: VersionResponse = decode_json(bytes, "/api/version")?;
    if v.version.is_empty() {
        return Err(OllamaError::Decode(
            "/api/version: no `version` in the reply".to_owned(),
        ));
    }
    Ok(v.version)
}

// ---- /api/tags and /api/ps ----------------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
struct Details {
    #[serde(default, deserialize_with = "nullable")]
    family: String,
    #[serde(default, deserialize_with = "nullable")]
    parameter_size: String,
    #[serde(default, deserialize_with = "nullable")]
    quantization_level: String,
    #[serde(default)]
    context_length: Option<u64>,
}

#[derive(Deserialize)]
struct TagModel {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    model: String,
    #[serde(default, deserialize_with = "nullable")]
    digest: String,
    #[serde(default, deserialize_with = "nullable")]
    size: u64,
    #[serde(default, deserialize_with = "nullable")]
    details: Details,
    #[serde(default, deserialize_with = "nullable")]
    capabilities: Vec<String>,
}

#[derive(Deserialize)]
struct TagsResponse {
    #[serde(default, deserialize_with = "nullable")]
    models: Vec<TagModel>,
}

/// `name`, or `model` when an old server leaves `name` empty.
fn model_name(name: String, model: String) -> String {
    if name.is_empty() { model } else { name }
}

pub(crate) fn tags(bytes: &[u8]) -> Result<Vec<ModelInfo>, OllamaError> {
    let r: TagsResponse = decode_json(bytes, "/api/tags")?;
    Ok(r.models
        .into_iter()
        .map(|m| ModelInfo {
            name: model_name(m.name, m.model),
            digest: m.digest,
            size: m.size,
            family: m.details.family,
            parameter_size: m.details.parameter_size,
            quantization: m.details.quantization_level,
            context_length: m.details.context_length.and_then(|c| u32::try_from(c).ok()),
            capabilities: m.capabilities,
        })
        .collect())
}

#[derive(Deserialize)]
struct PsModel {
    #[serde(default, deserialize_with = "nullable")]
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    model: String,
    #[serde(default, deserialize_with = "nullable")]
    size: u64,
    #[serde(default, deserialize_with = "nullable")]
    size_vram: u64,
    #[serde(default, deserialize_with = "nullable")]
    context_length: u64,
    #[serde(default, deserialize_with = "nullable")]
    expires_at: String,
}

#[derive(Deserialize)]
struct PsResponse {
    #[serde(default, deserialize_with = "nullable")]
    models: Vec<PsModel>,
}

pub(crate) fn ps(bytes: &[u8]) -> Result<Vec<RunningModel>, OllamaError> {
    let r: PsResponse = decode_json(bytes, "/api/ps")?;
    Ok(r.models
        .into_iter()
        .map(|m| RunningModel {
            name: model_name(m.name, m.model),
            size: m.size,
            size_vram: m.size_vram,
            context_length: u32::try_from(m.context_length).unwrap_or(u32::MAX),
            expires_at: m.expires_at,
        })
        .collect())
}

// ---- /api/show ----------------------------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
struct ShowThinking {
    #[serde(default, deserialize_with = "nullable")]
    values: Vec<Value>,
    #[serde(default)]
    default: Option<Value>,
}

#[derive(Deserialize)]
struct ShowResponse {
    #[serde(default, deserialize_with = "nullable")]
    capabilities: Vec<String>,
    #[serde(default, deserialize_with = "nullable")]
    thinking: ShowThinking,
    #[serde(default, deserialize_with = "nullable")]
    parameters: String,
    #[serde(default)]
    requires: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    model_info: serde_json::Map<String, Value>,
}

/// `<architecture>.<key>` from `model_info` (GGUF metadata), or the first `*.<key>` entry when the architecture is
/// not named.
fn model_info_u32(info: &serde_json::Map<String, Value>, key: &str) -> Option<u32> {
    let arch = info.get("general.architecture").and_then(Value::as_str);
    let value = arch
        .and_then(|a| info.get(&format!("{a}.{key}")))
        .or_else(|| {
            let suffix = format!(".{key}");
            info.iter()
                .find(|(k, _)| k.ends_with(&suffix))
                .map(|(_, v)| v)
        })?;
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

pub(crate) fn show(bytes: &[u8]) -> Result<ShowInfo, OllamaError> {
    let r: ShowResponse = decode_json(bytes, "/api/show")?;
    Ok(ShowInfo {
        context_length: model_info_u32(&r.model_info, "context_length"),
        embedding_length: model_info_u32(&r.model_info, "embedding_length"),
        capabilities: r.capabilities,
        thinking_values: r.thinking.values,
        thinking_default: r.thinking.default,
        parameters: r.parameters,
        requires: r.requires.filter(|s| !s.is_empty()),
    })
}

// ---- /api/embed ---------------------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct EmbedResponse {
    #[serde(default, deserialize_with = "nullable")]
    embeddings: Vec<Vec<f32>>,
}

/// One vector per input, in order; a different count is a decode error.
pub(crate) fn embeddings(bytes: &[u8], inputs: usize) -> Result<Vec<Vec<f32>>, OllamaError> {
    let r: EmbedResponse = decode_json(bytes, "/api/embed")?;
    if r.embeddings.len() != inputs {
        return Err(OllamaError::Decode(format!(
            "/api/embed: {} vector(s) for {inputs} input(s)",
            r.embeddings.len()
        )));
    }
    Ok(r.embeddings)
}

/// The reply to an empty-input `/api/embed`, which loads an embedding model: `{"model", "embeddings": []}`, plus any
/// metrics a server adds. An `{"error"}` object is an error.
pub(crate) fn embed_load_reply(bytes: &[u8]) -> Result<RawMetrics, OllamaError> {
    let v: Value = decode_json(bytes, "/api/embed")?;
    if let Some(message) = error_message(&v) {
        return Err(stream_error(message));
    }
    if !v.get("embeddings").is_some_and(Value::is_array) {
        return Err(OllamaError::Decode(
            "/api/embed: no `embeddings` in the reply".to_owned(),
        ));
    }
    Ok(metrics(&v))
}

/// Whether a chat request was refused because the model cannot chat (an embedding model): Ollama answers 400
/// `"<model>" does not support chat` before scheduling, so nothing was loaded.
pub(crate) fn is_not_a_chat_model(e: &OllamaError) -> bool {
    matches!(e, OllamaError::Http { status: 400, message }
        if message.to_ascii_lowercase().contains("does not support chat"))
}

// ---- NDJSON lines (chat, generate, pull) --------------------------------------------------------------------------

/// The message of an `{"error": ...}` object, if it is one.
fn error_message(v: &Value) -> Option<String> {
    match v.get("error")? {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// Whether a server message says the input does not fit the context (`truncate: false`; Ollama words it "the input
/// length exceeds the context length", "input length exceeds maximum context length", ...).
fn is_context_overflow(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    m.contains("context")
        && (m.contains("exceed") || m.contains("too long") || m.contains("too many tokens"))
}

/// An `{"error"}` line of a chat or generate stream.
fn stream_error(message: String) -> OllamaError {
    if is_context_overflow(&message) {
        OllamaError::ContextOverflow(message)
    } else {
        OllamaError::StreamError(message)
    }
}

fn u64_field(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

fn u32_field(v: &Value, key: &str) -> Option<u32> {
    u64_field(v, key).and_then(|n| u32::try_from(n).ok())
}

/// Ollama's counters from a `done` line; each is `omitempty` (a load-only reply has none). Durations stay in
/// nanoseconds.
fn metrics(v: &Value) -> RawMetrics {
    RawMetrics {
        total_duration: u64_field(v, "total_duration"),
        load_duration: u64_field(v, "load_duration"),
        prompt_eval_count: u32_field(v, "prompt_eval_count"),
        prompt_eval_cached_count: u32_field(v, "prompt_eval_cached_count"),
        prompt_eval_duration: u64_field(v, "prompt_eval_duration"),
        eval_count: u32_field(v, "eval_count"),
        eval_duration: u64_field(v, "eval_duration"),
    }
}

/// `done_reason`; a `done` line without one (never sent by Ollama 0.30 or later) counts as a normal stop.
fn done_reason(v: &Value) -> DoneReason {
    match v.get("done_reason").and_then(Value::as_str) {
        None | Some("stop") => DoneReason::Stop,
        Some("length") => DoneReason::Length,
        Some("load") => DoneReason::Load,
        Some("unload") => DoneReason::Unload,
        Some(other) => DoneReason::Other(other.to_owned()),
    }
}

fn is_done(v: &Value) -> bool {
    v.get("done").and_then(Value::as_bool).unwrap_or(false)
}

/// One decoded line: the items it carries and whether it ends the stream.
pub(crate) type Line<T> = Result<(Vec<T>, bool), OllamaError>;

/// One `/api/chat` line: thinking and content deltas (empty strings skipped; thinking first), then `Done` when the
/// line has `done: true`. An `{"error"}` line is a [`OllamaError::StreamError`] (or `ContextOverflow`).
pub(crate) fn chat_line(v: &Value) -> Line<ChatDelta> {
    if let Some(message) = error_message(v) {
        return Err(stream_error(message));
    }
    if !v.is_object() {
        return Err(OllamaError::Decode(
            "a chat line is not a JSON object".to_owned(),
        ));
    }
    let message = v.get("message");
    let text = |key: &str| {
        message
            .and_then(|m| m.get(key))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    };
    let mut out = Vec::new();
    if let Some(t) = text("thinking") {
        out.push(ChatDelta::Thinking(t.to_owned()));
    }
    if let Some(c) = text("content") {
        out.push(ChatDelta::Content(c.to_owned()));
    }
    let done = is_done(v);
    if done {
        out.push(ChatDelta::Done {
            reason: done_reason(v),
            metrics: metrics(v),
        });
    }
    Ok((out, done))
}

/// Whether a pull failure says the registry has no such model: "pull model manifest: file does not exist" (observed
/// for an unknown name or tag), "invalid model name", or a model or manifest "not found". Retrying cannot help.
fn names_an_unknown_model(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    m.contains("file does not exist")
        || m.contains("invalid model name")
        || ((m.contains("model") || m.contains("manifest")) && m.contains("not found"))
}

/// A failed pull of `model`: [`OllamaError::ModelNotFound`] (never transient) when the message says the model does not
/// exist, else [`OllamaError::StreamError`] (a network or registry failure, which a later pull may get past).
fn pull_error(message: String, model: &str) -> OllamaError {
    if names_an_unknown_model(&message) {
        OllamaError::ModelNotFound(model.to_owned())
    } else {
        OllamaError::StreamError(message)
    }
}

/// The error of a pull request that failed before its stream started: an HTTP status whose message says the model
/// does not exist (a non-streamed pull of an unknown name answers 500 "file does not exist") is
/// [`OllamaError::ModelNotFound`]; anything else is unchanged.
pub(crate) fn pull_request_error(e: OllamaError, model: &str) -> OllamaError {
    match e {
        OllamaError::Http { message, .. } if names_an_unknown_model(&message) => {
            OllamaError::ModelNotFound(model.to_owned())
        }
        other => other,
    }
}

/// One `/api/pull` line of a pull of `model`; `status: "success"` ends the stream. An `{"error"}` line (Ollama sends
/// one under HTTP 200) is [`OllamaError::ModelNotFound`] when it says the model does not exist ("pull model manifest:
/// file does not exist"), else [`OllamaError::StreamError`].
pub(crate) fn pull_line(v: &Value, model: &str) -> Line<PullProgress> {
    if let Some(message) = error_message(v) {
        return Err(pull_error(message, model));
    }
    if !v.is_object() {
        return Err(OllamaError::Decode(
            "a pull line is not a JSON object".to_owned(),
        ));
    }
    let status = v
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let end = status == "success";
    let progress = PullProgress {
        status,
        digest: v
            .get("digest")
            .and_then(Value::as_str)
            .filter(|d| !d.is_empty())
            .map(str::to_owned),
        total: u64_field(v, "total"),
        completed: u64_field(v, "completed"),
    };
    Ok((vec![progress], end))
}

/// The `done` object of a complete (non-streamed) reply to a load or unload request: one JSON object, or NDJSON lines
/// of which the `done` one counts. An `{"error"}` object is an error; no `done` object is `Incomplete`.
pub(crate) fn done_reply(bytes: &[u8]) -> Result<(DoneReason, RawMetrics), OllamaError> {
    let mut decoder = NdjsonDecoder::new();
    let mut lines = decoder.push(bytes);
    lines.extend(decoder.push(b"\n"));
    for line in lines {
        let v = line?;
        if let Some(message) = error_message(&v) {
            return Err(stream_error(message));
        }
        if is_done(&v) {
            return Ok((done_reason(&v), metrics(&v)));
        }
    }
    Err(OllamaError::Incomplete)
}

// ---- HTTP errors --------------------------------------------------------------------------------------------------

/// The message of an error body: the `error` field of a JSON object, else the text itself (cut to a few hundred
/// characters), else the status's reason phrase.
pub(crate) fn error_body_message(body: &[u8], reason: &str) -> String {
    let from_json = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| error_message(&v));
    let text = from_json.unwrap_or_else(|| String::from_utf8_lossy(body).trim().to_owned());
    if text.is_empty() {
        return reason.to_owned();
    }
    let mut chars = text.chars();
    let mut cut: String = chars.by_ref().take(MAX_MESSAGE_CHARS).collect();
    if chars.next().is_some() {
        cut.push('\u{2026}');
    }
    cut
}

/// A non-success HTTP status. `model` is the model the request named (chat, embed, show, load, unload): a 404, or a
/// "model ... not found" message, is [`OllamaError::ModelNotFound`] for it.
pub(crate) fn http_error(status: u16, message: String, model: Option<&str>) -> OllamaError {
    if let Some(model) = model {
        let lower = message.to_ascii_lowercase();
        if status == 404 || (lower.contains("model") && lower.contains("not found")) {
            return OllamaError::ModelNotFound(model.to_owned());
        }
    }
    if is_context_overflow(&message) {
        return OllamaError::ContextOverflow(message);
    }
    OllamaError::Http { status, message }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn version_reply() {
        assert_eq!(version(br#"{"version":"0.40.14"}"#).unwrap(), "0.40.14");
        assert!(matches!(
            version(br#"{"v":1}"#),
            Err(OllamaError::Decode(_))
        ));
        assert!(matches!(version(b"<html>"), Err(OllamaError::Decode(_))));
    }

    /// The `/api/tags` reply observed from Ollama 0.40.14 on the target PC (research notes).
    #[test]
    fn tags_reply_as_observed() {
        let body = json!({"models": [
            {"name": "qwen3.5:4b", "model": "qwen3.5:4b", "modified_at": "2026-11-05T18:56:47.3324088-06:00",
             "size": 3_324_173_934_u64, "digest": "d8b0f5e9",
             "details": {"parent_model": "model.gguf", "format": "gguf", "family": "qwen35", "families": ["qwen35"],
                         "parameter_size": "4.2B", "quantization_level": "Q4_K_M", "context_length": 262_144,
                         "embedding_length": 2560, "runner": "llamacpp"},
             "capabilities": ["completion", "vision", "tools", "thinking"]},
            {"name": "", "model": "old:1b", "size": 1, "digest": "x", "details": null, "capabilities": null}
        ]});
        let models = tags(body.to_string().as_bytes()).unwrap();
        assert_eq!(
            models[0],
            ModelInfo {
                name: "qwen3.5:4b".into(),
                digest: "d8b0f5e9".into(),
                size: 3_324_173_934,
                family: "qwen35".into(),
                parameter_size: "4.2B".into(),
                quantization: "Q4_K_M".into(),
                context_length: Some(262_144),
                capabilities: vec![
                    "completion".into(),
                    "vision".into(),
                    "tools".into(),
                    "thinking".into()
                ],
            }
        );
        assert_eq!(models[1].name, "old:1b");
        assert_eq!(models[1].family, "");
        assert!(models[1].capabilities.is_empty());
        assert!(tags(br#"{"models":[]}"#).unwrap().is_empty());
        assert!(tags(br#"{"models":null}"#).unwrap().is_empty());
        assert!(matches!(tags(b"[]"), Err(OllamaError::Decode(_))));
    }

    #[test]
    fn ps_reply_as_observed() {
        let body = json!({"models": [{"name": "qwen3.5:4b", "model": "qwen3.5:4b", "size": 3_071_289_588_u64,
            "digest": "d8b0", "details": {"family": "qwen35"}, "expires_at": "2026-12-15T19:43:13.3796192-06:00",
            "size_vram": 3_071_289_588_u64, "context_length": 2048, "runner": "llamacpp"}]});
        let models = ps(body.to_string().as_bytes()).unwrap();
        assert_eq!(
            models,
            vec![RunningModel {
                name: "qwen3.5:4b".into(),
                size: 3_071_289_588,
                size_vram: 3_071_289_588,
                context_length: 2048,
                expires_at: "2026-12-15T19:43:13.3796192-06:00".into(),
            }]
        );
        assert!(ps(br#"{"models":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn show_reply_as_observed() {
        let body = json!({
            "license": "...", "modelfile": "...", "template": "{{ .Prompt }}", "renderer": "qwen3.5",
            "parser": "qwen3.5", "template_source": "renderer_parser",
            "parameters": "temperature 1\ntop_k 20\ntop_p 0.95\npresence_penalty 1.5",
            "details": {"family": "qwen35"},
            "model_info": {"general.architecture": "qwen35", "qwen35.context_length": 262_144,
                           "qwen35.embedding_length": 2560, "qwen35.full_attention_interval": 4},
            "capabilities": ["completion", "vision", "tools", "thinking"],
            "thinking": {"values": [false, true], "default": true},
            "modified_at": "2026-11-05T18:56:47.3324088-06:00", "requires": "0.30.0",
            "serving_context_length": 0, "licenses": ["..."]
        });
        let info = show(body.to_string().as_bytes()).unwrap();
        assert_eq!(
            info,
            ShowInfo {
                capabilities: vec![
                    "completion".into(),
                    "vision".into(),
                    "tools".into(),
                    "thinking".into()
                ],
                thinking_values: vec![json!(false), json!(true)],
                thinking_default: Some(json!(true)),
                parameters: "temperature 1\ntop_k 20\ntop_p 0.95\npresence_penalty 1.5".into(),
                requires: Some("0.30.0".into()),
                context_length: Some(262_144),
                embedding_length: Some(2560),
            }
        );

        // An embedding model: no thinking, no parameters; the architecture key is missing.
        let body = json!({"model_info": {"qwen3.context_length": 32_768, "qwen3.embedding_length": 1024},
                          "capabilities": ["embedding"], "requires": ""});
        let info = show(body.to_string().as_bytes()).unwrap();
        assert!(info.thinking_values.is_empty());
        assert_eq!(info.thinking_default, None);
        assert_eq!(info.parameters, "");
        assert_eq!(info.requires, None);
        assert_eq!(
            (info.context_length, info.embedding_length),
            (Some(32_768), Some(1024))
        );
    }

    #[test]
    fn embeddings_count_must_match_inputs() {
        let body = br#"{"model":"e","embeddings":[[0.6,0.8],[1.0,0.0]],"total_duration":1}"#;
        assert_eq!(
            embeddings(body, 2).unwrap(),
            vec![vec![0.6, 0.8], vec![1.0, 0.0]]
        );
        assert!(
            matches!(embeddings(body, 3), Err(OllamaError::Decode(m)) if m.contains("2 vector(s) for 3"))
        );
    }

    #[test]
    fn embed_load_replies() {
        assert_eq!(
            embed_load_reply(br#"{"model":"qwen3-embedding:0.6b","embeddings":[]}"#).unwrap(),
            RawMetrics::default()
        );
        assert_eq!(
            embed_load_reply(br#"{"embeddings":[],"load_duration":1500000000}"#)
                .unwrap()
                .load_duration,
            Some(1_500_000_000)
        );
        assert_eq!(
            embed_load_reply(br#"{"error":"boom"}"#),
            Err(OllamaError::StreamError("boom".into()))
        );
        assert!(matches!(
            embed_load_reply(br#"{"model":"m"}"#),
            Err(OllamaError::Decode(_))
        ));
        assert!(matches!(
            embed_load_reply(b"[]"),
            Err(OllamaError::Decode(_))
        ));
    }

    #[test]
    fn not_a_chat_model() {
        let http = |status, message: &str| OllamaError::Http {
            status,
            message: message.into(),
        };
        assert!(is_not_a_chat_model(&http(
            400,
            "\"qwen3-embedding:0.6b\" does not support chat"
        )));
        assert!(!is_not_a_chat_model(&http(
            500,
            "\"m\" does not support chat"
        )));
        assert!(!is_not_a_chat_model(&http(
            400,
            "\"m\" does not support thinking"
        )));
        assert!(!is_not_a_chat_model(&OllamaError::ModelNotFound(
            "m".into()
        )));
    }

    #[test]
    fn chat_lines() {
        let thinking = json!({"model": "m", "message": {"role": "assistant", "content": "", "thinking": "Hmm"}, "done": false});
        assert_eq!(
            chat_line(&thinking).unwrap(),
            (vec![ChatDelta::Thinking("Hmm".into())], false)
        );
        let content =
            json!({"model": "m", "message": {"role": "assistant", "content": "4"}, "done": false});
        assert_eq!(
            chat_line(&content).unwrap(),
            (vec![ChatDelta::Content("4".into())], false)
        );
        // Durations in nanoseconds, passed through unchanged.
        let done = json!({"model": "m", "message": {"role": "assistant", "content": ""}, "done": true,
            "done_reason": "stop", "total_duration": 2_095_440_800_u64, "load_duration": 5_708_100,
            "prompt_eval_count": 16, "prompt_eval_cached_count": 12, "prompt_eval_duration": 334_165_000,
            "eval_count": 120, "eval_duration": 1_701_373_000_u64});
        assert_eq!(
            chat_line(&done).unwrap(),
            (
                vec![ChatDelta::Done {
                    reason: DoneReason::Stop,
                    metrics: RawMetrics {
                        total_duration: Some(2_095_440_800),
                        load_duration: Some(5_708_100),
                        prompt_eval_count: Some(16),
                        prompt_eval_cached_count: Some(12),
                        prompt_eval_duration: Some(334_165_000),
                        eval_count: Some(120),
                        eval_duration: Some(1_701_373_000),
                    }
                }],
                true
            )
        );
        // Missing metrics (a load reply) and final content carried on the done line (a non-streamed reply).
        let bare = json!({"message": {"content": "Hello"}, "done": true, "done_reason": "length"});
        assert_eq!(
            chat_line(&bare).unwrap(),
            (
                vec![
                    ChatDelta::Content("Hello".into()),
                    ChatDelta::Done {
                        reason: DoneReason::Length,
                        metrics: RawMetrics::default()
                    }
                ],
                true
            )
        );
        for (raw, reason) in [
            (json!("load"), DoneReason::Load),
            (json!("unload"), DoneReason::Unload),
            (json!("weird"), DoneReason::Other("weird".into())),
            (Value::Null, DoneReason::Stop),
        ] {
            let line = json!({"done": true, "done_reason": raw});
            assert_eq!(done_reason(&line), reason);
        }
        // An odd metric type is dropped, not an error.
        let odd = json!({"done": true, "eval_count": -1, "eval_duration": "x", "prompt_eval_count": 5_000_000_000_u64});
        let (items, _) = chat_line(&odd).unwrap();
        assert_eq!(
            items,
            vec![ChatDelta::Done {
                reason: DoneReason::Stop,
                metrics: RawMetrics::default()
            }]
        );
    }

    #[test]
    fn chat_error_lines() {
        assert_eq!(
            chat_line(&json!({"error": "an error was encountered while running the model"})),
            Err(OllamaError::StreamError(
                "an error was encountered while running the model".into()
            ))
        );
        assert_eq!(
            chat_line(&json!({"error": "the input length exceeds the context length"})),
            Err(OllamaError::ContextOverflow(
                "the input length exceeds the context length".into()
            ))
        );
        assert_eq!(
            chat_line(&json!({"error": {"code": 7}})),
            Err(OllamaError::StreamError(r#"{"code":7}"#.into()))
        );
        // `"error": null` is not an error line.
        assert_eq!(
            chat_line(&json!({"error": null, "message": {"content": "x"}})).unwrap(),
            (vec![ChatDelta::Content("x".into())], false)
        );
        assert!(matches!(
            chat_line(&json!([1])),
            Err(OllamaError::Decode(_))
        ));
    }

    #[test]
    fn pull_lines() {
        let pull_line = |v: &Value| super::pull_line(v, "qwen3.5:9b");
        assert_eq!(
            pull_line(&json!({"status": "pulling manifest"})).unwrap(),
            (
                vec![PullProgress {
                    status: "pulling manifest".into(),
                    digest: None,
                    total: None,
                    completed: None
                }],
                false
            )
        );
        let layer = json!({"status": "pulling 06507c7b4268", "digest": "sha256:06507c7b4268",
                           "total": 639_150_592, "completed": 241_970});
        assert_eq!(
            pull_line(&layer).unwrap().0[0],
            PullProgress {
                status: "pulling 06507c7b4268".into(),
                digest: Some("sha256:06507c7b4268".into()),
                total: Some(639_150_592),
                completed: Some(241_970)
            }
        );
        assert!(pull_line(&json!({"status": "success"})).unwrap().1);
        // A name the registry does not have is permanent; a network failure is not.
        for permanent in [
            "pull model manifest: file does not exist",
            "invalid model name",
            "pull model manifest: 404: manifest not found",
            "model \"qwen3.5:9b\" not found",
        ] {
            assert_eq!(
                pull_line(&json!({ "error": permanent })),
                Err(OllamaError::ModelNotFound("qwen3.5:9b".into())),
                "{permanent}"
            );
        }
        let network = "pull model manifest: Get \"https://registry.ollama.ai/v2/library/qwen3.5/manifests/9b\": \
                       dial tcp: lookup registry.ollama.ai: no such host";
        let err = pull_line(&json!({ "error": network })).unwrap_err();
        assert_eq!(err, OllamaError::StreamError(network.into()));
        assert!(err.is_transient());
        assert!(
            !pull_line(&json!({"error": "pull model manifest: file does not exist"}))
                .unwrap_err()
                .is_transient()
        );
    }

    #[test]
    fn pull_request_errors() {
        let http = |status, message: &str| OllamaError::Http {
            status,
            message: message.into(),
        };
        assert_eq!(
            pull_request_error(http(500, "pull model manifest: file does not exist"), "m"),
            OllamaError::ModelNotFound("m".into())
        );
        assert_eq!(
            pull_request_error(http(404, "404 page not found"), "m"),
            http(404, "404 page not found")
        );
        assert_eq!(
            pull_request_error(http(503, "server busy"), "m"),
            http(503, "server busy")
        );
        assert_eq!(
            pull_request_error(OllamaError::Timeout, "m"),
            OllamaError::Timeout
        );
    }

    #[test]
    fn done_replies() {
        let load = br#"{"model":"m","created_at":"2026-12-16T01:41:52.5463102Z","message":{"role":"assistant","content":""},"done":true,"done_reason":"load"}"#;
        assert_eq!(
            done_reply(load).unwrap(),
            (DoneReason::Load, RawMetrics::default())
        );
        let unload =
            b"{\"model\":\"m\",\"response\":\"\",\"done\":true,\"done_reason\":\"unload\"}\n";
        assert_eq!(done_reply(unload).unwrap().0, DoneReason::Unload);
        let streamed =
            b"{\"done\":false}\n{\"done\":true,\"done_reason\":\"load\",\"load_duration\":7}\n";
        assert_eq!(done_reply(streamed).unwrap().1.load_duration, Some(7));
        assert_eq!(
            done_reply(br#"{"error":"boom"}"#),
            Err(OllamaError::StreamError("boom".into()))
        );
        assert_eq!(
            done_reply(b"{\"done\":false}"),
            Err(OllamaError::Incomplete)
        );
        assert_eq!(done_reply(b""), Err(OllamaError::Incomplete));
        assert!(matches!(
            done_reply(b"{\"done\":tr"),
            Err(OllamaError::Decode(_))
        ));
    }

    #[test]
    fn http_errors() {
        let msg = |b: &[u8]| error_body_message(b, "Not Found");
        assert_eq!(
            msg(br#"{"error":"model 'x' not found"}"#),
            "model 'x' not found"
        );
        assert_eq!(msg(b"404 page not found\n"), "404 page not found");
        assert_eq!(msg(b""), "Not Found");
        let long = "e".repeat(1000);
        assert_eq!(msg(long.as_bytes()).chars().count(), MAX_MESSAGE_CHARS + 1);

        assert_eq!(
            http_error(404, "model 'x' not found".into(), Some("x")),
            OllamaError::ModelNotFound("x".into())
        );
        assert_eq!(
            http_error(
                400,
                "model \"x\" not found, try pulling it first".into(),
                Some("x")
            ),
            OllamaError::ModelNotFound("x".into())
        );
        assert_eq!(
            http_error(404, "404 page not found".into(), None),
            OllamaError::Http {
                status: 404,
                message: "404 page not found".into()
            }
        );
        assert_eq!(
            http_error(
                400,
                "the input length exceeds the context length".into(),
                Some("m")
            ),
            OllamaError::ContextOverflow("the input length exceeds the context length".into())
        );
        assert_eq!(
            http_error(
                500,
                "input length exceeds maximum context length".into(),
                Some("m")
            ),
            OllamaError::ContextOverflow("input length exceeds maximum context length".into())
        );
        assert_eq!(
            http_error(503, "server busy, please try again.".into(), Some("m")),
            OllamaError::Http {
                status: 503,
                message: "server busy, please try again.".into()
            }
        );
        assert!(!is_context_overflow("think must be a boolean or string"));
        assert!(!is_context_overflow("context canceled"));
    }
}
