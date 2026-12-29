//! The shell backend for a tagged sbx shell host: a `PtyBackend` whose
//! Stop/Cont/Hup/Find reach **inside the VM** through a side `sbx exec`,
//! whose Int/Term arrive as `^C` bytes through the inner PTY, and whose
//! status combines the host client's liveness with the VM probe.

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use tokio::sync::broadcast;

use crate::shell::host::ShellBackend;
use crate::shell::proto::{ShellResponse, ShellSignal, ShellState};
use crate::shell::sbx::{self, SbxTarget, VmOp, parse_vm_find, vm_op_outcome, vm_signal_args};

/// The bound a trial's script run gets: five minutes, not the 10 s of an
/// ordinary probe or exec.
pub const TRIAL_RUN_SECS: u64 = 300;

/// The ceiling one sandbox run's exec gets: an hour. The engine bounds the
/// run itself with the caller's `timeout_secs`; this is the runner's
/// backstop, so a hung `sbx exec` never waits forever.
pub const RUN_SANDBOX_MAX_SECS: u64 = 3600;

/// The ceiling of a factory command's `exec`. The command has its own limit
/// inside the sandbox; this one is for an `sbx exec` that hangs.
pub const FACTORY_EXEC_SECS: u64 = 2 * 3600;

/// The per-command bound `real_runner` gives one `sbx` invocation. A create
/// can pull a cold kit, which takes minutes; a trial's `exec` of a
/// `de-fit-*` sandbox runs a script, which gets [`TRIAL_RUN_SECS`]; a
/// sandbox run's `exec` of a `de-run-*` sandbox gets [`RUN_SANDBOX_MAX_SECS`]
/// as its backstop; a factory sandbox's `exec` gets [`FACTORY_EXEC_SECS`] and
/// its `cp`, which carries a whole repository, 600 s; a `template save` builds an image, which gets 900 s;
/// every other command is a quick probe or exec.
pub fn command_timeout(args: &[String]) -> std::time::Duration {
    let verb = args
        .iter()
        .find(|a| a.as_str() != "--cloud" && a.as_str() != "--no-input");
    if verb.map(String::as_str) == Some("create") {
        std::time::Duration::from_secs(600)
    } else if verb.map(String::as_str) == Some("exec")
        && args.iter().any(|a| sbx::is_fit_sandbox(a))
    {
        std::time::Duration::from_secs(TRIAL_RUN_SECS)
    } else if verb.map(String::as_str) == Some("exec")
        && args.iter().any(|a| sbx::is_run_sandbox(a))
    {
        std::time::Duration::from_secs(RUN_SANDBOX_MAX_SECS)
    } else if verb.map(String::as_str) == Some("exec")
        && args.iter().any(|a| sbx::is_factory_sandbox(a))
    {
        std::time::Duration::from_secs(FACTORY_EXEC_SECS)
    } else if verb.map(String::as_str) == Some("cp")
        && args.iter().any(|a| sbx::is_factory_sandbox(a))
    {
        std::time::Duration::from_secs(600)
    } else if verb.map(String::as_str) == Some("template")
        && args
            .windows(2)
            .any(|w| w[0] == "template" && w[1] == "save")
    {
        std::time::Duration::from_secs(900)
    } else {
        std::time::Duration::from_secs(10)
    }
}

/// The result of one `sbx` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmRun {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `sbx <args>`. Production uses [`real_runner`]; tests pass a fake.
pub type SbxRunner = Arc<dyn Fn(Vec<String>) -> BoxFuture<'static, VmRun> + Send + Sync>;

/// Runs `sbx <args>` with a value on stdin. Production uses
/// [`real_stdin_runner`]; tests pass a fake. The value is the secret only —
/// the argv never carries it.
pub type SbxStdinRunner =
    Arc<dyn Fn(Vec<String>, String) -> BoxFuture<'static, VmRun> + Send + Sync>;

pub struct SbxBackend<B: ShellBackend> {
    inner: Arc<B>,
    target: SbxTarget,
    run: SbxRunner,
}

impl<B: ShellBackend> SbxBackend<B> {
    pub fn new(inner: Arc<B>, target: SbxTarget, run: SbxRunner) -> Self {
        Self { inner, target, run }
    }

