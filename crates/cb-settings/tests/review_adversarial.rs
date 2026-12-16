//! Adversarial review tests for cb-settings (reviewer-owned; each test documents a suspected defect and asserts the
//! behaviour the design requires, so a failing test is a confirmed finding).

#![allow(unsafe_code)]

use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use cb_settings::fsx::{self, Retry};
use cb_settings::{AppDirs, Secrets, SettingsEdit, SettingsStore, apply_edit, recommended};
use serde_json::{Value, json};

fn dirs_under(root: &Path) -> AppDirs {
    let data = root.join("Local").join("CommonBook").join("data");
    AppDirs {
        config: root.join("Roaming").join("CommonBook").join("config"),
        logs: data.join("logs"),
        recovery: data.join("recovery"),
        capture: data.join("capture"),
        backups: data.join("backups"),
        cache: data.join("cache"),
        data,
        default_library: root.join("Documents").join("Common Book"),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// 1. fsx: two writers of the same path share one "<name>.cb-tmp". The panic-hook / emergency flush (Retry::None)
//    and the periodic recovery-journal writer can write the same `recovery\<doc-id>.md` from two threads (§6.4).
//    An atomic replace must never expose a partial file to a reader.
// ---------------------------------------------------------------------------------------------------------------
#[test]
fn review_concurrent_writers_of_one_path_never_expose_a_partial_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = Arc::new(dir.path().join("journal.md"));
    let a: Arc<Vec<u8>> = Arc::new(vec![b'A'; 256 * 1024]);
    let b: Arc<Vec<u8>> = Arc::new(vec![b'B'; 128 * 1024]);
    fsx::atomic_write(&path, &a).expect("seed");

    let stop = Arc::new(AtomicBool::new(false));
    let torn = Arc::new(AtomicUsize::new(0));
    let torn_example = Arc::new(std::sync::Mutex::new(None::<(usize, u8)>));
    let write_errors = Arc::new(AtomicUsize::new(0));

    let reader = {
        let (path, a, b, stop, torn, torn_example) = (
            path.clone(),
            a.clone(),
            b.clone(),
            stop.clone(),
            torn.clone(),
            torn_example.clone(),
        );
        thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if let Ok(bytes) = fs::read(&*path)
                    && bytes != *a
                    && bytes != *b
                {
                    torn.fetch_add(1, Ordering::Relaxed);
                    let mut ex = torn_example.lock().expect("lock");
                    if ex.is_none() {
                        *ex = Some((bytes.len(), bytes.first().copied().unwrap_or(0)));
                    }
                }
            }
        })
    };
    let writer = |payload: Arc<Vec<u8>>, retry: Retry| {
        let (path, write_errors) = (path.clone(), write_errors.clone());
        thread::spawn(move || {
            for _ in 0..150 {
                if fsx::atomic_write_with(&path, &payload, retry).is_err() {
                    write_errors.fetch_add(1, Ordering::Relaxed);
                }
            }
        })
    };
    let wa = writer(a.clone(), Retry::Standard);
    let wb = writer(b.clone(), Retry::None);
    wa.join().expect("writer a");
    wb.join().expect("writer b");
    stop.store(true, Ordering::Relaxed);
    reader.join().expect("reader");

    let final_bytes = fs::read(&*path).expect("final read");
    let final_ok = final_bytes == *a || final_bytes == *b;
    eprintln!(
        "torn reads: {}, first torn (len, first byte): {:?}, write errors: {}, final complete: {}",
        torn.load(Ordering::Relaxed),
        torn_example.lock().expect("lock"),
        write_errors.load(Ordering::Relaxed),
        final_ok
    );
    assert!(
        final_ok,
        "final file is not one complete payload (len {})",
        final_bytes.len()
    );
    assert_eq!(
        torn.load(Ordering::Relaxed),
        0,
        "a reader saw a partial/foreign file during concurrent atomic writes"
    );
}

