//! A factory step's own sandbox: a commit goes in as a git bundle, commands
//! run on a fresh checkout of it, and the gates run there as they do on the
//! host. The person's repository is never mounted, so what git does not hold
//! (an ignored `.env`, a login in `.git/config`) stays on the host. A cloud
//! sandbox works the same way: its name tells every `sbx` call.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::ai::filter::mask_sensitive;
use crate::config::{RepoConfig, SandboxConfig};
use crate::daemon::executor::ghost_sandbox::{
    SandboxState, ensure_sandbox, forget_and_teardown, record_egress,
};
use crate::daemon::executor::sbx_lifecycle::Teardown;
use crate::factory::gates::{GateOutcome, GateReport, GateRun, gate_log, gate_steps, gate_tail};
use crate::factory::stop::{STOPPED, StopSignal};
use crate::factory::workspace::bundle_branch;
use crate::shell::sbx::{ExecOpts, SandboxKind, command_exec_args, stage_cp_args};
use crate::shell::{SbxRunner, VmRun};

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;

/// Runs `$3` in `$HOME/$1` for at most `$2` seconds and keeps the first
/// `$5` bytes of its stdout and stderr, in the order they came. What it
/// started is killed when it ends. Then `$4` and the exit code go to stderr:
/// without that line the command never ended, and `sbx` or the sandbox failed,
/// not the command. The limit is in the sandbox because a command outlives the
/// `sbx exec` that started it. `bash` reads the sandbox's own environment
/// file, which puts a kit's tools on the `PATH`.
///
/// `set -m` gives the command a process group of its own; what `bash` says
/// about its jobs is not the command's. A process that left
/// the group can still hold the pipe, so `head` has a limit too.
const RUN_SCRIPT: &str = r#"cd "$HOME/$1" || exit 125
exec 4>&1
code=$({ {
    set -m
    timeout -k 10 "$2" nice -n 10 sh -c "$3" </dev/null 2>&1 3>&- 4>&- &
    wait "$!"
    echo "$?" >&3
    kill -KILL -- "-$!"
} 2>/dev/null | timeout "$(($2 + 30))" head -c "$5" >&4; } 3>&1)
printf '\n%s %s\n' "$4" "$code" >&2"#;

/// The most output of a command that is kept.
const OUTPUT_BYTES: &str = "67108864";

/// Makes `$HOME/$1` a fresh checkout of the commit `$4`, from the branch `$3`
/// in the bundle `$2`. Git's upkeep is off there: it runs on beside the next
/// script, and makes again what that one just removed.
const CHECKOUT_SCRIPT: &str = r#"set -e
trap 'rm -f "$2"' EXIT
rm -rf "$HOME/$1" 2>/dev/null || {
    # A step may leave a directory that nothing can be removed from.
    chmod -R u+rwX "$HOME/$1"
    rm -rf "$HOME/$1"
}
git clone -q -n -c maintenance.auto=false -c gc.auto=0 -b "$3" "$2" "$HOME/$1"
git -C "$HOME/$1" checkout -q --detach "$4""#;

/// The most seconds the checkout may take.
const CHECKOUT_SECS: &str = "600";

/// The most bytes of an error text that are kept, from its end.
const SAID_BYTES: usize = 2048;

/// How a command in a sandbox ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxRun {
    /// The command's own exit code, or `None` when its time ran out.
    pub code: Option<i32>,
    /// Its stdout and stderr, cut at 64 MiB. Not masked.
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
    /// Why nothing runs in it any more, once that was seen.
    lost: OnceLock<String>,
}

