//! JSON helpers shared by the store and `apply_edit` (private): RFC 6901 pointers over `serde_json::Value`, the
//! versioned-file header reader and a lenient deserializer that repairs a file member by member.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// The UTF-8 byte order mark some editors (Notepad) put at the start of a file; JSON parsers reject it.
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// Parses an RFC 6901 JSON pointer into its unescaped reference tokens. `""` is the whole document.
pub(crate) fn parse_pointer(pointer: &str) -> Result<Vec<String>, String> {
    if pointer.is_empty() {
        return Ok(Vec::new());
    }
    let rest = pointer
        .strip_prefix('/')
        .ok_or_else(|| format!("{pointer:?} is not a JSON pointer (it must start with '/')"))?;
    rest.split('/').map(unescape).collect()
}

/// `~1` -> `/`, `~0` -> `~`; any other `~` sequence is invalid (RFC 6901 §3).
fn unescape(token: &str) -> Result<String, String> {
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars();
    while let Some(c) = chars.next() {
        if c == '~' {
            match chars.next() {
                Some('0') => out.push('~'),
                Some('1') => out.push('/'),
                _ => return Err(format!("{token:?} has an invalid '~' escape")),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

/// The pointer for `tokens` (the inverse of [`parse_pointer`]).
pub(crate) fn pointer_of(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|t| format!("/{}", t.replace('~', "~0").replace('/', "~1")))
        .collect()
}

/// The value at `tokens`, descending through objects only (settings have no arrays).
pub(crate) fn get<'a>(doc: &'a Value, tokens: &[String]) -> Option<&'a Value> {
    tokens
        .iter()
        .try_fold(doc, |value, token| value.as_object()?.get(token))
}

/// The object at `tokens`, for modification.
fn object_mut<'a>(doc: &'a mut Value, tokens: &[String]) -> Option<&'a mut Map<String, Value>> {
    tokens
        .iter()
        .try_fold(doc, |value, token| value.as_object_mut()?.get_mut(token))?
        .as_object_mut()
}

/// Sets the member named by the last token of `tokens` (inserting it if absent) and returns the previous value.
/// `None` when `tokens` is empty or its parent is not an existing object (nothing is changed then).
pub(crate) fn put(doc: &mut Value, tokens: &[String], value: Value) -> Option<Option<Value>> {
    let (last, parent) = tokens.split_last()?;
    let object = object_mut(doc, parent)?;
    Some(object.insert(last.clone(), value))
}

/// Removes the member named by the last token of `tokens`, if present.
fn remove(doc: &mut Value, tokens: &[String]) {
    if let Some((last, parent)) = tokens.split_last()
        && let Some(object) = object_mut(doc, parent)
    {
        object.remove(last);
    }
}

/// Reads a versioned JSON file: strips a UTF-8 BOM, parses it, requires a top-level object and reads its version
/// member `key` (`"version"` for settings, `"v"` for the other files). A missing version member means version 0
/// (a file written before the format was versioned). Errors are short reasons for a log line or a notice.
pub(crate) fn parse_versioned(bytes: &[u8], key: &str) -> Result<(Value, u32), String> {
    let bytes = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
    let value: Value = serde_json::from_slice(bytes).map_err(|e| {
        format!(
            "not valid JSON (line {}, column {}: {:?})",
            e.line(),
            e.column(),
            e.classify()
        )
    })?;
    let object = value.as_object().ok_or("not a JSON object")?;
    let version = match object.get(key) {
        None => 0,
        Some(v) => v
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("\"{key}\" is not a version number"))?,
    };
    Ok((value, version))
}

/// Copies into `new` the members of `old` that this build does not know, so a save never drops what a newer build of
/// the same file version wrote (new optional fields, whole sections, map keys such as an unknown source).
///
/// A member is unknown when `new` does not have it and `known` (the shape of every member this build knows) does not
/// have it either; a known member missing from `new` was removed on purpose and stays removed. Objects present in both
/// `new` and `old` are merged member by member; every other value of `new` (scalars, arrays, `null`) wins as it is.
pub(crate) fn keep_unknown_members(new: &mut Value, old: &Value, known: &Value) {
    let (Some(new), Some(old)) = (new.as_object_mut(), old.as_object()) else {
        return;
    };
    let known = known.as_object();
    for (key, old_value) in old {
        let known_value = known.and_then(|k| k.get(key));
        match new.get_mut(key) {
            Some(new_value) => {
                keep_unknown_members(new_value, old_value, known_value.unwrap_or(&Value::Null));
            }
            None if known_value.is_none() => {
                new.insert(key.clone(), old_value.clone());
            }
            None => {}
        }
    }
}

