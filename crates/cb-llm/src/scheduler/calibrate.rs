//! Calibration and the co-residency probe (DESIGN §7.3). Calibration MEASURES; it never demands full GPU residency:
//! for `num_ctx` in 16384, 12288, 8192 it loads the Primary, reads `/api/ps`, runs a fixed 600-token prompt with
//! `num_predict` 200 and stops at the first context whose decode meets the floor. Every unload and load goes through
//! the lifecycle gate with `Purpose::UserInitiated` (a foreign copy, or a foreign model on the GPU, asks first; "no"
//! ends with `LlmError::ForeignModel`).

use std::sync::Arc;

use cb_ollama::{OllamaError, RawMetrics, Think};
use cb_types::{
    CalibrationResult, ChatMessage, CoResidencyReport, CtxMeasurement, EmbedProfile, Lane,
    ModelProfile, Sampling,
};
use futures::StreamExt as _;
use tokio_util::sync::CancellationToken;

use super::runner::map_error;
use super::state::{HostGate, Inner};
use crate::error::LlmError;
use crate::gate::{Admission, LoadObservation, Placement, Purpose, UnloadOutcome};
use crate::request::{
    build_chat, build_embed, embed_load_options, finite_keep_alive, load_options, placement,
};

/// The contexts calibration tries, largest first (§7.3).
pub(crate) const CALIBRATION_CONTEXTS: [u32; 3] = [16384, 12288, 8192];
/// The marker in the measurement prompt's system message (FakeOllama scripts key on it).
pub(crate) const CALIBRATE_MARKER: &str = "cb-calibrate";
/// R6: a Primary ratio drop larger than this after the CPU models load fails the co-residency probe.
const CO_RESIDENCY_MAX_DROP: f32 = 0.05;
/// R2b: a decode slowdown larger than this while the CPU lanes run pauses the CPU lane during dialogue.
const CO_RESIDENCY_MAX_SLOWDOWN: f32 = 0.15;
/// The CPU jobs of the busy measurement start this much earlier than the Primary's.
const CPU_HEAD_START: std::time::Duration = std::time::Duration::from_millis(50);

/// A fixed prompt of about 600 tokens (2400 characters), the same on every run.
fn measurement_messages() -> Vec<ChatMessage> {
    let sentence = "A commonplace book gathers quotations, observations and questions so that a writer can return \
                    to them, compare them and let them change one another over the years. ";
    let mut body = String::with_capacity(2500);
    while body.len() < 2400 {
        body.push_str(sentence);
    }
    vec![
        ChatMessage::system(format!(
            "{CALIBRATE_MARKER}: you are being measured. Continue the text in plain prose."
        )),
        ChatMessage::user(body),
    ]
}

fn measurement_sampling(num_predict: i32) -> Sampling {
    Sampling {
        temperature: 0.0,
        top_p: 1.0,
        top_k: 1,
        min_p: 0.0,
        presence_penalty: 0.0,
        repeat_penalty: 1.0,
        repeat_last_n: 64,
        num_predict,
        seed: Some(7),
        stop: Vec::new(),
    }
}

fn rate(count: Option<u32>, ns: Option<u64>) -> f32 {
    match (count, ns) {
        (Some(c), Some(ns)) if ns > 0 => c as f32 / (ns as f32 / 1e9),
        _ => 0.0,
    }
}

/// Decode and prefill tok/s of one measurement reply.
pub(super) fn speeds(m: &RawMetrics) -> (f32, f32) {
    let fresh = m
        .prompt_eval_count
        .map(|c| c.saturating_sub(m.prompt_eval_cached_count.unwrap_or(0)));
    (
        rate(m.eval_count, m.eval_duration),
        rate(fresh, m.prompt_eval_duration),
    )
}

impl Inner {
    pub(super) fn require_host(&self) -> Result<(), LlmError> {
        match self.host_gate() {
            HostGate::Ready => Ok(()),
            HostGate::Wait => Err(LlmError::Unavailable("Ollama is starting".to_owned())),
            HostGate::Down(e) => Err(e),
        }
    }

