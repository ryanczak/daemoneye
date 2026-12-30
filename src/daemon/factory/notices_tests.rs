//! The notice builders' tests: the table's fields land where the table says.

use super::*;
use crate::bus::Severity;

#[test]
fn a_park_notice_names_the_run_and_the_gate() {
    let detail = format!("{}x\nsecond line", "d".repeat(500));
    let n = park_notice("20261227-1200-abcd", "park-1", ParkGate::Infra, &detail);
    assert_eq!(n.severity, Severity::Warning, "severity");
    assert_eq!(n.source, Source::Factory, "source");
    assert_eq!(n.name, "factory_park", "name");
    assert_eq!(n.source_id, "20261227-1200-abcd", "source_id");
    assert_eq!(n.fingerprint, "20261227-1200-abcd/park-1", "fingerprint");
    assert_eq!(
        n.title,
        format!(
            "[Factory] 20261227-1200-abcd parked (infra): {}",
            "d".repeat(120)
        ),
        "the title cuts the detail's first line to 120"
    );
    assert_eq!(
        n.labels.get("run").map(String::as_str),
        Some("20261227-1200-abcd")
    );
    assert_eq!(n.labels.get("park").map(String::as_str), Some("park-1"));
    assert_eq!(n.labels.get("gate").map(String::as_str), Some("infra"));
    assert_eq!(n.session, None, "addressed to every session");
}

#[test]
fn a_started_notice_names_the_run_and_the_milestone() {
    let facts = RunFacts {
        repo: "/tmp/repo".to_string(),
        milestone: "M1".to_string(),
        branch: "factory/20261227-1200-abcd".to_string(),
        base_sha: "abc".to_string(),
        goal: None,
    };
    let n = started_notice("20261227-1200-abcd", &facts);
    assert_eq!(n.severity, Severity::Info, "severity");
    assert_eq!(n.name, "factory_started", "name");
    assert_eq!(
        n.title, "[Factory] 20261227-1200-abcd started on M1",
        "title"
    );
    assert_eq!(
        n.labels.get("run").map(String::as_str),
        Some("20261227-1200-abcd")
    );
    assert_eq!(n.labels.get("milestone").map(String::as_str), Some("M1"));
}

#[test]
fn a_finished_notice_names_the_run_and_the_reason() {
    let n = finished_notice("r", FinishReason::Finished);
    assert_eq!(n.severity, Severity::Info, "severity");
    assert_eq!(n.name, "factory_finished", "name");
    assert_eq!(n.title, "[Factory] r finished (finished)", "title");
}

#[test]
fn an_error_notice_masks_and_cuts_the_error() {
    let secret = "sk-ant-api03-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let long = format!("{secret} {}", "e".repeat(600));
    let n = error_notice("r", &long);
    assert_eq!(n.severity, Severity::Error, "severity");
    assert_eq!(n.name, "factory_error", "name");
    assert!(
        !n.title.contains("sk-ant-api03"),
        "the secret is masked: {}",
        n.title
    );
    let cut_error = n.title.trim_start_matches("[Factory] r failed: ");
    assert!(
        cut_error.chars().count() <= 500,
        "the error is cut to 500 chars: {}",
        cut_error.chars().count()
    );
}

#[test]
fn a_retry_notice_is_not_routed_by_default() {
    let n = retry_notice(
        "20261227-1200-abcd",
        "park-2",
        ParkGate::Quota,
        "rate limited\nsee backoff",
        120,
    );
    assert_eq!(n.severity, Severity::Info, "severity");
    assert_eq!(n.source, Source::Factory, "source");
    assert_eq!(n.name, "factory_retry", "name");
    assert_eq!(
        n.title, "[Factory] 20261227-1200-abcd retrying (quota) in 120 s: rate limited",
        "the title cuts the detail's first line to 120"
    );
    assert_eq!(
        n.labels.get("run").map(String::as_str),
        Some("20261227-1200-abcd")
    );
    assert_eq!(n.labels.get("park").map(String::as_str), Some("park-2"));
    assert_eq!(n.labels.get("gate").map(String::as_str), Some("quota"));

    let routes = crate::daemon::notice_sinks::default_routes(Severity::Warning);
    assert!(
        !crate::daemon::notice_sinks::routes_match(&routes.history, &n),
        "the history sink does not take a retry notice"
    );
    assert!(
        !crate::daemon::notice_sinks::routes_match(&routes.chat_notice, &n),
        "the chat-notice sink does not take a retry notice"
    );
}
