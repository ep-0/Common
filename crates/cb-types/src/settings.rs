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

use crate::depth::Depth;
use crate::docs::CiteStyle;
use crate::entry::RefineStyle;
use crate::ids::DocId;
use crate::llm::Lane;
use crate::resource::SourceId;
use crate::unsent::Unsent;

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnrichSettings {
    pub auto_enrich: bool,
    /// Clarify.
    pub default_style: RefineStyle,
    /// True.
    pub headline_refined_when_ok: bool,
    pub paused: bool,
    /// True: notes wait while the PC runs on battery or another program fills the screen.
    pub pause_when_busy: bool,
}

impl Default for EnrichSettings {
    fn default() -> Self {
        Self {
            auto_enrich: true,
            default_style: RefineStyle::Clarify,
            headline_refined_when_ok: true,
            paused: false,
            pause_when_busy: true,
        }
    }
}

/// The look of the app. Earlier versions wrote `paper` (then the default), `ink`, `sepia` or `contrast`, but never
/// offered or showed any of them: the app was always dark, so those files read as `Dark`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    #[serde(
        alias = "paper",
        alias = "ink",
        alias = "sepia",
        alias = "contrast"
    )]
    Dark,
    Light,
    /// Light or dark, whichever Windows uses.
    System,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Source Serif 4, which comes with the app.
    pub font_family: String,
    /// 17.
    pub font_size: f32,
    /// How wide the lines of an essay are: 75 characters.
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
    /// Curly quotation marks, dashes and the ellipsis while typing.
    pub smart_punctuation: bool,
    /// In focus mode the line one writes stays in the middle of the screen.
    pub typewriter: bool,
    /// Keeps the paragraph being written in full contrast and dims the rest.
    pub dim_other_paragraphs: bool,
}

/// Earlier versions wrote Georgia, 17 and 72 here without doing anything with them, so nobody chose them, nor what
/// typing does to quotation marks. Someone who chooses Georgia now has another width next to it.
fn editor_or_default<'de, D: serde::Deserializer<'de>>(d: D) -> Result<EditorSettings, D::Error> {
    let mut editor = EditorSettings::deserialize(d)?;
    if editor.font_family == "Georgia" && (editor.font_size - 17.0).abs() < f32::EPSILON && editor.measure_chars == 72 {
        let now = EditorSettings::default();
        editor.font_family = now.font_family;
        editor.font_size = now.font_size;
        editor.measure_chars = now.measure_chars;
        editor.smart_punctuation = now.smart_punctuation;
    }
    Ok(editor)
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            font_family: "Source Serif 4".into(),
            font_size: 17.0,
            measure_chars: 75,
            autosave: true,
            autosave_idle_ms: 1500,
            autosave_max_ms: 10_000,
            spellcheck: true,
            language: "en_US".into(),
            cite_style: CiteStyle::Chicago,
            smart_punctuation: true,
            typewriter: false,
            dim_other_paragraphs: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, from = "DialogueSettingsFile")]
pub struct DialogueSettings {
    /// 1.0.
    pub presence_penalty: f32,
    /// How long the AI may take for an answer.
    pub depth: Depth,
}

/// The same as it may stand in a file: earlier versions had a switch, "Better answers", in place of `depth`.
#[derive(Deserialize)]
#[serde(default)]
struct DialogueSettingsFile {
    presence_penalty: f32,
    depth: Option<Depth>,
    better_answers: bool,
}

impl Default for DialogueSettingsFile {
    fn default() -> Self {
        let d = DialogueSettings::default();
        Self {
            presence_penalty: d.presence_penalty,
            depth: None,
            better_answers: false,
        }
    }
}

impl From<DialogueSettingsFile> for DialogueSettings {
    fn from(f: DialogueSettingsFile) -> Self {
        // What that switch did is what "Think twice" does.
        let before = if f.better_answers { Depth::ThinkTwice } else { Depth::default() };
        Self {
            presence_penalty: f.presence_penalty,
            depth: f.depth.unwrap_or(before),
        }
    }
}

