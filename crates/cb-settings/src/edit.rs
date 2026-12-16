//! `apply_edit`: field-level `SettingsEdit`s (RFC 6901 JSON pointers into serialized `Settings`).

use serde_json::Value;

use cb_types::settings::{EmbedProfile, ModelProfile, Settings, SettingsEdit, SettingsOp};

use crate::dirs::AppDirs;
use crate::error::SettingsError;
use crate::json;
use crate::recommended;
use crate::validate;

/// Applies a SettingsEdit to a serialized Settings value (pure; used by cb-core's settings actor and by tests).
///
/// `Set` replaces the value at its pointer; `Reset` copies the value at its pointer from `recommended(dirs)`. The
/// result must deserialize and validate, or nothing changes and an error is returned (an unknown pointer is an error
/// too). Edits to disjoint fields commute.
///
/// Details (all failures are `SettingsError::Parse` with a message naming the pointer, and `current` is never
/// modified, so a failed edit changes nothing):
/// - The ops of one edit apply in order and atomically: if any op fails, none takes effect.
/// - A pointer must name an existing setting. `Set` may also add a member to an existing map (for example
///   `/network/sources/<source>`), but a member the `Settings` model does not have is rejected rather than silently
///   dropped. Pointers into a profile that is `None` (such as `/models/deep/num_ctx` while Deep is off) do not exist;
///   set the whole profile instead.
/// - `Reset` of a field inside an optional profile that `recommended()` leaves `None` (Deep) uses that profile's
///   recommended values (`ModelProfile::recommended_deep`); `Reset` of the profile itself restores `None`.
/// - `Reset ""` restores every setting to `recommended(dirs)`; `Set ""` (a whole-settings write) is refused, since
///   field-level ops are what keep concurrent writers from losing each other's changes (§11).
/// - `/version` belongs to the file format, not to the user, and cannot be edited.
/// - The result is validated field by field (ranges, model names, finite `keep_alive` durations, ...). No rule spans
///   two fields, so edits to different fields succeed or fail independently and commute.
pub fn apply_edit(
    current: &Settings,
    edit: &SettingsEdit,
    dirs: &AppDirs,
) -> Result<Settings, SettingsError> {
    let mut doc = to_value(current)?;
    let defaults = Defaults::new(dirs)?;
    let mut touched: Vec<String> = Vec::with_capacity(edit.ops.len());
    for op in &edit.ops {
        match op {
            SettingsOp::Set { pointer, value } => {
                let tokens = editable(pointer)?;
                if tokens.is_empty() {
                    return Err(parse(format!(
                        "a whole-settings write is not an edit; set individual fields (pointer {pointer:?})"
                    )));
                }
                json::put(&mut doc, &tokens, value.clone()).ok_or_else(|| unknown(pointer))?;
                touched.push(pointer.clone());
            }
            SettingsOp::Reset { pointer } => {
                let tokens = editable(pointer)?;
                let value = defaults.at(&tokens).ok_or_else(|| unknown(pointer))?;
                if tokens.is_empty() {
                    let version = current.version;
                    doc = value.clone();
                    if let Some(root) = doc.as_object_mut() {
                        root.insert("version".into(), Value::from(version));
                    }
                } else {
                    json::put(&mut doc, &tokens, value.clone()).ok_or_else(|| unknown(pointer))?;
                }
                touched.push(pointer.clone());
            }
        }
    }

    let result: Settings = serde_json::from_value(doc)
        .map_err(|e| parse(format!("the edited settings are not valid: {e}")))?;

    // serde ignores members the model does not have, so a misspelled field would vanish silently: every edited
    // pointer must still exist after a round trip.
    let check = to_value(&result)?;
    if let Some(pointer) = touched.iter().find(|p| check.pointer(p).is_none()) {
        return Err(unknown(pointer));
    }

    let problems = validate::problems(&result);
    if !problems.is_empty() {
        return Err(parse(format!(
            "the edit was not applied: {}",
            validate::describe(&problems)
        )));
    }
    Ok(result)
}

