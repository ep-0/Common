//! FakeOllama over real HTTP: endpoints, scripted replies, load/unload metrics, foreign models, faults and timing.

mod common;

use std::time::Duration;

use cb_testkit::{
    EvictionKind, FakeFootprint, FakeLoaded, FakeModel, FakeOllama, OllamaScript, ScriptedReply,
    assert_no_unapproved_foreign_eviction, assert_ollama_invariants,
};
use common::{eventually, get, open, post};
use serde_json::{Value, json};
use tokio::time::Instant;

const NINE: &str = "qwen3.5:9b";
const FOUR: &str = "qwen3.5:4b";
const EMBED: &str = "qwen3-embedding:0.6b";

fn chat_model(name: &str, size: u64) -> FakeModel {
    FakeModel {
        name: name.into(),
        size,
        capabilities: vec![
            "completion".into(),
            "vision".into(),
            "tools".into(),
            "thinking".into(),
        ],
        thinking_values: vec![json!(false), json!(true)],
    }
}

fn embed_model() -> FakeModel {
    FakeModel {
        name: EMBED.into(),
        size: 639_152_592,
        capabilities: vec!["embedding".into()],
        thinking_values: vec![],
    }
}

fn script(replies: Vec<(&str, Vec<ScriptedReply>)>) -> OllamaScript {
    OllamaScript {
        models: vec![
            chat_model(NINE, 6_600_000_000),
            chat_model(FOUR, 3_324_173_934),
            embed_model(),
        ],
        replies: replies
            .into_iter()
            .map(|(k, r)| (k.to_owned(), r))
            .collect(),
        ..OllamaScript::default()
    }
}

/// A chat request shaped like cb-ollama's `ChatRequest` (§4.5).
fn chat(model: &str, system: &str, user: &str, num_ctx: u32) -> Value {
    json!({
        "model": model,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
        "stream": true,
        "think": false,
        "options": {"num_ctx": num_ctx, "temperature": 0.7},
        "keep_alive": "10m",
        "truncate": false,
        "shift": false
    })
}

fn url(fake: &FakeOllama, path: &str) -> String {
    format!("{}{path}", fake.base_url())
}

/// Every content piece and the final line of a streamed chat.
async fn stream_chat(fake: &FakeOllama, body: &Value) -> (String, String, Value) {
    let resp = post(&url(fake, "/api/chat"), body).await;
    assert_eq!(resp.status, 200, "{}", resp.text());
    assert_eq!(resp.header("content-type"), Some("application/x-ndjson"));
    let lines = resp.lines();
    let (last, pieces) = lines.split_last().expect("at least one line");
    let mut thinking = String::new();
    let mut content = String::new();
    for l in pieces {
        assert_eq!(l["done"], false, "{l}");
        assert_eq!(l["model"], body["model"]);
        content.push_str(l["message"]["content"].as_str().expect("message.content"));
        if let Some(t) = l["message"]["thinking"].as_str() {
            thinking.push_str(t);
        }
    }
    (thinking, content, last.clone())
}

#[tokio::test]
async fn metadata_endpoints_have_ollamas_shapes() {
    let fake = FakeOllama::start(script(vec![])).await;
    assert!(fake.base_url().starts_with("http://127.0.0.1:"));
    assert!(!fake.base_url().ends_with('/'));

    assert_eq!(
        get(&url(&fake, "/api/version")).await.json(),
        json!({"version": "0.40.22"})
    );
    let root = get(&url(&fake, "/")).await;
    assert_eq!(
        (root.status, root.text().as_str()),
        (200, "Ollama is running")
    );

    let tags = get(&url(&fake, "/api/tags")).await.json();
    let models = tags["models"].as_array().unwrap();
    assert_eq!(models.len(), 3);
    let nine = &models[0];
    assert_eq!(nine["name"], NINE);
    assert_eq!(nine["model"], NINE);
    assert_eq!(nine["size"], 6_600_000_000_u64);
    assert_eq!(nine["digest"].as_str().unwrap().len(), 64);
    assert_eq!(nine["details"]["family"], "qwen35");
    assert_eq!(nine["details"]["parameter_size"], "9B");
    assert_eq!(nine["details"]["quantization_level"], "Q4_K_M");
    assert!(nine["details"]["context_length"].as_u64().unwrap() > 0);
    assert_eq!(nine["capabilities"][3], "thinking");
    assert!(nine["modified_at"].as_str().unwrap().contains('T'));

    let show = post(&url(&fake, "/api/show"), &json!({"model": NINE}))
        .await
        .json();
    assert_eq!(
        show["capabilities"],
        json!(["completion", "vision", "tools", "thinking"])
    );
    assert_eq!(show["thinking"]["values"], json!([false, true]));
    assert_eq!(show["requires"], "0.30.0");
    assert_eq!(show["model_info"]["general.architecture"], "qwen35");
    assert_eq!(show["model_info"]["qwen35.context_length"], 262_144);
    assert!(show["parameters"].as_str().unwrap().contains("temperature"));
    let show_embed = post(&url(&fake, "/api/show"), &json!({"model": EMBED}))
        .await
        .json();
    assert_eq!(show_embed["model_info"]["qwen3.embedding_length"], 1024);
    assert!(show_embed.get("thinking").is_none());

    let missing = post(&url(&fake, "/api/show"), &json!({"model": "nope:1b"})).await;
    assert_eq!(missing.status, 404);
    assert_eq!(
        missing.json(),
        json!({"error": "model 'nope:1b' not found"})
    );

    assert_eq!(
        get(&url(&fake, "/api/ps")).await.json(),
        json!({"models": []})
    );
    assert_eq!(get(&url(&fake, "/api/nothing")).await.status, 404);
    assert_eq!(get(&url(&fake, "/api/chat")).await.status, 405);

    let reqs = fake.requests();
    assert_eq!(reqs.len(), 9);
    assert_eq!(reqs[0].path, "/api/version");
    assert_eq!(reqs[0].body, Value::Null);
    assert_eq!(reqs[3].path, "/api/show");
    assert_eq!(reqs[3].body, json!({"model": NINE}));
    assert_no_unapproved_foreign_eviction(&fake.foreign_evictions(), &[]);
}

