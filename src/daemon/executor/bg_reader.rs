//! Background shell reads (M48 phase 09, #14): `watch_shell` and
//! `read_shell_screen` with `background: true` return at once, and the wait
//! runs in a daemon task whose result is published as a `Background` notice
//! addressed to the session that asked. A child module of
//! `dispatch_shells.rs`, whose `background: true` arm calls [`start`].

use std::future::Future;
use std::sync::Arc;

use crate::ai::ShellCall;
use crate::bus::{Bus, Notice, Severity, Source};
use crate::daemon::executor::knowledge;
use crate::daemon::session::{SessionStore, with_sessions};
use crate::shell::ShellRegistry;

/// The title a background read's notice carries — the line that opens the
/// message the session receives.
pub(super) const BACKGROUND_READ_TITLE: &str = "[Background Watch Completed]";

/// The refusals every `background: true` call meets before its own checks:
/// a ghost has no idle chat to wake, and a call with no session has no one
/// to deliver to. `Ok` is the session the result goes to.
pub(super) fn background_session<'a>(
    tool: &str,
    is_ghost: bool,
    session_id: Option<&'a str>,
) -> Result<&'a str, String> {
    if is_ghost {
        return Err(format!(
            "Error: a Ghost Shell cannot call {tool} with background: true — a ghost \
             has no idle chat to wake when the wait ends. Call it without background."
        ));
    }
    session_id.ok_or_else(|| {
        format!(
            "Error: {tool} with background: true needs a chat session to deliver its \
             result to. Call it without background."
        )
    })
}

/// A `background: true` `watch_shell` or `read_shell_screen`: refuse at once
/// what the call can never do, otherwise start the reader in a daemon task
/// and answer that its result will arrive as a message. Any other call is
/// not background, and gets an error naming that.
pub(super) fn start(
    call: &ShellCall,
    shells: &ShellRegistry,
    is_ghost: bool,
    session_id: Option<&str>,
    bus: &Arc<Bus>,
    sessions: &SessionStore,
) -> String {
    let tool = match call {
        ShellCall::WatchShell { .. } => "watch_shell",
        _ => "read_shell_screen",
    };
    let session = match background_session(tool, is_ghost, session_id) {
        Ok(session) => session.to_string(),
        Err(msg) => return msg,
    };
    let (bus, sessions, reg) = (Arc::clone(bus), sessions.clone(), shells.clone());
    match call {
        ShellCall::WatchShell {
            shell,
            pattern,
            timeout_secs,
            background: true,
        } => {
            if let Err(msg) = knowledge::watch_shell_precheck(shells, shell, pattern.as_deref()) {
                return msg;
            }
            let (id, pattern, timeout_secs) = (shell.clone(), pattern.clone(), *timeout_secs);
            spawn_background_read(bus, sessions, session, tool, shell.clone(), async move {
                knowledge::watch_shell_with(
                    &reg,
                    &id,
                    pattern.as_deref(),
                    timeout_secs,
                    knowledge::WATCH_POLL,
                    knowledge::WATCH_START_GRACE,
                )
                .await
            });
            accepted_text(tool, shell)
        }
        ShellCall::ReadShellScreen {
            shell,
            lines,
            scrollback,
            pattern,
            annotated,
            wait_for,
            settle_ms,
            timeout_secs,
            background: true,
        } => {
            if wait_for.is_none() && settle_ms.is_none() {
                return "Error: read_shell_screen with background: true needs wait_for or \
                        settle_ms — without one there is nothing to wait for. Call it \
                        without background."
                    .to_string();
            }
            if let Err(msg) = knowledge::read_shell_screen_precheck(
                shells,
                shell,
                pattern.as_deref(),
                wait_for.as_deref(),
            ) {
                return msg;
            }
            let (id, pattern, wait_for) = (shell.clone(), pattern.clone(), wait_for.clone());
            let (lines, scrollback, annotated, settle_ms, timeout_secs) =
                (*lines, *scrollback, *annotated, *settle_ms, *timeout_secs);
            spawn_background_read(bus, sessions, session, tool, shell.clone(), async move {
                knowledge::read_shell_screen_in(
                    &reg,
                    &id,
                    lines,
                    scrollback,
                    pattern.as_deref(),
                    annotated,
                    wait_for.as_deref(),
                    settle_ms,
                    timeout_secs,
                    knowledge::SCREEN_TIMEOUT,
                )
                .await
            });
            accepted_text(tool, shell)
        }
        _ => format!("Error: {tool} was not called with background: true."),
    }
}

