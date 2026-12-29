//! The pure parts of the executor's step: what rexyMCP is told, and what its
//! answers mean. Nothing here starts a process or reads a file.

use serde_json::Value;

use crate::ai::TokenBreakdown;
use crate::config::{ModelEntry, RepoConfig, generate_rexymcp_toml};
use crate::factory::ledger::DispatchStatus;

#[cfg(test)]
#[path = "executor_tests.rs"]
mod tests;

/// What `get_run_status` said of a run.
#[derive(Debug, Clone, PartialEq)]
pub enum Poll {
    Running,
    /// The run ended, with rexyMCP's `PhaseResult`.
    Done(Value),
    /// There is no result and there will be none.
    Gone(String),
}

/// Reads an answer of `get_run_status`.
pub fn read_poll(answer: &Value) -> Poll {
    let text = |key: &str| answer.get(key).and_then(Value::as_str);
    match text("state") {
        Some("running") => Poll::Running,
        Some("done") => match answer.get("result") {
            Some(result) if result.is_object() => Poll::Done(result.clone()),
            _ => Poll::Gone("rexyMCP says the run is done but gives no result".to_string()),
        },
        Some("failed") => Poll::Gone(format!(
            "rexyMCP could not run the phase: {}",
            text("error").unwrap_or("it gives no reason")
        )),
        _ => Poll::Gone("rexyMCP does not know the run any more".to_string()),
    }
}

/// How an executor's run ended.
#[derive(Debug, Clone, PartialEq)]
pub enum RunEnd {
    Ended(DispatchStatus),
    /// The endpoint, the process or the connection failed, not the work.
    Infra(String),
}

/// The end a `PhaseResult` tells of. A run the driver stopped
/// ended as `stopped` says, which rexyMCP only knows as a cancel.
pub fn run_end(result: &Value, stopped: Option<DispatchStatus>) -> RunEnd {
    let status = result.get("status").cloned().unwrap_or_default();
    match serde_json::from_value(status.clone()) {
        Ok(DispatchStatus::Cancelled) => {
            RunEnd::Ended(stopped.unwrap_or(DispatchStatus::Cancelled))
        }
        Ok(DispatchStatus::HardFail) => {
            match result.pointer("/briefing/current_blocker/HardFail/BackendError/message") {
                Some(message) => RunEnd::Infra(format!(
                    "the executor's model could not be reached: {}",
                    message.as_str().unwrap_or("no reason given")
                )),
                None => RunEnd::Ended(DispatchStatus::HardFail),
            }
        }
        Ok(status) => RunEnd::Ended(status),
        Err(_) => RunEnd::Infra(format!("rexyMCP ended the run with the status {status}")),
    }
}

/// What the executor is told when a phase comes back to it: from the architect
/// when `sent_back`, else from the driver, for gates that failed. `last_gates`
/// is the phase's newest gate run. Its summary is quoted, so no line of it
/// reads as a task of the phase.
pub fn guidance(last_gates: Option<(bool, String)>, sent_back: bool) -> String {
    let decided = if sent_back {
        "The architect looked at the last attempt and sent the phase back to you. Its entry at the \
         end of the phase doc's Update Log says what is left to do. Do that first.\n\n"
    } else {
        ""
    };
    let why = match last_gates {
        Some((false, summary)) => {
            let quoted: Vec<String> = summary.lines().map(|l| format!("> {l}")).collect();
            format!(
                "The project's gates failed on the last attempt. Fix the cause. They said:\n\n{}",
                quoted.join("\n")
            )
        }
        Some((true, _)) => "The gates passed on the last attempt and it was then reviewed. The \
             review is an entry of the phase doc's Update Log. When it was bounced, fix each of \
             its findings."
            .to_string(),
        None => "An earlier attempt ended before its work was checked.".to_string(),
    };
    format!(
        "{decided}{why}\n\nWhat is kept of the earlier attempts is committed on this branch. The phase doc \
         may have changed since, so go by it as it is now."
    )
}

/// The run's token totals so far, from the text of rexyMCP's session log or
/// its end. Each `metrics` record holds the totals, so the last one counts.
pub fn last_usage(log: &str) -> Option<TokenBreakdown> {
    log.lines().rev().find_map(|line| {
        // Most lines are something else, and some are long.
        if !line.contains("\"metrics\"") {
            return None;
        }
        let record: Value = serde_json::from_str(line).ok()?;
        let event = record.get("event")?;
        if event.get("event_type")?.as_str()? != "metrics" {
            return None;
        }
        serde_json::from_value(event.clone()).ok()
    })
}

/// The `rexymcp.toml` of one run, with the model's API key when it has one.
pub fn executor_config(repo: &RepoConfig, run: &str, entry: &ModelEntry) -> Result<String, String> {
    let project = repo.project_id.as_deref().unwrap_or(run);
    let text = generate_rexymcp_toml(repo, project, entry).map_err(|e| e.join("; "))?;
    let key = entry.resolve_api_key();
    if key.trim().is_empty() {
        return Ok(text);
    }
    let cannot = |e: String| format!("the executor's configuration cannot be written: {e}");
    let mut table: toml::Table = text.parse().map_err(|_| cannot("not TOML".into()))?;
    table
        .get_mut("executor")
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| cannot("no [executor]".into()))?
        .insert("api_key".into(), key.into());
    toml::to_string(&table).map_err(|_| cannot("no text for it".into()))
}