// ---------------------------------------------------------------------------------------------------------------
// 2. settings.json members unknown to this build (written by a newer build of the SAME SETTINGS_VERSION, which
//    "reads new optional fields with #[serde(default)]" without bumping the version) are dropped by the next save.
// ---------------------------------------------------------------------------------------------------------------
#[test]
fn review_save_keeps_members_this_build_does_not_know() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = dirs_under(root.path());
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("settings.json");
    fs::write(
        &path,
        br#"{"version": 1,
             "editor": {"font_size": 18, "line_height": 1.6},
             "sync": {"enabled": true, "folder": "D:\\Sync"}}"#,
    )
    .expect("write");
    let store = SettingsStore::new(&dirs);
    let s = store.load_or_default().expect("load");
    let s = apply_edit(
        &s,
        &SettingsEdit::set("/ui/reduce_motion", json!(true)),
        &dirs,
    )
    .expect("edit");
    store.save(&s).expect("save");

    let saved: Value = serde_json::from_slice(&fs::read(&path).expect("read")).expect("json");
    eprintln!("saved editor: {}", saved["editor"]);
    assert_eq!(
        saved["editor"]["line_height"],
        json!(1.6),
        "a newer build's same-version field was silently dropped"
    );
    assert_eq!(
        saved["sync"]["enabled"],
        json!(true),
        "a newer build's section was silently dropped"
    );
}

// ---------------------------------------------------------------------------------------------------------------
// 3. apply_edit accepts an empty library_dir (validation treats "" as 'not chosen yet'), so the running app gets a
//    relative (CWD-based) library root until the next restart repairs it.
// ---------------------------------------------------------------------------------------------------------------
#[test]
fn review_apply_edit_rejects_an_empty_library_dir() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = dirs_under(root.path());
    let s = recommended(&dirs);
    let result = apply_edit(&s, &SettingsEdit::set("/library_dir", json!("")), &dirs);
    eprintln!(
        "Set /library_dir \"\" -> {result:?}",
        result = result.as_ref().map(|s| s.library_dir.clone())
    );
    assert!(
        result.is_err(),
        "an empty (relative) library_dir was accepted by apply_edit"
    );
}

// ---------------------------------------------------------------------------------------------------------------
// 4. secrets.bin from a newer app ("v": 2, with a key this build does not know) is silently overwritten by
//    save_secrets, losing the unknown key (the versioned-file rule: newer files are never overwritten/dropped).
// ---------------------------------------------------------------------------------------------------------------
fn dpapi_protect(plain: &[u8]) -> Vec<u8> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    const ENTROPY: &[u8] = b"CommonBook/secrets.bin/v1";
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len()).expect("len"),
        pbData: plain.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(ENTROPY.len()).expect("len"),
        pbData: ENTROPY.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: test-only FFI; blobs point at live slices; output freed below.
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    assert_ne!(ok, 0, "CryptProtectData");
    // SAFETY: DPAPI returned cbData bytes at pbData.
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    // SAFETY: allocated by DPAPI with LocalAlloc.
    unsafe { LocalFree(out.pbData.cast()) };
    bytes
}

fn dpapi_unprotect(cipher: &[u8]) -> Vec<u8> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };
    const ENTROPY: &[u8] = b"CommonBook/secrets.bin/v1";
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(cipher.len()).expect("len"),
        pbData: cipher.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(ENTROPY.len()).expect("len"),
        pbData: ENTROPY.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: as above.
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    assert_ne!(ok, 0, "CryptUnprotectData");
    // SAFETY: as above.
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    // SAFETY: as above.
    unsafe { LocalFree(out.pbData.cast()) };
    bytes
}

#[test]
fn review_newer_secrets_file_is_not_overwritten_with_key_loss() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = dirs_under(root.path());
    fs::create_dir_all(&dirs.config).expect("mkdir");
    let path = dirs.config.join("secrets.bin");
    fs::write(
        &path,
        dpapi_protect(br#"{"v":2,"openalex_key":"oa-1","ncbi_key":"future-key-xyz"}"#),
    )
    .expect("write");
    let store = SettingsStore::new(&dirs);
    let mut s: Secrets = store
        .load_secrets()
        .expect("a newer secrets file still loads");
    assert_eq!(s.openalex_key.as_deref(), Some("oa-1"));
    s.core_key = Some("core-1".into());
    let saved = store.save_secrets(&s);
    let plain = dpapi_unprotect(&fs::read(&path).expect("read"));
    let text = String::from_utf8_lossy(&plain).into_owned();
    let backups: Vec<String> = fs::read_dir(&dirs.config)
        .expect("ls")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    eprintln!(
        "save_secrets -> {saved:?}; file now has v2 key: {}; files: {backups:?}",
        text.contains("ncbi_key")
    );
    assert!(
        saved.is_err() || text.contains("future-key-xyz") || backups.len() > 1,
        "a newer secrets.bin was overwritten and its unknown key was lost without a backup"
    );
}