#[tokio::test]
async fn chat_streams_the_scripted_reply_with_load_metrics() {
    let fake = FakeOllama::start(script(vec![
        (
            "PROMPT-ANALYZE",
            vec![ScriptedReply::Content(
                r#"{"kind":"thought","title":"Writing as discovery"}"#.into(),
            )],
        ),
        ("", vec![ScriptedReply::Content("Catch-all reply.".into())]),
    ]))
    .await;
    let body = chat(
        NINE,
        "PROMPT-ANALYZE v1. Answer with JSON only.",
        "an entry",
        8192,
    );
    let mut body = body;
    body["format"] = json!({"type": "object"});

    let (_, content, done) = stream_chat(&fake, &body).await;
    assert_eq!(
        content,
        r#"{"kind":"thought","title":"Writing as discovery"}"#
    );
    assert_eq!(done["done"], true);
    assert_eq!(done["done_reason"], "stop");
    assert_eq!(done["message"]["content"], "");
    let load = done["load_duration"].as_u64().unwrap();
    assert!(load > 1_000_000_000, "first request loads: {load}");
    for key in [
        "total_duration",
        "prompt_eval_count",
        "prompt_eval_duration",
        "eval_count",
        "eval_duration",
    ] {
        assert!(done[key].as_u64().unwrap() > 0, "{key}: {done}");
    }
    assert_eq!(done["prompt_eval_cached_count"], 0);
    assert!(done["created_at"].as_str().unwrap().ends_with('Z'));

    // Resident now: a few milliseconds.
    let (_, again, done) = stream_chat(&fake, &body).await;
    assert_eq!(again, content);
    assert!(done["load_duration"].as_u64().unwrap() < 100_000_000);

    // Any other system prompt gets the catch-all.
    let (_, other, _) = stream_chat(&fake, &chat(NINE, "PROMPT-DIALOGUE", "hi", 8192)).await;
    assert_eq!(other, "Catch-all reply.");

    let ps = get(&url(&fake, "/api/ps")).await.json();
    let m = &ps["models"][0];
    assert_eq!(m["name"], NINE);
    assert_eq!(m["context_length"], 8192);
    assert_eq!(m["size"], m["size_vram"]);
    assert!(m["size"].as_u64().unwrap() > 6_600_000_000);
    let expires = m["expires_at"].as_str().unwrap();
    assert_eq!(
        expires.split('.').nth(1).map(|f| f.len()),
        Some(7 + 6),
        "{expires}"
    );

    assert_eq!(fake.disconnects(), 0);
    assert_ollama_invariants(&fake.requests());
    assert_no_unapproved_foreign_eviction(&fake.foreign_evictions(), &[]);
}

