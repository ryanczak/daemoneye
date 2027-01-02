//! Instance lock — exclusive `flock` on a PID file to enforce single-instance.
//!
//! The lock is acquired before any startup side effect in `run_daemon`. The
//! kernel releases it on process death, so there is no stale-lock recovery path.
//! The PID written into the file is diagnostic payload only — never branch on it.

use std::fs::{File, OpenOptions};
use std::io::BufRead;
use std::path::{Path, PathBuf};

/// Exclusive instance lock backed by std's `File::try_lock` (`flock`).
///
/// Owns the locked `File` for its entire lifetime and unlocks it on drop.
/// Closing the file is not enough: a process that another thread is just
/// starting has a copy of every descriptor until its `exec`, and a `flock`
/// stays until the last copy is closed. Does not remove the PID file on drop,
/// to avoid a race with a successor that may already have created and locked
/// its own.
#[derive(Debug)]
pub struct InstanceLock {
    file: File,
    pid_path: PathBuf,
}

/// Error when the instance lock cannot be acquired.
#[derive(Debug)]
pub enum AcquireError {
    /// Another daemon holds the lock. `pid` is its PID if the file was readable
    /// and parsable; `None` when the payload was absent or malformed.
    Held { pid: Option<u32> },
    /// The lock file could not be opened or written.
    Io(std::io::Error),
}

impl std::fmt::Display for AcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AcquireError::Held { pid: Some(p) } => {
                write!(
                    f,
                    "another daemon is already running (PID {p}) — stop it with: daemoneye stop"
                )
            }
            AcquireError::Held { pid: None } => {
                write!(
                    f,
                    "another daemon is already running — stop it with: daemoneye stop"
                )
            }
            AcquireError::Io(e) => write!(f, "could not acquire the instance lock: {e}"),
        }
    }
}

impl std::error::Error for AcquireError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AcquireError::Held { .. } => None,
            AcquireError::Io(e) => Some(e),
        }
    }
}

impl InstanceLock {
    /// Acquire an exclusive lock on `path`, writing this process's PID into it.
    pub fn acquire(path: &Path) -> Result<Self, AcquireError> {
        let file = open_lock_file(path)?;

        match file.try_lock() {
            Ok(()) => Self::locked(file, path),
            Err(std::fs::TryLockError::WouldBlock) => {
                let pid = read_pid_from_file(&file);
                Err(AcquireError::Held { pid })
            }
            Err(std::fs::TryLockError::Error(e)) => Err(AcquireError::Io(e)),
        }
    }

    /// Poll [`InstanceLock::acquire`] every 100 ms until it succeeds or
    /// `timeout` passes. A restart's successor uses this: the old daemon
    /// still holds the lock while it shuts down. The error on give-up is the
    /// last [`AcquireError::Held`] seen.
    pub fn acquire_waiting(
        path: &Path,
        timeout: std::time::Duration,
    ) -> Result<Self, AcquireError> {
        let poll = std::time::Duration::from_millis(100);
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match InstanceLock::acquire(path) {
                Ok(lock) => return Ok(lock),
                Err(e @ AcquireError::Io(_)) => return Err(e),
                Err(e @ AcquireError::Held { .. }) => {
                    if std::time::Instant::now() >= deadline {
                        return Err(e);
                    }
                    std::thread::sleep(poll);
                }
            }
        }
    }

    /// Stamp the PID payload into an already-locked file and wrap it. A
    /// failure to stamp it is an [`AcquireError::Io`].
    fn locked(file: File, pid_path: &Path) -> Result<Self, AcquireError> {
        use std::io::{Seek, Write};
        // Made first, so that a failure below unlocks the file too.
        let lock = InstanceLock {
            file,
            pid_path: pid_path.to_path_buf(),
        };
        let mut file = &lock.file;
        file.set_len(0).map_err(AcquireError::Io)?;
        file.rewind().map_err(AcquireError::Io)?;
        writeln!(file, "{}", std::process::id()).map_err(AcquireError::Io)?;
        file.flush().map_err(AcquireError::Io)?;
        Ok(lock)
    }

    /// Keep the lock until the process exits, when the kernel releases it.
    ///
    /// A daemon's webhook listener and other sockets live in tasks that close
    /// only when the tokio runtime drops, after `run_daemon` returns. Dropping
    /// the lock at the end of `run_daemon` would let a restart's successor take
    /// it while the old webhook port is still bound, and fail its eager,
    /// fatal webhook bind with `EADDRINUSE`.
    pub fn hold_until_exit(self) {
        std::mem::forget(self);
    }

    /// Path to the PID / lock file.
    pub fn pid_path(&self) -> &Path {
        &self.pid_path
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        if let Err(e) = self.file.unlock() {
            log::warn!("could not unlock {}: {e}", self.pid_path.display());
        }
    }
}

fn open_lock_file(path: &Path) -> Result<File, AcquireError> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(AcquireError::Io)
}

/// Waits until no process holds the lock on `path`, for at most `timeout`: the
/// daemon that held it has then exited. False when it is still held. Nothing is
/// written to the file, and a file that is not there is held by nobody.
pub fn wait_until_free(path: &Path, timeout: std::time::Duration) -> std::io::Result<bool> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e),
    };
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match file.try_lock_shared() {
            // Let go at once. Closing the file is not enough, see `InstanceLock`.
            Ok(()) => return file.unlock().map(|()| true),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
            Err(std::fs::TryLockError::WouldBlock) => {}
        }
        if std::time::Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Reads the PID payload without taking the lock. Returns `None` if the file is