    /// Run one in-VM signal operation against this shell's target, as the
    /// shell's own user (the in-VM script reads `/proc/*/environ`, which
    /// only the shell's user may read).
    async fn vm(&self, op: VmOp) -> VmRun {
        let argv = vm_signal_args(
            &self.target.sandbox,
            &self.target.tag,
            self.target.user.as_deref(),
            op,
        );
        (self.run)(argv).await
    }

    /// Turn a `VmOp` outcome into the host's `Result`: `NoShell` is an error
    /// that names the tag so the operator can tell which shell is gone,
    /// `Failed` carries the `sbx` detail verbatim.
    fn op_result(&self, run: &VmRun) -> anyhow::Result<()> {
        match vm_op_outcome(run.code, &run.stdout, &run.stderr) {
            crate::shell::sbx::VmOpOutcome::Done => Ok(()),
            crate::shell::sbx::VmOpOutcome::NoShell => anyhow::bail!(
                "no shell tagged {} in sandbox {}",
                self.target.tag,
                self.target.sandbox
            ),
            crate::shell::sbx::VmOpOutcome::Failed(m) => anyhow::bail!(
                "vm op for tagged shell {} in sandbox {}: {m}",
                self.target.tag,
                self.target.sandbox
            ),
        }
    }
}

#[async_trait]
impl<B: ShellBackend> ShellBackend for SbxBackend<B> {
    async fn input(&self, bytes: &[u8]) -> anyhow::Result<()> {
        self.inner.input(bytes).await
    }

    async fn resize(&self, rows: u16, cols: u16) -> anyhow::Result<()> {
        self.inner.resize(rows, cols).await
    }

    async fn signal(&self, sig: ShellSignal) -> anyhow::Result<()> {
        match sig {
            ShellSignal::Stop => self.op_result(&self.vm(VmOp::Stop).await),
            ShellSignal::Cont => self.op_result(&self.vm(VmOp::Cont).await),
            // Measured: an in-VM `kill -INT` on the foreground group does not
            // end a loop typed at the prompt; `^C` through the PTY does.
            ShellSignal::Int | ShellSignal::Term => self.inner.input(&[0x03]).await,
        }
    }

    async fn status(&self) -> ShellResponse {
        let inner = self.inner.status().await;
        let ShellResponse::Status {
            state: inner_state,
            rows,
            cols,
            pid,
            raw_mode,
            alt_screen,
            foreground,
            programs,
            ..
        } = &inner
        else {
            return inner;
        };
        let (rows, cols, pid) = (*rows, *cols, *pid);
        let (raw_mode, alt_screen, foreground) = (*raw_mode, *alt_screen, foreground.clone());
        // The records belong to the inner PTY's terminal; the VM probe only
        // decides the state, so they pass through untouched.
        let programs = programs.clone();
        let inner_state = *inner_state;
        if inner_state == ShellState::Exited {
            return inner;
        }
        let run = self.vm(VmOp::Find).await;
        let state = match parse_vm_find(&run.stdout) {
            Some(s) if s.is_paused() => ShellState::Paused,
            Some(s) if s.has_foreground_job() => ShellState::Running,
            Some(_) => ShellState::Idle,
            None => match vm_op_outcome(run.code, &run.stdout, &run.stderr) {
                crate::shell::sbx::VmOpOutcome::NoShell => ShellState::Exited,
                other => {
                    log::warn!(
                        "shell host: vm status probe for tagged shell {} in sandbox {}: {other:?}; reporting the host's own view",
                        self.target.tag,
                        self.target.sandbox
                    );
                    inner_state
                }
            },
        };
        ShellResponse::Status {
            state,
            rows,
            cols,
            pid,
            raw_mode,
            alt_screen,
            foreground,
            programs,
        }
    }

    /// Reads the inner PTY's own records and makes no `sbx` call: the tick
    /// that consumes them needs nothing the VM probe would add.
    async fn programs(&self) -> Vec<crate::shell::program_status::Record> {
        match self.inner.status().await {
            ShellResponse::Status { programs, .. } => programs,
            _ => Vec::new(),
        }
    }

