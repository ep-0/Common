//! Test support: golden files, a small JSON Schema checker for the subset cb-prompts uses, and sample instances.

use std::fmt::Write as _;
use std::path::PathBuf;

use cb_types::PromptRequest;
use serde_json::{Map, Value};

/// Set to `1` to rewrite the golden files from the current renders.
pub const BLESS_ENV: &str = "CB_BLESS_GOLDEN";

/// The schema keywords cb-prompts may use (§8.2 rule 2).
const KEYWORDS: [&str; 9] = [
    "type",
    "properties",
    "required",
    "enum",
    "items",
    "minItems",
    "maxItems",
    "minLength",
    "maxLength",
];

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.txt"))
}

/// Compares `actual` with `tests/golden/{name}.txt` (line endings normalized). With `CB_BLESS_GOLDEN=1` the file is
/// (re)written instead.
pub fn assert_golden(name: &str, actual: &str) {
    let path = golden_path(name);
    if std::env::var(BLESS_ENV).is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(path.parent().expect("golden dir")).expect("create golden dir");
        std::fs::write(&path, actual).expect("write golden");
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "golden file {} is missing ({e}); run with {BLESS_ENV}=1 to create it",
            path.display()
        )
    });
    let expected = expected.replace("\r\n", "\n");
    if expected != actual {
        let line = expected
            .lines()
            .zip(actual.lines())
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
        panic!(
            "golden mismatch for {name} (first difference at line {}):\n--- expected\n{}\n--- actual\n{}\n\
             (run with {BLESS_ENV}=1 to accept)",
            line + 1,
            expected.lines().nth(line).unwrap_or("<end>"),
            actual.lines().nth(line).unwrap_or("<end>"),
        );
    }
}

/// A readable, stable rendering of a request and the schema its output is checked against.
pub fn render_request(p: &PromptRequest, schema: Option<&Value>) -> String {
    let mut out = String::new();
    let s = &p.sampling;
    writeln!(out, "prompt_id: {}", p.prompt_id).ok();
    writeln!(out, "version: {}", p.version).ok();
    writeln!(out, "family: {}", p.family).ok();
    writeln!(out, "task: {:?}", p.task).ok();
    writeln!(out, "think: {}", p.think).ok();
    writeln!(
        out,
        "sampling: temperature={} top_p={} top_k={} min_p={} presence_penalty={} repeat_penalty={} repeat_last_n={} \
         num_predict={} seed={:?} stop={:?}",
        s.temperature,
        s.top_p,
        s.top_k,
        s.min_p,
        s.presence_penalty,
        s.repeat_penalty,
        s.repeat_last_n,
        s.num_predict,
        s.seed,
        s.stop
    )
    .ok();
    writeln!(
        out,
        "ctx: {}",
        serde_json::to_string(&p.ctx).expect("ctx json")
    )
    .ok();
    for m in &p.messages {
        writeln!(out, "===== {:?}", m.role).ok();
        writeln!(out, "{}", m.content).ok();
    }
    if let Some(schema) = schema {
        writeln!(out, "===== schema").ok();
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(schema).expect("schema json")
        )
        .ok();
    }
    out
}

/// Structural rules every schema follows: only the supported keywords; every object lists all its properties as
/// required; every array has `items` and `maxItems` (and `minItems <= maxItems`); enums are non-empty and match
/// their type. Returns the problems found (empty = fine).
pub fn schema_problems(schema: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    shape(schema, "$", &mut problems);
    problems
}

