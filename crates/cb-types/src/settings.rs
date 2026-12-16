//! The settings data model (§4.3) as pure serde data, so cb-api and the UI can use it without depending on
//! cb-settings. cb-settings owns the file side (AppDirs, SettingsStore, migrations, DPAPI) and re-exports these types.
//!
//! Every settings struct is `#[serde(default)]`: a field missing from `settings.json` takes the value of the struct's
//! `Default`, which equals the recommended value of §4.3 (only `Settings::library_dir` needs the app directories and is
//! filled by `cb_settings::recommended`). Unknown fields are ignored, so an older app can read a newer file's known
//! fields (it still refuses to overwrite it; see `SettingsStore`).

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::dialogue::{Challenge, DialogueMode};
use crate::docs::CiteStyle;
use crate::entry::RefineStyle;
use crate::llm::Lane;
use crate::resource::SourceId;

/// Current `settings.json` schema version (`Settings::version`).
pub const SETTINGS_VERSION: u32 = 1;

/// Selects sampling presets (§8.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelFamily {
    Qwen35,
    Qwen36,
    Qwen4,
    Other,
}

/// Load-time options are FIXED per profile; the request builder cannot change them (prevents reloads).
/// `draft_num_predict` is load-time too: qwen3.6:35b-a3b fails to load (HTTP 500) on 8 GB unless it is 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelProfile {
    pub name: String,
    pub lane: Lane,
    pub num_ctx: u32,
    pub num_gpu: Option<i32>,
    pub num_thread: Option<u32>,
    pub draft_num_predict: Option<i32>,
    /// Always finite (never negative), e.g. "15m".
    pub keep_alive: String,
    pub family: ModelFamily,
}

impl ModelProfile {
    /// Primary: qwen3.5:9b on the GPU, num_ctx 16384 (a valid calibration overrides it), 8 threads, kept 15 minutes.
    #[must_use]
    pub fn recommended_primary() -> Self {
        Self {
            name: "qwen3.5:9b".into(),
            lane: Lane::Gpu,
            num_ctx: 16384,
            num_gpu: None,
            num_thread: Some(8),
            draft_num_predict: None,
            keep_alive: "15m".into(),
            family: ModelFamily::Qwen35,
        }
    }

    /// Fast: qwen3.5:4b on the CPU (`num_gpu` 0), num_ctx 8192, 8 threads, kept 10 minutes.
    #[must_use]
    pub fn recommended_fast() -> Self {
        Self {
            name: "qwen3.5:4b".into(),
            lane: Lane::Cpu,
            num_ctx: 8192,
            num_gpu: Some(0),
            num_thread: Some(8),
            draft_num_predict: None,
            keep_alive: "10m".into(),
            family: ModelFamily::Qwen35,
        }
    }

    /// Deep (opt-in, §7.3): qwen3.6:35b-a3b, num_ctx 8192, `draft_num_predict` 0 (required, or the load fails), never
    /// `num_gpu`. It runs alone (exclusive), so it keeps Ollama's default thread count, as benchmarked.
    #[must_use]
    pub fn recommended_deep() -> Self {
        Self {
            name: "qwen3.6:35b-a3b".into(),
            lane: Lane::Gpu,
            num_ctx: 8192,
            num_gpu: None,
            num_thread: None,
            draft_num_predict: Some(0),
            keep_alive: "10m".into(),
            family: ModelFamily::Qwen36,
        }
    }
}

/// The embedding model profile (always on the CPU embed lane).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmbedProfile {
    pub name: String,
    /// 512, validated; fallback 1024.
    pub dims: u32,
    pub num_ctx: u32,
    pub num_thread: Option<u32>,
    pub keep_alive: String,
}