impl Default for DialogueSettings {
    fn default() -> Self {
        Self {
            presence_penalty: 1.0,
            depth: Depth::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    /// The shortcut that opens the capture box over any program ([`crate::Shortcut`]); `None` turns it off.
    #[serde(deserialize_with = "hotkey_or_default")]
    pub global_hotkey: Option<String>,
    /// The keyboard goes back to the program it was in when the box closes.
    pub restore_focus: bool,
    /// Text that is selected in the other program comes into the box, with where it is from.
    pub bring_selection: bool,
}

/// What earlier versions wrote here without doing anything with it, so nobody chose it. Someone who chooses that
/// shortcut now gets it written as `shift-win-j`.
const UNUSED_HOTKEY: &str = "win-shift-j";

fn hotkey_or_default<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Option::<String>::deserialize(d)? {
        Some(key) if key == UNUSED_HOTKEY => CaptureSettings::default().global_hotkey,
        other => other,
    })
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            global_hotkey: Some("ctrl-alt-j".into()),
            restore_focus: true,
            bring_selection: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub theme: ThemeChoice,
    /// Text size: 1 is normal. The screens and the text of an essay grow together.
    pub ui_scale: f32,
    pub reduce_motion: bool,
    pub caret_blink: bool,
    /// The welcome page shows one earlier note.
    pub earlier_note: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::Dark,
            ui_scale: 1.0,
            reduce_motion: false,
            caret_blink: true,
            earlier_note: true,
        }
    }
}

/// Settings for the video lecture player and automatic pause/resume while taking notes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSettings {
    /// Automatically pause a visible video when typing notes in another pane.
    pub pause_on_typing: bool,
    /// Automatically resume playback once typing stops (never resumes a video paused by hand).
    pub auto_resume: bool,
    /// Quiet time after the last keystroke before playback resumes, in milliseconds.
    pub resume_delay_ms: u32,
    /// Seconds to step back when playback resumes automatically, so the start of the sentence is not missed.
    pub rewind_on_resume_secs: u32,
    /// How many typed characters in a burst trigger an automatic pause (1 pauses on the first keystroke).
    pub pause_after_chars: u32,
    /// Also pause a visible video when opening Quick Capture (Ctrl+J).
    pub pause_on_capture: bool,
    /// Seconds to jump back or forward with the skip controls and shortcuts.
    pub skip_secs: u32,
    /// Playback speed used when a video is opened.
    pub default_speed: f32,
    /// What is written while a video is watched gets a link to that place in it.
    pub time_links: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            pause_on_typing: true,
            auto_resume: true,
            resume_delay_ms: 2_500,
            rewind_on_resume_secs: 2,
            pause_after_chars: 1,
            pause_on_capture: true,
            skip_secs: 5,
            default_speed: 1.0,
            time_links: true,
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
    #[serde(deserialize_with = "editor_or_default")]
    pub editor: EditorSettings,
    pub dialogue: DialogueSettings,
    pub capture: CaptureSettings,
    pub ui: UiSettings,
    pub video: VideoSettings,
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
            video: VideoSettings::default(),
        }
    }
}

/// The open workspace (`session.json`, `{"v": 1, ...}` on disk; the version wrapper is cb-settings' concern).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    /// Those of the left side first.
    pub tabs: Vec<TabState>,
    /// The page in use.
    pub active: usize,
    /// The page in front on the other side, while both sides have tabs.
    pub beside: Option<usize>,
    /// How much of the width the left side has, between 0 and 1.
    pub left_share: f32,
    /// Reopen closed tabs; at most 20.
    pub closed_stack: Vec<TabState>,
    pub panel_sizes: Vec<f32>,
    /// The sidebar is shown, and what is unfolded in it.
    pub library_visible: bool,
    pub essays_open: bool,
    /// The folders that are unfolded, below the essays folder.
    pub folders_open: Vec<PathBuf>,
    pub dialogues_open: bool,
    /// What was typed in dialogues, open or not, and neither sent nor kept.
    pub unsent: Vec<Unsent>,
    /// Quiet word targets set per essay, by document id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub doc_targets: BTreeMap<DocId, u32>,
}

impl SessionState {
    /// Maximum length of `closed_stack`.
    pub const MAX_CLOSED: usize = 20;