/// What an accepted background call answers at once.
pub(super) fn accepted_text(tool: &str, shell: &str) -> String {
    format!(
        "{tool} {shell}: waiting in the background. When the wait ends, its result \
         arrives in this conversation as a {BACKGROUND_READ_TITLE} message."
    )
}

/// The notice a finished background read publishes: addressed to the origin
/// session only, its body the reader's own (already masked) result, `Error`
/// when that result is an `Error:` text and `Info` otherwise.
pub(super) fn background_read_notice(
    session_id: &str,
    tool: &str,
    shell: &str,
    result: &str,
) -> Notice {
    let severity = if result.starts_with("Error:") {
        Severity::Error
    } else {
        Severity::Info
    };
    Notice::new(
        severity,
        Source::Background,
        format!("{tool}:{shell}"),
        BACKGROUND_READ_TITLE,
    )
    .session(session_id)
    .body(result)
    .label("tool", tool)
    .label("shell", shell)
}

/// Publish a finished background read's result to the session that asked —
/// or nothing, when that session is gone. The session lock is released
/// before the publish (`Bus::publish` refuses a caller holding it). True
/// when a notice was published.
pub(super) fn deliver_background_read(
    bus: &Bus,
    sessions: &SessionStore,
    session_id: &str,
    tool: &str,
    shell: &str,
    result: &str,
) -> bool {
    let present = with_sessions(sessions, |store| store.contains_key(session_id));
    if !present {
        return false;
    }
    bus.publish(background_read_notice(session_id, tool, shell, result));
    true
}

