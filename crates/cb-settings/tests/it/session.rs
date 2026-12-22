//! session.json: `{"v": 1, ...}`; older versions migrate; `"v": 99` and unreadable files are left untouched.

use std::fs;

use cb_settings::{SessionState, SettingsError, SettingsStore, TabState};
use serde_json::{Value, json};

use crate::{file_names, temp_dirs};

const SESSION_V0: &str = include_str!("../fixtures/session.v0.json");

fn sample() -> SessionState {
    SessionState {
        tabs: vec![
            TabState {
                kind: "essay".into(),
                target: r"C:\Users\me\Documents\Common\essay.md".into(),
                caret: 42,
                scroll_y: 120.5,
                right: false,
            },
            TabState {
                kind: "dialogue".into(),
                target: "0192f0c4-4b1e-7c3a-9d2e-0a1b2c3d4e5f".into(),
                caret: 0,
                scroll_y: 0.0,
                right: true,
            },
        ],
        active: 1,
        beside: Some(0),
        left_share: 0.625,
        closed_stack: vec![TabState {
            kind: "entry".into(),
            target: "0192f0c4-0000-7000-8000-000000000001".into(),
            caret: 3,
            scroll_y: 10.0,
            right: false,
        }],
        panel_sizes: vec![240.0, 720.0, 320.0],
        library_visible: false,
        essays_open: false,
        folders_open: vec!["Metaphysics".into()],
        dialogues_open: true,
        doc_targets: [("0192f0c4-0000-7000-8000-000000000002".parse().expect("id"), 1500)].into(),
        unsent: vec![cb_types::Unsent {
            text: "Is a hole a thing?".into(),
            ..Default::default()
        }],
    }
}

#[test]
fn missing_gives_the_default_session() {
    let (_root, dirs) = temp_dirs();
    assert_eq!(
        SettingsStore::new(&dirs).load_session().expect("load"),
        SessionState::default()
    );
}

#[test]
fn v1_round_trips_with_a_top_level_v() {
    let (_root, dirs) = temp_dirs();
    let store = SettingsStore::new(&dirs);
    store.save_session(&sample()).expect("save");
    let raw: Value =
        serde_json::from_slice(&fs::read(dirs.config.join("session.json")).expect("read"))
            .expect("json");
    assert_eq!(raw["v"], json!(1));
    assert_eq!(raw["active"], json!(1), "fields sit beside \"v\"");
    assert_eq!(raw["tabs"][0]["caret"], json!(42));
    assert_eq!(store.load_session().expect("load"), sample());
    assert_eq!(file_names(&dirs.config), ["session.json"]);
}

#[test]
fn an_unversioned_file_is_migrated_when_read() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("session.json");
    fs::write(&path, SESSION_V0).expect("write");
    let s = SettingsStore::new(&dirs).load_session().expect("load");
    assert_eq!(s.tabs.len(), 2);
    assert_eq!(s.active, 1);
    assert_eq!(s.panel_sizes, [240.0, 720.0, 320.0]);
    assert_eq!(
        fs::read_to_string(&path).expect("read"),
        SESSION_V0,
        "reading never writes"
    );
}

#[test]
fn a_newer_file_is_left_untouched() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("session.json");
    let original = br#"{"v": 99, "tabs": [{"kind": "essay", "target": "x", "caret": 1, "scroll_y": 0}], "panes": {}}"#;
    fs::write(&path, original).expect("write");
    let store = SettingsStore::new(&dirs);

    assert_eq!(store.load_session().expect("load"), SessionState::default());
    let err = store
        .save_session(&sample())
        .expect_err("a newer file is not replaced");
    assert!(
        matches!(&err, SettingsError::Io(msg) if msg.contains("version 99") && msg.contains("left untouched")),
        "{err:?}"
    );
    assert_eq!(fs::read(&path).expect("read"), original);
    assert_eq!(file_names(&dirs.config), ["session.json"]);
}

#[test]
fn an_unreadable_file_gives_the_default_and_is_kept_before_replacing() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("session.json");
    let original = b"{\"v\": 1, \"tabs\": [";
    fs::write(&path, original).expect("write");
    let store = SettingsStore::new(&dirs);
    assert_eq!(store.load_session().expect("load"), SessionState::default());
    assert_eq!(fs::read(&path).expect("read"), original);

    store.save_session(&sample()).expect("save");
    assert_eq!(
        fs::read(dirs.config.join("session.unreadable.json.bak")).expect("bak"),
        original
    );
    assert_eq!(store.load_session().expect("load"), sample());
}

#[test]
fn bad_values_are_reset_one_by_one_and_the_result_is_consistent() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let closed: Vec<Value> = (0..30)
        .map(|i| json!({"kind": "essay", "target": format!("{i}.md"), "caret": i, "scroll_y": 0.0}))
        .collect();
    let file = json!({
        "v": 1,
        "tabs": [{"kind": "essay", "target": "a.md", "caret": 5, "scroll_y": 2.0}],
        "active": 7,
        "closed_stack": closed,
        "panel_sizes": "wide",
        "library_visible": false,
        "essays_open": 12
    });
    fs::write(dirs.config.join("session.json"), file.to_string()).expect("write");
    let s = SettingsStore::new(&dirs).load_session().expect("load");
    assert_eq!(s.tabs.len(), 1);
    assert_eq!(s.active, 0, "clamped to the only tab");
    assert_eq!(s.closed_stack.len(), SessionState::MAX_CLOSED);
    assert_eq!(
        s.closed_stack.last().map(|t| t.caret),
        Some(29),
        "the most recent are kept"
    );
    assert!(s.panel_sizes.is_empty());
    assert!(!s.library_visible);
    assert!(s.essays_open);
}

#[test]
fn nonsense_about_the_sides_costs_no_tab() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let load = |sides: [Value; 3], active: Value, beside: Value, share: Value| {
        let tabs: Vec<Value> = sides
            .iter()
            .enumerate()
            .map(|(i, right)| json!({"kind": "essay", "target": "", "caret": i, "scroll_y": 0.0, "right": right}))
            .collect();
        let file =
            json!({"v": 1, "tabs": tabs, "active": active, "beside": beside, "left_share": share});
        fs::write(dirs.config.join("session.json"), file.to_string()).expect("write");
        let s = SettingsStore::new(&dirs).load_session().expect("load");
        let tabs = s.tabs.iter().map(|t| (t.caret, t.right)).collect::<Vec<_>>();
        (tabs, s.active, s.beside, s.left_share)
    };
    let (no, yes) = (json!(false), json!(true));
    assert_eq!(
        load([yes.clone(), no.clone(), yes.clone()], json!(2), json!(1), json!(0.25)),
        (vec![(1, false), (0, true), (2, true)], 2, Some(0), 0.25)
    );
    assert_eq!(
        load([yes.clone(), yes.clone(), yes.clone()], json!(1), json!(0), json!(7)),
        (vec![(0, false), (1, false), (2, false)], 1, None, 0.5),
        "nothing is on the left"
    );
    assert_eq!(
        load([json!("left"), json!(null), yes], json!(-1), json!("x"), json!(null)),
        (vec![(0, false), (1, false), (2, true)], 0, Some(2), 0.5)
    );
}
