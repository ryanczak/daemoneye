//! One `RunRegistry` owns the four run maps (`active`, `doors`, `cancels`,
//! `pauses`) that used to be process-wide statics. The daemon's registry is
//! `DaemonState.runs`; [`global()`] and the free functions in
//! `run::{active, cancel, pause}` are the unit tests' shared registry.

use std::collections::HashMap;
#[cfg(test)]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};

use super::{CancelDoor, RunId};
use crate::util::UnpoisonExt;

/// One run currently in flight: its id and the session the `active` map
/// gives it, or `None` when it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InFlightRun {
    /// The run's id.
    pub run_id: RunId,
    /// The run's owning session, when it registered one.
    pub session: Option<String>,
}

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

/// The unit tests' shared registry, which the free functions in
/// `run::{active, cancel, pause}` delegate to; the daemon's registry is
/// `DaemonState.runs`.
#[cfg(test)]
static GLOBAL: OnceLock<RunRegistry> = OnceLock::new();

#[cfg(test)]
pub(crate) fn global() -> &'static RunRegistry {
    GLOBAL.get_or_init(RunRegistry::default)
}

impl RunRegistry {
    /// Every run currently in flight, each with the session the `active`
    /// map gives it, or `None` when it has none. Ordered by run id, so a
    /// restart refusal built from it is stable.
    pub fn in_flight(&self) -> Vec<InFlightRun> {
        let cancels: Vec<String> = {
            let cancels = self.0.cancels.lock().unwrap_or_log();
            cancels.keys().cloned().collect()
        };
        let mut out: Vec<InFlightRun> = cancels
            .into_iter()
            .filter_map(|run_id| {
                let id = match RunId::parse(&run_id) {
                    Ok(id) => id,
                    Err(e) => {
                        log::error!("run registry holds a non-run-id key {run_id:?}: {e:#}");
                        return None;
                    }
                };
                let session = {
                    let active = self.0.active.lock().unwrap_or_log();
                    active
                        .iter()
                        .find(|(_, r)| r.as_str() == run_id)
                        .map(|(s, _)| s.clone())
                };
                Some(InFlightRun {
                    run_id: id,
                    session,
                })
            })
            .collect();
        out.sort_by(|a, b| a.run_id.as_str().cmp(b.run_id.as_str()));
        out
    }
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

    #[test]
    fn in_flight_sees_runs_with_and_without_sessions() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let with_session = fresh_run_id();
        let without_session = fresh_run_id();
        let ghost = fresh_run_id();
        let ghost_session = "ghost-in-flight-test";

        let _active_one = runs.register_active("in-flight-chat-session", &with_session);
        let _cancel_one = runs.register_run(&with_session);
        let _cancel_two = runs.register_run(&without_session);
        let _ghost_cancel = runs.register_run(&ghost);
        let _ghost_active = runs.register_active(ghost_session, &ghost);

        assert_eq!(
            runs.in_flight(),
            vec![
                InFlightRun {
                    run_id: with_session,
                    session: Some("in-flight-chat-session".to_string()),
                },
                InFlightRun {
                    run_id: without_session,
                    session: None,
                },
                InFlightRun {
                    run_id: ghost,
                    session: Some(ghost_session.to_string()),
                },
            ],
            "in_flight must see all three runs, with their sessions, in run-id order"
        );
    }

    #[test]
    fn in_flight_is_empty_once_the_guards_drop() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let run_id = fresh_run_id();
        {
            let _cancel = runs.register_run(&run_id);
            let _active = runs.register_active("in-flight-drop-session", &run_id);
            assert_eq!(runs.in_flight().len(), 1);
        }
        assert!(
            runs.in_flight().is_empty(),
            "dropping the guards must remove the run from in_flight"
        );
    }
}
