//! Every schema is a valid schema of the supported subset with every array bounded; the few-shot answers validate
//! against the analyze schemas (Combined and Split); each wire type matches its schema (schema-to-struct).

use cb_prompts::{
    CommentOut, EntityOut, InsightOut, QuoteOut, analyze, annotate, catalog, critic, gloss,
    harvest, ledger, rephrase, verify,
};
use cb_types::{ChatRole, StructuredOutput, ValidationCtx};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::support::{instance_problems, keys_of, property_names, sample, schema_problems};

fn annotate_ctx() -> ValidationCtx {
    annotate::build(
        "note",
        &[
            annotate::Item {
                id: "r1".into(),
                title: "A",
                byline: String::new(),
                snippet: "a",
            },
            annotate::Item {
                id: "r2".into(),
                title: "B",
                byline: String::new(),
                snippet: "b",
            },
        ],
    )
    .ctx
}

/// `(name, schema)` for every structured prompt.
fn all_schemas() -> Vec<(&'static str, Value)> {
    let ctx = ValidationCtx::default();
    vec![
        ("analyze", analyze::Out::schema(&ctx)),
        ("note", cb_prompts::note::Out::schema(&ctx)),
        ("analyze.kind", analyze::KindPart::schema(&ctx)),
        ("analyze.tags", analyze::TagsPart::schema(&ctx)),
        ("analyze.queries", analyze::QueriesPart::schema(&ctx)),
        ("rephrase", rephrase::Out::schema(&ctx)),
        ("gloss", gloss::Out::schema(&ctx)),
        ("verify", verify::Out::schema(&ctx)),
        ("annotate", annotate::Out::schema(&annotate_ctx())),
        ("bears", cb_prompts::bears::Out::schema(&cb_prompts::bears::build("q", &["a", "b"]).ctx)),
        ("harvest", harvest::Out::schema(&ctx)),
        ("ledger", ledger::Ledger::schema(&ctx)),
        ("critic", critic::Out::schema(&ctx)),
    ]
}

#[test]
fn every_schema_is_well_formed_and_bounded() {
    for (name, schema) in all_schemas() {
        let problems = schema_problems(&schema);
        assert!(problems.is_empty(), "{name}: {problems:#?}");
        assert_eq!(
            schema["type"], "object",
            "{name}: the top level is an object"
        );
    }
}

#[test]
fn required_lists_follow_generation_order() {
    let ctx = ValidationCtx::default();
    let required = |v: &Value| -> Vec<String> {
        v["required"]
            .as_array()
            .expect("required")
            .iter()
            .map(|r| r.as_str().expect("name").to_owned())
            .collect()
    };
    assert_eq!(
        required(&analyze::Out::schema(&ctx)),
        [
            "language",
            "kind",
            "quote",
            "title",
            "entities",
            "tags",
            "domains",
            "keyword_queries",
            "semantic_query"
        ]
    );
    assert_eq!(
        required(&critic::Out::schema(&ctx)),
        ["comments"]
    );
    let annotate = annotate::Out::schema(&annotate_ctx());
    assert_eq!(
        required(&annotate["properties"]["judgments"]["items"]),
        ["id", "reason", "relation", "relevance"]
    );
    assert_eq!(
        required(&harvest::Out::schema(&ctx)),
        ["insights", "open_questions"]
    );
    assert_eq!(
        required(&verify::Out::schema(&ctx)),
        ["dropped", "added", "certainty_changed", "verdict"]
    );
}

#[test]
fn annotate_schema_is_sized_to_the_results() {
    let schema = annotate::Out::schema(&annotate_ctx());
    let judgments = &schema["properties"]["judgments"];
    assert_eq!(judgments["minItems"], 2);
    assert_eq!(judgments["maxItems"], 2);
    assert_eq!(
        judgments["items"]["properties"]["id"]["enum"],
        serde_json::json!(["r1", "r2"])
    );
    assert_eq!(
        judgments["items"]["properties"]["relevance"]["enum"],
        serde_json::json!([0, 1, 2, 3])
    );
}

/// The few-shot answers of the cataloguing prefix.
fn few_shot_answers() -> Vec<Value> {
    catalog::prefix("x", &[])
        .into_iter()
        .filter(|m| m.role == ChatRole::Assistant)
        .map(|m| serde_json::from_str(&m.content).expect("few-shot answers are JSON"))
        .collect()
}

fn project(v: &Value, schema: &Value) -> Value {
    let mut m = Map::new();
    for name in property_names(schema) {
        m.insert(name.clone(), v[&name].clone());
    }
    Value::Object(m)
}

#[test]
fn few_shot_answers_validate_against_the_analyze_schemas() {
    let ctx = ValidationCtx::default();
    let answers = few_shot_answers();
    assert_eq!(answers.len(), 2);
    let full = analyze::Out::schema(&ctx);
    let parts = [
        analyze::KindPart::schema(&ctx),
        analyze::TagsPart::schema(&ctx),
        analyze::QueriesPart::schema(&ctx),
    ];
    for answer in &answers {
        let problems = instance_problems(&full, answer);
        assert!(problems.is_empty(), "{answer}: {problems:#?}");
        let out: analyze::Out = serde_json::from_value(answer.clone()).expect("deserializes");
        assert_eq!(
            serde_json::to_value(&out).expect("serializes"),
            *answer,
            "round trip"
        );
        let mut covered = Vec::new();
        for part in &parts {
            let projected = project(answer, part);
            let problems = instance_problems(part, &projected);
            assert!(problems.is_empty(), "split part {part}: {problems:#?}");
            covered.extend(property_names(part));
        }
        covered.sort();
        assert_eq!(
            covered,
            property_names(&full),
            "the three Split parts cover the full schema exactly"
        );
    }
}