impl FactorySandbox {
    /// Makes the sandbox of `id` from the profile `profile`, or takes the one
    /// this daemon made before. An error starts with `sandbox unavailable:`.
    pub async fn open(
        state: &Arc<SandboxState>,
        run: &SbxRunner,
        config: &SandboxConfig,
        id: &str,
        profile: &str,
    ) -> Result<Self, String> {
        if !config.enabled {
            return Err("sandbox unavailable: [sandbox] enabled is false".to_string());
        }
        let Some(entry) = config.factory_profile(profile) else {
            return Err(format!(
                "sandbox unavailable: there is no [sandbox.profile.{profile}]"
            ));
        };
        // The create looks the name up, and knows no built-in one.
        let mut config = config.clone();
        config.profile.insert(profile.to_string(), entry.clone());
        let kind = SandboxKind::Factory;
        let name = ensure_sandbox(state, run, &config, kind, id, Some(profile), None).await?;
        Ok(FactorySandbox {
            name,
            state: Arc::clone(state),
            run: Arc::clone(run),
            exec: ExecOpts {
                workdir: None,
                user: entry.user.clone(),
            },
            lost: OnceLock::new(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Looks whether the sandbox is still there, after `failed` said that
    /// something in it did not work. A person can remove one, and a cloud one
    /// has an end.
    pub(super) async fn look_after(&self, failed: &str) {
        for _ in 0..2 {
            let argv = command_exec_args(&self.name, &["true"], &self.exec);
            if succeeded(&(self.run)(argv).await).is_ok() {
                return;
            }
        }
        let _ = self
            .lost
            .set(format!("the sandbox {} is gone: {failed}", self.name));
    }

    pub(super) fn lost(&self) -> Option<String> {
        self.lost.get().cloned()
    }

    /// One call of `sbx`, for what else goes in and out.
    pub(super) async fn sbx(&self, argv: Vec<String>) -> VmRun {
        (self.run)(argv).await
    }

    pub(super) fn opts(&self) -> &ExecOpts {
        &self.exec
    }

    /// Brings `commit` of `repo`'s `branch` in, as a fresh checkout at
    /// `$HOME/<dir>`. The bundle is made under `work` and removed again.
    pub async fn put_commit(
        &self,
        repo: &Path,
        branch: &str,
        commit: &str,
        dir: &str,
        work: &Path,
    ) -> Result<(), String> {
        let put = self.put_bundle(repo, branch, commit, dir, work).await;
        put.map_err(|e| {
            let said = mask_sensitive(&e);
            format!(
                "commit {commit} did not reach the sandbox {}: {said}",
                self.name
            )
        })
    }

    async fn put_bundle(
        &self,
        repo: &Path,
        branch: &str,
        commit: &str,
        dir: &str,
        work: &Path,
    ) -> Result<(), String> {
        let bundle = HostBundle::new(work);
        let (from, of) = (repo.to_path_buf(), branch.to_string());
        // The task owns the file: it goes on when this future is dropped.
        let made =
            tokio::task::spawn_blocking(move || bundle.fill(|f| bundle_branch(&from, &of, f)));
        let bundle = made.await.map_err(|e| format!("the bundle: {e}"))??;
        let file = &bundle.0;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let inside = format!("/tmp/{name}");
        let copy = stage_cp_args(&file.to_string_lossy(), &self.name, &inside);
        succeeded(&(self.run)(copy).await)?;
        let script = [
            "bash",
            "-c",
            CHECKOUT_SCRIPT,
            "bash",
            dir,
            &inside,
            branch,
            commit,
        ];
        let argv = [&["timeout", CHECKOUT_SECS][..], &script].concat();
        succeeded(&(self.run)(command_exec_args(&self.name, &argv, &self.exec)).await)
    }

    /// Runs a shell command in `$HOME/<dir>`, with `timeout` rounded up to
    /// whole seconds. An error means the command did not run to its end.
    ///
    /// The marker of the end is in the argv of the command's parent, so a
    /// command can find it, and write it to that parent's stderr. It can write
    /// a code of its own to that parent's pipe as well. A second marker or a
    /// second code is an error. A command that writes one and then kills its
    /// parent before the true one is written is not found out; one that wants that can as well change the tests it runs.
    pub async fn exec(
        &self,
        dir: &str,
        command: &str,
        timeout: Duration,
    ) -> Result<SandboxRun, String> {
        let marker = format!("factory-end-{}", uuid::Uuid::new_v4());
        let timeout = whole_secs(timeout);
        let argv = run_args(&self.name, &self.exec, dir, command, timeout, &marker);
        let start = Instant::now();
        let ran = (self.run)(argv).await;
        let duration = start.elapsed();
        let end = format!("\n{marker} ");
        let mut ends = ran.stderr.split(&end);
        let ended = match (ends.next(), ends.next(), ends.next()) {
            (Some(said), Some(rest), None) => Some((said, rest)),
            _ => None,
        };
        let Some((stderr, code)) = ended.and_then(|(said, rest)| {
            let code = rest.trim().parse::<i32>().ok()?;
            Some((said, code))
        }) else {
            let said = succeeded(&ran).err();
            return Err(format!(
                "the command did not run to its end in the sandbox {}: {}",
                self.name,
                said.unwrap_or_else(|| "its exit code is not clear".to_string())
            ));
        };
        // 124 and 137 are `timeout`'s words, and a command's own as well.
        let late = matches!(code, 124 | 137) && duration >= timeout;
        Ok(SandboxRun {
            code: (!late).then_some(code),
            output: format!("{}{stderr}", ran.stdout),
            duration,
        })
    }

    /// [`exec`](Self::exec), given up when `stop` is set. What the command does
    /// then ends with the sandbox, which a stopped run gives back.
    pub async fn exec_until(
        &self,
        stop: &StopSignal,
        dir: &str,
        command: &str,
        timeout: Duration,
    ) -> Result<SandboxRun, String> {
        if stop.is_set() {
            return Err(STOPPED.to_string());
        }
        tokio::select! {
            ran = self.exec(dir, command, timeout) => ran,
            () = stop.wait() => Err(STOPPED.to_string()),
        }
    }

    /// Puts the checkout at `$HOME/<dir>` back to `commit`. Files that git
    /// ignores stay: they are the build's. The second `-f` is for a git
    /// repository that a test left there.
    pub async fn put_back(&self, dir: &str, commit: &str) -> Result<(), String> {
        let command = format!("git checkout -q -f --detach {commit} && git clean -q -f -f -d");
        let ran = self.exec(dir, &command, Duration::from_secs(120)).await?;
        match ran.code {
            Some(0) => Ok(()),
            _ => Err(format!(
                "the checkout in the sandbox {} cannot be put back: {}",
                self.name,
                mask_sensitive(ran.output.trim())
            )),
        }
    }

    /// Logs what the sandbox reached on the network, and removes it.
    pub async fn close(&self) {
        record_egress(&self.state, &self.run, &self.name).await;
        match forget_and_teardown(&self.state, &self.run, &self.name).await {
            Teardown::Removed | Teardown::Kept => {}
            // The next startup sweep removes it.
            Teardown::StoppedOnly { rm_error: e } | Teardown::Failed { error: e } => {
                log::warn!("cannot remove the sandbox {}: {e}", self.name);
            }
        }
    }
}

/// A git bundle on the host under a new name, removed with this value.
struct HostBundle(PathBuf);

impl HostBundle {
    fn new(work: &Path) -> Self {
        HostBundle(work.join(format!("{}.bundle", uuid::Uuid::new_v4())))
    }

    fn fill(self, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<Self, String> {
        write(&self.0)?;
        Ok(self)
    }
}

impl Drop for HostBundle {
    fn drop(&mut self) {
        // Git writes into the second one, and leaves it when it is killed.
        for file in [self.0.clone(), self.0.with_extension("bundle.lock")] {
            if let Err(e) = std::fs::remove_file(&file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                log::warn!("cannot remove {}: {e}", file.display());
            }
        }
    }
}

/// An `sbx` call's exit code of 0, or the end of what it said, masked. The
/// text may be the output of a command, and `sbx`'s own line is the last.
pub(super) fn succeeded(ran: &VmRun) -> Result<(), String> {
    match (ran.code, ran.stderr.trim()) {
        (Some(0), _) => Ok(()),
        (Some(code), "") => Err(format!("exit code {code}")),
        (_, said) => {
            let said = mask_sensitive(said);
            let mut from = said.len().saturating_sub(SAID_BYTES);
            while !said.is_char_boundary(from) {
                from += 1;
            }
            Err(said[from..].to_string())
        }
    }
}

/// The limit that the sandbox gets, which counts in whole seconds.
fn whole_secs(timeout: Duration) -> Duration {
    let more = u64::from(timeout.subsec_nanos() > 0);
    Duration::from_secs((timeout.as_secs() + more).max(1))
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
    let secs = timeout.as_secs().to_string();
    let script = [
        "bash",
        "-c",
        RUN_SCRIPT,
        "bash",
        dir,
        &secs,
        command,
        marker,
        OUTPUT_BYTES,
    ];
    command_exec_args(name, &script, exec)
}

/// The setup commands and the four gates in `$HOME/<dir>` of `sandbox`, with
/// the report the host's gates give. The logs go to `work`'s `logs`.
pub async fn run_sandbox_gates(
    sandbox: &FactorySandbox,
    dir: &str,
    config: &RepoConfig,
    work: &Path,
    timeout: Duration,
) -> Result<GateReport, String> {
    let logs = work.join("logs");
    std::fs::create_dir_all(&logs).map_err(|e| format!("{}: {e}", logs.display()))?;
    let mut gates = Vec::new();
    for (index, (name, command)) in gate_steps(config).into_iter().enumerate() {
        let start = Instant::now();
        let ran = sandbox.exec(dir, &command, timeout).await;
        let (mut outcome, mut text) = match ran {
            Ok(ran) => match ran.code {
                Some(0) => (GateOutcome::Passed, ran.output),
                Some(code) => (GateOutcome::Failed(code), ran.output),
                None => {
                    let note = format!("\ntimed out after {} s\n", timeout.as_secs());
                    (GateOutcome::TimedOut, ran.output + &note)
                }
            },
            Err(e) => (GateOutcome::SpawnError(e.clone()), e),
        };
        let log = gate_log(&logs, index, &name);
        if let Err(e) = std::fs::write(&log, &text) {
            text = format!("{}: {e}", log.display());
            outcome = GateOutcome::SpawnError(text.clone());
        }
        let passed = outcome == GateOutcome::Passed;
        gates.push(GateRun {
            name,
            command,
            outcome,
            duration: start.elapsed(),
            log,
            tail: gate_tail(&text),
        });
        if !passed {
            return Ok(GateReport { passed, gates });
        }
    }
    Ok(GateReport {
        passed: true,
        gates,
    })
}