    /// Makes `profile`'s model resident as OUR copy with exactly its load options (through the gate, `purpose`):
    /// our copy with other options is unloaded first; a foreign copy or a foreign model in the way is displaced only
    /// with approval. Returns the load time in ms (0 when it was already resident).
    pub(super) async fn ensure_loaded(
        &self,
        model: &str,
        load: &cb_ollama::LoadOptions,
        placement: Placement,
        keep_alive: &str,
        purpose: Purpose,
    ) -> Result<u32, LlmError> {
        let (admission, ticket) = self
            .gate
            .admit_ticket(model, load, placement, purpose)
            .await
            .map_err(|e| map_error(&e, 0, load.num_ctx()))?;
        match admission {
            Admission::Ready => Ok(0),
            Admission::WillLoad => {
                let started = tokio::time::Instant::now();
                let r = self
                    .gate
                    .warm(model, load, finite_keep_alive(keep_alive))
                    .await;
                let load_ms = match &r {
                    Ok(m) => m.load_duration.map_or_else(
                        || started.elapsed().as_millis(),
                        |ns| u128::from(ns / 1_000_000),
                    ),
                    Err(_) => 0,
                };
                let obs = match &r {
                    Ok(m) if m.load_duration.is_some() => LoadObservation::Done {
                        load_duration_ms: u64::try_from(load_ms).unwrap_or(u64::MAX),
                    },
                    _ => LoadObservation::Interrupted,
                };
                if let Some(t) = ticket {
                    t.finish(obs).await;
                }
                r.map_err(|e| map_error(&e, 0, load.num_ctx()))?;
                Ok(u32::try_from(load_ms).unwrap_or(u32::MAX))
            }
            Admission::Defer { model, .. } | Admission::Refused { model } => {
                Err(LlmError::ForeignModel { model })
            }
        }
    }

    /// Unloads `model` through the gate for `purpose`; a refusal (the user said no) is `ForeignModel`.
    pub(super) async fn unload_for(&self, model: &str, purpose: Purpose) -> Result<(), LlmError> {
        match self.gate.unload(model, purpose).await {
            UnloadOutcome::Unloaded | UnloadOutcome::NotResident => Ok(()),
            UnloadOutcome::SkippedForeign | UnloadOutcome::Refused => Err(LlmError::ForeignModel {
                model: model.to_owned(),
            }),
        }
    }

    /// Runs the measurement prompt on our resident copy of `profile` (admitted through the gate) and returns its
    /// raw metrics.
    pub(super) async fn measure(
        &self,
        profile: &ModelProfile,
        num_predict: i32,
        purpose: Purpose,
    ) -> Result<RawMetrics, LlmError> {
        let load = load_options(profile);
        let (admission, ticket) = self
            .gate
            .admit_ticket(&profile.name, &load, placement(profile), purpose)
            .await
            .map_err(|e| map_error(&e, 0, profile.num_ctx))?;
        match admission {
            Admission::Ready | Admission::WillLoad => {}
            Admission::Defer { model, .. } | Admission::Refused { model } => {
                return Err(LlmError::ForeignModel { model });
            }
        }
        let req = build_chat(
            profile,
            &measurement_messages(),
            Think::Bool(false),
            &measurement_sampling(num_predict),
            None,
        );
        let cancel = self.signals.stop.child_token();
        let result = collect(self, req, cancel).await;
        if let Some(t) = ticket {
            let obs = match &result {
                Ok(m) => LoadObservation::Done {
                    load_duration_ms: m.load_duration.unwrap_or(0) / 1_000_000,
                },
                Err(_) => LoadObservation::Interrupted,
            };
            t.finish(obs).await;
        }
        result.map_err(|e| map_error(&e, 0, profile.num_ctx))
    }

