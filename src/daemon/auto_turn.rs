//! The auto-turn decisions (M48 phase 10a, issue #14): whether a turn
//! counts, is refused, or wakes the chat that started a background task,
//! and what the wake sink does with a `Source::Background` notice.

/// The per-session auto-turn state the two decisions read and write.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AutoTurnState {
    /// Consecutive automatic turns since the last typed turn.
    pub auto_turns: u32,
    /// True after the cap stopped a wake and the pause notice went out.
    pub auto_paused: bool,
}

/// What the ask handler does with an incoming turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnDecision {
    /// Run the turn: a typed turn (`count = false`) resets the counter;
    /// an auto turn (`count = true`) adds one.
    Run,
    /// Refuse the turn before any model call: auto-turns are paused
    /// until the user types. The counter is unchanged.
    Refuse,
}

/// Whether the ask handler runs `turn` against `state` under `cap`:
/// a typed turn always runs and resets; an auto turn runs while under
/// the cap (and only when the cap is above 0), and is refused at or
/// over it.
pub fn decide_turn(state: AutoTurnState, cap: u32, auto: bool) -> TurnDecision {
    if !auto {
        return TurnDecision::Run;
    }
    if cap == 0 || state.auto_turns >= cap {
        return TurnDecision::Refuse;
    }
    TurnDecision::Run
}

/// The counter update `handle_ask` applies to the session when the
/// decision was [`TurnDecision::Run`]: a typed turn resets both fields.
pub fn apply_turn(state: &mut AutoTurnState, auto: bool) {
    if !auto {
        state.auto_turns = 0;
        state.auto_paused = false;
        return;
    }
    state.auto_turns += 1;
}

/// What the wake sink does with a `Source::Background` notice addressed
/// to a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeDecision {
    /// Push `Response::Wake { query }` to the session.
    Wake { query: String },
    /// Push one `Response::SystemMsg` naming the pause, and mark the
    /// session paused until the user types.
    Pause { message: String },
    /// Nothing: auto-turn is off, the session is already paused, the
    /// notice has no session, or the session is unknown or a ghost.
    Nothing,
}

/// The three-way wake decision for a background notice addressed to
/// `session_id`. `history_routed` is whether the history sink appended
/// the notice (the wake only follows a notice the session already has).
/// `state` is `None` when the session is unknown or a ghost.
pub fn decide_wake(
    state: Option<AutoTurnState>,
    cap: u32,
    history_routed: bool,
    title: &str,
) -> WakeDecision {
    let Some(state) = state else {
        return WakeDecision::Nothing;
    };
    if cap == 0 || !history_routed {
        return WakeDecision::Nothing;
    }
    if state.auto_paused {
        return WakeDecision::Nothing;
    }
    if state.auto_turns < cap {
        return WakeDecision::Wake {
            query: wake_query(title),
        };
    }
    WakeDecision::Pause {
        message: pause_message(cap),
    }
}

/// The query the woken client submits as the automatic turn: it names
/// the notice's title and asks the model to continue from the result
/// the notice carries above it.
pub fn wake_query(title: &str) -> String {
    format!(
        "[Auto-turn] {title} arrived — the result is above. \
         Continue the task it belongs to."
    )
}

/// The single pause notice the sink sends when the cap stops a wake.
pub fn pause_message(cap: u32) -> String {
    format!("Auto-turns are paused after {cap} in a row; type a message to resume.")
}

/// The `Response::Error` the ask handler sends when the cap refuses an
/// auto turn: auto-turns stay paused until the user types.
pub fn refusal_message() -> String {
    "Auto-turns are paused until you type a message.".to_string()
}

