//! The tool-call budget as one gated call sees it (M51 phase 06b).
//!
//! The budget exemption holds only for a person's answer. The chat turn
//! loop runs each tool call inside [`with_call_budget`], which tells the
//! gate whether a tool-call cap is already reached and learns back whether
//! the gate approved the call without a person. The state is task-local, so
//! no gate site carries it: outside a scope (a ghost run, a test that never
//! sets one) the budget is never spent and nothing is noted.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone)]
struct CallBudget {
    spent: bool,
    auto_approved: Arc<AtomicBool>,
}

tokio::task_local! {
    static CALL_BUDGET: CallBudget;
}

/// Run `fut` as one gated call: `spent` says a tool-call cap is reached.
/// Returns `fut`'s output and whether the gate approved without a person.
pub async fn with_call_budget<F: Future>(spent: bool, fut: F) -> (F::Output, bool) {
    let flag = Arc::new(AtomicBool::new(false));
    let budget = CallBudget {
        spent,
        auto_approved: Arc::clone(&flag),
    };
    let out = CALL_BUDGET.scope(budget, fut).await;
    (out, flag.load(Ordering::Relaxed))
}

/// Whether the call being gated has no budget left for an auto-approval.
/// `false` outside any scope.
pub fn budget_spent() -> bool {
    CALL_BUDGET.try_with(|b| b.spent).unwrap_or(false)
}

/// Record that the gate approved the call without a person. A no-op
/// outside any scope.
pub fn note_auto_approved() {
    let _ = CALL_BUDGET.try_with(|b| b.auto_approved.store(true, Ordering::Relaxed));
}
