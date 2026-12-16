//! The three-lane LLM scheduler, the model lifecycle gate, the request builder, the structured-output repair ladder
//! and the token estimator (DESIGN §4.7, §6.2, §7.4, §8.10).
//!
//! Everything is exported at the crate root except the lifecycle gate, which is the public module [`gate`] (the only
//! code that may unload a model or let a possibly-loading request through). `gate::FakeAsker` is available to
//! dependents' tests with the `testing` feature.

pub mod gate;

mod error;
mod estimator;
mod job;
mod partial_json;
mod profiles;
mod repair;
mod request;
mod scheduler;
mod seams;

/// Moved to cb-types (stored in app_meta, shown in Settings > Models); re-exported here.
pub use cb_types::CoResidencyReport;
pub use error::LlmError;
pub use estimator::TokenEstimator;
pub use job::{DoneReasonT, EmbedKind, GenEvent, GenOutcome, GenRequest, JobHandle, Validated};
pub use partial_json::PartialJsonString;
pub use profiles::{LanePolicy, ModelProfiles, effective_profiles};
pub use repair::local_json_repair;
pub use request::build_chat;
pub use scheduler::{LaneHealth, Scheduler, SchedulerStatus};
pub use seams::{Asker, ModelUseSink};

#[cfg(test)]
mod contract_tests {
    //! Compile-time checks of the frozen interface: thread-safety of the shared types and `Send` futures (cb-core
    //! spawns them on its multi-threaded runtime).

    use std::time::Duration;

    use cb_types::{
        JobOwner, ModelRole, Priority, PromptRequest, StructuredOutput, Validate, ValidationCtx,
        ValidationIssue,
    };
    use serde::Deserialize;

    use super::*;

    fn assert_send<T: Send>(_: &T) {}
    fn assert_send_sync<T: Send + Sync + 'static>() {}

    #[derive(Debug, Deserialize)]
    struct Out {}

    impl Validate for Out {
        fn validate(&mut self, _ctx: &ValidationCtx) -> Vec<ValidationIssue> {
            Vec::new()
        }
    }

    impl StructuredOutput for Out {
        fn schema(_ctx: &ValidationCtx) -> serde_json::Value {
            serde_json::json!({"type": "object"})
        }
    }

    #[test]
    fn shared_types_are_send_and_sync() {
        assert_send_sync::<Scheduler>();
        assert_send_sync::<gate::ModelGate>();
        assert_send_sync::<TokenEstimator>();
        assert_send_sync::<LlmError>();
        assert_send_sync::<JobHandle>();
        assert_send_sync::<gate::FakeAsker>();
    }

    #[test]
    fn scheduler_and_gate_futures_are_send() {
        // Type-checked only: the closures are never called.
        let _ = |s: &Scheduler, p: PromptRequest, owner: JobOwner| {
            assert_send(&s.structured::<Out>(
                p.clone(),
                Priority::Background,
                vec![ModelRole::Fast],
                owner,
            ));
            assert_send(&s.structured_streaming::<Out>(
                p,
                Priority::Interactive,
                vec![ModelRole::Primary],
                owner,
                "rewrite",
                Box::new(|_| {}),
            ));
            assert_send(&s.embed(Vec::new(), EmbedKind::Document, Priority::Background));
            assert_send(&s.calibrate_primary(25.0));
            assert_send(&s.probe_co_residency());
            assert_send(&s.enter_deep());
            assert_send(&s.leave_deep());
            assert_send(&s.shutdown());
            assert_send(&s.release_models(Duration::from_millis(500)));
        };
        let _ = |s: &Scheduler, p: ModelProfiles, policy: LanePolicy| {
            assert_send(&s.update_profiles(p, policy));
        };
        let _ = |g: &gate::ModelGate,
                 load: &cb_ollama::LoadOptions,
                 pre: &[cb_ollama::RunningModel]| {
            assert_send(&g.admit("m", load, gate::Placement::Gpu, gate::Purpose::Background));
            assert_send(&g.unload("m", gate::Purpose::Quit));
            assert_send(&g.after_load("m", pre, gate::LoadObservation::Interrupted));
        };
        let _ = |h: JobHandle| assert_send(&h.finish());
    }

    #[test]
    fn foreign_model_error_reads_as_the_inline_message() {
        let e = LlmError::ForeignModel {
            model: "qwen3.5:9b".into(),
        };
        assert_eq!(
            e.to_string(),
            "Another app is using qwen3.5:9b, so this wasn't sent."
        );
    }
}