impl EmbedProfile {
    /// qwen3-embedding:0.6b, 512 dims, num_ctx 2048, 4 threads, kept 30 minutes.
    #[must_use]
    pub fn recommended() -> Self {
        Self {
            name: "qwen3-embedding:0.6b".into(),
            dims: 512,
            num_ctx: 2048,
            num_thread: Some(4),
            keep_alive: "30m".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackgroundPolicy {
    #[default]
    Auto,
    Always,
    Never,
}

/// User-owned; core never writes it. Auto = Combined, and an ENTRY switches to Split after 2 Combined validation
/// failures (recorded in its stage state, not in settings). Split = 3 short calls sharing one prefix (§8.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalyzeStrategy {
    #[default]
    Auto,
    Combined,
    Split,
}

/// Settings hold only user choices. Machine-specific measurements (calibration, co-residency) live in app_meta as
/// `MachineFacts` (§4.1). Core changes a setting only through the same `SettingsEdit` path as the UI (§4.16).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelSettings {
    /// None = user-level OLLAMA_HOST, else http://127.0.0.1:11434 (§7.1).
    pub ollama_url: Option<String>,
    pub ollama_exe: Option<PathBuf>,
    pub allow_spawn: bool,
    /// num_ctx here is the default; a valid calibration overrides it (`effective_profiles`).
    pub primary: ModelProfile,
    pub fast: ModelProfile,
    pub embedding: Option<EmbedProfile>,
    pub deep: Option<ModelProfile>,
    pub gpu_for_background: GpuBackgroundPolicy,
    /// R2 dialogue reservation window, default 120.
    pub gpu_reservation_secs: u32,
    /// Lifecycle gate (§7.4), for EVERY role: None = ask (CoreEvent::Question) before unloading or reloading another
    /// client's model; Some(true/false) only after the user ticks "Remember". Default None (never silently evict).
    pub allow_evict_foreign: Option<bool>,
    /// Default Auto.
    pub analyze_strategy: AnalyzeStrategy,
    /// Advanced, default false: R6 even when the co-residency probe passed.
    pub force_single_gpu_lane: bool,
    /// Calibration throughput floor, default 25.0.
    pub primary_min_decode_tok_s: f32,
    /// R7 single-model mode chosen by the user ("Use the 4B for dialogue").
    pub dialogue_on_fast: bool,
    /// Advanced, default false: an OWNED server gets OLLAMA_FLASH_ATTENTION=1 + OLLAMA_KV_CACHE_TYPE=q8_0.
    pub owned_kv_cache_q8: bool,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            ollama_url: None,
            ollama_exe: None,
            allow_spawn: true,
            primary: ModelProfile::recommended_primary(),
            fast: ModelProfile::recommended_fast(),
            embedding: Some(EmbedProfile::recommended()),
            deep: None,
            gpu_for_background: GpuBackgroundPolicy::Auto,
            gpu_reservation_secs: 120,
            allow_evict_foreign: None,
            analyze_strategy: AnalyzeStrategy::Auto,
            force_single_gpu_lane: false,
            primary_min_decode_tok_s: 25.0,
            dialogue_on_fast: false,
            owned_kv_cache_q8: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticQueryPolicy {
    #[default]
    GeneratedOnly,
    OriginalIfShort,
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceToggle {
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    pub offline: bool,
    /// One toggle per source; opt-in sources (`SourceId::is_opt_in`) start disabled.
    pub sources: BTreeMap<SourceId, SourceToggle>,
    pub semantic_query_policy: SemanticQueryPolicy,
    /// 8.
    pub max_requests_per_entry: u32,
    /// 0.20, kept for user-initiated searches.
    pub openalex_reserve_frac: f64,
    /// Default false.
    pub instant_wikipedia: bool,
    /// Only if typed by the user; Crossref/NCBI.
    pub polite_email: Option<String>,
}

impl NetworkSettings {
    /// The default toggles: every source, enabled unless it is opt-in.
    #[must_use]
    pub fn default_sources() -> BTreeMap<SourceId, SourceToggle> {
        SourceId::ALL
            .into_iter()
            .map(|s| {
                (
                    s,
                    SourceToggle {
                        enabled: !s.is_opt_in(),
                    },
                )
            })
            .collect()
    }

    /// Whether `source` is enabled. A source missing from the map (e.g. added by a newer version) uses its default.
    #[must_use]
    pub fn is_enabled(&self, source: SourceId) -> bool {
        self.sources
            .get(&source)
            .map_or(!source.is_opt_in(), |t| t.enabled)
    }
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            offline: false,
            sources: Self::default_sources(),
            semantic_query_policy: SemanticQueryPolicy::GeneratedOnly,
            max_requests_per_entry: 8,
            openalex_reserve_frac: 0.20,
            instant_wikipedia: false,
            polite_email: None,
        }
    }
}

/// API keys. Never sent to the UI and never logged: `Debug` redacts the values.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets {
    pub openalex_key: Option<String>,
    pub semantic_scholar_key: Option<String>,
    pub core_key: Option<String>,
}

