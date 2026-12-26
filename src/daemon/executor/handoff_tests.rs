//! Tests for the foreground hand-off (M53 phase 01a), against real
//! in-process PTY hosts.

use super::*;
use crate::bus::Severity;
use crate::daemon::counters::counters_for_session;
use crate::daemon::notice_sinks;
use crate::daemon::session::SessionEntry;
use crate::shell::{PtyBackend, bind, lock_path, serve, socket_path, with_shells};
use anyhow::Context;

const ROWS: u16 = 24;
const COLS: u16 = 80;

/// A real in-process PTY host serving `id`'s socket.
async fn spawn_in_process_host(id: ShellId) -> anyhow::Result<()> {
    let dir = tempfile::tempdir().context("tempdir for cast")?;
    let cast = dir.path().join(format!("{}.cast", id.as_str()));
    let backend =
        PtyBackend::spawn("bash", &[], ROWS, COLS, 100, &cast, 0).context("spawning bash")?;
    let lock = crate::daemon::instance::InstanceLock::acquire(&lock_path(id.as_str()))
        .context("holding the per-id instance lock")?;
    let listener = bind(&socket_path(id.as_str()))
        .await
        .context("binding the in-process host's socket")?;
    tokio::spawn(serve(listener, Arc::clone(&backend)));
    std::mem::forget(lock);
    std::mem::forget(dir);
    Ok(())
}

/// A store holding one interactive session, with a chat attached or not.
fn store_with(session_id: &str, attached: bool) -> SessionStore {
    let sessions = SessionStore::new();
    let mut entry = SessionEntry::new_interactive();
    if let Some(i) = entry.as_interactive_mut() {
        i.chat_attached = attached;
    }
    with_sessions(&sessions, |store| {
        store.insert(session_id.to_string(), entry);
    });
    sessions
}

