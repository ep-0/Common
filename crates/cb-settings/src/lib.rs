//! Application directories, the settings store (versioned migrations, read-only newer files), DPAPI-protected secrets,
//! the User-Agent and `fsx` atomic file replacement (DESIGN §4.3).
//!
//! The settings data model itself (`Settings` and everything it contains, `Secrets`, `SessionState`, `SettingsEdit`,
//! `SETTINGS_VERSION`) is defined in `cb_types::settings` and re-exported here, so `cb-api` and the UI can use it
//! without depending on this crate. This crate owns the file and OS side.

pub mod fsx;

mod dirs;
mod dpapi;
mod edit;
mod error;
mod json;
mod migrations;
mod store;
mod validate;

pub use cb_types::settings::*;

pub use crate::dirs::AppDirs;
pub use crate::edit::apply_edit;
pub use crate::error::SettingsError;
pub use crate::store::SettingsStore;

/// Compile-time project contact URL for the User-Agent (set in `.cargo/config.toml` `[env]`; the build fails if it is
/// absent). It never carries an email address.
pub const PROJECT_URL: &str = env!("CB_PROJECT_URL");

// The build also fails if CB_PROJECT_URL is set but is not a plain http(s) URL, or carries an email address (§11:
// the User-Agent never does).
const _: () = assert!(
    is_contact_url(PROJECT_URL),
    "CB_PROJECT_URL must be an http(s) URL with no spaces and no email address"
);

/// `https://` or `http://` followed by at least one character, with no `@`, blanks or control characters.
const fn is_contact_url(url: &str) -> bool {
    let bytes = url.as_bytes();
    let scheme_len = if starts_with(bytes, b"https://") {
        8
    } else if starts_with(bytes, b"http://") {
        7
    } else {
        return false;
    };
    if bytes.len() <= scheme_len {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' || bytes[i] <= b' ' || bytes[i] == 0x7F {
            return false;
        }
        i += 1;
    }
    true
}

