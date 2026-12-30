//! `execute_tool_call`'s two halves that are not policy or feedback: the
//! session snapshot it reads (`load_snapshot`) and the tool call itself
//! (`route`). A child module of `src/daemon/executor/mod.rs`.

use super::*;
use crate::daemon::run::RunCancelSignal;

impl<'a> SessionCtx<'a> {
    #[allow(clippy::too_many_arguments)] // the context carries one field per dispatch arm's dependency
    pub fn new(
        session_id: Option<&'a str>,
        sessions: &'a SessionStore,
        shells: &'a crate::shell::ShellRegistry,
        bus: &'a Arc<crate::bus::Bus>,
        sandboxes: &'a ghost_sandbox::SandboxState,
        mcp: &'a crate::mcp::McpSupervisor,
        runs: &'a crate::daemon::run::RunRegistry,
        human: bool,
    ) -> Self {
        Self {
            session_id,
            sessions,
            shells,
            bus,
            sandboxes,
            mcp,
            cancel: None,
            runs,
            human,
            daemon: None,
        }
    }

    pub fn with_daemon(mut self, daemon: &'a Arc<crate::daemon::state::DaemonState>) -> Self {
        self.daemon = Some(daemon);
        self
    }

    /// Attaches the run's cancel signal so cancellable arms (the MCP call)
    /// can observe it. The default context carries `None`.
    pub fn with_cancel(mut self, cancel: &'a RunCancelSignal) -> Self {
        self.cancel = Some(cancel);
        self
    }
}

/// The session state `execute_tool_call` reads, taken in one acquisition.
pub(super) fn load_snapshot(session_id: Option<&str>, sessions: &SessionStore) -> DispatchSnapshot {
    use crate::daemon::session::SessionMode;
    match session_id {
        Some(sid) => with_sessions(sessions, |store| match store.get(sid) {
            Some(e) => match &e.mode {
                SessionMode::Ghost(g) => DispatchSnapshot {
                    ghost_policy: Some(GhostPolicy::from_config(&g.config)),
                    tool_policy: g.config.tool_policy.clone(),
                    is_ghost_shell: true,
                    spawn_depth: g.config.spawn_depth,
                    effective_parent_job_id: Some(sid.to_string()),
                    saved_name: e.persistence.saved_name.clone(),
                    turn_count: e.history.turn_count,
                },
                SessionMode::Interactive(_) => DispatchSnapshot {
                    ghost_policy: None,
                    tool_policy: None,
                    is_ghost_shell: false,
                    spawn_depth: 0,
                    effective_parent_job_id: None,
                    saved_name: e.persistence.saved_name.clone(),
                    turn_count: e.history.turn_count,
                },
            },
            None => DispatchSnapshot::default(),
        }),
        None => DispatchSnapshot::default(),
    }
}

