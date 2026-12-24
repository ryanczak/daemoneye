//! Tests for the command gate: the classification→gate table, the panel,
//! the decisions, and the session-grant scope.

use super::super::prompt_and_await_approval;
use super::super::{ApprovalRequest, ToolCallOutcome};
use super::{approval_log_line, approvals_guard, command_panel, gate_request_for};
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::approval::gate::Gate;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
use crate::ipc::{ApprovalAnswer, Classification, Request, Response};

fn classification_picks_gate(class: Classification, is_sudo: bool, cmd: Option<&str>) -> Gate {
    gate_request_for(&class, is_sudo, cmd).gate
}

#[test]
fn the_classification_picks_the_gate() {
    assert_eq!(
        classification_picks_gate(Classification::Command, false, Some("ls")),
        Gate::Commands,
        "a plain local command goes through commands"
    );
    assert_eq!(
        classification_picks_gate(Classification::Command, true, None),
        Gate::Sudo,
        "a sudo local command goes through sudo"
    );
    assert_eq!(
        classification_picks_gate(
            Classification::RemoteShell {
                host: "web-1".into()
            },
            false,
            Some("ls")
        ),
        Gate::RemoteCommands,
        "a remote command goes through remote_commands"
    );
    assert_eq!(
        classification_picks_gate(
            Classification::RemoteShell {
                host: "web-1".into()
            },
            true,
            None
        ),
        Gate::RemoteSudo,
        "a sudo remote command goes through remote_sudo"
    );
    assert_eq!(
        classification_picks_gate(
            Classification::NewHost { host: "box".into() },
            false,
            Some("ls")
        ),
        Gate::NewHosts,
        "a command naming an unconfigured host goes through new_hosts"
    );
    assert_eq!(
        classification_picks_gate(Classification::EscapeHatch, false, Some("ls")),
        Gate::SandboxEscape,
        "a ghost reaching out goes through sandbox_escape"
    );
    assert_eq!(
        classification_picks_gate(
            Classification::UserShell { shell: "s7".into() },
            false,
            Some("ls")
        ),
        Gate::UserShell,
        "a command into the user's shell goes through user_shell"
    );
    assert_eq!(
        classification_picks_gate(Classification::Command, false, None),
        Gate::Commands,
        "send_input passes no command, and commands is still the gate"
    );
    assert_eq!(
        classification_picks_gate(
            Classification::RemoteShell {
                host: "web-1".into()
            },
            true,
            Some("sudo reboot")
        ),
        Gate::RemoteSudo,
        "a sudo remote call whose request carries no command still picks remote_sudo"
    );
    let send_input = gate_request_for(
        &Classification::RemoteShell {
            host: "web-1".into(),
        },
        false,
        None,
    );
    assert_eq!(
        send_input.command, None,
        "send_input's text never becomes a gate command"
    );
    let commands_req = gate_request_for(&Classification::Command, false, Some("ls"));
    assert_eq!(
        commands_req.command.as_deref(),
        Some("ls"),
        "a non-sudo run_terminal_command on commands carries the command"
    );
    let sudo_req = gate_request_for(&Classification::Command, true, Some("sudo ls"));
    assert_eq!(
        sudo_req.command, None,
        "a sudo command carries no auto-approvable command text"
    );
}

#[test]
fn the_command_panel_names_what_runs_and_where() {
    let base = super::ApprovalRequest {
        id: "t-1",
        cmd: "sudo docker ps",
        background: true,
        host: Some("web-1"),
        user_shell: None,
        interactive: false,
        shell_label: None,
        session_id: Some("sess"),
        sudo: Some(true),
        is_send_input: false,
        escape: false,
    };
    let class = Classification::RemoteShell {
        host: "web-1".to_string(),
    };
    let (title, _where_label, lines) = command_panel(&base, &class, true);
    assert_eq!(title, "run a command", "a command call's title");
    assert_eq!(
        lines,
        vec![
            "sudo docker ps".to_string(),
            "wait: false — runs in a dedicated shell".to_string(),
            "runs as root (sudo)".to_string(),
            "on configured host web-1".to_string(),
        ],
        "the panel shows the command, the background fact, the sudo fact and the host"
    );

    let plain = ApprovalRequest {
        cmd: "ls",
        background: false,
        host: None,
        sudo: None,
        shell_label: None,
        ..base
    };
    let (title, _where, lines) = command_panel(&plain, &Classification::Command, false);
    assert_eq!(title, "run a command");
    assert_eq!(
        lines,
        vec!["ls".to_string()],
        "a plain local command has none of the three extra lines"
    );

    let send_input = ApprovalRequest {
        cmd: "y",
        background: false,
        host: None,
        user_shell: Some("s4"),
        sudo: None,
        is_send_input: true,
        escape: false,
        shell_label: None,
        ..base
    };
    let class = Classification::UserShell {
        shell: "s4".to_string(),
    };
    let (title, _where, lines) = command_panel(&send_input, &class, false);
    assert_eq!(title, "type into a shell", "send_input's title");
    assert!(
        lines.iter().any(|l| l == "your own shell s4"),
        "the panel names the user's own shell: {lines:?}"
    );
}

