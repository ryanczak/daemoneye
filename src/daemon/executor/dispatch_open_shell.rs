//! `execute_tool_call`'s arms for the shell opener: `OpenShell`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;
use crate::ai::CallKind;
use crate::daemon::approval::gate::Gate;
use crate::daemon::executor::knowledge::artifact_gate::Asker;
use crate::daemon::executor::shell_sandbox::ask_sandbox_gate;

/// The sandbox branch of the `open_shell` arm, entered before the ordinary
/// gates whenever the call names `sandbox`. Each refusal is a result the
/// model reads that sends no frame and makes no sbx call; the order is the
/// phase's: ghost, host conflict, the engine's refusals, then the user.
///
/// `host` is the call's `host` argument, carried in because `SessionCtx`
/// does not hold it: the two arguments cannot combine.
#[allow(clippy::too_many_arguments)]
async fn open_shell_sandbox<C>(
    call: &PendingCall,
    client: &mut C,
    ctx: &SessionCtx<'_>,
    is_ghost: bool,
    host: Option<&str>,
    profile: &str,
    agent: Option<&str>,
    rows: Option<u64>,
    cols: Option<u64>,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let SessionCtx {
        session_id,
        shells,
        sandboxes,
        ..
    } = ctx;
    if is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: open_shell with sandbox is refused to a Ghost Shell: its \
             commands already run in its own sandbox"
                .to_string(),
        ));
    }
    if let Some(h) = host
        && !crate::host::HostId::is_local_spelling(h)
    {
        return Ok(ToolCallOutcome::Result(
            "Error: sandbox and host cannot be combined: a sandbox shell runs \
             in a local sbx sandbox"
                .to_string(),
        ));
    }
    let cfg = crate::config::current();
    if let Some(refusal) = super::shell_sandbox::sandbox_shell_refusal(&cfg.sandbox, profile, agent)
    {
        return Ok(ToolCallOutcome::Result(format!("Error: {refusal}")));
    }
    let resolved_profile = super::sbx_lifecycle::profile_for(&cfg.sandbox, Some(profile));
    let lines =
        crate::config::sandbox_shell_lines::sandbox_shell_lines(profile, &resolved_profile, agent);
    let who = Asker {
        id: &call.id,
        session_id: *session_id,
        human: ctx.human,
    };
    if let Err(outcome) = ask_sandbox_gate(
        who,
        Gate::SandboxShells,
        "open_shell",
        profile,
        "Open sandbox shell",
        profile.to_string(),
        lines,
        None,
        None,
        ctx.sessions,
        client,
    )
    .await?
    {
        return Ok(outcome);
    }
    {
        let owner = call_owner(is_ghost, *session_id);
        let size = knowledge::resolve_size(rows, cols, crate::shell::spawn_size());
        let exec = crate::shell::sbx::ExecOpts::for_profile_name(&cfg.sandbox, Some(profile));
        let outcome = open_approved_sandbox_shell_with(
            sandboxes,
            shells,
            owner,
            &cfg.sandbox,
            profile,
            agent,
            size,
            cfg.shells.max_per_owner,
            |id, sandbox| async move {
                crate::shell::spawn_sbx_host(id, &sandbox, Some(profile), &exec, size.0, size.1)
                    .await
            },
        );
        let sentence = super::client::with_keepalive_client(client, outcome).await;
        match sentence {
            Ok(Ok(text)) => Ok(ToolCallOutcome::Result(text)),
            Ok(Err(e)) => Ok(ToolCallOutcome::Result(format!("Error: {e}"))),
            Err(e) => Err(e),
        }
    }
}

/// The approved open: the engine with the production spawn (`spawn_sbx_host`
/// passed at the call site; a test passes a seam that serves the shell's
/// socket in-process), rendered as the sentence the model reads.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn open_approved_sandbox_shell_with<F, Fut>(
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    shells: &crate::shell::ShellRegistry,
    owner: crate::shell::Owner,
    cfg: &crate::config::SandboxConfig,
    profile: &str,
    agent: Option<&str>,
    size: (u16, u16),
    max_per_owner: u32,
    spawn: F,
) -> Result<String, String>
where
    F: FnOnce(crate::shell::ShellId, String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let run = sandboxes.sbx_runner();
    super::shell_sandbox::open_sandbox_shell_with(
        sandboxes,
        &run,
        cfg,
        shells,
        owner,
        max_per_owner,
        profile,
        agent,
        size.0,
        size.1,
        spawn,
    )
    .await
    .map(|opened| {
        let mut text = format!(
            "Opened shell {} in sandbox {} (profile {}, workload {}) at {}x{}. \
             Run commands in it with run_terminal_command(shell: \"{}\") — \
             interactive: true for a TUI such as an agent — read it with \
             read_shell_screen, type into it with send_input. {}",
            opened.shell_id.as_str(),
            opened.sandbox,
            opened.profile,
            opened.workload,
            size.0,
            size.1,
            opened.shell_id.as_str(),
            if opened.kept {
                "close_shell ends it."
            } else {
                "close_shell ends it, and its sandbox is removed within a minute."
            },
        );
        if let Some(note) = super::shell_sandbox::kept_note(&opened) {
            text.push(' ');
            text.push_str(&note);
        }
        text
    })
}

