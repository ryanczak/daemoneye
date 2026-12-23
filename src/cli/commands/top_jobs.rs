//! `top`'s job, failure and spend panels (M52 09b3): three pure folds over
//! data the disk refresh already holds, plus one read-only read of
//! `schedules.json`. The daemon owns the store, so nothing here ever
//! writes it. Phase 09c lays the panels out on the screen.

use chrono::{DateTime, FixedOffset, Local, Timelike, Utc};

use serde::Serialize;

use super::runs::CachedRunRow;

/// The Failures panel holds at most this many rows.
const MAX_FAILURE_ROWS: usize = 20;

/// A job's history holds its last this-many runs, oldest first.
const HISTORY_LEN: usize = 8;

/// One outcome in a job's run history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum JobOutcome {
    /// The run's last `RunFinished` was `Complete`.
    Ok,
    /// The run hard-failed or ran out of budget.
    Failed,
    /// The run was cancelled.
    Cancelled,
    /// The run has not finished.
    Running,
    /// A running run the daemon does not hold, whose log has gone quiet.
    Dead,
}

/// One row of the Jobs panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JobRow {
    /// The job's name, as `schedules.json` carries it.
    pub name: String,
    /// The job's next scheduled run; `None` for a one-shot that has run.
    pub next_run: Option<DateTime<Utc>>,
    /// The error the job's most recent failed run recorded, when it has one.
    pub last_error: Option<String>,
    /// The outcomes of the job's last [`HISTORY_LEN`] runs, oldest first.
    pub history: Vec<JobOutcome>,
}

/// One row of the Failures panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailureRow {
    /// The run's id, as the run log filename carries it.
    pub id: String,
    /// What the run was (`run_subject` of its `RunStarted` kind).
    pub subject: String,
    /// The outcome word the state gives (`hard-fail`, `budget-exceeded`).
    pub outcome: String,
    /// The briefing's blocker, when the failing state carries one.
    pub summary: Option<String>,
}

/// The Spend panel: today's `ai_cost` by local hour and by kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpendPanel {
    /// 24 buckets of cost in USD, index 0 = 00:00–01:00 local.
    pub by_hour: [f64; 24],
    /// Cost per kind, largest first.
    pub by_kind: Vec<(String, f64)>,
}

/// Fold today's `ai_cost` events into the Spend panel. `offset` is the
/// viewer's local zone: the hour buckets follow it, so the fold does not
/// depend on the machine's zone. A malformed or cost-less line counts zero.
pub fn spend_panel_in(events: &[serde_json::Value], offset: FixedOffset) -> SpendPanel {
    let mut by_hour = [0.0; 24];
    let mut by_kind: Vec<(String, f64)> = Vec::new();
    for value in events {
        if value.get("event").and_then(|v| v.as_str()) != Some("ai_cost") {
            continue;
        }
        let cost = value
            .get("cost")
            .and_then(|c| c.get("total_cost_usd"))
            .and_then(|c| c.as_f64())
            .unwrap_or(0.0);
        if let Some(ts) = event_ts(value) {
            let hour = ts.with_timezone(&offset).hour() as usize;
            by_hour[hour] += cost;
        }
        let kind = spend_kind(value);
        match by_kind.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, total)) => *total += cost,
            None => by_kind.push((kind, cost)),
        }
    }
    by_kind.sort_by(|a, b| b.1.total_cmp(&a.1));
    SpendPanel { by_hour, by_kind }
}

/// [`spend_panel_in`] in the process's local zone.
pub fn spend_panel(events: &[serde_json::Value]) -> SpendPanel {
    spend_panel_in(events, *Local::now().offset())
}

/// The kind one `ai_cost` line's cost belongs to. Pure.
fn spend_kind(value: &serde_json::Value) -> String {
    let ghost = value
        .get("is_ghost")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if ghost {
        return "ghost".to_string();
    }
    let session = value
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("-");
    if session != "-" {
        return "chat".to_string();
    }
    value
        .get("agent_name")
        .and_then(|v| v.as_str())
        .unwrap_or("-")
        .to_string()
}