/// Deserializes `file` as `T`, repairing what does not fit instead of failing: when the whole value does not
/// deserialize, `base` is serialized and `file`'s members are laid over it one at a time; a member that breaks
/// deserialization (wrong type, unknown enum variant, out-of-range number) is descended into when both sides are
/// objects, and otherwise keeps `base`'s value. One bad value therefore never discards the rest of a file.
///
/// Returns the value and the pointers whose file values were not used. Fails only if `base` itself does not
/// round-trip, or if `file` is not an object and does not deserialize.
pub(crate) fn lenient<T>(file: &Value, base: &T) -> Result<(T, Vec<String>), String>
where
    T: Serialize + DeserializeOwned,
{
    if let Ok(value) = T::deserialize(file) {
        return Ok((value, Vec::new()));
    }
    let Some(members) = file.as_object() else {
        return Err("not a JSON object".into());
    };
    let mut doc = serde_json::to_value(base).map_err(|e| e.to_string())?;
    let fits = |doc: &Value| T::deserialize(doc).is_ok();
    let mut replaced = Vec::new();
    overlay(&mut doc, &mut Vec::new(), members, &fits, &mut replaced);
    let value = T::deserialize(&doc).map_err(|e| e.to_string())?;
    Ok((value, replaced))
}

/// Lays `members` (the file's object at `path`) over `doc`'s object at `path`, keeping only changes for which the
/// whole document still `fits`.
fn overlay(
    doc: &mut Value,
    path: &mut Vec<String>,
    members: &Map<String, Value>,
    fits: &dyn Fn(&Value) -> bool,
    replaced: &mut Vec<String>,
) {
    for (key, value) in members {
        path.push(key.clone());
        match put(doc, path, value.clone()) {
            None => replaced.push(pointer_of(path)),
            Some(previous) => {
                if !fits(doc) {
                    match previous {
                        Some(previous) => {
                            let both_objects = previous.is_object() && value.is_object();
                            put(doc, path, previous);
                            match value.as_object() {
                                Some(inner) if both_objects => {
                                    overlay(doc, path, inner, fits, replaced);
                                }
                                _ => replaced.push(pointer_of(path)),
                            }
                        }
                        None => {
                            remove(doc, path);
                            replaced.push(pointer_of(path));
                        }
                    }
                }
            }
        }
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[test]
    fn pointers_parse_and_print_per_rfc_6901() {
        assert_eq!(parse_pointer(""), Ok(vec![]));
        assert_eq!(parse_pointer("/"), Ok(vec![String::new()]));
        assert_eq!(
            parse_pointer("/editor/font_size"),
            Ok(vec!["editor".to_owned(), "font_size".to_owned()])
        );
        assert_eq!(
            parse_pointer("/a~1b/c~0d/~01"),
            Ok(vec!["a/b".to_owned(), "c~d".to_owned(), "~1".to_owned()])
        );
        assert!(parse_pointer("editor").is_err());
        assert!(parse_pointer("/a~2").is_err());
        assert!(parse_pointer("/a~").is_err());
        let tokens = vec!["a/b".to_owned(), "c~d".to_owned()];
        assert_eq!(pointer_of(&tokens), "/a~1b/c~0d");
        assert_eq!(parse_pointer(&pointer_of(&tokens)), Ok(tokens));
        assert_eq!(pointer_of(&[]), "");
    }

    #[test]
    fn get_and_put_only_descend_through_objects() {
        let mut doc = json!({"a": {"b": 1, "n": null}, "list": [1, 2]});
        let t = |p: &str| parse_pointer(p).expect("pointer");
        assert_eq!(get(&doc, &t("/a/b")), Some(&json!(1)));
        assert_eq!(get(&doc, &t("")), Some(&doc.clone()));
        assert_eq!(get(&doc, &t("/a/x")), None);
        assert_eq!(get(&doc, &t("/list/0")), None);
        assert_eq!(put(&mut doc, &t("/a/b"), json!(2)), Some(Some(json!(1))));
        assert_eq!(put(&mut doc, &t("/a/c"), json!(3)), Some(None));
        assert_eq!(
            put(&mut doc, &t("/a/n/x"), json!(3)),
            None,
            "parent is null"
        );
        assert_eq!(put(&mut doc, &t("/missing/x"), json!(3)), None);
        assert_eq!(put(&mut doc, &t(""), json!(3)), None);
        assert_eq!(
            doc,
            json!({"a": {"b": 2, "c": 3, "n": null}, "list": [1, 2]})
        );
    }

    #[test]
    fn versioned_header_is_read_with_bom_and_defaults_to_zero() {
        let (value, v) =
            parse_versioned(b"\xEF\xBB\xBF{\"version\": 3, \"x\": 1}", "version").expect("parse");
        assert_eq!((value["x"].clone(), v), (json!(1), 3));
        assert_eq!(parse_versioned(br#"{"x": 1}"#, "v").expect("parse").1, 0);
        for bad in [
            &b"{"[..],
            b"[1]",
            b"\"s\"",
            br#"{"v": -1}"#,
            br#"{"v": 1.5}"#,
            br#"{"v": "1"}"#,
            br#"{"v": 4294967296}"#,
        ] {
            assert!(
                parse_versioned(bad, "v").is_err(),
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn unknown_members_of_the_old_file_are_kept() {
        let known = json!({
            "version": 1,
            "editor": {"font_size": 17},
            "deep": {"num_ctx": 8192},
            "sources": {"sep": {"enabled": true}, "arxiv": {"enabled": true}}
        });
        let old = json!({
            "version": 1,
            "editor": {"font_size": 21, "line_height": 1.6},
            "deep": {"num_ctx": 4096, "future": "x"},
            "sources": {"sep": {"enabled": false, "weight": 2}, "arxiv": {"enabled": true}, "ncbi": {"enabled": true}},
            "sync": {"enabled": true}
        });
        let mut new = json!({
            "version": 1,
            "editor": {"font_size": 18},
            "deep": null,
            "sources": {"sep": {"enabled": true}}
        });
        keep_unknown_members(&mut new, &old, &known);
        assert_eq!(
            new,
            json!({
                "version": 1,
                "editor": {"font_size": 18, "line_height": 1.6},
                "deep": null,
                "sources": {"sep": {"enabled": true, "weight": 2}, "ncbi": {"enabled": true}},
                "sync": {"enabled": true}
            }),
            "new values win; unknown members are kept; a known member removed from new (arxiv) stays removed"
        );

        // Not objects: nothing to merge.
        let mut scalar = json!(3);
        keep_unknown_members(&mut scalar, &old, &known);
        assert_eq!(scalar, json!(3));
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Inner {
        n: u32,
        mode: Mode,
    }

    impl Default for Inner {
        fn default() -> Self {
            Self {
                n: 7,
                mode: Mode::A,
            }
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        A,
        B,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Outer {
        name: String,
        inner: Inner,
        map: std::collections::BTreeMap<Mode, bool>,
    }

    impl Default for Outer {
        fn default() -> Self {
            Self {
                name: "base".into(),
                inner: Inner::default(),
                map: [(Mode::A, true), (Mode::B, false)].into(),
            }
        }
    }

    #[test]
    fn lenient_keeps_what_fits_and_reports_what_it_replaced() {
        let base = Outer::default();
        // A valid file deserializes exactly (strict path).
        let (strict, replaced) =
            lenient(&json!({"name": "x", "map": {"b": true}}), &base).expect("lenient");
        assert_eq!(
            strict.map,
            [(Mode::B, true)].into(),
            "strict serde semantics are kept"
        );
        assert!(replaced.is_empty());

        let file = json!({
            "name": 42,                                  // wrong type -> base value
            "inner": {"n": 3, "mode": "zebra"},          // one bad member inside an object
            "map": {"a": false, "future_mode": true},    // unknown map key from a newer version
            "unknown": {"kept": "but ignored"}
        });
        let (value, mut replaced) = lenient(&file, &base).expect("lenient");
        replaced.sort();
        assert_eq!(value.name, "base");
        assert_eq!(
            value.inner,
            Inner {
                n: 3,
                mode: Mode::A
            }
        );
        assert_eq!(value.map, [(Mode::A, false), (Mode::B, false)].into());
        assert_eq!(replaced, ["/inner/mode", "/map/future_mode", "/name"]);

        assert!(lenient(&json!([1, 2]), &base).is_err());
    }
}