pub(super) async fn dispatch<C>(
    call: &PendingCall,
    client: &mut C,
    ctx: SessionCtx<'_>,
    ghost_policy: &Option<GhostPolicy>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let SessionCtx {
        session_id, shells, ..
    } = ctx;
    match &call.kind {
        CallKind::OpenShell {
            host,
            rows,
            cols,
            sandbox,
            agent,
        } => {
            // A call that names `sandbox` goes to the sandbox branch before
            // any ordinary gate: its own refusals are first, and the plain
            // open's ghost gate must not refuse a chat call that asked for a
            // sandbox shell.
            if let Some(profile) = sandbox.as_deref() {
                return open_shell_sandbox(
                    call,
                    client,
                    &ctx,
                    is_ghost,
                    host.as_deref(),
                    profile,
                    agent.as_deref(),
                    *rows,
                    *cols,
                )
                .await;
            }
            // An `agent` without `sandbox` is refused before the plain open.
            if agent.is_some() {
                return Ok(ToolCallOutcome::Result(
                    "Error: agent needs sandbox: name the profile whose \
                     sandbox runs the agent"
                        .to_string(),
                ));
            }
            'arm: {
                // The ghost sandbox gate, before anything else — the same two
                // fail-closed conditions the foreground gate refuses on: an
                // enabled sandbox (this shell would be a plain host PTY) and the
                // startup-load fallback (bug-19-1).
                let config = crate::config::current();
                if let Some(r) = ghost_shell_open_refusal(
                    is_ghost,
                    &config,
                    crate::config::startup_error().as_ref(),
                ) {
                    break 'arm Ok(ToolCallOutcome::Result(r));
                }
                if let Some(policy) = ghost_policy.as_ref() {
                    let asked = match resolve_host_for_self_open(host.as_deref()) {
                        Ok(parsed) => parsed,
                        Err(msg) => {
                            break 'arm Ok(ToolCallOutcome::Result(format!("Error: {msg}")));
                        }
                    };
                    if let Some(msg) = refuse_ghost_host(policy, &asked, "open_shell", session_id) {
                        break 'arm Ok(ToolCallOutcome::Result(msg));
                    }
                }
                // A self host (M52 phase-11e) spawns here: the open's own
                // decision lands `HostId::Local` — no ssh connect first.
                if matches!(
                    resolve_host_for_self_open(host.as_deref()),
                    Ok(crate::host::HostId::Local)
                ) && host
                    .as_deref()
                    .is_some_and(|h| !crate::host::HostId::is_local_spelling(h))
                {
                    return Ok(ToolCallOutcome::Result(
                        knowledge::open_shell(
                            shells,
                            &call_owner(is_ghost, session_id),
                            host.as_deref(),
                            *rows,
                            *cols,
                        )
                        .await,
                    ));
                }
                if let Err(msg) =
                    connect_named_host(host.as_deref(), is_ghost, call.id(), client).await
                {
                    crate::daemon::utils::log_event(
                        "ssh_connect_failed",
                        serde_json::json!({
                            "session": session_id.unwrap_or("-"),
                            "tool": "open_shell",
                            "requested_host": host.as_deref().unwrap_or("local"),
                            "error": msg,
                        }),
                    );
                    break 'arm Ok(ToolCallOutcome::Result(format!("Error: {msg}")));
                }
                Ok(ToolCallOutcome::Result(
                    knowledge::open_shell(
                        shells,
                        &call_owner(is_ghost, session_id),
                        host.as_deref(),
                        *rows,
                        *cols,
                    )
                    .await,
                ))
            }
        }

        CallKind::RunSandbox {
            profile,
            command,
            timeout_secs,
        } => {
            run_sandbox(
                call,
                client,
                &ctx,
                is_ghost,
                profile,
                command,
                *timeout_secs,
            )
            .await
        }

        _ => anyhow::bail!("{} is not one of the shell opener", call.tool_name()),
    }
}

/// The `run_sandbox` arm (M50 04b): run one command now in a fresh sandbox
/// built from a profile, through phase 04a's engine. Asked on every call —
/// never session-granted. Each refusal is a result the model reads that
/// sends no frame and makes no sbx call, in order: ghost, an empty command,
/// the engine's profile refusals, then the user.
async fn run_sandbox<C>(
    call: &PendingCall,
    client: &mut C,
    ctx: &SessionCtx<'_>,
    is_ghost: bool,
    profile: &str,
    command: &str,
    timeout_secs: Option<u64>,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let SessionCtx { sandboxes, .. } = ctx;
    if is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: run_sandbox is refused to a Ghost Shell: its commands \
             already run in its own sandbox"
                .to_string(),
        ));
    }
    if command.trim().is_empty() {
        return Ok(ToolCallOutcome::Result(
            "Error: run_sandbox needs a command".to_string(),
        ));
    }
    let cfg = crate::config::current();
    if let Some(refusal) = super::shell_sandbox::sandbox_shell_refusal(&cfg.sandbox, profile, None)
    {
        return Ok(ToolCallOutcome::Result(format!("Error: {refusal}")));
    }
    let resolved_profile = super::sbx_lifecycle::profile_for(&cfg.sandbox, Some(profile));
    let lines = crate::config::sandbox_shell_lines::sandbox_run_lines(profile, &resolved_profile);
    let who = Asker {
        id: &call.id,
        session_id: ctx.session_id,
        human: ctx.human,
    };
    if let Err(outcome) = ask_sandbox_gate(
        who,
        Gate::SandboxRuns,
        "run_sandbox",
        profile,
        "Run in sandbox",
        profile.to_string(),
        lines,
        Some(command),
        None,
        ctx.sessions,
        client,
    )
    .await?
    {
        return Ok(outcome);
    }
    let run = sandboxes.sbx_runner();
    let report = super::client::with_keepalive_client(
        client,
        super::shell_sandbox::run_in_sandbox(
            sandboxes,
            &run,
            &cfg.sandbox,
            profile,
            command,
            timeout_secs.unwrap_or(120),
        ),
    )
    .await?;
    Ok(ToolCallOutcome::Result(report.render()))
}

#[cfg(test)]
mod gate_tests {
    use super::ghost_shell_open_refusal;

    fn readable(sandbox_enabled: bool) -> crate::config::Config {
        let mut c = crate::config::Config::default();
        c.sandbox.enabled = sandbox_enabled;
        c
    }

    /// A startup load failure as `Config::load` wraps it: the parse error
    /// under a `parsing <path>` context.
    fn startup_failure() -> anyhow::Error {
        anyhow::anyhow!("expected `=`, found newline at line 3")
            .context("parsing /home/op/.daemoneye/etc/config.toml")
    }

    #[test]
    fn ghost_open_shell_refusal_refuses_a_ghost_when_the_sandbox_is_on() {
        let r = ghost_shell_open_refusal(true, &readable(true), None);
        assert!(
            r.is_some(),
            "a ghost is refused open_shell while the sandbox is enabled"
        );
    }

    #[test]
    fn ghost_open_shell_refusal_allows_a_ghost_when_the_sandbox_is_off() {
        assert_eq!(
            ghost_shell_open_refusal(true, &readable(false), None),
            None,
            "with the sandbox off, open_shell is no worse for a ghost than any other command"
        );
    }

    #[test]
    fn ghost_open_shell_refusal_allows_a_chat_call_with_the_sandbox_on() {
        assert_eq!(
            ghost_shell_open_refusal(false, &readable(true), None),
            None,
            "the sandbox gate is a ghost gate; a chat session opens shells as before"
        );
    }

