//! Session counters (M37 phase 02b): what the status bar's background, ghost
//! and shell slots show, pushed to a session's presence connections whenever
//! the values change and once at attach.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::daemon::session::PRESENCE_QUEUE;
use crate::ipc::Response;
use crate::shell::{Owner, ShellRegistry, with_shells};
use crate::util::UnpoisonExt;

/// The counters one chat session's bar shows. `background` is the session's
/// running `wait: false` commands, `ghosts` the daemon-wide active ghost
/// runs, `shells` the session's open PTY shells, `sandboxes` the live
/// sandbox shells the session or the user owns (05c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionCounters {
    pub background: u32,
    pub ghosts: u32,
    pub shells: u32,
    pub sandboxes: u32,
}

/// Compute a session's counters over one shell-registry snapshot.
///
/// `shells` counts shells owned by `Owner::Chat(session_id)` that have not
/// exited; `background` counts, of those, the `dedicated` shells with a
/// command in flight — the session's running `wait: false` commands.
/// `sandboxes` counts, of the not-exited shells whose `sandbox` names a
/// sandbox shell (`de-shell-…`), the ones owned by this session or by the
/// user (05c) — a ghost's, another session's, or an exited sandbox shell
/// does not count. `ghosts` is `stats::get_ghosts_active()`, daemon-wide,
/// because ghost runs belong to no chat session. Another session's shells,
/// ghost-owned shells and scheduler shells count toward nobody's `shells`,
/// `background` or `sandboxes`.
pub fn counters_for_session(
    reg: &ShellRegistry,
    session_id: &str,
    ghosts_active: u32,
) -> SessionCounters {
    let (shells, background, sandboxes) = with_shells(reg, |store| {
        let mut shells = 0u32;
        let mut background = 0u32;
        let mut sandboxes = 0u32;
        for record in store.values() {
            if record.exited_unix.is_some() {
                continue;
            }
            let own = record.owner == Owner::Chat(session_id.to_string());
            if own {
                shells += 1;
                if record.dedicated && record.in_flight.is_some() {
                    background += 1;
                }
            }
            if record
                .sandbox
                .as_deref()
                .is_some_and(crate::shell::sbx::is_shell_sandbox)
                && (own || record.owner == Owner::User)
            {
                sandboxes += 1;
            }
        }
        (shells, background, sandboxes)
    });
    SessionCounters {
        background,
        ghosts: ghosts_active,
        shells,
        sandboxes,
    }
}

/// Per-session last-pushed counter values, so the 1 s task pushes only on
/// change and an attach's first value starts the session's record fresh.
#[derive(Default)]
pub struct CountersTracker {
    last: HashMap<String, SessionCounters>,
}

impl CountersTracker {
    /// Whether `session_id` should see `value` pushed: the first value for a
    /// session, or one that differs from its last-pushed value.
    pub fn wants_push(&mut self, session_id: &str, value: SessionCounters) -> bool {
        match self.last.get(session_id) {
            Some(prev) => *prev != value,
            None => true,
        }
    }

    /// Record `value` as the session's last-pushed value.
    pub fn record_push(&mut self, session_id: &str, value: SessionCounters) {
        self.last.insert(session_id.to_string(), value);
    }

    /// Forget a session's last-pushed value: called when its last presence
    /// connection closes, so a re-attach starts fresh.
    pub fn forget(&mut self, session_id: &str) {
        self.last.remove(session_id);
    }
}

/// Push `frame` to every live presence connection of `session_id` only —
/// the per-session seam the 1 s task and the attach send drive, the way
/// [`crate::daemon::session::PresenceRegistry::broadcast_frame`] broadcasts.
/// Tests pass an explicit [`crate::daemon::session::PresenceRegistry`].
pub fn presence_push_to_session(
    presence: &crate::daemon::session::PresenceRegistry,
    session_id: &str,
    frame: &Response,
) -> usize {
    let map = presence.inner().lock().unwrap_or_log();
    let mut pushed = 0;
    let Ok(line) = serde_json::to_string(frame) else {
        return 0;
    };
    if let Some(conns) = map.get(session_id) {
        for conn in conns {
            match conn.push.try_send(line.clone()) {
                Ok(()) => pushed += 1,
                Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                    log::warn!(
                        "chat presence push dropped: connection queue full ({PRESENCE_QUEUE} frames)"
                    );
                }
                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                    log::debug!("chat presence push dropped: connection closed");
                }
            }
        }
    }
    pushed
}

