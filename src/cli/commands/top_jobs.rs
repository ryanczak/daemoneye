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
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SpendPanel {
    /// 24 buckets of cost in USD, index 0 = 00:00–01:00 local.
    pub by_hour: [f64; 24],
    /// Cost per kind, largest first.
    pub by_kind: Vec<(String, f64)>,
}

/// Fold today's `ai_cost` events into the Spend panel. `offset` is the
/// viewer's local zone: the hour buckets follow it, so the fold does not
/// depend on the machine's zone. A malformed or cost-less line counts zero.
pub fn spend_panel_in<Tz: chrono::TimeZone>(events: &[serde_json::Value], zone: &Tz) -> SpendPanel {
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
            let hour = ts.with_timezone(zone).hour() as usize;
            by_hour[hour] += cost;
        }
        let kind = spend_kind(value);
        if cost != 0.0 {
            match by_kind.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, total)) => *total += cost,
                None => by_kind.push((kind, cost)),
            }
        }
    }
    by_kind.sort_by(|a, b| b.1.total_cmp(&a.1));
    SpendPanel { by_hour, by_kind }
}

/// [`spend_panel_in`] in the process's local zone.
pub fn spend_panel(events: &[serde_json::Value]) -> SpendPanel {
    spend_panel_in(events, &Local)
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
        .filter(|a| !a.is_empty() && *a != "-")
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
pub fn failure_rows_in(
    runs: &[CachedRunRow],
    now_local: DateTime<FixedOffset>,
    in_flight: Option<&[String]>,
) -> Vec<FailureRow> {
    let (day_start, _) = crate::daemon::spend::local_day_bounds_in(now_local);
    let now = now_local.with_timezone(&Utc);
    let mut rows: Vec<(DateTime<Utc>, FailureRow)> = Vec::new();
    for run in runs {
        let started = match run.started {
            Some(s) if s >= day_start => s,
            _ => continue,
        };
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
                let dead = super::liveness(true, run.modified, now, in_flight, run.id.as_str())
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
        rows.push((started, row));
    }
    rows.sort_by_key(|(started, _)| std::cmp::Reverse(*started));
    rows.into_iter()
        .take(MAX_FAILURE_ROWS)
        .map(|(_, row)| row)
        .collect()
}

/// [`failure_rows_in`] at the process's local zone, now.
pub fn failure_rows(runs: &[CachedRunRow], in_flight: Option<&[String]>) -> Vec<FailureRow> {
    failure_rows_in(
        runs,
        Utc::now().with_timezone(&Local).fixed_offset(),
        in_flight,
    )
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
/// `in_flight` is the daemon's runs in flight, for the dead-run rule.
pub fn job_rows(runs: &[CachedRunRow], in_flight: Option<&[String]>) -> Vec<JobRow> {
    let now = Utc::now();
    let history_for = |job_name: &str| job_history(runs, job_name, now, in_flight);
    let mut rows: Vec<JobRow> = load_jobs_readonly()
        .into_iter()
        .filter(|job| job.status != crate::scheduler::JobStatus::Cancelled)
        .map(|job| {
            let history = history_for(&job.name);
            JobRow {
                next_run: next_run_of(&job),
                last_error: last_error_of(&job),
                name: job.name,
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

/// A job's next run. A one-shot that has fired (no longer pending or
/// running) has none, though its `at` stays in the store; neither has a
/// job failed for good (`Failed`, whose stored `next_run` is frozen).
fn next_run_of(job: &crate::scheduler::ScheduledJob) -> Option<DateTime<Utc>> {
    use crate::scheduler::{JobStatus, ScheduleKind};
    match (&job.kind, &job.status) {
        (_, JobStatus::Failed(_)) => None,
        (ScheduleKind::Once { .. }, JobStatus::Pending | JobStatus::Running) => job.kind.next_run(),
        (ScheduleKind::Once { .. }, _) => None,
        _ => job.kind.next_run(),
    }
}

/// A job's last error: the store's `last_error` (a recurring job's failed
/// run), else the message a `Failed` status carries (a one-shot's failure
/// or a terminal refusal, which leave `last_error` empty).
fn last_error_of(job: &crate::scheduler::ScheduledJob) -> Option<String> {
    job.last_error.clone().or_else(|| match &job.status {
        crate::scheduler::JobStatus::Failed(message) => Some(message.clone()),
        _ => None,
    })
}

/// One job's last [`HISTORY_LEN`] run outcomes, oldest first. The job's
/// runs are the cached `RunKind::Scheduled` runs whose `job` is the job's
/// name; a run the cache holds as running and the liveness rule calls dead
/// (at `now`, against the daemon's `in_flight`) is `Dead`.
fn job_history(
    runs: &[CachedRunRow],
    job_name: &str,
    now: DateTime<Utc>,
    in_flight: Option<&[String]>,
) -> Vec<JobOutcome> {
    let mut started: Vec<(Option<DateTime<Utc>>, JobOutcome)> = runs
        .iter()
        .filter(|run| matches!(&run.kind, crate::daemon::run::RunKind::Scheduled { job } if job == job_name))
        .map(|run| (run.started, outcome_of(run, now, in_flight)))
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
fn outcome_of(run: &CachedRunRow, now: DateTime<Utc>, in_flight: Option<&[String]>) -> JobOutcome {
    match &run.state {
        crate::daemon::run::RunState::Complete => JobOutcome::Ok,
        crate::daemon::run::RunState::HardFail(_)
        | crate::daemon::run::RunState::BudgetExceeded(_) => JobOutcome::Failed,
        crate::daemon::run::RunState::Cancelled { .. } => JobOutcome::Cancelled,
        crate::daemon::run::RunState::Running => {
            if super::liveness(true, run.modified, now, in_flight, run.id.as_str())
                == super::Liveness::Dead
            {
                JobOutcome::Dead
            } else {
                JobOutcome::Running
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::run::RunId;
    use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};

    /// An `ai_cost` event value with a fixed `ts` and the given cost fields.
    fn cost_event(
        ts: &str,
        session: &str,
        agent: &str,
        ghost: bool,
        cost: f64,
    ) -> serde_json::Value {
        serde_json::json!({
            "ts": ts,
            "event": "ai_cost",
            "session_id": session,
            "agent_name": agent,
            "is_ghost": ghost,
            "cost": {"total_cost_usd": cost},
        })
    }

    #[test]
    fn spend_folds_by_hour_and_kind() {
        // -08:00, so a UTC bucket would be eight hours off.
        let offset = chrono::FixedOffset::west_opt(8 * 3600).expect("offset -8");
        let events = vec![
            cost_event("2026-12-01T09:10:00Z", "s1", "-", false, 0.10),
            cost_event("2026-12-01T09:40:00Z", "-", "-", true, 0.20),
            cost_event("2026-12-01T13:05:00Z", "-", "watchdog", false, 0.05),
            cost_event("2026-12-01T14:00:00Z", "s1", "-", false, 0.0),
            serde_json::json!({"ts": "2026-12-01T10:00:00Z", "event": "ai_cost"}),
            serde_json::json!({"ts": "2026-12-01T10:00:00Z", "event": "daemon_stop"}),
        ];
        let spend = spend_panel_in(&events, &offset);
        assert!(
            (spend.by_hour[1] - 0.30).abs() < 1e-9,
            "09:10Z and 09:40Z are 01:xx local: {:?}",
            spend.by_hour
        );
        assert!(
            (spend.by_hour[5] - 0.05).abs() < 1e-9,
            "13:05Z is 05:05 local"
        );
        let rest: f64 = spend
            .by_hour
            .iter()
            .enumerate()
            .filter(|(h, _)| *h != 1 && *h != 5)
            .map(|(_, c)| *c)
            .sum();
        assert!(rest.abs() < 1e-9, "every other bucket holds 0: {rest}");
        assert_eq!(
            spend.by_kind,
            vec![
                ("ghost".to_string(), 0.20),
                ("chat".to_string(), 0.10),
                ("watchdog".to_string(), 0.05),
            ],
            "by_kind is largest first: {:?}",
            spend.by_kind
        );
    }

    /// A cached run with the given kind, state, start instant and mtime.
    fn cached(
        id: &crate::daemon::run::RunId,
        kind: crate::daemon::run::RunKind,
        state: crate::daemon::run::RunState,
        started: DateTime<Utc>,
        modified: Option<DateTime<Utc>>,
    ) -> CachedRunRow {
        CachedRunRow {
            id: id.clone(),
            kind,
            state,
            turns: 1,
            started: Some(started),
            modified,
        }
    }

    fn blocker_briefing(blocker: &str) -> crate::daemon::run::Briefing {
        crate::daemon::run::Briefing::new(
            "the run's goal".to_string(),
            None,
            Vec::new(),
            Vec::new(),
            Some(blocker.to_string()),
            None,
        )
    }

    #[test]
    fn failures_list_todays_failed_and_dead_runs() {
        let now: DateTime<Utc> = "2026-12-01T15:00:00Z".parse().expect("fixed now");
        let offset = chrono::FixedOffset::east_opt(0).expect("offset 0");
        let today = "2026-12-01T10:00:00Z".parse().expect("today start");
        let yesterday = "2026-11-30T10:00:00Z".parse().expect("yesterday");
        let hard = fresh_run_id();
        let complete = fresh_run_id();
        let dead = fresh_run_id();
        let old = fresh_run_id();
        let runs = vec![
            cached(
                &hard,
                crate::daemon::run::RunKind::Scheduled { job: "j".into() },
                crate::daemon::run::RunState::HardFail(blocker_briefing("disk full")),
                today,
                Some(today),
            ),
            cached(
                &complete,
                crate::daemon::run::RunKind::Chat {
                    session: "s".into(),
                },
                crate::daemon::run::RunState::Complete,
                today,
                Some(today),
            ),
            // Running, the daemon answered (no ids held) and the log is
            // quiet past the 10 s grace: dead.
            cached(
                &dead,
                crate::daemon::run::RunKind::Ghost {
                    runbook: "r".into(),
                    trigger: "t".into(),
                },
                crate::daemon::run::RunState::Running,
                "2026-12-01T11:00:00Z".parse().expect("later today"),
                Some("2026-12-01T14:59:30Z".parse().expect("quiet")),
            ),
            cached(
                &old,
                crate::daemon::run::RunKind::Scheduled { job: "j".into() },
                crate::daemon::run::RunState::HardFail(blocker_briefing("gone")),
                yesterday,
                Some(yesterday),
            ),
        ];
        let rows = failure_rows_in(&runs, now.with_timezone(&offset), Some(&[]));
        assert_eq!(rows.len(), 2, "dead and today's hard-fail only: {rows:?}");
        assert_eq!(
            rows[0].id,
            dead.as_str(),
            "the dead run started later, so it comes first: {rows:?}"
        );
        assert_eq!(rows[0].outcome, "dead");
        assert_eq!(rows[1].id, hard.as_str());
        assert_eq!(rows[1].outcome, "hard-fail");
        assert_eq!(rows[1].summary.as_deref(), Some("disk full"));
        assert_eq!(rows[1].subject, "job:j");
    }

    #[test]
    fn a_jobs_history_is_its_last_eight_runs() {
        let base: DateTime<Utc> = "2026-12-01T00:00:00Z".parse().expect("base");
        let mut runs: Vec<CachedRunRow> = Vec::new();
        let state = |i: usize| match i {
            7 => crate::daemon::run::RunState::HardFail(blocker_briefing("boom")),
            _ => crate::daemon::run::RunState::Complete,
        };
        for i in 0..10 {
            let id = RunId::parse(&format!("a{i:015x}")).expect("valid id");
            runs.push(cached(
                &id,
                crate::daemon::run::RunKind::Scheduled {
                    job: "nightly".into(),
                },
                state(i),
                base + chrono::Duration::minutes(i as i64),
                Some(base),
            ));
        }
        // Another job's run is not in nightly's history.
        let other = RunId::parse("b000000000000001").expect("valid id");
        runs.push(cached(
            &other,
            crate::daemon::run::RunKind::Scheduled {
                job: "other".into(),
            },
            crate::daemon::run::RunState::HardFail(blocker_briefing("x")),
            base,
            Some(base),
        ));
        // A running run the daemon does not hold, quiet past the grace, is
        // dead; one it holds is running.
        let now = base + chrono::Duration::hours(1);
        let dead = RunId::parse("c000000000000001").expect("valid id");
        let live = RunId::parse("c000000000000002").expect("valid id");
        for id in [&dead, &live] {
            runs.push(cached(
                id,
                crate::daemon::run::RunKind::Scheduled {
                    job: "hourly".into(),
                },
                crate::daemon::run::RunState::Running,
                base,
                Some(base),
            ));
        }
        let held = [live.as_str().to_string()];
        let mut hourly = job_history(&runs, "hourly", now, Some(&held));
        hourly.sort_by_key(|o| *o == JobOutcome::Running);
        assert_eq!(hourly, vec![JobOutcome::Dead, JobOutcome::Running]);

        let history = job_history(&runs, "nightly", now, Some(&held));
        assert_eq!(history.len(), 8, "exactly eight, oldest first: {history:?}");
        assert_eq!(
            &history[4..],
            [
                JobOutcome::Ok,
                JobOutcome::Failed,
                JobOutcome::Ok,
                JobOutcome::Ok,
            ],
            "the history ends Ok, Failed, Ok, Ok: {history:?}"
        );
        assert_eq!(
            history[..4],
            [
                JobOutcome::Ok,
                JobOutcome::Ok,
                JobOutcome::Ok,
                JobOutcome::Ok
            ],
            "the first four of the kept eight are the older completes: {history:?}"
        );
        let other_history = job_history(&runs, "other", now, Some(&held));
        assert_eq!(other_history, vec![JobOutcome::Failed]);
    }

    #[test]
    fn jobs_come_from_the_store_without_writing_it() {
        let _guard = HomeGuard::new();
        crate::config::Config::ensure_dirs().ok();
        let path = crate::config::Config::schedules_path();
        let next: DateTime<Utc> = "2026-12-01T08:00:00Z".parse().expect("next run");
        let cron = serde_json::json!([{
            "id": "11111111-1111-1111-1111-111111111111",
            "name": "nightly",
            "kind": {"type": "Cron", "expression": "0 8 * * *", "next_run": next},
            "action": {"type": "Alert"},
            "runbook": null,
            "status": "Pending",
            "created_at": "2026-11-30T00:00:00Z",
            "last_run": null,
            "last_error": null,
            "sandbox": "inherit",
        }, {
            "id": "22222222-2222-2222-2222-222222222222",
            "name": "gone",
            "kind": {"type": "Every", "interval_secs": 60, "next_run": next},
            "action": {"type": "Alert"},
            "runbook": null,
            "status": "Cancelled",
            "created_at": "2026-11-30T00:00:00Z",
            "last_run": null,
            "last_error": null,
            "sandbox": "inherit",
        }, {
            "id": "44444444-4444-4444-4444-444444444444",
            "name": "broken",
            "kind": {"type": "Cron", "expression": "0 7 * * *", "next_run": "2026-11-01T07:00:00Z"},
            "action": {"type": "Alert"},
            "runbook": null,
            "status": {"Failed": "unknown zone"},
            "created_at": "2026-10-30T00:00:00Z",
            "last_run": null,
            "last_error": null,
            "sandbox": "inherit",
        }, {
            "id": "33333333-3333-3333-3333-333333333333",
            "name": "done-once",
            "kind": {"type": "Once", "at": "2026-11-30T08:00:00Z"},
            "action": {"type": "Alert"},
            "runbook": null,
            "status": "Succeeded",
            "created_at": "2026-11-29T00:00:00Z",
            "last_run": "2026-11-30T08:00:00Z",
            "last_error": null,
            "sandbox": "inherit",
        }]);
        std::fs::write(&path, serde_json::to_string_pretty(&cron).expect("json"))
            .expect("write the store");
        let before = std::fs::read(&path).expect("read the store");
        let meta_before = std::fs::metadata(&path).expect("stat the store");

        let rows = job_rows(&[], None);

        let after = std::fs::read(&path).expect("read the store after");
        let meta_after = std::fs::metadata(&path).expect("stat the store after");
        assert_eq!(before, after, "the store's bytes are untouched");
        assert_eq!(
            meta_before.modified().ok(),
            meta_after.modified().ok(),
            "the store's mtime is untouched"
        );
        assert_eq!(rows.len(), 3, "the cancelled job has no row: {rows:?}");
        assert_eq!(rows[0].name, "nightly", "the cron job comes first");
        assert_eq!(rows[0].next_run, Some(next));
        let names: Vec<&str> = rows[1..].iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            ["broken", "done-once"],
            "jobs with no next run come last, by name"
        );
        assert_eq!(rows[1].next_run, None, "a failed job has no next run");
        assert_eq!(
            rows[1].last_error.as_deref(),
            Some("unknown zone"),
            "the Failed status's message is the last error"
        );
        assert_eq!(
            rows[2].next_run, None,
            "a finished one-shot has no next run"
        );
        assert!(rows[2].history.is_empty());
    }
}
