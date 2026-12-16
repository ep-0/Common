//! Golden request bodies (§12 cb-ollama): `ChatRequest::new(model, msgs, think, &load)` serialized for each task (and
//! `EmbedRequest`) matches a checked-in file under `tests/golden/`, field order included. `think`, `options.num_ctx`,
//! `truncate:false` and `shift:false` are always present; `draft_num_predict` appears only when the profile sets it.
//!
//! To accept an intended change, run with `CB_UPDATE_GOLDEN=1` and review the diff of the files.

use std::path::PathBuf;

use cb_ollama::{
    ChatRequest, EmbedRequest, KeepAlive, LoadOptions, SamplingOptions, Think, WireMessage,
};
use cb_testkit::{RecordedRequest, assert_ollama_invariants};
use serde::Serialize;
use serde_json::json;

const NINE: &str = "qwen3.5:9b";
const FOUR: &str = "qwen3.5:4b";
const DEEP: &str = "qwen3.6:35b-a3b";
const EMBED: &str = "qwen3-embedding:0.6b";

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.json"))
}

/// Compares the pretty JSON of `value` with `tests/golden/<name>.json` (line endings normalized), or rewrites the file
/// when `CB_UPDATE_GOLDEN=1`.
fn check_golden(name: &str, value: &impl Serialize) {
    let mut actual = serde_json::to_string_pretty(value).expect("serializes");
    actual.push('\n');
    let path = golden_path(name);
    if std::env::var_os("CB_UPDATE_GOLDEN").is_some_and(|v| v == "1") {
        std::fs::write(&path, &actual).expect("write golden");
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| {
            panic!(
                "{}: {e} (run with CB_UPDATE_GOLDEN=1 to create it)",
                path.display()
            )
        })
        .replace("\r\n", "\n");
    assert_eq!(
        actual,
        expected,
        "{name}: the serialized request differs from {}",
        path.display()
    );
}

fn msg(role: &str, content: &str) -> WireMessage {
    WireMessage {
        role: role.into(),
        content: content.into(),
    }
}

/// Primary on the GPU (§7.3 calibration result on the target PC).
fn primary() -> LoadOptions {
    LoadOptions::new(16384, None, Some(8), None)
}

/// Fast on the CPU lane (§7.4).
fn fast_cpu() -> LoadOptions {
    LoadOptions::new(8192, Some(0), Some(8), None)
}

/// Deep (§7.3): 8192, `draft_num_predict` 0, never `num_gpu`.
fn deep() -> LoadOptions {
    LoadOptions::new(8192, None, None, Some(0))
}

/// The embedder on the CPU lane (§7.4).
fn embedder() -> LoadOptions {
    LoadOptions::new(8192, Some(0), Some(4), None)
}

fn ka(s: &str) -> KeepAlive {
    KeepAlive::Duration(s.into())
}