/// Resets `pointers` (from `validate::problems`) to their recommended values. Used by the store to repair a file
/// whose values are out of range. Returns `None` if the repaired settings still do not deserialize or validate.
pub(crate) fn reset_pointers(
    current: &Settings,
    pointers: &[String],
    dirs: &AppDirs,
) -> Option<Settings> {
    let mut doc = serde_json::to_value(current).ok()?;
    let defaults = Defaults::new(dirs).ok()?;
    for pointer in pointers {
        let tokens = json::parse_pointer(pointer).ok()?;
        let value = defaults.at(&tokens)?;
        json::put(&mut doc, &tokens, value.clone())?;
    }
    let repaired: Settings = serde_json::from_value(doc).ok()?;
    validate::problems(&repaired).is_empty().then_some(repaired)
}

/// The sources of `Reset`: `recommended(dirs)`, and for pointers inside an optional profile that it leaves `None`,
/// the same settings with every optional profile filled in with its recommended values.
struct Defaults {
    recommended: Value,
    filled: Value,
}

/// `recommended(dirs)` with every optional profile filled in with its recommended values: the shape of every member
/// this build knows (used by `Reset` and by the store to tell known members of a file from unknown ones).
pub(crate) fn filled_recommended(dirs: &AppDirs) -> Settings {
    let mut full = recommended(dirs);
    full.models
        .deep
        .get_or_insert_with(ModelProfile::recommended_deep);
    full.models
        .embedding
        .get_or_insert_with(EmbedProfile::recommended);
    full
}

impl Defaults {
    fn new(dirs: &AppDirs) -> Result<Self, SettingsError> {
        Ok(Self {
            recommended: to_value(&recommended(dirs))?,
            filled: to_value(&filled_recommended(dirs))?,
        })
    }

    fn at(&self, tokens: &[String]) -> Option<&Value> {
        json::get(&self.recommended, tokens).or_else(|| json::get(&self.filled, tokens))
    }
}

/// Parses `pointer` and refuses `/version`.
fn editable(pointer: &str) -> Result<Vec<String>, SettingsError> {
    let tokens = json::parse_pointer(pointer).map_err(parse)?;
    if tokens.first().is_some_and(|t| t == "version") {
        return Err(parse(format!(
            "{pointer} is the settings file format version, not a setting"
        )));
    }
    Ok(tokens)
}

fn to_value(s: &Settings) -> Result<Value, SettingsError> {
    serde_json::to_value(s).map_err(|e| parse(format!("settings could not be serialized: {e}")))
}

fn unknown(pointer: &str) -> SettingsError {
    parse(format!("unknown setting {pointer:?}"))
}

