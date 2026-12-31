//! The processes of a command on this host, which end with its call.

use std::process::Stdio;
use std::time::{Duration, Instant};

/// How long a killed process group is waited for.
const KILL_WAIT: Duration = Duration::from_secs(1);

/// Kill the command's whole process group, so a forked child that outlives
/// the command does not outlive the call. False when no process was left.
pub(super) fn kill_group(pgid: u32) -> bool {
    signal_group(pgid, "KILL")
}

fn signal_group(pgid: u32, signal: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-s", signal, "--", &format!("-{pgid}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The command's process group and its `bash`, killed and reaped on every way
/// out of the call. The guard owns the child so its `Drop` can reap `bash`
/// with `try_wait` — without it, a dropped call leaves `bash` a zombie in its
/// own group and the wait for the group blocks for `KILL_WAIT`.
pub(super) struct Running {
    pub(super) pgid: u32,
    pub(super) child: tokio::process::Child,
    /// The group was killed and waited for. Its id may belong to another
    /// process by now, so it is never signalled again.
    pub(super) ended: bool,
}

impl Running {
    /// Kills what is left of the group and waits for it to be gone, so
    /// nothing writes any more. Only the first call does anything.
    pub(super) fn kill_and_wait(&mut self) {
        if std::mem::replace(&mut self.ended, true) {
            return;
        }
        if !kill_group(self.pgid) {
            return;
        }
        let deadline = Instant::now() + KILL_WAIT;
        loop {
            // Reaps `bash` without blocking: a zombie keeps its group alive.
            let _ = self.child.try_wait();
            if !signal_group(self.pgid, "0") || Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}
