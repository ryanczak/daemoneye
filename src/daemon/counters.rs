//! Session counters (M37 phase 02b): what the status bar's background, ghost
//! and shell slots show, pushed to a session's presence connections whenever
//! the values change and once at attach.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::daemon::session::PRESENCE_QUEUE;
use crate::ipc::BackgroundRun;
use crate::ipc::Response;
use crate::shell::{Owner, ShellRegistry, with_shells};
use crate::util::UnpoisonExt;

/// The counters one chat session's bar shows. `background` is the session's
/// running `wait: false` commands, `ghosts` the daemon-wide active ghost
/// runs, `shells` the session's open PTY shells, `sandboxes` the live
/// sandbox shells the session or the user owns (05c), and `running` lists
/// those running `wait: false` commands themselves (M52 03d1) — always
/// exactly `background` entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionCounters {
    pub background: u32,
    pub ghosts: u32,
    pub shells: u32,
    pub sandboxes: u32,
    pub running: Vec<BackgroundRun>,
}

/// Compute a session's counters over one shell-registry snapshot.
///
/// `shells` counts shells owned by `Owner::Chat(session_id)` that have not
/// exited; `background` counts, of those, the shells with a command in
/// flight that is either a `wait: false` command (a `dedicated` shell) or a
/// foreground command handed off to the `wait: false` watcher (M53 01b1) —
/// the session's background lines — and `running` lists those commands
/// themselves (M52 03d1): one entry each, sorted by start time then shell
/// id, each with its shell's `user@host:sN` label.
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
    let (shells, background, sandboxes, mut running) = with_shells(reg, |store| {
        let mut shells = 0u32;
        let mut background = 0u32;
        let mut sandboxes = 0u32;
        let mut running = Vec::new();
        for record in store.values() {
            if record.exited_unix.is_some() {
                continue;
            }
            let own = record.owner == Owner::Chat(session_id.to_string());
            if own {
                shells += 1;
                if let Some(in_flight) = &record.in_flight
                    && (record.dedicated || in_flight.handed_off)
                {
                    background += 1;
                    let run = BackgroundRun {
                        shell: record.id.as_str().to_string(),
                        where_label: String::new(),
                        command: one_line_command(&in_flight.cmd),
                        started_unix: in_flight.started_unix,
                    };
                    let facts = (
                        record.host.clone(),
                        record.sandbox.clone(),
                        record.profile.clone(),
                    );
                    running.push((run, facts));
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
        (shells, background, sandboxes, running)
    });
    // The labels may read the passwd database and the config, so they are
    // built after the registry lock is released.
    let mut running: Vec<BackgroundRun> = running
        .drain(..)
        .map(|(mut run, (host, sandbox, profile))| {
            run.where_label = crate::daemon::executor::shell_label::shell_label_for(
                &host,
                sandbox.as_deref(),
                profile.as_deref(),
                Some(&run.shell),
            );
            run
        })
        .collect();
    running.sort_by(|a, b| {
        a.started_unix
            .cmp(&b.started_unix)
            .then_with(|| a.shell.cmp(&b.shell))
    });
    SessionCounters {
        background,
        ghosts: ghosts_active,
        shells,
        sandboxes,
        running,
    }
}

/// The in-flight command as one masked line for the bar: secrets masked, cut
/// to the first non-blank line (with a trailing ` …` when more follow), at
/// most 200 characters cut on a character boundary before that mark.
fn one_line_command(cmd: &str) -> String {
    let masked = crate::ai::filter::mask_sensitive(cmd.trim());
    let (first, more) = match masked.split_once('\n') {
        Some((first, rest)) => (first, !rest.trim().is_empty()),
        None => (masked.as_str(), false),
    };
    let mut line = first.trim().to_string();
    let mut ellipsis = more;
    const MAX: usize = 200;
    if line.chars().count() > MAX {
        line = line.chars().take(MAX).collect();
        ellipsis = true;
    }
    if ellipsis {
        line.push_str(" …");
    }
    line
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
    let frame = Response::SessionCounters {
        background: value.background,
        ghosts: value.ghosts,
        shells: value.shells,
        sandboxes: value.sandboxes,
        running: value.running.clone(),
    };
    {
        let mut tracker = tracker.lock().unwrap_or_log();
        tracker.record_push(session_id, value);
    }
    push(&frame);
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
    // The stamp pass first (issue #42): a shell whose host died on its own
    // is stamped exited before the counters read the registry, so the
    // values pushed in this same tick already leave it out.
    let now = crate::shell::now_unix();
    crate::shell::stamp_dead_hosts(reg, now);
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
        if tracker.wants_push(&sid, value.clone()) {
            tracker.record_push(&sid, value.clone());
            push(
                &sid,
                &Response::SessionCounters {
                    background: value.background,
                    ghosts: value.ghosts,
                    shells: value.shells,
                    sandboxes: value.sandboxes,
                    running: value.running,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::session::PresenceConnection;
    use crate::shell::{ShellId, ShellRecord, set_in_flight, set_in_flight_handed_off};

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
            last_launch: None,
        }
    }

    /// A daemon-host shell's label, `user@host:sN`, as the approval panel
    /// names it.
    fn local_label(shell: &str) -> String {
        crate::daemon::executor::shell_label::shell_label_for(
            &crate::host::HostId::Local,
            None,
            None,
            Some(shell),
        )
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
                running: Vec::new(),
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

    /// A foreground command handed off to the `wait: false` watcher (M53
    /// 01b1) runs on the session's ordinary shell, which is not dedicated:
    /// it still counts as a background line.
    #[test]
    fn a_handed_off_command_counts_as_background() {
        let reg = registry_with(vec![record(
            7,
            Owner::Chat("sess".to_string()),
            false,
            false,
        )]);
        set_in_flight_handed_off(&reg, &ShellId::from_index(7), "sleep 100", 1234, true);
        let c = counters_for_session(&reg, "sess", 0);
        assert_eq!(
            c.background, 1,
            "the handed-off command counts once in background"
        );
        assert_eq!(
            c.running,
            vec![BackgroundRun {
                shell: "s7".to_string(),
                where_label: local_label("s7"),
                command: "sleep 100".to_string(),
                started_unix: 1234,
            }],
            "it appears in running with its shell id and command"
        );
    }

    /// The running list (M52 03d1) counts exactly the shells `background`
    /// counts — the session's own, live, dedicated, in-flight — one entry
    /// each, sorted by start time then shell id.
    #[test]
    fn background_runs_list_the_sessions_running_wait_false_commands() {
        let reg = registry_with(vec![
            // Own, dedicated, in flight: a background run.
            record(2, Owner::Chat("sess".to_string()), true, false),
            // Own, dedicated, in flight, started earlier: sorts first.
            record(4, Owner::Chat("sess".to_string()), true, false),
            // Own, in flight, but not dedicated: a foreground command.
            record(1, Owner::Chat("sess".to_string()), false, false),
            // Another session's dedicated in-flight shell.
            record(3, Owner::Chat("other".to_string()), true, false),
            // Own dedicated in flight, but exited: gone.
            record(5, Owner::Chat("sess".to_string()), true, true),
        ]);
        set_in_flight(&reg, &ShellId::from_index(2), "sleep 60", 100);
        set_in_flight(&reg, &ShellId::from_index(4), "make", 50);
        set_in_flight(&reg, &ShellId::from_index(1), "grep -r pattern .", 30);
        set_in_flight(&reg, &ShellId::from_index(3), "sleep 60", 70);
        set_in_flight(&reg, &ShellId::from_index(5), "sleep 60", 90);
        let c = counters_for_session(&reg, "sess", 0);
        assert_eq!(
            c.running,
            vec![
                BackgroundRun {
                    shell: "s4".to_string(),
                    where_label: local_label("s4"),
                    command: "make".to_string(),
                    started_unix: 50,
                },
                BackgroundRun {
                    shell: "s2".to_string(),
                    where_label: local_label("s2"),
                    command: "sleep 60".to_string(),
                    started_unix: 100,
                },
            ],
            "the two background runs, earliest start first"
        );
        assert_eq!(
            c.background,
            c.running.len() as u32,
            "background always equals the running list's length"
        );
    }

    /// The bar shows one line per run: secrets masked, only the first line,
    /// a trailing ` …` when either more lines follow or the line was cut, and
    /// never more than 200 characters.
    #[test]
    fn a_background_run_shows_one_masked_line() {
        let reg = registry_with(vec![record(
            2,
            Owner::Chat("sess".to_string()),
            true,
            false,
        )]);
        set_in_flight(
            &reg,
            &ShellId::from_index(2),
            "psql postgres://admin:hunter2@db/prod\n\\dt\n\\q",
            100,
        );
        let c = counters_for_session(&reg, "sess", 0);
        let command = &c.running[0].command;
        assert!(
            !command.contains("hunter2"),
            "the secret is masked: {command:?}"
        );
        assert!(!command.contains('\n'), "one line only: {command:?}");
        assert!(
            command.ends_with(" …"),
            "the later lines become the ellipsis: {command:?}"
        );

        set_in_flight(&reg, &ShellId::from_index(2), &"x".repeat(500), 101);
        let c = counters_for_session(&reg, "sess", 0);
        let command = &c.running[0].command;
        assert!(
            command.chars().count() <= 200 + " …".chars().count(),
            "at most 200 characters plus the ellipsis: {len}",
            len = command.chars().count()
        );
        assert!(command.ends_with(" …"), "the cut is announced: {command:?}");
    }

    #[test]
    fn tracker_pushes_a_value_once_and_again_on_change() {
        let mut tracker = CountersTracker::default();
        let first = SessionCounters {
            background: 0,
            ghosts: 1,
            shells: 2,
            sandboxes: 0,
            running: Vec::new(),
        };
        assert!(
            tracker.wants_push("s", first.clone()),
            "the first value pushes"
        );
        tracker.record_push("s", first.clone());
        assert!(
            !tracker.wants_push("s", first.clone()),
            "the same value does not push again"
        );
        let changed = SessionCounters {
            background: 1,
            ghosts: 1,
            shells: 2,
            sandboxes: 0,
            running: Vec::new(),
        };
        assert!(
            tracker.wants_push("s", changed.clone()),
            "a new value pushes"
        );
        tracker.record_push("s", changed.clone());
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
            running: Vec::new(),
        };
        tracker.record_push("s", before);
        let after = SessionCounters {
            background: 2,
            ghosts: 1,
            shells: 3,
            sandboxes: 2,
            running: Vec::new(),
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
            running: Vec::new(),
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
            running: Vec::new(),
        };
        {
            let mut tracker = a.counters.lock().unwrap_or_log();
            assert!(tracker.wants_push("sess", value.clone()));
            tracker.record_push("sess", value.clone());
        }
        let a_holds = a
            .counters
            .lock()
            .unwrap_or_log()
            .wants_push("sess", value.clone());
        let b_holds = b.counters.lock().unwrap_or_log().wants_push("sess", value);
        assert!(!a_holds, "state A's tracker recorded the value");
        assert!(b_holds, "state B's tracker does not hold state A's record");
    }

    /// Issue #42: the tick's stamp pass runs before the counters read the
    /// registry, so a session whose shell's host died on its own gets a
    /// pushed count that already leaves the dead shell out, and the record
    /// is stamped as a side effect of the tick.
    #[test]
    fn the_counters_tick_leaves_out_a_shell_whose_host_died() {
        let sid = "m52-dead-host";
        let (_home, _dir) = crate::test_home();
        let state = crate::daemon::state::DaemonState::new_for_test(Config::default());
        let reg = registry_with(vec![
            record(1, Owner::Chat(sid.to_string()), false, false),
            record(2, Owner::Chat(sid.to_string()), false, false),
        ]);
        // Hold s1's lock like a live host; s2's lock nobody holds, so the
        // real probe reads s2's host dead.
        let shells_dir = crate::shell::socket_path("s1")
            .parent()
            .expect("a socket path has a directory")
            .to_path_buf();
        assert!(
            shells_dir.starts_with(&_dir),
            "the locks live under the test HOME: {shells_dir:?}"
        );
        std::fs::create_dir_all(&shells_dir).unwrap();
        let s1_lock = shells_dir.join("s1.lock");
        let _held = crate::instance::InstanceLock::acquire(&s1_lock).unwrap();

        type PushLog = Mutex<Vec<u32>>;
        let pushed: PushLog = Mutex::new(Vec::new());
        {
            let mut tracker = state.counters.lock().unwrap_or_log();
            counters_tick(&reg, 0, &[sid.to_string()], &mut tracker, |_sid, frame| {
                if let Response::SessionCounters { shells, .. } = frame {
                    pushed.lock().unwrap().push(*shells);
                }
            });
        }
        assert_eq!(
            pushed.lock().unwrap().last().copied(),
            Some(2),
            "the positive control: both shells count before any stamp"
        );

        // The tick stamps, then counts: one pushed frame, shells = 1, and
        // the dead record carries the stamp.
        counters_tick_with_state(&state, &reg, 0, &[sid.to_string()], |_sid, frame| {
            if let Response::SessionCounters { shells, .. } = frame {
                pushed.lock().unwrap().push(*shells);
            }
        });
        let pushes = pushed.lock().unwrap();
        assert_eq!(
            pushes.last().copied(),
            Some(1),
            "the tick's pushed shells count leaves the dead host's shell out"
        );
        assert!(
            with_shells(&reg, |store| store["s2"].exited_unix.is_some()),
            "the dead host's record is stamped by the tick"
        );
    }

    /// bug-02b-1, the production tick-and-forget pair: after an attach's
    /// record, a tick with the same counts pushes nothing; after the forget,
    /// the next tick pushes again. Drives the production
    /// [`counters_tick_with_state`] and [`forget_session_counters`] — the
    /// same seam the startup loop and the attach handler call — against a
    /// test state's tracker.
    #[test]
    fn a_tick_after_an_attach_pushes_nothing_and_after_the_forget_pushes_again() {
        // A test HOME, and a shell started now: the tick's stamp pass
        // (issue #42) probes a record only past its grace, and its probe
        // takes the shell's lock file under HOME. With the old start of 1
        // and the real HOME, the result hung on whether the real
        // `var/run/shells` existed, and the probe left a lock file there.
        let (_home, _dir) = crate::test_home();
        let sid = "m37-tick-forget";
        let state = crate::daemon::state::DaemonState::new_for_test(Config::default());
        let mut live = record(40, Owner::Chat(sid.to_string()), false, false);
        live.started_unix = crate::shell::now_unix();
        let reg = registry_with(vec![live]);
        type PushLog = Mutex<Vec<(String, u32, u32, u32, u32)>>;
        let pushed: PushLog = Mutex::new(Vec::new());
        let record_push = |pushed: &PushLog, sid: &str, frame: &Response| {
            if let Response::SessionCounters {
                background,
                ghosts,
                shells,
                sandboxes,
                ..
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