/// Every message in the session's history, joined.
fn history(sessions: &SessionStore, session_id: &str) -> String {
    with_sessions(sessions, |store| {
        store
            .get(session_id)
            .map(|e| {
                e.history
                    .messages
                    .iter()
                    .map(|m| m.content.clone())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    })
}

async fn run(
    reg: &ShellRegistry,
    session_id: &str,
    cmd: &str,
    timeout_secs: Option<u64>,
    handoff: Option<HandOff>,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    let mut client = super::super::client::NoClient;
    run_in_shell_handing_off(
        reg,
        Owner::Chat(session_id.to_string()),
        cmd,
        5,
        None,
        timeout_secs,
        "call-1",
        &mut client,
        crate::host::HostId::Local,
        spawn_in_process_host,
        handoff,
    )
    .await
}

fn handoff(sessions: &SessionStore, session_id: &str, after: Duration) -> HandOff {
    HandOff {
        bus: notice_sinks::test_bus(sessions.clone(), Severity::Warning),
        sessions: sessions.clone(),
        session_id: session_id.to_string(),
        after,
        reader_deadline: BACKGROUND_CMD_TIMEOUT,
        wake: wake_for(session_id),
    }
}

/// Wait up to `secs` for the session history to contain `needle`.
async fn wait_for(sessions: &SessionStore, session_id: &str, needle: &str, secs: u64) -> String {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let told = history(sessions, session_id);
        if told.contains(needle) || tokio::time::Instant::now() > deadline {
            return told;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The run id a hand-off result names after "/stop ".
fn stop_id(text: &str) -> String {
    text.split("To stop it: /stop ")
        .nth(1)
        .and_then(|rest| rest.split('.').next())
        .unwrap_or_else(|| panic!("no stop instruction: {text}"))
        .to_string()
}

/// bug-01b2-1: a stop ends the run's reader. Left alive, it would reach its
/// deadline (shortened here through the hand-off's own `reader_deadline`)
/// and type a Ctrl-C into the shell's next command.
#[tokio::test]
async fn a_stopped_run_types_nothing_into_its_shell_afterwards() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-stray";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let mut h = handoff(&sessions, session_id, Duration::from_millis(300));
    h.reader_deadline = Duration::from_secs(4);
    let (shell, result) = run(
        &reg,
        session_id,
        "sleep 30; echo NOT_REACHED",
        None,
        Some(h),
    )
    .await
    .expect("the call returns");
    crate::daemon::run::request_stop(&stop_id(&result.text)).expect("the sentinel is written");
    let told = wait_for(&sessions, session_id, "stopped with /stop", 10).await;
    assert!(
        told.contains("stopped with /stop"),
        "the stop resolves the run: {told}"
    );

    // The same shell's next command outlives the stopped run's deadline.
    let (next_shell, next) = run(&reg, session_id, "sleep 4; echo SURVIVED", Some(20), None)
        .await
        .expect("the next command runs");
    assert_eq!(
        next_shell.as_str(),
        shell.as_str(),
        "the next command reuses the shell"
    );
    assert!(next.text.contains("SURVIVED"), "{}", next.text);
    assert_eq!(next.exit_code, 0, "{}", next.text);
}

/// bug-01b2-1: a command that survives the interrupt keeps its run until it
/// ends on its own; nothing resolves it on elapsed time.
#[tokio::test]
async fn a_command_that_survives_the_interrupt_keeps_its_run() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-survive";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(300));
    let (shell, result) = run(
        &reg,
        session_id,
        "sh -c 'trap \"\" INT; sleep 14'",
        None,
        Some(h),
    )
    .await
    .expect("the call returns");
    let id_text = stop_id(&result.text);
    crate::daemon::run::request_stop(&id_text).expect("the sentinel is written");
    tokio::time::sleep(Duration::from_secs(12)).await;
    assert!(
        !history(&sessions, session_id).contains("Background Task Completed"),
        "no completion yet: {}",
        history(&sessions, session_id)
    );
    let busy = with_shells(&reg, |store| {
        store
            .get(shell.as_str())
            .is_some_and(|r| r.in_flight.is_some())
    });
    assert!(busy, "the run is still in flight 12 s after the stop");
    let told = wait_for(&sessions, session_id, "Background Task Completed", 13).await;
    assert!(told.contains("finished with exit code 0"), "{told}");
    assert!(!told.contains("stopped with /stop"), "{told}");
    let run_id = RunId::parse(&id_text).expect("the id parses");
    assert!(!crate::daemon::run::sentinel_present(&run_id));
}

#[tokio::test]
async fn a_long_foreground_command_is_handed_off() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-long";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(400));
    let (shell, result) = run(
        &reg,
        session_id,
        "sleep 2; echo HANDOFF_DONE; sh -c 'exit 5'",
        None,
        Some(h),
    )
    .await
    .expect("the call returns");
    assert!(
        result
            .text
            .starts_with(&format!("still running in {}", shell.as_str())),
        "{}",
        result.text
    );
    assert!(
        result.text.contains("[Background Task Completed]"),
        "{}",
        result.text
    );
    assert!(
        !history(&sessions, session_id).contains("HANDOFF_DONE"),
        "not finished yet"
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let told = loop {
        let told = history(&sessions, session_id);
        if told.contains("HANDOFF_DONE") || tokio::time::Instant::now() > deadline {
            break told;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(
        told.contains("HANDOFF_DONE"),
        "the completion notice carries the output: {told}"
    );
    assert!(
        told.contains("exit code 5"),
        "and the real exit code: {told}"
    );
    let open = with_shells(&reg, |store| {
        store
            .get(shell.as_str())
            .is_some_and(|r| r.exited_unix.is_none() && r.in_flight.is_none())
    });
    assert!(open, "the shell stays open, its run mark cleared");
}

/// A foreground command handed off to the watcher (M53 01b1) shows as a
/// background line — it is in `running` — until the completion notice lands in
/// the session's history.
#[tokio::test]
async fn a_handed_off_command_shows_until_it_ends() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-shows";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(400));
    let (shell, result) = run(&reg, session_id, "sleep 2; echo SHOW_DONE", None, Some(h))
        .await
        .expect("the call returns");
    assert!(
        result
            .text
            .starts_with(&format!("still running in {}", shell.as_str())),
        "{}",
        result.text
    );
    let while_running = counters_for_session(&reg, session_id, 0);
    assert_eq!(
        while_running
            .running
            .iter()
            .filter(|r| r.shell == shell.as_str())
            .count(),
        1,
        "the handed-off shell is in running while the command runs: {:?}",
        while_running.running
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let told = loop {
        let told = history(&sessions, session_id);
        if told.contains("SHOW_DONE") || tokio::time::Instant::now() > deadline {
            break told;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(told.contains("SHOW_DONE"), "the completion notice: {told}");
    let after = counters_for_session(&reg, session_id, 0);
    assert!(
        after.running.is_empty(),
        "the ended run is off the board: {:?}",
        after.running
    );
}

#[tokio::test]
async fn a_quick_foreground_command_is_unchanged() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-quick";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_secs(40));
    let (_, result) = run(
        &reg,
        session_id,
        "printf 'QUICK\\n'; sh -c 'exit 3'",
        None,
        Some(h),
    )
    .await
    .expect("the call returns");
    assert!(result.text.contains("QUICK"), "{}", result.text);
    assert_eq!(result.exit_code, 3);
    assert!(!result.text.contains("still running"), "{}", result.text);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !history(&sessions, session_id).contains("Background Task Completed"),
        "no completion notice for a command that finished in the call"
    );
}

#[tokio::test]
async fn a_call_without_a_chat_is_not_handed_off() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-ask";
    let sessions = store_with(session_id, false);
    let bus = notice_sinks::test_bus(sessions.clone(), Severity::Warning);
    assert!(
        handoff_in(15, None, false, Some(session_id), &sessions, &bus).is_none(),
        "no chat attached"
    );
    let attached = store_with(session_id, true);
    assert!(
        handoff_in(15, None, true, Some(session_id), &attached, &bus).is_none(),
        "a ghost"
    );
    assert!(
        handoff_in(15, None, false, None, &attached, &bus).is_none(),
        "no session"
    );

    // With no hand-off, the run is today's: interrupted at its timeout.
    let reg = ShellRegistry::default();
    let err = run(&reg, session_id, "sleep 5", Some(1), None)
        .await
        .expect_err("it times out");
    let text = format!("{err:#}");
    assert!(text.contains("limit"), "{text}");
}

#[tokio::test]
async fn handoff_secs_zero_keeps_the_old_timeout() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-zero";
    let sessions = store_with(session_id, true);
    let bus = notice_sinks::test_bus(sessions.clone(), Severity::Warning);
    assert!(handoff_in(0, None, false, Some(session_id), &sessions, &bus).is_none());
    assert!(
        handoff_in(0, Some(30), false, Some(session_id), &sessions, &bus).is_none(),
        "an explicit timeout does not turn the hand-off back on"
    );
    let on = handoff_in(15, None, false, Some(session_id), &sessions, &bus).expect("on");
    assert_eq!(on.after, Duration::from_secs(15));
    let explicit = handoff_in(15, Some(90), false, Some(session_id), &sessions, &bus).expect("on");
    assert_eq!(
        explicit.after,
        Duration::from_secs(90),
        "the call's timeout is the point"
    );
    let capped =
        handoff_in(15, Some(99_999), false, Some(session_id), &sessions, &bus).expect("on");
    assert_eq!(capped.after, Duration::from_secs(RUN_MAX_TIMEOUT_SECS));
}

#[test]
fn handoff_secs_defaults_to_fifteen() {
    assert_eq!(crate::config::ShellsConfig::default().handoff_secs, 15);
    for v in [0u32, 1, 15, 3600] {
        let parsed: crate::config::ShellsConfig =
            toml::from_str(&format!("handoff_secs = {v}")).expect("parses");
        assert_eq!(parsed.handoff_secs, v);
    }
    let unset: crate::config::ShellsConfig = toml::from_str("").expect("parses");
    assert_eq!(unset.handoff_secs, 15);
}

/// The result a handed-off call returns names its run, so the user can
/// `/stop` it (M53 01b2).
#[tokio::test]
async fn the_handoff_result_names_its_run() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-stop-name";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(400));
    let (_, result) = run(&reg, session_id, "sleep 30", None, Some(h))
        .await
        .expect("the call returns");
    let id_text = result
        .text
        .split("To stop it: /stop ")
        .nth(1)
        .and_then(|rest| rest.split('.').next())
        .unwrap_or_else(|| panic!("no stop instruction: {}", result.text));
    RunId::parse(id_text).expect("the named stop id parses as a RunId");
}

/// `/stop <run>` on a handed-off command interrupts it once with Ctrl-C, the
/// completion notice still arrives and reports what the interrupted command
/// did, the sentinel never outlives the run, and the shell stays open with
/// its run mark cleared (M53 01b2).
#[tokio::test]
async fn a_stop_request_interrupts_a_handed_off_command() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-stop";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(400));
    let (shell, result) = run(
        &reg,
        session_id,
        "sleep 30; echo NOT_REACHED",
        None,
        Some(h),
    )
    .await
    .expect("the call returns");
    let id_text = result
        .text
        .split("To stop it: /stop ")
        .nth(1)
        .and_then(|rest| rest.split('.').next())
        .unwrap_or_else(|| panic!("no stop instruction: {}", result.text))
        .to_string();
    assert!(
        !history(&sessions, session_id).contains("NOT_REACHED"),
        "not finished yet"
    );
    crate::daemon::run::request_stop(&id_text).expect("the sentinel is written");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let told = loop {
        let told = history(&sessions, session_id);
        if told.contains("Background Task Completed") || tokio::time::Instant::now() > deadline {
            break told;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(
        told.contains("Background Task Completed"),
        "the completion notice arrives within 10 s: {told}"
    );
    assert!(
        told.contains("stopped with /stop"),
        "the notice reports the stop: {told}"
    );
    assert!(
        !told.contains("\nNOT_REACHED\n"),
        "the interrupted command never reached its echo: {told}"
    );
    let run_id = RunId::parse(&id_text).expect("the id parses");
    assert!(
        !crate::daemon::run::sentinel_present(&run_id),
        "the sentinel never outlives the run"
    );
    let open = with_shells(&reg, |store| {
        store
            .get(shell.as_str())
            .is_some_and(|r| r.exited_unix.is_none() && r.in_flight.is_none())
    });
    assert!(open, "the shell stays open, its run mark cleared");
}

/// Live-close finding 1: the hand-off result carries the command's own
/// output — the rows after its begin marker — never the wrapper's echo or an
/// earlier command's output. The screen below is the one the live check saw.
#[test]
fn the_handoff_output_starts_after_the_begin_marker() {
    let screen = "matt@pinky:~$ printf '\\x1fDE_''BEG 352df089\\x1f\\n'; { echo quick-check\n\
                  > }; { DE_rc=$?; set +eux; } 2>/dev/null; printf '\\n\\x1fDE_''END\n\
                  DE_BEG 352df089c58143a5a4a3f1a2f6e68d7a\n\
                  quick-check\n\
                  \n\
                  DE_END 352df089c58143a5a4a3f1a2f6e68d7a 0\n\
                  matt@pinky:~$ printf '\\x1fDE_''BEG e50b209e\\x1f\\n'; { ./long.sh\n\
                  > }; { DE_rc=$?; set +eux; } 2>/dev/null; printf '\\n\\x1fDE_''END\n\
                  \u{1f}DE_BEG e50b209e00764df6a1061bb5b653fc16\u{1f}\n\
                  long-step 1\n\
                  long-step 2";
    assert_eq!(output_since_begin(screen), "long-step 1\nlong-step 2");
    // Nothing printed yet: no output.
    assert_eq!(
        output_since_begin("$ printf 'DE_''BEG x'\nDE_BEG abc123\n"),
        ""
    );
    // The marker has scrolled off: every row is the command's.
    assert_eq!(output_since_begin("row 7\nrow 8"), "row 7\nrow 8");
}

#[test]
fn the_handoff_text_names_the_shell_and_the_screen() {
    let run_id = RunId::parse("2190b361c94e7a45").expect("a valid id");
    let text = handoff_text("s3", 15, &run_id, "line one\nline two");
    assert!(text.starts_with("still running in s3 after 15s;"), "{text}");
    assert!(text.contains("do not poll it"), "{text}");
    assert!(
        text.contains(&format!("To stop it: /stop {run_id}.")),
        "{text}"
    );
    assert!(
        text.ends_with("Its output so far:\nline one\nline two"),
        "{text}"
    );
    assert!(!handoff_text("s3", 15, &run_id, "  \n").contains("so far"));
    let rows: String = (1..=30).map(|i| format!("r{i}\n")).collect();
    let tail = tail_lines(&format!("{rows}\n\n"));
    assert_eq!(tail.lines().count(), SCREEN_TAIL_LINES);
    assert!(tail.starts_with("r11") && tail.ends_with("r30"), "{tail}");
}

/// A shell function in the place of the real program: it reads a password
/// under its prompt and prints the password's length (as in `bg_shell`'s tests).
const FAKE_SUDO: &str = r#"f=su; f+=do; eval "$f() { read -rs -p \"\$SUDO_PROMPT\" pw || return 1; echo; echo GOT_\${#pw}; }""#;

/// A user who answers every password prompt with `s3cret`, after `delay`.
#[derive(Default)]
struct User {
    asked: Vec<String>,
    delay: Duration,
}

impl super::super::client::ToolClient for User {
    async fn send(&mut self, response: crate::ipc::Response) -> anyhow::Result<()> {
        if let crate::ipc::Response::CredentialPrompt { prompt, .. } = response {
            self.asked.push(prompt);
        }
        Ok(())
    }

    async fn read_reply(&mut self, line: &mut Vec<u8>) -> std::io::Result<usize> {
        tokio::time::sleep(self.delay).await;
        let answer = crate::ipc::Request::CredentialResponse {
            id: "call-1".to_string(),
            credential: "s3cret".to_string().into(),
        };
        let answer = serde_json::to_vec(&answer).expect("it serialises");
        line.extend_from_slice(&answer);
        Ok(answer.len())
    }
}

/// Run a sudo command for `user` the way a chat's foreground call does.
async fn run_sudo(
    reg: &ShellRegistry,
    session_id: &str,
    cmd: &str,
    user: &mut User,
    handoff: Option<HandOff>,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    run_in_shell_handing_off(
        reg,
        Owner::Chat(session_id.to_string()),
        cmd,
        5,
        None,
        None,
        "call-1",
        user,
        crate::host::HostId::Local,
        spawn_in_process_host,
        handoff,
    )
    .await
}

#[tokio::test]
async fn a_long_sudo_command_is_handed_off_after_its_password() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-sudo-long";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let mut user = User::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(300));
    let cmd = format!("{FAKE_SUDO}; sudo true; sleep 3; echo SUDO_DONE");
    let (shell, result) = run_sudo(&reg, session_id, &cmd, &mut user, Some(h))
        .await
        .expect("the call returns");
    assert_eq!(user.asked.len(), 1, "asked once: {:?}", user.asked);
    assert!(
        result
            .text
            .starts_with(&format!("still running in {}", shell.as_str())),
        "{}",
        result.text
    );
    assert!(result.text.contains("/stop "), "{}", result.text);
    let told = wait_for(&sessions, session_id, "SUDO_DONE", 15).await;
    assert!(
        told.contains("SUDO_DONE"),
        "the notice carries the output: {told}"
    );
    assert!(told.contains("GOT_6"), "the password reached sudo: {told}");
    assert!(!told.contains("s3cret"), "never the password: {told}");
}

#[tokio::test]
async fn a_quick_sudo_command_is_unchanged() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-sudo-quick";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let mut user = User::default();
    let h = handoff(&sessions, session_id, Duration::from_secs(20));
    let cmd = format!("{FAKE_SUDO}; sudo true; sh -c 'exit 3'");
    let (_, result) = run_sudo(&reg, session_id, &cmd, &mut user, Some(h))
        .await
        .expect("the call returns");
    assert_eq!(user.asked.len(), 1, "{:?}", user.asked);
    assert!(result.text.contains("GOT_6"), "{}", result.text);
    assert!(!result.text.contains("s3cret"), "{}", result.text);
    assert!(!result.text.contains("still running"), "{}", result.text);
    assert_eq!(result.exit_code, 3);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !history(&sessions, session_id).contains("Background Task Completed"),
        "no completion notice for a command that finished in the call"
    );
}

