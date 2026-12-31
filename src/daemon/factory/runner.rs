//! The runner of a registry that was given none (`FactoryRuns::default`, for
//! tests): every step parks as `infra` at no cost. The daemon's own is
//! `role_runner`.

use async_trait::async_trait;

use crate::factory::StepRef;
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::ledger::OutcomeResult;
use crate::factory::state::RunState;

/// No role runner is installed, so every step parks as `infra` and costs
/// nothing.
pub struct UnavailableRunner;

#[async_trait]
impl StepRunner for UnavailableRunner {
    async fn run(&self, _state: &RunState, _step: &StepRef, _note: Option<&str>) -> StepReport {
        StepReport {
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: crate::factory::ParkGate::Infra,
                detail: "no factory role runner is installed".to_string(),
            },
            facts: None,
        }
    }
}
