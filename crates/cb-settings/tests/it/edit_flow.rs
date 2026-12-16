//! The settings actor's cycle (load, `apply_edit`, save, reload) through the public API.

use cb_settings::{SettingsEdit, SettingsError, SettingsOp, SettingsStore, apply_edit};
use serde_json::json;

use crate::temp_dirs;

#[test]
fn edits_persist_and_a_rejected_edit_changes_nothing() {
    let (_root, dirs) = temp_dirs();
    let store = SettingsStore::new(&dirs);
    let current = store.load_or_default().expect("load");

    let edit = SettingsEdit::set("/editor/font_size", json!(19)).then(SettingsOp::Set {
        pointer: "/models/allow_evict_foreign".into(),
        value: json!(false),
    });
    let next = apply_edit(&current, &edit, &dirs).expect("valid edit");
    store.save(&next).expect("save");
    let reloaded = store.load_or_default().expect("reload");
    assert_eq!(reloaded, next);
    assert_eq!(reloaded.models.allow_evict_foreign, Some(false));

    let bad = SettingsEdit::set("/editor/font_size", json!(0));
    let err = apply_edit(&reloaded, &bad, &dirs).expect_err("out of range");
    assert!(
        matches!(&err, SettingsError::Parse(msg) if msg.contains("/editor/font_size")),
        "{err:?}"
    );
    assert_eq!(
        store.load_or_default().expect("reload"),
        next,
        "nothing changed"
    );

    let reset =
        apply_edit(&reloaded, &SettingsEdit::reset("/editor/font_size"), &dirs).expect("reset");
    assert!((reset.editor.font_size - 17.0).abs() < f32::EPSILON);
    assert_eq!(
        reset.models.allow_evict_foreign,
        Some(false),
        "other fields untouched"
    );
}