/// One request per task row of §8.3, with that row's think and sampling preset.
fn chat_cases() -> Vec<(&'static str, ChatRequest)> {
    let dialogue = vec![
        msg(
            "system",
            "You are a thinking partner for a writer's commonplace book.",
        ),
        msg(
            "user",
            "Montaigne asks \u{201c}Que sais-je?\u{201d}. What is he doubting?",
        ),
        msg("assistant", "Mostly the certainty of his own judgement."),
        msg("user", "Push back on that."),
    ];
    let analyze = vec![
        msg(
            "system",
            "Classify the note and suggest at most 5 tags. Answer with JSON only.",
        ),
        msg(
            "user",
            "\u{201c}The unexamined life is not worth living.\u{201d}",
        ),
    ];
    // Keys declared in sorted order, so the golden bytes are the same whether or not serde_json keeps insertion order
    // (its `preserve_order` feature; see `declared_property_order_reaches_the_wire`).
    let schema = json!({
        "properties": {
            "kind": {"enum": ["thought", "quote", "question"], "type": "string"},
            "tags": {"items": {"type": "string"}, "maxItems": 5, "type": "array"}
        },
        "required": ["kind", "tags"],
        "type": "object"
    });
    vec![
        (
            "chat_dialogue_turn",
            ChatRequest::new(NINE, dialogue.clone(), Think::Bool(false), &primary())
                .sampling(SamplingOptions {
                    temperature: Some(0.7),
                    top_p: Some(0.8),
                    top_k: Some(20),
                    presence_penalty: Some(1.0),
                    repeat_last_n: Some(64),
                    num_predict: Some(600),
                    ..SamplingOptions::default()
                })
                .keep_alive(ka("15m")),
        ),
        (
            "chat_think_deeper",
            ChatRequest::new(NINE, dialogue.clone(), Think::Bool(true), &primary())
                .sampling(SamplingOptions {
                    temperature: Some(1.0),
                    top_p: Some(0.95),
                    top_k: Some(20),
                    presence_penalty: Some(1.5),
                    repeat_last_n: Some(64),
                    num_predict: Some(4096),
                    ..SamplingOptions::default()
                })
                .keep_alive(ka("15m")),
        ),
        (
            "chat_analyze_json_cpu",
            ChatRequest::new(FOUR, analyze.clone(), Think::Bool(false), &fast_cpu())
                .format(schema)
                .sampling(SamplingOptions {
                    temperature: Some(0.2),
                    top_p: Some(0.8),
                    top_k: Some(20),
                    presence_penalty: Some(0.0),
                    repeat_last_n: Some(64),
                    num_predict: Some(450),
                    ..SamplingOptions::default()
                })
                .keep_alive(ka("10m")),
        ),
        (
            "chat_verify_seeded",
            ChatRequest::new(FOUR, analyze, Think::Bool(false), &fast_cpu())
                .format(json!("json"))
                .sampling(SamplingOptions {
                    temperature: Some(0.0),
                    top_p: Some(1.0),
                    top_k: Some(1),
                    presence_penalty: Some(0.0),
                    seed: Some(7),
                    num_predict: Some(200),
                    stop: Some(vec!["\n\n\n".into()]),
                    ..SamplingOptions::default()
                })
                .keep_alive(ka("10m")),
        ),
        (
            "chat_deep_turn",
            ChatRequest::new(DEEP, dialogue, Think::Bool(true), &deep())
                .sampling(SamplingOptions {
                    temperature: Some(1.0),
                    top_p: Some(0.95),
                    top_k: Some(20),
                    presence_penalty: Some(1.5),
                    num_predict: Some(4096),
                    ..SamplingOptions::default()
                })
                .keep_alive(ka("15m")),
        ),
        (
            // Only the constructor: Ollama's default keep-alive, no sampling, no format; a thinking level.
            "chat_constructor_defaults",
            ChatRequest::new(
                "llama3.2:3b",
                vec![msg("user", "Hi")],
                Think::Level("low".into()),
                &LoadOptions::new(4096, None, None, None),
            ),
        ),
    ]
}

fn embed_cases() -> Vec<(&'static str, EmbedRequest)> {
    vec![
        (
            "embed_document_batch",
            EmbedRequest::new(
                EMBED,
                vec![
                    "The unexamined life is not worth living.".into(),
                    "Que sais-je?".into(),
                ],
                Some(1024),
                &embedder(),
            )
            .keep_alive(ka("30m")),
        ),
        (
            "embed_no_dimensions",
            EmbedRequest::new(EMBED, vec!["query".into()], None, &embedder())
                .keep_alive(KeepAlive::Seconds(1800.0)),
        ),
    ]
}

#[test]
fn chat_requests_match_their_golden_json() {
    for (name, req) in chat_cases() {
        check_golden(name, &req);
    }
}

#[test]
fn embed_requests_match_their_golden_json() {
    for (name, req) in embed_cases() {
        check_golden(name, &req);
    }
}