/// Parse an event's `ts`, if it carries one and it parses.
fn event_ts(value: &serde_json::Value) -> Option<DateTime<Utc>> {
    value
        .get("ts")
        .and_then(|v| v.as_str())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

/// Today's failed and dead runs, from the cache the refresh just filled,
/// newest first, capped at [`MAX_FAILURE_ROWS`]. `now` and `offset` decide
/// "today": a run counts when its `RunStarted` instant falls in the local
/// day that holds `now`.
pub fn failure_rows_in(runs: &[CachedRunRow], now_local: DateTime<FixedOffset>) -> Vec<FailureRow> {
    let (day_start, _) = crate::daemon::spend::local_day_bounds_in(now_local);
    let now = now_local.with_timezone(&Utc);
    let mut rows: Vec<FailureRow> = Vec::new();
    for run in runs {
        match run.started {
            Some(s) if s >= day_start => {}
            _ => continue,
        }
        let row = match &run.state {
            crate::daemon::run::RunState::HardFail(b) => FailureRow {
                id: run.id.as_str().to_string(),
                subject: super::run_subject(&run.kind),
                outcome: "hard-fail".to_string(),
                summary: b
                    .blocker
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            },
            crate::daemon::run::RunState::BudgetExceeded(b) => FailureRow {
                id: run.id.as_str().to_string(),
                subject: super::run_subject(&run.kind),
                outcome: "budget-exceeded".to_string(),
                summary: b
                    .blocker
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            },
            state if !state.is_terminal() => {
                let dead = super::liveness(true, run.modified, now, None, run.id.as_str())
                    == super::Liveness::Dead;
                if !dead {
                    continue;
                }
                FailureRow {
                    id: run.id.as_str().to_string(),
                    subject: super::run_subject(&run.kind),
                    outcome: "dead".to_string(),
                    summary: None,
                }
            }
            _ => continue,
        };
        rows.push(row);
    }
    rows.truncate(MAX_FAILURE_ROWS);
    rows
}

/// [`failure_rows_in`] at the process's local zone, now.
pub fn failure_rows(runs: &[CachedRunRow]) -> Vec<FailureRow> {
    failure_rows_in(runs, Utc::now().with_timezone(&Local).fixed_offset())
}

/// Read `schedules.json` read-only, the way `ScheduleStore::load_or_create`
/// parses it but never saving: the daemon owns the store. A missing file
/// means no jobs; a store that cannot be parsed means no jobs either — the
/// panel is data, not an error surface.
fn load_jobs_readonly() -> Vec<crate::scheduler::ScheduledJob> {
    let path = crate::config::Config::schedules_path();
    crate::scheduler::ScheduleStore::load_or_create(path)
        .map(|store| store.list())
        .unwrap_or_default()
}

/// The Jobs panel: one row per job that is not cancelled, sorted by next
/// run (soonest first, a job with none last), each with its last
/// [`HISTORY_LEN`] run outcomes from the cache the refresh just filled.
pub fn job_rows(runs: &[CachedRunRow]) -> Vec<JobRow> {
    let history_for = |job_name: &str| job_history(runs, job_name);
    let mut rows: Vec<JobRow> = load_jobs_readonly()
        .into_iter()
        .filter(|job| job.status != crate::scheduler::JobStatus::Cancelled)
        .map(|job| {
            let history = history_for(&job.name);
            JobRow {
                next_run: job.kind.next_run(),
                name: job.name,
                last_error: job.last_error,
                history,
            }
        })
        .collect();
    rows.sort_by(|a, b| match (a.next_run, b.next_run) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.name.cmp(&b.name),
    });
    rows
}

/// One job's last [`HISTORY_LEN`] run outcomes, oldest first. The job's
/// runs are the cached `RunKind::Scheduled` runs whose `job` is the job's
/// name; a run the cache holds as running and the liveness rule calls dead
/// is `Dead`.
fn job_history(runs: &[CachedRunRow], job_name: &str) -> Vec<JobOutcome> {
    let mut started: Vec<(Option<DateTime<Utc>>, JobOutcome)> = runs
        .iter()
        .filter(|run| matches!(&run.kind, crate::daemon::run::RunKind::Scheduled { job } if job == job_name))
        .map(|run| (run.started, outcome_of(run)))
        .collect();
    started.sort_by_key(|(started, _)| *started);
    let start = started.len().saturating_sub(HISTORY_LEN);
    started
        .split_off(start)
        .into_iter()
        .map(|(_, o)| o)
        .collect()
}

/// The history outcome one cached run got.
fn outcome_of(run: &CachedRunRow) -> JobOutcome {
    match &run.state {
        crate::daemon::run::RunState::Complete => JobOutcome::Ok,
        crate::daemon::run::RunState::HardFail(_)
        | crate::daemon::run::RunState::BudgetExceeded(_) => JobOutcome::Failed,
        crate::daemon::run::RunState::Cancelled { .. } => JobOutcome::Cancelled,
        crate::daemon::run::RunState::Running => {
            if super::liveness(true, run.modified, Utc::now(), None, run.id.as_str())
                == super::Liveness::Dead
            {
                JobOutcome::Dead
            } else {
                JobOutcome::Running
            }
        }
    }
}
