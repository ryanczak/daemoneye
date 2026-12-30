/// Convert ANSI colour to semantic markers and strip every other control
/// sequence, for output that did not come from a pane.
pub fn annotate_output(s: &str) -> String {
    ansi::annotate_ansi(s)
}

pub(crate) mod ansi;

/// Ceiling for a single tmux subprocess call made from async code.
///
/// tmux normally answers in milliseconds; five seconds means the server is
/// wedged, and waiting longer cannot help the caller.
pub const TMUX_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Run a blocking `tmux` helper off the async runtime, bounded by [`TMUX_TIMEOUT`].
///
/// The `src/tmux/` helpers are synchronous `std::process::Command` calls: invoked
/// directly from an `async fn` they block a tokio worker until tmux answers, and
/// a wedged tmux server therefore stalls the whole daemon. This moves the call to
/// the blocking pool and gives up on it after the timeout, so a wedge degrades
/// one operation instead of the reactor. See `docs/design/daemon-stalls.md`
/// § 1 mechanism B.
///
/// Returns `None` if the call timed out or the blocking task panicked — both are
/// logged. `Some(v)` carries whatever the helper returned, including its own
/// `Err`.
pub async fn off_runtime<T, F>(what: &'static str, f: F) -> Option<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    match tokio::time::timeout(TMUX_TIMEOUT, tokio::task::spawn_blocking(f)).await {
        Ok(Ok(v)) => Some(v),
        Ok(Err(e)) => {
            log::error!("tmux {what}: blocking task panicked: {e}");
            None
        }
        Err(_) => {
            log::error!(
                "tmux {what}: timed out after {TMUX_TIMEOUT:?} — tmux server may be wedged"
            );
            None
        }
    }
}

/// How often [`bounded_output_with`] checks whether the child has exited.
const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(10);

/// Run a command to completion, killing it if it outlives `timeout`.
///
/// A drop-in replacement for [`std::process::Command::output`] for the
/// synchronous `src/tmux/` helpers: the callers that cannot be wrapped in
/// [`off_runtime`] — `Drop` impls, which cannot be `async`, and the CLI, which
/// has no runtime to protect — still get a bound, with no call-site churn.
///
/// stdout and stderr are drained on **their own threads**. Polling `try_wait`
/// while the pipes go unread would deadlock on any command whose output exceeds
/// the OS pipe buffer (~64 KiB) — `tmux capture-pane -S -` dumps the entire
/// scrollback and routinely does.
///
/// On timeout the child's **process group** is killed and the child reaped, and
/// the error is [`std::io::ErrorKind::TimedOut`]. Killing the group, not just
/// the child, matters because a forked grandchild keeps the write ends of the
/// stdout/stderr pipes open — `read_to_end` would not see EOF (and the threads
/// would never join) until it exits on its own.
pub fn bounded_output_with(
    cmd: &mut std::process::Command,
    timeout: std::time::Duration,
) -> std::io::Result<std::process::Output> {
    bounded_output_head(cmd, timeout, u64::MAX)
}

/// [`bounded_output_with`], with no more of stdout than its first `most`
/// bytes. The pipe is closed then, so a child that has more to say is ended by
/// `SIGPIPE`, and its status says so.
pub fn bounded_output_head(
    cmd: &mut std::process::Command,
    timeout: std::time::Duration,
    most: u64,
) -> std::io::Result<std::process::Output> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .process_group(0)
        .spawn()?;

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.take(most).read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None => {
                if std::time::Instant::now() >= deadline {
                    // The child may have forked a grandchild that still holds
                    // the pipe write ends; kill the whole group first.
                    let pgid = child.id();
                    let _ = std::process::Command::new("kill")
                        .arg("-s")
                        .arg("KILL")
                        .arg("--")
                        .arg(format!("-{pgid}"))
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                    let _ = child.kill();
                    let status = child.wait()?;
                    let _ = out_reader.join();
                    let _ = err_reader.join();
                    let _ = status;
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "tmux command timed out",
                    ));
                }
                std::thread::sleep(POLL_INTERVAL);
            }
        }
    };

    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

/// [`bounded_output_with`] at the standard [`TMUX_TIMEOUT`].
pub fn bounded_output(cmd: &mut std::process::Command) -> std::io::Result<std::process::Output> {
    bounded_output_with(cmd, TMUX_TIMEOUT)
}

/// The suffix the kernel appends to `/proc/<pid>/exe` once the binary on
/// disk has been unlinked (an upgrade or `cargo install` over a running
/// daemon).
pub const DELETED_EXE_SUFFIX: &str = " (deleted)";

/// Whether `exe` names a replaced binary: the kernel marks an unlinked
/// `/proc/self/exe` with a trailing `" (deleted)"`. Pure — unit-tested.
pub fn exe_path_is_replaced(exe: &std::path::Path) -> bool {
    exe.to_string_lossy().ends_with(DELETED_EXE_SUFFIX)
}

/// The path with the kernel's `" (deleted)"` marker stripped, so an
/// `argv[0]` still reads like the installed binary. Pure — unit-tested.
pub fn strip_deleted_suffix(exe: &std::path::Path) -> std::path::PathBuf {
    let s = exe.to_string_lossy();
    match s.strip_suffix(DELETED_EXE_SUFFIX) {
        Some(stripped) if !stripped.is_empty() => std::path::PathBuf::from(stripped),
        _ => exe.to_path_buf(),
    }
}

