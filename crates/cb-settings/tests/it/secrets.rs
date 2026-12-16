//! secrets.bin: DPAPI round trip through the store, `SecretsPatch` apply, and unreadable files.

use std::fs;

use cb_settings::{Secrets, SecretsPatch, SecretsStatus, SettingsError, SettingsStore};

use crate::{file_names, temp_dirs};

const KEY: &str = "oa-4f9c2b7e1d";

/// True if `needle` occurs in `haystack` as UTF-8 or UTF-16LE bytes.
fn contains_text(haystack: &[u8], needle: &str) -> bool {
    let utf8 = needle.as_bytes();
    let utf16: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
    haystack.windows(utf8.len()).any(|w| w == utf8)
        || haystack.windows(utf16.len()).any(|w| w == utf16)
}

#[test]
fn a_missing_file_means_no_keys() {
    let (_root, dirs) = temp_dirs();
    assert_eq!(
        SettingsStore::new(&dirs).load_secrets().expect("load"),
        Secrets::default()
    );
}

#[test]
fn patched_keys_round_trip_encrypted() {
    let (_root, dirs) = temp_dirs();
    let store = SettingsStore::new(&dirs);

    let mut secrets = store.load_secrets().expect("load");
    secrets.apply(SecretsPatch {
        openalex: Some(Some(format!("  {KEY}  "))),
        core: Some(Some("core-key-123".into())),
        ..SecretsPatch::default()
    });
    store.save_secrets(&secrets).expect("save");

    let raw = fs::read(dirs.config.join("secrets.bin")).expect("read");
    assert!(
        !contains_text(&raw, KEY),
        "the key must not be stored in clear text"
    );
    assert!(
        !contains_text(&raw, "openalex_key"),
        "not even the field names"
    );
    assert!(serde_json::from_slice::<serde_json::Value>(&raw).is_err());

    let loaded = store.load_secrets().expect("load");
    assert_eq!(loaded.openalex_key.as_deref(), Some(KEY));
    assert_eq!(loaded.core_key.as_deref(), Some("core-key-123"));
    assert_eq!(
        loaded.status(),
        SecretsStatus {
            openalex: true,
            semantic_scholar: false,
            core: true
        }
    );
    assert!(
        !format!("{loaded:?}").contains(KEY),
        "Debug never prints keys"
    );

    // Clearing a key (and leaving the others alone) persists too.
    let mut cleared = loaded;
    cleared.apply(SecretsPatch {
        core: Some(None),
        ..SecretsPatch::default()
    });
    store.save_secrets(&cleared).expect("save");
    let reloaded = store.load_secrets().expect("load");
    assert_eq!(reloaded.openalex_key.as_deref(), Some(KEY));
    assert_eq!(reloaded.core_key, None);
    assert_eq!(file_names(&dirs.config), ["secrets.bin"]);
}

#[test]
fn an_unreadable_blob_is_an_error_and_is_kept_before_replacing() {
    let (_root, dirs) = temp_dirs();
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("secrets.bin");
    let original = b"this was never encrypted by DPAPI";
    fs::write(&path, original).expect("write");
    let store = SettingsStore::new(&dirs);

    let err = store.load_secrets().expect_err("unreadable");
    assert!(matches!(err, SettingsError::Dpapi(_)), "{err:?}");
    assert_eq!(fs::read(&path).expect("read"), original);

    let fresh = Secrets {
        semantic_scholar_key: Some("s2-key".into()),
        ..Secrets::default()
    };
    store.save_secrets(&fresh).expect("save");
    assert_eq!(
        fs::read(dirs.config.join("secrets.unreadable.bin.bak")).expect("bak"),
        original
    );
    assert_eq!(store.load_secrets().expect("load"), fresh);
}
