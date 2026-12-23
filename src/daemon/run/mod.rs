//! The run vocabulary (`RunId`, `RunResult` and friends) moved to
//! `crate::ipc::run` in M43 09b3; this module keeps the rest of `daemon::run`
//! and re-exports the moved types so every `crate::daemon::run::…` path keeps
//! working.

mod active;
pub(crate) mod cancel;
mod guard;
mod list;
mod log_read;
mod metrics;
mod pause;
mod profile;
mod record;
mod registry;
mod resume;
mod scorecard;
mod turn_log;
pub use crate::ipc::run::{
    BUDGET_DIMENSION_ORDER, Briefing, Budget, BudgetDimension, CancelReason, Cancellation,
    MAX_BRIEFING_ATTEMPT_CHARS, MAX_BRIEFING_FILES, RunId, RunKind, RunResult, RunState, RunStatus,
};
pub use active::{ActiveRunGuard, CancelDoor};
#[cfg(test)]
pub use active::{
    cancel_owner_run, cancel_session, mark_cancel_door, register_active, run_for_session,
    take_cancel_door,
};
pub use cancel::{
    RunCancelGuard, RunCancelHandle, RunCancelSignal, STOP_POLL_INTERVAL, STOP_SENTINEL_PREFIX,
    clear_sentinel, is_stop_sentinel_name, request_stop, sentinel_present, stop_sentinel_path,
};
#[cfg(test)]
pub use cancel::{cancel_run, register_run, watch_stop_sentinel};
pub use guard::RunLogGuard;
pub use list::{RunSummary, list_runs, render_runs_table, summarize};
pub use log_read::{
    DEFAULT_RUN_LOG_LIMIT, MAX_RUN_LOG_LIMIT, clamp_run_log_limit, get_turn,
    run_log_input_rejected, run_log_search, run_log_tail,
};
pub use metrics::RunMetrics;
#[cfg(test)]
pub use pause::{
    is_paused, note_owner_typed, note_typed, pause_owner_run, pause_run, resume_owner_run,
    resume_run, take_pause_notice, take_typed_notice,
};
pub use profile::{FailureClassCount, ModelProfile, aggregate_profile};
pub use record::{FAILURE_CLASSES, FailureClass, RunRecord, failure_class, is_model_attributable};
#[cfg(test)]
pub(crate) use registry::global;
pub use registry::{InFlightRun, RunRegistry};
pub use resume::{
    ResumeError, ResumePlan, render_seed, resumable_runbook, resume_plan, terminal_outcome,
};
pub use scorecard::{Scorecard, ScorecardBy, ScorecardRow, aggregate_scorecard};
pub use turn_log::{
    TurnLogEvent, TurnLogRecord, append_turn_event, emit_turn_started, open_run_logs,
    read_turn_log, turn_log_file,
};