fn cfg(mode: ApprovalMode) -> ApprovalsConfig {
    ApprovalsConfig {
        commands: GateSetting::new(mode),
        ..ApprovalsConfig::default()
    }
}

/// One scripted reply line: the client reads exactly this, once.
fn approval_reply_bytes(id: &str, answer: &ApprovalAnswer) -> Vec<u8> {
    let mut line = serde_json::to_string(&Request::ApprovalResponse {
        id: id.to_string(),
        answer: answer.clone(),
    })
    .expect("ApprovalResponse serialises");
    line.push('\n');
    line.into_bytes()
}

pub(in crate::daemon::executor) struct GateRun {
    pub(in crate::daemon::executor) outcome: Result<Result<usize, ToolCallOutcome>, anyhow::Error>,
    pub(in crate::daemon::executor) frames: Vec<Response>,
}

/// A plain waited `run_terminal_command` of `cmd` on the daemon host, for
/// the session `sess`, with call id `t-1`.
pub(in crate::daemon::executor) fn plain_req(cmd: &str) -> ApprovalRequest<'_> {
    ApprovalRequest {
        id: "t-1",
        cmd,
        background: false,
        host: None,
        user_shell: None,
        interactive: false,
        shell_label: None,
        session_id: Some("sess"),
        sudo: None,
        is_send_input: false,
        escape: false,
    }
}

/// A store holding the interactive session `sess`.
pub(in crate::daemon::executor) fn one_session() -> SessionStore {
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert("sess".to_string(), SessionEntry::new_interactive());
    });
    sessions
}

/// Drive `prompt_and_await_approval` for `req` with one scripted reply
/// (`None` = EOF at the prompt) and collect every frame it wrote. The
/// caller holds `test_home()` and the approvals guard.
pub(in crate::daemon::executor) async fn drive(
    sessions: &SessionStore,
    req: ApprovalRequest<'_>,
    reply: Option<&ApprovalAnswer>,
) -> GateRun {
    drive_as(sessions, req, reply, true).await
}

/// `drive` with the turn's human signal spelled out: `false` is an
/// unattended turn (`daemoneye ask --raw`).
pub(in crate::daemon::executor) async fn drive_as(
    sessions: &SessionStore,
    req: ApprovalRequest<'_>,
    reply: Option<&ApprovalAnswer>,
    human: bool,
) -> GateRun {
    let mut rx = match reply {
        Some(answer) => std::io::Cursor::new(approval_reply_bytes(req.id, answer)),
        None => std::io::Cursor::new(Vec::new()),
    };
    let mut tx = std::io::Cursor::new(Vec::new());
    let mut client = StreamClient::new(&mut tx, &mut rx);
    let outcome = prompt_and_await_approval(req, None, human, sessions, &mut client).await;
    let frames: Vec<Response> = String::from_utf8_lossy(&tx.get_ref().clone())
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("every frame is a Response"))
        .collect();
    GateRun { outcome, frames }
}

/// Drive a plain `ls` under `cfg` with one scripted reply.
async fn run_gate_once(cfg: ApprovalsConfig, reply: Option<&ApprovalAnswer>) -> GateRun {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg);
    drive(&one_session(), plain_req("ls"), reply).await
}

pub(in crate::daemon::executor) fn prompt_frames(
    frames: &[Response],
) -> Vec<&crate::ipc::ApprovalPromptFrame> {
    frames
        .iter()
        .filter_map(|f| match f {
            Response::ApprovalPrompt(frame) => Some(frame),
            _ => None,
        })
        .collect()
}

#[test]
fn the_approval_log_line_speaks_2_0() {
    assert_eq!(
        approval_log_line(false, "approved", "ls"),
        "command approved (waited): ls"
    );
    assert_eq!(
        approval_log_line(true, "denied", "rm x"),
        "command denied (wait: false): rm x"
    );
    for line in [
        approval_log_line(false, "approved", "ls"),
        approval_log_line(true, "denied", "rm x"),
    ] {
        assert!(!line.contains("foreground"), "no 1.x mode word: {line}");
        assert!(!line.contains("background"), "no 1.x mode word: {line}");
    }
}

