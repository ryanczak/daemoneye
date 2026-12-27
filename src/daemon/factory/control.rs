//! Run control: `status`, `answer` and `stop`, the three controls a person
//! uses on a factory run. Each takes the daemon state, refuses what it
//! cannot do with an `Err(String)` naming what failed, and writes nothing
//! on a refusal.

use std::sync::Arc;

use super::{FactoryRuns, notices, publish, resume_eligible};
use crate::daemon::state::DaemonState;
use crate::factory::ledger::{AnswerKind, FinishReason, LedgerRecord, append, ledger_path};
use crate::factory::state::RunState;
use crate::ipc::FactoryRunSummary;

/// One summary per run whose ledger reads and folds (the registry's scan),
/// newest first. With `Some(run)`, only that run; an unknown run is
/// refused.
pub fn status(
    state: &Arc<DaemonState>,
    run: Option<&str>,
) -> Result<Vec<FactoryRunSummary>, String> {
    let factory = &state.factory;
    let mut scanned = factory.scan();
    scanned.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()).reverse());
    let summaries: Vec<FactoryRunSummary> = scanned
        .iter()
        .filter(|(id, _)| run.is_none_or(|r| r == id.as_str()))
        .map(|(id, folded)| summary(factory, id, folded))
        .collect();
    if let Some(name) = run
        && summaries.is_empty()
    {
        return Err(format!("no factory run {name:?} exists"));
    }
    Ok(summaries)
}

fn summary(
    factory: &FactoryRuns,
    run: &crate::factory::RunId,
    folded: &RunState,
) -> FactoryRunSummary {
    let facts = folded.facts.as_ref();
    let state_word = if factory.is_live(run.as_str()) {
        "running"
    } else if folded.finished {
        "finished"
    } else if folded.open_park.is_some() {
        "parked"
    } else {
        "queued"
    };
    let (park, park_gate, park_detail) = match &folded.open_park {
        None => (None, None, None),
        Some(p) => {
            let gate = serde_json::to_value(p.gate)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string));
            (Some(p.park.clone()), gate, Some(p.detail.clone()))
        }
    };
    FactoryRunSummary {
        run: run.as_str().to_string(),
        repo: facts.map_or_else(String::new, |f| f.repo.clone()),
        milestone: facts.map_or_else(String::new, |f| f.milestone.clone()),
        branch: facts.map_or_else(String::new, |f| f.branch.clone()),
        state_word: state_word.to_string(),
        phase: folded.phase,
        phase_id: folded.phase_id.clone(),
        total_cost_usd: folded.total_cost,
        assists: folded.assists,
        park,
        park_gate,
        park_detail,
    }
}

/// Answers a run's open park: appends `Answered`, then resumes the run if
/// the answer redrives it. A refusal writes nothing.
pub fn answer(
    state: &Arc<DaemonState>,
    run: &str,
    park: Option<&str>,
    answer_kind: AnswerKind,
    note: Option<String>,
) -> Result<String, String> {
    let factory = &state.factory;
    let records = ledger_records(factory, run)?;
    let folded = crate::factory::state::fold(&records)?;
    if factory.is_live(run) {
        return Err(format!("run {run} is live; wait for it to park"));
    }
    let open = folded
        .open_park
        .as_ref()
        .ok_or_else(|| format!("run {run} has no open park"))?;
    if let Some(named) = park
        && named != open.park
    {
        return Err(format!(
            "park {named:?} is not run {run}'s open park ({})",
            open.park
        ));
    }
    let note = note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > 2000) {
        return Err("the note is over 2000 characters".to_string());
    }
    let id = crate::factory::RunId::parse(run)?;
    append(
        &ledger_path(factory.ledger_root(), &id),
        &LedgerRecord::Answered {
            ts: chrono::Utc::now(),
            park: open.park.clone(),
            answer: answer_kind,
            note,
        },
    )
    .map_err(|e| format!("cannot append the answer: {e}"))?;
    resume_eligible(state);
    let verb = match answer_kind {
        AnswerKind::Approve => "approved",
        AnswerKind::Reject => "rejected",
        AnswerKind::Stop => "stopped",
    };
    Ok(format!(
        "park {} of run {run} {verb}; the run is {}",
        open.park,
        waiting_word(state, run)
    ))
}

/// Stops a run. A live run stops after its current step; a parked run's
/// park is answered with `Stop`; a queued run finishes at once. A person's
/// stop finishes the run, so a restart never resumes it.
pub fn stop(state: &Arc<DaemonState>, run: &str) -> Result<String, String> {
    let factory = &state.factory;
    let records = ledger_records(factory, run)?;
    let folded = crate::factory::state::fold(&records)?;
    if folded.finished {
        return Err(format!("run {run} is already finished"));
    }
    if factory.is_live(run) {
        if !factory.stop_run(run) {
            return Err(format!("run {run} just left the live set; try again"));
        }
        return Ok(format!(
            "run {run} stops after its current step; it finishes and will not resume"
        ));
    }
    if let Some(open) = folded.open_park {
        return answer(state, run, Some(&open.park), AnswerKind::Stop, None);
    }
    // A queued run: under the live lock, recheck it is not live, then write
    // the finish. The lock also keeps a concurrent resume from driving the
    // run between the recheck and the write.
    let id = crate::factory::RunId::parse(run)?;
    let path = ledger_path(factory.ledger_root(), &id);
    let wrote = {
        let live = factory.live_lock();
        if live.contains_key(run) {
            false
        } else {
            match append(
                &path,
                &LedgerRecord::RunFinished {
                    ts: chrono::Utc::now(),
                    reason: FinishReason::Stopped,
                },
            ) {
                Ok(()) => true,
                Err(e) => {
                    log::warn!("cannot append run_finished to {}: {e}", path.display());
                    false
                }
            }
        }
    };
    if !wrote {
        return Err(format!("run {run} just went live; try again"));
    }
    publish(state, notices::finished_notice(run, FinishReason::Stopped));
    Ok(format!(
        "run {run} is finished; it will not resume at the next startup"
    ))
}

fn waiting_word(state: &Arc<DaemonState>, run: &str) -> &'static str {
    if state.factory.is_live(run) {
        "running"
    } else {
        "queued"
    }
}

/// The run's ledger records, refused when the run is unknown.
fn ledger_records(factory: &FactoryRuns, run: &str) -> Result<Vec<LedgerRecord>, String> {
    let id = crate::factory::RunId::parse(run)?;
    crate::factory::read_ledger(&ledger_path(factory.ledger_root(), &id))
        .map_err(|e| format!("no factory run {run:?} exists ({e})"))
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