    /// A ghost running on fallback defaults because its startup load failed
    /// is refused, and the refusal names the load error.
    #[test]
    fn ghost_open_shell_is_refused_while_the_daemon_runs_on_fallback_defaults() {
        let e = startup_failure();
        let r = ghost_shell_open_refusal(true, &readable(false), Some(&e));
        let text = r.expect("a ghost on fallback defaults is refused");
        assert!(
            text.contains("expected `=`, found newline at line 3"),
            "the refusal must name the load error, got: {text}"
        );
        assert!(
            text.contains("/home/op/.daemoneye/etc/config.toml"),
            "the refusal must name the file under its context, got: {text}"
        );
        assert!(
            text.contains("fallback defaults"),
            "the refusal must say the daemon is on defaults, got: {text}"
        );
        assert!(
            text.starts_with("Error:"),
            "the refusal is an error the model reads, got: {text}"
        );
        assert!(
            text.contains("open_shell"),
            "the refusal names the tool, got: {text}"
        );
    }
}

/// Drives `execute_tool_call` for one tool call against a fixture registry
/// and session store, returning the tool result text. `session_id` is the
/// ghost's session id; the caller owns the registry fixture and the store.
#[cfg(test)]
pub(super) mod harness {
    use super::*;
    use crate::ipc::Request;

    pub(super) async fn run_call(
        call: &PendingCall,
        session_id: &str,
        store: &SessionStore,
        reg: &crate::shell::ShellRegistry,
    ) -> String {
        let (mut tx, _client_rx) = tokio::io::duplex(64 * 1024);
        let (_client_tx, rx) = tokio::io::duplex(64 * 1024);
        let mut rx = tokio::io::BufReader::new(rx);
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut tx, &mut rx);
        let outcome = execute_tool_call(
            call,
            &mut client,
            SessionCtx {
                session_id: Some(session_id),
                sessions: store,
                shells: reg,
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: true,
            },
            &Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("the tool call must not error");
        match outcome {
            ToolCallOutcome::Result(t) => t,
            ToolCallOutcome::UserMessage(t) => format!("[redirected] {t}"),
            ToolCallOutcome::SpawnGhostSession { tool_result, .. } => tool_result,
        }
    }

    pub(super) fn ghost_session() -> crate::daemon::session::SessionEntry {
        crate::daemon::session::SessionEntry::new_ghost(
            "test",
            crate::ipc::GhostConfig::default(),
            crate::daemon::ghost::GhostTrigger::Webhook,
            vec![],
        )
    }

    pub(super) fn open_shell_call() -> PendingCall {
        PendingCall {
            id: "os-1".to_string(),
            thought_signature: None,
            kind: CallKind::OpenShell {
                host: None,
                rows: None,
                cols: None,
                sandbox: None,
                agent: None,
            },
        }
    }

    /// The sandbox variant of `run_call`: the client's frames are captured
    /// (so a test counts the `ApprovalPrompt`s) and the canned bytes are
    /// the reply the prompt read. `is_ghost` decides the session's kind.
    #[derive(Debug)]
    pub(super) struct SandboxRun {
        pub(super) outcome: ToolCallOutcome,
        pub(super) frames: Vec<Response>,
    }

    pub(super) async fn run_sandbox_call(
        call: &PendingCall,
        session_id: &str,
        store: &SessionStore,
        reg: &crate::shell::ShellRegistry,
        sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
        canned: Vec<u8>,
    ) -> SandboxRun {
        run_sandbox_call_as(call, session_id, true, store, reg, sandboxes, canned).await
    }

    /// `run_sandbox_call` with an explicit `human` flag on the `SessionCtx`:
    /// the unattended-refusal tests drive this one.
    pub(super) async fn run_sandbox_call_as(
        call: &PendingCall,
        session_id: &str,
        human: bool,
        store: &SessionStore,
        reg: &crate::shell::ShellRegistry,
        sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
        canned: Vec<u8>,
    ) -> SandboxRun {
        let out: Vec<u8> = Vec::new();
        let mut writer = CapturingWriter(out);
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(canned));
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
        let outcome = execute_tool_call(
            call,
            &mut client,
            SessionCtx {
                session_id: Some(session_id),
                sessions: store,
                shells: reg,
                bus: crate::bus::global(),
                sandboxes,
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human,
            },
            &Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("the tool call must not error");
        let frames: Vec<Response> = String::from_utf8_lossy(&writer.0)
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        SandboxRun { outcome, frames }
    }

    /// Collects what `send` writes so the test can read the frames back.
    pub(super) struct CapturingWriter(pub(super) Vec<u8>);

    impl tokio::io::AsyncWrite for CapturingWriter {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            self.0.extend_from_slice(buf);
            std::task::Poll::Ready(Ok(buf.len()))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    pub(super) fn sandbox_shell_call(
        profile: &str,
        agent: Option<&str>,
        host: Option<&str>,
    ) -> PendingCall {
        PendingCall {
            id: "sb-1".to_string(),
            thought_signature: None,
            kind: CallKind::OpenShell {
                host: host.map(str::to_string),
                rows: None,
                cols: None,
                sandbox: Some(profile.to_string()),
                agent: agent.map(str::to_string),
            },
        }
    }

    pub(super) fn sandbox_reply(id: &str, approved: bool, msg: Option<&str>) -> Vec<u8> {
        let answer = match msg {
            Some(text) => crate::ipc::ApprovalAnswer::Redirect {
                text: text.to_string(),
            },
            None if approved => crate::ipc::ApprovalAnswer::Once,
            None => crate::ipc::ApprovalAnswer::Deny,
        };
        let line = serde_json::to_string(&Request::ApprovalResponse {
            id: id.to_string(),
            answer,
        })
        .expect("reply serialises");
        format!("{line}\n").into_bytes()
    }

    pub(super) fn sandbox_profiled_config() -> crate::config::SandboxConfig {
        crate::daemon::executor::ghost_sandbox::test_support::enabled_sbx()
    }

    /// Writes `[sandbox] enabled = true` under the test HOME, so
    /// `config::current()` inside the dispatch arm sees an enabled sandbox.
    pub(super) fn enable_sandbox_config() {
        crate::config::Config::ensure_dirs().ok();
        std::fs::write(
            crate::config::etc_dir().join("config.toml"),
            "[sandbox]\nenabled = true\n",
        )
        .expect("write config.toml");
    }

