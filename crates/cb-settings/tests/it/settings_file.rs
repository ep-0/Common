//! settings.json: defaults, round trip, forward-compatible reads, migration with `.bak`, read-only newer files and
//! unreadable files.

use std::fs;

use cb_settings::{
    ModelProfile, SETTINGS_VERSION, SettingsError, SettingsStore, ThemeChoice, recommended,
};
use cb_types::resource::SourceId;
use serde_json::{Value, json};

use crate::{file_names, temp_dirs};

const SETTINGS_V0: &str = include_str!("../fixtures/settings.v0.json");

fn read_json(path: &std::path::Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read")).expect("json")
}

#[test]
fn a_missing_file_gives_the_recommended_settings_without_writing() {
    let (_root, dirs) = temp_dirs();
    let store = SettingsStore::new(&dirs);
    assert_eq!(store.load_or_default().expect("load"), recommended(&dirs));
    assert!(!dirs.config.exists(), "loading never creates files");
}

#[test]
fn save_then_load_round_trips() {
    let (_root, dirs) = temp_dirs();
    let store = SettingsStore::new(&dirs);
    let mut s = recommended(&dirs);
    s.editor.font_size = 19.5;
    s.ui.theme = ThemeChoice::Light;
    s.models.deep = Some(ModelProfile::recommended_deep());
    s.models.allow_evict_foreign = Some(true);
    s.network.polite_email = Some("me@example.org".into());
    s.enrichment.paused = true;
    store.save(&s).expect("save (creates the config folder)");

    assert_eq!(store.load_or_default().expect("load"), s);
    let path = dirs.config.join("settings.json");
    let text = fs::read_to_string(&path).expect("read");
    assert!(
        text.contains("\n  \"version\": 1"),
        "pretty-printed with the version:\n{text}"
    );
    assert_eq!(read_json(&path)["version"], json!(SETTINGS_VERSION));
    assert_eq!(
        file_names(&dirs.config),
        ["settings.json"],
        "no temp or backup files"
    );
}

#[test]
fn forward_compatible_load_keeps_good_values_and_repairs_bad_ones() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("settings.json");
    let original = br#"{
        "version": 1,
        "editor": {"font_size": 21, "measure_chars": "wide", "font_family": "Iowan Old Style"},
        "ui": {"theme": "midnight", "ui_scale": 1.25},
        "models": {"primary": {"name": "qwen3.5:9b", "lane": "gpu", "num_ctx": 12288, "keep_alive": "-1",
                               "family": "qwen35", "num_thread": 6}},
        "network": {"sources": {"sep": {"enabled": false}, "some_future_source": {"enabled": true}}},
        "a_future_section": {"x": 1}
    }"#;
    fs::write(&path, original).expect("write");
    let s = SettingsStore::new(&dirs).load_or_default().expect("load");

    let rec = recommended(&dirs);
    // Kept: every value that fits.
    assert!((s.editor.font_size - 21.0).abs() < f32::EPSILON);
    assert_eq!(s.editor.font_family, "Iowan Old Style");
    assert!((s.ui.ui_scale - 1.25).abs() < f32::EPSILON);
    assert_eq!(s.models.primary.num_ctx, 12288);
    assert_eq!(s.models.primary.num_thread, Some(6));
    assert!(!s.network.is_enabled(SourceId::Sep));
    // Repaired: wrong type, unknown variant, an infinite keep_alive; missing sections and sources take defaults.
    assert_eq!(s.editor.measure_chars, rec.editor.measure_chars);
    assert_eq!(s.ui.theme, rec.ui.theme);
    assert_eq!(s.models.primary.keep_alive, "15m");
    assert_eq!(s.network.sources.len(), SourceId::ALL.len());
    assert!(s.network.is_enabled(SourceId::OpenAlex));
    assert_eq!(s.dialogue, rec.dialogue);
    assert_eq!(
        s.library_dir, dirs.default_library,
        "an absent library_dir is the default library"
    );
    // Reading never writes.
    assert_eq!(fs::read(&path).expect("read"), original);
}