#[tokio::test]
async fn a_command_is_decided_by_the_gate() {
    // allow: approved with no frame written.
    let run = run_gate_once(cfg(ApprovalMode::Allow), None).await;
    let cmd_id = run
        .outcome
        .expect("the gate call must not error")
        .expect("allow approves");
    assert!(cmd_id > 0, "an approved command gets a stats id: {cmd_id}");
    let frames = run.frames.as_slice();
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "allow writes no frame: {frames:?}"
    );

    // deny: a refusal naming `commands`, no frame.
    let run = run_gate_once(cfg(ApprovalMode::Deny), None).await;
    let outcome = run.outcome.expect("the gate call must not error");
    let ToolCallOutcome::Result(text) = outcome.unwrap_err() else {
        panic!("deny is a Result refusal, not a UserMessage");
    };
    assert!(
        text.contains("commands"),
        "the refusal names the gate: {text}"
    );
    let frames = run.frames.as_slice();
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "deny writes no frame: {frames:?}"
    );

    // ask + Once: approved after exactly one prompt whose gate is commands.
    let run = run_gate_once(cfg(ApprovalMode::Ask), Some(&ApprovalAnswer::Once)).await;
    let _ = run
        .outcome
        .expect("the gate call must not error")
        .expect("a Once answer approves");
    let prompts = prompt_frames(&run.frames);
    let frames = run.frames.as_slice();
    assert_eq!(prompts.len(), 1, "exactly one approval prompt: {frames:?}");
    assert_eq!(
        prompts[0].gate, "commands",
        "the prompt names the commands gate"
    );

    // ask + Redirect: the corrective message comes back as a UserMessage.
    let run = run_gate_once(
        cfg(ApprovalMode::Ask),
        Some(&ApprovalAnswer::Redirect {
            text: "use ls -la instead".to_string(),
        }),
    )
    .await;
    let outcome = run.outcome.expect("the gate call must not error");
    match outcome.unwrap_err() {
        ToolCallOutcome::UserMessage(text) => {
            assert_eq!(text, "use ls -la instead", "the redirect text is carried");
        }
        other => panic!("a redirect is a UserMessage, got {other:?}"),
    }
}

#[tokio::test]
async fn a_remote_grant_covers_only_its_host() {
    let (_guard, _home) = crate::test_home();
    std::fs::write(
        crate::config::etc_dir().join("config.toml"),
        "[hosts.web-1]\nssh = \"web-1\"\n[hosts.web-2]\nssh = \"web-2\"\n",
    )
    .expect("writing the host table");
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = one_session();
    let to = |host: &'static str| ApprovalRequest {
        host: Some(host),
        ..plain_req("ls")
    };

    // The first call to web-1 prompts once; its Session answer earns the
    // web-1 grant through the gate itself.
    let run = drive(&sessions, to("web-1"), Some(&ApprovalAnswer::Session)).await;
    let _ = run
        .outcome
        .expect("the gate call must not error")
        .expect("the Session answer approves");
    let prompts = prompt_frames(&run.frames);
    assert_eq!(prompts.len(), 1, "the first web-1 call prompts once");
    assert_eq!(prompts[0].gate, "remote_commands");
    assert_eq!(
        prompts[0].session_offer.as_deref(),
        Some("web-1"),
        "the offer is scoped to the host"
    );

    // The next call to web-1 is covered by the grant: no frame.
    let run = drive(&sessions, to("web-1"), None).await;
    let _ = run
        .outcome
        .expect("the gate call must not error")
        .expect("the web-1 grant covers web-1");
    let frames = run.frames.as_slice();
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "the web-1 grant covers web-1 with no prompt: {frames:?}"
    );

    // A call to web-2 is not covered: it prompts (and hits EOF).
    let run = drive(&sessions, to("web-2"), None).await;
    assert!(
        run.outcome.is_err(),
        "EOF at the prompt is the expected shape for an uncovered host"
    );
    let frames = run.frames.as_slice();
    assert_eq!(
        prompt_frames(&run.frames).len(),
        1,
        "web-2 prompts: the grant does not cover it: {frames:?}"
    );
}

