//! Faithfulness-gate reports (computed by cb-faithful, stored with each refinement).

use serde::{Deserialize, Serialize};

/// One problem the gate found with a rewrite.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Violation {
    MissingProtected {
        term: String,
    },
    NegationChanged {
        before: u32,
        after: u32,
    },
    HedgeRemoved {
        hedges: Vec<String>,
    },
    QuestionLost,
    LengthRatio {
        ratio: f32,
        bounds: (f32, f32),
    },
    LowRetention {
        retained: f32,
    },
    HighNovelty {
        novel: f32,
    },
    LowSimilarity {
        cosine: f32,
    },
    /// Reported by the verifier.
    Dropped {
        items: Vec<String>,
    },
    /// Reported by the verifier.
    Added {
        items: Vec<String>,
    },
    CertaintyChanged,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FaithMetrics {
    pub word_ratio: f32,
    pub retention: f32,
    pub novelty: f32,
    pub change_ratio: f32,
    pub cosine: Option<f32>,
}

/// The verifier model's overall judgement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifierVerdict {
    Same,
    Minor,
    Changed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaithReport {
    pub passed: bool,
    pub hard_fail: bool,
    pub violations: Vec<Violation>,
    pub metrics: FaithMetrics,
    pub verifier: Option<VerifierVerdict>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::round_trip;

    #[test]
    fn report_round_trips_every_violation() {
        let report = FaithReport {
            passed: false,
            hard_fail: true,
            violations: vec![
                Violation::MissingProtected {
                    term: "1984".into(),
                },
                Violation::NegationChanged {
                    before: 1,
                    after: 0,
                },
                Violation::HedgeRemoved {
                    hedges: vec!["perhaps".into()],
                },
                Violation::QuestionLost,
                Violation::LengthRatio {
                    ratio: 2.0,
                    bounds: (0.6, 1.6),
                },
                Violation::LowRetention { retained: 0.3 },
                Violation::HighNovelty { novel: 0.7 },
                Violation::LowSimilarity { cosine: 0.6 },
                Violation::Dropped {
                    items: vec!["the caveat".into()],
                },
                Violation::Added {
                    items: vec!["a conclusion".into()],
                },
                Violation::CertaintyChanged,
            ],
            metrics: FaithMetrics {
                word_ratio: 2.0,
                retention: 0.3,
                novelty: 0.7,
                change_ratio: 0.8,
                cosine: Some(0.6),
            },
            verifier: Some(VerifierVerdict::Changed),
        };
        let json = round_trip(&report);
        assert_eq!(json["violations"][3], serde_json::json!("question_lost"));
        assert_eq!(
            json["violations"][1],
            serde_json::json!({"negation_changed": {"before": 1, "after": 0}})
        );
        assert_eq!(json["verifier"], serde_json::json!("changed"));
    }
}