const fn starts_with(bytes: &[u8], prefix: &[u8]) -> bool {
    if bytes.len() < prefix.len() {
        return false;
    }
    let mut i = 0;
    while i < prefix.len() {
        if bytes[i] != prefix[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The recommended settings of §4.3 for this machine: `Settings::default()` (whose values are the recommended
/// profiles and defaults) with `library_dir` set to `dirs.default_library`.
///
/// A free function, because `Settings` is defined in cb_types (an inherent impl here would break the orphan rule) and
/// cb-types cannot see `AppDirs`.
#[must_use]
pub fn recommended(dirs: &AppDirs) -> Settings {
    Settings {
        library_dir: dirs.default_library.clone(),
        ..Settings::default()
    }
}

/// The User-Agent of every outgoing HTTP request:
/// `"Common/<ver> (+<PROJECT_URL>; desktop app) reqwest/0.13"`. Never carries an email address.
#[must_use]
pub fn user_agent() -> String {
    format!(
        "{}/{} (+{PROJECT_URL}; desktop app) reqwest/0.13",
        cb_types::APP_NAME,
        env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cb_types::llm::Lane;

    use super::*;

    fn dirs_under(root: &str) -> AppDirs {
        let root = PathBuf::from(root);
        AppDirs {
            config: root.join("config"),
            data: root.join("data"),
            logs: root.join("data").join("logs"),
            recovery: root.join("data").join("recovery"),
            capture: root.join("data").join("capture"),
            backups: root.join("data").join("backups"),
            cache: root.join("data").join("cache"),
            default_library: root.join("Common"),
        }
    }

    #[test]
    fn recommended_only_adds_the_library_dir() {
        let dirs = dirs_under(r"C:\cb-test");
        let s = recommended(&dirs);
        assert_eq!(s.library_dir, dirs.default_library);
        assert_eq!(
            Settings {
                library_dir: PathBuf::new(),
                ..s
            },
            Settings::default()
        );
        assert_eq!(Settings::default().version, SETTINGS_VERSION);
    }

    /// The numbers of docs/research/model_benchmark.md ("Decision") and §4.3 "Recommended profiles".
    #[test]
    fn recommended_matches_the_benchmark() {
        let s = recommended(&dirs_under(r"C:\cb-test"));
        let m = &s.models;
        // Primary: qwen3.5:9b on the GPU at num_ctx 16384 (33.5 tok/s measured), 8 threads, floor 25 tok/s.
        assert_eq!(
            (m.primary.name.as_str(), m.primary.lane, m.primary.num_ctx),
            ("qwen3.5:9b", Lane::Gpu, 16384)
        );
        assert_eq!(m.primary.num_thread, Some(8));
        assert_eq!(m.primary.family, ModelFamily::Qwen35);
        assert!((m.primary_min_decode_tok_s - 25.0).abs() < f32::EPSILON);
        // Fast: qwen3.5:4b pinned to the CPU (num_gpu 0), num_ctx 8192, 8 threads.
        assert_eq!(
            (
                m.fast.name.as_str(),
                m.fast.lane,
                m.fast.num_ctx,
                m.fast.num_gpu
            ),
            ("qwen3.5:4b", Lane::Cpu, 8192, Some(0))
        );
        assert_eq!(m.fast.num_thread, Some(8));
        // Embedding: 512 dims, 4 threads (8 + 8 + 4 = the 20 physical cores).
        let embed = m.embedding.as_ref().expect("embedding profile");
        assert_eq!(
            (embed.name.as_str(), embed.dims, embed.num_ctx),
            ("qwen3-embedding:0.6b", 512, 2048)
        );
        assert_eq!(embed.num_thread, Some(4));
        // Deep is opt-in (None); its recommended profile needs draft_num_predict 0 at num_ctx 8192 or it fails to load.
        assert_eq!(m.deep, None);
        let deep = ModelProfile::recommended_deep();
        assert_eq!(deep.name, "qwen3.6:35b-a3b");
        assert_eq!(
            (deep.draft_num_predict, deep.num_ctx, deep.num_gpu),
            (Some(0), 8192, None)
        );
        // Finite keep_alive everywhere.
        for keep_alive in [
            &m.primary.keep_alive,
            &m.fast.keep_alive,
            &embed.keep_alive,
            &deep.keep_alive,
        ] {
            let secs = validate::parse_go_duration(keep_alive).unwrap_or(f64::NAN);
            assert!(secs > 0.0 && secs.is_finite(), "{keep_alive}");
        }
        assert_eq!(validate::problems(&s), vec![]);
    }

    /// v1.2 `ModelSettings`: no calibration or probe fields (they live in `app_meta` as `MachineFacts`),
    /// `force_single_gpu_lane` off, `AnalyzeStrategy::Auto`, and `allow_evict_foreign` "ask".
    #[test]
    fn model_settings_have_the_v1_2_shape() {
        let s = recommended(&dirs_under(r"C:\cb-test"));
        let json = serde_json::to_value(&s).expect("serialize");
        let models = json["models"].as_object().expect("models");
        for gone in [
            "primary_calibration",
            "single_gpu_lane",
            "pause_cpu_lane_during_dialogue",
        ] {
            assert!(!models.contains_key(gone), "{gone} must not be a setting");
        }
        assert_eq!(models["force_single_gpu_lane"], false);
        assert_eq!(models["analyze_strategy"], "auto");
        assert_eq!(models["allow_evict_foreign"], serde_json::Value::Null);
        assert_eq!(models["gpu_reservation_secs"], 120);
        assert_eq!(s.models.analyze_strategy, AnalyzeStrategy::Auto);
    }

    #[test]
    fn user_agent_names_the_app_and_project_url_but_no_email() {
        let ua = user_agent();
        assert!(ua.starts_with(&format!("Common/{} (+", env!("CARGO_PKG_VERSION"))));
        assert!(ua.contains(PROJECT_URL));
        assert!(ua.ends_with("; desktop app) reqwest/0.13"));
        assert!(!ua.contains('@'));
    }

    #[test]
    fn contact_url_check() {
        assert!(is_contact_url(PROJECT_URL));
        assert!(is_contact_url("https://example.org/common"));
        assert!(is_contact_url("http://x"));
        for bad in [
            "",
            "https://",
            "ftp://example.org",
            "example.org",
            "https://a b",
            "mailto:me@example.org",
            "https://me@example.org",
        ] {
            assert!(!is_contact_url(bad), "{bad}");
        }
    }
}