/// Push `value` to `session_id`'s presence connections and record it as the
/// session's last-pushed counters. The attach send uses this: the send is
/// unconditional — every connection that attaches gets one `SessionCounters`
/// after its `Ok` — and the value it records is the one the 1 s task diffs
/// against.
pub fn record_session_counters(
    tracker: &Mutex<CountersTracker>,
    session_id: &str,
    value: SessionCounters,
    push: impl FnOnce(&Response),
) {
    {
        let mut tracker = tracker.lock().unwrap_or_log();
        tracker.record_push(session_id, value);
    }
    push(&Response::SessionCounters {
        background: value.background,
        ghosts: value.ghosts,
        shells: value.shells,
        sandboxes: value.sandboxes,
    });
}

/// Forget a session's last-pushed counters. Called by the attach handler when
/// `presence_unregister` reports the session's last connection closed, so a
/// re-attach starts fresh.
pub fn forget_session_counters(tracker: &Mutex<CountersTracker>, session_id: &str) {
    tracker.lock().unwrap_or_log().forget(session_id);
}

/// One pass of the 1 s counters task: for each session with a live presence
/// connection, compute its counters and push a `SessionCounters` frame to
/// that session's connections only, and only when the value differs from the
/// last one pushed to it. The tracker records every value pushed here, so an
/// attach's first push starts from this task's last known value.
///
/// The session-to-tracker seam the startup loop drives: the tick runs against
/// the daemon's **one** per-session record — the same `CountersTracker` the
/// attach writes and the last close forgets (bug-02b-1). The tracker lock is
/// held for the pass and never across a client send: the pushes only queue on
/// the connections' channels.
pub fn counters_tick_with_state(
    state: &crate::daemon::state::DaemonState,
    reg: &ShellRegistry,
    ghosts_active: u32,
    session_ids: &[String],
    push: impl FnMut(&str, &Response),
) {
    let mut tracker = state.counters.lock().unwrap_or_log();
    counters_tick(reg, ghosts_active, session_ids, &mut tracker, push)
}

