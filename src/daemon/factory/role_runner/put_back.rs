//! The worktree as a step found it: undoing what an earlier try left, what a
//! person rejected, and what a step leaves that does not stay.

use std::io;

use super::{Place, open_dir};
use crate::factory::ledger::OutcomeResult;
use crate::factory::state::RunState;
use crate::factory::step_dir::{
    StepDir, clear_unsettled, read_undone, read_unsettled, start_of, write_undone, write_unsettled,
};
use crate::factory::step_git::StepTree;
use crate::factory::step_outcome::{NOT_PUT_BACK, blocked};

/// Undoes what an earlier try left, before anything can end this step: a try
/// of the same step that a crash cut off, or another step that could not put
/// the worktree back. No later step would know that this work was never
/// checked. A step that finds neither leaves the worktree as it is.
pub(super) fn recover(place: &Place) -> Result<(), OutcomeResult> {
    forget_old_key(place);
    let cannot_tell = |e: io::Error| blocked(&format!("cannot tell what an earlier try left: {e}"));
    let unsettled = read_unsettled(&place.run_dir).map_err(cannot_tell)?;
    let own = start_of(&place.run_dir, &place.step).map_err(cannot_tell)?;
    let Some(start) = unsettled.or(own) else {
        return Ok(());
    };
    let put_back = || {
        let dir = open_dir(place)?;
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        tree.restore(&place.branch, &start)?;
        clear_unsettled(&place.run_dir).map_err(|e| e.to_string())
    };
    put_back().map_err(|e: String| not_put_back(place, &start, &e))
}

/// Removes the configuration file that a dispatch of 2.26 left in its step's
/// directory when it was cut off: it can hold a model's key.
fn forget_old_key(place: &Place) {
    let step = place.run_dir.join("steps").join(&place.step);
    let old = step.join("rexymcp.toml");
    match std::fs::remove_file(&old) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            log::error!("cannot remove {}, which can hold a key: {e}", old.display());
        }
        _ => {}
    }
}

/// The park of a step whose work is still in the worktree or on the branch.
/// The next step undoes it before it does anything else.
pub(super) fn not_put_back(place: &Place, start: &str, why: &str) -> OutcomeResult {
    if let Err(e) = write_unsettled(&place.run_dir, start) {
        log::error!(
            "run {}: cannot keep that its worktree is not put back: {e}",
            place.run
        );
    }
    blocked(&format!(
        "{NOT_PUT_BACK}: {why}\nThe next step undoes to {start} before it starts."
    ))
}

/// Undoes the change a person rejected, unless an earlier step did. The undo
/// is kept only once it is done, so one that a crash cut off runs again.
pub(super) fn undo_rejected(
    place: &Place,
    state: &RunState,
    tree: &StepTree<'_>,
) -> Result<(), String> {
    if state.undo_to.is_none() {
        return Ok(());
    }
    let undone = read_undone(&place.run_dir)
        .map_err(|e| format!("cannot tell which changes are undone: {e}"))?;
    let Some(undo_to) = state.undo_due(&undone) else {
        return Ok(());
    };
    tree.restore(&place.branch, undo_to)
        .map_err(|e| format!("the rejected change could not be undone: {e}"))?;
    write_undone(&place.run_dir, &state.rejected())
        .map_err(|e| format!("cannot keep that the change is undone: {e}"))
}

/// Restores the worktree to `start`, then gives `dropped`, the outcome of a
/// step whose work does not stay.
pub(super) fn put_back(
    place: &Place,
    dir: &StepDir,
    start: &str,
    dropped: OutcomeResult,
) -> OutcomeResult {
    let restored = StepTree::open(&place.repo, &place.worktree, dir)
        .and_then(|tree| tree.restore(&place.branch, start));
    match restored {
        Ok(()) => dropped,
        Err(e) => {
            let why = match &dropped {
                OutcomeResult::Park { detail, .. } => detail.as_str(),
                _ => "the step was not kept",
            };
            not_put_back(place, start, &format!("{e}\nThe step had ended: {why}"))
        }
    }
}
