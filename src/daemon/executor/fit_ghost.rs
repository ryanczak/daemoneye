//! The runbook-trial ghost (M49 08a): a ghost registered here runs its
//! sandboxed commands in the trial sandbox the trial engine made, and every
//! call that would act outside that sandbox is refused and recorded as a
//! **need** for the fit. Phase 08b registers the ghost, starts it and reads
//! the needs back with [`take`].

use super::ghost_sandbox::SandboxState;
use crate::ai::types::{CallKind, FileCall, PendingCall};
use crate::util::UnpoisonExt;

/// One trial ghost: the sandbox its commands run in, the exec options of
/// the draft profile that sandbox was built from, and the needs it hit.
#[derive(Debug, Clone, PartialEq)]
pub struct FitGhost {
    pub sandbox: String,
    pub exec: crate::shell::sbx::ExecOpts,
    pub needs: Vec<String>,
}

/// The most needs one trial ghost records; later ones are refused unrecorded.
pub const MAX_NEEDS: usize = 50;

/// The tools a trial ghost keeps: each acts on its own sandbox shells or on
/// the conversation, never on the daemon host.
const TRIAL_ALLOWED: &[&str] = &[
    "read_shell",
    "read_shell_screen",
    "watch_shell",
    "find_in_shells",
    "list_shells",
    "get_shell_context",
    "send_input",
    "load_tools",
    "recall_context",
    "activate_skill",
];

/// Register `session` as a trial ghost whose commands run in `sandbox`
/// with `exec` (the draft profile's user and workdir), replacing any
/// earlier entry for it.
pub fn register(
    sandboxes: &SandboxState,
    session: &str,
    sandbox: &str,
    exec: crate::shell::sbx::ExecOpts,
) {
    sandboxes.fit_ghosts.lock().unwrap_or_log().insert(
        session.to_string(),
        FitGhost {
            sandbox: sandbox.to_string(),
            exec,
            needs: Vec::new(),
        },
    );
}

/// The exec options `session`'s trial sandbox was built with, if it is a
/// trial ghost.
pub fn exec_of(sandboxes: &SandboxState, session: &str) -> Option<crate::shell::sbx::ExecOpts> {
    sandboxes
        .fit_ghosts
        .lock()
        .unwrap_or_log()
        .get(session)
        .map(|g| g.exec.clone())
}

/// The trial sandbox `session` is registered with, if it is a trial ghost.
pub fn sandbox_of(sandboxes: &SandboxState, session: &str) -> Option<String> {
    sandboxes
        .fit_ghosts
        .lock()
        .unwrap_or_log()
        .get(session)
        .map(|g| g.sandbox.clone())
}

/// Remove `session`'s registration and return it, with the needs it hit.
pub fn take(sandboxes: &SandboxState, session: &str) -> Option<FitGhost> {
    sandboxes.fit_ghosts.lock().unwrap_or_log().remove(session)
}

/// What `call` would need from outside the trial sandbox, or `None` when a
/// trial ghost may make it. `ssh_target` is the ghost's own, which sends
/// every command to that host.
pub(super) fn need_of(call: &PendingCall, ssh_target: Option<&str>) -> Option<String> {
    match &call.kind {
        CallKind::Foreground { host, .. } | CallKind::Background { host, .. } => {
            match (host.as_deref(), ssh_target) {
                (Some(h), _) if !crate::host::HostId::is_local_spelling(h) => {
                    Some(format!("run_terminal_command host {h}"))
                }
                (_, Some(t)) => Some(format!("run_terminal_command host {t}")),
                _ => None,
            }
        }
        CallKind::File(FileCall::ReadFile { path, .. }) => Some(format!("read_file {path}")),
        CallKind::File(FileCall::EditFile { path, .. }) => Some(format!("edit_file {path}")),
        _ if TRIAL_ALLOWED.contains(&call.tool_name()) => None,
        _ => Some(call.wire_name().to_string()),
    }
}

/// The gate `execute_tool_call` runs: for a registered trial ghost's call
/// that needs something outside the sandbox, record the need (once, up to
/// [`MAX_NEEDS`]) and return the refusal the ghost reads. Every other
/// session and call gets `None` and runs as usual.
pub(super) fn refusal(
    sandboxes: &SandboxState,
    session_id: Option<&str>,
    call: &PendingCall,
    ssh_target: Option<&str>,
) -> Option<String> {
    let sid = session_id?;
    let mut ghosts = sandboxes.fit_ghosts.lock().unwrap_or_log();
    let ghost = ghosts.get_mut(sid)?;
    let need = need_of(call, ssh_target)?;
    if !ghost.needs.contains(&need) && ghost.needs.len() < MAX_NEEDS {
        ghost.needs.push(need.clone());
    }
    drop(ghosts);
    crate::daemon::utils::log_event(
        "fit_ghost_refused",
        serde_json::json!({"session": sid, "need": need}),
    );
    Some(format!(
        "Refused in a sandbox trial: {need}. The trial records it as a need for the fit; carry \
         on without it."
    ))
}