    /// Takes the tabs away that `keep` does not want. Where a page in front is gone, the nearest before it on its side
    /// is in front. The sides are in order after it, whatever they were before: the left tabs first, at least one tab
    /// on the left, and pages in front that there are.
    pub fn keep_tabs(&mut self, mut keep: impl FnMut(&mut TabState) -> bool) {
        let tabs = std::mem::take(&mut self.tabs);
        let in_use = self.active.min(tabs.len().saturating_sub(1));
        let right = tabs.get(in_use).is_some_and(|t| t.right);
        // Without one to go by, the nearest to the first.
        let other = self.beside.filter(|ix| tabs.get(*ix).is_some_and(|t| t.right != right)).unwrap_or(0);
        let mut kept: Vec<(usize, TabState)> =
            tabs.into_iter().enumerate().filter_map(|(ix, mut t)| keep(&mut t).then_some((ix, t))).collect();
        kept.sort_by_key(|(_, t)| t.right);
        let front = |right: bool, was: usize| {
            let side = kept.iter().enumerate().filter(|(_, (_, t))| t.right == right);
            let mut side = side.map(|(now, (ix, _))| (now, *ix));
            let first = side.clone().next().map(|(now, _)| now);
            side.rfind(|(_, ix)| *ix <= was).map(|(now, _)| now).or(first)
        };
        let (in_use, other) = (front(right, in_use), front(!right, other));
        self.active = in_use.or(other).unwrap_or(0);
        self.beside = in_use.and(other);
        self.tabs = kept.into_iter().map(|(_, t)| t).collect();
        if self.beside.is_none() {
            for t in &mut self.tabs {
                t.right = false;
            }
        }
        if !(self.left_share > 0. && self.left_share < 1.) {
            self.left_share = Self::default().left_share;
        }
    }
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            beside: None,
            left_share: 0.5,
            closed_stack: Vec::new(),
            panel_sizes: Vec::new(),
            library_visible: true,
            essays_open: true,
            folders_open: Vec::new(),
            dialogues_open: false,
            unsent: Vec::new(),
            doc_targets: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TabState {
    /// `essay` | `book` | `dialogue` | `settings` | `lessons`.
    pub kind: String,
    /// The id of the essay, the dialogue or the lessons, empty for the others and for a dialogue that has not begun.
    pub target: String,
    /// Where the caret is, in bytes of the text as it is shown.
    pub caret: usize,
    /// How many paragraphs are scrolled away above the view, with the part of the next one that is. In lessons how far
    /// down the chapter is scrolled, in pixels.
    pub scroll_y: f32,
    /// On the right side, with other tabs to the left of it. One bad value here would cost all the tabs.
    #[serde(default, deserialize_with = "crate::serde_util::bool_or_false")]
    pub right: bool,
}

impl TabState {
    pub const ESSAY: &'static str = "essay";
    pub const BOOK: &'static str = "book";
    pub const DIALOGUE: &'static str = "dialogue";
    pub const SETTINGS: &'static str = "settings";
    /// The lessons for a book, or with an empty target the list of books.
    pub const LESSONS: &'static str = "lessons";
    /// A book (a PDF file) that is read beside an essay.
    pub const READING: &'static str = "reading";
    /// A video file watched beside notes (`target` is the file path, `scroll_y` is the position in seconds).
    pub const VIDEO: &'static str = "video";
    /// A YouTube video watched beside notes (`target` is its id and, after a space, its title; `scroll_y` as for a file).
    pub const YOUTUBE: &'static str = "youtube";
    /// Something to read on the web (`target` is its address and, after a space, its title).
    pub const WEB: &'static str = "web";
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

    /// An edit that turns sites for further reading on or off.
    #[must_use]
    pub fn sources(ids: &[SourceId], enabled: bool) -> Self {
        let name = |id: &SourceId| serde_json::to_value(id).ok()?.as_str().map(str::to_owned);
        let op = |name| SettingsOp::Set { pointer: format!("/network/sources/{name}/enabled"), value: enabled.into() };
        Self { ops: ids.iter().filter_map(name).map(op).collect() }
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
        assert!(!n.offline);
        assert_eq!(n.max_requests_per_entry, 8);
        assert!((n.openalex_reserve_frac - 0.20).abs() < f64::EPSILON);
        assert_eq!(n.semantic_query_policy, SemanticQueryPolicy::GeneratedOnly);
        assert_eq!(n.sources.len(), SourceId::ALL.len());
        assert!(n.is_enabled(SourceId::OpenAlex) && n.is_enabled(SourceId::Sep));
        assert!(!n.is_enabled(SourceId::Crossref) && !n.is_enabled(SourceId::Gutenberg));
        let e = &s.enrichment;
        assert_eq!(e.default_style, RefineStyle::Clarify);
        assert!(e.headline_refined_when_ok && e.auto_enrich && !e.paused);
        let ed = &s.editor;
        assert_eq!((ed.font_family.as_str(), ed.measure_chars), ("Source Serif 4", 75));
        assert!(ed.smart_punctuation);
        assert!(!ed.dim_other_paragraphs);
        assert!((ed.font_size - 17.0).abs() < f32::EPSILON);
        assert_eq!((ed.autosave_idle_ms, ed.autosave_max_ms), (1500, 10_000));
        assert!((s.dialogue.presence_penalty - 1.0).abs() < f32::EPSILON);
        assert_eq!(s.capture.global_hotkey.as_deref(), Some("ctrl-alt-j"));
        let old = |key: &str| -> CaptureSettings {
            serde_json::from_value(serde_json::json!({"global_hotkey": key})).expect("capture settings")
        };
        assert_eq!(old("win-shift-j").global_hotkey.as_deref(), Some("ctrl-alt-j"));
        assert_eq!(old("shift-win-j").global_hotkey.as_deref(), Some("shift-win-j"), "chosen by hand");
    }