#[tokio::test]
async fn a_sudo_prompt_holds_the_handoff() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-sudo-held";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let mut user = User {
        delay: Duration::from_millis(1500),
        ..User::default()
    };
    let h = handoff(&sessions, session_id, Duration::from_millis(300));
    let cmd = format!("{FAKE_SUDO}; sudo true; sleep 2; echo HELD");
    let started = tokio::time::Instant::now();
    let (_, result) = run_sudo(&reg, session_id, &cmd, &mut user, Some(h))
        .await
        .expect("the call returns");
    assert!(
        started.elapsed() >= Duration::from_millis(1400),
        "the call waited for the answer: {:?}, {}",
        started.elapsed(),
        result.text
    );
    assert_eq!(user.asked.len(), 1, "{:?}", user.asked);
    assert!(result.text.starts_with("still running"), "{}", result.text);
    let told = wait_for(&sessions, session_id, "HELD", 15).await;
    assert!(told.contains("GOT_6"), "the answer reached sudo: {told}");
}

#[tokio::test]
async fn a_prompt_after_the_handoff_is_cancelled() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-sudo-late";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let mut user = User::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(300));
    let cmd = format!("{FAKE_SUDO}; sleep 1; sudo true");
    let (_, result) = run_sudo(&reg, session_id, &cmd, &mut user, Some(h))
        .await
        .expect("the call returns");
    assert!(result.text.starts_with("still running"), "{}", result.text);
    assert!(user.asked.is_empty(), "nobody was asked: {:?}", user.asked);
    let told = wait_for(&sessions, session_id, "Background Task Completed", 15).await;
    assert!(told.contains("got no valid password at a prompt"), "{told}");
}