/// Run `read` — the reader with its own bounds — in a detached daemon task,
/// and deliver its result when it ends.
pub(super) fn spawn_background_read<F>(
    bus: Arc<Bus>,
    sessions: SessionStore,
    session_id: String,
    tool: &'static str,
    shell: String,
    read: F,
) where
    F: Future<Output = String> + Send + 'static,
{
    tokio::spawn(async move {
        let result = read.await;
        deliver_background_read(&bus, &sessions, &session_id, tool, &shell, &result);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::session::SessionEntry;
    use crate::shell::{Owner, ShellId, ShellRecord, with_shells};
    use std::time::{Duration, Instant};

    /// A store holding one interactive entry per id, and a bus whose history
    /// sink delivers into that store.
    fn bus_and_sessions(ids: &[&str]) -> (Arc<Bus>, SessionStore) {
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            for id in ids {
                store.insert(id.to_string(), SessionEntry::new_interactive());
            }
        });
        let bus = crate::daemon::notice_sinks::test_bus(sessions.clone(), Severity::Warning);
        (bus, sessions)
    }

    /// The last message `id`'s history holds, if any.
    fn last_message(sessions: &SessionStore, id: &str) -> Option<String> {
        with_sessions(sessions, |store| {
            store
                .get(id)
                .and_then(|e| e.history.messages.last().map(|m| m.content.clone()))
        })
    }

    /// Poll `id`'s history for a message starting with the background title,
    /// for at most 10 s.
    async fn await_delivery(sessions: &SessionStore, id: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(m) = last_message(sessions, id)
                && m.starts_with(BACKGROUND_READ_TITLE)
            {
                return m;
            }
            assert!(Instant::now() < deadline, "no delivery within 10 s");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// A chat-owned registry record for `s<index>`.
    fn insert(reg: &ShellRegistry, index: u32, started_unix: u64) {
        with_shells(reg, |store| {
            store.insert(
                format!("s{index}"),
                ShellRecord {
                    id: ShellId::from_index(index),
                    owner: Owner::Chat("bg-test".into()),
                    host: crate::host::HostId::Local,
                    sandbox: None,
                    profile: None,
                    started_unix,
                    dedicated: false,
                    exited_unix: None,
                    last_foreground: None,
                    in_flight: None,
                    last_programs: Vec::new(),
                    sudo_ok_unix: None,
                    last_launch: None,
                },
            );
        });
    }

    /// Hold the per-id instance lock so the shell's host reads as alive; the
    /// host is gone once the returned guard drops.
    fn hold_lock(id: &str) -> crate::daemon::instance::InstanceLock {
        crate::daemon::instance::InstanceLock::acquire(&crate::shell::lock_path(id))
            .expect("acquiring the per-id lock")
    }

    /// Append one cast output event to `id`'s recording.
    fn append_event(id: &str, started_unix: u64, t: f64, payload: &str) {
        use std::io::Write as _;
        let path = crate::shell::cast_path(id, started_unix);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("creating the shell logs dir");
        }
        let line = format!(
            "[{t}, \"o\", {}]\n",
            serde_json::to_string(payload).expect("a string encodes")
        );
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .expect("opening the cast");
        f.write_all(line.as_bytes()).expect("appending the event");
    }

    fn watch(shell: &str, pattern: Option<&str>, timeout_secs: u64) -> ShellCall {
        ShellCall::WatchShell {
            shell: shell.into(),
            pattern: pattern.map(str::to_string),
            timeout_secs,
            background: true,
        }
    }

    async fn run(
        call: &ShellCall,
        reg: &ShellRegistry,
        is_ghost: bool,
        bus: &Arc<Bus>,
        sessions: &SessionStore,
    ) -> String {
        start(call, reg, is_ghost, Some("bg-test"), bus, sessions)
    }

    /// A ghost has no idle chat to wake, so `background: true` is refused at
    /// once, before any shell lookup.
    #[tokio::test]
    async fn watch_shell_background_is_refused_to_a_ghost() {
        let (_home, _dir) = crate::test_home();
        let (bus, sessions) = bus_and_sessions(&["bg-test"]);
        let text = run(
            &watch("s9", None, 1),
            &ShellRegistry::default(),
            true,
            &bus,
            &sessions,
        )
        .await;
        assert!(
            text.starts_with("Error:") && text.contains("background"),
            "a ghost's background call is refused by name: {text}"
        );
    }

    /// A background screen read needs something to wait for.
    #[tokio::test]
    async fn read_shell_screen_background_needs_a_wait() {
        let (_home, _dir) = crate::test_home();
        let (bus, sessions) = bus_and_sessions(&["bg-test"]);
        let reg = ShellRegistry::default();
        insert(&reg, 4, 1_788_470_004);
        let call = ShellCall::ReadShellScreen {
            shell: "s4".into(),
            lines: None,
            scrollback: None,
            pattern: None,
            annotated: false,
            wait_for: None,
            settle_ms: None,
            timeout_secs: None,
            background: true,
        };
        let text = run(&call, &reg, false, &bus, &sessions).await;
        assert!(
            text.starts_with("Error:") && text.contains("wait_for"),
            "a background read with nothing to wait for is refused: {text}"
        );
    }

    /// The foreground's own refusal text comes back at once for an unknown
    /// shell, and nothing is ever delivered.
    #[tokio::test]
    async fn background_watch_refuses_an_unknown_shell_at_once() {
        let (_home, _dir) = crate::test_home();
        let (bus, sessions) = bus_and_sessions(&["bg-test"]);
        let reg = ShellRegistry::default();
        let text = run(&watch("s9", Some("READY"), 1), &reg, false, &bus, &sessions).await;
        let foreground = knowledge::watch_shell_precheck(&reg, "s9", Some("READY"))
            .expect_err("the unknown shell is refused in the foreground too");
        assert_eq!(text, foreground, "the refusal is the foreground's own");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            last_message(&sessions, "bg-test"),
            None,
            "no task was started"
        );
    }

    /// The call returns before the watched output exists; the match arrives
    /// later as a message in the session that asked.
    #[tokio::test]
    async fn background_watch_returns_at_once_and_delivers_later() {
        let (_home, _dir) = crate::test_home();
        let (bus, sessions) = bus_and_sessions(&["bg-test"]);
        let reg = ShellRegistry::default();
        let started = 1_788_470_005;
        insert(&reg, 5, started);
        append_event("s5", started, 1.0, "warming up\n");
        let _lock = hold_lock("s5");

        let begun = Instant::now();
        let text = run(
            &watch("s5", Some("READY"), 30),
            &reg,
            false,
            &bus,
            &sessions,
        )
        .await;
        assert!(
            begun.elapsed() < Duration::from_secs(1),
            "a background watch returns at once"
        );
        assert!(
            text.contains("background") && text.contains(BACKGROUND_READ_TITLE),
            "the answer names the coming message: {text}"
        );

        tokio::time::sleep(Duration::from_millis(1500)).await;
        append_event("s5", started, 2.0, "READY to go\n");
        let delivered = await_delivery(&sessions, "bg-test").await;
        assert!(
            delivered.contains("READY to go"),
            "the watch's result reaches the session: {delivered}"
        );
    }

    /// A shell whose host goes away mid-wait ends the watch, and the session
    /// hears about it.
    #[tokio::test]
    async fn background_watch_of_a_shell_that_goes_away_ends_with_a_notice() {
        let (_home, _dir) = crate::test_home();
        let (bus, sessions) = bus_and_sessions(&["bg-test"]);
        let reg = ShellRegistry::default();
        let started = 1_788_470_006;
        insert(&reg, 6, started);
        append_event("s6", started, 1.0, "running\n");
        let lock = hold_lock("s6");

        run(
            &watch("s6", Some("NEVER"), 300),
            &reg,
            false,
            &bus,
            &sessions,
        )
        .await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        drop(lock);

        let delivered = await_delivery(&sessions, "bg-test").await;
        assert!(
            delivered.contains("s6"),
            "the message names the shell that went away: {delivered}"
        );
    }

    /// A session that is gone when the wait ends gets nothing.
    #[tokio::test]
    async fn background_read_for_a_gone_session_publishes_nothing() {
        let (_home, _dir) = crate::test_home();
        let (bus, sessions) = bus_and_sessions(&["other"]);
        let published =
            deliver_background_read(&bus, &sessions, "gone", "watch_shell", "s3", "matched");
        assert!(!published, "nothing is published for a gone session");
        assert_eq!(
            last_message(&sessions, "other"),
            None,
            "no other session receives it"
        );
    }

    /// The result reaches the session that asked, and only that session.
    #[tokio::test]
    async fn background_read_reaches_only_the_origin_session() {
        let (_home, _dir) = crate::test_home();
        let (bus, sessions) = bus_and_sessions(&["origin", "other"]);
        let published = deliver_background_read(
            &bus,
            &sessions,
            "origin",
            "watch_shell",
            "s3",
            "watch_shell s3: matched",
        );
        assert!(published, "a live session's result is published");
        let got = last_message(&sessions, "origin").expect("the origin session receives it");
        assert!(
            got.starts_with(BACKGROUND_READ_TITLE) && got.contains("watch_shell s3: matched"),
            "the title then the reader's own result: {got}"
        );
        assert_eq!(
            last_message(&sessions, "other"),
            None,
            "another session gets nothing"
        );
    }

    /// An `Error:` result is an error notice; anything else is info.
    #[test]
    fn background_read_error_is_an_error_notice() {
        let err = background_read_notice(
            "a",
            "read_shell_screen",
            "s2",
            "Error: shell s2 did not answer",
        );
        assert_eq!(err.severity, Severity::Error);
        assert_eq!(err.source, Source::Background);
        assert_eq!(err.session.as_deref(), Some("a"));
        assert_eq!(err.name, "read_shell_screen:s2");
        let ok = background_read_notice("a", "watch_shell", "s2", "watch_shell s2: matched");
        assert_eq!(ok.severity, Severity::Info);
    }
}