#[test]
fn a_utf8_bom_is_accepted() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    fs::write(
        dirs.config.join("settings.json"),
        b"\xEF\xBB\xBF{\"version\": 1, \"ui\": {\"theme\": \"light\"}}",
    )
    .expect("write");
    let s = SettingsStore::new(&dirs).load_or_default().expect("load");
    assert_eq!(s.ui.theme, ThemeChoice::Light);
}

#[test]
fn a_version_0_file_is_backed_up_migrated_and_saved() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("settings.json");
    fs::write(&path, SETTINGS_V0).expect("write fixture");
    let store = SettingsStore::new(&dirs);

    let s = store.load_or_default().expect("load");
    assert_eq!(s.version, SETTINGS_VERSION);
    // The user's choices survive the migration.
    assert_eq!(s.models.primary.num_ctx, 12288);
    assert!((s.editor.font_size - 19.0).abs() < f32::EPSILON);
    assert_eq!(
        s.ui.theme,
        ThemeChoice::Dark,
        "the old looks were never shown; the app was always dark"
    );
    assert!(!s.network.is_enabled(SourceId::Sep));
    assert!(
        !s.models.force_single_gpu_lane,
        "the measured single_gpu_lane is not a user choice"
    );

    // The original is kept byte for byte, and the new file is version 1 without the v1.1 machine fields.
    let bak = dirs.config.join("settings.v0.json.bak");
    assert_eq!(fs::read_to_string(&bak).expect("bak"), SETTINGS_V0);
    let saved = read_json(&path);
    assert_eq!(saved["version"], json!(1));
    let models = saved["models"].as_object().expect("models");
    for gone in [
        "primary_calibration",
        "single_gpu_lane",
        "pause_cpu_lane_during_dialogue",
    ] {
        assert!(!models.contains_key(gone), "{gone} survived the migration");
    }
    assert_eq!(
        file_names(&dirs.config),
        ["settings.json", "settings.v0.json.bak"]
    );

    // Loading again is a plain load: same settings, nothing rewritten.
    let saved_bytes = fs::read(&path).expect("read");
    assert_eq!(store.load_or_default().expect("reload"), s);
    assert_eq!(fs::read(&path).expect("read"), saved_bytes);
    assert_eq!(fs::read_to_string(&bak).expect("bak"), SETTINGS_V0);
}

#[test]
fn a_file_without_a_version_is_version_0() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let original =
        r#"{"editor": {"font_size": 18}, "models": {"primary_calibration": {"num_ctx": 9000}}}"#;
    fs::write(dirs.config.join("settings.json"), original).expect("write");
    let s = SettingsStore::new(&dirs).load_or_default().expect("load");
    assert!((s.editor.font_size - 18.0).abs() < f32::EPSILON);
    assert_eq!(
        fs::read_to_string(dirs.config.join("settings.v0.json.bak")).expect("bak"),
        original
    );
    assert_eq!(
        read_json(&dirs.config.join("settings.json"))["version"],
        json!(1)
    );
}

#[test]
fn a_newer_file_loads_read_only_and_is_never_overwritten() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("settings.json");
    let original = br#"{"version": 99, "editor": {"font_size": 22}, "ui": {"theme": "aurora"},
                        "brand_new_section": {"enabled": true}}"#;
    fs::write(&path, original).expect("write");
    let store = SettingsStore::new(&dirs);

    // Loads: the known fields are read; the version shows it is read-only.
    let s = store.load_or_default().expect("a newer file still loads");
    assert_eq!(s.version, 99);
    assert!((s.editor.font_size - 22.0).abs() < f32::EPSILON);
    assert_eq!(
        s.ui.theme,
        ThemeChoice::Dark,
        "an unknown variant takes the default"
    );

    // Never overwritten: neither the read-only settings nor any other settings.
    let refused = SettingsError::NewerVersion {
        found: 99,
        supported: SETTINGS_VERSION,
    };
    assert_eq!(store.save(&s), Err(refused.clone()));
    let mut fresh = recommended(&dirs);
    fresh.editor.font_size = 12.0;
    assert_eq!(store.save(&fresh), Err(refused.clone()));
    assert_eq!(fs::read(&path).expect("read"), original);
    assert_eq!(
        file_names(&dirs.config),
        ["settings.json"],
        "no backup or temp files"
    );
    assert!(refused.to_string().contains("read-only"));
}