    /// Installs the fake runner in `sandboxes` and returns the calls handle.
    pub(super) fn fake_runner_in(
        sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    ) -> (
        Arc<std::sync::Mutex<Vec<Vec<String>>>>,
        crate::daemon::executor::ghost_sandbox::test_support::CannedRuns,
    ) {
        let (runner, calls, canned) = crate::daemon::executor::ghost_sandbox::test_support::fake();
        sandboxes.set_sbx_runner(runner);
        (calls, canned)
    }
}

/// The sandbox branch's own tests: refusals, the prompt round trip, the
/// declined and redirected answers, and the approved open.
#[cfg(test)]
mod sandbox_tests {
    use super::super::{CallKind, PendingCall, SessionStore, with_sessions};
    use super::harness::{
        enable_sandbox_config, fake_runner_in, ghost_session, run_sandbox_call,
        sandbox_profiled_config, sandbox_reply, sandbox_shell_call,
    };
    use super::*;

    pub(super) fn prompt_frames(frames: &[Response]) -> Vec<&Response> {
        frames
            .iter()
            .filter(|f| matches!(f, Response::ApprovalPrompt(_)))
            .collect()
    }

    /// A ghost naming `sandbox` is refused before anything is sent to the
    /// user or sbx: the exact sentence, no prompt frame, no argv.
    #[tokio::test]
    async fn a_ghost_is_refused_a_sandbox_open_with_no_frame() {
        let (_guard, _home) = crate::test_home();
        enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        with_sessions(&store, |s| {
            s.insert("gsid-sb-1".to_string(), ghost_session());
        });
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let run = run_sandbox_call(
            &sandbox_shell_call("default", None, None),
            "gsid-sb-1",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("sb-1", true, None),
        )
        .await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::Result(
                "Error: open_shell with sandbox is refused to a Ghost Shell: \
                 its commands already run in its own sandbox"
                    .to_string()
            )
        );
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "no prompt is sent to a ghost: {run:?}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "a refusal makes no sbx call: {:?}",
            calls.lock().unwrap()
        );
    }

    /// An `agent` without `sandbox` is refused before the plain open runs.
    #[tokio::test]
    async fn an_agent_without_a_sandbox_is_refused() {
        let (_guard, _home) = crate::test_home();
        enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let call = PendingCall {
            id: "ag-1".to_string(),
            thought_signature: None,
            kind: CallKind::OpenShell {
                host: None,
                rows: None,
                cols: None,
                sandbox: None,
                agent: Some("claude".to_string()),
            },
        };
        let run = run_sandbox_call(&call, "sess-sb-2", &store, &reg, &sandboxes, Vec::new()).await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::Result(
                "Error: agent needs sandbox: name the profile whose sandbox \
                 runs the agent"
                    .to_string()
            )
        );
        let shells = crate::shell::with_shells(&reg, |s| s.len());
        assert_eq!(shells, 0, "no shell is registered");
        assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
    }

    /// `host` naming anything but `local` cannot combine with `sandbox`.
    #[tokio::test]
    async fn a_sandbox_with_a_host_is_refused() {
        let (_guard, _home) = crate::test_home();
        enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let run = run_sandbox_call(
            &sandbox_shell_call("default", None, Some("pinky")),
            "sess-sb-3",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("sb-1", true, None),
        )
        .await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::Result(
                "Error: sandbox and host cannot be combined: a sandbox shell \
                 runs in a local sbx sandbox"
                    .to_string()
            )
        );
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "no prompt is sent: {run:?}"
        );
        assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
    }

    /// An unknown profile is refused before the user is asked: no
    /// `ApprovalPrompt` frame, no sbx call.
    #[tokio::test]
    async fn an_unknown_profile_is_refused_before_the_prompt() {
        let (_guard, _home) = crate::test_home();
        enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let run = run_sandbox_call(
            &sandbox_shell_call("nope", None, None),
            "sess-sb-4",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("sb-1", true, None),
        )
        .await;

        let text = match &run.outcome {
            ToolCallOutcome::Result(t) => t,
            other => panic!("expected a Result, got {other:?}"),
        };
        assert!(
            text.contains("sandbox unavailable"),
            "the refusal is the engine's: {text}"
        );
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "the refusal comes before the prompt: {run:?}"
        );
        assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
    }

    /// A decline is the gate's refusal text: exactly one prompt frame,
    /// whose lines are what `sandbox_shell_lines` builds, and no sbx call.
    #[tokio::test]
    async fn a_declined_sandbox_open_makes_no_sbx_call() {
        let (_guard, _home) = crate::test_home();
        enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let run = run_sandbox_call(
            &sandbox_shell_call("default", None, None),
            "sess-sb-5",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("sb-1", false, None),
        )
        .await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::Result("Error: open_shell was denied by the user.".to_string()),
            "the gate's denied text"
        );
        let prompts = prompt_frames(&run.frames);
        assert_eq!(prompts.len(), 1, "exactly one prompt: {run:?}");
        let Response::ApprovalPrompt(frame) = prompts[0] else {
            panic!("expected an ApprovalPrompt, got {run:?}");
        };
        assert_eq!(frame.id, "sb-1");
        assert_eq!(frame.gate, "sandbox_shells");
        assert_eq!(frame.where_label.as_deref(), Some("default"));
        assert_eq!(frame.session_offer.as_deref(), Some("default"));
        let lines = &frame.lines;
        let expected = crate::config::sandbox_shell_lines::sandbox_shell_lines(
            "default",
            &crate::config::SandboxProfile::default(),
            None,
        );
        assert_eq!(lines, &expected, "the lines are the panel's");
        assert!(
            calls.lock().unwrap().is_empty(),
            "a decline makes no sbx call: {:?}",
            calls.lock().unwrap()
        );
    }

    /// A typed message redirects the turn: the text becomes the user's.
    #[tokio::test]
    async fn a_redirected_sandbox_open_returns_the_users_message() {
        let (_guard, _home) = crate::test_home();
        enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let run = run_sandbox_call(
            &sandbox_shell_call("default", None, None),
            "sess-sb-6",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("sb-1", false, Some("use codex")),
        )
        .await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::UserMessage("use codex".to_string())
        );
        assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
    }

    /// The approved open registers a sandbox shell: the exact sentence,
    /// the record's `sandbox` naming the minted name, and the sandbox torn
    /// down at the end.
    #[tokio::test]
    async fn an_approved_sandbox_open_registers_a_sandbox_shell() {
        let (_guard, _home) = crate::test_home();
        let (runner, calls, canned) = crate::daemon::executor::ghost_sandbox::test_support::fake();
        crate::daemon::executor::ghost_sandbox::test_support::push_ready(&canned);
        canned
            .lock()
            .unwrap()
            .push(crate::daemon::executor::ghost_sandbox::test_support::ok_run(""));
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        sandboxes.set_sbx_runner(runner);
        let reg = crate::shell::ShellRegistry::default();
        let owner = crate::shell::Owner::Chat("sess-sb-7".to_string());
        let cfg = sandbox_profiled_config();
        let size = (24, 80);

        let outcome = open_approved_sandbox_shell_with(
            &sandboxes,
            &reg,
            owner,
            &cfg,
            "default",
            None,
            size,
            5,
            |id, _sandbox| async move {
                crate::daemon::executor::ghost_sandbox::test_support::spawn_in_process_host(id)
                    .await
            },
        )
        .await
        .expect("the open succeeds");

        let (id, sandbox_name) = crate::shell::with_shells(&reg, |store| {
            let record = store.values().next().expect("one shell registered");
            (
                record.id.as_str().to_string(),
                record
                    .sandbox
                    .clone()
                    .expect("a sandbox shell names its sandbox"),
            )
        });
        assert_eq!(
            outcome,
            format!(
                "Opened shell {id} in sandbox {sandbox_name} (profile default, \
                 workload shell) at 24x80. Run commands in it with \
                 run_terminal_command(shell: \"{id}\") — interactive: true for \
                 a TUI such as an agent — read it with read_shell_screen, type \
                 into it with send_input. close_shell ends it, and its sandbox \
                 is removed within a minute."
            ),
            "the exact opened sentence"
        );
        assert!(
            sandbox_name.starts_with("de-shell-"),
            "the minted name is a de-shell-* name: {sandbox_name}"
        );
        assert!(
            calls
                .lock()
                .unwrap()
                .iter()
                .any(|argv| argv.first().map(String::as_str) == Some("create")),
            "a create ran: {:?}",
            calls.lock().unwrap()
        );

        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &sandboxes.sbx_runner(),
            &sandbox_name,
        )
        .await;
    }

    /// A kept profile's open result says `close_shell ends it.` and carries
    /// the kept note; it never says the sandbox is removed within a minute
    /// (M50 13c F2).
    #[tokio::test]
    async fn a_kept_open_result_does_not_say_removed() {
        let (_guard, _home) = crate::test_home();
        let (runner, _calls, canned) = crate::daemon::executor::ghost_sandbox::test_support::fake();
        crate::daemon::executor::ghost_sandbox::test_support::push_ready(&canned);
        // `reuse_kept` runs its own preflight plus an `sbx ls`; a listed
        // nothing falls through to the create path's own preflight and
        // create, exactly as `a_kept_profile_creates_when_nothing_is_listed`
        // seeds them.
        canned
            .lock()
            .unwrap()
            .push(crate::daemon::executor::ghost_sandbox::test_support::ok_run("[]"));
        crate::daemon::executor::ghost_sandbox::test_support::push_ready(&canned);
        canned
            .lock()
            .unwrap()
            .push(crate::daemon::executor::ghost_sandbox::test_support::ok_run(""));
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        sandboxes.set_sbx_runner(runner);
        let reg = crate::shell::ShellRegistry::default();
        let owner = crate::shell::Owner::Chat("sess-sb-keep".to_string());
        let profile = crate::config::SandboxProfile {
            keep: true,
            ..Default::default()
        };
        let cfg = crate::config::SandboxConfig {
            enabled: true,
            profile: [("keptweb".to_string(), profile)].into_iter().collect(),
            ..Default::default()
        };

        let outcome = open_approved_sandbox_shell_with(
            &sandboxes,
            &reg,
            owner,
            &cfg,
            "keptweb",
            None,
            (24, 80),
            5,
            |id, _sandbox| async move {
                crate::daemon::executor::ghost_sandbox::test_support::spawn_in_process_host(id)
                    .await
            },
        )
        .await
        .expect("the open succeeds");

        assert!(outcome.contains("close_shell ends it."), "{outcome}");
        assert!(!outcome.contains("removed within a minute"), "{outcome}");
        assert!(
            outcome.contains("The sandbox de-shell-keep-keptweb is kept"),
            "{outcome}"
        );

        let sandbox_name = crate::shell::with_shells(&reg, |store| {
            store
                .values()
                .next()
                .expect("one shell registered")
                .sandbox
                .clone()
                .expect("a sandbox shell names its sandbox")
        });
        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &sandboxes.sbx_runner(),
            &sandbox_name,
        )
        .await;
    }
}