/// A sample instance of the schema validates, deserializes into `T` and serializes back to itself.
fn round_trip<T: Serialize + DeserializeOwned>(name: &str, schema: &Value) {
    let instance = sample(schema);
    let problems = instance_problems(schema, &instance);
    assert!(
        problems.is_empty(),
        "{name}: sample {instance}: {problems:#?}"
    );
    let value: T =
        serde_json::from_value(instance.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(
        serde_json::to_value(&value).expect("serializes"),
        instance,
        "{name}: round trip"
    );
}

#[test]
fn every_output_type_matches_its_schema() {
    let ctx = ValidationCtx::default();
    round_trip::<analyze::Out>("analyze", &analyze::Out::schema(&ctx));
    round_trip::<analyze::KindPart>("analyze.kind", &analyze::KindPart::schema(&ctx));
    round_trip::<analyze::TagsPart>("analyze.tags", &analyze::TagsPart::schema(&ctx));
    round_trip::<analyze::QueriesPart>("analyze.queries", &analyze::QueriesPart::schema(&ctx));
    round_trip::<rephrase::Out>("rephrase", &rephrase::Out::schema(&ctx));
    round_trip::<gloss::Out>("gloss", &gloss::Out::schema(&ctx));
    round_trip::<verify::Out>("verify", &verify::Out::schema(&ctx));
    round_trip::<annotate::Out>("annotate", &annotate::Out::schema(&annotate_ctx()));
    round_trip::<harvest::Out>("harvest", &harvest::Out::schema(&ctx));
    round_trip::<ledger::Ledger>("ledger", &ledger::Ledger::schema(&ctx));
    round_trip::<critic::Out>("critic", &critic::Out::schema(&ctx));
}

/// The wire type's serialized property names equal the schema's, and a sample instance round-trips through it.
fn wire_type<T: Serialize + DeserializeOwned + Default>(name: &str, schema: &Value) {
    let keys = keys_of(&serde_json::to_value(T::default()).expect("serializes"));
    assert_eq!(
        keys,
        property_names(schema),
        "{name}: struct fields vs schema properties"
    );
    round_trip::<T>(name, schema);
}

#[test]
fn quote_out_matches_the_analyze_quote_schema() {
    let schema = analyze::Out::schema(&ValidationCtx::default());
    wire_type::<QuoteOut>("QuoteOut", &schema["properties"]["quote"]);
}

#[test]
fn entity_out_matches_the_entities_item_schema_with_type_renamed() {
    let schema = analyze::Out::schema(&ValidationCtx::default());
    let item = &schema["properties"]["entities"]["items"];
    wire_type::<EntityOut>("EntityOut", item);
    assert!(property_names(item).contains(&"type".to_owned()));
    let e: EntityOut = serde_json::from_str(r#"{"name":"Seneca","type":"person"}"#)
        .expect("type is the wire name");
    assert_eq!(e.kind, "person");
    assert!(serde_json::from_str::<EntityOut>(r#"{"name":"Seneca","kind":"person"}"#).is_err());
}

#[test]
fn insight_out_matches_the_harvest_item_schema() {
    let schema = harvest::Out::schema(&ValidationCtx::default());
    let item = &schema["properties"]["insights"]["items"];
    wire_type::<InsightOut>("InsightOut", item);
    assert_eq!(item["properties"]["turns"]["maxItems"], 6);
    assert_eq!(item["properties"]["turns"]["items"]["type"], "integer");
}

#[test]
fn comment_out_matches_the_critic_item_schema() {
    let schema = critic::Out::schema(&ValidationCtx::default());
    let item = &schema["properties"]["comments"]["items"];
    wire_type::<CommentOut>("CommentOut", item);
    assert_eq!(schema["properties"]["comments"]["maxItems"], 3);
    let issues = item["properties"]["issue"]["enum"]
        .as_array()
        .expect("issue enum");
    assert_eq!(issues.len(), 5);
}

#[test]
fn checker_rejects_what_it_should() {
    // The checker itself: an unbounded array, a missing required name and an extra property are all reported.
    let unbounded = serde_json::json!({"type":"object","properties":{"a":{"type":"array","items":{"type":"string"}}},
        "required":["a"]});
    assert_eq!(schema_problems(&unbounded).len(), 1);
    let partial = serde_json::json!({"type":"object","properties":{"a":{"type":"string"},"b":{"type":"string"}},
        "required":["a"]});
    assert_eq!(schema_problems(&partial).len(), 1);
    let schema = rephrase::Out::schema(&ValidationCtx::default());
    assert!(!instance_problems(&schema, &serde_json::json!({"rewrite":"x","extra":1})).is_empty());
    assert!(!instance_problems(&schema, &serde_json::json!({"rewrite":""})).is_empty());
}