/// Whether this process's own binary has been replaced on disk. An error
/// from [`std::env::current_exe`] counts as not replaced.
pub fn running_exe_is_replaced() -> bool {
    std::env::current_exe()
        .map(|p| exe_path_is_replaced(&p))
        .unwrap_or(false)
}

#[cfg(test)]
mod replaced_exe_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn exe_path_with_deleted_suffix_is_replaced() {
        assert!(exe_path_is_replaced(Path::new(
            "/usr/bin/daemoneye (deleted)"
        )));
    }

    #[test]
    fn exe_path_without_suffix_is_not_replaced() {
        assert!(!exe_path_is_replaced(Path::new("/usr/bin/daemoneye")));
        assert!(
            !exe_path_is_replaced(Path::new("/home/u/deleted/daemoneye")),
            "`deleted` in the middle of the path is not the kernel's marker"
        );
    }

    #[test]
    fn strip_deleted_suffix_removes_only_the_trailing_marker() {
        assert_eq!(
            strip_deleted_suffix(Path::new("/usr/bin/daemoneye (deleted)")),
            Path::new("/usr/bin/daemoneye")
        );
        assert_eq!(
            strip_deleted_suffix(Path::new("/usr/bin/daemoneye")),
            Path::new("/usr/bin/daemoneye")
        );
        assert_eq!(
            strip_deleted_suffix(Path::new("/home/u/deleted/daemoneye")),
            Path::new("/home/u/deleted/daemoneye"),
            "a `deleted` directory in the middle is not a marker"
        );
        assert_eq!(
            strip_deleted_suffix(Path::new(" (deleted)")),
            Path::new(" (deleted)"),
            "stripping must not empty the path"
        );
    }
}

#[cfg(test)]
mod bounded_output_tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[test]
    fn bounded_output_returns_stdout_and_success() {
        let out = bounded_output_with(
            Command::new("sh").args(["-c", "printf hello"]),
            Duration::from_secs(5),
        )
        .unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), "hello");
    }

    #[test]
    fn bounded_output_preserves_failure_status() {
        let out = bounded_output_with(
            Command::new("sh").args(["-c", "exit 3"]),
            Duration::from_secs(5),
        )
        .unwrap();
        assert!(!out.status.success());
        assert_eq!(out.status.code(), Some(3));
    }

    #[test]
    fn bounded_output_captures_stderr() {
        let out = bounded_output_with(
            Command::new("sh").args(["-c", "printf oops 1>&2"]),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stderr), "oops");
    }

    /// THE regression test: output far larger than the OS pipe buffer must NOT
    /// time out. A try_wait loop that does not drain the pipes deadlocks here.
    #[test]
    fn bounded_output_handles_output_larger_than_pipe_buffer() {
        // ~1 MiB, well past the ~64 KiB pipe buffer.
        let out = bounded_output_with(
            Command::new("sh").args(["-c", "yes abcdefghijklmnopqrstuvwxyz | head -c 1048576"]),
            Duration::from_secs(10),
        )
        .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 1_048_576);
    }

    #[test]
    fn bounded_output_times_out_and_kills_the_child() {
        let start = Instant::now();
        let err = bounded_output_with(
            Command::new("sh").args(["-c", "sleep 30"]),
            Duration::from_millis(200),
        )
        .unwrap_err();
        let elapsed = start.elapsed();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(
            elapsed < Duration::from_secs(5),
            "returned in {elapsed:?}, should be ~200ms"
        );
    }

    /// `sh -c 'sleep 30'` only exercises the orphan case under a shell that
    /// execs a lone command (bash); dash forks `sleep` instead. This test
    /// forks a grandchild explicitly, so it reproduces on every `sh`.
    #[test]
    fn bounded_output_timeout_kills_a_forked_grandchild() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("sleep.pid");
        let start = Instant::now();
        let err = bounded_output_with(
            Command::new("sh")
                .arg("-c")
                .arg(format!("sleep 30 & echo $! > {}; wait", pid_file.display())),
            Duration::from_millis(200),
        )
        .unwrap_err();
        let elapsed = start.elapsed();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(
            elapsed < Duration::from_secs(5),
            "returned in {elapsed:?}, should be ~200ms"
        );

        let grandchild_pid = std::fs::read_to_string(&pid_file)
            .unwrap_or_else(|_| panic!("pid file missing: {}", pid_file.display()))
            .trim()
            .to_string();
        // SIGKILL is delivered at the next scheduler tick; under a loaded
        // test run that can trail `bounded_output_with`'s return by more
        // than one poll. Wait up to 1s for the grandchild to die, then
        // assert — asserting inside the poll before the deadline check made
        // the deadline dead code and the test load-flaky.
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let stat = std::fs::read_to_string(format!("/proc/{grandchild_pid}/stat")).ok();
            let alive = stat.is_some_and(|s| {
                matches!(
                    // first token after the last `)` is the state char
                    s.rsplit(')').next().unwrap_or("").split_whitespace().next(),
                    Some("S") | Some("R") | Some("T")
                )
            });
            if !alive {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "grandchild {grandchild_pid} is still alive after 1s: {:?}",
                std::fs::read_to_string(format!("/proc/{grandchild_pid}/stat"))
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