/// The arm's sandbox gate, driven end to end (bug-02-1): a ghost's
/// `open_shell` with `[sandbox] enabled = true` is refused through
/// `execute_tool_call` — the result names `wait: false`, and the registry
/// the arm was given stays empty. Only a test through the arm proves the arm
/// asks the gate and asks it before spawning; the pure-function tests in
/// `gate_tests` prove only what the gate decides.
#[cfg(test)]
mod arm_gate_tests {
    use super::super::{CallKind, PendingCall, SessionStore, with_sessions};
    use super::harness::{ghost_session, run_call};

    /// Writes `etc/config.toml` under the test HOME, the way
    /// `src/config/handle.rs`'s `write_config` does: no handle is installed
    /// in tests, so `crate::config::current()` re-reads this file on every
    /// call and the gate sees what was written.
    fn write_config(text: &str) {
        crate::config::Config::ensure_dirs().ok();
        std::fs::write(crate::config::etc_dir().join("config.toml"), text)
            .expect("write config.toml");
    }

    #[tokio::test]
    async fn ghost_open_shell_is_refused_while_the_sandbox_is_on() {
        let (_guard, _home) = crate::test_home();
        write_config("[sandbox]\nenabled = true\n");
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        with_sessions(&store, |s| {
            s.insert("gsid-sandbox-on".to_string(), ghost_session());
        });

        let text = run_call(
            &PendingCall {
                id: "os-1".to_string(),
                thought_signature: None,
                kind: CallKind::OpenShell {
                    host: None,
                    rows: None,
                    cols: None,
                    sandbox: None,
                    agent: None,
                },
            },
            "gsid-sandbox-on",
            &store,
            &reg,
        )
        .await;

        assert!(
            text.contains("wait: false"),
            "the refusal must suggest wait: false, got: {text}"
        );
        assert!(
            !text.contains("Opened shell"),
            "the shell must not open, got: {text}"
        );
        let empty = crate::shell::with_shells(&reg, |store| store.is_empty());
        assert!(
            empty,
            "the arm was given this registry and must spawn into nothing: {text}"
        );
    }
}