#[test]
fn an_unreadable_file_is_reported_and_kept_before_it_is_replaced() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("settings.json");
    let store = SettingsStore::new(&dirs);
    let originals = [
        &b"{\"version\": 1, \"editor\": "[..],
        b"[1, 2]",
        br#"{"version": "one"}"#,
    ];
    // A later incident never overwrites the backup of an earlier one: it gets the next free number.
    let bak_names = [
        "settings.unreadable.json.bak",
        "settings.unreadable-2.json.bak",
        "settings.unreadable-3.json.bak",
    ];
    for (original, bak) in originals.iter().zip(bak_names) {
        fs::write(&path, original).expect("write");
        let err = store.load_or_default().expect_err("unreadable");
        assert!(matches!(err, SettingsError::Parse(_)), "{err:?}");
        assert_eq!(
            fs::read(&path).expect("read"),
            *original,
            "loading leaves it alone"
        );

        store.save(&recommended(&dirs)).expect("save over it");
        assert_eq!(fs::read(dirs.config.join(bak)).expect("bak"), *original);
        assert_eq!(store.load_or_default().expect("load"), recommended(&dirs));
    }
    for (original, bak) in originals.iter().zip(bak_names) {
        assert_eq!(
            fs::read(dirs.config.join(bak)).expect("bak"),
            *original,
            "earlier backups are intact"
        );
    }

    // The same unreadable bytes again are not copied a second time.
    fs::write(&path, originals[0]).expect("write");
    store.save(&recommended(&dirs)).expect("save over it");
    let mut expected = vec!["settings.json"];
    expected.extend(bak_names);
    expected.sort_unstable();
    assert_eq!(file_names(&dirs.config), expected);
}

/// Members written by a newer build of the same file version (new optional fields, new sections, new map keys) are
/// carried over by a save; known members take the saved values.
#[test]
fn a_save_keeps_members_this_build_does_not_know() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("settings.json");
    fs::write(
        &path,
        br#"{"version": 1,
             "editor": {"font_size": 18, "line_height": 1.6},
             "network": {"sources": {"sep": {"enabled": false, "weight": 3}, "ncbi": {"enabled": true}}},
             "models": {"deep": null},
             "sync": {"enabled": true}}"#,
    )
    .expect("write");
    let store = SettingsStore::new(&dirs);
    let mut s = store.load_or_default().expect("load");
    assert!(!s.network.is_enabled(SourceId::Sep));
    s.editor.font_size = 20.0;
    s.models.deep = Some(ModelProfile::recommended_deep());
    store.save(&s).expect("save");

    let saved = read_json(&path);
    assert_eq!(saved["editor"]["font_size"], json!(20.0));
    assert_eq!(saved["editor"]["line_height"], json!(1.6));
    assert_eq!(saved["sync"], json!({"enabled": true}));
    assert_eq!(
        saved["network"]["sources"]["ncbi"],
        json!({"enabled": true})
    );
    assert_eq!(
        saved["network"]["sources"]["sep"],
        json!({"enabled": false, "weight": 3})
    );
    assert_eq!(saved["models"]["deep"]["name"], json!("qwen3.6:35b-a3b"));
    assert_eq!(
        store.load_or_default().expect("reload"),
        s,
        "the kept members do not disturb this build"
    );
    assert_eq!(file_names(&dirs.config), ["settings.json"]);
}