/// The tool call itself: the per-call memory namespaces and artifact
/// context, then one arm per tool family. `execute_tool_call` runs the
/// policy refusals and the `ToolStarted` / `ToolFinished` feedback around it.
pub(super) async fn route<C>(
    call: &PendingCall,
    client: &mut C,
    ctx: SessionCtx<'_>,
    schedule_store: &Arc<ScheduleStore>,
    snap: DispatchSnapshot,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let SessionCtx {
        session_id,
        sessions,
        bus,
        mcp,
        sandboxes,
        ..
    } = ctx;
    let is_ghost = snap.ghost_policy.is_some();
    let memory_namespaces_owned =
        build_memory_namespaces(session_id, sessions, snap.is_ghost_shell);
    let memory_namespaces: Vec<&str> = memory_namespaces_owned.iter().map(|s| s.as_str()).collect();
    let artifact_ctx = knowledge::ArtifactCtx {
        session_id,
        sessions,
        saved_name: snap.saved_name.as_deref(),
        turn_count: snap.turn_count,
        is_ghost,
        namespaces: &memory_namespaces,
    };
    match &call.kind {
        CallKind::InvalidArgs { .. } | CallKind::LoadTools { .. } | CallKind::SpawnGhost { .. } => {
            dispatch_meta::dispatch(
                call,
                client,
                session_id,
                sessions,
                bus,
                &snap.ghost_policy,
                &snap.tool_policy,
                snap.spawn_depth,
                &snap.effective_parent_job_id,
                &mcp.catalog(),
                ctx.human,
            )
            .await
        }
        CallKind::ActivateSkill { name, arguments } => {
            dispatch_skills::dispatch(
                name,
                arguments.as_deref(),
                &call.id,
                client,
                session_id,
                is_ghost,
                sandboxes,
                sessions,
            )
            .await
        }
        CallKind::TrialSandbox {
            target,
            kit_yaml,
            profile_toml,
        } => {
            let paths = dispatch_fit::FitPaths::from_config();
            let run = sandboxes.sbx_runner();
            let cfg = crate::config::current().sandbox.clone();
            let ghost = sandboxes.trial_ghost_runner();
            dispatch_fit::trial_sandbox(
                dispatch_fit::TrialCall {
                    call_id: &call.id,
                    target,
                    kit_yaml,
                    profile_toml,
                },
                dispatch_fit::TrialEnv {
                    is_ghost,
                    session_id,
                    sessions,
                    schedule_store,
                    run: &run,
                    cfg: &cfg,
                    paths: &paths,
                    sandboxes,
                    ghost: ghost.as_ref(),
                    human: ctx.human,
                },
                client,
            )
            .await
        }
        CallKind::ApplySandboxFit { target } => {
            let paths = dispatch_fit::FitPaths::from_config();
            dispatch_fit_apply::apply_sandbox_fit(
                dispatch_fit_apply::ApplyCall {
                    call_id: &call.id,
                    target,
                },
                dispatch_fit_apply::ApplyEnv {
                    is_ghost,
                    session_id,
                    sessions,
                    schedule_store,
                    paths: &paths,
                    human: ctx.human,
                },
                client,
            )
            .await
        }
        CallKind::Skill(c @ crate::ai::types::SkillCall::List {}) => {
            dispatch_skills::dispatch_skill_call(
                c, &call.id, client, is_ghost, session_id, sessions,
            )
            .await
        }
        CallKind::Skill(c) => {
            dispatch_skills_write::dispatch_skill_call_write(
                c, &call.id, client, is_ghost, session_id, sessions, ctx.human,
            )
            .await
        }
        CallKind::Factory(c) => dispatch_factory::run(c, &call.id, client, ctx, is_ghost).await,
        CallKind::Foreground { .. } => {
            dispatch_foreground::dispatch(call, client, ctx, &snap.ghost_policy, is_ghost).await
        }
        CallKind::Background { .. } => {
            dispatch_background::dispatch(call, client, ctx, &snap.ghost_policy, is_ghost).await
        }
        CallKind::Config(c) => {
            dispatch_config::dispatch(
                c, &call.id, client, is_ghost, session_id, ctx.runs, sessions, ctx.human,
            )
            .await
        }
        CallKind::Schedule(c) => {
            dispatch_schedule::dispatch(
                c,
                call,
                client,
                session_id,
                is_ghost,
                schedule_store,
                sessions,
                ctx.human,
            )
            .await
        }
        CallKind::Artifact(c) => {
            dispatch_artifacts::dispatch(
                c,
                &call.id,
                client,
                is_ghost,
                schedule_store,
                &artifact_ctx,
                sessions,
                ctx.human,
            )
            .await
        }
        CallKind::File(c) => {
            dispatch_files::dispatch(
                c,
                call,
                client,
                session_id,
                sessions,
                ctx.human,
                ctx.shells,
                &snap.ghost_policy,
                is_ghost,
            )
            .await
        }
        CallKind::Memory(c) => {
            dispatch_memory::dispatch(c, client, session_id, &artifact_ctx, &memory_namespaces)
                .await
        }
        CallKind::GetShellContext { .. } => {
            dispatch_context::dispatch(call, session_id, ctx.shells, is_ghost)
        }
        CallKind::Shell(c) => dispatch_shells::dispatch(c, client, session_id, ctx, is_ghost).await,
        CallKind::OpenShell { .. } | CallKind::RunSandbox { .. } => {
            dispatch_open_shell::dispatch(call, client, ctx, &snap.ghost_policy, is_ghost).await
        }
        CallKind::InspectSandbox { .. } => dispatch_sandboxes::dispatch(call, ctx, is_ghost).await,
        CallKind::ListSandboxes { .. } => {
            dispatch_sandboxes::dispatch_list(call, ctx, is_ghost).await
        }
        CallKind::StopSandbox { .. } => {
            dispatch_sandboxes::dispatch_manage_stop(call, client, ctx, is_ghost).await
        }
        CallKind::RemoveSandbox { .. } => {
            dispatch_sandboxes::dispatch_manage_remove(call, client, ctx, is_ghost).await
        }
        CallKind::PublishPort { .. } | CallKind::UnpublishPort { .. } => {
            dispatch_sandboxes::dispatch_port(call, client, ctx, is_ghost).await
        }
        CallKind::SaveTemplate { .. } => {
            dispatch_sandboxes::dispatch_save_template(call, client, ctx, is_ghost).await
        }
        CallKind::SendInput { .. } => {
            dispatch_send_input::dispatch(
                call,
                client,
                ctx,
                &snap.ghost_policy,
                &snap.tool_policy,
                is_ghost,
            )
            .await
        }
        CallKind::RunLog(c) => dispatch_runs::dispatch(c),
        CallKind::Mcp { name, arguments } => {
            dispatch_mcp::dispatch(
                call,
                name,
                arguments,
                client,
                ctx,
                is_ghost,
                &snap.tool_policy,
            )
            .await
        }
    }
}

