//! System, models and questions: status, inventory, scripted pulls and catalog downloads, calibration (with the
//! numbers measured on the reference machine), `retry_ollama`, and scripted `CoreEvent::Question`s.

use std::time::Duration;

use cb_types::{
    CalibrationResult, CoResidencyReport, CoreEvent, CtxMeasurement, HostState, JobId, Lane,
    LaneStatus, ModelRole, ModelStatus, NoticeLevel, PullProgressView, QuestionId, Settings,
    SourceHealth, SourceId, SystemStatus, Timestamp, UserNotice, UserQuestion,
};

use super::state::{Fx, OpenQuestion, State, not_found, ollama_down, refused};
use crate::CoreError;

/// The choice ids every lifecycle-gate question offers (cb-llm `gate::CHOICE_ALLOW` / `CHOICE_DENY`).
const CHOICE_ALLOW: &str = "allow";
const CHOICE_DENY: &str = "deny";

/// Pull and download progress steps, and the time between them.
const PROGRESS_STEPS: u64 = 5;
const PROGRESS_STEP: Duration = Duration::from_millis(80);

/// When scripted questions are raised: the first after `QUESTION_FIRST`, then one every `QUESTION_GAP`.
pub(super) const QUESTION_FIRST: Duration = Duration::from_secs(2);
pub(super) const QUESTION_GAP: Duration = Duration::from_secs(1);

/// Version reported once FakeCore "starts" Ollama.
const OLLAMA_VERSION: &str = "0.40.14";

/// Size of the Gutenberg catalog download (bytes).
const CATALOG_BYTES: u64 = 9_400_000;

/// Download sizes of the models FakeCore knows (bytes).
fn model_size(name: &str) -> u64 {
    match name {
        "qwen3.5:9b" => 6_690_000_000,
        "qwen3.5:4b" => 3_360_000_000,
        "qwen3-embedding:0.6b" => 639_000_000,
        "qwen3.6:35b-a3b" => 22_000_000_000,
        "qwen3.8:27b" => 17_000_000_000,
        _ => 4_000_000_000,
    }
}

impl State {
    pub(super) fn system_status(&self) -> SystemStatus {
        let s = &self.settings;
        let queued = u32::try_from(self.runs.len() + self.waiting_runs.len() + self.gated.len())
            .unwrap_or(u32::MAX);
        let mut lanes = vec![
            LaneStatus {
                lane: Lane::Gpu,
                model: Some(s.models.primary.name.clone()),
                running: None,
                queued: 0,
                tokens_per_s: self.machine.calibration.as_ref().map(|c| c.tokens_per_s),
            },
            LaneStatus {
                lane: Lane::Cpu,
                model: Some(s.models.fast.name.clone()),
                running: None,
                queued,
                tokens_per_s: None,
            },
        ];
        if let Some(embed) = &s.models.embedding {
            lanes.push(LaneStatus {
                lane: Lane::Embed,
                model: Some(embed.name.clone()),
                running: None,
                queued: 0,
                tokens_per_s: None,
            });
        }
        SystemStatus {
            host: self.host.clone(),
            lanes,
            network_enabled: !s.network.offline,
            sources: SourceId::ALL
                .iter()
                .map(|src| SourceHealth {
                    source: *src,
                    enabled: s.network.is_enabled(*src),
                    circuit_open: false,
                    budget_left_usd: (*src == SourceId::OpenAlex).then_some(1.0),
                    last_error: None,
                })
                .collect(),
            dialogue_active: self.dialogue_active(),
            missing_model: self.missing_model(),
        }
    }

    /// The model to install, when there is none.
    pub(super) fn missing_model(&self) -> Option<String> {
        let m = &self.settings.models;
        let none = ![&m.primary.name, &m.fast.name].into_iter().any(|n| self.installed.contains(n));
        (self.host_up() && none).then(|| m.fast.name.clone())
    }

    pub(super) fn emit_system(&self, fx: &mut Fx) {
        fx.emit(CoreEvent::System(self.system_status()));
    }