/// The ask handler's auto-turn check, made before it touches any other
/// session state: apply the auto-turn counter over `session_id`'s
/// interactive state. Returns the decision — [`TurnDecision::Refuse`]
/// means the turn must stop at once, before the upsert, the compaction
/// ladder and any model call, with the counter unchanged.
pub fn count_ask_turn(
    sessions: &crate::daemon::session::SessionStore,
    session_id: &str,
    auto: bool,
    cap: u32,
) -> TurnDecision {
    use crate::daemon::session::with_sessions;
    with_sessions(sessions, |store| {
        let Some(entry) = store.get_mut(session_id) else {
            return TurnDecision::Run;
        };
        let Some(interactive) = entry.as_interactive_mut() else {
            return TurnDecision::Run;
        };
        let state = AutoTurnState {
            auto_turns: interactive.auto_turns,
            auto_paused: interactive.auto_paused,
        };
        let decision = decide_turn(state, cap, auto);
        if decision == TurnDecision::Run {
            let mut state = state;
            apply_turn(&mut state, auto);
            interactive.auto_turns = state.auto_turns;
            interactive.auto_paused = state.auto_paused;
        }
        decision
    })
}

/// The wake sink's delivery: decide what a `Source::Background` notice
/// means for the session it names, and push that frame to the session's
/// presence connections only. `cap` is the live `[chat] max_auto_turns`.
/// The session lock is released before the push happens.
pub fn deliver_wake(
    sessions: &crate::daemon::session::SessionStore,
    presence: &crate::daemon::session::PresenceRegistry,
    notice: &crate::bus::Notice,
    cap: u32,
) {
    use crate::daemon::session::with_sessions;
    use crate::ipc::Response;

    let Some(session_id) = notice.session.as_deref() else {
        return;
    };
    let title = notice.title.clone();
    let frames = {
        let mut frames = Vec::new();
        with_sessions(sessions, |store| {
            let Some(entry) = store.get_mut(session_id) else {
                return;
            };
            let Some(interactive) = entry.as_interactive_mut() else {
                return;
            };
            let state = AutoTurnState {
                auto_turns: interactive.auto_turns,
                auto_paused: interactive.auto_paused,
            };
            match decide_wake(Some(state), cap, true, &title) {
                WakeDecision::Nothing => {}
                WakeDecision::Wake { query } => {
                    frames.push(Response::Wake { query });
                }
                WakeDecision::Pause { message } => {
                    interactive.auto_paused = true;
                    frames.push(Response::SystemMsg(message));
                }
            }
        });
        frames
    };
    for frame in &frames {
        crate::daemon::counters::presence_push_to_session(presence, session_id, frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_turn_pauses_once_at_the_cap() {
        let state = AutoTurnState {
            auto_turns: 5,
            auto_paused: false,
        };
        match decide_turn(state, 5, true) {
            TurnDecision::Refuse => {}
            other => panic!("expected Refuse, got {other:?}"),
        }
        match decide_wake(Some(state), 5, true, "[Background Task Completed]") {
            WakeDecision::Pause { message } => {
                assert!(
                    message.contains("5"),
                    "the pause message names the cap: {message}"
                );
            }
            other => panic!("expected Pause, got {other:?}"),
        }
        // And only once: a paused session wakes nothing further.
        let paused = AutoTurnState {
            auto_turns: 5,
            auto_paused: true,
        };
        assert_eq!(
            decide_wake(Some(paused), 5, true, "[Background Task Completed]"),
            WakeDecision::Nothing,
            "a paused session is not woken or re-paused"
        );
    }

    #[test]
    fn auto_turn_wakes_under_the_cap() {
        let state = AutoTurnState {
            auto_turns: 2,
            auto_paused: false,
        };
        assert_eq!(decide_turn(state, 5, true), TurnDecision::Run);
        match decide_wake(Some(state), 5, true, "[Background Task Completed]") {
            WakeDecision::Wake { query } => {
                assert!(
                    query.starts_with("[Auto-turn] [Background Task Completed]"),
                    "the query names the notice's title: {query}"
                );
            }
            other => panic!("expected Wake, got {other:?}"),
        }
    }

    #[test]
    fn auto_turn_is_off_at_zero() {
        let state = AutoTurnState::default();
        assert_eq!(decide_turn(state, 0, true), TurnDecision::Refuse);
        assert_eq!(
            decide_wake(Some(state), 0, true, "[Background Task Completed]"),
            WakeDecision::Nothing,
            "a cap of 0 never wakes"
        );
    }

    #[test]
    fn typed_turn_resets_the_auto_turn_counter() {
        let mut state = AutoTurnState {
            auto_turns: 4,
            auto_paused: true,
        };
        assert_eq!(decide_turn(state, 5, false), TurnDecision::Run);
        apply_turn(&mut state, false);
        assert_eq!(state.auto_turns, 0, "a typed turn resets the counter");
        assert!(!state.auto_paused, "a typed turn clears the pause");
        // And after the reset, an auto turn runs again.
        assert_eq!(decide_turn(state, 5, true), TurnDecision::Run);
    }

    #[test]
    fn auto_turn_over_the_cap_is_refused() {
        let state = AutoTurnState {
            auto_turns: 6,
            auto_paused: false,
        };
        assert_eq!(decide_turn(state, 5, true), TurnDecision::Refuse);
    }

    #[test]
    fn an_auto_turn_counts() {
        let mut state = AutoTurnState::default();
        apply_turn(&mut state, true);
        assert_eq!(state.auto_turns, 1, "an auto turn adds 1");
    }

    #[test]
    fn a_ghost_session_is_never_woken() {
        assert_eq!(
            decide_wake(None, 5, true, "[Background Task Completed]"),
            WakeDecision::Nothing,
            "a session with no interactive state (unknown or ghost) is not woken"
        );
    }

    #[test]
    fn a_notice_the_history_sink_did_not_take_wakes_nothing() {
        let state = AutoTurnState::default();
        assert_eq!(
            decide_wake(Some(state), 5, false, "[Background Task Completed]"),
            WakeDecision::Nothing,
            "the wake only follows a notice the session's history holds"
        );
    }

    fn stored_state(sessions: &crate::daemon::session::SessionStore, id: &str) -> AutoTurnState {
        crate::daemon::session::with_sessions(sessions, |store| {
            let i = store
                .get(id)
                .and_then(|e| e.as_interactive())
                .expect("an interactive entry");
            AutoTurnState {
                auto_turns: i.auto_turns,
                auto_paused: i.auto_paused,
            }
        })
    }

    #[test]
    fn count_ask_turn_counts_auto_turns_and_resets_on_a_typed_turn() {
        use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("a".to_string(), SessionEntry::new_interactive());
        });

        assert_eq!(count_ask_turn(&sessions, "a", true, 2), TurnDecision::Run);
        assert_eq!(count_ask_turn(&sessions, "a", true, 2), TurnDecision::Run);
        assert_eq!(
            stored_state(&sessions, "a").auto_turns,
            2,
            "each auto turn raises the stored counter"
        );

        // At the cap: refused, stored state unchanged.
        assert_eq!(
            count_ask_turn(&sessions, "a", true, 2),
            TurnDecision::Refuse
        );
        assert_eq!(
            stored_state(&sessions, "a"),
            AutoTurnState {
                auto_turns: 2,
                auto_paused: false
            },
            "a refused auto turn leaves the stored state unchanged"
        );

        // A typed turn resets the counter and the pause flag.
        with_sessions(&sessions, |store| {
            if let Some(i) = store.get_mut("a").and_then(|e| e.as_interactive_mut()) {
                i.auto_paused = true;
            }
        });
        assert_eq!(count_ask_turn(&sessions, "a", false, 2), TurnDecision::Run);
        assert_eq!(
            stored_state(&sessions, "a"),
            AutoTurnState::default(),
            "a typed turn resets auto_turns and auto_paused"
        );
    }

    #[test]
    fn the_pause_message_is_sent_once_and_names_the_cap() {
        let message = pause_message(5);
        assert!(message.contains("5"), "names the cap: {message}");
        assert!(message.contains("pause"), "says paused: {message}");
    }
}
