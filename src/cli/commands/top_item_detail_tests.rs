//! The item detail texts' tests (M52 09d2): pure builders over the
//! snapshot, so no HOME and no daemon.

use chrono::FixedOffset;

use super::super::item_detail::*;
use super::super::{JobOutcome, JobRow, Liveness, TopRunRow};
use crate::ipc::AlertBadge;

/// A fixed +00:00 zone so the rendered times pin.
fn offset() -> FixedOffset {
    FixedOffset::east_opt(0).expect("offset 0")
}

fn badge(name: &str, fingerprint: &str) -> AlertBadge {
    AlertBadge {
        fingerprint: fingerprint.to_string(),
        name: name.to_string(),
        severity: "critical".to_string(),
        first_seen_unix: 1_800_000_000 - 60,
        last_seen_unix: 1_800_000_000 - 10,
    }
}

fn job(name: &str) -> JobRow {
    JobRow {
        name: name.to_string(),
        next_run: None,
        last_error: None,
        history: vec![JobOutcome::Ok],
    }
}

fn run(id: &str, subject: &str) -> TopRunRow {
    TopRunRow {
        id: id.to_string(),
        kind: "scheduled".to_string(),
        subject: subject.to_string(),
        state: "running".to_string(),
        turns: 1,
        age_s: 30,
        liveness: Liveness::Live,
    }
}

fn chat_row(session: &str) -> crate::ipc::ChatRow {
    crate::ipc::ChatRow {
        session: session.to_string(),
        model: "glm-5".to_string(),
        turn: 3,
        name: Some("ops".to_string()),
        prompt_tokens: 1_000,
        context_window: 100_000,
        cost_usd: 0.25,
        has_untracked: false,
        busy: true,
        attached: false,
        started_unix: 1_800_000_000 - 300,
        shells: 1,
        background: 2,
        sandboxes: 0,
        approvals: crate::ipc::ApprovalState::default(),
    }
}

#[test]
fn the_item_details_name_their_facts() {
    let now_unix = 1_800_000_000;

    // The alert: name, severity, fingerprint, first and last seen.
    let alert = badge("DiskFull", "fp-1");
    let text = alert_detail_text_in(&alert, now_unix, offset());
    assert!(text.contains("name: DiskFull"), "{text:?}");
    assert!(text.contains("severity: critical"), "{text:?}");
    assert!(text.contains("fingerprint: fp-1"), "{text:?}");
    assert!(
        text.contains("first seen:") && text.contains("last seen:"),
        "{text:?}"
    );
    assert!(text.contains("(1m ago)"), "{text:?}");

    // The job: overdue, the failed mark spelled out, its own runs only.
    let past: chrono::DateTime<chrono::Utc> = "2026-10-22T00:00:00Z".parse().expect("fixed time");
    let mut job_row = job("weather");
    job_row.next_run = Some(past - chrono::Duration::hours(1));
    job_row.history = vec![JobOutcome::Ok, JobOutcome::Failed];
    job_row.last_error = Some("disk is full".to_string());
    let runs = vec![
        run("r1", "job:weather"),
        run("r2", "job:other"),
        run("r3", "job:weatherX"),
    ];
    let now: chrono::DateTime<chrono::Utc> = "2026-10-22T01:00:00Z".parse().expect("now");
    let text = job_detail_text_in(&job_row, &runs, now, offset());
    assert!(text.contains("overdue 2h"), "{text:?}");
    assert!(text.contains("failed"), "{text:?}");
    assert!(text.contains("last error: disk is full"), "{text:?}");
    assert!(text.contains("r1 running (30s ago)"), "{text:?}");
    assert!(
        !text.contains("r2"),
        "another job's run stays out: {text:?}"
    );
    assert!(
        !text.contains("r3"),
        "a job whose name only starts with this one's stays out: {text:?}"
    );

    // The chat: model and the resume line.
    let text = chat_detail_text_in(&chat_row("abcdefabcdefabcd"), now_unix, offset());
    assert!(text.contains("model: glm-5"), "{text:?}");
    assert!(
        text.contains("daemoneye chat --resume abcdefabcdefabcd"),
        "{text:?}"
    );
    assert!(text.contains("context: 1000 of 100000 tokens"), "{text:?}");
    assert!(text.contains("state: busy"), "{text:?}");

    // A name carrying an ESC byte comes out with no raw ESC.
    let alert = badge("\u{1b}[31mEvil", "fp-2");
    let text = alert_detail_text_in(&alert, now_unix, offset());
    assert!(
        !text.bytes().any(|b| b == 0x1b),
        "no raw ESC reaches the text: {text:?}"
    );
}
