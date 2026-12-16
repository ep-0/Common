//! Gated live check (`CB_LIVE_OLLAMA=1`; skipped otherwise): FakeOllama's metadata responses use only fields the
//! real server sends. Strictly read-only: GET /api/version, /api/tags, /api/ps and POST /api/show. It never chats,
//! embeds, generates, pulls, loads or unloads anything. The server is `CB_OLLAMA_URL` (default
//! `http://127.0.0.1:11434`).

mod common;

use std::collections::BTreeSet;

use cb_testkit::{FakeModel, FakeOllama, OllamaScript};
use common::{get, post};
use serde_json::{Value, json};

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

/// Every key the fake sends must exist in the real object too.
fn assert_subset(what: &str, fake: &Value, real: &Value) {
    let extra: Vec<String> = keys(fake).difference(&keys(real)).cloned().collect();
    assert!(
        extra.is_empty(),
        "{what}: FakeOllama sends {extra:?}, which the real server does not (real keys: {:?})",
        keys(real)
    );
}

#[tokio::test]
async fn fake_metadata_matches_the_live_server() {
    if std::env::var("CB_LIVE_OLLAMA").as_deref() != Ok("1") {
        eprintln!(
            "skipped: set CB_LIVE_OLLAMA=1 to compare FakeOllama with the live server (read-only)"
        );
        return;
    }
    let live =
        std::env::var("CB_OLLAMA_URL").unwrap_or_else(|_| "http://127.0.0.1:11434".to_owned());
    let live = live.trim_end_matches('/').to_owned();

    let version = get(&format!("{live}/api/version")).await.json();
    assert!(version["version"].is_string(), "{version}");

    let tags = get(&format!("{live}/api/tags")).await.json();
    let real_models = tags["models"].as_array().cloned().unwrap_or_default();
    let Some(first) = real_models.first() else {
        eprintln!("the live server has no models installed; only /api/version was compared");
        return;
    };
    let name = first["name"].as_str().unwrap().to_owned();
    let real_show = post(&format!("{live}/api/show"), &json!({"model": name}))
        .await
        .json();

    let capabilities: Vec<String> = real_show["capabilities"]
        .as_array()
        .map(|c| {
            c.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let thinking_values = real_show["thinking"]["values"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let fake = FakeOllama::start(OllamaScript {
        version: version["version"].as_str().unwrap().to_owned(),
        models: vec![FakeModel {
            name: name.clone(),
            size: first["size"].as_u64().unwrap_or(1),
            capabilities,
            thinking_values,
        }],
        ..OllamaScript::default()
    })
    .await;

    let fake_version = get(&format!("{}/api/version", fake.base_url()))
        .await
        .json();
    assert_subset("/api/version", &fake_version, &version);

    let fake_tags = get(&format!("{}/api/tags", fake.base_url())).await.json();
    assert_subset("/api/tags", &fake_tags, &tags);
    assert_subset("/api/tags model", &fake_tags["models"][0], first);
    assert_subset(
        "/api/tags details",
        &fake_tags["models"][0]["details"],
        &first["details"],
    );

    let fake_show = post(
        &format!("{}/api/show", fake.base_url()),
        &json!({"model": name}),
    )
    .await
    .json();
    let optional = ["license", "template", "modelfile", "requires", "thinking"];
    let extra: Vec<String> = keys(&fake_show)
        .difference(&keys(&real_show))
        .filter(|k| !optional.contains(&k.as_str()))
        .cloned()
        .collect();
    assert!(extra.is_empty(), "/api/show: FakeOllama sends {extra:?}");
    assert_subset(
        "/api/show details",
        &fake_show["details"],
        &real_show["details"],
    );
    if real_show.get("thinking").is_some() {
        assert_subset(
            "/api/show thinking",
            &fake_show["thinking"],
            &real_show["thinking"],
        );
    }
    let arch = real_show["model_info"]["general.architecture"]
        .as_str()
        .unwrap_or_default();
    assert!(
        real_show["model_info"]
            .get(format!("{arch}.context_length"))
            .is_some(),
        "model_info has <arch>.context_length"
    );

    let ps = get(&format!("{live}/api/ps")).await.json();
    assert!(ps["models"].is_array(), "{ps}");
    if let Some(running) = ps["models"].as_array().and_then(|m| m.first()) {
        let fake_ps = {
            fake.set_loaded(vec![cb_testkit::FakeLoaded {
                name: name.clone(),
                size: 1,
                size_vram: 1,
                context_length: 4096,
                expires_at: None,
                foreign: true,
            }]);
            get(&format!("{}/api/ps", fake.base_url())).await.json()
        };
        assert_subset("/api/ps model", &fake_ps["models"][0], running);
        assert_subset(
            "/api/ps details",
            &fake_ps["models"][0]["details"],
            &running["details"],
        );
    }
}