    pub(super) async fn calibrate_primary(
        self: &Arc<Self>,
        floor_tok_s: f32,
    ) -> Result<CalibrationResult, LlmError> {
        let _m = self.maint.lock().await;
        self.require_host()?;
        let _busy = self.busy_guard();
        // Measure alone: nothing else runs while calibrating.
        let _drain = self.drain(&[Lane::Gpu, Lane::Cpu, Lane::Embed]).await;
        let profile = self.state().profiles.primary.clone();
        let model = profile.name.clone();
        let mut measurements = Vec::new();
        let mut chosen = None;
        for ctx in CALIBRATION_CONTEXTS {
            let p = ModelProfile {
                num_ctx: ctx,
                ..profile.clone()
            };
            // Our copy (any options) is unloaded; a foreign copy asks first, and "no" ends calibration.
            self.unload_for(&model, Purpose::UserInitiated).await?;
            let load_ms = self
                .ensure_loaded(
                    &model,
                    &load_options(&p),
                    placement(&p),
                    &p.keep_alive,
                    Purpose::UserInitiated,
                )
                .await?;
            let ps = self
                .gate
                .refresh()
                .await
                .map_err(|e| map_error(&e, 0, ctx))?;
            let (size, size_vram) = ps
                .iter()
                .find(|m| m.name == model)
                .map_or((0, 0), |m| (m.size, m.size_vram));
            let vram_ratio = if size == 0 {
                0.0
            } else {
                size_vram as f32 / size as f32
            };
            let metrics = self.measure(&p, 200, Purpose::UserInitiated).await?;
            let (decode, prefill) = speeds(&metrics);
            tracing::info!(
                model,
                ctx,
                vram_ratio,
                decode,
                prefill,
                "calibration measurement"
            );
            measurements.push(CtxMeasurement {
                num_ctx: ctx,
                size,
                size_vram,
                vram_ratio,
                decode_tok_s: decode,
                prefill_tok_s: prefill,
                load_ms,
            });
            if decode >= floor_tok_s {
                chosen = Some(measurements.len() - 1);
                break;
            }
        }
        let chosen = chosen.unwrap_or_else(|| {
            tracing::warn!(
                model,
                floor_tok_s,
                "no context meets the decode floor; using 8192 (dialogue will feel slow)"
            );
            measurements.len().saturating_sub(1)
        });
        let Some(best) = measurements.get(chosen).cloned() else {
            return Err(LlmError::Unavailable(
                "calibration measured nothing".to_owned(),
            ));
        };
        self.state()
            .baselines
            .insert((model.clone(), best.num_ctx), best.vram_ratio);
        Ok(CalibrationResult {
            model,
            host_mode: self.host_mode().to_owned(),
            // The scheduler cannot see the server's KV cache type; cb-core records the one it configured.
            kv_cache: "f16".to_owned(),
            measurements,
            chosen_num_ctx: best.num_ctx,
            vram_ratio: best.vram_ratio,
            tokens_per_s: best.decode_tok_s,
            prefill_tok_s: best.prefill_tok_s,
            load_ms: best.load_ms,
            decode_with_cpu_lanes_busy: None,
            co_resident: None,
            measured_at: jiff::Timestamp::now(),
        })
    }