/// The end-to-end owner rule (sandbox off): a ghost's `open_shell` lands a
/// shell owned by `Owner::Ghost(<session id>)`, the ghost lists it and closes
/// it through the executor without an "is not yours" refusal, and the
/// teardown's `close_owner_shells` finds nothing left.
///
/// `close_shell` and `send_input` read the daemon's **global** registry
/// (`crate::shell::registry()`), not `SessionCtx.shells`, so both the open
/// and the close go through the executor with the global registry as the
/// context's — the way a real run reaches it, and the way
/// `approved_path_tests` in `dispatch_foreground.rs` drives the pair.
#[cfg(test)]
mod owner_tests {
    use super::super::{CallKind, PendingCall, SessionStore, with_sessions};
    use super::harness::{ghost_session, open_shell_call, run_call};
    use crate::ai::ShellCall;
    use crate::shell::Owner;

    /// The end-to-end owner rule (sandbox off): a ghost's `open_shell` lands a
    /// shell owned by `Owner::Ghost(<session id>)`, the ghost lists it and
    /// closes it through the executor without an "is not yours" refusal, and
    /// the teardown's `close_owner_shells` finds nothing left.
    ///
    /// `close_shell` and `send_input` read the daemon's **global** registry
    /// (`crate::shell::registry()`), not `SessionCtx.shells`, so both the
    /// open and the close go through the executor with the global registry as
    /// the context's — the way a real run reaches it, and the way
    /// `approved_path_tests` in `dispatch_foreground.rs` drives the pair.
    #[tokio::test]
    async fn ghost_open_shell_is_owned_by_the_ghost_and_usable_by_it() {
        let (_guard, _home) = crate::test_home();
        let reg = crate::shell::registry();
        let store = SessionStore::new();
        with_sessions(&store, |s| {
            s.insert("gsid-open-e2e".to_string(), ghost_session());
        });

        let text = run_call(&open_shell_call(), "gsid-open-e2e", &store, reg).await;
        assert!(
            text.contains("Opened shell"),
            "with the sandbox off the ghost still opens a shell, got: {text}"
        );
        let owned = crate::shell::with_shells(reg, |s| {
            s.values()
                .find(|r| r.owner == Owner::Ghost("gsid-open-e2e".to_string()))
                .map(|r| r.id.as_str().to_string())
        });
        let id = owned.expect("the opened shell must be owned by Owner::Ghost(gsid-open-e2e)");

        let list = run_call(
            &PendingCall {
                id: "ls-1".to_string(),
                thought_signature: None,
                kind: CallKind::Shell(ShellCall::ListShells { scope: None }),
            },
            "gsid-open-e2e",
            &store,
            reg,
        )
        .await;
        assert!(
            list.contains(&id),
            "list_shells (default scope) must list the ghost's shell {id}, got: {list}"
        );
        assert!(
            !list.contains("is not yours"),
            "listing must not be refused, got: {list}"
        );

        let close = run_call(
            &PendingCall {
                id: "cs-1".to_string(),
                thought_signature: None,
                kind: CallKind::Shell(ShellCall::CloseShell { shell: id.clone() }),
            },
            "gsid-open-e2e",
            &store,
            reg,
        )
        .await;
        assert!(
            !close.contains("is not yours"),
            "close_shell on the ghost's own shell must not be refused, got: {close}"
        );
        assert!(
            !close.contains("Error:"),
            "the close must not fail: {close}"
        );
        // The close is one-way (`Sent TERM`) or observed (`Closed shell`);
        // both name the id and neither refuses. Ownership is what this test
        // pins: the refusal path would have said "is not yours".
        assert!(
            close.contains(&format!("shell {id}")),
            "the close answers about the ghost's shell: {close}"
        );
        crate::daemon::executor::knowledge::close_owner_shells(
            reg,
            &Owner::Ghost("gsid-open-e2e".to_string()),
            std::time::Duration::from_secs(2),
        )
        .await;
    }

    /// The teardown contract: after `close_owner_shells(Owner::Ghost(<id>))`,
    /// no shell the ghost opened remains. Opens two shells through the
    /// executor so the teardown has more than one record to close.
    #[tokio::test]
    async fn teardown_closes_every_shell_the_ghost_opened() {
        let (_guard, _home) = crate::test_home();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        with_sessions(&store, |s| {
            s.insert("gsid-teardown-e2e".to_string(), ghost_session());
        });

        let first = run_call(&open_shell_call(), "gsid-teardown-e2e", &store, &reg).await;
        let second = run_call(&open_shell_call(), "gsid-teardown-e2e", &store, &reg).await;
        assert!(
            first.contains("Opened shell") && second.contains("Opened shell"),
            "both opens must land, got: {first} | {second}"
        );
        let count = crate::shell::with_shells(&reg, |s| {
            s.values()
                .filter(|r| r.owner == Owner::Ghost("gsid-teardown-e2e".to_string()))
                .count()
        });
        assert_eq!(count, 2, "both shells belong to the ghost");

        let closed = crate::daemon::executor::knowledge::close_owner_shells(
            &reg,
            &Owner::Ghost("gsid-teardown-e2e".to_string()),
            std::time::Duration::from_secs(2),
        )
        .await;
        assert_eq!(closed.len(), 2, "the teardown closes both, got: {closed:?}");
        let live = crate::shell::with_shells(&reg, |s| {
            s.values()
                .filter(|r| r.exited_unix.is_none())
                .map(|r| r.id.as_str().to_string())
                .collect::<Vec<_>>()
        });
        assert!(
            live.is_empty(),
            "no live shell the ghost opened remains (the reaper owns the exited records): {live:?}"
        );
    }
}

/// The `run_sandbox` tool's tests (M50 04b): the refusals before the prompt,
/// the prompt round trip with its command, the declined / redirected /
/// approved answers, and the report.
#[cfg(test)]
mod run_tool_tests {
    use super::super::{CallKind, PendingCall, SessionStore, with_sessions};
    use super::harness::{
        SandboxRun, fake_runner_in, run_sandbox_call, run_sandbox_call_as, sandbox_reply,
        sandbox_shell_call,
    };
    use super::*;
    use crate::shell::with_shells;