    /// Never calls `sbx`: the host client's own liveness is the answer, and
    /// the client exits when the VM shell ends (measured: after `HUP`, after
    /// `sbx rm`). The 250 ms exit watch in `serve_until_exit` polls this.
    async fn is_exited(&self) -> bool {
        matches!(
            self.inner.status().await,
            ShellResponse::Status {
                state: ShellState::Exited,
                ..
            }
        )
    }

    fn subscribe(&self) -> broadcast::Receiver<Vec<u8>> {
        self.inner.subscribe()
    }

    fn subscribe_with_screen(&self) -> (Vec<u8>, broadcast::Receiver<Vec<u8>>) {
        self.inner.subscribe_with_screen()
    }

    /// Delegates to the inner backend: the sbx host's screen is the inner
    /// PTY's screen (the in-VM side renders into it).
    async fn screen_text(&self, annotated: bool, scrollback: u16) -> anyhow::Result<ShellResponse> {
        self.inner.screen_text(annotated, scrollback).await
    }

    async fn close(&self) -> anyhow::Result<()> {
        let run = self.vm(VmOp::Hup).await;
        let result = self.op_result(&run);
        // The client may already be gone — hangup is what ends it.
        let _ = self.inner.close().await;
        result
    }
}

/// `program <args>` with a per-command bound from [`sbx::command_timeout`] —
/// 600 s for a create (a cold kit pull takes minutes), 300 s for a trial's
/// `exec` of a `de-fit-*` sandbox ([`TRIAL_RUN_SECS`]), 10 s for everything
/// else. A spawn error or the timeout yields a `VmRun` with `code: None` and
/// the problem on stderr, which `vm_op_outcome` maps to `Failed`.
pub fn real_runner(program: String) -> SbxRunner {
    Arc::new(move |args: Vec<String>| run_command(program.clone(), args, None).boxed())
}

/// The stdin-carrying counterpart of [`real_runner`]: `value` goes to the
/// child's stdin and the pipe is closed before waiting, so sbx reads it to
/// EOF. Everything else — the timeout, the error shape — is shared.
pub fn real_stdin_runner(program: String) -> SbxStdinRunner {
    Arc::new(move |args: Vec<String>, value: String| {
        run_command(program.clone(), args, Some(value)).boxed()
    })
}

