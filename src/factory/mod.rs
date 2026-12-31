//! The factory run record: an append-only ledger per run, the pure state
//! machine that folds it, the drive loop that turns it into steps, and the
//! pure sandbox placement rule.

pub mod at_work;
pub mod checkout_file;
pub mod checks;
pub mod conversation;
pub mod criteria;
pub mod diffcheck;
pub mod driver;
pub mod escalation;
pub mod evidence;
pub mod execute;
pub mod executor;
pub mod facts;
pub mod gates;
mod git_cmd;
pub mod ignore_rules;
pub mod ledger;
pub mod placement;
pub mod projects;
pub mod results;
pub mod role_loop;
pub mod role_prompt;
pub mod role_tools;
pub mod roles;
pub mod run_facts;
pub mod scope;
pub mod session;
pub mod setup;
pub mod stall;
pub mod state;
pub mod step_dir;
pub mod step_git;
pub mod step_outcome;
pub mod stop;
pub mod tasks;
pub mod view;
pub mod workspace;

pub use ledger::{
    AnswerKind, DispatchStatus, FinishReason, LedgerRecord, OutcomeResult, ParkGate, ReviewVerdict,
    RunId, StepKind, append, factory_root, ledger_path, read_ledger, run_dir,
};
pub use placement::{Held, Placement, SandboxLimits, place, place_executor};
pub use state::{Action, BudgetKind, Limits, RunState, StepRef, auto_resume_delay};