#[tokio::test]
async fn changed_load_options_reload_and_keep_alive_zero_unloads() {
    let fake = FakeOllama::start(script(vec![])).await;
    let (_, _, first) = stream_chat(&fake, &chat(NINE, "s", "u", 8192)).await;
    assert!(first["load_duration"].as_u64().unwrap() > 1_000_000_000);
    let (_, _, reload) = stream_chat(&fake, &chat(NINE, "s", "u", 12288)).await;
    assert!(
        reload["load_duration"].as_u64().unwrap() > 1_000_000_000,
        "a different num_ctx reloads"
    );
    let ps = get(&url(&fake, "/api/ps")).await.json();
    assert_eq!(ps["models"].as_array().unwrap().len(), 1);
    assert_eq!(ps["models"][0]["context_length"], 12288);

    // A CPU load of the 4B: size_vram 0.
    let mut cpu = chat(FOUR, "s", "u", 4096);
    cpu["options"]["num_gpu"] = json!(0);
    stream_chat(&fake, &cpu).await;
    let ps = get(&url(&fake, "/api/ps")).await.json();
    let four = ps["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == FOUR)
        .unwrap()
        .clone();
    assert_eq!(four["size_vram"], 0);

    // Load (no messages) and unload (/api/generate with keep_alive 0) answer without durations.
    let load = post(
        &url(&fake, "/api/chat"),
        &json!({"model": NINE, "messages": [], "options": {"num_ctx": 16384}, "keep_alive": "10m"}),
    )
    .await;
    assert_eq!(
        load.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    let load = load.json();
    assert_eq!(load["done_reason"], "load");
    assert_eq!(load["done"], true);
    assert!(load.get("load_duration").is_none());
    let unload = post(
        &url(&fake, "/api/generate"),
        &json!({"model": NINE, "keep_alive": 0}),
    )
    .await
    .json();
    assert_eq!(unload["done_reason"], "unload");
    assert_eq!(unload["response"], "");
    let ps = get(&url(&fake, "/api/ps")).await.json();
    let names: Vec<&str> = ps["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, [FOUR]);

    // keep_alive -1: about 292 years ahead.
    let mut forever = chat(FOUR, "s", "u", 4096);
    forever["options"]["num_gpu"] = json!(0);
    forever["keep_alive"] = json!(-1);
    stream_chat(&fake, &forever).await;
    let ps = get(&url(&fake, "/api/ps")).await.json();
    let year: i32 = ps["models"][0]["expires_at"].as_str().unwrap()[..4]
        .parse()
        .unwrap();
    assert!(year > 2300, "{year}");

    let bad = post(
        &url(&fake, "/api/chat"),
        &json!({"model": NINE, "messages": [], "keep_alive": "ten"}),
    )
    .await;
    assert_eq!(bad.status, 400);
    assert!(
        bad.json()["error"]
            .as_str()
            .unwrap()
            .contains("time: invalid duration")
    );
    let missing = post(&url(&fake, "/api/chat"), &chat("nope:1b", "s", "u", 4096)).await;
    assert_eq!(missing.status, 404);
}

#[tokio::test]
async fn thinking_length_and_non_streamed_replies() {
    let fake = FakeOllama::start(script(vec![
        (
            "THINK",
            vec![ScriptedReply::WithThinking {
                thinking: "Let me weigh both sides first.".into(),
                content: "The second objection is stronger.".into(),
            }],
        ),
        (
            "LONG",
            vec![ScriptedReply::Length(
                "This answer was cut off by num predict".into(),
            )],
        ),
        (
            "MANY",
            vec![ScriptedReply::Content(
                "one two three four five six seven eight".into(),
            )],
        ),
    ]))
    .await;
    let mut think = chat(NINE, "THINK", "go deeper", 8192);
    think["think"] = json!(true);
    let (thinking, content, done) = stream_chat(&fake, &think).await;
    assert_eq!(thinking, "Let me weigh both sides first.");
    assert_eq!(content, "The second objection is stronger.");
    assert_eq!(done["done_reason"], "stop");

    let (_, content, done) = stream_chat(&fake, &chat(NINE, "LONG", "x", 8192)).await;
    assert_eq!(content, "This answer was cut off by num predict");
    assert_eq!(done["done_reason"], "length");

    let mut capped = chat(NINE, "MANY", "x", 8192);
    capped["options"]["num_predict"] = json!(3);
    let (_, content, done) = stream_chat(&fake, &capped).await;
    assert_eq!(content, "one two three ");
    assert_eq!(done["done_reason"], "length");
    assert_eq!(done["eval_count"], 3);

    think["stream"] = json!(false);
    let whole = post(&url(&fake, "/api/chat"), &think).await;
    assert_eq!(
        whole.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    let whole = whole.json();
    assert_eq!(
        whole["message"]["content"],
        "The second objection is stronger."
    );
    assert_eq!(
        whole["message"]["thinking"],
        "Let me weigh both sides first."
    );
    assert_eq!(whole["done_reason"], "stop");

    // The embedding model cannot chat; the 4B cannot think if it lacks the capability.
    let refused = post(&url(&fake, "/api/chat"), &chat(EMBED, "s", "u", 2048)).await;
    assert_eq!(refused.status, 400);
    assert!(
        refused.json()["error"]
            .as_str()
            .unwrap()
            .contains("does not support chat")
    );
    assert_ollama_invariants(&fake.requests());
}

#[tokio::test]
async fn errors_overflow_and_server_side_disconnects() {
    let fake = FakeOllama::start(script(vec![
        (
            "MIDERR",
            vec![ScriptedReply::MidStreamError(
                "model runner has unexpectedly stopped".into(),
            )],
        ),
        ("CUT", vec![ScriptedReply::DisconnectAfter(3)]),
        ("OVERFLOW", vec![ScriptedReply::ContextOverflow]),
    ]))
    .await;
    let resp = post(&url(&fake, "/api/chat"), &chat(NINE, "MIDERR", "x", 8192)).await;
    assert_eq!(resp.status, 200);
    let lines = resp.lines();
    assert!(lines.len() > 1);
    assert_eq!(
        lines.last().unwrap(),
        &json!({"error": "model runner has unexpectedly stopped"})
    );
    assert!(lines.iter().all(|l| l["done"] != true));

    let mut cut = open(
        "POST",
        &url(&fake, "/api/chat"),
        Some(&chat(NINE, "CUT", "x", 8192)),
    )
    .await
    .unwrap();
    assert_eq!(cut.header("connection"), Some("close"));
    let mut n = 0;
    while let Some(line) = cut.next_line().await.unwrap() {
        assert_eq!(line["done"], false);
        n += 1;
    }
    assert_eq!(n, 3, "three chunks, then EOF without done");

    let over = post(&url(&fake, "/api/chat"), &chat(NINE, "OVERFLOW", "x", 8192)).await;
    assert_eq!(over.status, 400);
    assert_eq!(
        over.json(),
        json!({"error": "the input length exceeds the context length"})
    );

    // truncate:false with a prompt longer than num_ctx.
    let huge = chat(FOUR, "s", &"word ".repeat(2000), 512);
    let over = post(&url(&fake, "/api/chat"), &huge).await;
    assert_eq!(over.status, 400);

    let mut non_stream = chat(NINE, "MIDERR", "x", 8192);
    non_stream["stream"] = json!(false);
    assert_eq!(
        post(&url(&fake, "/api/chat"), &non_stream).await.status,
        500
    );
    let mut non_stream_cut = chat(NINE, "CUT", "x", 8192);
    non_stream_cut["stream"] = json!(false);
    assert!(
        open("POST", &url(&fake, "/api/chat"), Some(&non_stream_cut))
            .await
            .is_err()
    );

    assert_eq!(
        fake.disconnects(),
        0,
        "the fake's own cuts are not client disconnects"
    );
}

#[tokio::test]
async fn a_client_that_drops_the_stream_is_counted() {
    let mut s = script(vec![(
        "",
        vec![ScriptedReply::Content("word ".repeat(400))],
    )]);
    // One chunk every 2 s: the drop must be seen from the closed socket, not from the next write.
    s.tokens_per_s = 0.5;
    let fake = FakeOllama::start(s).await;
    let mut stream = open(
        "POST",
        &url(&fake, "/api/chat"),
        Some(&chat(NINE, "s", "u", 8192)),
    )
    .await
    .unwrap();
    assert!(stream.next_line().await.unwrap().is_some());
    drop(stream);
    assert!(
        eventually(Duration::from_millis(1000), || fake.disconnects() == 1).await,
        "disconnect detected before the next chunk is due"
    );

    // A request abandoned while the reply is still delayed counts too.
    let delayed = FakeOllama::start(script(vec![(
        "",
        vec![
            ScriptedReply::Delay(Duration::from_secs(30)),
            ScriptedReply::Content("late".into()),
        ],
    )]))
    .await;
    let pending = tokio::spawn({
        let u = url(&delayed, "/api/chat");
        async move {
            open("POST", &u, Some(&chat(NINE, "s", "u", 8192)))
                .await
                .map(|_| ())
        }
    });
    assert!(eventually(Duration::from_secs(10), || delayed.requests().len() == 1).await);
    pending.abort();
    assert!(
        eventually(Duration::from_secs(10), || delayed.disconnects() == 1).await,
        "abandoned during the delay"
    );
}

#[tokio::test(start_paused = true)]
async fn delays_pacing_and_discovery_run_on_tokios_clock() {
    let mut s = script(vec![
        (
            "SLOW",
            vec![
                ScriptedReply::Delay(Duration::from_secs(20)),
                ScriptedReply::Delay(Duration::from_secs(10)),
                ScriptedReply::Content("ready".into()),
            ],
        ),
        (
            "",
            vec![ScriptedReply::Content(
                "a b c d e f g h i j k l m n o p q r s t".into(),
            )],
        ),
    ]);
    s.tokens_per_s = 10.0;
    s.gpu_discovery_delay = Duration::from_secs(5);
    let start = Instant::now();
    let fake = FakeOllama::start(s).await;

    let v = get(&url(&fake, "/api/version")).await;
    assert_eq!(v.status, 200);
    assert!(
        start.elapsed() >= Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    assert!(
        fake.requests()[0].at < start + Duration::from_secs(1),
        "recorded on arrival"
    );

    let t = Instant::now();
    let (_, content, _) = stream_chat(&fake, &chat(NINE, "SLOW", "x", 8192)).await;
    assert_eq!(content, "ready");
    assert!(t.elapsed() >= Duration::from_secs(30), "{:?}", t.elapsed());
    // Delays are consumed: the repeat has none.
    let t = Instant::now();
    stream_chat(&fake, &chat(NINE, "SLOW", "x", 8192)).await;
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());

    let t = Instant::now();
    let (_, _, done) = stream_chat(&fake, &chat(NINE, "other", "x", 8192)).await;
    assert_eq!(done["eval_count"], 20);
    assert!(
        t.elapsed() >= Duration::from_millis(1900),
        "20 chunks at 10 tok/s: {:?}",
        t.elapsed()
    );
    let reqs = fake.requests();
    assert!(reqs[3].at - reqs[1].at >= Duration::from_secs(30));
}

#[tokio::test(start_paused = true)]
async fn keep_alive_expiry_follows_tokio_time() {
    let fake = FakeOllama::start(script(vec![])).await;
    let mut short = chat(NINE, "s", "u", 8192);
    short["keep_alive"] = json!("90s");
    stream_chat(&fake, &short).await;
    assert_eq!(
        get(&url(&fake, "/api/ps")).await.json()["models"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    tokio::time::sleep(Duration::from_secs(91)).await;
    assert_eq!(
        get(&url(&fake, "/api/ps")).await.json()["models"],
        json!([])
    );
    // Gone means the next request loads again.
    let (_, _, done) = stream_chat(&fake, &short).await;
    assert!(done["load_duration"].as_u64().unwrap() > 1_000_000_000);
}

#[tokio::test]
async fn prefix_cache_covers_the_previous_prompt_and_reply() {
    let mut s = script(vec![(
        "",
        vec![ScriptedReply::Content(
            "A considered reply to the first point.".into(),
        )],
    )]);
    s.prefix_cache = true;
    let fake = FakeOllama::start(s).await;
    let system = "You are a candid colleague. ".repeat(20);
    let turn1 = chat(NINE, &system, "first point", 8192);
    let (_, reply, done1) = stream_chat(&fake, &turn1).await;
    assert_eq!(done1["prompt_eval_cached_count"], 0);
    let mut turn2 = turn1.clone();
    let msgs = turn2["messages"].as_array_mut().unwrap();
    msgs.push(json!({"role": "assistant", "content": reply}));
    msgs.push(json!({"role": "user", "content": "second point"}));
    let (_, _, done2) = stream_chat(&fake, &turn2).await;
    let cached = done2["prompt_eval_cached_count"].as_u64().unwrap();
    let prev = done1["prompt_eval_count"].as_u64().unwrap() + done1["eval_count"].as_u64().unwrap();
    assert!(
        cached >= prev,
        "cached {cached} covers previous prompt + reply {prev}"
    );
    assert!(cached < done2["prompt_eval_count"].as_u64().unwrap());
    // A reload empties the cache.
    let mut other_ctx = turn2.clone();
    other_ctx["options"]["num_ctx"] = json!(12288);
    let (_, _, done3) = stream_chat(&fake, &other_ctx).await;
    assert_eq!(done3["prompt_eval_cached_count"], 0);
}

#[tokio::test]
async fn embeddings_are_deterministic_unit_vectors() {
    let fake = FakeOllama::start(script(vec![])).await;
    let req = json!({
        "model": EMBED, "input": ["procrastination is the thief of time", "an unrelated sentence about boats"],
        "truncate": true, "options": {"num_ctx": 2048, "num_gpu": 0}, "keep_alive": "30m", "dimensions": 256
    });
    let a = post(&url(&fake, "/api/embed"), &req).await.json();
    assert_eq!(a["model"], EMBED);
    let vecs = a["embeddings"].as_array().unwrap();
    assert_eq!(vecs.len(), 2);
    let v0: Vec<f64> = vecs[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    assert_eq!(v0.len(), 256);
    let norm: f64 = v0.iter().map(|x| x * x).sum::<f64>().sqrt();
    assert!((norm - 1.0).abs() < 1e-3);
    assert!(a["load_duration"].as_u64().unwrap() > 1_000_000_000);
    assert!(a["prompt_eval_count"].as_u64().unwrap() > 0);
    let b = post(&url(&fake, "/api/embed"), &req).await.json();
    assert_eq!(a["embeddings"], b["embeddings"]);
    assert!(b["load_duration"].as_u64().unwrap() < 100_000_000);

    let single = post(&url(&fake, "/api/embed"), &json!({"model": EMBED, "input": "x", "truncate": true, "keep_alive": "30m", "options": {"num_ctx": 2048, "num_gpu": 0}})).await.json();
    assert_eq!(single["embeddings"][0].as_array().unwrap().len(), 1024);
    let ps = get(&url(&fake, "/api/ps")).await.json();
    assert_eq!(ps["models"][0]["size_vram"], 0);
    let over = post(
        &url(&fake, "/api/embed"),
        &json!({"model": EMBED, "input": "w ".repeat(10_000), "truncate": false, "options": {"num_ctx": 2048, "num_gpu": 0}, "keep_alive": "30m"}),
    )
    .await;
    assert_eq!(over.status, 400);
    assert_eq!(
        post(
            &url(&fake, "/api/embed"),
            &json!({"model": "nope", "input": "x"})
        )
        .await
        .status,
        404
    );
}

#[tokio::test]
async fn pull_streams_progress_and_installs() {
    let fake = FakeOllama::start(OllamaScript::default()).await;
    let resp = post(&url(&fake, "/api/pull"), &json!({"model": FOUR})).await;
    assert_eq!(resp.status, 200);
    let lines = resp.lines();
    assert_eq!(lines[0], json!({"status": "pulling manifest"}));
    let layer = &lines[1];
    assert!(layer["status"].as_str().unwrap().starts_with("pulling "));
    assert!(layer["digest"].as_str().unwrap().starts_with("sha256:"));
    assert!(layer["total"].as_u64().unwrap() > 1_000_000);
    let completed: Vec<u64> = lines
        .iter()
        .filter(|l| l["digest"] == layer["digest"])
        .filter_map(|l| l["completed"].as_u64())
        .collect();
    assert!(completed.len() > 2 && completed.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(*completed.last().unwrap(), layer["total"].as_u64().unwrap());
    let statuses: Vec<&str> = lines
        .iter()
        .rev()
        .take(3)
        .map(|l| l["status"].as_str().unwrap())
        .collect();
    assert_eq!(
        statuses,
        ["success", "writing manifest", "verifying sha256 digest"]
    );
    let tags = get(&url(&fake, "/api/tags")).await.json();
    assert_eq!(tags["models"][0]["name"], FOUR);

    let unknown = post(&url(&fake, "/api/pull"), &json!({"model": "nope:1b"})).await;
    assert_eq!(unknown.status, 200);
    assert_eq!(
        unknown.lines().last().unwrap(),
        &json!({"error": "pull model manifest: file does not exist"})
    );
    let unknown = post(
        &url(&fake, "/api/pull"),
        &json!({"model": "nope:1b", "stream": false}),
    )
    .await;
    assert_eq!(unknown.status, 500);

    // A cancelled pull resumes where it stopped.
    let mut s = OllamaScript::default();
    s.models.clear();
    let fake = FakeOllama::start(s).await;
    let mut stream = open(
        "POST",
        &url(&fake, "/api/pull"),
        Some(&json!({"model": NINE})),
    )
    .await
    .unwrap();
    let mut last_completed = 0;
    for _ in 0..5 {
        let line = stream.next_line().await.unwrap().unwrap();
        last_completed = line["completed"].as_u64().unwrap_or(last_completed);
    }
    drop(stream);
    assert!(eventually(Duration::from_secs(10), || fake.disconnects() == 1).await);
    let resumed = post(&url(&fake, "/api/pull"), &json!({"model": NINE}))
        .await
        .lines();
    let first_progress = resumed
        .iter()
        .find_map(|l| l["completed"].as_u64())
        .unwrap();
    assert!(
        first_progress > last_completed,
        "resumed past {last_completed}: {first_progress}"
    );
}

#[tokio::test]
async fn foreign_models_are_recorded_when_disturbed() {
    let mut s = script(vec![]);
    s.max_loaded = 2;
    let fake = FakeOllama::start(s).await;
    let theirs = FakeLoaded {
        name: "llama3:8b".into(),
        size: 5_000_000_000,
        size_vram: 5_000_000_000,
        context_length: 4096,
        expires_at: Some("2318-03-30T12:00:00.0000000-06:00".into()),
        foreign: true,
    };
    fake.set_loaded(vec![theirs.clone()]);
    let ps = get(&url(&fake, "/api/ps")).await.json();
    assert_eq!(
        ps["models"][0]["expires_at"],
        "2318-03-30T12:00:00.0000000-06:00"
    );
    assert_eq!(ps["models"][0]["size_vram"], 5_000_000_000_u64);

    // Show is harmless; naming it in a chat is a (potential) reload.
    assert_eq!(
        post(&url(&fake, "/api/show"), &json!({"model": "llama3:8b"}))
            .await
            .status,
        200
    );
    assert!(fake.foreign_evictions().is_empty());
    stream_chat(&fake, &chat("llama3:8b", "s", "u", 4096)).await;
    assert_eq!(
        fake.foreign_evictions(),
        vec![(2, "llama3:8b".to_owned(), EvictionKind::Reload)]
    );

    // max_loaded = 2: loading two models of ours pushes the foreign one out (LRU).
    fake.set_loaded(vec![theirs.clone()]);
    let mut cpu = chat(FOUR, "s", "u", 4096);
    cpu["options"]["num_gpu"] = json!(0);
    stream_chat(&fake, &cpu).await;
    let cpu_embed = json!({"model": EMBED, "input": "x", "truncate": true, "options": {"num_ctx": 2048, "num_gpu": 0}, "keep_alive": "30m"});
    post(&url(&fake, "/api/embed"), &cpu_embed).await;
    let ev = fake.foreign_evictions();
    assert_eq!(
        ev.last().unwrap(),
        &(4, "llama3:8b".to_owned(), EvictionKind::LruOrVram)
    );

    // VRAM: a GPU load that does not fit next to the foreign model evicts it.
    fake.set_loaded(vec![theirs.clone()]);
    fake.set_footprints(vec![FakeFootprint {
        model: NINE.into(),
        num_ctx: 8192,
        size: 6_390_000_000,
        size_vram: 5_604_000_000,
        ..FakeFootprint::default()
    }]);
    stream_chat(&fake, &chat(NINE, "s", "u", 8192)).await;
    assert_eq!(
        fake.foreign_evictions().last().unwrap(),
        &(5, "llama3:8b".to_owned(), EvictionKind::LruOrVram)
    );
    let ps = get(&url(&fake, "/api/ps")).await.json();
    assert_eq!(ps["models"][0]["size"], 6_390_000_000_u64);
    assert_eq!(ps["models"][0]["size_vram"], 5_604_000_000_u64);

    // keep_alive 0 aimed at it.
    fake.add_loaded(theirs.clone());
    post(
        &url(&fake, "/api/generate"),
        &json!({"model": "llama3:8b", "keep_alive": 0}),
    )
    .await;
    assert_eq!(
        fake.foreign_evictions().last().unwrap(),
        &(7, "llama3:8b".to_owned(), EvictionKind::KeepAliveZero)
    );
    fake.remove_loaded(NINE);
    assert_eq!(
        get(&url(&fake, "/api/ps")).await.json()["models"],
        json!([])
    );

    assert_no_unapproved_foreign_eviction(&fake.foreign_evictions(), &["llama3:8b".to_owned()]);
    let evictions = fake.foreign_evictions();
    assert_eq!(evictions.len(), 4);
    let caught =
        std::panic::catch_unwind(|| assert_no_unapproved_foreign_eviction(&evictions, &[]));
    assert!(caught.is_err());
}

#[tokio::test]
async fn footprints_script_sizes_and_speeds_per_context() {
    let fake = FakeOllama::start(script(vec![(
        "",
        vec![ScriptedReply::Content("w ".repeat(40))],
    )]))
    .await;
    fake.set_footprints(vec![
        FakeFootprint {
            model: NINE.into(),
            num_ctx: 8192,
            size: 6_390_000_000,
            size_vram: 5_604_000_000,
            decode_tok_s: Some(39.6),
            prefill_tok_s: Some(2758.0),
            ..FakeFootprint::default()
        },
        FakeFootprint {
            model: NINE.into(),
            num_ctx: 16384,
            size: 6_690_000_000,
            size_vram: 5_600_000_000,
            decode_tok_s: Some(33.5),
            ..FakeFootprint::default()
        },
        FakeFootprint {
            model: FOUR.into(),
            num_ctx: 0,
            decode_tok_s: Some(11.0),
            decode_tok_s_busy: Some(7.0),
            load_ms: Some(4000),
            ..FakeFootprint::default()
        },
    ]);
    let (_, _, done) = stream_chat(&fake, &chat(NINE, "s", "u", 8192)).await;
    let rate = |d: &Value| {
        d["eval_count"].as_f64().unwrap() / (d["eval_duration"].as_f64().unwrap() / 1e9)
    };
    assert!((rate(&done) - 39.6).abs() < 0.1, "{}", rate(&done));
    let prefill = done["prompt_eval_count"].as_f64().unwrap()
        / (done["prompt_eval_duration"].as_f64().unwrap() / 1e9);
    assert!((prefill - 2758.0).abs() < 5.0, "{prefill}");
    let ps = get(&url(&fake, "/api/ps")).await.json();
    assert_eq!(ps["models"][0]["size_vram"], 5_604_000_000_u64);

    let (_, _, done) = stream_chat(&fake, &chat(NINE, "s", "u", 16384)).await;
    assert!((rate(&done) - 33.5).abs() < 0.1);
    let ps = get(&url(&fake, "/api/ps")).await.json();
    assert_eq!(ps["models"][0]["size"], 6_690_000_000_u64);

    let mut cpu = chat(FOUR, "s", "u", 4096);
    cpu["options"]["num_gpu"] = json!(0);
    let (_, _, done) = stream_chat(&fake, &cpu).await;
    assert_eq!(done["load_duration"], 4_000_000_000_u64);
    assert!(
        (rate(&done) - 11.0).abs() < 0.1,
        "idle CPU lane: {}",
        rate(&done)
    );
}

#[tokio::test]
async fn availability_can_be_switched_off_and_on() {
    let mut s = script(vec![
        ("LONG", vec![ScriptedReply::Content("word ".repeat(400))]),
        ("", vec![ScriptedReply::Content("short".into())]),
    ]);
    s.tokens_per_s = 50.0;
    let fake = FakeOllama::start(s).await;
    let mut stream = open(
        "POST",
        &url(&fake, "/api/chat"),
        Some(&chat(NINE, "LONG", "u", 8192)),
    )
    .await
    .unwrap();
    assert!(stream.next_line().await.unwrap().is_some());

    let cut_at = std::time::Instant::now();
    fake.set_available(false);
    // The open stream is cut mid-body (no clean end, no done line); new requests fail at the connection level.
    let ended = loop {
        match stream.next_line().await {
            Ok(Some(line)) => assert_eq!(line["done"], false, "the stream must not finish"),
            other => break other,
        }
    };
    assert!(ended.is_err(), "cut mid-body: {ended:?}");
    assert!(
        cut_at.elapsed() < Duration::from_secs(4),
        "cut promptly: {:?}",
        cut_at.elapsed()
    );
    assert!(
        open("GET", &url(&fake, "/api/version"), None)
            .await
            .is_err()
    );

    fake.set_available(true);
    assert_eq!(get(&url(&fake, "/api/version")).await.status, 200);
    assert_eq!(
        get(&url(&fake, "/api/ps")).await.json()["models"],
        json!([]),
        "a restarted server has nothing loaded"
    );
    let (_, _, done) = stream_chat(&fake, &chat(NINE, "s", "u", 8192)).await;
    assert!(done["load_duration"].as_u64().unwrap() > 1_000_000_000);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        fake.disconnects(),
        0,
        "cuts made by the fake are not client disconnects"
    );
}

#[tokio::test]
async fn recorded_traffic_of_a_well_behaved_client_passes_the_invariants() {
    let fake = FakeOllama::start(script(vec![(
        "",
        vec![ScriptedReply::Content("{}".into())],
    )]))
    .await;
    let load = json!({"model": NINE, "messages": [], "options": {"num_ctx": 8192}, "keep_alive": "10m",
        "think": false, "truncate": false, "shift": false, "stream": false});
    post(&url(&fake, "/api/chat"), &load).await;
    let mut task = chat(
        NINE,
        "Fill in the fields. Answer with JSON only.",
        "entry",
        8192,
    );
    task["format"] = json!({"type": "object"});
    stream_chat(&fake, &task).await;
    stream_chat(&fake, &chat(NINE, "dialogue", "hi", 8192)).await;
    post(
        &url(&fake, "/api/generate"),
        &json!({"model": NINE, "keep_alive": 0}),
    )
    .await;
    stream_chat(&fake, &chat(NINE, "dialogue", "hi", 12288)).await;
    post(
        &url(&fake, "/api/embed"),
        &json!({"model": EMBED, "input": ["a"], "truncate": true, "options": {"num_ctx": 2048, "num_gpu": 0}, "keep_alive": "30m"}),
    )
    .await;
    let reqs = fake.requests();
    assert_eq!(reqs.len(), 6);
    assert_ollama_invariants(&reqs);

    // The same log with a reload-causing change and no unload in between fails.
    let mut bad = reqs.clone();
    bad.remove(3);
    let caught = std::panic::catch_unwind(|| assert_ollama_invariants(&bad));
    let msg = *caught.unwrap_err().downcast::<String>().unwrap();
    assert!(msg.contains("num_ctx is 12288 but was 8192"), "{msg}");
}

/// The names `/api/ps` lists, in order.
async fn ps_names(fake: &FakeOllama) -> Vec<String> {
    get(&url(fake, "/api/ps")).await.json()["models"]
        .as_array()
        .expect("models")
        .iter()
        .map(|m| m["name"].as_str().expect("name").to_owned())
        .collect()
}

/// Reads an open stream to its end.
async fn drain(mut stream: common::Open) {
    while stream.next_line().await.expect("a clean stream").is_some() {}
}

#[tokio::test]
async fn unloads_are_answered_before_capability_and_think_checks() {
    let fake = FakeOllama::start(script(vec![])).await;
    let embed = json!({"model": EMBED, "input": ["a"], "truncate": true,
        "options": {"num_ctx": 2048, "num_gpu": 0}, "keep_alive": "30m"});
    // OllamaClient::unload is `/api/generate {model, keep_alive: 0}`; the embedder has no completion capability.
    for (path, unload) in [
        ("/api/generate", json!({"model": EMBED, "keep_alive": 0})),
        (
            "/api/chat",
            json!({"model": EMBED, "messages": [], "keep_alive": "0s", "think": true}),
        ),
    ] {
        assert_eq!(post(&url(&fake, "/api/embed"), &embed).await.status, 200);
        assert_eq!(ps_names(&fake).await, [EMBED]);
        let resp = post(&url(&fake, path), &unload).await;
        assert_eq!(resp.status, 200, "{path}: {}", resp.text());
        assert_eq!(resp.json()["done_reason"], "unload");
        assert!(ps_names(&fake).await.is_empty(), "{path}");
    }
    // Anything else still needs the capability: a load-only chat with a non-zero keep_alive schedules a chat runner.
    let load = post(
        &url(&fake, "/api/chat"),
        &json!({"model": EMBED, "messages": [], "keep_alive": "30m"}),
    )
    .await;
    assert_eq!(load.status, 400);
    assert!(load.text().contains("does not support chat"));
    // Only a zero Duration unloads (Ollama 0.40.22 tests `KeepAlive.Duration == 0`): 500ms is a short load.
    let short = post(
        &url(&fake, "/api/generate"),
        &json!({"model": NINE, "keep_alive": "500ms"}),
    )
    .await
    .json();
    assert_eq!(short["done_reason"], "load");
    // An unknown model is still 404.
    let missing = post(
        &url(&fake, "/api/generate"),
        &json!({"model": "nope:1b", "keep_alive": 0}),
    )
    .await;
    assert_eq!(missing.status, 404);

    // Another client's embedder (installed, so in /api/tags) is recorded when we unload it.
    let fake = FakeOllama::start(script(vec![])).await;
    fake.set_loaded(vec![FakeLoaded {
        name: EMBED.into(),
        size: 700_000_000,
        size_vram: 0,
        context_length: 2048,
        expires_at: None,
        foreign: true,
    }]);
    post(
        &url(&fake, "/api/generate"),
        &json!({"model": EMBED, "keep_alive": 0}),
    )
    .await;
    assert_eq!(
        fake.foreign_evictions(),
        vec![(0, EMBED.to_owned(), EvictionKind::KeepAliveZero)]
    );
    assert_no_unapproved_foreign_eviction(&fake.foreign_evictions(), &[EMBED.to_owned()]);
}

#[tokio::test]
async fn a_busy_model_finishes_before_it_is_evicted_reloaded_or_unloaded() {
    let mut s = script(vec![
        ("LONG", vec![ScriptedReply::Content("word ".repeat(30))]),
        ("", vec![ScriptedReply::Content("short".into())]),
    ]);
    s.max_loaded = 1;
    s.tokens_per_s = 40.0; // LONG streams for about 0.75 s
    let fake = FakeOllama::start(s).await;
    let chat_url = url(&fake, "/api/chat");

    // Capacity: the 9B is streaming, so a 4B request waits instead of evicting it.
    let mut long = open("POST", &chat_url, Some(&chat(NINE, "LONG", "u", 8192)))
        .await
        .unwrap();
    assert!(long.next_line().await.unwrap().is_some());
    let four = tokio::spawn({
        let u = chat_url.clone();
        async move { post(&u, &chat(FOUR, "s", "u", 4096)).await }
    });
    assert!(eventually(Duration::from_secs(5), || fake.requests().len() == 2).await);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(ps_names(&fake).await, [NINE]);
    assert!(!four.is_finished(), "the 4B waits for the busy 9B");
    // A request for the resident 9B bypasses the load queue.
    let (_, quick, done) = stream_chat(&fake, &chat(NINE, "s", "u", 8192)).await;
    assert_eq!(quick, "short");
    assert!(done["load_duration"].as_u64().unwrap() < 100_000_000);
    drain(long).await;
    let four = four.await.unwrap();
    assert_eq!(four.status, 200);
    let done = four.lines().pop().unwrap();
    assert!(done["load_duration"].as_u64().unwrap() > 1_000_000_000);
    assert_eq!(ps_names(&fake).await, [FOUR]);

    // keep_alive:0 for a busy model is answered at once; the model leaves when its stream ends.
    let long = open("POST", &chat_url, Some(&chat(FOUR, "LONG", "u", 4096)))
        .await
        .unwrap();
    let unload = post(
        &url(&fake, "/api/generate"),
        &json!({"model": FOUR, "keep_alive": 0}),
    )
    .await
    .json();
    assert_eq!(unload["done_reason"], "unload");
    assert_eq!(ps_names(&fake).await, [FOUR], "still streaming");
    drain(long).await;
    assert!(ps_names(&fake).await.is_empty());

    // A reload (different num_ctx) of a busy model waits for it too.
    let long = open("POST", &chat_url, Some(&chat(NINE, "LONG", "u", 8192)))
        .await
        .unwrap();
    let reload = tokio::spawn({
        let u = chat_url.clone();
        async move { post(&u, &chat(NINE, "s", "u", 12288)).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let ps = get(&url(&fake, "/api/ps")).await.json();
    assert_eq!(ps["models"][0]["context_length"], 8192);
    assert!(!reload.is_finished());
    drain(long).await;
    let done = reload.await.unwrap().lines().pop().unwrap();
    assert!(done["load_duration"].as_u64().unwrap() > 1_000_000_000);
    let ps = get(&url(&fake, "/api/ps")).await.json();
    assert_eq!(ps["models"][0]["context_length"], 12288);
    assert_eq!(fake.disconnects(), 0);
    assert_no_unapproved_foreign_eviction(&fake.foreign_evictions(), &[]);
}

#[tokio::test]
async fn loads_queue_in_arrival_order_and_a_restart_cuts_a_waiting_one() {
    let mut s = script(vec![
        ("LONG", vec![ScriptedReply::Content("word ".repeat(30))]),
        ("", vec![ScriptedReply::Content("short".into())]),
    ]);
    s.max_loaded = 1;
    s.tokens_per_s = 40.0;
    let fake = FakeOllama::start(s).await;
    let chat_url = url(&fake, "/api/chat");
    let long = open("POST", &chat_url, Some(&chat(NINE, "LONG", "u", 8192)))
        .await
        .unwrap();
    // A: a 4B load; B: an embed, behind A in the queue.
    let a = tokio::spawn({
        let u = chat_url.clone();
        async move {
            post(
                &u,
                &json!({"model": FOUR, "messages": [], "options": {"num_ctx": 4096, "num_gpu": 0},
                "keep_alive": "10m"}),
            )
            .await
        }
    });
    assert!(eventually(Duration::from_secs(5), || fake.requests().len() == 2).await);
    let b = tokio::spawn({
        let u = url(&fake, "/api/embed");
        async move {
            post(
                &u,
                &json!({"model": EMBED, "input": "x", "truncate": true,
                "options": {"num_ctx": 2048, "num_gpu": 0}, "keep_alive": "30m"}),
            )
            .await
        }
    });
    assert!(eventually(Duration::from_secs(5), || fake.requests().len() == 3).await);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!a.is_finished() && !b.is_finished());
    assert_eq!(ps_names(&fake).await, [NINE]);
    drain(long).await;
    assert_eq!(a.await.unwrap().json()["done_reason"], "load");
    assert_eq!(b.await.unwrap().status, 200);
    // B loaded after A (it evicted the idle 4B A had just loaded).
    assert_eq!(ps_names(&fake).await, [EMBED]);

    // The server goes away while a load waits: the waiting request is cut and nothing survives the restart.
    let mut long = open("POST", &chat_url, Some(&chat(NINE, "LONG", "u", 8192)))
        .await
        .unwrap();
    assert!(long.next_line().await.unwrap().is_some());
    let waiting = tokio::spawn({
        let u = chat_url.clone();
        async move {
            open("POST", &u, Some(&chat(FOUR, "s", "u", 4096)))
                .await
                .map(|o| o.status)
        }
    });
    let before = fake.requests().len();
    assert!(
        eventually(Duration::from_secs(5), || fake.requests().len()
            == before + 1)
        .await
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    fake.set_available(false);
    assert!(waiting.await.unwrap().is_err(), "cut while waiting");
    fake.set_available(true);
    assert!(ps_names(&fake).await.is_empty());
    let (_, _, done) = stream_chat(&fake, &chat(FOUR, "s", "u", 4096)).await;
    assert!(done["load_duration"].as_u64().unwrap() > 1_000_000_000);
    assert_eq!(fake.disconnects(), 0);
}

#[tokio::test(start_paused = true)]
async fn keep_alive_counts_from_the_end_of_the_request() {
    let mut s = script(vec![("", vec![ScriptedReply::Content("w ".repeat(50))])]);
    s.tokens_per_s = 10.0; // a 5 s stream
    let fake = FakeOllama::start(s).await;
    let mut body = chat(NINE, "s", "u", 8192);
    body["keep_alive"] = json!("2s");
    let start = Instant::now();
    stream_chat(&fake, &body).await;
    assert!(start.elapsed() >= Duration::from_secs(4));
    assert_eq!(
        ps_names(&fake).await,
        [NINE],
        "the timer runs while idle only"
    );
    tokio::time::sleep(Duration::from_millis(1900)).await;
    assert_eq!(ps_names(&fake).await, [NINE]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(ps_names(&fake).await.is_empty());
}

#[tokio::test]
async fn oversized_bodies_are_refused_and_not_recorded() {
    let fake = FakeOllama::start(script(vec![])).await;
    // Serialized with its quotes: 64 MiB + 1 bytes, one over the limit.
    let big = Value::String("a".repeat((64 << 20) - 1));
    let resp = post(&url(&fake, "/api/chat"), &big).await;
    assert_eq!(resp.status, 413);
    assert!(
        resp.json()["error"]
            .as_str()
            .unwrap()
            .contains("larger than")
    );
    assert!(fake.requests().is_empty());
}