/// The one spawn body both runners share: spawn `program <args>`, piping
/// stdin only when a value is given (`Stdio::null()` otherwise), bound by
/// [`sbx::command_timeout`]. A spawn error or the timeout yields a `VmRun`
/// with `code: None` and the problem on stderr.
async fn run_command(program: String, args: Vec<String>, stdin_value: Option<String>) -> VmRun {
    let bound = sbx::command_timeout(&args);
    let mut cmd = tokio::process::Command::new(&program);
    cmd.args(&args)
        .stdin(if stdin_value.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            return VmRun {
                code: None,
                stdout: String::new(),
                stderr: format!("spawning {program}: {e}"),
            };
        }
    };
    if let Some(value) = stdin_value {
        use tokio::io::AsyncWriteExt;
        match child.stdin.take() {
            Some(mut pipe) => {
                // The pipe is dropped here, so sbx reads the value to EOF.
                if let Err(e) = pipe.write_all(value.as_bytes()).await {
                    return VmRun {
                        code: None,
                        stdout: String::new(),
                        stderr: format!("writing to {program}'s stdin: {e}"),
                    };
                }
            }
            None => {
                return VmRun {
                    code: None,
                    stdout: String::new(),
                    stderr: format!("{program} did not open stdin"),
                };
            }
        }
    }
    let output = match tokio::time::timeout(bound, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => {
            return VmRun {
                code: None,
                stdout: String::new(),
                stderr: format!("running {program}: {e}"),
            };
        }
        Err(_) => {
            let secs = bound.as_secs();
            return VmRun {
                code: None,
                stdout: String::new(),
                stderr: format!("{program} did not answer within {secs} s"),
            };
        }
    };
    VmRun {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::backend::PtyBackend;
    use crate::shell::sbx;
    use std::sync::Mutex;

    #[test]
    fn a_run_sandbox_exec_gets_the_run_ceiling() {
        let args = sbx::exec_args("de-run-0123456789ab", &["bash"]);
        assert_eq!(
            command_timeout(&args),
            std::time::Duration::from_secs(RUN_SANDBOX_MAX_SECS),
            "a de-run-* exec gets the run ceiling"
        );
        let shell = sbx::exec_args("de-shell-0123456789ab", &["bash"]);
        assert_eq!(
            command_timeout(&shell),
            std::time::Duration::from_secs(10),
            "a de-shell-* exec keeps the 10 s bound"
        );
    }

    #[test]
    fn a_factory_command_has_its_own_ceiling() {
        for name in ["de-factory-r1", "de-cloud-factory-r1"] {
            let exec = sbx::exec_args(name, &["bash"]);
            assert_eq!(command_timeout(&exec).as_secs(), 2 * 3600, "{exec:?}");
            let cp = sbx::stage_cp_args("/a", name, "/b");
            assert_eq!(command_timeout(&cp).as_secs(), 600, "{cp:?}");
        }
        let other = sbx::stage_cp_args("/a", "de-ghost-r1", "/b");
        assert_eq!(command_timeout(&other).as_secs(), 10);
    }

    #[test]
    fn template_save_has_a_long_bound() {
        let save = sbx::template_save_args("n", "t:v1");
        assert_eq!(
            command_timeout(&save),
            std::time::Duration::from_secs(900),
            "a template save gets the 900 s image-build bound"
        );
        let ls = sbx::template_ls_args();
        assert_eq!(
            command_timeout(&ls),
            std::time::Duration::from_secs(10),
            "template ls keeps the 10 s default"
        );
    }

    const CAST: &str = "s9.cast";

    fn cast_path(dir: &tempfile::TempDir) -> std::path::PathBuf {
        dir.path().join(CAST)
    }

    fn spawn_inner(dir: &tempfile::TempDir) -> Arc<PtyBackend> {
        let _home = crate::test_home_guard();
        PtyBackend::spawn("bash", &[], 24, 80, 100, &cast_path(dir), 0).expect("bash available")
    }

    /// A fake runner that records every argv and hands back canned runs,
    /// swapping the canned value between calls as the tests need.
    type CannedRuns = Arc<Mutex<Vec<VmRun>>>;

    fn fake_runner(canned: CannedRuns, calls: Arc<Mutex<Vec<Vec<String>>>>) -> SbxRunner {
        Arc::new(move |argv: Vec<String>| {
            calls.lock().unwrap().push(argv.clone());
            let mut queue = canned.lock().unwrap();
            let run = if queue.is_empty() {
                queue.last().cloned().unwrap_or_else(|| VmRun {
                    code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                })
            } else {
                queue.remove(0)
            };
            async move { run }.boxed()
        })
    }

    fn target() -> SbxTarget {
        SbxTarget {
            sandbox: "de-ghost-t".into(),
            tag: "s9".into(),
            user: None,
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Runtime::new().expect("runtime")
    }

    fn find_run(stdout: &str) -> VmRun {
        VmRun {
            code: Some(0),
            stdout: stdout.to_string(),
            stderr: String::new(),
        }
    }

    #[test]
    fn stop_and_cont_run_the_vm_script() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(0),
            stdout: "stopped bash=1 fg=2".into(),
            stderr: String::new(),
        }]));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(Arc::clone(&canned), Arc::clone(&calls)),
        );
        let rt = runtime();
        rt.block_on(async {
            backend
                .signal(ShellSignal::Stop)
                .await
                .expect("stop must succeed");
            backend
                .signal(ShellSignal::Cont)
                .await
                .expect("cont must succeed");
        });
        let calls = calls.lock().unwrap();
        assert_eq!(
            *calls,
            vec![
                vm_signal_args("de-ghost-t", "s9", None, VmOp::Stop),
                vm_signal_args("de-ghost-t", "s9", None, VmOp::Cont),
            ],
            "the recorded argv must be the vm script's Stop then Cont forms"
        );
    }

    #[test]
    fn a_root_shell_is_signalled_as_root() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(0),
            stdout: "stopped bash=1 fg=2".into(),
            stderr: String::new(),
        }]));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let root_target = SbxTarget {
            user: Some("root".to_string()),
            ..target()
        };
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            root_target,
            fake_runner(Arc::clone(&canned), Arc::clone(&calls)),
        );
        let rt = runtime();
        rt.block_on(async {
            backend
                .signal(ShellSignal::Stop)
                .await
                .expect("stop must succeed");
        });
        assert_eq!(
            *calls.lock().unwrap(),
            vec![vm_signal_args("de-ghost-t", "s9", Some("root"), VmOp::Stop)],
            "the stop runs as the shell's own user, compared whole"
        );
    }

    #[test]
    fn stop_reports_a_missing_vm_shell() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(3),
            stdout: "no-shell\n".into(),
            stderr: String::new(),
        }]));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(canned, Arc::new(Mutex::new(Vec::new()))),
        );
        let rt = runtime();
        let err = rt
            .block_on(backend.signal(ShellSignal::Stop))
            .expect_err("a missing vm shell must be an error");
        assert!(
            err.to_string().contains("no shell"),
            "the error must say `no shell`: {err}"
        );
        assert!(
            err.to_string().contains("s9"),
            "the error must name the tag: {err}"
        );
    }

    #[test]
    fn int_and_term_send_ctrl_c_and_never_call_sbx() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(Arc::new(Mutex::new(Vec::new())), Arc::clone(&calls)),
        );
        let rt = runtime();
        rt.block_on(async {
            backend
                .signal(ShellSignal::Int)
                .await
                .expect("Int must be a ^C write");
            backend
                .signal(ShellSignal::Term)
                .await
                .expect("Term must be a ^C write");
        });
        assert!(
            calls.lock().unwrap().is_empty(),
            "Int and Term must never call sbx"
        );
        let cast = std::fs::read_to_string(cast_path(&dir)).expect("cast readable");
        let count = cast.matches("\\u0003").count();
        assert_eq!(count, 2, "the cast must hold two ^C input payloads: {cast}");
        let i_events = cast
            .lines()
            .filter(|l| l.starts_with('['))
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| {
                v.as_array()
                    .is_some_and(|a| a.len() == 3 && a[1].as_str() == Some("i"))
            })
            .filter(|v| {
                v.as_array().unwrap()[2]
                    .as_str()
                    .is_some_and(|s| s.contains('\u{0003}'))
            })
            .count();
        assert_eq!(
            i_events, 2,
            "the cast must record two `i` events carrying ^C: {cast}"
        );
    }

    #[test]
    fn status_reports_idle_running_and_paused_from_find() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let canned: CannedRuns = Arc::new(Mutex::new(Vec::new()));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(Arc::clone(&canned), Arc::new(Mutex::new(Vec::new()))),
        );
        let rt = runtime();
        for (find, want) in [
            ("bash=1 fg=1 state=S", ShellState::Idle),
            ("bash=1 fg=2 state=S", ShellState::Running),
            ("bash=1 fg=2 state=T", ShellState::Paused),
        ] {
            canned.lock().unwrap().push(find_run(find));
            let got = rt.block_on(backend.status());
            match got {
                ShellResponse::Status { state, .. } => assert_eq!(
                    state, want,
                    "find output `{find}` must read as {want:?}, got {state:?}"
                ),
                other => panic!("expected a Status reply, got {other:?}"),
            }
        }
    }

    #[test]
    fn status_reports_exited_when_the_vm_shell_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(3),
            stdout: "no-shell".into(),
            stderr: String::new(),
        }]));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(canned, Arc::new(Mutex::new(Vec::new()))),
        );
        let rt = runtime();
        match rt.block_on(backend.status()) {
            ShellResponse::Status {
                state: ShellState::Exited,
                ..
            } => {}
            other => panic!("a gone vm shell must read Exited, got {other:?}"),
        }
    }

    #[test]
    fn status_keeps_the_host_view_when_find_fails() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(1),
            stdout: String::new(),
            stderr: "error: sandbox 'de-ghost-t' not found".into(),
        }]));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(canned, Arc::new(Mutex::new(Vec::new()))),
        );
        let rt = runtime();
        let inner_status = rt.block_on(inner.status());
        let got = rt.block_on(backend.status());
        assert_eq!(
            got, inner_status,
            "a failed find must report the inner backend's own status"
        );
        match got {
            ShellResponse::Status {
                state: ShellState::Idle,
                ..
            } => {}
            other => panic!("an idle bash must read Idle, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn is_exited_never_calls_sbx() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(Arc::new(Mutex::new(Vec::new())), Arc::clone(&calls)),
        );
        assert!(
            !backend.is_exited().await,
            "a live inner bash must not read as exited"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "is_exited must never call sbx"
        );
    }

    #[tokio::test]
    async fn close_hangs_up_the_vm_shell_then_the_client() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(0),
            stdout: "hup bash=1".into(),
            stderr: String::new(),
        }]));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(canned, Arc::clone(&calls)),
        );
        backend.close().await.expect("close must succeed");
        assert_eq!(
            *calls.lock().unwrap(),
            vec![vm_signal_args("de-ghost-t", "s9", None, VmOp::Hup)],
            "close must run exactly the Hup argv"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if backend.is_exited().await {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the inner bash must be exited within 10 s of close"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    #[test]
    fn close_reports_a_failed_hangup() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(1),
            stdout: String::new(),
            stderr: "boom".into(),
        }]));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(canned, Arc::new(Mutex::new(Vec::new()))),
        );
        let rt = runtime();
        let err = rt
            .block_on(backend.close())
            .expect_err("a failed hangup must be an error");
        assert!(
            err.to_string().contains("boom"),
            "the error must carry the vm detail: {err}"
        );
    }

    #[test]
    fn sbx_programs_makes_no_sbx_call() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        let rt = runtime();
        rt.block_on(
            inner.input(b"printf 'MC''RK\\n'; printf '\\033]7501;state=done:id=sbx22\\007'\n"),
        )
        .expect("feed the inner host a done report");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let inner_programs = loop {
            if let ShellResponse::Status { programs, .. } = rt.block_on(inner.status())
                && programs.iter().any(|r| r.id.as_deref() == Some("sbx22"))
            {
                break programs;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the inner host's done record must be readable on its own frame"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let calls = Arc::new(Mutex::new(Vec::new()));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(Arc::new(Mutex::new(Vec::new())), Arc::clone(&calls)),
        );
        let got = rt.block_on(backend.programs());
        assert_eq!(
            got, inner_programs,
            "programs reads the inner host's own records: {got:?} vs {inner_programs:?}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "a programs-only read must make no sbx call: {:?}",
            calls.lock().unwrap()
        );
    }

    #[test]
    fn sbx_status_passes_programs_through() {
        let dir = tempfile::tempdir().unwrap();
        let inner = spawn_inner(&dir);
        // bug-21a-3: an inner host with nothing on its terminal proves the
        // wiring only when there is something to carry. The inner bash is
        // fed a `done` report — which survives its program's exit — and the
        // outer frame must carry that record unchanged, whatever the VM's
        // `Find` said the state is.
        let rt = runtime();
        rt.block_on(
            inner.input(b"printf 'MC''RK\\n'; printf '\\033]7501;state=done:id=sbx21\\007'\n"),
        )
        .expect("feed the inner host a done report");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let inner_programs = loop {
            if let ShellResponse::Status { programs, .. } = rt.block_on(inner.status())
                && programs.iter().any(|r| r.id.as_deref() == Some("sbx21"))
            {
                break programs;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the inner host's done record must be readable on its own frame"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(0),
            stdout: "bash=1 fg=2 state=S".into(),
            stderr: String::new(),
        }]));
        let backend = SbxBackend::new(
            Arc::clone(&inner),
            target(),
            fake_runner(canned, Arc::new(Mutex::new(Vec::new()))),
        );
        match rt.block_on(backend.status()) {
            ShellResponse::Status { programs, .. } => {
                assert!(
                    !programs.is_empty(),
                    "bug-21a-3: a vacuous empty check proved nothing — the outer                      frame must carry the inner host's records: {programs:?}"
                );
                assert_eq!(
                    programs, inner_programs,
                    "the records pass through unchanged: {programs:?} vs {inner_programs:?}"
                );
            }
            other => panic!("expected a Status frame, got {other:?}"),
        }
    }
}
