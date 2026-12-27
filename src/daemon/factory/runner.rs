//! The daemon's factory runner: the placeholder that stands in until the
//! real role runners land (phases 07 and 08). Every step parks as `infra`
//! at no cost, so a started run parks at once and a person sees why.

use async_trait::async_trait;

use crate::factory::StepRef;
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::ledger::OutcomeResult;
use crate::factory::state::RunState;

/// The runner this build ships: no role runner is installed, so every step
/// parks as `infra` and costs nothing.
pub struct UnavailableRunner;

#[async_trait]
impl StepRunner for UnavailableRunner {
    async fn run(&self, _state: &RunState, _step: &StepRef, _note: Option<&str>) -> StepReport {
        StepReport {
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: crate::factory::ParkGate::Infra,
                detail: "no factory role runner is installed in this build yet".to_string(),
            },
        }
    }
}
