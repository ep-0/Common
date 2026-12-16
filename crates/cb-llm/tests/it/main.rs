//! cb-llm integration tests over FakeOllama (DESIGN §12): the lifecycle scenarios a) to k), the lane rules, calibration
//! and Deep mode, and the failure ladder. Every test ends with `assert_ollama_invariants` and
//! `assert_no_unapproved_foreign_eviction` (through `H::check`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

mod calibration;
mod common;
mod ladder;
mod lanes;
mod lifecycle;
mod live;
