//! Assertions over FakeOllama's recorded traffic (§12).

use std::collections::HashMap;
use std::fmt::Write as _;

use serde_json::Value;

use crate::ollama::{EvictionKind, FakeModel, RecordedRequest};
use crate::wire::{self, KeepAlive, LoadOpts};

/// The marker every JSON-task system prompt ends with (§8.4).
const JSON_MARKER: &str = "Answer with JSON";
/// The largest keep_alive accepted as a profile's finite value (the profiles use 10m, 15m and 30m). Anything longer is
/// effectively "forever" for §7.4's rule that an external server unloads our models by itself if we crash.
const MAX_KEEP_ALIVE_SECS: f64 = 24.0 * 3600.0;

/// Asserts the request invariants over every recorded `/api/chat` and `/api/embed` body (§12): every chat request
/// has `think`, `options.num_ctx`, `truncate:false` and `shift:false`; every JSON task has `think:false` and a
/// `format`; every embed request has `truncate:true`; every `keep_alive` is the profile's finite value; and between
/// two unloads of a model (a `keep_alive:0` request) all requests to it carry identical load-time options
/// (`num_ctx`, `num_gpu`, `num_thread`, `draft_num_predict`). The log is segmented at each unload.
///
/// Details: a JSON task is a chat request with a `format`, or one whose system prompt carries the "Answer with JSON"
/// marker of §8.4. A load request (a chat without messages, or an `/api/generate` without a prompt) is checked for
/// `options.num_ctx`, its keep_alive and the segment's options only (it generates nothing). Within a segment the
/// keep_alive (compared in seconds, so `"10m"` equals `600`) must not change either, since each model has one profile
/// value. A keep_alive is "finite" when it is not negative and at most 24 hours. A `keep_alive:0` request ends its
/// model's segment; a chat that generates with `keep_alive:0` is checked first.
///
/// Load options are compared the way Ollama's reload check (and FakeOllama) sees them: with Ollama's defaults filled
/// in (`num_ctx` 4096, `num_gpu` -1, `num_thread` 0, `draft_num_predict` 4), so an absent option and its explicit
/// default are the same value and never count as a change.
/// Every violation is listed, with its request index, in one panic message.
#[track_caller]
pub fn assert_ollama_invariants(reqs: &[RecordedRequest]) {
    let violations = ollama_violations(reqs);
    if !violations.is_empty() {
        let mut msg = format!(
            "{} Ollama request invariant violation(s):",
            violations.len()
        );
        for v in &violations {
            let _ = write!(msg, "\n  - {v}");
        }
        panic!("{msg}");
    }
}

/// The options and keep_alive every request of the current segment of one model must repeat.
struct Segment {
    first: usize,
    /// As sent (for messages).
    raw: [Option<f64>; 4],
    /// With Ollama's defaults filled in (compared).
    options: [i64; 4],
    keep_alive: Option<f64>,
}

/// One option for a message: its value as sent, or "absent" with the default Ollama fills in.
fn show_option(raw: Option<f64>, normalized: i64) -> String {
    raw.map_or_else(
        || format!("absent (default {normalized})"),
        |x| x.to_string(),
    )
}