/// A command that switches to the alternate screen is handed off as soon as
/// the screen shows it (M53 02): the call returns at once with the settled
/// screen, as an interactive launch's does, without waiting for the
/// hand-off point.
#[tokio::test]
async fn a_full_screen_program_returns_its_screen_at_once() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-tui";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_secs(6));
    let started = tokio::time::Instant::now();
    let (shell, result) = run(
        &reg,
        session_id,
        "printf '\\033[?1049h'; printf 'TUI_DRAWN'; sleep 30; printf '\\033[?1049l'",
        None,
        Some(h),
    )
    .await
    .expect("the call returns");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the call returned before the hand-off point: {:?}",
        started.elapsed()
    );
    assert!(
        result.text.contains(&format!("Shell {shell} — running")),
        "the result names the shell and its program: {}",
        result.text
    );
    assert!(
        result.text.contains("read_shell_screen"),
        "the result names read_shell_screen: {}",
        result.text
    );
    assert!(
        result.text.contains("send_input"),
        "the result names send_input: {}",
        result.text
    );
    assert!(result.text.contains("TUI_DRAWN"), "{}", result.text);
    assert!(result.text.contains("/stop "), "{}", result.text);
    let run_id = RunId::parse(&stop_id(&result.text)).expect("the named stop id parses");
    let listed = counters_for_session(&reg, session_id, 0);
    assert!(
        listed.running.iter().any(|r| r.shell == shell.as_str()),
        "the run is in flight and handed off: {:?}",
        listed.running
    );
    assert!(!crate::daemon::run::sentinel_present(&run_id));
}