    #[test]
    fn how_essays_looked_in_old_files_was_nobodys_choice() {
        let read = |font: &str, size: f32, width: u32| -> EditorSettings {
            let editor = serde_json::json!({
                "font_family": font, "font_size": size, "measure_chars": width, "smart_punctuation": false, "spellcheck": false
            });
            let s: Settings = serde_json::from_value(serde_json::json!({ "editor": editor })).expect("settings");
            s.editor
        };
        assert_eq!(read("Georgia", 17.0, 72), EditorSettings { spellcheck: false, ..EditorSettings::default() });
        // Chosen in this version: Georgia, and straight quotes.
        let chosen = read("Georgia", 17.0, 75);
        assert!(chosen.font_family == "Georgia" && !chosen.smart_punctuation);
        assert_eq!(read("Georgia", 19.0, 72).font_family, "Georgia");
    }

    #[test]
    fn settings_round_trip_and_snake_case_keys() {
        let mut s = Settings {
            library_dir: PathBuf::from(r"C:\Users\me\Documents\Common"),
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
        assert_eq!(json["ui"]["theme"], "dark");
    }

    #[test]
    fn the_switch_for_better_answers_becomes_a_step() {
        let read = |dialogue: serde_json::Value| {
            let s: Settings = serde_json::from_value(serde_json::json!({ "dialogue": dialogue })).expect("settings");
            s.dialogue
        };
        assert_eq!(read(serde_json::json!({ "better_answers": true })).depth, Depth::ThinkTwice);
        assert_eq!(read(serde_json::json!({ "better_answers": false })).depth, Depth::RightAway);
        assert_eq!(read(serde_json::json!({})), DialogueSettings::default());
        // Both stand in the file after the first change in this version.
        let both = read(serde_json::json!({ "better_answers": true, "depth": "right_away", "presence_penalty": 0.5 }));
        assert_eq!((both.depth, both.presence_penalty), (Depth::RightAway, 0.5));
        assert!(serde_json::to_value(&both).expect("json").get("better_answers").is_none());
    }

    #[test]
    fn partial_and_unknown_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(
            r#"{"version": 1, "editor": {"font_size": 19.5}, "models": {"allow_spawn": false},
                "network": {"sources": {"sep": {"enabled": false}}}, "some_future_field": {"x": 1}}"#,
        )
        .expect("parse");
        assert!((s.editor.font_size - 19.5).abs() < f32::EPSILON);
        assert_eq!(s.editor.font_family, "Source Serif 4");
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
                right: false,
            }],
            active: 0,
            beside: None,
            left_share: 0.4,
            closed_stack: vec![],
            panel_sizes: vec![240.0, 720.0, 320.0],
            library_visible: true,
            essays_open: true,
            folders_open: vec![PathBuf::from("Metaphysics")],
            dialogues_open: true,
            unsent: vec![Unsent { text: "Is a hole a thing?".into(), ..Unsent::default() }],
            doc_targets: BTreeMap::from([(DocId::new(), 1500)]),
        };
        round_trip(&s);
        round_trip(&SessionState::default());
        let partial: SessionState = serde_json::from_str(r#"{"active": 2}"#).expect("parse");
        assert_eq!(partial.active, 2);
        assert!(partial.library_visible);
        assert_eq!((partial.beside, partial.left_share), (None, 0.5), "written before there were two sides");
        let tab = |right: &str| format!(r#"{{"kind": "book", "target": "", "caret": 0, "scroll_y": 0.0{right}}}"#);
        let tabs = format!("[{}, {}, {}]", tab(""), tab(r#", "right": true"#), tab(r#", "right": [1, {"a": null}]"#));
        let tabs: Vec<TabState> = serde_json::from_str(&tabs).expect("parse");
        assert_eq!(tabs.iter().map(|t| t.right).collect::<Vec<_>>(), [false, true, false]);
    }

    /// The names of the tabs of each side, the one in front of each, and which side is in use.
    fn sides(s: &SessionState) -> String {
        let name = |(ix, t): (usize, &TabState)| {
            let mark = if ix == s.active { "*" } else if Some(ix) == s.beside { "'" } else { "" };
            format!("{}{mark}", t.target)
        };
        let of = |right| {
            let tabs = s.tabs.iter().enumerate().filter(|(_, t)| t.right == right);
            tabs.map(name).collect::<Vec<_>>().join(" ")
        };
        format!("{}|{}", of(false), of(true))
    }

    fn session(left: &str, right: &str, active: usize, beside: Option<usize>) -> SessionState {
        let tab = |right| move |name: &str| TabState { target: name.into(), right, ..TabState::default() };
        let tabs = left.split_whitespace().map(tab(false)).chain(right.split_whitespace().map(tab(true))).collect();
        SessionState { tabs, active, beside, ..SessionState::default() }
    }

    #[test]
    fn tabs_that_are_gone_leave_the_sides_in_order() {
        let without = |gone: &str, mut s: SessionState| {
            s.keep_tabs(|t| !gone.contains(&t.target));
            sides(&s)
        };
        assert_eq!(without("", session("a b", "c d", 1, Some(3))), "a b*|c d'");
        assert_eq!(without("b", session("a b", "c d", 1, Some(3))), "a*|c d'", "the one before it");
        assert_eq!(without("a", session("a b", "c d", 0, Some(2))), "b*|c' d", "or the one after it");
        assert_eq!(without("cd", session("a b", "c d", 1, Some(3))), "a b*|", "one side is left");
        assert_eq!(without("ab", session("a b", "c d", 1, Some(3))), "c d*|", "and it is the left one");
        assert_eq!(without("cd", session("a b", "c d", 3, Some(0))), "a* b|");
        assert_eq!(without("abcd", session("a b", "c d", 3, Some(0))), "|");
        assert_eq!(without("b", session("a b c", "", 1, None)), "a* c|");

        // What no app writes is put right, and no tab is lost.
        assert_eq!(without("", session("a b", "", 9, Some(7))), "a b*|");
        assert_eq!(without("", session("", "a b", 1, Some(1))), "a b*|");
        assert_eq!(without("", session("a b", "c", 0, Some(1))), "a* b|c'");
        assert_eq!(without("", session("a b", "c", 0, None)), "a* b|c'");
        let mut mixed = session("a b c", "", 2, Some(0));
        mixed.tabs[0].right = true;
        mixed.left_share = f32::NAN;
        assert_eq!(without("", mixed.clone()), "b c*|a'");
        mixed.keep_tabs(|_| true);
        assert_eq!(mixed.left_share, 0.5);
    }

    #[test]
    fn video_settings_round_trip_and_default_when_absent() {
        let defaults = VideoSettings::default();
        assert!(defaults.pause_on_typing);
        assert!(defaults.auto_resume);
        assert_eq!(defaults.resume_delay_ms, 2_500);
        assert_eq!(defaults.rewind_on_resume_secs, 2);
        assert_eq!(defaults.pause_after_chars, 1);
        assert!(defaults.pause_on_capture);
        assert_eq!(defaults.skip_secs, 5);
        assert!((defaults.default_speed - 1.0).abs() < f32::EPSILON);
        assert!(defaults.time_links);
        round_trip(&defaults);

        // Older settings files without a `video` block pick up the lecture defaults.
        let loaded: Settings = serde_json::from_str("{}").expect("parse empty settings");
        assert_eq!(loaded.video, VideoSettings::default());
        // Those from before there were links to a time keep what they say.
        let loaded: Settings = serde_json::from_str(r#"{"video": {"pause_on_typing": false}}"#).expect("parse older settings");
        assert_eq!(loaded.video, VideoSettings { pause_on_typing: false, ..VideoSettings::default() });

        let custom = VideoSettings {
            pause_on_typing: true,
            auto_resume: false,
            resume_delay_ms: 4_000,
            rewind_on_resume_secs: 3,
            pause_after_chars: 3,
            pause_on_capture: false,
            skip_secs: 10,
            default_speed: 1.5,
            time_links: false,
        };
        round_trip(&custom);
    }
}
