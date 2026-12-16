//! JSON Schema builders for the `format` of structured calls.
//!
//! Only the subset Ollama's grammar converter handles well is used: `type`, `properties`, `required`, `enum`, `items`,
//! `minItems`/`maxItems` and `minLength`/`maxLength` (§8.2 rule 2). Every array gets a `maxItems` (rule 10), every
//! object lists all its properties as `required`, and properties are declared in generation order (rule 3; evidence
//! before decisions). String `maxLength` is advisory: the validators enforce it again.
//!
//! Note: `serde_json` is built without `preserve_order` in this workspace, so a `serde_json::Value` serializes object
//! keys in sorted order and the declaration order below is only kept once that feature is enabled (requested as a
//! workspace change). `required` is an array, so it always lists the properties in declaration order.

use serde_json::{Map, Value, json};

/// An object with these properties, all required, in this order.
pub(crate) fn object(props: Vec<(&'static str, Value)>) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::with_capacity(props.len());
    for (name, def) in props {
        required.push(Value::String(name.to_owned()));
        properties.insert(name.to_owned(), def);
    }
    json!({"type": "object", "properties": properties, "required": required})
}

pub(crate) fn string() -> Value {
    json!({"type": "string"})
}

pub(crate) fn string_max(max_len: usize) -> Value {
    json!({"type": "string", "maxLength": max_len})
}

pub(crate) fn string_min(min_len: usize) -> Value {
    json!({"type": "string", "minLength": min_len})
}

pub(crate) fn string_between(min_len: usize, max_len: usize) -> Value {
    json!({"type": "string", "minLength": min_len, "maxLength": max_len})
}

/// A string restricted to `values`; a plain string when `values` is empty (an empty `enum` matches nothing).
pub(crate) fn string_enum<S: AsRef<str>>(values: &[S]) -> Value {
    if values.is_empty() {
        return string();
    }
    let values: Vec<&str> = values.iter().map(AsRef::as_ref).collect();
    json!({"type": "string", "enum": values})
}

pub(crate) fn integer() -> Value {
    json!({"type": "integer"})
}

pub(crate) fn integer_enum(values: &[i64]) -> Value {
    json!({"type": "integer", "enum": values})
}

pub(crate) fn boolean() -> Value {
    json!({"type": "boolean"})
}

/// An array of `items` with at most `max` (and, when given, at least `min`) elements.
pub(crate) fn array(items: Value, min: Option<usize>, max: usize) -> Value {
    match min {
        Some(min) => json!({"type": "array", "items": items, "minItems": min, "maxItems": max}),
        None => json!({"type": "array", "items": items, "maxItems": max}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_requires_every_property_in_order() {
        let o = object(vec![("b", string()), ("a", boolean())]);
        assert_eq!(o["required"], json!(["b", "a"]));
        assert_eq!(o["properties"]["a"]["type"], "boolean");
        assert_eq!(o["type"], "object");
    }

    #[test]
    fn empty_enums_become_plain_strings() {
        assert_eq!(string_enum::<&str>(&[]), string());
        assert_eq!(string_enum(&["x".to_owned()])["enum"], json!(["x"]));
        assert_eq!(array(integer(), None, 3)["maxItems"], 3);
        assert!(array(integer(), None, 3).get("minItems").is_none());
        assert_eq!(array(integer(), Some(2), 2)["minItems"], 2);
    }
}