/// The same, with a short sleep: the completion notice arrives with the exit
/// code after the call has returned its screen.
#[tokio::test]
async fn a_full_screen_program_that_exits_sends_its_notice() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-tui-exit";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_secs(6));
    let (shell, result) = run(
        &reg,
        session_id,
        "printf '\\033[?1049h'; printf 'TUI_DRAWN'; sleep 2; printf '\\033[?1049l'; echo done",
        None,
        Some(h),
    )
    .await
    .expect("the call returns");
    assert!(
        result.text.contains("TUI_DRAWN"),
        "the call returned the settled screen: {}",
        result.text
    );
    assert!(result.text.contains("/stop "), "{}", result.text);
    let run_id = RunId::parse(&stop_id(&result.text)).expect("the named stop id parses");
    let listed = counters_for_session(&reg, session_id, 0);
    assert!(
        listed.running.iter().any(|r| r.shell == shell.as_str()),
        "the run is in flight and handed off: {:?}",
        listed.running
    );
    let told = wait_for(&sessions, session_id, "Background Task Completed", 15).await;
    assert!(
        told.contains("exit code 0"),
        "the completion notice must carry the exit code: {told}"
    );
    assert!(!crate::daemon::run::sentinel_present(&run_id));
}

/// Preservation: a command that never touches the alternate screen waits for
/// the hand-off point and returns the still-running text (01a).
#[tokio::test]
async fn a_command_without_the_full_screen_waits_for_the_point() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-plain";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(600));
    let (shell, result) = run(&reg, session_id, "sleep 2; echo PLAIN", None, Some(h))
        .await
        .expect("the call returns");
    // The command's start is whole seconds: 0.6 s reads 0 s or 1 s.
    assert!(
        result
            .text
            .contains(&format!("still running in {shell} after 0s"))
            || result
                .text
                .contains(&format!("still running in {shell} after 1s")),
        "the still-running text from 01a: {}",
        result.text
    );
    assert!(
        !result.text.contains("full screen"),
        "no full-screen text: {}",
        result.text
    );
    let told = wait_for(&sessions, session_id, "Background Task Completed", 15).await;
    assert!(told.contains("exit code 0"), "{told}");
}

