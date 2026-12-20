//! Enrichment stages, host and lane status, model calibration facts, notices and questions.

use std::ops::BitOr;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ids::{JobId, QuestionId, Timestamp};
use crate::llm::{Lane, ModelRole, TaskKind};
use crate::resource::SourceId;

/// One stage of the per-entry enrichment DAG (§8.1). The discriminant is the bit index in `StageSet`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u16)]
pub enum Stage {
    Capture = 0,
    Embed = 1,
    Link = 2,
    Analyze = 3,
    Refine = 4,
    Verify = 5,
    Provenance = 6,
    Retrieve = 7,
    Rank = 8,
    Annotate = 9,
}

impl Stage {
    /// Every stage, in DAG (= bit) order.
    pub const ALL: [Stage; 10] = [
        Stage::Capture,
        Stage::Embed,
        Stage::Link,
        Stage::Analyze,
        Stage::Refine,
        Stage::Verify,
        Stage::Provenance,
        Stage::Retrieve,
        Stage::Rank,
        Stage::Annotate,
    ];
}

/// Bit set over Stage: bit i = 1 << (Stage as u16). Lives here (not in cb-enrich) because `CoreApi::enrich` takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StageSet(pub u16);

impl StageSet {
    /// Every stage.
    pub const ALL: Self = Self(0x03FF);
    /// Analyze only (re-analyze after kind/tag edits).
    pub const ANALYZE: Self = Self(1 << 3);
    /// Refine + Verify.
    pub const REFINE: Self = Self((1 << 4) | (1 << 5));
    /// Provenance, Retrieve, Rank, Annotate.
    pub const SOURCES: Self = Self((1 << 6) | (1 << 7) | (1 << 8) | (1 << 9));

    /// The set containing only `s`.
    #[must_use]
    pub const fn of(s: Stage) -> Self {
        Self(1 << (s as u16))
    }

    #[must_use]
    pub const fn union(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }

    #[must_use]
    pub fn contains(self, s: Stage) -> bool {
        self.0 & Self::of(s).0 != 0
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.0 & Self::ALL.0 == 0
    }

    /// The stages in the set, in DAG order. Bits above `Annotate` are ignored.
    pub fn iter(self) -> impl Iterator<Item = Stage> {
        Stage::ALL.into_iter().filter(move |s| self.contains(*s))
    }
}