/// absent, unreadable, empty, or not a bare integer.
pub fn read_pid(path: &Path) -> Option<u32> {
    let file = std::fs::File::open(path).ok()?;
    read_pid_from_file(&file)
}

/// Read PID from an already-open file. Used internally after a contended lock
/// where we still have the file descriptor.
fn read_pid_from_file(file: &std::fs::File) -> Option<u32> {
    let mut bufreader = std::io::BufReader::new(file);
    let mut line = String::new();
    bufreader.read_line(&mut line).ok()?;
    line.trim().parse::<u32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// A process that is being started has a copy of the descriptor, which
    /// `try_clone` stands for here.
    #[test]
    fn a_dropped_lock_is_free_while_a_copy_of_its_file_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemoneye.pid");
        let lock = InstanceLock::acquire(&path).unwrap();
        let _copy = lock.file.try_clone().unwrap();
        assert!(InstanceLock::acquire(&path).is_err(), "held until dropped");
        drop(lock);
        assert!(InstanceLock::acquire(&path).is_ok(), "free once dropped");
    }

    #[test]
    fn acquire_writes_own_pid() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.pid");
        let lock = InstanceLock::acquire(&path).unwrap();
        assert_eq!(read_pid(&path), Some(std::process::id()));
        assert_eq!(lock.pid_path(), path);
        drop(lock);
    }

    #[test]
    fn second_acquire_is_held_with_pid() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.pid");
        let first = InstanceLock::acquire(&path).unwrap();
        let err = InstanceLock::acquire(&path).unwrap_err();
        match err {
            AcquireError::Held { pid } => {
                assert_eq!(pid, Some(std::process::id()));
            }
            other => panic!("expected Held, got {other:?}"),
        }
        drop(first);
    }

    #[test]
    fn a_held_lock_is_waited_for() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.pid");
        let short = std::time::Duration::from_millis(120);
        assert!(wait_until_free(&path, short).unwrap(), "no file");
        assert!(!path.exists(), "none is made");
        let lock = InstanceLock::acquire(&path).unwrap();
        assert!(!wait_until_free(&path, short).unwrap(), "held");
        drop(lock);
        let long = std::time::Duration::from_secs(5);
        assert!(wait_until_free(&path, long).unwrap(), "free");
        assert_eq!(read_pid(&path), Some(std::process::id()), "not written to");
    }

    #[test]
    fn acquire_succeeds_after_drop() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.pid");
        let first = InstanceLock::acquire(&path).unwrap();
        drop(first);
        // A child another test is forking holds a copy of the lock's
        // descriptor until it execs, so the lock may be free a moment later.
        let second =
            InstanceLock::acquire_waiting(&path, std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(read_pid(&path), Some(std::process::id()));
        drop(second);
    }

    #[test]
    fn held_error_reports_none_for_unparsable_payload() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.pid");
        // Pre-write garbage.
        std::fs::write(&path, "garbage").unwrap();
        // Take a lock by hand so the file is locked.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let mut guard = file;
        guard.lock().unwrap();
        // Write garbage into the locked file.
        use std::io::{Seek, Write};
        guard.set_len(0).unwrap();
        guard.rewind().unwrap();
        guard.write_all(b"garbage").unwrap();
        guard.flush().unwrap();
        // Now try to acquire — should get Held with pid: None.
        let err = InstanceLock::acquire(&path).unwrap_err();
        match err {
            AcquireError::Held { pid } => {
                assert!(
                    pid.is_none(),
                    "expected None for unparsable payload, got {pid:?}"
                );
            }
            other => panic!("expected Held, got {other:?}"),
        }
        drop(guard);
    }

    #[test]
    fn failed_acquire_preserves_incumbent_payload() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.pid");
        let first = InstanceLock::acquire(&path).unwrap();
        let first_pid = std::process::id();
        // Second acquire fails but must not truncate the first's PID.
        let _err = InstanceLock::acquire(&path).unwrap_err();
        assert_eq!(
            read_pid(&path),
            Some(first_pid),
            "incumbent PID must survive a failed acquisition"
        );
        drop(first);
    }

    #[test]
    fn read_pid_returns_none_for_missing_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nonexistent.pid");
        assert!(read_pid(&path).is_none());
    }

    #[test]
    fn acquire_waiting_succeeds_once_the_holder_drops() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.pid");
        let holder = InstanceLock::acquire(&path).unwrap();
        let waiter = std::thread::spawn({
            let path = path.clone();
            move || InstanceLock::acquire_waiting(&path, std::time::Duration::from_secs(10)).is_ok()
        });
        drop(holder);
        assert!(
            waiter.join().unwrap(),
            "acquire_waiting takes the lock once the holder drops it"
        );
    }

    #[test]
    fn acquire_waiting_gives_up_with_held_past_the_timeout() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("test.pid");
        let _holder = InstanceLock::acquire(&path).unwrap();
        let started = std::time::Instant::now();
        let err = InstanceLock::acquire_waiting(&path, std::time::Duration::from_millis(250))
            .expect_err("the lock stays held");
        assert!(
            matches!(err, AcquireError::Held { .. }),
            "give-up is the last Held, got {err:?}"
        );
        assert!(
            started.elapsed() >= std::time::Duration::from_millis(250),
            "the wait respects the timeout, took {:?}",
            started.elapsed()
        );
    }
}