/// Earlier builds of the same file version wrote settings that this one no longer has. Whatever they hold, the file
/// loads, and a save leaves them as they are.
#[test]
fn settings_that_no_longer_exist_load_and_are_kept() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("settings.json");
    let old = json!({
        "version": 1,
        "models": {"allow_spawn": false, "analyze_strategy": "split"},
        "network": {"max_requests_per_entry": 5, "instant_wikipedia": true},
        "enrichment": {"paused": true, "verify": "always", "annotate": "gpu_only",
                       "suggestions_while_writing": false, "max_llm_calls_per_entry": 0},
        "dialogue": {"presence_penalty": 0.5, "default_mode": "socratic", "default_challenge": "gentle",
                     "use_book_default": false, "show_thinking": false},
        "first_run_done": true,
        "consent_version": 1
    });
    fs::write(&path, old.to_string()).expect("write");
    let store = SettingsStore::new(&dirs);

    let mut s = store.load_or_default().expect("load");
    assert!(!s.models.allow_spawn && s.enrichment.paused);
    assert_eq!((s.network.max_requests_per_entry, s.dialogue.presence_penalty), (5, 0.5));

    s.editor.font_size = 20.0;
    store.save(&s).expect("save");
    let saved = read_json(&path);
    assert_eq!(saved["editor"]["font_size"], json!(20.0));
    for at in [
        "/models/analyze_strategy",
        "/network/instant_wikipedia",
        "/enrichment/verify",
        "/enrichment/annotate",
        "/enrichment/suggestions_while_writing",
        "/enrichment/max_llm_calls_per_entry",
        "/dialogue/default_mode",
        "/dialogue/default_challenge",
        "/dialogue/use_book_default",
        "/dialogue/show_thinking",
        "/first_run_done",
        "/consent_version",
    ] {
        assert!(old.pointer(at).is_some(), "{at}");
        assert_eq!(saved.pointer(at), old.pointer(at), "{at}");
    }
    assert_eq!(store.load_or_default().expect("reload"), s);
}

/// A settings.json that could not be read (held exclusively for longer than the read retries) is backed up before a
/// later save replaces it, because the settings saved then did not come from it.
#[test]
fn a_file_that_could_not_be_loaded_is_backed_up_before_a_save() {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::sync::mpsc;
    use std::time::Duration;

    let (_root, dirs) = temp_dirs();
    let store = SettingsStore::new(&dirs);
    let mut mine = recommended(&dirs);
    mine.editor.font_size = 23.0;
    store.save(&mine).expect("save");
    let path = dirs.config.join("settings.json");
    let original = fs::read(&path).expect("read");

    let (ready_tx, ready_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let holder = {
        let path = path.clone();
        std::thread::spawn(move || {
            let file = OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&path)
                .expect("open exclusively");
            ready_tx.send(()).expect("signal");
            let _ = release_rx.recv_timeout(Duration::from_secs(10));
            drop(file);
        })
    };
    ready_rx.recv().expect("ready");
    let err = store
        .load_or_default()
        .expect_err("held for the whole retry window");
    assert!(matches!(err, SettingsError::Io(_)), "{err:?}");
    release_tx.send(()).expect("release");
    holder.join().expect("holder");

    // The caller fell back to the recommended settings and saves them: the user's file is kept.
    store.save(&recommended(&dirs)).expect("save");
    assert_eq!(
        fs::read(dirs.config.join("settings.unloaded.json.bak")).expect("bak"),
        original
    );
    // Once a save went through, later saves make no further backup.
    store.save(&mine).expect("save");
    assert_eq!(
        file_names(&dirs.config),
        ["settings.json", "settings.unloaded.json.bak"]
    );
}

#[test]
fn concurrent_saves_never_mix_files() {
    let (_root, dirs) = temp_dirs();
    let store = SettingsStore::new(&dirs);
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let store = store.clone();
            let mut s = recommended(&dirs);
            s.editor.measure_chars = 60 + i;
            std::thread::spawn(move || {
                for _ in 0..5 {
                    store.save(&s).expect("save");
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("thread");
    }
    let s = store.load_or_default().expect("load");
    assert!((60..68).contains(&s.editor.measure_chars));
    assert_eq!(file_names(&dirs.config), ["settings.json"]);
}
