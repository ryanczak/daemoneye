//! The interrupt grace's early exit: once Ctrl-C has been typed and the
//! shell answers `Idle` — it is back at its prompt, so nothing can print
//! the end marker any more — the read ends at once instead of waiting out
//! the full [`crate::shell::client::INTERRUPT_GRACE`].

use super::*;
use crate::shell::host::{ShellBackend, bind, serve};
use crate::shell::proto::ShellState;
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
}

impl GraceBackend {
    fn new(after_interrupt: ShellState) -> Arc<Self> {
        Arc::new(Self {
            writes: std::sync::Mutex::new(Vec::new()),
            interrupted: AtomicBool::new(false),
            after_interrupt,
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
        tokio::sync::broadcast::channel(1).0.subscribe()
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
