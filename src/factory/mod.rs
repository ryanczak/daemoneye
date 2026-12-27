//! The factory run record: an append-only ledger per run and the pure state
//! machine that folds it.

pub mod ledger;
pub mod state;

pub use ledger::{
    AnswerKind, DispatchStatus, FinishReason, LedgerRecord, OutcomeResult, ParkAnswer, ParkGate,
    ReviewVerdict, RunId, StepKind, append, factory_root, ledger_path, read_ledger, run_dir,
};
pub use state::{Action, Limits, RunState, StepRef};
