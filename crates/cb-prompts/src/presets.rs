//! Sampling presets per task and model family (§8.3).

use cb_types::{ModelFamily, Sampling, TaskKind};

/// `num_predict` ceiling of a rephrase (`min(64 + 3 x words, 700)`, §8.3).
pub(crate) const REPHRASE_MAX_PREDICT: i32 = 700;
/// `num_predict` of a thinking call: thinking tokens count against it (§8.3 "think deeper").
pub(crate) const THINK_NUM_PREDICT: i32 = 4096;
/// The verifier's fixed seed (§8.3).
pub(crate) const VERIFY_SEED: i64 = 7;
/// `repeat_last_n` for every request (llama.cpp's default window; presence penalties act only inside it).
pub(crate) const REPEAT_LAST_N: i32 = 64;

/// The sampling preset for `task` on a model of `family`, with or without thinking (the §8.3 table).
///
/// `presence_penalty` is 0 for every extraction and rewrite task (analyze, rephrase, gloss, verify, annotate, ledger,
/// harvest, critic, §8.2 rule 7); a dialogue turn uses about 1.0 (eval-tuned) and "think deeper" 1.5.
/// `repeat_last_n` is always 64. Only per-request options are set here; load-time options come from the model
/// profile. Where `num_predict` depends on the input (rephrase: `min(64 + 3 x words, 700)`; annotate:
/// `40 + 60 x N`), the prompt builder adjusts the returned preset.
///
/// Families:
/// - `Qwen35` and `Qwen36`: the table as written (Qwen's non-thinking values: top_p 0.8, top_k 20, min_p 0,
///   repeat_penalty 1.0; thinking: temperature 1.0, top_p 0.95, presence 1.5 for dialogue).
/// - `Qwen4`: as Qwen3.5, except that a thinking dialogue turn uses presence 0 (the Qwen4 model card).
/// - `Other`: the same temperatures with llama.cpp-style top_p 0.9 / top_k 40; dialogue uses no presence penalty but
///   repeat_penalty 1.1; thinking uses temperature 0.6. The verifier stays greedy for every family.
///
/// With `think == true` the temperature, top_p and (for dialogue) presence switch to the family's thinking values and
/// `num_predict` grows to at least 4096 (thinking counts); extraction tasks keep presence 0 even when thinking. A
/// prefill-ahead request always predicts 1 token.
#[must_use]
pub fn sampling(task: TaskKind, family: ModelFamily, think: bool) -> Sampling {
    let other = family == ModelFamily::Other;
    let (top_p, top_k) = if other { (0.9, 40) } else { (0.8, 20) };
    let base = |temperature: f32, num_predict: i32| Sampling {
        temperature,
        top_p,
        top_k,
        min_p: 0.0,
        presence_penalty: 0.0,
        repeat_penalty: 1.0,
        repeat_last_n: REPEAT_LAST_N,
        num_predict,
        seed: None,
        stop: Vec::new(),
    };
    let dialogue = matches!(task, TaskKind::DialogueTurn | TaskKind::DialoguePrefill);
    let mut s = match task {
        TaskKind::Analyze => base(0.2, 450),
        TaskKind::AnalyzeKind | TaskKind::AnalyzeTags | TaskKind::AnalyzeQueries => base(0.2, 200),
        TaskKind::Rephrase => base(0.6, REPHRASE_MAX_PREDICT),
        TaskKind::Gloss => base(0.3, 160),
        TaskKind::Verify | TaskKind::Calibrate => Sampling {
            top_p: 1.0,
            top_k: 1,
            seed: Some(VERIFY_SEED),
            ..base(0.0, if task == TaskKind::Verify { 200 } else { 128 })
        },
        // 40 + 60 x N for the default top 8; the builder sets the real N.
        TaskKind::Annotate => base(0.1, 40 + 60 * 8),
        TaskKind::Ledger => base(0.2, 700),
        TaskKind::Harvest => base(0.3, 1500),
        TaskKind::Critic => base(0.4, 1500),
        TaskKind::SeedBrief => base(0.2, 600),
        TaskKind::ClusterLabel => base(0.2, 24),
        TaskKind::DialogueTurn | TaskKind::DialoguePrefill => {
            // As much as the context budget keeps free for a reply.
            let mut s = base(0.7, 1200);
            if other {
                s.repeat_penalty = 1.1;
            } else {
                s.presence_penalty = 1.0;
            }
            s
        }
        // A load request or an embedding: nothing is sampled, so the preset is greedy and minimal.
        TaskKind::Prewarm => Sampling {
            top_p: 1.0,
            top_k: 1,
            ..base(0.0, 1)
        },
        TaskKind::Embed => Sampling {
            top_p: 1.0,
            top_k: 1,
            ..base(0.0, 0)
        },
    };
    if think && task != TaskKind::Verify {
        s.temperature = if other { 0.6 } else { 1.0 };
        s.top_p = 0.95;
        s.num_predict = s.num_predict.max(THINK_NUM_PREDICT);
        if dialogue {
            s.presence_penalty = match family {
                ModelFamily::Qwen35 | ModelFamily::Qwen36 => 1.5,
                ModelFamily::Qwen4 | ModelFamily::Other => 0.0,
            };
        }
    }
    if task == TaskKind::DialoguePrefill {
        s.num_predict = 1;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXTRACTION: [TaskKind; 12] = [
        TaskKind::Analyze,
        TaskKind::AnalyzeKind,
        TaskKind::AnalyzeTags,
        TaskKind::AnalyzeQueries,
        TaskKind::Rephrase,
        TaskKind::Gloss,
        TaskKind::Verify,
        TaskKind::Annotate,
        TaskKind::Ledger,
        TaskKind::Harvest,
        TaskKind::Critic,
        TaskKind::SeedBrief,
    ];
    const FAMILIES: [ModelFamily; 4] = [
        ModelFamily::Qwen35,
        ModelFamily::Qwen36,
        ModelFamily::Qwen4,
        ModelFamily::Other,
    ];

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn table_values_for_qwen35() {
        let f = ModelFamily::Qwen35;
        let rows: [(TaskKind, f32, f32, u32, i32); 11] = [
            (TaskKind::Analyze, 0.2, 0.8, 20, 450),
            (TaskKind::AnalyzeKind, 0.2, 0.8, 20, 200),
            (TaskKind::AnalyzeTags, 0.2, 0.8, 20, 200),
            (TaskKind::AnalyzeQueries, 0.2, 0.8, 20, 200),
            (TaskKind::Rephrase, 0.6, 0.8, 20, 700),
            (TaskKind::Gloss, 0.3, 0.8, 20, 160),
            (TaskKind::Verify, 0.0, 1.0, 1, 200),
            (TaskKind::Annotate, 0.1, 0.8, 20, 520),
            (TaskKind::Ledger, 0.2, 0.8, 20, 700),
            (TaskKind::Harvest, 0.3, 0.8, 20, 1500),
            (TaskKind::Critic, 0.4, 0.8, 20, 1500),
        ];
        for (task, temp, top_p, top_k, num_predict) in rows {
            let s = sampling(task, f, false);
            assert!(approx(s.temperature, temp), "{task:?}");
            assert!(approx(s.top_p, top_p), "{task:?}");
            assert_eq!(s.top_k, top_k, "{task:?}");
            assert_eq!(s.num_predict, num_predict, "{task:?}");
            assert!(approx(s.presence_penalty, 0.0), "{task:?}");
            assert!(approx(s.repeat_penalty, 1.0), "{task:?}");
            assert!(approx(s.min_p, 0.0), "{task:?}");
        }
        assert_eq!(sampling(TaskKind::Verify, f, false).seed, Some(7));
        assert_eq!(sampling(TaskKind::Gloss, f, false).seed, None);

        let turn = sampling(TaskKind::DialogueTurn, f, false);
        assert!(approx(turn.temperature, 0.7) && approx(turn.top_p, 0.8));
        assert!(approx(turn.presence_penalty, 1.0));
        assert_eq!((turn.top_k, turn.num_predict), (20, 1200));

        let deep = sampling(TaskKind::DialogueTurn, f, true);
        assert!(approx(deep.temperature, 1.0) && approx(deep.top_p, 0.95));
        assert!(approx(deep.presence_penalty, 1.5));
        assert_eq!((deep.top_k, deep.num_predict), (20, 4096));
    }

    #[test]
    fn presence_is_zero_for_every_extraction_and_rewrite_task_in_every_family() {
        for family in FAMILIES {
            for task in EXTRACTION {
                for think in [false, true] {
                    let s = sampling(task, family, think);
                    assert!(
                        approx(s.presence_penalty, 0.0),
                        "{task:?} {family:?} {think}"
                    );
                    assert_eq!(s.repeat_last_n, 64);
                    assert!(s.num_predict > 0);
                }
            }
        }
    }

    #[test]
    fn families_differ_where_the_cards_differ() {
        let q36 = sampling(TaskKind::DialogueTurn, ModelFamily::Qwen36, true);
        assert!(approx(q36.presence_penalty, 1.5));
        let q4 = sampling(TaskKind::DialogueTurn, ModelFamily::Qwen4, true);
        assert!(approx(q4.presence_penalty, 0.0) && approx(q4.temperature, 1.0));
        let q4_plain = sampling(TaskKind::DialogueTurn, ModelFamily::Qwen4, false);
        assert!(approx(q4_plain.presence_penalty, 1.0));
        let other = sampling(TaskKind::DialogueTurn, ModelFamily::Other, false);
        assert!(approx(other.presence_penalty, 0.0) && approx(other.repeat_penalty, 1.1));
        assert_eq!((other.top_k, other.top_p.to_bits()), (40, 0.9f32.to_bits()));
        let other_think = sampling(TaskKind::DialogueTurn, ModelFamily::Other, true);
        assert!(approx(other_think.temperature, 0.6));
        let other_analyze = sampling(TaskKind::Analyze, ModelFamily::Other, false);
        assert!(approx(other_analyze.temperature, 0.2) && other_analyze.top_k == 40);
        // The verifier is greedy and seeded in every family, thinking or not.
        for family in FAMILIES {
            for think in [false, true] {
                let v = sampling(TaskKind::Verify, family, think);
                assert!(approx(v.temperature, 0.0) && v.top_k == 1 && v.seed == Some(7));
            }
        }
    }

    #[test]
    fn prefill_predicts_one_token_and_misc_tasks_are_sane() {
        for think in [false, true] {
            assert_eq!(
                sampling(TaskKind::DialoguePrefill, ModelFamily::Qwen35, think).num_predict,
                1
            );
        }
        assert_eq!(
            sampling(TaskKind::Prewarm, ModelFamily::Qwen35, false).num_predict,
            1
        );
        assert_eq!(
            sampling(TaskKind::Embed, ModelFamily::Qwen35, false).num_predict,
            0
        );
        assert_eq!(
            sampling(TaskKind::ClusterLabel, ModelFamily::Qwen35, false).num_predict,
            24
        );
        assert_eq!(
            sampling(TaskKind::SeedBrief, ModelFamily::Qwen35, false).num_predict,
            600
        );
        assert_eq!(
            sampling(TaskKind::Calibrate, ModelFamily::Qwen35, false).seed,
            Some(7)
        );
        assert!(sampling(TaskKind::Harvest, ModelFamily::Qwen35, true).num_predict >= 4096);
    }
}