/// [`counters_tick_with_global`] over an explicit tracker — the seam tests
/// drive with a fresh `CountersTracker`, the way [`presence_push_to_session_in`]
/// takes an explicit map.
pub fn counters_tick(
    reg: &ShellRegistry,
    ghosts_active: u32,
    session_ids: &[String],
    tracker: &mut CountersTracker,
    mut push: impl FnMut(&str, &Response),
) {
    // Compute under one registry lock pass; the pushes run after, so no
    // registry lock is held across a client send.
    let values: Vec<(String, SessionCounters)> = session_ids
        .iter()
        .map(|sid| (sid.clone(), counters_for_session(reg, sid, ghosts_active)))
        .collect();
    for (sid, value) in values {
        if tracker.wants_push(&sid, value) {
            tracker.record_push(&sid, value);
            let frame = Response::SessionCounters {
                background: value.background,
                ghosts: value.ghosts,
                shells: value.shells,
                sandboxes: value.sandboxes,
            };
            push(&sid, &frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::session::PresenceConnection;
    use crate::shell::{ShellId, ShellRecord, set_in_flight};

    fn record(index: u32, owner: Owner, dedicated: bool, exited: bool) -> ShellRecord {
        ShellRecord {
            id: ShellId::from_index(index),
            owner,
            host: crate::host::HostId::Local,
            sandbox: None,
            profile: None,
            started_unix: 1,
            dedicated,
            exited_unix: if exited { Some(2) } else { None },
            last_foreground: None,
            in_flight: None,
            last_programs: Vec::new(),
            sudo_ok_unix: None,
        }
    }

    fn registry_with(records: Vec<ShellRecord>) -> ShellRegistry {
        let reg = ShellRegistry::default();
        with_shells(&reg, |store| {
            for r in records {
                store.insert(r.id.as_str().to_string(), r);
            }
        });
        reg
    }

    fn sandbox_record(
        index: u32,
        owner: Owner,
        sandbox: Option<String>,
        exited: bool,
    ) -> ShellRecord {
        ShellRecord {
            sandbox,
            ..record(index, owner, false, exited)
        }
    }

    fn shell_sandbox(id: &str) -> String {
        crate::shell::sbx::sandbox_name(crate::shell::sbx::SandboxKind::Shell, id)
    }

    #[test]
    fn counters_count_the_users_sandbox_shells() {
        let reg = registry_with(vec![
            // The session's own sandbox shell.
            sandbox_record(
                1,
                Owner::Chat("sess".to_string()),
                Some(shell_sandbox("sess-a")),
                false,
            ),
            // A user-owned sandbox shell (`/sandbox`).
            sandbox_record(2, Owner::User, Some(shell_sandbox("user-a")), false),
            // A ghost's sandbox shell: it has one, but counts for nobody.
            sandbox_record(
                3,
                Owner::Ghost("g1".to_string()),
                Some(shell_sandbox("ghost-a")),
                false,
            ),
            // Another session's sandbox shell: not this count.
            sandbox_record(
                4,
                Owner::Chat("other".to_string()),
                Some(shell_sandbox("other-a")),
                false,
            ),
            // The session's sandbox shell that exited: gone.
            sandbox_record(
                5,
                Owner::Chat("sess".to_string()),
                Some(shell_sandbox("sess-b")),
                true,
            ),
            // The session's host shell: a shell, not a sandbox.
            record(6, Owner::Chat("sess".to_string()), false, false),
        ]);
        // Sandboxes: the session's and the user's live sandbox shells.
        // Shells: the session's host shell and its live sandbox shell.
        assert_eq!(
            counters_for_session(&reg, "sess", 0),
            SessionCounters {
                background: 0,
                ghosts: 0,
                shells: 2,
                sandboxes: 2,
            }
        );
    }

    #[test]
    fn session_counters_count_this_sessions_live_shells_only() {
        let reg = registry_with(vec![
            record(1, Owner::Chat("sess".to_string()), false, false),
            record(2, Owner::Chat("sess".to_string()), false, false),
            // Another session's shell.
            record(3, Owner::Chat("other-sess".to_string()), false, false),
            // A ghost's shell.
            record(4, Owner::Ghost("g1".to_string()), false, false),
            // This session's shell, exited.
            record(5, Owner::Chat("sess".to_string()), false, true),
        ]);
        let c = counters_for_session(&reg, "sess", 3);
        assert_eq!(c.shells, 2, "only this session's live shells count");
        assert_eq!(c.ghosts, 3, "ghosts is the daemon-wide value");
        assert_eq!(c.background, 0);
    }

    #[test]
    fn session_counters_count_dedicated_shells_with_a_command_in_flight_as_background() {
        let reg = registry_with(vec![
            record(30, Owner::Chat("sess".to_string()), true, false),
            // Dedicated but idle: not background.
            record(31, Owner::Chat("sess".to_string()), true, false),
            // Busy but not dedicated: a foreground command, not background.
            record(32, Owner::Chat("sess".to_string()), false, false),
        ]);
        set_in_flight(
            &reg,
            &ShellId::from_index(30),
            "sleep 100",
            crate::shell::now_unix(),
        );
        set_in_flight(
            &reg,
            &ShellId::from_index(32),
            "sleep 100",
            crate::shell::now_unix(),
        );
        let c = counters_for_session(&reg, "sess", 0);
        assert_eq!(c.background, 1, "only the dedicated in-flight shell counts");
        assert_eq!(c.shells, 3, "all three live shells count");
    }

    #[test]
    fn tracker_pushes_a_value_once_and_again_on_change() {
        let mut tracker = CountersTracker::default();
        let first = SessionCounters {
            background: 0,
            ghosts: 1,
            shells: 2,
            sandboxes: 0,
        };
        assert!(tracker.wants_push("s", first), "the first value pushes");
        tracker.record_push("s", first);
        assert!(
            !tracker.wants_push("s", first),
            "the same value does not push again"
        );
        let changed = SessionCounters {
            background: 1,
            ghosts: 1,
            shells: 2,
            sandboxes: 0,
        };
        assert!(tracker.wants_push("s", changed), "a new value pushes");
        tracker.record_push("s", changed);
        tracker.forget("s");
        assert!(
            tracker.wants_push("s", changed),
            "after forget, the value pushes again"
        );
    }

    #[test]
    fn a_sandboxes_change_alone_pushes() {
        let mut tracker = CountersTracker::default();
        let before = SessionCounters {
            background: 2,
            ghosts: 1,
            shells: 3,
            sandboxes: 1,
        };
        tracker.record_push("s", before);
        let after = SessionCounters {
            background: 2,
            ghosts: 1,
            shells: 3,
            sandboxes: 2,
        };
        assert!(
            tracker.wants_push("s", after),
            "only sandboxes changed, and the push still happens"
        );
    }

    #[test]
    fn presence_push_to_session_reaches_only_that_sessions_connections() {
        let presence = crate::daemon::session::PresenceRegistry::new();
        let (tx_a, mut rx_a) = tokio::sync::mpsc::channel(PRESENCE_QUEUE);
        let (tx_b, mut rx_b) = tokio::sync::mpsc::channel(PRESENCE_QUEUE);
        let (tx_c, mut rx_c) = tokio::sync::mpsc::channel(PRESENCE_QUEUE);
        presence.register("sess-a", PresenceConnection { push: tx_a });
        presence.register("sess-a", PresenceConnection { push: tx_b });
        presence.register("sess-b", PresenceConnection { push: tx_c });
        let frame = Response::SessionCounters {
            background: 1,
            ghosts: 0,
            shells: 2,
            sandboxes: 0,
        };
        let pushed = presence_push_to_session(&presence, "sess-a", &frame);
        assert_eq!(pushed, 2, "both of session A's connections got the frame");
        assert!(rx_c.try_recv().is_err(), "session B got nothing");
        for (which, rx) in [("conn a", &mut rx_a), ("conn b", &mut rx_b)] {
            let got = rx
                .try_recv()
                .unwrap_or_else(|e| panic!("{which} received the frame: {e}"));
            assert_eq!(
                serde_json::from_str::<Response>(&got).unwrap(),
                frame,
                "{which} received the counters frame"
            );
        }
        assert!(rx_a.try_recv().is_err());
        assert!(rx_b.try_recv().is_err());
    }

    use crate::config::Config;

    /// The isolation this phase buys: each `DaemonState` owns its own
    /// `CountersTracker`, so a record written through one state's tracker is
    /// invisible to another state's.
    #[test]
    fn two_states_keep_separate_counters_trackers() {
        let a = crate::daemon::state::DaemonState::new_for_test(Config::default());
        let b = crate::daemon::state::DaemonState::new_for_test(Config::default());
        let value = SessionCounters {
            background: 1,
            ghosts: 2,
            shells: 3,
            sandboxes: 0,
        };
        {
            let mut tracker = a.counters.lock().unwrap_or_log();
            assert!(tracker.wants_push("sess", value));
            tracker.record_push("sess", value);
        }
        let a_holds = a.counters.lock().unwrap_or_log().wants_push("sess", value);
        let b_holds = b.counters.lock().unwrap_or_log().wants_push("sess", value);
        assert!(!a_holds, "state A's tracker recorded the value");
        assert!(b_holds, "state B's tracker does not hold state A's record");
    }

    /// bug-02b-1, the production tick-and-forget pair: after an attach's
    /// record, a tick with the same counts pushes nothing; after the forget,
    /// the next tick pushes again. Drives the production
    /// [`counters_tick_with_state`] and [`forget_session_counters`] — the
    /// same seam the startup loop and the attach handler call — against a
    /// test state's tracker.
    #[test]
    fn a_tick_after_an_attach_pushes_nothing_and_after_the_forget_pushes_again() {
        let sid = "m37-tick-forget";
        let state = crate::daemon::state::DaemonState::new_for_test(Config::default());
        let reg = registry_with(vec![record(40, Owner::Chat(sid.to_string()), false, false)]);
        type PushLog = Mutex<Vec<(String, u32, u32, u32, u32)>>;
        let pushed: PushLog = Mutex::new(Vec::new());
        let record_push = |pushed: &PushLog, sid: &str, frame: &Response| {
            if let Response::SessionCounters {
                background,
                ghosts,
                shells,
                sandboxes,
            } = frame
            {
                pushed.lock().unwrap().push((
                    sid.to_string(),
                    *background,
                    *ghosts,
                    *shells,
                    *sandboxes,
                ));
            }
        };

        // The attach records one value unconditionally (the same call the
        // attach handler makes).
        let value = counters_for_session(&reg, sid, 0);
        record_session_counters(&state.counters, sid, value, |frame| {
            record_push(&pushed, sid, frame)
        });
        assert_eq!(
            pushed.lock().unwrap().len(),
            1,
            "the attach's send lands once"
        );

        // A tick with unchanged counts pushes nothing.
        counters_tick_with_state(&state, &reg, 0, &[sid.to_string()], |sid, frame| {
            record_push(&pushed, sid, frame)
        });
        assert_eq!(
            pushed.lock().unwrap().len(),
            1,
            "a tick after the attach's record, same counts, pushes nothing"
        );

        // The last close forgets; the next tick pushes again.
        forget_session_counters(&state.counters, sid);
        counters_tick_with_state(&state, &reg, 0, &[sid.to_string()], |sid, frame| {
            record_push(&pushed, sid, frame)
        });
        let pushes = pushed.lock().unwrap();
        assert_eq!(
            pushes.len(),
            2,
            "after the forget, the next tick pushes again"
        );
        assert_eq!(pushes.last().map(|p| p.0.as_str()), Some(sid));
    }
}