/// Whether a ghost shell may use `send_input`.
pub(crate) fn ghost_may_send_input(
    is_ghost: bool,
    policy: Option<&crate::agents::policy::ToolPolicy>,
) -> bool {
    !is_ghost || policy.is_some_and(|p| p.explicitly_allows("send_input"))
}

/// Whether a ghost may type into a shell held by `fg`.
pub(crate) fn ghost_may_type_into(fg: &crate::shell::Foreground, allow_tui_input: bool) -> bool {
    match fg {
        crate::shell::Foreground::Prompt => true,
        crate::shell::Foreground::Program { .. } => allow_tui_input,
        crate::shell::Foreground::Paused { .. }
        | crate::shell::Foreground::Exited
        | crate::shell::Foreground::Unknown => false,
    }
}

/// The tool result when the ghost gate refuses `send_input`.
pub(crate) fn ghost_input_refusal(shell: &str, fg: &crate::shell::Foreground) -> String {
    let lift = match fg {
        crate::shell::Foreground::Program { .. } => {
            " A runbook that sets `allow_tui_input: true` may type into a \
             running program."
        }
        _ => "",
    };
    format!(
        "Error: shell {shell} is {fg}, not a shell at its prompt. A ghost may \
         type only into a shell at its prompt; typing here would reach whatever \
         holds the shell now, and nothing was sent. Use list_shells to find a \
         shell at its prompt, or open one with open_shell.{lift}"
    )
}

/// True when this session may run a **foreground** command.
pub(crate) fn ghost_may_run_foreground(is_ghost: bool, sandbox_enabled: bool) -> bool {
    !is_ghost || !sandbox_enabled
}

/// Connect first for a named host; `None`, `"local"` and a malformed name
/// pass through untouched.
pub(super) async fn connect_named_host<C>(
    host: Option<&str>,
    batch: bool,
    id: &str,
    client: &mut C,
) -> Result<(), String>
where
    C: super::client::ToolClient,
{
    let Ok(crate::host::HostId::Named(name)) = host
        .map(crate::host::HostId::parse)
        .unwrap_or(Ok(crate::host::HostId::Local))
    else {
        return Ok(());
    };
    shell_exec::ensure_connected(&name, batch, id, client).await
}

/// Does the `edit_file` arm run its connect step?
pub(super) fn edit_file_connects_first(is_ghost: bool, host: Option<&str>) -> bool {
    !is_ghost
        && matches!(
            host.map(crate::host::HostId::parse),
            Some(Ok(crate::host::HostId::Named(_)))
        )
}
