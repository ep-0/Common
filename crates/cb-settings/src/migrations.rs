//! Settings and session-file migrations (owned by the `settings` unit; private).
//!
//! One pure `step_{N}_to_{N+1}(serde_json::Value) -> Result<serde_json::Value, SettingsError>` function per version
//! step, applied in order by `SettingsStore::load_or_default` after the original file is copied to
//! `settings.v{N}.json.bak`. Each step has a fixture test. `session.json` (`"v"`) uses the same pattern.
//! Example: a design-v1.1 file carrying `models.primary_calibration` migrates to version 1 and drops it (machine
//! measurements live in `app_meta` as `MachineFacts`).
//!
//! Version 0 is any file written before its format carried a version: for `settings.json`, the design-v1.1 layout
//! (no `"version"` member, or `"version": 0`).

use serde_json::Value;

use cb_types::settings::SETTINGS_VERSION;

use crate::error::SettingsError;

/// One migration step: version N in, version N + 1 out.
type Step = fn(Value) -> Result<Value, SettingsError>;

/// `SETTINGS_STEPS[n]` migrates a settings file from version `n` to `n + 1`.
const SETTINGS_STEPS: [Step; SETTINGS_VERSION as usize] = [step_0_to_1];

/// Applies every settings step from `from` up to `SETTINGS_VERSION`, in order. A file that is already current is
/// returned unchanged.
pub(crate) fn migrate_settings(value: Value, from: u32) -> Result<Value, SettingsError> {
    run(&SETTINGS_STEPS, value, from)
}

/// Applies every session step from `from` up to `SESSION_VERSION`, in order.
pub(crate) fn migrate_session(value: Value, from: u32) -> Result<Value, SettingsError> {
    run(&session::STEPS, value, from)
}

fn run(steps: &[Step], mut value: Value, from: u32) -> Result<Value, SettingsError> {
    let start = usize::try_from(from).unwrap_or(usize::MAX);
    for step in steps.iter().skip(start) {
        value = step(value)?;
    }
    Ok(value)
}

/// Fields of the design-v1.1 `ModelSettings` that held machine measurements. v1.2 moved them to `app_meta`
/// (`MachineFacts`): they are dropped, not converted (`single_gpu_lane` was measured by the co-residency probe; the
/// user's own choice is the new `force_single_gpu_lane`, which keeps its default).
const V1_1_MACHINE_FIELDS: [&str; 3] = [
    "primary_calibration",
    "single_gpu_lane",
    "pause_cpu_lane_during_dialogue",
];

/// Settings version 0 (design v1.1) to 1 (design v1.2): drops the machine-measurement fields of `models` and stamps
/// `"version": 1`. Everything else keeps its value (unknown members are ignored when the result is deserialized).
fn step_0_to_1(mut value: Value) -> Result<Value, SettingsError> {
    let root = value
        .as_object_mut()
        .ok_or_else(|| SettingsError::Migration {
            from: 0,
            msg: "settings.json is not a JSON object".into(),
        })?;
    if let Some(models) = root.get_mut("models").and_then(Value::as_object_mut) {
        for field in V1_1_MACHINE_FIELDS {
            models.remove(field);
        }
    }
    root.insert("version".into(), Value::from(1_u32));
    Ok(value)
}

pub(crate) mod session {
    //! `session.json` steps (`"v"`).

    use serde_json::Value;

    use super::Step;
    use crate::error::SettingsError;

    /// Current `session.json` format (`{"v": 1, ...}`).
    pub(crate) const SESSION_VERSION: u32 = 1;

    /// `STEPS[n]` migrates a session file from version `n` to `n + 1`.
    pub(super) const STEPS: [Step; SESSION_VERSION as usize] = [step_0_to_1];

    /// Session version 0 (an unversioned file) to 1: the members are unchanged; `"v": 1` is added.
    pub(super) fn step_0_to_1(mut value: Value) -> Result<Value, SettingsError> {
        let root = value
            .as_object_mut()
            .ok_or_else(|| SettingsError::Migration {
                from: 0,
                msg: "session.json is not a JSON object".into(),
            })?;
        root.insert("v".into(), Value::from(1_u32));
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use cb_types::settings::{ModelProfile, SessionState, Settings};
    use serde_json::json;

    use super::*;

    const SETTINGS_V0: &str = include_str!("../tests/fixtures/settings.v0.json");
    const SESSION_V0: &str = include_str!("../tests/fixtures/session.v0.json");

    fn fixture(text: &str) -> Value {
        serde_json::from_str(text).expect("fixture parses")
    }

    #[test]
    fn settings_step_0_to_1_drops_the_v1_1_machine_fields() {
        let before = fixture(SETTINGS_V0);
        assert!(
            before["models"].get("primary_calibration").is_some(),
            "fixture shape"
        );
        let after = step_0_to_1(before.clone()).expect("step");
        assert_eq!(after["version"], json!(1));
        let models = after["models"].as_object().expect("models");
        for field in V1_1_MACHINE_FIELDS {
            assert!(!models.contains_key(field), "{field} survived");
        }
        // Every other member is untouched.
        let mut expected = before;
        for field in V1_1_MACHINE_FIELDS {
            expected["models"]
                .as_object_mut()
                .expect("models")
                .remove(field);
        }
        expected["version"] = json!(1);
        assert_eq!(after, expected);

        // The result deserializes into the v1.2 model with the user's choices kept.
        let s: Settings = serde_json::from_value(after).expect("deserializes");
        assert_eq!(s.version, 1);
        assert!(
            !s.models.force_single_gpu_lane,
            "a measured flag is not turned into a user choice"
        );
        assert_eq!(s.models.primary.num_ctx, 12288);
        assert_eq!(s.models.fast, ModelProfile::recommended_fast());
        assert!((s.editor.font_size - 19.0).abs() < f32::EPSILON);
        assert_eq!(s.ui.theme, cb_types::settings::ThemeChoice::Sepia);
    }

    #[test]
    fn settings_step_0_to_1_handles_files_without_models() {
        assert_eq!(step_0_to_1(json!({})).expect("step"), json!({"version": 1}));
        assert_eq!(
            step_0_to_1(json!({"models": null, "version": 0})).expect("step"),
            json!({"models": null, "version": 1})
        );
        assert!(matches!(
            step_0_to_1(json!([1])),
            Err(SettingsError::Migration { from: 0, .. })
        ));
    }

    #[test]
    fn migrate_settings_runs_from_the_file_version_to_the_current_one() {
        let value = fixture(SETTINGS_V0);
        let migrated = migrate_settings(value.clone(), 0).expect("migrate");
        assert_eq!(migrated["version"], json!(SETTINGS_VERSION));
        // An already current file is unchanged.
        let current = json!({"version": SETTINGS_VERSION, "models": {"primary_calibration": 1}});
        assert_eq!(
            migrate_settings(current.clone(), SETTINGS_VERSION).expect("noop"),
            current
        );
    }

    #[test]
    fn session_step_0_to_1_adds_the_version() {
        let before = fixture(SESSION_V0);
        assert!(before.get("v").is_none(), "fixture shape");
        let after = session::step_0_to_1(before.clone()).expect("step");
        assert_eq!(after["v"], json!(1));
        let mut expected = before;
        expected["v"] = json!(1);
        assert_eq!(after, expected);
        let state: SessionState = serde_json::from_value(after).expect("deserializes");
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.active, 1);
        assert_eq!(
            migrate_session(fixture(SESSION_V0), 0).expect("migrate")["v"],
            json!(1)
        );
        assert!(session::step_0_to_1(json!("x")).is_err());
    }
}