    pub(super) fn model_inventory(&self) -> Vec<ModelStatus> {
        let m = &self.settings.models;
        let mut configured: Vec<(String, Option<ModelRole>, Vec<String>)> = vec![
            (
                m.primary.name.clone(),
                Some(ModelRole::Primary),
                completion(),
            ),
            (m.fast.name.clone(), Some(ModelRole::Fast), completion()),
        ];
        if let Some(e) = &m.embedding {
            configured.push((
                e.name.clone(),
                Some(ModelRole::Embedding),
                vec!["embedding".to_owned()],
            ));
        }
        if let Some(d) = &m.deep {
            configured.push((d.name.clone(), Some(ModelRole::Deep), completion()));
        }
        for name in &self.installed {
            if !configured.iter().any(|(n, _, _)| n == name) {
                configured.push((name.clone(), None, completion()));
            }
        }
        configured
            .into_iter()
            .map(|(name, role, capabilities)| {
                let installed = self.installed.contains(&name);
                ModelStatus {
                    size: installed.then(|| model_size(&name)),
                    name,
                    role,
                    installed,
                    capabilities,
                    loaded: None,
                }
            })
            .collect()
    }

    /// Starts a scripted pull, or sends one error item (Offline mode, Ollama down). Dropping the stream cancels it.
    pub(super) fn pull_model(
        &mut self,
        name: String,
        tx: async_channel::Sender<PullProgressView>,
        fx: &mut Fx,
    ) {
        let refusal = if name.trim().is_empty() {
            Some("No model name.".to_owned())
        } else if self.settings.network.offline {
            Some("Offline mode is on. Turn it off in Settings to download models.".to_owned())
        } else if !self.host_up() {
            Some("Ollama isn't running.".to_owned())
        } else {
            None
        };
        if let Some(error) = refusal {
            let _ = tx.try_send(progress_error(error));
            return;
        }
        let total = model_size(&name);
        schedule_pull(JobId::new(), name, total, 0, tx, fx);
    }

    fn pull_step(
        &mut self,
        job: JobId,
        name: String,
        total: u64,
        step: u64,
        tx: async_channel::Sender<PullProgressView>,
        fx: &mut Fx,
    ) {
        if tx.is_closed() {
            return;
        }
        let done = step >= PROGRESS_STEPS;
        let completed = total / PROGRESS_STEPS * step.min(PROGRESS_STEPS);
        let progress = PullProgressView {
            status: if done {
                "success".to_owned()
            } else {
                "pulling".to_owned()
            },
            completed: if done { total } else { completed },
            total,
            bytes_per_s: 120_000_000.0,
            eta_s: (!done).then(|| (total - completed) / 120_000_000),
            done,
            error: None,
        };
        if done {
            self.installed.insert(name.clone());
            self.emit_system(fx);
            self.resume_waiting(fx);
        }
        fx.emit(CoreEvent::Pull {
            job,
            model: name.clone(),
            progress: progress.clone(),
        });
        if tx.try_send(progress).is_err() || done {
            return;
        }
        schedule_pull(job, name, total, step + 1, tx, fx);
    }

    pub(super) fn download_catalog(
        &mut self,
        tx: async_channel::Sender<PullProgressView>,
        fx: &mut Fx,
    ) {
        if self.settings.network.offline {
            let _ = tx.try_send(progress_error(
                "Offline mode is on. Turn it off in Settings to download the catalog.".to_owned(),
            ));
            return;
        }
        schedule_catalog(0, tx, fx);
    }

    /// Calibrates the primary model (numbers from the reference machine) and stores `MachineFacts`.
    pub(super) fn calibrate(&mut self) -> Result<CalibrationResult, CoreError> {
        if !self.host_up() {
            return Err(ollama_down());
        }
        let result = calibration(&self.settings.models.primary.name, &self.host);
        self.machine.calibration = Some(result.clone());
        self.machine.co_residency = Some(CoResidencyReport {
            primary_ratio_before: result.vram_ratio,
            primary_ratio_after: result.vram_ratio,
            fast_loaded: true,
            embed_loaded: true,
            primary_decode_alone: result.tokens_per_s,
            primary_decode_cpu_busy: result
                .decode_with_cpu_lanes_busy
                .unwrap_or(result.tokens_per_s),
            ok: true,
            pause_cpu_lane_during_dialogue: false,
            measured_at: result.measured_at,
        });
        Ok(result)
    }

    pub(super) fn benchmark(&self, model: &str) -> Result<CalibrationResult, CoreError> {
        if !self.host_up() {
            return Err(ollama_down());
        }
        if !self.installed.contains(model) {
            return Err(refused(
                "Not measured",
                format!("{model} isn't downloaded."),
            ));
        }
        Ok(calibration(model, &self.host))
    }