/// The gate's outcome bumps the per-mode command counters as the old path
/// did. The counters are process-global and other tests run beside this
/// one, so each assertion is a rise of at least one.
#[tokio::test]
async fn a_gate_decision_bumps_the_command_counters() {
    use crate::daemon::stats::{get_commands_bg_denied, get_commands_fg_approved};
    let (_guard, _home) = crate::test_home();

    let before = get_commands_fg_approved();
    {
        let _guard = approvals_guard(cfg(ApprovalMode::Allow));
        let run = drive(&one_session(), plain_req("ls"), None).await;
        let _ = run
            .outcome
            .expect("the gate call must not error")
            .expect("allow approves");
    }
    assert!(
        get_commands_fg_approved() > before,
        "a waited call approved by config raises commands_fg_approved"
    );

    let before = get_commands_bg_denied();
    {
        let _guard = approvals_guard(cfg(ApprovalMode::Deny));
        let req = ApprovalRequest {
            background: true,
            ..plain_req("ls")
        };
        let run = drive(&one_session(), req, None).await;
        assert!(
            run.outcome.expect("the gate call must not error").is_err(),
            "deny refuses"
        );
    }
    assert!(
        get_commands_bg_denied() > before,
        "a wait: false call refused by config raises commands_bg_denied"
    );
}

/// `send_input`'s text goes to whatever program holds the shell, so it is
/// never handed to the safe classifier: under `commands = "safe"`, typing
/// `ls` prompts, while running `ls` is auto-approved.
#[tokio::test]
async fn typed_input_is_never_a_safe_command() {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Safe));

    let run = drive(&one_session(), plain_req("ls"), None).await;
    let _ = run
        .outcome
        .expect("the gate call must not error")
        .expect("a safe command is auto-approved");
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "running ls under safe writes no frame (the control)"
    );

    let typed = ApprovalRequest {
        is_send_input: true,
        escape: false,
        ..plain_req("ls")
    };
    let run = drive(&one_session(), typed, None).await;
    let prompts = prompt_frames(&run.frames);
    assert_eq!(prompts.len(), 1, "typing ls under safe prompts once");
    assert_eq!(prompts[0].gate, "commands");
}

/// A `run_terminal_command` of `sudo ls` whose request carries no sudo
/// flag is still a sudo call: it goes through `sudo`, never `commands`.
#[tokio::test]
async fn a_sudo_command_with_no_sudo_flag_goes_through_sudo() {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(ApprovalsConfig {
        commands: GateSetting::new(ApprovalMode::Allow),
        sudo: GateSetting::new(ApprovalMode::Ask),
        ..ApprovalsConfig::default()
    });
    let run = drive(&one_session(), plain_req("sudo ls"), None).await;
    let prompts = prompt_frames(&run.frames);
    assert_eq!(
        prompts.len(),
        1,
        "sudo ls is not auto-approved by commands = allow"
    );
    assert_eq!(prompts[0].gate, "sudo");
}

/// An unattended turn (no human) is refused instead of asked: the gate
/// never opens a panel, `ask` becomes the no-human refusal naming how to
/// allow the gate, and an `allow` needs no human.
#[tokio::test]
async fn an_unattended_turn_refuses_instead_of_asking() {
    let (_guard, _home) = crate::test_home();

    // commands = "ask" and nobody to answer: refused with the allow hint,
    // no frame written.
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let run = drive_as(&one_session(), plain_req("ls"), None, false).await;
    let outcome = run.outcome.expect("the gate call must not error");
    let Err(ToolCallOutcome::Result(text)) = outcome else {
        panic!("an unattended ask is refused, got {outcome:?}");
    };
    assert!(
        text.contains("/approvals commands on"),
        "the refusal names how to allow the gate: {text}"
    );
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "no human, no panel: {:?}",
        run.frames
    );

    // commands = "allow" needs no human: approved with no frame.
    let _guard = approvals_guard(cfg(ApprovalMode::Allow));
    let run = drive_as(&one_session(), plain_req("ls"), None, false).await;
    let _ = run
        .outcome
        .expect("the gate call must not error")
        .expect("an allow needs no human to answer");
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "an unattended allow writes no frame: {:?}",
        run.frames
    );

    // A floor gate (`new_hosts`, an unconfigured host) is always asked, so
    // it refuses without the allow hint.
    std::fs::write(
        crate::config::etc_dir().join("config.toml"),
        "[hosts.web-1]\nssh = \"web-1\"\n",
    )
    .expect("writing the host table");
    let _guard = approvals_guard(cfg(ApprovalMode::Allow));
    let req = ApprovalRequest {
        host: Some("nope"),
        ..plain_req("ls")
    };
    let run = drive_as(&one_session(), req, None, false).await;
    let outcome = run.outcome.expect("the gate call must not error");
    let Err(ToolCallOutcome::Result(text)) = outcome else {
        panic!("an unattended floor gate is refused, got {outcome:?}");
    };
    assert!(
        !text.contains("/approvals"),
        "a floor gate has no allow hint: {text}"
    );
    assert!(
        text.contains("new_hosts"),
        "the refusal names the gate: {text}"
    );
}