/// Every violation, in request order (the panic-free core of [`assert_ollama_invariants`]).
pub(crate) fn ollama_violations(reqs: &[RecordedRequest]) -> Vec<String> {
    let mut out = Vec::new();
    let mut segments: HashMap<String, Segment> = HashMap::new();
    for (i, r) in reqs.iter().enumerate() {
        let kind = match r.path.as_str() {
            "/api/chat" => Kind::Chat,
            "/api/embed" => Kind::Embed,
            "/api/generate" => Kind::Generate,
            _ => continue,
        };
        let body = &r.body;
        let mut bad = |what: String| out.push(format!("request #{i} ({}): {what}", r.path));
        let Some(obj) = body.as_object() else {
            bad(format!("body is not a JSON object: {body}"));
            continue;
        };
        let Some(model) = obj
            .get("model")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
        else {
            bad("no `model`".to_owned());
            continue;
        };
        let keep_alive = match obj.get("keep_alive") {
            None | Some(Value::Null) => {
                bad(format!(
                    "`{model}`: no `keep_alive` (Ollama's default applies, not the profile's)"
                ));
                None
            }
            Some(v) => match wire::parse_keep_alive(v) {
                Ok(Some(KeepAlive::Secs(s))) => {
                    if s > MAX_KEEP_ALIVE_SECS {
                        bad(format!(
                            "`{model}`: keep_alive {v} is {s}s, more than 24 h: effectively forever, not a \
                             profile's finite value"
                        ));
                    }
                    Some(s)
                }
                Ok(Some(KeepAlive::Forever)) => {
                    bad(format!(
                        "`{model}`: keep_alive {v} is not finite (negative = forever)"
                    ));
                    None
                }
                Ok(None) => None,
                Err(e) => {
                    bad(format!("`{model}`: keep_alive {v} does not parse: {e}"));
                    None
                }
            },
        };
        let unload = keep_alive.is_some_and(|s| KeepAlive::Secs(s).is_unload());
        let generates = match kind {
            Kind::Chat => obj
                .get("messages")
                .and_then(Value::as_array)
                .is_some_and(|m| !m.is_empty()),
            Kind::Generate => obj
                .get("prompt")
                .and_then(Value::as_str)
                .is_some_and(|p| !p.is_empty()),
            Kind::Embed => true,
        };
        if unload && !generates {
            segments.remove(model);
            continue;
        }

        let options = obj.get("options");
        match kind {
            Kind::Chat => {
                check_num_ctx(options, model, &mut bad);
                if generates {
                    check_chat(obj, model, &mut bad);
                }
            }
            Kind::Embed => {
                if obj.get("truncate") != Some(&Value::Bool(true)) {
                    bad(format!("`{model}`: embed without `truncate: true`"));
                }
            }
            Kind::Generate => {}
        }

        let raw = LoadOpts::KEYS.map(|k| wire::as_number(options.and_then(|o| o.get(k))));
        let values = LoadOpts::from_options(options).values();
        match segments.get(model) {
            Some(seg) => {
                for (j, k) in LoadOpts::KEYS.iter().enumerate() {
                    if values[j] != seg.options[j] {
                        bad(format!(
                            "`{model}`: options.{k} is {} but was {} at request #{} with no unload in between \
                             (Ollama would reload the model)",
                            show_option(raw[j], values[j]),
                            show_option(seg.raw[j], seg.options[j]),
                            seg.first
                        ));
                    }
                }
                if !unload
                    && keep_alive.is_some()
                    && seg.keep_alive.is_some()
                    && keep_alive != seg.keep_alive
                {
                    bad(format!(
                        "`{model}`: keep_alive {}s differs from {}s at request #{} (one profile value per model)",
                        show(keep_alive),
                        show(seg.keep_alive),
                        seg.first
                    ));
                }
            }
            None => {
                segments.insert(
                    model.to_owned(),
                    Segment {
                        first: i,
                        raw,
                        options: values,
                        keep_alive: keep_alive.filter(|_| !unload),
                    },
                );
            }
        }
        if unload {
            segments.remove(model);
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Kind {
    Chat,
    Embed,
    Generate,
}

fn show(v: Option<f64>) -> String {
    v.map_or_else(|| "absent".to_owned(), |x| x.to_string())
}

fn check_num_ctx(options: Option<&Value>, model: &str, bad: &mut impl FnMut(String)) {
    let num_ctx = options.and_then(|o| o.get("num_ctx"));
    if !num_ctx.and_then(Value::as_u64).is_some_and(|n| n > 0) {
        bad(format!(
            "`{model}`: options.num_ctx must be a positive integer, got {}",
            num_ctx.map_or_else(|| "nothing".to_owned(), Value::to_string)
        ));
    }
}

fn check_chat(obj: &serde_json::Map<String, Value>, model: &str, bad: &mut impl FnMut(String)) {
    let think = obj.get("think").filter(|t| !t.is_null());
    if think.is_none() {
        bad(format!("`{model}`: chat without an explicit `think`"));
    }
    if obj.get("truncate") != Some(&Value::Bool(false)) {
        bad(format!("`{model}`: chat without `truncate: false`"));
    }
    if obj.get("shift") != Some(&Value::Bool(false)) {
        bad(format!("`{model}`: chat without `shift: false`"));
    }
    let has_format = obj.get("format").is_some_and(|f| !f.is_null());
    let marked = obj
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m.get("role").and_then(Value::as_str) == Some("system"))
        .filter_map(|m| m.get("content").and_then(Value::as_str))
        .any(|c| c.contains(JSON_MARKER));
    if marked && !has_format {
        bad(format!(
            "`{model}`: JSON task (system prompt says \"{JSON_MARKER}\") without a `format`"
        ));
    }
    if (marked || has_format) && think.is_some_and(|t| t != &Value::Bool(false)) {
        bad(format!(
            "`{model}`: JSON task with think {} (must be false)",
            think.map_or_else(String::new, Value::to_string)
        ));
    }
}

/// The lifecycle invariant (§12): every foreign eviction must be in `approved` (models the test's FakeAsker allowed).
#[track_caller]
pub fn assert_no_unapproved_foreign_eviction(
    evictions: &[(usize, String, EvictionKind)],
    approved: &[String],
) {
    let unapproved: Vec<&(usize, String, EvictionKind)> = evictions
        .iter()
        .filter(|(_, model, _)| !approved.iter().any(|a| a == model))
        .collect();
    assert!(
        unapproved.is_empty(),
        "unapproved foreign-model evictions (request index, model, how): {unapproved:?}"
    );
}

/// Additive (beyond §4.17): asserts §7.2's rule that cb-llm sends only `think` values a model lists in `/api/show`
/// `thinking.values`. Every recorded `/api/chat` and `/api/generate` request that carries a non-null `think` for a
/// model of `models` with a non-empty `thinking_values` must use one of those values exactly (`true` and `"true"`
/// differ). Unload requests (nothing to generate, `keep_alive: 0`) are skipped: Ollama answers them before reading
/// `think`. Requests for models not in `models`, or with no listed values, are not checked.
///
/// Ollama 0.40.22 does not refuse an unlisted value: `ResolveThinking` silently falls back to the model's default
/// level (and `think:false` becomes the lowest level when `false` is not listed), so FakeOllama accepts it too. This
/// check is what catches it. Every violation is listed, with its request index, in one panic message.
#[track_caller]
pub fn assert_think_values(reqs: &[RecordedRequest], models: &[FakeModel]) {
    let violations = think_violations(reqs, models);
    if !violations.is_empty() {
        let mut msg = format!("{} unlisted `think` value(s):", violations.len());
        for v in &violations {
            let _ = write!(msg, "\n  - {v}");
        }
        panic!("{msg}");
    }
}

/// The panic-free core of [`assert_think_values`].
pub(crate) fn think_violations(reqs: &[RecordedRequest], models: &[FakeModel]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, r) in reqs.iter().enumerate() {
        let generates = match r.path.as_str() {
            "/api/chat" => r
                .body
                .get("messages")
                .and_then(Value::as_array)
                .is_some_and(|m| !m.is_empty()),
            "/api/generate" => r
                .body
                .get("prompt")
                .and_then(Value::as_str)
                .is_some_and(|p| !p.is_empty()),
            _ => continue,
        };
        let unload = r
            .body
            .get("keep_alive")
            .and_then(|k| wire::parse_keep_alive(k).ok().flatten())
            .is_some_and(KeepAlive::is_unload);
        if unload && !generates {
            continue;
        }
        let Some(think) = r.body.get("think").filter(|t| !t.is_null()) else {
            continue;
        };
        let Some(model) = r.body.get("model").and_then(Value::as_str) else {
            continue;
        };
        let Some(listed) = models
            .iter()
            .find(|m| m.name == model)
            .map(|m| &m.thinking_values)
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        if !listed.contains(think) {
            out.push(format!(
                "request #{i} ({}): `{model}`: think {think} is not among its thinking.values {}",
                r.path,
                Value::Array(listed.clone())
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::time::Instant;

    use super::*;

    fn rec(path: &str, body: Value) -> RecordedRequest {
        RecordedRequest {
            path: path.to_owned(),
            body,
            at: Instant::now(),
        }
    }

    fn chat(model: &str, num_ctx: u32) -> Value {
        json!({
            "model": model,
            "messages": [
                {"role": "system", "content": "You are a helpful partner."},
                {"role": "user", "content": "hello"}
            ],
            "stream": true,
            "think": false,
            "options": {"num_ctx": num_ctx, "temperature": 0.7, "num_predict": 600},
            "keep_alive": "10m",
            "truncate": false,
            "shift": false
        })
    }

    fn json_task(model: &str) -> Value {
        let mut v = chat(model, 8192);
        v["messages"][0]["content"] = json!("Fill in the fields. Answer with JSON only.");
        v["format"] = json!({"type": "object"});
        v
    }

    fn embed(model: &str) -> Value {
        json!({
            "model": model, "input": ["a"], "truncate": true,
            "options": {"num_ctx": 2048, "num_gpu": 0}, "keep_alive": "30m"
        })
    }

    fn unload(model: &str) -> Value {
        json!({"model": model, "keep_alive": 0})
    }

    fn load(model: &str, num_ctx: u32) -> Value {
        json!({"model": model, "messages": [], "options": {"num_ctx": num_ctx}, "keep_alive": "10m"})
    }

    #[test]
    fn a_clean_log_passes() {
        let reqs = vec![
            rec("/api/version", Value::Null),
            rec("/api/chat", load("qwen3.5:9b", 8192)),
            rec("/api/chat", chat("qwen3.5:9b", 8192)),
            rec("/api/chat", json_task("qwen3.5:9b")),
            rec("/api/embed", embed("qwen3-embedding:0.6b")),
            rec("/api/embed", embed("qwen3-embedding:0.6b")),
            rec("/api/show", json!({"model": "qwen3.5:9b"})),
        ];
        assert_ollama_invariants(&reqs);
        assert_ollama_invariants(&[]);
    }

    #[test]
    fn an_unload_starts_a_new_segment() {
        let reqs = vec![
            rec("/api/chat", chat("qwen3.5:9b", 8192)),
            rec("/api/generate", unload("qwen3.5:9b")),
            rec("/api/chat", chat("qwen3.5:9b", 12288)),
            // A chat that generates and unloads also ends the segment.
            rec("/api/chat", {
                let mut c = chat("qwen3.5:9b", 12288);
                c["keep_alive"] = json!(0);
                c
            }),
            rec("/api/chat", chat("qwen3.5:9b", 16384)),
        ];
        assert_ollama_invariants(&reqs);
    }

    #[test]
    fn segments_are_per_model() {
        let reqs = vec![
            rec("/api/chat", chat("qwen3.5:9b", 8192)),
            rec("/api/chat", chat("qwen3.5:4b", 4096)),
            rec("/api/generate", unload("qwen3.5:4b")),
            rec("/api/chat", chat("qwen3.5:9b", 12288)),
        ];
        let v = ollama_violations(&reqs);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(
            v[0].starts_with("request #3") && v[0].contains("num_ctx") && v[0].contains("#0"),
            "{v:?}"
        );
    }

    #[test]
    fn option_changes_without_unload_are_violations() {
        let mut cpu = chat("qwen3.5:4b", 4096);
        cpu["options"]["num_gpu"] = json!(0);
        let reqs = vec![
            rec("/api/chat", chat("qwen3.5:4b", 4096)),
            rec("/api/chat", cpu),
            rec("/api/chat", {
                let mut c = chat("qwen3.5:4b", 4096);
                c["options"]["draft_num_predict"] = json!(0);
                c["options"]["num_thread"] = json!(6);
                c
            }),
        ];
        let v = ollama_violations(&reqs);
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].contains("num_gpu is 0 but was absent"));
        assert!(v[1].contains("num_thread") && v[2].contains("draft_num_predict"));
    }

    #[test]
    fn absent_options_equal_their_ollama_defaults_like_the_fake() {
        let mut explicit = chat("qwen3.5:4b", 4096);
        explicit["options"]["num_gpu"] = json!(-1);
        explicit["options"]["num_thread"] = json!(0);
        explicit["options"]["draft_num_predict"] = json!(4);
        let mut embed_default_ctx = embed("e");
        embed_default_ctx["options"] = json!({"num_gpu": 0});
        let mut embed_explicit_ctx = embed("e");
        embed_explicit_ctx["options"] = json!({"num_gpu": 0, "num_ctx": 4096});
        let reqs = vec![
            rec("/api/chat", chat("qwen3.5:4b", 4096)),
            rec("/api/chat", explicit),
            rec("/api/embed", embed_default_ctx),
            rec("/api/embed", embed_explicit_ctx),
        ];
        assert_eq!(ollama_violations(&reqs), Vec::<String>::new());
        // A real change is still reported, with the default named.
        let mut cpu = chat("qwen3.5:4b", 4096);
        cpu["options"]["num_gpu"] = json!(0);
        let v = ollama_violations(&[
            rec("/api/chat", chat("qwen3.5:4b", 4096)),
            rec("/api/chat", cpu),
        ]);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(
            v[0].contains("num_gpu is 0 but was absent (default -1)"),
            "{v:?}"
        );
    }

    #[test]
    fn near_forever_keep_alives_are_not_finite_profile_values() {
        let mut year = chat("a", 8192);
        year["keep_alive"] = json!("8760h");
        let mut huge = chat("b", 8192);
        huge["keep_alive"] = json!(1e300);
        let mut overflow = chat("c", 8192);
        overflow["keep_alive"] = json!("2562048h");
        let mut day = chat("d", 8192);
        day["keep_alive"] = json!("24h");
        let v = ollama_violations(&[
            rec("/api/chat", year),
            rec("/api/chat", huge),
            rec("/api/chat", overflow),
            rec("/api/chat", day),
        ]);
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].starts_with("request #0") && v[0].contains("more than 24 h"));
        assert!(v[1].starts_with("request #1") && v[1].contains("more than 24 h"));
        assert!(v[2].starts_with("request #2") && v[2].contains("does not parse"));
    }

    fn model(name: &str, values: Vec<Value>) -> FakeModel {
        FakeModel {
            name: name.to_owned(),
            size: 1,
            capabilities: vec!["completion".into(), "thinking".into()],
            thinking_values: values,
        }
    }

    #[test]
    fn think_values_must_be_listed() {
        let models = [
            model("qwen3.5:9b", vec![json!(false), json!(true)]),
            model("qwen4:35b", vec![json!("low"), json!("high")]),
            model("unlisted", vec![]),
        ];
        let with_think = |m: &str, t: Value| {
            let mut c = chat(m, 8192);
            c["think"] = t;
            c
        };
        let reqs = vec![
            rec("/api/chat", chat("qwen3.5:9b", 8192)),
            rec("/api/chat", with_think("qwen3.5:9b", json!(true))),
            rec("/api/chat", with_think("qwen3.5:9b", json!("high"))),
            rec("/api/chat", with_think("qwen4:35b", json!(false))),
            rec("/api/chat", with_think("qwen4:35b", json!("high"))),
            rec("/api/chat", with_think("unlisted", json!("max"))),
            rec("/api/chat", with_think("unknown:1b", json!("max"))),
            rec(
                "/api/generate",
                json!({"model": "qwen3.5:9b", "prompt": "p", "think": "true", "keep_alive": "10m"}),
            ),
            // An unload is answered before `think` is read.
            rec(
                "/api/generate",
                json!({"model": "qwen3.5:9b", "think": "high", "keep_alive": 0}),
            ),
            rec("/api/embed", embed("qwen3.5:9b")),
        ];
        let v = think_violations(&reqs, &models);
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].starts_with("request #2") && v[0].contains("think \"high\""));
        assert!(v[1].starts_with("request #3") && v[1].contains("[\"low\",\"high\"]"));
        assert!(v[2].starts_with("request #7") && v[2].contains("think \"true\""));
        assert_think_values(&reqs[..2], &models);
        let caught = std::panic::catch_unwind(|| assert_think_values(&reqs, &models));
        let msg = *caught.unwrap_err().downcast::<String>().unwrap();
        assert!(msg.starts_with("3 unlisted `think` value(s)"), "{msg}");
    }

    #[test]
    fn chat_field_violations_are_listed() {
        let mut c = chat("m", 8192);
        let o = c.as_object_mut().unwrap();
        o.remove("think");
        o.insert("truncate".into(), json!(true));
        o.remove("shift");
        let mut no_ctx = chat("n", 8192);
        no_ctx["options"] = json!({"temperature": 0.2});
        let v = ollama_violations(&[rec("/api/chat", c), rec("/api/chat", no_ctx)]);
        assert_eq!(v.len(), 4, "{v:?}");
        assert!(v[0].contains("think") && v[1].contains("truncate") && v[2].contains("shift"));
        assert!(v[3].contains("num_ctx"));
    }

    #[test]
    fn json_tasks_need_think_false_and_a_format() {
        let mut thinking = json_task("m");
        thinking["think"] = json!(true);
        let mut unformatted = json_task("m");
        unformatted.as_object_mut().unwrap().remove("format");
        let mut formatted_dialogue = chat("m", 8192);
        formatted_dialogue["format"] = json!("json");
        formatted_dialogue["think"] = json!("high");
        let v = ollama_violations(&[
            rec("/api/chat", thinking),
            rec("/api/chat", unformatted),
            rec("/api/chat", formatted_dialogue),
        ]);
        assert_eq!(v.len(), 3, "{v:?}");
        assert!(v[0].contains("think true"));
        assert!(v[1].contains("without a `format`"));
        assert!(v[2].contains("think \"high\""));
    }

    #[test]
    fn keep_alive_must_be_finite_present_and_stable() {
        let mut forever = chat("a", 8192);
        forever["keep_alive"] = json!(-1);
        let mut absent = chat("b", 8192);
        absent.as_object_mut().unwrap().remove("keep_alive");
        let mut garbage = chat("c", 8192);
        garbage["keep_alive"] = json!("ten minutes");
        let mut same_in_seconds = chat("d", 8192);
        same_in_seconds["keep_alive"] = json!(600);
        let mut changed = chat("d", 8192);
        changed["keep_alive"] = json!("5m");
        let v = ollama_violations(&[
            rec("/api/chat", forever),
            rec("/api/chat", absent),
            rec("/api/chat", garbage),
            rec("/api/chat", chat("d", 8192)),
            rec("/api/chat", same_in_seconds),
            rec("/api/chat", changed),
        ]);
        assert_eq!(v.len(), 4, "{v:?}");
        assert!(v[0].contains("not finite"));
        assert!(v[1].contains("no `keep_alive`"));
        assert!(v[2].contains("does not parse"));
        assert!(v[3].starts_with("request #5") && v[3].contains("300s differs from 600s"));
    }

    #[test]
    fn embeds_need_truncate_true() {
        let mut e = embed("e");
        e["truncate"] = json!(false);
        let v = ollama_violations(&[
            rec("/api/embed", e),
            rec("/api/embed", json!("not an object")),
        ]);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].contains("truncate: true"));
        assert!(v[1].contains("not a JSON object"));
    }

    #[test]
    #[should_panic(expected = "2 Ollama request invariant violation(s)")]
    fn the_assertion_panics_with_every_violation() {
        let mut a = chat("m", 8192);
        a["shift"] = json!(true);
        let mut b = embed("e");
        b["truncate"] = json!(false);
        assert_ollama_invariants(&[rec("/api/chat", a), rec("/api/embed", b)]);
    }

    #[test]
    fn approved_evictions_pass() {
        let ev = vec![(3, "qwen3.5:9b".to_owned(), EvictionKind::KeepAliveZero)];
        assert_no_unapproved_foreign_eviction(&ev, &["qwen3.5:9b".to_owned()]);
        assert_no_unapproved_foreign_eviction(&[], &[]);
    }

    #[test]
    #[should_panic(expected = "unapproved foreign-model evictions")]
    fn an_unapproved_eviction_fails() {
        let ev = vec![
            (1, "qwen3.5:9b".to_owned(), EvictionKind::Reload),
            (4, "llama3:8b".to_owned(), EvictionKind::LruOrVram),
        ];
        assert_no_unapproved_foreign_eviction(&ev, &["qwen3.5:9b".to_owned()]);
    }
}