    /// The banner's [Start]: Unreachable (or Probing, Stopping) -> Starting -> Owned, then waiting work resumes.
    pub(super) fn retry_ollama(&mut self, fx: &mut Fx) -> Result<(), CoreError> {
        match self.host {
            HostState::NotInstalled => Err(refused(
                "Ollama isn't installed",
                "Install Ollama from ollama.com, then try again.",
            )),
            HostState::External { .. } | HostState::Owned { .. } => {
                self.emit_system(fx);
                Ok(())
            }
            HostState::Starting { .. } => Ok(()),
            HostState::Probing | HostState::Unreachable { .. } | HostState::Stopping => {
                self.host = HostState::Starting {
                    message: "Starting Ollama…".to_owned(),
                };
                self.emit_system(fx);
                fx.later(Duration::from_millis(300), |inner| {
                    inner.with(|st, fx| {
                        if matches!(st.host, HostState::Starting { .. }) {
                            st.host = HostState::Owned {
                                version: OLLAMA_VERSION.to_owned(),
                                pid: 4242,
                            };
                            st.emit_system(fx);
                            st.resume_waiting(fx);
                        }
                    });
                });
                Ok(())
            }
        }
    }

    /// Raises a scripted question (it then waits for `answer_question`). A question offering `allow` and `deny` is
    /// the lifecycle gate's: while it is open, `refine` calls wait on it.
    pub(super) fn raise_question(&mut self, q: UserQuestion, fx: &mut Fx) {
        let gate = [CHOICE_ALLOW, CHOICE_DENY]
            .iter()
            .all(|want| q.choices.iter().any(|(key, _)| key == want));
        let seq = self.generation();
        self.questions.insert(
            q.id,
            OpenQuestion {
                question: q.clone(),
                seq,
                gate,
            },
        );
        fx.emit(CoreEvent::Question(q));
    }

    /// The foreign model the oldest open gate question is about (named in its title or body, e.g. "Another app has
    /// llama3:8b loaded", else the Fast model, which rewrites run on); `None` when no gate question is open.
    pub(super) fn open_gate_model(&self) -> Option<String> {
        let open = self
            .questions
            .values()
            .filter(|o| o.gate)
            .min_by_key(|o| o.seq)?;
        let q = &open.question;
        Some(
            model_named_in(&q.title)
                .or_else(|| model_named_in(&q.body))
                .unwrap_or_else(|| self.settings.models.fast.name.clone()),
        )
    }

    /// Resumes the waiting job: an answer to a gate question runs (`allow`) or fails (`deny`) the rewrites waiting
    /// on it. `remember` is honoured only when the question offered it, and only a gate question's answer is
    /// remembered (as `models.allow_evict_foreign`). `Err` for an unknown or already answered question, or a choice
    /// it did not offer.
    pub(super) fn answer_question(
        &mut self,
        id: QuestionId,
        choice: &str,
        remember: bool,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let open = self
            .questions
            .get(&id)
            .ok_or_else(|| not_found("question"))?;
        let Some(label) = open
            .question
            .choices
            .iter()
            .find(|(key, _)| key == choice)
            .map(|(_, l)| l.clone())
        else {
            return Err(refused(
                "Not answered",
                format!("\"{choice}\" isn't one of the choices."),
            ));
        };
        let Some(OpenQuestion { question, gate, .. }) = self.questions.remove(&id) else {
            return Err(not_found("question"));
        };
        if gate {
            let approved = choice == CHOICE_ALLOW;
            if remember && question.offer_remember {
                let mut next = Settings::clone(&self.settings);
                next.models.allow_evict_foreign = Some(approved);
                self.set_settings(next, fx);
            }
            self.release_gated(approved, fx);
        }
        fx.emit(CoreEvent::Notice(UserNotice::new(
            NoticeLevel::Info,
            "Continuing",
            format!("{}: {label}.", question.title),
        )));
        Ok(())
    }

    /// Replaces the settings and emits `SettingsChanged`; resumes waiting work when enrichment was unpaused.
    pub(super) fn set_settings(&mut self, next: Settings, fx: &mut Fx) -> std::sync::Arc<Settings> {
        let next = std::sync::Arc::new(next);
        self.settings = std::sync::Arc::clone(&next);
        fx.emit(CoreEvent::SettingsChanged(std::sync::Arc::clone(&next)));
        self.resume_waiting(fx);
        next
    }
}

/// The first word that looks like an Ollama model name (`name:tag`), without surrounding punctuation.
fn model_named_in(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, ':' | '.' | '-' | '_'))
        })
        .map(|w| w.trim_end_matches(['.', ':']))
        .find(|w| {
            w.split_once(':')
                .is_some_and(|(name, tag)| !name.is_empty() && !tag.is_empty())
        })
        .map(str::to_owned)
}