/// [`refusal`] as `execute_tool_call` runs it, given the ghost's policy: a
/// refusal is sent to the client as the call's `ToolResult` and returned as
/// its outcome; `None` lets the call run.
pub(super) async fn gate<C: super::client::ToolClient>(
    sandboxes: &SandboxState,
    session_id: Option<&str>,
    call: &PendingCall,
    policy: Option<&crate::daemon::policy::GhostPolicy>,
    client: &mut C,
) -> anyhow::Result<Option<super::ToolCallOutcome>> {
    let ssh_target = policy.and_then(|p| p.ssh_target.as_deref());
    let Some(msg) = refusal(sandboxes, session_id, call, ssh_target) else {
        return Ok(None);
    };
    client
        .send(crate::ipc::Response::ToolResult {
            tool_call_id: call.id().to_string(),
            output: msg.clone(),
        })
        .await?;
    Ok(Some(super::ToolCallOutcome::Result(msg)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::types::{ArtifactCall, ShellCall};
    use crate::daemon::executor::ghost_sandbox::test_support::{enabled_sbx, fake};
    use crate::daemon::executor::ghost_sandbox::{ensure_ghost_sandbox, teardown_ghost_sandbox};

    fn call(kind: CallKind) -> PendingCall {
        PendingCall {
            id: "c1".to_string(),
            thought_signature: None,
            kind,
        }
    }

    fn foreground(host: Option<&str>) -> PendingCall {
        call(CallKind::Foreground {
            cmd: "ls".to_string(),
            shell: None,
            host: host.map(str::to_string),
            timeout_secs: None,
            interactive: false,
        })
    }

    fn read_file(path: &str) -> PendingCall {
        call(CallKind::File(FileCall::ReadFile {
            path: path.to_string(),
            offset: None,
            limit: None,
            pattern: None,
            host: None,
        }))
    }

    fn read_shell() -> PendingCall {
        call(CallKind::Shell(ShellCall::ReadShell {
            shell: "s1".to_string(),
            lines: None,
            since_command: None,
            filter: None,
        }))
    }

    #[test]
    fn need_of_allows_sandbox_work_and_names_the_rest() {
        let background = call(CallKind::Background {
            cmd: "ls".to_string(),
            host: None,
        });
        let mcp = call(CallKind::Mcp {
            name: "mcp__gh__search".to_string(),
            arguments: serde_json::json!({}),
        });
        let spawn = call(CallKind::SpawnGhost {
            runbook: "rb".to_string(),
            message: "m".to_string(),
            agent: None,
            host: None,
        });
        let write_script = call(CallKind::Artifact(ArtifactCall::WriteScript {
            script_name: "x.sh".to_string(),
            content: "echo".to_string(),
        }));
        let cases: Vec<(PendingCall, Option<&str>, Option<&str>)> = vec![
            (foreground(None), None, None),
            (foreground(Some("local")), None, None),
            (
                foreground(Some("web1")),
                None,
                Some("run_terminal_command host web1"),
            ),
            (
                background,
                Some("db01"),
                Some("run_terminal_command host db01"),
            ),
            (
                read_file("/etc/app.conf"),
                None,
                Some("read_file /etc/app.conf"),
            ),
            (read_shell(), None, None),
            (mcp, None, Some("mcp__gh__search")),
            (spawn, None, Some("spawn_ghost_shell")),
            (write_script, None, Some("write_script")),
        ];
        for (c, ssh_target, want) in cases {
            assert_eq!(
                need_of(&c, ssh_target).as_deref(),
                want,
                "{}",
                c.tool_name()
            );
        }
    }

    #[test]
    fn refusal_records_each_need_once_for_a_registered_ghost_only() {
        let (_home, _dir) = crate::test_home();
        let state = SandboxState::default();
        register(
            &state,
            "g1",
            "de-fit-t1",
            crate::shell::sbx::ExecOpts::default(),
        );
        let rf = read_file("/etc/app.conf");

        let text = refusal(&state, Some("g1"), &rf, None).expect("refused");
        assert!(
            text.contains("Refused in a sandbox trial: read_file /etc/app.conf"),
            "{text}"
        );
        assert!(refusal(&state, Some("g1"), &rf, None).is_some(), "again");
        assert_eq!(refusal(&state, Some("g1"), &read_shell(), None), None);
        assert_eq!(refusal(&state, Some("g2"), &rf, None), None, "unregistered");
        assert_eq!(refusal(&state, None, &rf, None), None, "no session");

        let ghost = take(&state, "g1").expect("registered");
        assert_eq!(ghost.sandbox, "de-fit-t1");
        assert_eq!(ghost.needs, vec!["read_file /etc/app.conf".to_string()]);
        assert_eq!(sandbox_of(&state, "g1"), None, "take removes it");
    }

    #[test]
    fn refusal_stops_recording_at_max_needs() {
        let (_home, _dir) = crate::test_home();
        let state = SandboxState::default();
        register(
            &state,
            "g1",
            "de-fit-t1",
            crate::shell::sbx::ExecOpts::default(),
        );
        for i in 0..MAX_NEEDS + 5 {
            let rf = read_file(&format!("/data/f{i}"));
            assert!(refusal(&state, Some("g1"), &rf, None).is_some(), "{i}");
        }
        assert_eq!(
            take(&state, "g1").expect("registered").needs.len(),
            MAX_NEEDS
        );
    }

    #[tokio::test]
    async fn a_trial_ghost_gets_the_trial_sandbox_and_keeps_it_at_exit() {
        let (_home, _dir) = crate::test_home();
        let state = SandboxState::default();
        let (runner, calls, _canned) = fake();
        register(
            &state,
            "g3",
            "de-fit-t3",
            crate::shell::sbx::ExecOpts::default(),
        );

        let got = ensure_ghost_sandbox(&state, &runner, &enabled_sbx(), "g3", None).await;
        assert_eq!(got, Ok("de-fit-t3".to_string()));
        assert!(calls.lock().unwrap().is_empty(), "nothing was created");
        assert_eq!(teardown_ghost_sandbox(&state, &runner, "g3").await, None);
        assert!(calls.lock().unwrap().is_empty(), "nothing was torn down");

        assert!(
            teardown_ghost_sandbox(&state, &runner, "g4")
                .await
                .is_some()
        );
        let verbs: Vec<String> = calls.lock().unwrap().iter().map(|a| a[0].clone()).collect();
        assert_eq!(
            verbs,
            vec!["rm".to_string()],
            "an ordinary ghost is removed"
        );
    }

    #[tokio::test]
    async fn execute_tool_call_refuses_a_trial_ghost_call_outside_the_sandbox() {
        use crate::daemon::executor::{SessionCtx, ToolCallOutcome, execute_tool_call};
        use crate::ipc::Response;
        use tokio::io::AsyncReadExt as _;
        let (_home, _dir) = crate::test_home();
        let state = SandboxState::default();
        register(
            &state,
            "g5",
            "de-fit-t5",
            crate::shell::sbx::ExecOpts::default(),
        );
        let store = crate::daemon::session::SessionStore::new();
        let (mut daemon_tx, mut client_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_rx = std::io::Cursor::new(Vec::<u8>::new());
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
        let outcome = execute_tool_call(
            &read_file("/etc/app.conf"),
            &mut client,
            SessionCtx {
                session_id: Some("g5"),
                sessions: &store,
                shells: crate::shell::registry(),
                bus: crate::bus::global(),
                sandboxes: &state,
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: true,
            },
            &std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await;
        drop(daemon_tx);
        let mut raw = Vec::new();
        client_rx.read_to_end(&mut raw).await.expect("read frames");
        let frames: Vec<Response> = String::from_utf8(raw)
            .expect("utf-8")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("a Response"))
            .collect();
        let Ok(ToolCallOutcome::Result(text)) = outcome else {
            panic!("expected a Result");
        };
        assert!(text.contains("Refused in a sandbox trial"), "{text}");
        assert_eq!(frames.len(), 1, "one frame: {frames:?}");
        assert!(
            matches!(&frames[0], Response::ToolResult { output, .. } if *output == text),
            "{frames:?}"
        );
        assert_eq!(
            take(&state, "g5").expect("registered").needs,
            vec!["read_file /etc/app.conf".to_string()]
        );
    }

    /// A trial ghost's shell takes the exec options of the draft its trial
    /// sandbox was built from; any other ghost takes its own profile's
    /// (M50 10b, bug-10b-1).
    #[test]
    fn a_trial_ghosts_shell_takes_the_drafts_exec_opts() {
        use crate::shell::sbx::ExecOpts;
        let state = SandboxState::default();
        let mut cfg = crate::config::SandboxConfig::default();
        cfg.profile.insert(
            "web".to_string(),
            crate::config::SandboxProfile {
                user: Some("alice".to_string()),
                workdir: Some("/w".to_string()),
                ..Default::default()
            },
        );
        let ghost = crate::ipc::GhostConfig {
            sandbox_profile: Some("web".to_string()),
            ..Default::default()
        };
        let draft = ExecOpts {
            workdir: Some("/srv".to_string()),
            user: Some("root".to_string()),
        };
        register(&state, "trial", "de-fit-t9", draft.clone());

        assert_eq!(
            super::super::ghost_sandbox::ghost_exec_opts(&state, "trial", Some(&ghost), &cfg),
            draft,
            "a registered trial ghost runs with the draft's options"
        );
        assert_eq!(
            super::super::ghost_sandbox::ghost_exec_opts(&state, "plain", Some(&ghost), &cfg),
            ExecOpts {
                workdir: Some("/w".to_string()),
                user: Some("alice".to_string()),
            },
            "any other ghost runs with its own profile's options"
        );
    }
}