/// `Request::HandOffNow` (M53 03a): the wake-up resolves the plain race as
/// the timer does, so a call waiting on its hand-off point returns the
/// still-running text at once and the completion notice carries the output.
#[tokio::test]
async fn a_hand_off_request_hands_off_at_once() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-now";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_secs(20));
    let started = tokio::time::Instant::now();
    let waker = tokio::spawn({
        let session_id = session_id.to_string();
        async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            hand_off_now(&session_id)
        }
    });
    let (shell, result) = run(&reg, session_id, "sleep 5; echo NOW_DONE", None, Some(h))
        .await
        .expect("the call returns");
    assert!(waker.await.expect("the waker ran"), "a call was waiting");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the call returned at once: {:?}, {}",
        started.elapsed(),
        result.text
    );
    assert!(
        result
            .text
            .starts_with(&format!("still running in {}", shell.as_str())),
        "{}",
        result.text
    );
    // Live-close finding 2: the text names how long the command ran, not the
    // 20 s hand-off point it never reached.
    let secs: u64 = result
        .text
        .split(" after ")
        .nth(1)
        .and_then(|rest| rest.split('s').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no elapsed time: {}", result.text));
    assert!(
        secs <= 2,
        "the command ran about half a second: {}",
        result.text
    );
    assert!(
        !result.text.contains("DE_"),
        "no marker rows: {}",
        result.text
    );
    let told = wait_for(&sessions, session_id, "NOW_DONE", 15).await;
    assert!(told.contains("NOW_DONE"), "the completion notice: {told}");
}