impl BitOr for StageSet {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

impl From<Stage> for StageSet {
    fn from(s: Stage) -> Self {
        Self::of(s)
    }
}

impl FromIterator<Stage> for StageSet {
    fn from_iter<I: IntoIterator<Item = Stage>>(iter: I) -> Self {
        iter.into_iter()
            .fold(Self::default(), |set, s| set.union(Self::of(s)))
    }
}

/// Why a stage is waiting.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    ModelUnavailable,
    Offline,
    Queued {
        position: u32,
    },
    Paused,
    /// The lifecycle gate (§7.4) will not displace another client's model for background work; re-checked every 30 s.
    ForeignModel {
        model: String,
    },
    /// The PC is not plugged in (`enrichment.pause_when_busy`).
    OnBattery,
    /// Another program fills the screen (`enrichment.pause_when_busy`).
    FullScreen,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageState {
    Pending,
    Waiting(WaitReason),
    Running {
        progress: Option<f32>,
        eta_s: Option<u32>,
    },
    Done,
    Skipped(String),
    Degraded(String),
    Failed {
        error: String,
        retryable: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StageView {
    pub stage: Stage,
    pub state: StageState,
    pub updated_at: Timestamp,
}

/// State of the Ollama host as the supervisor sees it (§7.1).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostState {
    Probing,
    External {
        version: String,
    },
    Starting {
        message: String,
    },
    Owned {
        version: String,
        pid: u32,
    },
    NotInstalled,
    Unreachable {
        error: String,
    },
    /// Entered by `HostHandle::begin_shutdown()` BEFORE the KillSwitch fires; terminal for this process. While
    /// Stopping, a child exit is never treated as reapServers or a crash: no re-probe, no takeover, no respawn.
    Stopping,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoadedInfo {
    pub size: u64,
    pub size_vram: u64,
    /// size_vram / size.
    pub vram_ratio: f32,
    pub context_length: u32,
    pub ours: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelStatus {
    pub name: String,
    pub role: Option<ModelRole>,
    pub installed: bool,
    pub size: Option<u64>,
    pub capabilities: Vec<String>,
    pub loaded: Option<LoadedInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaneStatus {
    pub lane: Lane,
    pub model: Option<String>,
    pub running: Option<TaskKind>,
    pub queued: u32,
    pub tokens_per_s: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceHealth {
    pub source: SourceId,
    pub enabled: bool,
    pub circuit_open: bool,
    pub budget_left_usd: Option<f64>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SystemStatus {
    pub host: HostState,
    pub lanes: Vec<LaneStatus>,
    pub network_enabled: bool,
    pub sources: Vec<SourceHealth>,
    pub dialogue_active: bool,
    /// Ollama runs, but none of its models can do the work here: the one to install.
    #[serde(default)]
    pub missing_model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PullProgressView {
    pub status: String,
    pub completed: u64,
    pub total: u64,
    pub bytes_per_s: f64,
    pub eta_s: Option<u64>,
    pub done: bool,
    pub error: Option<String>,
}

/// One calibration point. qwen3.5:9b never sits fully on this GPU (about 5.6 GB VRAM cap; 87.7% at 8192, 83.7% at
/// 16384), so residency is recorded as a ratio and used as a baseline, never as a pass/fail test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CtxMeasurement {
    pub num_ctx: u32,
    pub size: u64,
    pub size_vram: u64,
    pub vram_ratio: f32,
    pub decode_tok_s: f32,
    pub prefill_tok_s: f32,
    pub load_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalibrationResult {
    pub model: String,
    /// `owned` | `external`.
    pub host_mode: String,
    /// `f16` | `q8_0`.
    pub kv_cache: String,
    pub measurements: Vec<CtxMeasurement>,
    pub chosen_num_ctx: u32,
    /// Baseline at chosen_num_ctx; spill = live ratio < baseline - 0.05.
    pub vram_ratio: f32,
    pub tokens_per_s: f32,
    pub prefill_tok_s: f32,
    pub load_ms: u32,
    /// Co-residency probe, §7.3.
    pub decode_with_cpu_lanes_busy: Option<f32>,
    pub co_resident: Option<bool>,
    pub measured_at: Timestamp,
}

/// Result of the co-residency probe (§7.3); stored in app_meta and shown in the UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoResidencyReport {
    pub primary_ratio_before: f32,
    pub primary_ratio_after: f32,
    pub fast_loaded: bool,
    pub embed_loaded: bool,
    pub primary_decode_alone: f32,
    /// 9B decode while the 4B and the embedder run.
    pub primary_decode_cpu_busy: f32,
    /// Ratio dropped <= 0.05.
    pub ok: bool,
    /// Decode slowed by > 15% -> R2b.
    pub pause_cpu_lane_during_dialogue: bool,
    pub measured_at: Timestamp,
}

/// Machine-local facts, stored in the local DB's app_meta (keys `machine.calibration`, `machine.co_residency`), never
/// in the roaming settings.json, and written only by cb-core. cb-core derives the effective Primary num_ctx and the
/// LanePolicy from Settings + MachineFacts (§4.7 `effective_profiles`). A calibration is ignored when its model,
/// host_mode or kv_cache no longer matches.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MachineFacts {
    pub calibration: Option<CalibrationResult>,
    pub co_residency: Option<CoResidencyReport>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UserNotice {
    pub level: NoticeLevel,
    pub title: String,
    pub body: String,
    pub action: Option<NoticeAction>,
}

impl UserNotice {
    /// A notice without an action.
    #[must_use]
    pub fn new(level: NoticeLevel, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            level,
            title: title.into(),
            body: body.into(),
            action: None,
        }
    }

    /// The same notice with `action` attached.
    #[must_use]
    pub fn with_action(mut self, action: NoticeAction) -> Self {
        self.action = Some(action);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// `Retry(JobId)` is resolved by `CoreApi::retry`, which re-runs the operation core remembered under that id (last 32
/// kept). `StartOllama` = `CoreApi::retry_ollama()`: re-probe, and if nothing answers and allow_spawn is on, spawn OUR
/// OWN `ollama.exe serve` (Owned, killed at quit). It never launches the Ollama tray app or any other program.
/// `RevealPath` opens Explorer at a file or folder, e.g. the logs folder after a crash.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeAction {
    Retry(JobId),
    OpenSettings(String),
    OpenUrl(String),
    StartOllama,
    Recalibrate,
    UseFourBForDialogue,
    RevealPath(PathBuf),
}

/// A question core needs answered before it can continue (e.g. the lifecycle gate asking before it displaces another
/// app's model; "Remember" writes allow_evict_foreign). Answered with `CoreApi::answer_question`; the waiting job shows
/// Waiting("Waiting for your answer") meanwhile.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UserQuestion {
    pub id: QuestionId,
    pub title: String,
    pub body: String,
    /// (choice id, label).
    pub choices: Vec<(String, String)>,
    pub default_choice: String,
    pub offer_remember: bool,
}

/// What a quit did.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShutdownReport {
    /// `owned` | `external` | `none`.
    pub mode: String,
    pub unloaded: Vec<String>,
    pub killed: bool,
    pub elapsed_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{round_trip, ts};

    #[test]
    fn stage_set_bit_values() {
        assert_eq!(StageSet::ALL.0, 0x03FF);
        assert_eq!(StageSet::ANALYZE.0, 0b0000_0000_1000);
        assert_eq!(StageSet::REFINE.0, 0b0000_0011_0000);
        assert_eq!(StageSet::SOURCES.0, 0b0011_1100_0000);
        for (i, s) in Stage::ALL.into_iter().enumerate() {
            assert_eq!(s as u16, u16::try_from(i).expect("small index"));
            assert_eq!(StageSet::of(s).0, 1 << i);
            assert!(StageSet::ALL.contains(s));
        }
        assert_eq!(StageSet::ANALYZE, StageSet::of(Stage::Analyze));
        assert_eq!(
            StageSet::REFINE,
            StageSet::of(Stage::Refine).union(StageSet::of(Stage::Verify))
        );
        assert_eq!(
            StageSet::SOURCES,
            StageSet::of(Stage::Provenance)
                | Stage::Retrieve.into()
                | Stage::Rank.into()
                | Stage::Annotate.into()
        );
        let everything = StageSet::of(Stage::Capture)
            | StageSet::of(Stage::Embed)
            | StageSet::of(Stage::Link)
            | StageSet::ANALYZE
            | StageSet::REFINE
            | StageSet::SOURCES;
        assert_eq!(everything, StageSet::ALL);
    }

    #[test]
    fn stage_set_contains_and_iter() {
        let set = StageSet::REFINE.union(StageSet::ANALYZE);
        assert!(set.contains(Stage::Analyze));
        assert!(set.contains(Stage::Verify));
        assert!(!set.contains(Stage::Rank));
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            [Stage::Analyze, Stage::Refine, Stage::Verify]
        );
        assert_eq!(StageSet::ALL.iter().collect::<Vec<_>>(), Stage::ALL);
        assert!(StageSet::default().is_empty());
        assert_eq!(StageSet::default().iter().count(), 0);
        // Unknown high bits are ignored.
        assert!(StageSet(0x8000).is_empty());
        assert_eq!(
            StageSet(0x8000 | 1).iter().collect::<Vec<_>>(),
            [Stage::Capture]
        );
        let collected: StageSet = [Stage::Rank, Stage::Capture].into_iter().collect();
        assert_eq!(collected.0, 0b1_0000_0001);
    }

    #[test]
    fn stage_set_serializes_as_number() {
        assert_eq!(round_trip(&StageSet::SOURCES), serde_json::json!(0x03C0));
        assert_eq!(
            round_trip(&Stage::Provenance),
            serde_json::json!("provenance")
        );
    }

    #[test]
    fn stage_states_round_trip() {
        let states = [
            StageState::Pending,
            StageState::Waiting(WaitReason::ModelUnavailable),
            StageState::Waiting(WaitReason::Offline),
            StageState::Waiting(WaitReason::Queued { position: 3 }),
            StageState::Waiting(WaitReason::Paused),
            StageState::Waiting(WaitReason::OnBattery),
            StageState::Waiting(WaitReason::FullScreen),
            StageState::Waiting(WaitReason::ForeignModel {
                model: "qwen3.5:4b".into(),
            }),
            StageState::Running {
                progress: Some(0.5),
                eta_s: Some(4),
            },
            StageState::Done,
            StageState::Skipped("private".into()),
            StageState::Degraded("call cap".into()),
            StageState::Failed {
                error: "timeout".into(),
                retryable: true,
            },
        ];
        for state in states {
            round_trip(&StageView {
                stage: Stage::Analyze,
                state,
                updated_at: ts("2026-12-15T10:00:00Z"),
            });
        }
        assert_eq!(round_trip(&StageState::Done), serde_json::json!("done"));
    }

    #[test]
    fn host_states_round_trip() {
        for h in [
            HostState::Probing,
            HostState::External {
                version: "0.40.14".into(),
            },
            HostState::Starting {
                message: "Starting Ollama".into(),
            },
            HostState::Owned {
                version: "0.40.14".into(),
                pid: 4242,
            },
            HostState::NotInstalled,
            HostState::Unreachable {
                error: "refused".into(),
            },
            HostState::Stopping,
        ] {
            round_trip(&h);
        }
        assert_eq!(
            round_trip(&HostState::NotInstalled),
            serde_json::json!("not_installed")
        );
    }

    #[test]
    fn system_and_calibration_round_trip() {
        round_trip(&SystemStatus {
            host: HostState::Owned {
                version: "0.40.14".into(),
                pid: 1,
            },
            lanes: vec![LaneStatus {
                lane: Lane::Gpu,
                model: Some("qwen3.5:9b".into()),
                running: Some(TaskKind::DialogueTurn),
                queued: 2,
                tokens_per_s: Some(33.5),
            }],
            network_enabled: true,
            sources: vec![SourceHealth {
                source: SourceId::OpenAlex,
                enabled: true,
                circuit_open: false,
                budget_left_usd: Some(0.08),
                last_error: None,
            }],
            dialogue_active: true,
            missing_model: Some("qwen3.5:4b".into()),
        });
        let calibration = CalibrationResult {
            model: "qwen3.5:9b".into(),
            host_mode: "owned".into(),
            kv_cache: "f16".into(),
            measurements: vec![CtxMeasurement {
                num_ctx: 16384,
                size: 6_690_000_000,
                size_vram: 5_600_000_000,
                vram_ratio: 0.837,
                decode_tok_s: 33.5,
                prefill_tok_s: 2321.0,
                load_ms: 9800,
            }],
            chosen_num_ctx: 16384,
            vram_ratio: 0.837,
            tokens_per_s: 33.5,
            prefill_tok_s: 2321.0,
            load_ms: 9800,
            decode_with_cpu_lanes_busy: Some(31.0),
            co_resident: Some(true),
            measured_at: ts("2026-12-15T10:00:00Z"),
        };
        let facts = MachineFacts {
            calibration: Some(calibration),
            co_residency: Some(CoResidencyReport {
                primary_ratio_before: 0.837,
                primary_ratio_after: 0.83,
                fast_loaded: true,
                embed_loaded: true,
                primary_decode_alone: 33.5,
                primary_decode_cpu_busy: 31.0,
                ok: true,
                pause_cpu_lane_during_dialogue: false,
                measured_at: ts("2026-12-15T10:01:00Z"),
            }),
        };
        round_trip(&facts);
        round_trip(&MachineFacts::default());
        round_trip(&PullProgressView {
            status: "pulling".into(),
            completed: 10,
            total: 100,
            bytes_per_s: 1.5e6,
            eta_s: Some(60),
            done: false,
            error: None,
        });
        round_trip(&ShutdownReport {
            mode: "external".into(),
            unloaded: vec!["qwen3.5:9b".into()],
            killed: false,
            elapsed_ms: 120,
        });
    }

    #[test]
    fn notices_and_questions_round_trip() {
        for action in [
            NoticeAction::Retry(JobId::new()),
            NoticeAction::OpenSettings("models".into()),
            NoticeAction::OpenUrl("https://ollama.com/download".into()),
            NoticeAction::StartOllama,
            NoticeAction::Recalibrate,
            NoticeAction::UseFourBForDialogue,
            NoticeAction::RevealPath(PathBuf::from(r"C:\logs")),
        ] {
            round_trip(&UserNotice::new(NoticeLevel::Warning, "t", "b").with_action(action));
        }
        assert_eq!(
            round_trip(&NoticeAction::UseFourBForDialogue),
            serde_json::json!("use_four_b_for_dialogue")
        );
        round_trip(&UserQuestion {
            id: QuestionId::new(),
            title: "Another app has qwen3.5:9b loaded".into(),
            body: "Unload it and load Common's copy?".into(),
            choices: vec![
                ("unload".into(), "Unload".into()),
                ("keep".into(), "Keep".into()),
            ],
            default_choice: "keep".into(),
            offer_remember: true,
        });
    }
}
