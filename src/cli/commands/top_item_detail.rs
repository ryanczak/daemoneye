//! `top`'s item detail texts (M52 09d2): the pure builders behind Enter on
//! an alert, a job or a chat. A run's detail stays in `top_detail.rs` — it
//! reads the disk. These read only the snapshot, so a refresh rebuilds an
//! open detail without a disk read. Every outside text goes through the
//! same `escape_controls` pass the section builders apply, so no control
//! byte reaches the terminal.

use chrono::{DateTime, Local, Utc};

use super::JobOutcome;
use crate::ipc::AlertBadge;
use crate::ipc::ChatRow;

/// One text's first line with its control characters escaped: a detail is
/// one column of screen lines, so a multi-line value keeps only its first.
fn one_line(s: &str) -> String {
    crate::cli::render::escape_controls(s.lines().next().unwrap_or_default())
}

/// An age as `45s`, `3m`, `2h`, `5d` — the page's words.
fn age_str(secs: i64) -> String {
    crate::cli::commands::top::format_age(secs)
}

/// A time with its age: `09:12:00 (3m ago)`. Pure in `offset`, so the tests
/// pin the zone.
fn seen_at(ts: u64, now_unix: i64, offset: chrono::FixedOffset) -> String {
    let dt: Option<DateTime<Utc>> = DateTime::from_timestamp(ts as i64, 0);
    match dt {
        Some(dt) => format!(
            "{} ({} ago)",
            dt.with_timezone(&offset).format("%H:%M:%S"),
            age_str((now_unix - ts as i64).max(0))
        ),
        None => "-".to_string(),
    }
}

/// The alert detail text: the name, the severity, the fingerprint, and the
/// first and last seen times, each as a local time with its age.
pub fn alert_detail_text_in(
    alert: &AlertBadge,
    now_unix: i64,
    offset: chrono::FixedOffset,
) -> String {
    [
        format!("name: {}", one_line(&alert.name)),
        format!("severity: {}", one_line(&alert.severity)),
        format!("fingerprint: {}", one_line(&alert.fingerprint)),
        format!(
            "first seen: {}",
            seen_at(alert.first_seen_unix, now_unix, offset)
        ),
        format!(
            "last seen: {}",
            seen_at(alert.last_seen_unix, now_unix, offset)
        ),
    ]
    .join("\n")
}

/// [`alert_detail_text_in`] in the process's local zone.
pub fn alert_detail_text(alert: &AlertBadge, now_unix: i64) -> String {
    alert_detail_text_in(alert, now_unix, *Local::now().offset())
}

/// A job history mark spelled out.
fn outcome_word(outcome: JobOutcome) -> &'static str {
    match outcome {
        JobOutcome::Ok => "ok",
        JobOutcome::Failed => "failed",
        JobOutcome::Cancelled => "cancelled",
        JobOutcome::Running => "running",
        JobOutcome::Dead => "dead",
    }
}

/// The job detail text: the name, the next run (or `overdue <age>`), the
/// last error, the history marks oldest first spelled out, then the day's
/// runs of the job — the snapshot's runs whose subject is `job:<name>` —
/// one line each: id, state and age. Pure in `now` and the zone.
pub fn job_detail_text_in(
    job: &super::JobRow,
    runs: &[super::TopRunRow],
    now: DateTime<Utc>,
    offset: chrono::FixedOffset,
) -> String {
    let mut lines = vec![format!("name: {}", one_line(&job.name))];
    match job.next_run {
        Some(next) if next < now => {
            lines.push(format!(
                "next run: overdue {}",
                age_str(now.signed_duration_since(next).num_seconds())
            ));
        }
        Some(next) => {
            let local = next.with_timezone(&offset).format("%H:%M:%S");
            lines.push(format!(
                "next run: {local} (in {})",
                age_str(next.signed_duration_since(now).num_seconds())
            ));
        }
        None => lines.push("next run: -".to_string()),
    }
    match &job.last_error {
        Some(error) => lines.push(format!("last error: {}", one_line(error))),
        None => lines.push("last error: -".to_string()),
    }
    if job.history.is_empty() {
        lines.push("history: -".to_string());
    } else {
        let marks: Vec<String> = job
            .history
            .iter()
            .map(|o| outcome_word(*o).to_string())
            .collect();
        lines.push(format!("history: {}", marks.join(" ")));
    }
    let subject = format!("job:{}", job.name);
    let days: Vec<&super::TopRunRow> = runs.iter().filter(|r| r.subject == subject).collect();
    if days.is_empty() {
        lines.push("runs today: none".to_string());
    } else {
        lines.push("runs today:".to_string());
        for run in days {
            lines.push(format!(
                "  {} {} ({} ago)",
                one_line(&run.id),
                one_line(&run.state),
                age_str(run.age_s.max(0))
            ));
        }
    }
    lines.join("\n")
}

/// [`job_detail_text_in`] in the process's local zone.
pub fn job_detail_text(
    job: &super::JobRow,
    runs: &[super::TopRunRow],
    now: DateTime<Utc>,
) -> String {
    job_detail_text_in(job, runs, now, *Local::now().offset())
}

/// The chat detail text: the session id and name, the model, the turn, the
/// cost, the context (prompt tokens over the window), busy or idle,
/// attached or not, the shell, background and sandbox counts, the start
/// time, and the resume line. Pure in `now_unix` and the zone.
pub fn chat_detail_text_in(chat: &ChatRow, now_unix: i64, offset: chrono::FixedOffset) -> String {
    let mut lines = vec![
        format!("session: {}", one_line(&chat.session)),
        format!(
            "name: {}",
            chat.name
                .as_deref()
                .map(one_line)
                .unwrap_or_else(|| "-".to_string())
        ),
        format!("model: {}", one_line(&chat.model)),
        format!("turn: {}", chat.turn),
        format!("cost: ${:.4}", chat.cost_usd),
        format!(
            "context: {} of {} tokens",
            chat.prompt_tokens, chat.context_window
        ),
        format!("state: {}", if chat.busy { "busy" } else { "idle" }),
        format!("attached: {}", if chat.attached { "yes" } else { "no" }),
        format!(
            "shells: {} · background: {} · sandboxes: {}",
            chat.shells, chat.background, chat.sandboxes
        ),
    ];
    let started: Option<DateTime<Utc>> = DateTime::from_timestamp(chat.started_unix as i64, 0);
    match started {
        Some(dt) => lines.push(format!(
            "started: {} ({} ago)",
            dt.with_timezone(&offset).format("%H:%M:%S"),
            age_str((now_unix - chat.started_unix as i64).max(0))
        )),
        None => lines.push("started: -".to_string()),
    }
    lines.push(format!(
        "resume: daemoneye chat --resume {}",
        one_line(&chat.session)
    ));
    lines.join("\n")
}

/// [`chat_detail_text_in`] in the process's local zone.
pub fn chat_detail_text(chat: &ChatRow, now_unix: i64) -> String {
    chat_detail_text_in(chat, now_unix, *Local::now().offset())
}

#[cfg(test)]
#[path = "top_item_detail_tests.rs"]
mod tests;
