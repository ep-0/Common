//! Helpers for this crate's unit tests.

use std::fmt::Debug;

use serde::{Serialize, de::DeserializeOwned};

/// Serializes `value` to JSON, deserializes it back and asserts equality. Returns the JSON for further checks.
pub(crate) fn round_trip<T>(value: &T) -> serde_json::Value
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    let json = serde_json::to_value(value).expect("serialize");
    let back: T = serde_json::from_value(json.clone()).expect("deserialize");
    assert_eq!(&back, value, "round trip changed the value; json = {json}");
    json
}

/// The serde string of a unit enum variant (its database value).
pub(crate) fn serde_str<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value).expect("serialize") {
        serde_json::Value::String(s) => s,
        other => panic!("expected a JSON string, got {other}"),
    }
}

/// Asserts that `all` serializes to exactly `expected` (order included) and that every string reads back.
pub(crate) fn assert_db_strings<T>(all: &[T], expected: &[&str])
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    let got: Vec<String> = all.iter().map(serde_str).collect();
    assert_eq!(
        got, expected,
        "serde strings differ from the database values"
    );
    for (value, s) in all.iter().zip(expected) {
        let back: T = serde_json::from_value(serde_json::Value::String((*s).to_owned()))
            .expect("deserialize");
        assert_eq!(&back, value);
    }
    let mut unique = got.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), got.len(), "duplicate values in ALL");
}

pub(crate) fn ts(s: &str) -> jiff::Timestamp {
    s.parse().expect("timestamp literal")
}
