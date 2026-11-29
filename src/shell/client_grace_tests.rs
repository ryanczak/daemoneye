//! The interrupt grace's early exit: once Ctrl-C has been typed and the
//! shell answers `Idle` — it is back at its prompt, so nothing can print
//! the end marker any more — the read ends `INTERRUPT_IDLE_DRAIN` later
//! instead of waiting out the full [`crate::shell::client::INTERRUPT_GRACE`].
//! That short drain still catches an end marker already on its way.

use super::*;
use crate::shell::client::tests::scripted::{await_input_with, nonce_of};
use crate::shell::host::{ShellBackend, bind, serve};
use crate::shell::proto::ShellState;
use crate::shell::test_begin_marker;
use crate::shell::test_end_marker;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A fake shell host whose `status()` reports `Running` until the client
/// types Ctrl-C (`0x03`), then `after_interrupt` — `Idle` for the test
/// that expects the grace to end, `Running` for the one that expects it
/// to run on.
struct GraceBackend {
    writes: std::sync::Mutex<Vec<Vec<u8>>>,
    interrupted: AtomicBool,
    after_interrupt: ShellState,
    tx: tokio::sync::broadcast::Sender<Vec<u8>>,
}

impl GraceBackend {
    fn new(after_interrupt: ShellState) -> Arc<Self> {
        let (tx, _) = tokio::sync::broadcast::channel(64);
        Arc::new(Self {
            writes: std::sync::Mutex::new(Vec::new()),
            interrupted: AtomicBool::new(false),
            after_interrupt,
            tx,
        })
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.writes.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ShellBackend for GraceBackend {
    async fn input(&self, bytes: &[u8]) -> anyhow::Result<()> {
        self.writes.lock().unwrap().push(bytes.to_vec());
        if bytes == [0x03] {
            self.interrupted.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    async fn resize(&self, _rows: u16, _cols: u16) -> anyhow::Result<()> {
        Ok(())
    }

    async fn signal(&self, _sig: ShellSignal) -> anyhow::Result<()> {
        Ok(())
    }

    async fn status(&self) -> ShellResponse {
        let state = if self.interrupted.load(Ordering::SeqCst) {
            self.after_interrupt
        } else {
            ShellState::Running
        };
        ShellResponse::Status {
            state,
            rows: 24,
            cols: 80,
            pid: 1,
            raw_mode: None,
            alt_screen: None,
            foreground: None,
            programs: Vec::new(),
        }
    }

    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Vec<u8>> {
        self.tx.subscribe()
    }
}

struct GraceHost {
    backend: Arc<GraceBackend>,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

async fn spawn_grace_host(after_interrupt: ShellState) -> GraceHost {
    let backend = GraceBackend::new(after_interrupt);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grace.sock");
    let listener = bind(&path).await.unwrap();
    let serve_backend = Arc::clone(&backend);
    tokio::spawn(async move { serve(listener, serve_backend).await });
    GraceHost {
        backend,
        path,
        _dir: dir,
    }
}

/// After the Ctrl-C, a shell that reports `Idle` owns its terminal again:
/// nothing is left that could print the end marker, so the read ends at
/// once with the same bare `CommandTimedOut` waiting out the grace gives.
#[tokio::test]
async fn grace_ends_when_the_shell_is_back_at_its_prompt() {
    let host = spawn_grace_host(ShellState::Idle).await;
    let path = host.path.clone();
    let started = tokio::time::Instant::now();
    let result = run_command(&path, "sleep 30", "bash", Duration::from_secs(1)).await;
    let elapsed = started.elapsed();
    let err = result.expect_err("a command past its deadline must be an error");
    assert!(
        elapsed < Duration::from_millis(2500),
        "the grace must end when the shell is back at its prompt, not wait out 5 s: elapsed={elapsed:?}"
    );
    let timed_out = err
        .downcast_ref::<CommandTimedOut>()
        .expect("the timeout is a typed CommandTimedOut");
    assert_eq!(
        timed_out.timeout,
        Duration::from_secs(1),
        "the error carries the caller's original timeout: {timed_out:?}"
    );
    assert!(
        timed_out.interrupted.is_none(),
        "no outcome is invented when the shell simply returned to its prompt: {timed_out:?}"
    );
    assert!(
        host.backend
            .writes()
            .iter()
            .any(|w| w.as_slice() == [0x03u8].as_slice()),
        "the timeout typed \\x03 into the shell before the grace: {:?}",
        host.backend.writes()
    );
}

/// A command that ignores Ctrl-C and keeps the terminal (`Running` after
/// the interrupt) keeps the full grace: the read may not give up early on
/// a shell that could still print the end marker.
#[tokio::test]
async fn grace_runs_on_while_the_command_still_holds_the_terminal() {
    let host = spawn_grace_host(ShellState::Running).await;
    let path = host.path.clone();
    let started = tokio::time::Instant::now();
    let result = run_command(&path, "sleep 30", "bash", Duration::from_secs(1)).await;
    let elapsed = started.elapsed();
    let err = result.expect_err("a command past its deadline must be an error");
    // The 1 s deadline plus the 5 s grace, minus and plus slack.
    assert!(
        elapsed >= Duration::from_millis(5500),
        "a shell still holding the terminal must keep the full grace: elapsed={elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(8),
        "the read still ends at the deadline plus the grace: elapsed={elapsed:?}"
    );
    let timed_out = err
        .downcast_ref::<CommandTimedOut>()
        .expect("the timeout is a typed CommandTimedOut");
    assert!(
        timed_out.interrupted.is_none(),
        "no outcome is invented when Ctrl-C was ignored: {timed_out:?}"
    );
}

/// A command that traps SIGINT, prints its end marker and exits within a few
/// milliseconds of the first `Idle` probe: the probe reads `Idle` before the
/// marker has crossed the socket, so the drain opened by the `Idle` branch
/// still catches the marker on its way, and the error carries the command's
/// real exit code.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_end_marker_just_after_idle_keeps_its_exit_code() {
    let host = spawn_grace_host(ShellState::Idle).await;
    let path = host.path.clone();
    let client = tokio::spawn(async move {
        run_command(
            &path,
            "trap 'exit 7' INT; sleep 30",
            "bash",
            Duration::from_secs(1),
        )
        .await
    });
    let wrapped = await_input_with(|| host.backend.writes()).await;
    let nonce = nonce_of(&wrapped);
    // Poll for the Ctrl-C write, which starts the interrupt grace.
    loop {
        let hit = host
            .backend
            .writes()
            .iter()
            .any(|w| w.as_slice() == [0x03u8].as_slice());
        if hit {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Sleep past the first `Idle` probe (about 500 ms after the Ctrl-C) and
    // inside the drain that the probe opens, so the marker arrives while the
    // read is in the drain window.
    tokio::time::sleep(Duration::from_millis(750)).await;
    host.backend.tx.send(test_begin_marker(&nonce)).ok();
    tokio::time::sleep(Duration::from_millis(20)).await;
    host.backend.tx.send(test_end_marker(&nonce, 7)).ok();
    let err = client
        .await
        .expect("the client task joins")
        .expect_err("a command past its deadline must be an error");
    let timed_out = err
        .downcast_ref::<CommandTimedOut>()
        .expect("the timeout is a typed CommandTimedOut");
    let outcome = timed_out
        .interrupted
        .as_ref()
        .expect("the drain kept the read alive long enough to see the end marker");
    assert_eq!(
        outcome.exit_code, 7,
        "the interrupted outcome carries the real exit code: {outcome:?}"
    );
    assert!(
        host.backend
            .writes()
            .iter()
            .any(|w| w.as_slice() == [0x03u8].as_slice()),
        "the timeout typed \\x03 into the shell before the grace: {:?}",
        host.backend.writes()
    );
}
