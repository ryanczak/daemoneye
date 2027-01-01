//! DaemonEye library crate.
//!
//! Core types and modules for the daemon, CLI, and integration tests.

pub mod agents;
pub mod ai;
pub mod bus;
pub mod cli;
pub mod config;
pub mod cost;
pub mod daemon;
pub mod events;
pub mod factory;
pub mod host;
pub mod instance;
pub mod ipc;
pub mod mcp;
pub mod metrics;
pub mod paths;
pub mod process;
pub mod scheduler;
pub mod scripts;
pub mod session_store;
pub mod shell;
pub mod skills;
pub mod slash_commands;
pub use daemon::webhook;

pub(crate) mod header;
pub(crate) mod manifest;
pub(crate) mod memory;
pub(crate) mod runbook;
pub(crate) mod search;
pub(crate) mod sys_context;
pub(crate) mod util;

/// Single global lock used by tests that mutate the HOME environment variable.
/// All test modules that call `env::set_var("HOME", ...)` must hold this lock.
///
/// This is unconditionally `pub` so integration tests (which are a separate
/// crate and do not get `#[cfg(test)]` items from the library) can access it.
pub static TEST_HOME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
thread_local! {
    /// Whether this thread holds a [`TestHomeGuard`]. `log_event` asserts it
    /// under `cfg(test)`: a lib test that writes an event without the lock
    /// writes into whichever `HOME` another test has set, and that test — not
    /// the writer — fails (M32 #11).
    pub(crate) static HOLDS_HOME_GUARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The process's real `HOME`, captured the first time a test takes
/// [`test_home_guard`]. Every test that sets `HOME` holds the guard and
/// restores `HOME` on drop, so at acquisition `HOME` is always the real one.
/// `log_event` refuses to write while `HOME` still equals it: holding the
/// lock is not enough, `HOME` must point at a temporary directory (issue #10).
#[cfg(test)]
pub(crate) static REAL_HOME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// Acquire [`TEST_HOME_LOCK`], recovering if a previous holder panicked.
///
/// A test that panics while holding the lock poisons it. Every later
/// `.lock().unwrap()` on a poisoned mutex then panics too, so one real failure
/// becomes a failure in every HOME-dependent test in the same binary — 48
/// instead of 1, measured. Recovering keeps the count honest: the test that
/// actually broke is the only one that fails.
///
/// Unconditionally `pub`, not `#[cfg(test)]`, for the same reason the lock is:
/// integration tests are a separate crate and do not receive `#[cfg(test)]`
/// items from the library.
pub fn test_home_guard() -> TestHomeGuard {
    #[cfg(test)]
    HOLDS_HOME_GUARD.with(|c| c.set(true));
    let lock = crate::util::UnpoisonExt::unwrap_or_log(TEST_HOME_LOCK.lock());
    #[cfg(test)]
    REAL_HOME.get_or_init(|| std::env::var("HOME").ok());
    TestHomeGuard {
        home: std::env::var("HOME").ok(),
        _lock: lock,
    }
}

/// Sets when `path` was last changed.
#[cfg(test)]
pub(crate) fn set_mtime(path: &std::path::Path, at: std::time::SystemTime) {
    let file = std::fs::File::options().write(true).open(path);
    file.and_then(|file| file.set_modified(at))
        .expect("the file's time is set");
}

/// A fresh temporary `HOME` for one test. The guard holds
/// [`TEST_HOME_LOCK`] and restores `HOME` on drop; `HOME` points at the
/// returned directory, and the daemon's directory tree is created in it.
/// Hold both for the whole test body: dropping the directory first leaves
/// `HOME` pointing at a deleted path.
#[cfg(test)]
pub(crate) fn test_home() -> (TestHomeGuard, tempfile::TempDir) {
    let guard = test_home_guard();
    let dir = tempfile::tempdir().expect("tempdir");
    unsafe { std::env::set_var("HOME", dir.path()) };
    crate::config::Config::ensure_dirs().ok();
    (guard, dir)
}

/// RAII guard returned by [`test_home_guard`].
///
/// Holds [`TEST_HOME_LOCK`] *and* snapshots `HOME` on acquisition, restoring it
/// when dropped. Restoring here rather than by hand in each test is what keeps
/// the process-global honest: the suite had ~109 `set_var("HOME", …)` sites and
/// only a handful of matching restores, so a test that read `HOME` ambiently
/// could see a path left behind by an unrelated test — or a deleted `TempDir`.
/// That produced a real, measured flake twice (M6 phases 09 and 11), each time
/// surfacing in a *different* victim, because the bug belongs to the writers and
/// the symptom lands on whoever reads next.
///
/// `Drop` restores before the mutex is released, so the next guard holder never
/// observes this test's `HOME`.
pub struct TestHomeGuard {
    home: Option<String>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for TestHomeGuard {
    fn drop(&mut self) {
        #[cfg(test)]
        HOLDS_HOME_GUARD.with(|c| c.set(false));
        // SAFETY: `set_var`/`remove_var` are unsound only under concurrent env
        // access; we still hold TEST_HOME_LOCK here, which is the lock every
        // HOME-touching test takes.
        unsafe {
            match &self.home {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
        }
    }
}

#[cfg(test)]
mod test_home_guard_tests {
    use super::test_home_guard;

    /// The guard must restore `HOME` even when the test never restores it.
    ///
    /// This is the regression guard for the fix itself: before it, ~109
    /// `set_var("HOME", …)` sites had only a handful of matching restores, and
    /// the leak surfaced as a flake in whichever test happened to read `HOME`
    /// ambiently next.
    ///
    /// Both observations are made *while holding the guard*. An earlier version
    /// of this test read the pre-state unguarded and was itself flaky — it
    /// captured whatever `HOME` a concurrently-running test had installed, which
    /// is precisely the ambient-read bug this whole change exists to remove.
    #[test]
    fn guard_restores_home_on_drop() {
        const PROBE: &str = "/tmp/de-guard-restore-probe";

        {
            let _g = test_home_guard();
            // Deliberately do NOT restore — the guard is what must.
            unsafe {
                std::env::set_var("HOME", PROBE);
            }
        }

        // Re-acquire so the observation is serialised against every other
        // HOME-touching test. If Drop failed to restore, the probe value is
        // still installed here.
        let _g = test_home_guard();
        assert_ne!(
            std::env::var("HOME").ok().as_deref(),
            Some(PROBE),
            "test_home_guard must restore HOME on drop — the probe value leaked"
        );
    }
}
