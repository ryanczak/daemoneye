//! A factory step's own sandbox: a commit goes in as a git bundle, commands
//! run on a fresh checkout of it, and the gates run there as they do on the
//! host. The person's repository is never mounted, so what git does not hold
//! (an ignored `.env`, a login in `.git/config`) stays on the host. A cloud
//! sandbox works the same way: its name tells every `sbx` call.

// Until the bodies are written (M54 05b1).
#![allow(dead_code)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::config::{RepoConfig, SandboxConfig};
use crate::daemon::executor::ghost_sandbox::SandboxState;
use crate::factory::gates::GateReport;
use crate::shell::SbxRunner;
use crate::shell::sbx::ExecOpts;

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;

/// Runs `$3` in `$HOME/$1` for at most `$2` seconds, then writes `$4` and the
/// exit code as the last line of stderr. Without that line the command never
/// ended: `sbx` or the sandbox failed, not the command. The limit is in the
/// sandbox because a command outlives the `sbx exec` that started it.
const RUN_SCRIPT: &str = r#"cd "$HOME/$1" || exit 125
timeout -k 10 "$2" nice -n 10 sh -c "$3"
printf '\n%s %s\n' "$4" "$?" >&2"#;

/// How a command in a sandbox ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxRun {
    /// The command's own exit code, or `None` when its time ran out.
    pub code: Option<i32>,
    /// Its stdout, then its stderr. Not masked.
    pub output: String,
    pub duration: Duration,
}

/// One sandbox that this daemon made for a factory step.
pub struct FactorySandbox {
    name: String,
    state: Arc<SandboxState>,
    run: SbxRunner,
    /// The user of the profile. A profile's `workdir` is not taken: each
    /// command names its own.
    exec: ExecOpts,
    /// Where `sbx cp` puts a bundle inside the sandbox: `/tmp`, but for tests.
    vm_tmp: String,
}

impl FactorySandbox {
    /// Makes the sandbox of `id` from the profile `profile`, or takes the one
    /// this daemon made before. An error starts with `sandbox unavailable:`.
    pub async fn open(
        _state: &Arc<SandboxState>,
        _run: &SbxRunner,
        _config: &SandboxConfig,
        _id: &str,
        _profile: &str,
    ) -> Result<Self, String> {
        Err("sandbox unavailable: not built yet".to_string())
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Brings `commit` of `repo`'s `branch` in, as a fresh checkout at
    /// `$HOME/<dir>`. The bundle is made under `work` and removed again.
    pub async fn put_commit(
        &self,
        _repo: &Path,
        _branch: &str,
        _commit: &str,
        _dir: &str,
        _work: &Path,
    ) -> Result<(), String> {
        Err(format!("{}: not built yet", self.name))
    }

    /// Runs a shell command in `$HOME/<dir>`. An error means the command did
    /// not run to its end.
    pub async fn exec(
        &self,
        _dir: &str,
        _command: &str,
        _timeout: Duration,
    ) -> Result<SandboxRun, String> {
        Err(format!("{}: not built yet", self.name))
    }

    /// Logs what the sandbox reached on the network, and removes it.
    pub async fn close(self) {}
}

/// The argv that runs `command` with [`RUN_SCRIPT`].
fn run_args(
    name: &str,
    exec: &ExecOpts,
    dir: &str,
    command: &str,
    timeout: Duration,
    marker: &str,
) -> Vec<String> {
    let secs = timeout.as_secs().max(1).to_string();
    crate::shell::sbx::command_exec_args(
        name,
        &[
            "bash", "-c", RUN_SCRIPT, "bash", dir, &secs, command, marker,
        ],
        exec,
    )
}

/// The setup commands and the four gates in `$HOME/<dir>` of `sandbox`, with
/// the report the host's gates give. The logs go to `work`'s `logs`.
pub async fn run_sandbox_gates(
    _sandbox: &FactorySandbox,
    _dir: &str,
    _config: &RepoConfig,
    _work: &Path,
    _timeout: Duration,
) -> Result<GateReport, String> {
    Err("not built yet".to_string())
}
