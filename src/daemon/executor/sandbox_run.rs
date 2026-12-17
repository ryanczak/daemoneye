//! Run one command now, inside a sandbox built from a named profile (M50
//! 04a, issue #37). The engine behind phase 04b's `run_sandbox` tool.

use std::time::Duration;

use crate::shell::{RUN_SANDBOX_MAX_SECS, SbxRunner};

use crate::daemon::executor::ghost_sandbox::{self, SandboxState};
use crate::daemon::executor::sbx;
use crate::daemon::executor::sbx_lifecycle::Teardown;
use crate::daemon::executor::sbx_trial;
use crate::daemon::executor::shell_sandbox::sandbox_shell_refusal;

/// How much of one output stream a report keeps: the tail, masked.
const OUTPUT_TAIL_BYTES: usize = 8192;

/// The answer about one sandbox run: what ran, in which sandbox, what came
/// out, what the egress log blocked, what the command's stderr said was
/// missing, and how the sandbox was torn down.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxRunReport {
    pub profile: String,
    pub command: String,
    pub sandbox: Option<String>,
    pub refused: Option<String>,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub timeout_secs: u64,
    pub stdout: String,
    pub stderr: String,
    pub blocked: Vec<sbx::EgressEntry>,
    pub missing_commands: Vec<String>,
    pub missing_paths: Vec<String>,
    pub teardown: Option<Teardown>,
}

impl SandboxRunReport {
    /// The operator-facing lines, in the report's own order. The command is
    /// masked, so a secret on the command line never reaches the chat pane
    /// or the log.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "Sandbox run (profile {}): {}\n",
            self.profile,
            crate::ai::mask_sensitive(&self.command)
        ));
        if let Some(sandbox) = &self.sandbox {
            out.push_str(&format!("sandbox: {sandbox}\n"));
        }
        if let Some(refused) = &self.refused {
            out.push_str(&format!("result: not run — {refused}\n"));
        } else if self.timed_out {
            out.push_str(&format!(
                "result: timed out after {} s\n",
                self.timeout_secs
            ));
        } else {
            out.push_str(&format!(
                "result: exit {}\n",
                self.exit_code.map_or("?".to_string(), |n| n.to_string())
            ));
        }
        // `teardown` is set only once the create succeeded: a failed create
        // read no egress log, so it states no blocked hosts.
        if self.teardown.is_some() {
            if self.blocked.is_empty() {
                out.push_str("blocked hosts: none\n");
            } else {
                let list = self
                    .blocked
                    .iter()
                    .map(|e| format!("{} ({})", e.host, e.count_since))
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!("blocked hosts: {list}\n"));
            }
        }
        if !self.missing_commands.is_empty() {
            out.push_str(&format!(
                "missing commands: {}\n",
                self.missing_commands.join(", ")
            ));
        }
        if !self.missing_paths.is_empty() {
            out.push_str(&format!(
                "missing paths: {}\n",
                self.missing_paths.join(", ")
            ));
        }
        match &self.teardown {
            Some(Teardown::Removed) => out.push_str("teardown: removed\n"),
            Some(Teardown::StoppedOnly { rm_error }) => {
                out.push_str(&format!("teardown: stopped only ({rm_error})\n"))
            }
            Some(Teardown::Failed { error }) => {
                out.push_str(&format!("teardown: failed ({error})\n"))
            }
            Some(Teardown::Kept) => out.push_str("teardown: kept\n"),
            None => {}
        }
        if !self.stdout.is_empty() {
            out.push_str(&format!("stdout:\n{}\n", self.stdout));
        }
        if !self.stderr.is_empty() {
            out.push_str(&format!("stderr:\n{}\n", self.stderr));
        }
        out
    }
}

/// Run one command in a fresh sandbox built from `profile`. Refuses an
/// unusable profile before any `sbx` call; mints a fresh `de-run-<hex>`
/// sandbox through the ordinary [`ghost_sandbox::ensure_sandbox`] path; runs
/// `bash -c <command>` under `timeout_secs` (clamped to
/// `1..=RUN_SANDBOX_MAX_SECS`); reads the egress log; and tears the sandbox
/// down on every path after the create.
pub async fn run_in_sandbox(
    sandboxes: &SandboxState,
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    profile: &str,
    command: &str,
    timeout_secs: u64,
) -> SandboxRunReport {
    let timeout_secs = timeout_secs.clamp(1, RUN_SANDBOX_MAX_SECS);
    let mut report = SandboxRunReport {
        profile: profile.to_string(),
        command: command.to_string(),
        timeout_secs,
        ..Default::default()
    };
    if let Some(refusal) = sandbox_shell_refusal(cfg, profile, None) {
        report.refused = Some(refusal);
        return report;
    }
    let hex: String = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let name = sbx::sandbox_name(sbx::SandboxKind::Run, &hex);
    report.sandbox = Some(name.clone());
    if let Err(e) = ghost_sandbox::ensure_sandbox(
        sandboxes,
        run,
        cfg,
        sbx::SandboxKind::Run,
        &hex,
        Some(profile),
        None,
    )
    .await
    {
        report.refused = Some(e);
        return report;
    }
    let executed = tokio::time::timeout(
        Duration::from_secs(timeout_secs),
        run(sbx::command_exec_args(
            &name,
            &["bash", "-c", command],
            &crate::shell::sbx::ExecOpts::for_profile_name(cfg, Some(profile)),
        )),
    )
    .await;
    match executed {
        Err(_elapsed) => {
            report.timed_out = true;
            report.exit_code = None;
        }
        Ok(executed) => {
            // Only the engine's own timeout makes a run `timed_out`: a
            // runner answer with no code (a spawn error, a signal) keeps its
            // stderr, which says why.
            report.exit_code = executed.code;
            report.stdout = sbx_trial::tail(
                &crate::ai::mask_sensitive(&executed.stdout),
                OUTPUT_TAIL_BYTES,
            );
            report.stderr = sbx_trial::tail(
                &crate::ai::mask_sensitive(&executed.stderr),
                OUTPUT_TAIL_BYTES,
            );
            report.missing_commands = sbx_trial::missing_commands(&report.stderr);
            report.missing_paths = sbx_trial::missing_paths(&report.stderr);
        }
    }
    if let Some(audit) = ghost_sandbox::record_egress(sandboxes, run, &name).await {
        report.blocked = audit.blocked;
    }
    report.teardown = Some(ghost_sandbox::forget_and_teardown(sandboxes, run, &name).await);
    report
}

#[cfg(test)]
#[path = "sandbox_run_tests.rs"]
mod tests;
