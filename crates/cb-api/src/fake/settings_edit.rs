//! `update_settings(SettingsEdit)`: each op applied by JSON pointer to the LATEST settings (FakeCore holds its state
//! lock for the whole edit, so concurrent edits of different keys never overwrite each other), then validated. A
//! failed edit changes nothing.

use cb_types::{SETTINGS_VERSION, Settings, SettingsEdit, SettingsOp};

use crate::CoreError;

fn invalid(detail: impl Into<String>) -> CoreError {
    CoreError::new("Setting not changed", detail, false)
}

/// The settings after `edit`, or why it was refused. `Reset` takes the value from `defaults`.
pub(super) fn apply_edit(
    current: &Settings,
    defaults: &Settings,
    edit: &SettingsEdit,
) -> Result<Settings, CoreError> {
    if edit.ops.is_empty() {
        return Err(invalid("The edit had no changes in it."));
    }
    let mut doc = serde_json::to_value(current).map_err(|e| CoreError::internal(e.to_string()))?;
    let base = serde_json::to_value(defaults).map_err(|e| CoreError::internal(e.to_string()))?;
    for op in &edit.ops {
        let (pointer, value) = match op {
            SettingsOp::Set { pointer, value } => (pointer, value.clone()),
            SettingsOp::Reset { pointer } => {
                let value = base
                    .pointer(pointer)
                    .cloned()
                    .ok_or_else(|| invalid(format!("There is no setting at {pointer}.")))?;
                (pointer, value)
            }
        };
        if pointer.is_empty() || !pointer.starts_with('/') || pointer == "/version" {
            return Err(invalid(format!("{pointer:?} can't be changed.")));
        }
        let slot = doc
            .pointer_mut(pointer)
            .ok_or_else(|| invalid(format!("There is no setting at {pointer}.")))?;
        *slot = value;
    }
    let next: Settings = serde_json::from_value(doc)
        .map_err(|e| invalid(format!("That value doesn't fit: {e}.")))?;
    validate(&next)?;
    Ok(next)
}

/// Range checks the settings dialog also enforces.
fn validate(s: &Settings) -> Result<(), CoreError> {
    let range = |ok: bool, what: &str| {
        if ok {
            Ok(())
        } else {
            Err(invalid(what.to_owned()))
        }
    };
    range(
        s.version == SETTINGS_VERSION,
        "The settings version can't change.",
    )?;
    range(
        !s.library_dir.as_os_str().is_empty(),
        "The library needs a folder.",
    )?;
    range(
        (8.0..=48.0).contains(&s.editor.font_size),
        "Font size must be between 8 and 48.",
    )?;
    range(
        (30..=200).contains(&s.editor.measure_chars),
        "Line length must be between 30 and 200 characters.",
    )?;
    range(
        s.editor.autosave_idle_ms >= 200,
        "Autosave must wait at least 200 ms.",
    )?;
    range(
        s.editor.autosave_max_ms >= s.editor.autosave_idle_ms,
        "The autosave limit must be at least the idle delay.",
    )?;
    range(
        (0.5..=3.0).contains(&s.ui.ui_scale),
        "Interface scale must be between 0.5 and 3.",
    )?;
    range(
        (0.0..=1.0).contains(&s.network.openalex_reserve_frac),
        "The OpenAlex reserve must be between 0 and 1.",
    )?;
    range(
        (0.0..=2.0).contains(&s.dialogue.presence_penalty),
        "Presence penalty must be between 0 and 2.",
    )?;
    range(
        s.models.primary.num_ctx >= 2048 && s.models.fast.num_ctx >= 2048,
        "A model's context must be at least 2048 tokens.",
    )?;
    range(
        !s.models.primary.name.trim().is_empty() && !s.models.fast.name.trim().is_empty(),
        "A model needs a name.",
    )?;
    range(
        s.enrichment.max_llm_calls_per_entry >= 1,
        "Enrichment needs at least one model call per note.",
    )?;
    Ok(())
}

/// The value at `pointer`, for tests and error messages.
#[cfg(test)]
fn get(s: &Settings, pointer: &str) -> Option<serde_json::Value> {
    serde_json::to_value(s).ok()?.pointer(pointer).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cb_types::RefineStyle;
    use serde_json::json;

    fn base() -> Settings {
        Settings {
            library_dir: "C:\\Lib".into(),
            ..Settings::default()
        }
    }

    #[test]
    fn set_and_reset_by_pointer() {
        let s = base();
        let next = apply_edit(
            &s,
            &s,
            &SettingsEdit::set("/editor/measure_chars", json!(80)),
        )
        .expect("valid");
        assert_eq!(next.editor.measure_chars, 80);
        let style = apply_edit(
            &next,
            &s,
            &SettingsEdit::set("/enrichment/default_style", json!("concise")),
        )
        .expect("valid");
        assert_eq!(style.enrichment.default_style, RefineStyle::Concise);
        let reset =
            apply_edit(&style, &s, &SettingsEdit::reset("/editor/measure_chars")).expect("valid");
        assert_eq!(reset.editor.measure_chars, 72);
        assert_eq!(
            reset.enrichment.default_style,
            RefineStyle::Concise,
            "other keys untouched"
        );
        let both = apply_edit(
            &s,
            &s,
            &SettingsEdit::set("/ui/reduce_motion", json!(true)).then(SettingsOp::Set {
                pointer: "/network/sources/sep/enabled".into(),
                value: json!(false),
            }),
        )
        .expect("valid");
        assert!(both.ui.reduce_motion);
        assert_eq!(
            get(&both, "/network/sources/sep/enabled"),
            Some(json!(false))
        );
    }

    #[test]
    fn invalid_edits_change_nothing() {
        let s = base();
        for edit in [
            SettingsEdit::set("/editor/measure_chars", json!(5)),
            SettingsEdit::set("/editor/measure_chars", json!("wide")),
            SettingsEdit::set("/editor/no_such_key", json!(1)),
            SettingsEdit::set("/version", json!(2)),
            SettingsEdit::set("", json!({})),
            SettingsEdit::set("/ui/ui_scale", json!(9.0)),
            SettingsEdit::default(),
        ] {
            assert!(apply_edit(&s, &s, &edit).is_err(), "{edit:?}");
        }
        let half = SettingsEdit::set("/ui/reduce_motion", json!(true)).then(SettingsOp::Set {
            pointer: "/editor/font_size".into(),
            value: json!(200.0),
        });
        assert!(apply_edit(&s, &s, &half).is_err(), "all or nothing");
    }
}
