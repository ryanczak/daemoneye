//! The factory's notice builders: pure functions that make a `Source::Factory`
//! notice for a run event. Publishing is the caller's job, so a builder can
//! never hold a lock.

use crate::bus::{Notice, Severity, Source};
use crate::factory::driver::RunFacts;
use crate::factory::ledger::{FinishReason, ParkGate};

#[cfg(test)]
#[path = "notices_tests.rs"]
mod tests;

/// The title cut: a detail contributes only its first line, at most 120
/// characters.
const TITLE_DETAIL_CHARS: usize = 120;
/// The error cut: an error message is at most this many characters.
const ERROR_CHARS: usize = 500;

/// A run parked: reaches the chat by default.
pub fn park_notice(run: &str, park: &str, gate: ParkGate, detail: &str) -> Notice {
    let gate_text = gate_name(gate);
    let title = format!(
        "[Factory] {run} parked ({gate_text}): {}",
        first_line(detail, TITLE_DETAIL_CHARS)
    );
    Notice::new(Severity::Warning, Source::Factory, "factory_park", title)
        .source_id(run)
        .fingerprint(format!("{run}/{park}"))
        .label("run", run)
        .label("park", park)
        .label("gate", gate_text)
}

/// A run started.
pub fn started_notice(run: &str, facts: &RunFacts) -> Notice {
    Notice::new(
        Severity::Info,
        Source::Factory,
        "factory_started",
        format!("[Factory] {run} started on {}", facts.milestone),
    )
    .source_id(run)
    .fingerprint(format!("{run}/started"))
    .label("run", run)
    .label("milestone", &facts.milestone)
}

/// A run finished.
pub fn finished_notice(run: &str, reason: FinishReason) -> Notice {
    Notice::new(
        Severity::Info,
        Source::Factory,
        "factory_finished",
        format!("[Factory] {run} finished ({})", reason_name(reason)),
    )
    .source_id(run)
    .fingerprint(format!("{run}/finished"))
    .label("run", run)
}

/// A run failed. The error is masked and cut to 500 characters.
pub fn error_notice(run: &str, error: &str) -> Notice {
    Notice::new(
        Severity::Error,
        Source::Factory,
        "factory_error",
        format!(
            "[Factory] {run} failed: {}",
            cut(&crate::ai::mask_sensitive(error), ERROR_CHARS)
        ),
    )
    .source_id(run)
    .fingerprint(format!("{run}/error"))
    .label("run", run)
}

/// The notice as a person reads it: the project's name where the run id was.
/// The labels keep the run.
pub fn for_project(mut notice: Notice, project: &str) -> Notice {
    let run = format!("[Factory] {} ", notice.source_id);
    if let Some(rest) = notice.title.strip_prefix(&run) {
        notice.title = format!("[Factory] {project} {rest}");
    }
    notice.label("project", project)
}

fn gate_name(gate: ParkGate) -> &'static str {
    match gate {
        ParkGate::Boundary => "boundary",
        ParkGate::Ship => "ship",
        ParkGate::Dependency => "dependency",
        ParkGate::ContractDoc => "contract_doc",
        ParkGate::Blocker => "blocker",
        ParkGate::Budget => "budget",
        ParkGate::Quota => "quota",
        ParkGate::Infra => "infra",
    }
}

fn reason_name(reason: FinishReason) -> &'static str {
    match reason {
        FinishReason::Finished => "finished",
        FinishReason::Stopped => "stopped",
    }
}

fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or("");
    cut(line, max)
}

fn cut(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// A later park in a self-resume streak: informational, routed nowhere by
/// default, so it reaches only the journal and `top`.
pub fn retry_notice(run: &str, park: &str, gate: ParkGate, detail: &str, in_secs: u64) -> Notice {
    let gate_text = gate_name(gate);
    let title = format!(
        "[Factory] {run} retrying ({gate_text}) in {in_secs} s: {}",
        first_line(detail, TITLE_DETAIL_CHARS)
    );
    Notice::new(Severity::Info, Source::Factory, "factory_retry", title)
        .source_id(run)
        .fingerprint(format!("{run}/{park}/retry"))
        .label("run", run)
        .label("park", park)
        .label("gate", gate_text)
}