#[test]
fn mandatory_fields_are_always_serialized() {
    for (name, req) in chat_cases() {
        let v = serde_json::to_value(&req).unwrap();
        let obj = v.as_object().unwrap();
        assert!(obj.get("think").is_some_and(|t| !t.is_null()), "{name}");
        assert!(
            v["options"]["num_ctx"].as_u64().is_some_and(|n| n > 0),
            "{name}"
        );
        assert_eq!(v["truncate"], false, "{name}");
        assert_eq!(v["shift"], false, "{name}");
        assert_eq!(v["stream"], true, "{name}");
        assert!(obj.contains_key("keep_alive"), "{name}");
        // Load options are exactly the profile's.
        assert_eq!(
            req.load_options().num_ctx(),
            v["options"]["num_ctx"].as_u64().unwrap() as u32
        );
        let has_draft = v["options"].get("draft_num_predict").is_some();
        assert_eq!(has_draft, req.model() == DEEP, "{name}");
        // The order Ollama sees: the mandatory fields are never dropped by serde attributes.
        let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        for k in [
            "model",
            "messages",
            "stream",
            "think",
            "options",
            "keep_alive",
            "truncate",
            "shift",
        ] {
            assert!(keys.contains(&k), "{name}: {k} missing from {keys:?}");
        }
    }
    for (name, req) in embed_cases() {
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(v["truncate"], true, "{name}");
        assert!(v["options"]["num_ctx"].as_u64().is_some(), "{name}");
        assert!(v.get("keep_alive").is_some(), "{name}");
    }
}

#[test]
fn sampling_never_touches_the_load_options() {
    let req = ChatRequest::new(NINE, vec![msg("user", "x")], Think::Bool(false), &primary())
        .sampling(SamplingOptions {
            temperature: Some(0.3),
            ..SamplingOptions::default()
        })
        .sampling(SamplingOptions::default())
        .format(json!("json"))
        .keep_alive(ka("15m"));
    assert_eq!(req.load_options(), &primary());
    let v = serde_json::to_value(&req).unwrap();
    assert_eq!(v["options"], json!({"num_ctx": 16384, "num_thread": 8}));
}

/// The text of the `format` value inside a serialized request.
fn format_text(req: &ChatRequest) -> String {
    let body = serde_json::to_string(req).expect("serializes");
    let start = body.find("\"format\":").expect("a format") + "\"format\":".len();
    let end = body
        .find(",\"options\":")
        .expect("options after the format");
    body[start..end].to_owned()
}

#[test]
fn format_is_sent_exactly_as_given() {
    // cb-ollama never reorders or rewrites the schema: the wire carries the value's own serialization.
    let schema = json!({
        "type": "object",
        "properties": {"entities": {"type": "array"}, "tags": {"type": "array"}, "verdict": {"type": "string"}},
        "required": ["entities", "tags", "verdict"]
    });
    let req = ChatRequest::new(
        FOUR,
        vec![msg("user", "x")],
        Think::Bool(false),
        &fast_cpu(),
    )
    .format(schema.clone());
    assert_eq!(format_text(&req), serde_json::to_string(&schema).unwrap());
}

/// §8.2 rule 3: fields are generated in schema order, so the declared order must reach Ollama. A `serde_json::Value`
/// keeps insertion order only with serde_json's `preserve_order` feature, which the workspace does not enable yet
/// (contract-change request of the `ollama` unit); without it every object's keys are sorted before cb-ollama sees
/// them.
#[test]
#[ignore = "needs serde_json's `preserve_order` feature in [workspace.dependencies] (cb-ollama contract-change request)"]
fn declared_property_order_reaches_the_wire() {
    let schema = json!({
        "type": "object",
        "properties": {"verdict_reason": {"type": "string"}, "dropped": {"type": "array"}, "verdict": {"type": "string"}},
        "required": ["verdict_reason", "dropped", "verdict"]
    });
    let req = ChatRequest::new(
        FOUR,
        vec![msg("user", "x")],
        Think::Bool(false),
        &fast_cpu(),
    )
    .format(schema);
    let text = format_text(&req);
    let pos = |k: &str| text.find(&format!("\"{k}\":")).unwrap();
    assert!(pos("type") < pos("properties"), "{text}");
    assert!(
        pos("verdict_reason") < pos("dropped") && pos("dropped") < pos("verdict"),
        "{text}"
    );
}

#[tokio::test]
async fn golden_requests_pass_the_testkit_invariants() {
    let mut recorded = Vec::new();
    for (_, req) in chat_cases() {
        recorded.push(RecordedRequest {
            path: "/api/chat".into(),
            body: serde_json::to_value(&req).unwrap(),
            at: tokio::time::Instant::now(),
        });
    }
    for (_, req) in embed_cases() {
        recorded.push(RecordedRequest {
            path: "/api/embed".into(),
            body: serde_json::to_value(&req).unwrap(),
            at: tokio::time::Instant::now(),
        });
    }
    assert_ollama_invariants(&recorded);
}