    pub(super) async fn probe_co_residency(
        self: &Arc<Self>,
    ) -> Result<CoResidencyReport, LlmError> {
        let _m = self.maint.lock().await;
        self.require_host()?;
        let (primary, fast, embed, r7) = {
            let st = self.state();
            (
                st.profiles.primary.clone(),
                st.profiles.fast.clone(),
                st.profiles.embed.clone(),
                st.policy.single_model_mode,
            )
        };
        if r7 {
            return Err(LlmError::Unavailable(
                "single-model mode runs one model; there is nothing to probe".to_owned(),
            ));
        }
        let _busy = self.busy_guard();
        let _drain = self.drain(&[Lane::Gpu, Lane::Cpu, Lane::Embed]).await;
        let purpose = Purpose::UserInitiated;
        self.ensure_loaded(
            &primary.name,
            &load_options(&primary),
            placement(&primary),
            &primary.keep_alive,
            purpose,
        )
        .await?;
        let ratio = |ps: &[cb_ollama::RunningModel]| {
            ps.iter()
                .find(|m| m.name == primary.name)
                .map_or(0.0, cb_ollama::RunningModel::vram_ratio)
        };
        let before = self.gate.refresh().await.map_err(|e| map_error(&e, 0, 0))?;
        let primary_ratio_before = ratio(&before);
        let alone = self.measure(&primary, 200, purpose).await?;
        let (primary_decode_alone, _) = speeds(&alone);

        let fast_loaded = self
            .ensure_loaded(
                &fast.name,
                &load_options(&fast),
                placement(&fast),
                &fast.keep_alive,
                purpose,
            )
            .await
            .is_ok();
        let embed_loaded = match &embed {
            Some(e) => self
                .ensure_loaded(
                    &e.name,
                    &embed_load_options(e),
                    Placement::Cpu,
                    &e.keep_alive,
                    purpose,
                )
                .await
                .is_ok(),
            None => false,
        };
        let after = self.gate.refresh().await.map_err(|e| map_error(&e, 0, 0))?;
        let primary_ratio_after = ratio(&after);

        // The Primary's decode while a 4B job and an embed batch run on the CPU.
        let busy_fast = async {
            if fast_loaded {
                let _ = self.measure(&fast, 400, purpose).await;
            }
        };
        let busy_embed = async {
            if let (true, Some(e)) = (embed_loaded, embed.as_ref()) {
                busy_embedding(self, e).await;
            }
        };
        let busy_primary = async {
            // Give the CPU jobs a head start so they run during the whole decode.
            tokio::time::sleep(CPU_HEAD_START).await;
            self.measure(&primary, 200, purpose).await
        };
        let ((), (), with_cpu) = tokio::join!(busy_fast, busy_embed, busy_primary);
        let (primary_decode_cpu_busy, _) = speeds(&with_cpu?);

        let ok = primary_ratio_before - primary_ratio_after <= CO_RESIDENCY_MAX_DROP;
        let pause_cpu_lane_during_dialogue = primary_decode_alone > 0.0
            && primary_decode_cpu_busy < primary_decode_alone * (1.0 - CO_RESIDENCY_MAX_SLOWDOWN);
        {
            // Applied now; cb-core stores the report and derives the same flags in `effective_profiles`.
            let mut st = self.state();
            st.policy.single_gpu_lane |= !ok;
            st.policy.pause_cpu_lane_during_dialogue |= pause_cpu_lane_during_dialogue;
            st.baselines
                .entry((primary.name.clone(), primary.num_ctx))
                .or_insert(primary_ratio_before);
        }
        self.publish_status();
        Ok(CoResidencyReport {
            primary_ratio_before,
            primary_ratio_after,
            fast_loaded,
            embed_loaded,
            primary_decode_alone,
            primary_decode_cpu_busy,
            ok,
            pause_cpu_lane_during_dialogue,
            measured_at: jiff::Timestamp::now(),
        })
    }
}

/// Embeds a few batches of the measurement text (admitted through the gate as ours).
async fn busy_embedding(inner: &Inner, e: &EmbedProfile) {
    let load = embed_load_options(e);
    if !matches!(
        inner
            .gate
            .admit_ticket(&e.name, &load, Placement::Cpu, Purpose::UserInitiated)
            .await,
        Ok((Admission::Ready, _))
    ) {
        return;
    }
    let text = measurement_messages()
        .pop()
        .map(|m| m.content)
        .unwrap_or_default();
    for _ in 0..4 {
        let batch = vec![text.clone(); 8];
        if inner
            .client
            .embed(build_embed(e, batch), inner.signals.stop.child_token())
            .await
            .is_err()
        {
            return;
        }
    }
}

/// Streams a measurement reply to its end and returns its metrics.
async fn collect(
    inner: &Inner,
    req: cb_ollama::ChatRequest,
    cancel: CancellationToken,
) -> Result<RawMetrics, OllamaError> {
    let mut s = inner.client.chat_stream(req, cancel).await?;
    while let Some(item) = s.next().await {
        if let cb_ollama::ChatDelta::Done { metrics, .. } = item? {
            return Ok(metrics);
        }
    }
    Err(OllamaError::Incomplete)
}