    fn prompt_frames(frames: &[Response]) -> Vec<&Response> {
        frames
            .iter()
            .filter(|f| matches!(f, Response::ApprovalPrompt(_)))
            .collect()
    }

    async fn run_tool(
        call: &PendingCall,
        session_id: &str,
        store: &SessionStore,
        reg: &crate::shell::ShellRegistry,
        sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
        canned: Vec<u8>,
    ) -> SandboxRun {
        run_sandbox_call(call, session_id, store, reg, sandboxes, canned).await
    }

    /// The `run_tool` variant with an explicit `human` flag on the
    /// `SessionCtx`: an unattended turn must refuse without a frame.
    async fn run_tool_as(
        call: &PendingCall,
        session_id: &str,
        human: bool,
        store: &SessionStore,
        reg: &crate::shell::ShellRegistry,
        sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
        canned: Vec<u8>,
    ) -> SandboxRun {
        run_sandbox_call_as(call, session_id, human, store, reg, sandboxes, canned).await
    }

    #[tokio::test]
    async fn run_sandbox_is_refused_to_a_ghost() {
        let (_guard, _home) = crate::test_home();
        super::harness::enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        with_sessions(&store, |s| {
            s.insert("gsid-rs-1".to_string(), super::harness::ghost_session());
        });
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let call = PendingCall {
            id: "rs-1".to_string(),
            thought_signature: None,
            kind: CallKind::RunSandbox {
                profile: "default".to_string(),
                command: "echo hi".to_string(),
                timeout_secs: None,
            },
        };
        let run = run_tool(&call, "gsid-rs-1", &store, &reg, &sandboxes, Vec::new()).await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::Result(
                "Error: run_sandbox is refused to a Ghost Shell: its commands \
                 already run in its own sandbox"
                    .to_string()
            ),
            "the exact refusal"
        );
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "no frame is sent: {:?}",
            run.frames
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "no sbx call: {:?}",
            calls.lock().unwrap()
        );
    }

    #[tokio::test]
    async fn run_sandbox_needs_a_command() {
        let (_guard, _home) = crate::test_home();
        super::harness::enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let call = PendingCall {
            id: "rs-2".to_string(),
            thought_signature: None,
            kind: CallKind::RunSandbox {
                profile: "default".to_string(),
                command: "  ".to_string(),
                timeout_secs: None,
            },
        };
        let run = run_tool(&call, "sess-rs-2", &store, &reg, &sandboxes, Vec::new()).await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::Result("Error: run_sandbox needs a command".to_string()),
            "the exact refusal"
        );
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "no frame is sent: {:?}",
            run.frames
        );
        assert!(calls.lock().unwrap().is_empty(), "no sbx call");
    }

    #[tokio::test]
    async fn run_sandbox_refuses_an_unknown_profile_before_the_prompt() {
        let (_guard, _home) = crate::test_home();
        super::harness::enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let call = PendingCall {
            id: "rs-3".to_string(),
            thought_signature: None,
            kind: CallKind::RunSandbox {
                profile: "nosuch".to_string(),
                command: "echo hi".to_string(),
                timeout_secs: None,
            },
        };
        // The canned reply would approve a prompt that must never be sent.
        let run = run_tool(
            &call,
            "sess-rs-3",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("rs-3", true, None),
        )
        .await;

        let text = match &run.outcome {
            ToolCallOutcome::Result(t) => t.clone(),
            other => panic!("expected a result, got {other:?}"),
        };
        assert!(
            text.starts_with("Error: sandbox unavailable:"),
            "the profile refusal comes first: {text}"
        );
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "no prompt is sent: {:?}",
            run.frames
        );
        assert!(calls.lock().unwrap().is_empty(), "no sbx call");
    }

    #[tokio::test]
    async fn a_declined_run_makes_no_sbx_call() {
        let (_guard, _home) = crate::test_home();
        super::harness::enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let call = PendingCall {
            id: "rs-4".to_string(),
            thought_signature: None,
            kind: CallKind::RunSandbox {
                profile: "default".to_string(),
                command: "echo hi".to_string(),
                timeout_secs: None,
            },
        };
        let run = run_tool(
            &call,
            "sess-rs-4",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("rs-4", false, None),
        )
        .await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::Result("Error: run_sandbox was denied by the user.".to_string()),
            "the gate's denied sentence"
        );
        let prompts = prompt_frames(&run.frames);
        assert_eq!(prompts.len(), 1, "exactly one prompt: {:?}", run.frames);
        let Response::ApprovalPrompt(frame) = prompts[0] else {
            panic!("expected an ApprovalPrompt, got {run:?}");
        };
        assert_eq!(frame.id, "rs-4");
        assert_eq!(frame.gate, "sandbox_runs");
        assert_eq!(frame.where_label.as_deref(), Some("default"));
        assert_eq!(frame.session_offer, None, "sandbox_runs is not grantable");
        assert_eq!(
            frame
                .lines
                .iter()
                .find(|l| l.starts_with("command: "))
                .map(String::as_str),
            Some("command: echo hi"),
            "the command rides as a masked line"
        );
        let expected = crate::config::sandbox_shell_lines::sandbox_run_lines(
            "default",
            &crate::config::SandboxProfile::default(),
        );
        let command_line = frame
            .lines
            .iter()
            .position(|l| l.starts_with("command: "))
            .expect("a command line exists");
        let mut sent = frame.lines.clone();
        sent.remove(command_line);
        assert_eq!(&sent, &expected, "the lines are the run panel's");
        assert!(
            calls.lock().unwrap().is_empty(),
            "a decline makes no sbx call: {:?}",
            calls.lock().unwrap()
        );
    }

    #[tokio::test]
    async fn a_redirected_run_returns_the_users_message() {
        let (_guard, _home) = crate::test_home();
        super::harness::enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, _canned) = fake_runner_in(&sandboxes);

        let call = PendingCall {
            id: "rs-5".to_string(),
            thought_signature: None,
            kind: CallKind::RunSandbox {
                profile: "default".to_string(),
                command: "echo hi".to_string(),
                timeout_secs: None,
            },
        };
        let run = run_tool(
            &call,
            "sess-rs-5",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("rs-5", false, Some("use the default profile")),
        )
        .await;

        assert_eq!(
            run.outcome,
            ToolCallOutcome::UserMessage("use the default profile".to_string())
        );
        assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
    }

    #[tokio::test]
    async fn an_approved_run_returns_the_report() {
        use crate::daemon::executor::ghost_sandbox::test_support::{ok_run, push_ready, run};
        let (_guard, _home) = crate::test_home();
        super::harness::enable_sandbox_config();
        let reg = crate::shell::ShellRegistry::default();
        let store = SessionStore::new();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (calls, canned) = fake_runner_in(&sandboxes);
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create
        canned.lock().unwrap().push(run(Some(0), "hi\n", "")); // the exec
        // The drained queue answers the policy log and the rm.

        let call = PendingCall {
            id: "rs-6".to_string(),
            thought_signature: None,
            kind: CallKind::RunSandbox {
                profile: "default".to_string(),
                command: "echo hi".to_string(),
                timeout_secs: None,
            },
        };
        let run = run_tool(
            &call,
            "sess-rs-6",
            &store,
            &reg,
            &sandboxes,
            sandbox_reply("rs-6", true, None),
        )
        .await;

        let text = match &run.outcome {
            ToolCallOutcome::Result(t) => t.clone(),
            other => panic!("expected a result, got {other:?}"),
        };
        let name = {
            let recorded = calls.lock().unwrap();
            recorded
                .iter()
                .find(|argv| argv.first().map(String::as_str) == Some("create"))
                .and_then(|argv| {
                    argv.iter()
                        .position(|a| a.starts_with("de-run-"))
                        .map(|i| argv[i].clone())
                })
                .expect("the create names its de-run-* sandbox")
        };
        assert_eq!(
            text,
            format!(
                "Sandbox run (profile default): echo hi\n\
                 sandbox: {name}\n\
                 result: exit 0\n\
                 blocked hosts: none\n\
                 teardown: removed\n\
                 stdout:\n\
                 hi\n\
                 \n"
            ),
            "the rendered report is the result"
        );
    }

    /// Both sandbox asks name their gate; a `Deny` answer makes no sbx call
    /// and creates no shell.
    #[tokio::test]
    async fn open_and_run_ask_their_sandbox_gates() {
        let (_guard, _home) = crate::test_home();
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                sandbox_shells: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                sandbox_runs: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                sandbox_changes: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        super::harness::enable_sandbox_config();
        let store = SessionStore::default();
        let reg = crate::shell::registry();
        with_shells(reg, |shells| shells.clear());
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let open_call = PendingCall {
            id: "sb-og-1".to_string(),
            thought_signature: None,
            kind: CallKind::OpenShell {
                host: None,
                rows: None,
                cols: None,
                sandbox: Some("default".to_string()),
                agent: None,
            },
        };
        let (calls, _canned) = fake_runner_in(&sandboxes);
        let open = run_tool(
            &open_call,
            "sess-og-1",
            &store,
            reg,
            &sandboxes,
            sandbox_reply("sb-og-1", false, None),
        )
        .await;
        assert_eq!(
            open.outcome,
            ToolCallOutcome::Result("Error: open_shell was denied by the user.".to_string()),
            "the gate's denied text"
        );
        let frames = prompt_frames(&open.frames);
        let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
            panic!("expected one frame, got {:?}", open.frames);
        };
        assert_eq!(frame.id, "sb-og-1");
        assert_eq!(frame.gate, "sandbox_shells");
        assert_eq!(frame.where_label.as_deref(), Some("default"));
        assert!(calls.lock().unwrap().is_empty(), "a deny makes no sbx call");
        let shells_left = with_shells(reg, |shells| shells.len());
        assert_eq!(shells_left, 0, "no shell is created");
        let run_call = PendingCall {
            id: "rs-og-2".to_string(),
            thought_signature: None,
            kind: CallKind::RunSandbox {
                profile: "default".to_string(),
                command: "echo hi".to_string(),
                timeout_secs: None,
            },
        };
        let (calls, _canned) = fake_runner_in(&sandboxes);
        let run = run_tool(
            &run_call,
            "sess-og-2",
            &store,
            reg,
            &sandboxes,
            sandbox_reply("rs-og-2", false, None),
        )
        .await;
        assert_eq!(
            run.outcome,
            ToolCallOutcome::Result("Error: run_sandbox was denied by the user.".to_string()),
            "the gate's denied text"
        );
        let frames = prompt_frames(&run.frames);
        let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
            panic!("expected one frame, got {:?}", run.frames);
        };
        assert_eq!(frame.id, "rs-og-2");
        assert_eq!(frame.gate, "sandbox_runs");
        assert!(
            frame.lines.iter().any(|l| l.starts_with("command: ")),
            "the command rides as a line: {:?}",
            frame.lines
        );
        assert!(calls.lock().unwrap().is_empty(), "a deny makes no sbx call");
    }

    /// An unattended open or run is refused with no frame at all.
    #[tokio::test]
    async fn an_unattended_open_or_run_refuses() {
        let (_guard, _home) = crate::test_home();
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                sandbox_shells: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                sandbox_runs: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                sandbox_changes: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        super::harness::enable_sandbox_config();
        let store = SessionStore::default();
        let reg = crate::shell::registry();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let open_call = sandbox_shell_call("default", None, None);
        let open = run_tool_as(
            &open_call,
            "sess-un-1",
            false,
            &store,
            reg,
            &sandboxes,
            Vec::new(),
        )
        .await;
        let ToolCallOutcome::Result(text) = &open.outcome else {
            panic!("expected a refusal, got {:?}", open.outcome);
        };
        assert!(text.contains("/approvals"), "{text}");
        assert!(
            prompt_frames(&open.frames).is_empty(),
            "no human, no prompt: {:?}",
            open.frames
        );

        let run_call = PendingCall {
            id: "rs-un-2".to_string(),
            thought_signature: None,
            kind: CallKind::RunSandbox {
                profile: "default".to_string(),
                command: "echo hi".to_string(),
                timeout_secs: None,
            },
        };
        let run = run_tool_as(
            &run_call,
            "sess-un-2",
            false,
            &store,
            reg,
            &sandboxes,
            Vec::new(),
        )
        .await;
        let ToolCallOutcome::Result(text) = &run.outcome else {
            panic!("expected a refusal, got {:?}", run.outcome);
        };
        assert!(text.contains("/approvals"), "{text}");
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "no human, no prompt: {:?}",
            run.frames
        );
    }
}