fn parse(msg: impl Into<String>) -> SettingsError {
    SettingsError::Parse(msg.into())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use cb_types::resource::SourceId;
    use cb_types::settings::ThemeChoice;
    use serde_json::json;

    use super::*;

    fn dirs() -> AppDirs {
        AppDirs::from_roots(
            Path::new(r"C:\cb\config"),
            Path::new(r"C:\cb\data"),
            Path::new(r"C:\Users\me\Documents\Common Book"),
        )
    }

    fn base() -> Settings {
        recommended(&dirs())
    }

    fn set(pointer: &str, value: Value) -> SettingsEdit {
        SettingsEdit::set(pointer, value)
    }

    fn err_text(r: Result<Settings, SettingsError>) -> String {
        match r {
            Err(SettingsError::Parse(msg)) => msg,
            other => panic!("expected a Parse error, got {other:?}"),
        }
    }

    #[test]
    fn set_replaces_one_field() {
        let s = apply_edit(&base(), &set("/editor/font_size", json!(19.5)), &dirs()).expect("edit");
        let mut expected = base();
        expected.editor.font_size = 19.5;
        assert_eq!(s, expected);

        let s = apply_edit(&base(), &set("/ui/theme", json!("ink")), &dirs()).expect("edit");
        assert_eq!(s.ui.theme, ThemeChoice::Ink);
        let s = apply_edit(
            &base(),
            &set("/models/allow_evict_foreign", json!(false)),
            &dirs(),
        )
        .expect("edit");
        assert_eq!(s.models.allow_evict_foreign, Some(false));
        let s = apply_edit(
            &s,
            &set("/models/allow_evict_foreign", Value::Null),
            &dirs(),
        )
        .expect("edit");
        assert_eq!(s.models.allow_evict_foreign, None);
        // An integer is accepted for a float field.
        let s = apply_edit(&base(), &set("/editor/font_size", json!(18)), &dirs()).expect("edit");
        assert!((s.editor.font_size - 18.0).abs() < f32::EPSILON);
    }

    #[test]
    fn set_whole_profiles_and_map_members() {
        let deep = serde_json::to_value(ModelProfile::recommended_deep()).expect("value");
        let s = apply_edit(&base(), &set("/models/deep", deep), &dirs()).expect("edit");
        assert_eq!(s.models.deep, Some(ModelProfile::recommended_deep()));
        let s = apply_edit(&s, &set("/models/deep/num_ctx", json!(16384)), &dirs()).expect("edit");
        assert_eq!(s.models.deep.as_ref().map(|d| d.num_ctx), Some(16384));

        let s = apply_edit(
            &base(),
            &set("/network/sources/crossref/enabled", json!(true)),
            &dirs(),
        )
        .expect("edit");
        assert!(s.network.is_enabled(SourceId::Crossref));
        // A partial sources map (as read from an old file) still accepts a member for a known source.
        let mut partial = base();
        partial.network.sources.retain(|k, _| *k == SourceId::Sep);
        let s = apply_edit(
            &partial,
            &set("/network/sources/open_alex", json!({"enabled": false})),
            &dirs(),
        )
        .expect("edit");
        assert!(!s.network.is_enabled(SourceId::OpenAlex));
    }

    #[test]
    fn reset_restores_the_recommended_value() {
        let mut changed = base();
        changed.editor.font_size = 30.0;
        changed.ui.theme = ThemeChoice::Contrast;
        changed.library_dir = PathBuf::from(r"D:\Notes");
        let s = apply_edit(&changed, &SettingsEdit::reset("/editor/font_size"), &dirs())
            .expect("reset");
        assert!((s.editor.font_size - 17.0).abs() < f32::EPSILON);
        assert_eq!(
            s.ui.theme,
            ThemeChoice::Contrast,
            "only the pointer is reset"
        );
        let s = apply_edit(&changed, &SettingsEdit::reset("/library_dir"), &dirs()).expect("reset");
        assert_eq!(s.library_dir, dirs().default_library);
        let s = apply_edit(&changed, &SettingsEdit::reset("/editor"), &dirs()).expect("reset");
        assert_eq!(s.editor, base().editor);

        // Inside the optional Deep profile, Reset uses the recommended Deep values; on the profile it restores None.
        let mut with_deep = base();
        with_deep.models.deep = Some(ModelProfile {
            num_ctx: 4096,
            ..ModelProfile::recommended_deep()
        });
        let s = apply_edit(
            &with_deep,
            &SettingsEdit::reset("/models/deep/num_ctx"),
            &dirs(),
        )
        .expect("reset");
        assert_eq!(s.models.deep, Some(ModelProfile::recommended_deep()));
        let s =
            apply_edit(&with_deep, &SettingsEdit::reset("/models/deep"), &dirs()).expect("reset");
        assert_eq!(s.models.deep, None);

        // Reset "" restores everything but keeps the file version.
        let mut newer = changed.clone();
        newer.version = 7;
        let s = apply_edit(&newer, &SettingsEdit::reset(""), &dirs()).expect("reset all");
        assert_eq!(
            s,
            Settings {
                version: 7,
                ..base()
            }
        );
    }

    #[test]
    fn failures_change_nothing_and_name_the_pointer() {
        let before = base();
        let cases = [
            (set("/editor/fnot_size", json!(18)), "fnot_size"),
            (set("/editor/font_size", json!(500)), "/editor/font_size"),
            (set("/editor/font_size", json!("big")), "not valid"),
            (set("/ui/theme", json!("midnight")), "not valid"),
            (
                set("/models/deep/num_ctx", json!(8192)),
                "/models/deep/num_ctx",
            ),
            (set("/models/primary/keep_alive", json!("-1")), "keep_alive"),
            (
                set("/network/sources/not_a_source", json!({"enabled": true})),
                "not valid",
            ),
            (set("/version", json!(2)), "version"),
            (set("", json!({})), "whole-settings"),
            (set("editor/font_size", json!(18)), "JSON pointer"),
            (SettingsEdit::reset("/editor/nope"), "/editor/nope"),
            (SettingsEdit::reset("/version"), "version"),
        ];
        for (edit, needle) in cases {
            let msg = err_text(apply_edit(&before, &edit, &dirs()));
            assert!(msg.contains(needle), "{edit:?}: {msg}");
        }
        assert_eq!(before, base(), "the input is never modified");

        // One bad op makes the whole edit fail: the good op before it does not take effect either.
        let edit = set("/editor/font_size", json!(20)).then(SettingsOp::Set {
            pointer: "/ui/ui_scale".into(),
            value: json!(99),
        });
        assert!(apply_edit(&before, &edit, &dirs()).is_err());
    }

    #[test]
    fn disjoint_edits_commute() {
        let pairs = [
            (
                set("/editor/font_size", json!(20)),
                set("/ui/theme", json!("ink")),
            ),
            (
                set("/editor/autosave_idle_ms", json!(20_000)),
                set("/editor/autosave_max_ms", json!(30_000)),
            ),
            (
                set("/models/allow_evict_foreign", json!(true)),
                SettingsEdit::reset("/models/primary/num_ctx"),
            ),
            (
                set("/network/sources/arxiv/enabled", json!(true)),
                set("/network/offline", json!(true)),
            ),
            // A failing edit fails in both orders.
            (
                set("/ui/ui_scale", json!(10)),
                set("/ui/reduce_motion", json!(true)),
            ),
        ];
        for (a, b) in pairs {
            let ab = apply_edit(&base(), &a, &dirs()).and_then(|s| apply_edit(&s, &b, &dirs()));
            let ba = apply_edit(&base(), &b, &dirs()).and_then(|s| apply_edit(&s, &a, &dirs()));
            assert_eq!(ab.is_ok(), ba.is_ok(), "{a:?} / {b:?}");
            if let (Ok(ab), Ok(ba)) = (ab, ba) {
                assert_eq!(ab, ba, "{a:?} / {b:?}");
            }
        }
    }

    #[test]
    fn pointer_escapes_are_honoured() {
        // No settings key contains '/' or '~', so an escaped token names a member that does not exist.
        let msg = err_text(apply_edit(
            &base(),
            &set("/editor~1font_size", json!(18)),
            &dirs(),
        ));
        assert!(msg.contains("unknown setting"), "{msg}");
    }

    #[test]
    fn reset_pointers_repairs_invalid_fields() {
        let mut broken = base();
        broken.editor.font_size = -3.0;
        broken.models.primary.keep_alive = "-1".into();
        let pointers: Vec<String> = validate::problems(&broken)
            .into_iter()
            .map(|p| p.pointer)
            .collect();
        let repaired = reset_pointers(&broken, &pointers, &dirs()).expect("repaired");
        assert_eq!(repaired, base());
    }
}