/// Live-close finding 5: a handed-off command's run mark keeps the
/// command's own start, so its background line counts from when it began, not
/// from the hand-off 2.5 s later.
#[tokio::test]
async fn a_handed_off_command_keeps_its_start() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-start";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_millis(2500));
    let before = crate::shell::now_unix();
    let (shell, result) = run(&reg, session_id, "sleep 4; echo START_DONE", None, Some(h))
        .await
        .expect("the call returns");
    assert!(
        result.text.starts_with("still running in"),
        "{}",
        result.text
    );
    let started = with_shells(&reg, |store| {
        store
            .get(shell.as_str())
            .and_then(|r| r.in_flight.as_ref())
            .map(|f| (f.started_unix, f.handed_off))
    });
    let (started, handed_off) = started.expect("the run mark stays while the command runs");
    assert!(handed_off, "marked handed off");
    assert!(
        started <= before + 1,
        "the mark keeps the command's start ({started}), not the hand-off's (began {before})"
    );
    let told = wait_for(&sessions, session_id, "START_DONE", 15).await;
    assert!(told.contains("START_DONE"), "{told}");
}

/// A hand-off request with nothing waiting does nothing: it returns false
/// and the next command's own output still reaches its call.
#[tokio::test]
async fn a_hand_off_request_with_nothing_running_does_nothing() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-now-none";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    assert!(
        !hand_off_now(session_id),
        "no call was waiting, so nothing was handed off"
    );
    let h = handoff(&sessions, session_id, Duration::from_secs(20));
    let (_, result) = run(&reg, session_id, "echo NOT_HANDED", None, Some(h))
        .await
        .expect("the call returns");
    assert!(result.text.contains("NOT_HANDED"), "{}", result.text);
    assert!(!result.text.contains("still running"), "{}", result.text);
}