impl Secrets {
    /// Which keys are set (what the UI may see).
    #[must_use]
    pub fn status(&self) -> SecretsStatus {
        SecretsStatus {
            openalex: self.openalex_key.is_some(),
            semantic_scholar: self.semantic_scholar_key.is_some(),
            core: self.core_key.is_some(),
        }
    }

    /// Applies a patch: `None` leaves a key unchanged, `Some(None)` clears it, `Some(Some(v))` sets it. Values are
    /// trimmed, and a blank value clears the key.
    pub fn apply(&mut self, patch: SecretsPatch) {
        fn set(slot: &mut Option<String>, change: Option<Option<String>>) {
            if let Some(value) = change {
                *slot = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
            }
        }
        set(&mut self.openalex_key, patch.openalex);
        set(&mut self.semantic_scholar_key, patch.semantic_scholar);
        set(&mut self.core_key, patch.core);
    }
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = |k: &Option<String>| if k.is_some() { "<set>" } else { "<unset>" };
        f.debug_struct("Secrets")
            .field("openalex_key", &shown(&self.openalex_key))
            .field("semantic_scholar_key", &shown(&self.semantic_scholar_key))
            .field("core_key", &shown(&self.core_key))
            .finish()
    }
}

/// Which API keys are set; the only view of secrets the UI gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsStatus {
    pub openalex: bool,
    pub semantic_scholar: bool,
    pub core: bool,
}

/// A change to the API keys sent by the UI. `None` = unchanged, `Some(None)` = clear, `Some(Some(key))` = set.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsPatch {
    #[serde(
        deserialize_with = "crate::serde_util::double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub openalex: Option<Option<String>>,
    #[serde(
        deserialize_with = "crate::serde_util::double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub semantic_scholar: Option<Option<String>>,
    #[serde(
        deserialize_with = "crate::serde_util::double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub core: Option<Option<String>>,
}

impl fmt::Debug for SecretsPatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = |c: &Option<Option<String>>| match c {
            None => "<unchanged>",
            Some(None) => "<clear>",
            Some(Some(_)) => "<set>",
        };
        f.debug_struct("SecretsPatch")
            .field("openalex", &shown(&self.openalex))
            .field("semantic_scholar", &shown(&self.semantic_scholar))
            .field("core", &shown(&self.core))
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifyPolicy {
    Never,
    /// Borderline metrics or a rewrite from the 4B.
    #[default]
    Borderline,
    Always,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotatePolicy {
    #[default]
    Off,
    GpuOnly,
    Always,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnrichSettings {
    pub auto_enrich: bool,
    pub verify: VerifyPolicy,
    pub annotate: AnnotatePolicy,
    /// Clarify.
    pub default_style: RefineStyle,
    /// True.
    pub headline_refined_when_ok: bool,
    pub suggestions_while_writing: bool,
    /// 6.
    pub max_llm_calls_per_entry: u32,
    pub paused: bool,
}

impl Default for EnrichSettings {
    fn default() -> Self {
        Self {
            auto_enrich: true,
            verify: VerifyPolicy::Borderline,
            annotate: AnnotatePolicy::Off,
            default_style: RefineStyle::Clarify,
            headline_refined_when_ok: true,
            suggestions_while_writing: true,
            max_llm_calls_per_entry: 6,
            paused: false,
        }
    }
}

/// Windows high-contrast mode forces Contrast (§9.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    Paper,
    Ink,
    Sepia,
    Contrast,
    System,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Georgia.
    pub font_family: String,
    /// 17.
    pub font_size: f32,
    /// 72.
    pub measure_chars: u32,
    pub autosave: bool,
    /// 1500.
    pub autosave_idle_ms: u32,
    /// 10000.
    pub autosave_max_ms: u32,
    pub spellcheck: bool,
    /// Spelling language, e.g. "en_US" (the embedded dictionary).
    pub language: String,
    pub cite_style: CiteStyle,
    pub smart_punctuation: bool,
    pub typewriter: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_family: "Georgia".into(),
            font_size: 17.0,
            measure_chars: 72,
            autosave: true,
            autosave_idle_ms: 1500,
            autosave_max_ms: 10_000,
            spellcheck: true,
            language: "en_US".into(),
            cite_style: CiteStyle::AuthorYear,
            smart_punctuation: false,
            typewriter: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DialogueSettings {
    pub default_mode: DialogueMode,
    pub default_challenge: Challenge,
    pub use_book_default: bool,
    pub show_thinking: bool,
    /// 1.0, tuned by cb-eval.
    pub presence_penalty: f32,
}

impl Default for DialogueSettings {
    fn default() -> Self {
        Self {
            default_mode: DialogueMode::Open,
            default_challenge: Challenge::Firm,
            use_book_default: true,
            show_thinking: true,
            presence_penalty: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    /// "win-shift-j".
    pub global_hotkey: Option<String>,
    pub restore_focus: bool,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            global_hotkey: Some("win-shift-j".into()),
            restore_focus: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub theme: ThemeChoice,
    pub ui_scale: f32,
    pub reduce_motion: bool,
    pub caret_blink: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::Paper,
            ui_scale: 1.0,
            reduce_motion: false,
            caret_blink: true,
        }
    }
}

/// Every user choice (`settings.json`, roams).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    /// Filled from `AppDirs::default_library` by `cb_settings::recommended`; empty in `Settings::default()`.
    pub library_dir: PathBuf,
    pub models: ModelSettings,
    pub network: NetworkSettings,
    pub enrichment: EnrichSettings,
    pub editor: EditorSettings,
    pub dialogue: DialogueSettings,
    pub capture: CaptureSettings,
    pub ui: UiSettings,
    pub first_run_done: bool,
    pub consent_version: u32,
}

impl Default for Settings {
    /// The recommended settings of §4.3 with an empty `library_dir` (see `cb_settings::recommended`).
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            library_dir: PathBuf::new(),
            models: ModelSettings::default(),
            network: NetworkSettings::default(),
            enrichment: EnrichSettings::default(),
            editor: EditorSettings::default(),
            dialogue: DialogueSettings::default(),
            capture: CaptureSettings::default(),
            ui: UiSettings::default(),
            first_run_done: false,
            consent_version: 0,
        }
    }
}