fn shape(s: &Value, path: &str, problems: &mut Vec<String>) {
    let Some(obj) = s.as_object() else {
        problems.push(format!("{path}: schema is not an object"));
        return;
    };
    for key in obj.keys() {
        if !KEYWORDS.contains(&key.as_str()) {
            problems.push(format!("{path}: unsupported keyword `{key}`"));
        }
    }
    let ty = obj.get("type").and_then(Value::as_str).unwrap_or("");
    match ty {
        "object" => {
            let props = obj.get("properties").and_then(Value::as_object);
            let required: Vec<&str> = obj
                .get("required")
                .and_then(Value::as_array)
                .map(|r| r.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let Some(props) = props else {
                problems.push(format!("{path}: object without properties"));
                return;
            };
            let mut names: Vec<&str> = props.keys().map(String::as_str).collect();
            let mut req_sorted = required.clone();
            names.sort_unstable();
            req_sorted.sort_unstable();
            if names != req_sorted {
                problems.push(format!(
                    "{path}: required {required:?} differs from properties {names:?}"
                ));
            }
            for (k, v) in props {
                shape(v, &format!("{path}.{k}"), problems);
            }
        }
        "array" => {
            let max = obj.get("maxItems").and_then(Value::as_u64);
            let min = obj.get("minItems").and_then(Value::as_u64).unwrap_or(0);
            match max {
                None => problems.push(format!("{path}: array without maxItems")),
                Some(max) if min > max => {
                    problems.push(format!("{path}: minItems {min} > maxItems {max}"))
                }
                Some(_) => {}
            }
            match obj.get("items") {
                Some(items) => shape(items, &format!("{path}[]"), problems),
                None => problems.push(format!("{path}: array without items")),
            }
        }
        "string" | "integer" | "boolean" => {}
        other => problems.push(format!("{path}: unknown type `{other}`")),
    }
    if let Some(values) = obj.get("enum") {
        let values = values.as_array().cloned().unwrap_or_default();
        if values.is_empty() {
            problems.push(format!("{path}: empty enum"));
        }
        for v in &values {
            let ok = match ty {
                "string" => v.is_string(),
                "integer" => v.is_i64() || v.is_u64(),
                _ => false,
            };
            if !ok {
                problems.push(format!("{path}: enum value {v} does not match type {ty}"));
            }
        }
    }
}

/// Validates `value` against `schema` (the supported subset; unknown properties are errors).
pub fn instance_problems(schema: &Value, value: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    check(schema, value, "$", &mut problems);
    problems
}

fn check(s: &Value, v: &Value, path: &str, problems: &mut Vec<String>) {
    let ty = s["type"].as_str().unwrap_or("");
    match ty {
        "object" => {
            let Some(obj) = v.as_object() else {
                problems.push(format!("{path}: expected an object"));
                return;
            };
            let props = s["properties"].as_object().cloned().unwrap_or_default();
            for r in s["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !obj.contains_key(r) {
                    problems.push(format!("{path}: missing `{r}`"));
                }
            }
            for (k, val) in obj {
                match props.get(k) {
                    Some(ps) => check(ps, val, &format!("{path}.{k}"), problems),
                    None => problems.push(format!("{path}: unexpected `{k}`")),
                }
            }
        }
        "array" => {
            let Some(arr) = v.as_array() else {
                problems.push(format!("{path}: expected an array"));
                return;
            };
            let n = arr.len() as u64;
            if let Some(min) = s["minItems"].as_u64()
                && n < min
            {
                problems.push(format!("{path}: {n} items, fewer than {min}"));
            }
            if let Some(max) = s["maxItems"].as_u64()
                && n > max
            {
                problems.push(format!("{path}: {n} items, more than {max}"));
            }
            for (i, item) in arr.iter().enumerate() {
                check(&s["items"], item, &format!("{path}[{i}]"), problems);
            }
        }
        "string" => {
            let Some(text) = v.as_str() else {
                problems.push(format!("{path}: expected a string"));
                return;
            };
            let len = text.chars().count() as u64;
            if let Some(min) = s["minLength"].as_u64()
                && len < min
            {
                problems.push(format!("{path}: length {len} < {min}"));
            }
            if let Some(max) = s["maxLength"].as_u64()
                && len > max
            {
                problems.push(format!("{path}: length {len} > {max}"));
            }
        }
        "integer" => {
            if !(v.is_i64() || v.is_u64()) {
                problems.push(format!("{path}: expected an integer"));
            }
        }
        "boolean" => {
            if !v.is_boolean() {
                problems.push(format!("{path}: expected a boolean"));
            }
        }
        _ => problems.push(format!("{path}: unknown schema type")),
    }
    if let Some(values) = s.get("enum").and_then(Value::as_array)
        && !values.contains(v)
    {
        problems.push(format!("{path}: {v} is not one of {values:?}"));
    }
}

/// A minimal instance of `schema`: the first enum value, `"x"` strings (at least `minLength` long), `minItems` (at
/// least one) items, `0` integers, `false` booleans.
pub fn sample(schema: &Value) -> Value {
    if let Some(first) = schema
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|e| e.first())
    {
        return first.clone();
    }
    match schema["type"].as_str().unwrap_or("") {
        "object" => {
            let mut m = Map::new();
            for (k, v) in schema["properties"].as_object().into_iter().flatten() {
                m.insert(k.clone(), sample(v));
            }
            Value::Object(m)
        }
        "array" => {
            let max = schema["maxItems"].as_u64().unwrap_or(1);
            let n = schema["minItems"].as_u64().unwrap_or(1).max(1).min(max);
            Value::Array((0..n).map(|_| sample(&schema["items"])).collect())
        }
        "string" => {
            let n = schema["minLength"].as_u64().unwrap_or(1).max(1);
            Value::String("x".repeat(usize::try_from(n).expect("small")))
        }
        "integer" => Value::from(0),
        "boolean" => Value::Bool(false),
        _ => Value::Null,
    }
}

/// Property names of an object schema, sorted.
pub fn property_names(schema: &Value) -> Vec<String> {
    let mut names: Vec<String> = schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k.clone())
        .collect();
    names.sort();
    names
}

/// Keys of a serialized value (an object), sorted.
pub fn keys_of(v: &Value) -> Vec<String> {
    let mut keys: Vec<String> = v
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k.clone())
        .collect();
    keys.sort();
    keys
}