fn completion() -> Vec<String> {
    vec!["completion".to_owned(), "thinking".to_owned()]
}

fn progress_error(error: String) -> PullProgressView {
    PullProgressView {
        status: "error".to_owned(),
        completed: 0,
        total: 0,
        bytes_per_s: 0.0,
        eta_s: None,
        done: true,
        error: Some(error),
    }
}

fn schedule_pull(
    job: JobId,
    name: String,
    total: u64,
    step: u64,
    tx: async_channel::Sender<PullProgressView>,
    fx: &mut Fx,
) {
    fx.later(PROGRESS_STEP, move |inner| {
        inner.with(|st, fx| st.pull_step(job, name, total, step, tx, fx));
    });
}

fn schedule_catalog(step: u64, tx: async_channel::Sender<PullProgressView>, fx: &mut Fx) {
    fx.later(PROGRESS_STEP, move |inner| {
        if tx.is_closed() {
            return;
        }
        let done = step >= PROGRESS_STEPS;
        let completed = if done {
            CATALOG_BYTES
        } else {
            CATALOG_BYTES / PROGRESS_STEPS * step
        };
        let item = PullProgressView {
            status: if done {
                "success".to_owned()
            } else {
                "downloading".to_owned()
            },
            completed,
            total: CATALOG_BYTES,
            bytes_per_s: 4_000_000.0,
            eta_s: (!done).then(|| (CATALOG_BYTES - completed) / 4_000_000),
            done,
            error: None,
        };
        if tx.try_send(item).is_err() || done {
            return;
        }
        inner.with(|_, fx| schedule_catalog(step + 1, tx, fx));
    });
}

/// Calibration numbers measured on the reference machine (Ollama 0.40.14; qwen3.5:9b at num_ctx 16384: 6.69 GB,
/// 83.7 % on the GPU, 33.5 tok/s decode, 2321 tok/s prefill, 9.8 s load).
fn calibration(model: &str, host: &HostState) -> CalibrationResult {
    let host_mode = match host {
        HostState::Owned { .. } => "owned",
        _ => "external",
    };
    let m = |num_ctx: u32, size: u64, ratio: f32, decode: f32| CtxMeasurement {
        num_ctx,
        size,
        size_vram: (size as f64 * f64::from(ratio)) as u64,
        vram_ratio: ratio,
        decode_tok_s: decode,
        prefill_tok_s: 2321.0,
        load_ms: 9_800,
    };
    let (measurements, chosen): (Vec<CtxMeasurement>, usize) = match model {
        "qwen3.5:4b" => (vec![m(8192, 3_360_000_000, 1.0, 70.0)], 0),
        "qwen3.8:27b" => (vec![m(8192, 17_000_000_000, 0.35, 3.5)], 0),
        "qwen3.6:35b-a3b" => (vec![m(8192, 22_000_000_000, 0.3, 12.0)], 0),
        _ => (
            vec![
                m(8192, 6_150_000_000, 0.877, 39.6),
                m(12288, 6_420_000_000, 0.856, 36.9),
                m(16384, 6_690_000_000, 0.837, 33.5),
            ],
            2,
        ),
    };
    let best = measurements
        .get(chosen)
        .cloned()
        .unwrap_or_else(|| m(8192, model_size(model), 1.0, 30.0));
    CalibrationResult {
        model: model.to_owned(),
        host_mode: host_mode.to_owned(),
        kv_cache: "f16".to_owned(),
        chosen_num_ctx: best.num_ctx,
        vram_ratio: best.vram_ratio,
        tokens_per_s: best.decode_tok_s,
        prefill_tok_s: best.prefill_tok_s,
        load_ms: best.load_ms,
        decode_with_cpu_lanes_busy: Some(best.decode_tok_s * 0.93),
        co_resident: Some(true),
        measured_at: Timestamp::now(),
        measurements,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_uses_reference_numbers() {
        let c = calibration(
            "qwen3.5:9b",
            &HostState::External {
                version: "0.40.14".into(),
            },
        );
        assert_eq!(c.chosen_num_ctx, 16384);
        assert!((c.tokens_per_s - 33.5).abs() < f32::EPSILON);
        assert_eq!(c.measurements.len(), 3);
        assert_eq!(c.host_mode, "external");
        let small = calibration(
            "qwen3.5:4b",
            &HostState::Owned {
                version: "0.40.14".into(),
                pid: 1,
            },
        );
        assert_eq!(small.host_mode, "owned");
        assert!(small.tokens_per_s > 60.0);
    }
}