/// The open workspace (`session.json`, `{"v": 1, ...}` on disk; the version wrapper is cb-settings' concern).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    pub tabs: Vec<TabState>,
    pub active: usize,
    /// Reopen closed tabs; at most 20.
    pub closed_stack: Vec<TabState>,
    pub panel_sizes: Vec<f32>,
    pub library_visible: bool,
    pub margin_visible: bool,
    pub margin_segment: String,
}

impl SessionState {
    /// Maximum length of `closed_stack`.
    pub const MAX_CLOSED: usize = 20;
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            closed_stack: Vec::new(),
            panel_sizes: Vec::new(),
            library_visible: true,
            margin_visible: true,
            margin_segment: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabState {
    /// `essay` | `entry` | `dialogue` | `settings`.
    pub kind: String,
    pub target: String,
    pub caret: usize,
    pub scroll_y: f32,
}

/// Field-level settings edit. cb-core's settings actor applies every edit, from the UI or from core itself (a
/// remembered answer, "Use the 4B for dialogue"), one at a time to the LATEST settings, so concurrent writers never
/// lose each other's changes. Pointers are RFC 6901 JSON pointers into serialized Settings ("/editor/font_size"). The
/// result must deserialize and validate, or nothing changes and the Pending fails.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsEdit {
    pub ops: Vec<SettingsOp>,
}

impl SettingsEdit {
    /// An edit that sets one field.
    #[must_use]
    pub fn set(pointer: impl Into<String>, value: serde_json::Value) -> Self {
        Self {
            ops: vec![SettingsOp::Set {
                pointer: pointer.into(),
                value,
            }],
        }
    }

    /// An edit that resets one field to its recommended value.
    #[must_use]
    pub fn reset(pointer: impl Into<String>) -> Self {
        Self {
            ops: vec![SettingsOp::Reset {
                pointer: pointer.into(),
            }],
        }
    }

    /// Appends another op.
    #[must_use]
    pub fn then(mut self, op: SettingsOp) -> Self {
        self.ops.push(op);
        self
    }
}