// ---------------------------------------------------------------------------------------------------------------
// 5. Reads are not retried: a scanner/sync client holding settings.json without FILE_SHARE_READ for a moment makes
//    load_or_default fail with Io, though fsx retries the same condition for writes. If the caller then falls back
//    to recommended() and saves, the user's settings are replaced.
// ---------------------------------------------------------------------------------------------------------------
#[test]
fn review_load_survives_a_briefly_held_settings_file() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = dirs_under(root.path());
    let store = SettingsStore::new(&dirs);
    let mut s = recommended(&dirs);
    s.editor.font_size = 21.0;
    store.save(&s).expect("save");
    let path = dirs.config.join("settings.json");

    let (ready_tx, ready_rx) = mpsc::channel();
    let holder = thread::spawn(move || {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(0) // exclusive, as some scanners / sync clients briefly do
            .open(&path)
            .expect("open exclusively");
        ready_tx.send(()).expect("signal");
        thread::sleep(Duration::from_millis(150));
        drop(file);
    });
    ready_rx.recv().expect("ready");
    let loaded = store.load_or_default();
    holder.join().expect("holder");
    eprintln!(
        "load while held 150 ms -> {:?}",
        loaded.as_ref().map(|s| s.editor.font_size)
    );
    assert!(
        loaded.is_ok(),
        "a 150 ms sharing violation on read is not retried: {loaded:?}"
    );
}

// ---------------------------------------------------------------------------------------------------------------
// 6. Validation edges: keep_alive "1ns" (effectively 0: unload after every request) and an ollama_exe on a network
//    share are accepted.
// ---------------------------------------------------------------------------------------------------------------
// Fix pass: both edges are now refused (keep_alive has a 1m floor; ollama_exe must be on a local drive), so the
// test runs by default and also asserts the UNC case.
#[test]
fn review_validation_edges() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = dirs_under(root.path());
    let s = recommended(&dirs);
    let ns = apply_edit(
        &s,
        &SettingsEdit::set("/models/primary/keep_alive", json!("1ns")),
        &dirs,
    );
    let unc = apply_edit(
        &s,
        &SettingsEdit::set(
            "/models/ollama_exe",
            json!(r"\\203.0.113.9\share\ollama.exe"),
        ),
        &dirs,
    );
    eprintln!(
        "keep_alive 1ns accepted: {}; UNC ollama_exe accepted: {}",
        ns.is_ok(),
        unc.is_ok()
    );
    assert!(
        ns.is_err(),
        "keep_alive of 1ns is accepted (effectively keep_alive 0)"
    );
    assert!(unc.is_err(), "an ollama.exe on a network share is accepted");
}

// ---------------------------------------------------------------------------------------------------------------
// 1b. Same as 1, but both writers use Retry::Standard and every error code is recorded: a shared "<name>.cb-tmp"
//     lets one writer's ReplaceFileW consume the other's temp file (the other then fails with a non-transient
//     ERROR_FILE_NOT_FOUND even under Retry::Standard, or "succeeds" having installed the other writer's bytes).
// ---------------------------------------------------------------------------------------------------------------
#[test]
fn review_concurrent_standard_writers_of_one_path_both_succeed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = Arc::new(dir.path().join("draft.json"));
    fsx::atomic_write(&path, b"seed").expect("seed");
    let codes = Arc::new(std::sync::Mutex::new(Vec::<Option<i32>>::new()));
    let spawn = |tag: u8| {
        let (path, codes) = (path.clone(), codes.clone());
        thread::spawn(move || {
            let payload = vec![tag; 64 * 1024];
            for _ in 0..150 {
                if let Err(e) = fsx::atomic_write(&path, &payload) {
                    codes.lock().expect("lock").push(e.raw_os_error());
                }
            }
        })
    };
    let a = spawn(b'A');
    let b = spawn(b'B');
    a.join().expect("a");
    b.join().expect("b");
    let codes = codes.lock().expect("lock").clone();
    let mut summary = std::collections::BTreeMap::<String, usize>::new();
    for c in &codes {
        *summary.entry(format!("{c:?}")).or_default() += 1;
    }
    eprintln!("errors under Retry::Standard: {} {summary:?}", codes.len());
    assert!(
        codes.is_empty(),
        "concurrent Standard writes to one path failed: {summary:?}"
    );
}
