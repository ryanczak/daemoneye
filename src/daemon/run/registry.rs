//! One `RunRegistry` owns the four run maps (`active`, `doors`, `cancels`,
//! `pauses`) that used to be process-wide statics. The free functions in
//! `run::{active, cancel, pause}` delegate to [`global()`]; a
//! `DaemonState` carries its own clone of the global (08d2 threads it to
//! the call sites).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use super::{CancelDoor, RunId};

/// The four maps, behind one `Arc` so a clone of the registry shares them.
#[derive(Default)]
pub(super) struct RunMaps {
    pub(super) active: Mutex<HashMap<String, RunId>>,
    pub(super) doors: Mutex<HashMap<String, CancelDoor>>,
    pub(super) cancels: Mutex<HashMap<String, super::RunCancelHandle>>,
    pub(super) pauses: Mutex<HashMap<String, super::pause::PauseEntry>>,
}

/// One run registry: the session→run map, the run→cancel-door marks, the
/// run→cancel-handle registry and the run→pause map.
#[derive(Clone, Default)]
pub struct RunRegistry(pub(super) Arc<RunMaps>);

static GLOBAL: OnceLock<RunRegistry> = OnceLock::new();

/// The process-wide registry every free function in `run::{active, cancel,
/// pause}` delegates to; production's `DaemonState.runs` is a clone of it.
pub(crate) fn global() -> &'static RunRegistry {
    GLOBAL.get_or_init(RunRegistry::default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::run::CancelReason;
    use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};

    #[test]
    fn two_run_registries_do_not_share_runs() {
        let _home = HomeGuard::new();
        let a = RunRegistry::default();
        let b = RunRegistry::default();
        let run_id = fresh_run_id();
        let session = "registry-two-registries-session-1";
        let _cancel_guard = a.register_run(&run_id);
        let _active_guard = a.register_active(session, &run_id);

        assert_eq!(b.run_for_session(session), None);
        assert!(!b.cancel_run(&run_id, CancelReason::UserStop));
        assert!(a.cancel_session(session, CancelReason::UserStop));

        drop(_cancel_guard);
        drop(_active_guard);
        assert_eq!(a.run_for_session(session), None);
        assert!(!a.cancel_run(&run_id, CancelReason::UserStop));
        assert_eq!(a.take_cancel_door(&run_id), None);
    }
}