/// One settings operation, serialized as `{"op": "set", "pointer": .., "value": ..}` or `{"op": "reset", ..}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SettingsOp {
    Set {
        pointer: String,
        value: serde_json::Value,
    },
    /// Back to `recommended()`.
    Reset { pointer: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::round_trip;

    #[test]
    fn defaults_match_the_design() {
        let s = Settings::default();
        assert_eq!(s.version, SETTINGS_VERSION);
        let m = &s.models;
        assert_eq!(m.primary.name, "qwen3.5:9b");
        assert_eq!(m.primary.lane, Lane::Gpu);
        assert_eq!(m.primary.num_ctx, 16384);
        assert_eq!(m.primary.num_thread, Some(8));
        assert_eq!(m.primary.num_gpu, None);
        assert_eq!(m.primary.keep_alive, "15m");
        assert_eq!(m.primary.family, ModelFamily::Qwen35);
        assert_eq!(m.fast.name, "qwen3.5:4b");
        assert_eq!(m.fast.lane, Lane::Cpu);
        assert_eq!(
            (m.fast.num_ctx, m.fast.num_gpu, m.fast.num_thread),
            (8192, Some(0), Some(8))
        );
        assert_eq!(m.fast.keep_alive, "10m");
        let embed = m.embedding.as_ref().expect("embedding profile");
        assert_eq!(
            (
                embed.name.as_str(),
                embed.dims,
                embed.num_ctx,
                embed.num_thread
            ),
            ("qwen3-embedding:0.6b", 512, 2048, Some(4))
        );
        assert_eq!(embed.keep_alive, "30m");
        assert_eq!(m.deep, None);
        assert!(m.allow_spawn);
        assert_eq!(m.gpu_reservation_secs, 120);
        assert_eq!(m.allow_evict_foreign, None);
        assert_eq!(m.analyze_strategy, AnalyzeStrategy::Auto);
        assert!(!m.force_single_gpu_lane);
        assert!((m.primary_min_decode_tok_s - 25.0).abs() < f32::EPSILON);
        assert!(!m.owned_kv_cache_q8);
        let deep = ModelProfile::recommended_deep();
        assert_eq!(
            (deep.num_ctx, deep.draft_num_predict, deep.num_gpu),
            (8192, Some(0), None)
        );
        // 8 + 8 + 4 threads = the 20 physical cores.
        assert_eq!(
            m.primary.num_thread.unwrap_or(0)
                + m.fast.num_thread.unwrap_or(0)
                + embed.num_thread.unwrap_or(0),
            20
        );
        for keep_alive in [
            &m.primary.keep_alive,
            &m.fast.keep_alive,
            &embed.keep_alive,
            &deep.keep_alive,
        ] {
            assert!(!keep_alive.starts_with('-'), "keep_alive must be finite");
        }
        let n = &s.network;
        assert!(!n.offline && !n.instant_wikipedia);
        assert_eq!(n.max_requests_per_entry, 8);
        assert!((n.openalex_reserve_frac - 0.20).abs() < f64::EPSILON);
        assert_eq!(n.semantic_query_policy, SemanticQueryPolicy::GeneratedOnly);
        assert_eq!(n.sources.len(), SourceId::ALL.len());
        assert!(n.is_enabled(SourceId::OpenAlex) && n.is_enabled(SourceId::Sep));
        assert!(!n.is_enabled(SourceId::Crossref) && !n.is_enabled(SourceId::Gutenberg));
        let e = &s.enrichment;
        assert_eq!(
            (e.verify, e.annotate, e.default_style),
            (
                VerifyPolicy::Borderline,
                AnnotatePolicy::Off,
                RefineStyle::Clarify
            )
        );
        assert_eq!(e.max_llm_calls_per_entry, 6);
        assert!(e.headline_refined_when_ok && e.auto_enrich && !e.paused);
        let ed = &s.editor;
        assert_eq!((ed.font_family.as_str(), ed.measure_chars), ("Georgia", 72));
        assert!((ed.font_size - 17.0).abs() < f32::EPSILON);
        assert_eq!((ed.autosave_idle_ms, ed.autosave_max_ms), (1500, 10_000));
        assert!((s.dialogue.presence_penalty - 1.0).abs() < f32::EPSILON);
        assert_eq!(s.capture.global_hotkey.as_deref(), Some("win-shift-j"));
    }

    #[test]
    fn settings_round_trip_and_snake_case_keys() {
        let mut s = Settings {
            library_dir: PathBuf::from(r"C:\Users\me\Documents\Common Book"),
            ..Settings::default()
        };
        s.models.deep = Some(ModelProfile::recommended_deep());
        s.models.allow_evict_foreign = Some(false);
        let json = round_trip(&s);
        assert_eq!(json["models"]["primary"]["lane"], "gpu");
        assert_eq!(json["models"]["primary"]["family"], "qwen35");
        assert_eq!(json["network"]["sources"]["open_alex"]["enabled"], true);
        assert_eq!(json["network"]["sources"]["europe_pmc"]["enabled"], false);
        assert_eq!(json["editor"]["font_size"], 17.0);
        assert_eq!(json["ui"]["theme"], "paper");
    }

    #[test]
    fn partial_and_unknown_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(
            r#"{"version": 1, "editor": {"font_size": 19.5}, "models": {"allow_spawn": false},
                "network": {"sources": {"sep": {"enabled": false}}}, "some_future_field": {"x": 1}}"#,
        )
        .expect("parse");
        assert!((s.editor.font_size - 19.5).abs() < f32::EPSILON);
        assert_eq!(s.editor.font_family, "Georgia");
        assert!(!s.models.allow_spawn);
        assert_eq!(s.models.primary, ModelProfile::recommended_primary());
        // A partial sources map keeps defaults for the sources it does not mention.
        assert!(!s.network.is_enabled(SourceId::Sep));
        assert!(s.network.is_enabled(SourceId::Wikipedia));
        assert!(!s.network.is_enabled(SourceId::Arxiv));
        let empty: Settings = serde_json::from_str("{}").expect("parse");
        assert_eq!(empty, Settings::default());
    }

    #[test]
    fn secrets_patch_apply_status_and_redaction() {
        let mut secrets = Secrets::default();
        assert_eq!(secrets.status(), SecretsStatus::default());
        secrets.apply(SecretsPatch {
            openalex: Some(Some("  oa-key ".into())),
            core: Some(Some("core-key".into())),
            ..SecretsPatch::default()
        });
        assert_eq!(secrets.openalex_key.as_deref(), Some("oa-key"));
        assert_eq!(
            secrets.status(),
            SecretsStatus {
                openalex: true,
                semantic_scholar: false,
                core: true
            }
        );
        // None leaves a key alone; Some(None) and a blank value clear it.
        secrets.apply(SecretsPatch {
            openalex: None,
            semantic_scholar: Some(Some("   ".into())),
            core: Some(None),
        });
        assert_eq!(
            secrets.status(),
            SecretsStatus {
                openalex: true,
                semantic_scholar: false,
                core: false
            }
        );
        let debug = format!("{secrets:?}");
        assert!(
            !debug.contains("oa-key"),
            "Debug must not print key values: {debug}"
        );
        assert!(debug.contains("<set>"));
        let patch = SecretsPatch {
            openalex: Some(Some("secret-value".into())),
            semantic_scholar: Some(None),
            core: None,
        };
        let debug = format!("{patch:?}");
        assert!(
            !debug.contains("secret-value")
                && debug.contains("<clear>")
                && debug.contains("<unchanged>")
        );
    }

    #[test]
    fn secrets_patch_json_distinguishes_absent_null_and_value() {
        let p: SecretsPatch =
            serde_json::from_str(r#"{"openalex": "k", "core": null}"#).expect("parse");
        assert_eq!(p.openalex, Some(Some("k".into())));
        assert_eq!(p.core, Some(None));
        assert_eq!(p.semantic_scholar, None);
        let json = round_trip(&p);
        assert!(json.get("semantic_scholar").is_none());
        round_trip(&Secrets {
            openalex_key: Some("x".into()),
            ..Secrets::default()
        });
    }

    #[test]
    fn settings_edit_shape() {
        let edit = SettingsEdit::set("/editor/font_size", serde_json::json!(18.0)).then(
            SettingsOp::Reset {
                pointer: "/ui/theme".into(),
            },
        );
        let json = round_trip(&edit);
        assert_eq!(
            json,
            serde_json::json!({"ops": [
                {"op": "set", "pointer": "/editor/font_size", "value": 18.0},
                {"op": "reset", "pointer": "/ui/theme"}
            ]})
        );
        assert_eq!(SettingsEdit::reset("/models").ops.len(), 1);
    }

    #[test]
    fn session_state_round_trip() {
        let s = SessionState {
            tabs: vec![TabState {
                kind: "essay".into(),
                target: r"C:\lib\a.md".into(),
                caret: 12,
                scroll_y: 300.5,
            }],
            active: 0,
            closed_stack: vec![],
            panel_sizes: vec![240.0, 720.0, 320.0],
            library_visible: true,
            margin_visible: false,
            margin_segment: "book".into(),
        };
        round_trip(&s);
        round_trip(&SessionState::default());
        let partial: SessionState = serde_json::from_str(r#"{"active": 2}"#).expect("parse");
        assert_eq!(partial.active, 2);
        assert!(partial.library_visible);
    }
}
