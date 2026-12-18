//! Tests for the command gate: the classification→gate table, the panel,
//! the decisions, and the session-grant scope.

use super::super::prompt_and_await_approval;
use super::super::{ApprovalRequest, ToolCallOutcome};
use super::{approval_log_line, approvals_guard, command_panel, gate_request_for};
use crate::ai::types::{CallKind, PendingCall};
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

struct GateRun {
    outcome: Result<Result<usize, ToolCallOutcome>, anyhow::Error>,
    frames: Vec<Response>,
}

/// Drive `prompt_and_await_approval` with the given approvals config and one
/// scripted reply (empty = EOF at the prompt).
async fn run_gate_once(cfg: ApprovalsConfig, reply: Option<&ApprovalAnswer>) -> GateRun {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg);
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert("sess".to_string(), SessionEntry::new_interactive());
    });
    let mut rx = match reply {
        Some(answer) => std::io::Cursor::new(approval_reply_bytes("t-1", answer)),
        None => std::io::Cursor::new(Vec::new()),
    };
    let mut tx = std::io::Cursor::new(Vec::new());
    let mut client = StreamClient::new(&mut tx, &mut rx);
    let call = PendingCall {
        id: "t-1".to_string(),
        thought_signature: None,
        kind: CallKind::Foreground {
            cmd: "ls".to_string(),
            shell: None,
            host: None,
            timeout_secs: None,
            interactive: false,
        },
    };
    let shells = crate::shell::registry();
    let outcome = prompt_and_await_approval(
        super::ApprovalRequest {
            id: &call.id,
            cmd: "ls",
            background: false,
            host: None,
            user_shell: None,
            interactive: false,
            shell_label: None,
            session_id: Some("sess"),
            sudo: None,
            is_send_input: false,
        },
        None,
        &sessions,
        &mut client,
    )
    .await;
    let frames: Vec<Response> = String::from_utf8_lossy(&tx.get_ref().clone())
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("every frame is a Response"))
        .collect();
    let _ = (&call, &shells);
    GateRun { outcome, frames }
}

fn prompt_frames(frames: &[Response]) -> Vec<&crate::ipc::ApprovalPromptFrame> {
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
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        let mut entry = SessionEntry::new_interactive();
        let _ = entry
            .approvals
            .grant(Gate::RemoteCommands, Some("web-1".to_string()));
        store.insert("sess".to_string(), entry);
    });

    async fn drive(
        sessions: &SessionStore,
        host: Option<&str>,
        reply: Option<&ApprovalAnswer>,
    ) -> GateRun {
        let mut rx = match reply {
            Some(answer) => std::io::Cursor::new(approval_reply_bytes("t-1", answer)),
            None => std::io::Cursor::new(Vec::new()),
        };
        let mut tx = std::io::Cursor::new(Vec::new());
        let mut client = StreamClient::new(&mut tx, &mut rx);
        let outcome = prompt_and_await_approval(
            super::ApprovalRequest {
                id: "t-1",
                cmd: "ls",
                background: false,
                host,
                user_shell: None,
                interactive: false,
                shell_label: None,
                session_id: Some("sess"),
                sudo: None,
                is_send_input: false,
            },
            None,
            sessions,
            &mut client,
        )
        .await;
        let frames: Vec<Response> = String::from_utf8_lossy(&tx.get_ref().clone())
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("every frame is a Response"))
            .collect();
        GateRun { outcome, frames }
    }

    // First call to web-1 prompts; the scripted Session answer grants the
    // scoped session grant through the gate itself.
    let run = drive(&sessions, Some("web-1"), Some(&ApprovalAnswer::Session)).await;
    let _ = run
        .outcome
        .expect("the gate call must not error")
        .expect("the Session answer approves");
    let frames = run.frames.as_slice();
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "the pre-granted session grant covers web-1 with no prompt: {frames:?}"
    );

    // The next call to web-1 is covered by the grant: no frame.
    let run = drive(&sessions, Some("web-1"), None).await;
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
    let run = drive(&sessions, Some("web-2"), None).await;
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