/// bug-03a-1: once a session's earlier call has ended, a hand-off request
/// finds nothing waiting, and the session's next command is not handed off.
#[tokio::test]
async fn a_hand_off_request_after_an_earlier_call_does_nothing() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-now-after";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_secs(20));
    let (_, first) = run(&reg, session_id, "echo FIRST", None, Some(h))
        .await
        .expect("the first call returns");
    assert!(first.text.contains("FIRST"), "{}", first.text);
    assert!(
        !hand_off_now(session_id),
        "the earlier call ended, so nothing was waiting"
    );
    let h = handoff(&sessions, session_id, Duration::from_secs(20));
    let (_, next) = run(&reg, session_id, "sleep 1; echo NOT_HANDED", None, Some(h))
        .await
        .expect("the next call returns");
    assert!(next.text.contains("NOT_HANDED"), "{}", next.text);
    assert!(!next.text.contains("still running"), "{}", next.text);
}

/// bug-03a-1: the wake map holds a session only while one of its races
/// waits, whichever way the call ends.
#[tokio::test]
async fn the_wake_map_forgets_a_finished_call() {
    let (_home, _dir) = crate::test_home();
    let session_id = "ho-now-forget";
    let sessions = store_with(session_id, true);
    let reg = ShellRegistry::default();
    let h = handoff(&sessions, session_id, Duration::from_secs(20));
    let (_, done) = run(&reg, session_id, "echo DONE_HERE", None, Some(h))
        .await
        .expect("the call returns");
    assert!(done.text.contains("DONE_HERE"), "{}", done.text);
    assert!(!session_is_waiting(session_id), "finished in the call");

    let h = handoff(&sessions, session_id, Duration::from_millis(300));
    let watch = tokio::spawn({
        let session_id = session_id.to_string();
        async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            session_is_waiting(&session_id)
        }
    });
    let (_, handed) = run(&reg, session_id, "sleep 2; echo LATER", None, Some(h))
        .await
        .expect("the call returns");
    assert!(
        watch.await.expect("the watch ran"),
        "registered while it waits"
    );
    assert!(handed.text.starts_with("still running"), "{}", handed.text);
    assert!(!session_is_waiting(session_id), "handed off");
    let _ = wait_for(&sessions, session_id, "LATER", 15).await;
}
