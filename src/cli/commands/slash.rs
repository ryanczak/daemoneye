//! Slash-command handling for the interactive chat loop.
//!
//! Each command here maps to a single daemon request/response round-trip (via
//! [`request_once`]) or to a purely client-side state change, and renders its
//! result into scrollback through the ratatui renderer. The chat loop redraws
//! the live region after `handle_slash` returns.
//!
//! Commands handled directly in `chat.rs` (and therefore *not* here): `/exit`,
//! `/quit`, `/help`, `/clear`, `/new` — they only touch chat-loop state.

use crate::cli::render_ratatui::RatatuiRendererStdout;
use crate::config::{Config, ModelEntry, prompts_dir};
use crate::ipc::{Request, Response};

#[path = "slash_skills.rs"]
mod skills_cmd;
use skills_cmd::cmd_skills;
pub(super) use skills_cmd::skill_line;

use super::ipc_client::request_once;

/// Outcome of attempting to handle a slash command.
pub(super) enum SlashOutcome {
    /// The command was recognized and handled; redraw and continue.
    Handled,
    /// The input was not a recognized slash command.
    NotACommand,
}

/// Mutable chat-loop state a slash command may read or update.
pub(super) struct SlashCtx<'a> {
    pub(super) renderer: &'a mut RatatuiRendererStdout,
    pub(super) session_id: &'a str,
    pub(super) model: &'a mut String,
    pub(super) context_window: &'a mut u32,
    pub(super) current_prompt: &'a mut Option<String>,
    pub(super) transcript: &'a mut crate::cli::transcript::Transcript,
    /// The status-bar model the session commands keep informed (M37 02a): a
    /// save or load names the session, a save clears its dirty mark.
    pub(super) sb: &'a mut crate::cli::status_bar::StatusModel,
}

/// Whether `cmd` looks like a command token (`/word`) rather than a path or
/// prose fragment that merely starts with a slash (e.g. `/etc/passwd`).
pub(super) fn is_command_shaped(cmd: &str) -> bool {
    cmd.len() > 1
        && cmd.starts_with('/')
        && cmd[1..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Dispatch a slash command. Returns [`SlashOutcome::NotACommand`] when the
/// first token is not one of the recognized commands so the caller can decide
/// whether to reject it (command-shaped) or send it to the LLM (prose).
pub(super) async fn handle_slash(ctx: SlashCtx<'_>, query: &str) -> SlashOutcome {
    use crate::slash_commands::Command;
    let Some((row, rest)) = crate::slash_commands::lookup(query) else {
        return SlashOutcome::NotACommand;
    };
    match row.id {
        Command::Refresh => cmd_refresh(ctx.renderer).await,
        Command::Model => cmd_model(ctx, rest).await,
        Command::Shells => cmd_shells(ctx).await,
        Command::Hosts => cmd_hosts(ctx).await,
        Command::Logs => cmd_logs(ctx, rest).await,
        Command::Approvals => cmd_approvals(ctx, rest).await,
        Command::Prompt => cmd_prompt(ctx, rest),
        Command::Limits => cmd_limits(ctx.renderer, ctx.session_id).await,
        Command::Session => cmd_session(ctx, rest).await,
        Command::Runs => cmd_runs(ctx.renderer),
        Command::Run => cmd_run(ctx.renderer, rest),
        Command::Stop => cmd_stop(ctx.renderer, rest),
        Command::Skills => cmd_skills(ctx.renderer),
        _ => return SlashOutcome::NotACommand,
    }
    SlashOutcome::Handled
}

/// Commit a single dim note line to scrollback.
pub(super) fn note(r: &mut RatatuiRendererStdout, msg: &str) {
    let _ = r.commit(&format!("  {msg}\n"));
}

/// The scrollback line for a non-success daemon reply. `Error` carries a
/// human message; any other variant is a protocol mismatch we name but do
/// not debug-dump.
fn error_line(resp: &Response) -> String {
    match resp {
        Response::Error(e) => format!("✗ {e}"),
        other => format!("✗ unexpected reply from daemon ({})", other.kind()),
    }
}

pub(super) fn render_error(r: &mut RatatuiRendererStdout, resp: Response) {
    note(r, &error_line(&resp));
}

// ── /refresh ─────────────────────────────────────────────────────────────────

async fn cmd_refresh(r: &mut RatatuiRendererStdout) {
    match request_once(Request::Refresh).await {
        Ok(Response::Ok) => note(r, "✓ system context refreshed"),
        Ok(other) => render_error(r, other),
        Err(e) => note(r, &format!("✗ {e}")),
    }
}

// ── /model ───────────────────────────────────────────────────────────────────

async fn cmd_model(ctx: SlashCtx<'_>, rest: &str) {
    if rest.is_empty() {
        // List configured models, marking the active one.
        match request_once(Request::ListModels {
            session_id: ctx.session_id.to_string(),
        })
        .await
        {
            Ok(Response::ModelList { models, active }) => {
                let mut body = Vec::new();
                for (key, model_id) in &models {
                    let marker = if key == &active { "●" } else { " " };
                    body.push(format!("{marker} {key:<12} {model_id}"));
                }
                body.push(String::new());
                body.push("switch with: /model <name>".to_string());
                let _ = ctx.renderer.commit_panel("models", &body, false);
            }
            Ok(other) => render_error(ctx.renderer, other),
            Err(e) => note(ctx.renderer, &format!("✗ {e}")),
        }
        return;
    }

    // Switch the session's active model on the daemon.
    match request_once(Request::SetModel {
        session_id: ctx.session_id.to_string(),
        model: rest.to_string(),
    })
    .await
    {
        Ok(Response::ModelChanged { model }) => {
            let cfg = Config::load().unwrap_or_default();
            let entry = cfg.resolve_model(Some(&model));
            apply_model_switch(entry, ctx.model, ctx.context_window, ctx.sb);
            note(ctx.renderer, &format!("✓ model switched to {model}"));
        }
        Ok(other) => render_error(ctx.renderer, other),
        Err(e) => note(ctx.renderer, &format!("✗ {e}")),
    }
}

/// Write a successful `/model` switch everywhere the model is read: the chat
/// loop's locals and the status bar's own copy (issue #15). Without the `sb`
/// writes the bar kept the startup model's name, glyph and context-usage
/// percentage until the chat restarted.
fn apply_model_switch(
    entry: &ModelEntry,
    model: &mut String,
    context_window: &mut u32,
    sb: &mut crate::cli::status_bar::StatusModel,
) {
    *model = entry.model.clone();
    *context_window = entry.context_window();
    sb.model = entry.model.clone();
    sb.context_window = entry.context_window();
}

// ── /shells ──────────────────────────────────────────────────────────────────

/// The longest last command a `/shells` row shows before eliding it.
const SHELL_COMMAND_WIDTH: usize = 40;

/// Render the `/shells` panel body: one row per shell, in the order the
/// daemon sent them (shell index order). `session_id` marks this chat's own
/// shells. Pure so it can be tested without a daemon.
pub(super) fn render_shell_list(
    shells: &[crate::ipc::ShellInfo],
    session_id: &str,
    now_unix: u64,
) -> Vec<String> {
    if shells.is_empty() {
        return vec!["no shells yet — the agent opens them when it runs a command".to_string()];
    }
    let mine = format!("chat:{session_id}");
    shells
        .iter()
        .map(|s| {
            let owner = if s.owner == mine {
                "this session".to_string()
            } else {
                s.owner.clone()
            };
            let mut state = match s.exited_unix {
                Some(t) if now_unix >= t => format!(
                    "exited {} ago",
                    crate::shell::status::format_age(now_unix - t)
                ),
                Some(_) => "exited".to_string(),
                None => "live".to_string(),
            };
            if s.dedicated {
                state.push_str(", dedicated");
            }
            let age = if s.started_unix > 0 && now_unix >= s.started_unix {
                crate::shell::status::format_age(now_unix - s.started_unix)
            } else {
                "?".to_string()
            };
            let last = match &s.last_command {
                Some(c) => elide(c, SHELL_COMMAND_WIDTH),
                None => "—".to_string(),
            };
            format!(
                "{}  host:{}{}  owner:{}  {}  age:{}  last:{}",
                s.id,
                s.host,
                match (&s.sandbox, &s.profile) {
                    (Some(_), Some(p)) => format!("  sandbox:{p}"),
                    (Some(sb), None) => format!("  sandbox:{sb}"),
                    (None, _) => String::new(),
                },
                owner,
                state,
                age,
                last
            )
        })
        .collect()
}

/// The first line of `s`, cut to at most `max` characters; `…` marks a cut
/// or a dropped second line.
fn elide(s: &str, max: usize) -> String {
    let line = s.lines().next().unwrap_or("");
    let cut = line.chars().count() > max || s.lines().nth(1).is_some();
    if !cut {
        return line.to_string();
    }
    let kept: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{kept}…")
}

async fn cmd_shells(ctx: SlashCtx<'_>) {
    match request_once(Request::ShellList).await {
        Ok(Response::ShellList { shells }) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let body = render_shell_list(&shells, ctx.session_id, now);
            let _ = ctx.renderer.commit_panel("shells", &body, false);
        }
        Ok(other) => render_error(ctx.renderer, other),
        Err(e) => note(ctx.renderer, &format!("✗ {e}")),
    }
}

// ── /logs ────────────────────────────────────────────────────────────────────

/// What `/logs` asks the daemon for.
#[derive(Debug, PartialEq, Eq)]
struct LogsQuery {
    host: Option<String>,
    owner: Option<String>,
    since: Option<u64>,
}

/// The seconds in a `/logs --since` age: `90s`, `30m`, `2h`, `7d`.
fn parse_age(s: &str) -> Option<u64> {
    let mult = match s.chars().last()? {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => 86_400,
        _ => return None,
    };
    // The unit is one ASCII byte, so cutting it off stays on a char boundary.
    let n: u64 = s[..s.len() - 1].parse().ok()?;
    n.checked_mul(mult)
}

/// Parse `/logs`' arguments: at most one bare word (the host), `--owner
/// <kind>` and `--since <age>`, in any order. `now_unix` turns the age into
/// the unix time the daemon filters on.
fn parse_logs_args(rest: &str, now_unix: u64) -> Result<LogsQuery, String> {
    let mut q = LogsQuery {
        host: None,
        owner: None,
        since: None,
    };
    let mut words = rest.split_whitespace();
    while let Some(word) = words.next() {
        match word {
            "--owner" => {
                let kind = words.next().ok_or("--owner needs chat, ghost or adopted")?;
                match kind {
                    "chat" | "ghost" | "adopted" => q.owner = Some(kind.to_string()),
                    "sched" => {
                        return Err(
                            "scheduled jobs' shells are owned by their ghost: use --owner ghost"
                                .to_string(),
                        );
                    }
                    other => {
                        return Err(format!(
                            "unknown owner {other:?}: use chat, ghost or adopted"
                        ));
                    }
                }
            }
            "--since" => {
                let age = words.next().ok_or("--since needs an age, like 2h")?;
                let secs = parse_age(age).ok_or_else(|| {
                    format!("bad age {age:?}: use a number and s, m, h or d, like 2h")
                })?;
                q.since = Some(now_unix.saturating_sub(secs));
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            host if q.host.is_none() => q.host = Some(host.to_string()),
            extra => return Err(format!("one host at most: {extra:?} is a second")),
        }
    }
    Ok(q)
}

/// Render the `/logs` panel body: one row per recording, newest first, and a
/// last line when the daemon matched more than it sent. Pure so it can be
/// tested without a daemon.
fn render_log_list(logs: &[crate::ipc::ShellLogInfo], total: usize, now_unix: u64) -> Vec<String> {
    if logs.is_empty() {
        return vec!["no shell recordings match".to_string()];
    }
    let mut body: Vec<String> = logs
        .iter()
        .map(|l| {
            let age = if now_unix >= l.started_unix {
                crate::shell::status::format_age(now_unix - l.started_unix)
            } else {
                "?".to_string()
            };
            let commands = match l.commands {
                Some(1) => "1 command".to_string(),
                Some(n) => format!("{n} commands"),
                None => "commands: unknown".to_string(),
            };
            let first = match &l.first_command {
                Some(c) => format!("  first:{}", elide(c, SHELL_COMMAND_WIDTH)),
                None => String::new(),
            };
            format!(
                "{}  host:{}  owner:{}  age:{}  {}{}",
                l.id,
                l.host.as_deref().unwrap_or("?"),
                l.owner.as_deref().unwrap_or("?"),
                age,
                commands,
                first
            )
        })
        .collect();
    if total > logs.len() {
        body.push(format!(
            "… {} more — narrow with a host, --owner or --since",
            total - logs.len()
        ));
    }
    body
}

async fn cmd_logs(ctx: SlashCtx<'_>, rest: &str) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let q = match parse_logs_args(rest, now) {
        Ok(q) => q,
        Err(e) => {
            note(
                ctx.renderer,
                &format!(
                    "✗ {e}  ({})",
                    crate::slash_commands::usage(crate::slash_commands::row(
                        crate::slash_commands::Command::Logs
                    ))
                ),
            );
            return;
        }
    };
    let request = Request::ShellLogList {
        since: q.since,
        host: q.host,
        owner: q.owner,
        limit: None,
    };
    match request_once(request).await {
        Ok(Response::ShellLogList { logs, total }) => {
            let body = render_log_list(&logs, total, now);
            let _ = ctx.renderer.commit_panel("logs", &body, false);
        }
        Ok(other) => render_error(ctx.renderer, other),
        Err(e) => note(ctx.renderer, &format!("✗ {e}")),
    }
}

// ── /hosts ───────────────────────────────────────────────────────────────────

/// One configured `[hosts.<name>]` entry as `/hosts` shows it.
struct HostView {
    name: String,
    ssh: String,
    /// Whether an ssh ControlMaster is running for it (`ssh -O check`).
    master: bool,
}

/// Render the `/hosts` panel body: the implicit `local` host first, then each
/// configured host in `hosts` order, with its live-shell count. `shells` is
/// `None` when the daemon could not be asked, and the counts read `?`. Pure
/// so it can be tested without a daemon or ssh.
fn render_host_list(hosts: &[HostView], shells: Option<&[crate::ipc::ShellInfo]>) -> Vec<String> {
    let live_on = |name: &str| match shells {
        Some(list) => list
            .iter()
            .filter(|s| s.host == name && s.exited_unix.is_none())
            .count()
            .to_string(),
        None => "?".to_string(),
    };
    let mut body = vec![format!(
        "local  (this machine)  shells:{}",
        live_on("local")
    )];
    for h in hosts {
        let master = if h.master { "up" } else { "down" };
        body.push(format!(
            "{}  ssh:{}  master:{}  shells:{}",
            h.name,
            h.ssh,
            master,
            live_on(&h.name)
        ));
    }
    if hosts.is_empty() {
        body.push(
            "no remote hosts configured — ask DaemonEye to add one, or run `daemoneye config set hosts.<name>.ssh user@host`"
                .to_string(),
        );
    }
    body
}

async fn cmd_hosts(ctx: SlashCtx<'_>) {
    let cfg = crate::config::Config::load().unwrap_or_default();
    let control = crate::config::ssh_dir();
    let mut names: Vec<&String> = cfg.hosts.keys().collect();
    names.sort();
    let hosts: Vec<HostView> = names
        .into_iter()
        .map(|name| {
            let entry = &cfg.hosts[name];
            HostView {
                name: name.clone(),
                ssh: entry.ssh.clone(),
                master: crate::shell::master_running(entry, &control),
            }
        })
        .collect();
    let shells = match request_once(Request::ShellList).await {
        Ok(Response::ShellList { shells }) => Some(shells),
        Ok(other) => {
            render_error(ctx.renderer, other);
            None
        }
        Err(e) => {
            note(ctx.renderer, &format!("✗ {e}"));
            None
        }
    };
    let body = render_host_list(&hosts, shells.as_deref());
    let _ = ctx.renderer.commit_panel("hosts", &body, false);
}

// ── /approvals ───────────────────────────────────────────────────────────────

fn cmd_approvals(ctx: SlashCtx<'_>, rest: &str) -> impl Future<Output = ()> {
    let reply = request_once(Request::Approvals {
        session_id: ctx.session_id.to_string(),
        args: rest.trim().to_string(),
    });
    async move {
        show_approvals(ctx.renderer, approvals_shown(reply.await));
    }
}

/// What a `Request::Approvals` reply shows: the daemon's lines as the
/// `approvals` panel, or one note line for a refusal, a foreign reply or a
/// failed request. `/approvals` and `chat --yolo` both read it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ApprovalsShown {
    Panel(Vec<String>),
    Note(String),
}

pub(super) fn approvals_shown(reply: anyhow::Result<Response>) -> ApprovalsShown {
    match reply {
        Ok(Response::Approvals { lines, .. }) => ApprovalsShown::Panel(lines),
        Ok(other) => ApprovalsShown::Note(error_line(&other)),
        Err(e) => ApprovalsShown::Note(format!("✗ {e}")),
    }
}

pub(super) fn show_approvals(r: &mut RatatuiRendererStdout, shown: ApprovalsShown) {
    match shown {
        ApprovalsShown::Panel(lines) => {
            let _ = r.commit_panel("approvals", &lines, false);
        }
        ApprovalsShown::Note(line) => note(r, &line),
    }
}

// ── /prompt ──────────────────────────────────────────────────────────────────

fn cmd_prompt(ctx: SlashCtx<'_>, rest: &str) {
    if rest.is_empty() {
        let mut body = Vec::new();
        let active = ctx.current_prompt.as_deref().unwrap_or("(daemon default)");
        body.push(format!("active: {active}"));
        body.push(String::new());
        match std::fs::read_dir(prompts_dir()) {
            Ok(entries) => {
                let mut names: Vec<String> = entries
                    .filter_map(|e| e.ok())
                    .filter_map(|e| {
                        let p = e.path();
                        if p.extension().and_then(|s| s.to_str()) == Some("toml") {
                            p.file_stem().and_then(|s| s.to_str()).map(String::from)
                        } else {
                            None
                        }
                    })
                    .collect();
                names.sort();
                if names.is_empty() {
                    body.push("no prompt files found".to_string());
                } else {
                    for n in names {
                        let marker = if ctx.current_prompt.as_deref() == Some(n.as_str()) {
                            "●"
                        } else {
                            " "
                        };
                        body.push(format!("{marker} {n}"));
                    }
                }
            }
            Err(e) => body.push(format!("(cannot read prompts dir: {e})")),
        }
        body.push(String::new());
        body.push("switch with: /prompt <name>  ·  reset: /prompt default".to_string());
        let _ = ctx.renderer.commit_panel("prompts", &body, false);
        return;
    }

    if rest == "default" || rest == "none" {
        *ctx.current_prompt = None;
        note(ctx.renderer, "✓ using the daemon default prompt");
        return;
    }

    let path = prompts_dir().join(format!("{rest}.toml"));
    if !path.exists() {
        note(
            ctx.renderer,
            &format!(
                "✗ no prompt '{rest}' in {} (run /prompt to list)",
                prompts_dir().display()
            ),
        );
        return;
    }
    *ctx.current_prompt = Some(rest.to_string());
    note(ctx.renderer, &format!("✓ system prompt set to '{rest}'"));
}

// ── /limits ──────────────────────────────────────────────────────────────────

async fn cmd_limits(r: &mut RatatuiRendererStdout, session_id: &str) {
    match request_once(Request::QueryLimits {
        session_id: session_id.to_string(),
    })
    .await
    {
        Ok(Response::LimitsInfo {
            limits,
            turn_count,
            tool_calls_this_session,
            history_len,
        }) => {
            let cap = |n: usize| {
                if n == 0 {
                    "∞".to_string()
                } else {
                    n.to_string()
                }
            };
            let cap_u = |n: u32| {
                if n == 0 {
                    "∞".to_string()
                } else {
                    n.to_string()
                }
            };
            let mut body = vec![
                format!(
                    "turns this session     : {turn_count} / {}",
                    cap(limits.max_turns)
                ),
                format!(
                    "tool calls this session: {tool_calls_this_session} / {}",
                    cap(limits.max_tool_calls_per_session)
                ),
                format!("history messages       : {history_len}"),
                String::new(),
                format!("per-tool batch cap     : {}", cap_u(limits.per_tool_batch)),
                format!(
                    "tool calls per turn    : {}",
                    cap_u(limits.total_tool_calls_per_turn)
                ),
                format!("tool result chars      : {}", cap(limits.tool_result_chars)),
            ];
            if !limits.per_tool_overrides.is_empty() {
                body.push(String::new());
                body.push("per-tool overrides:".to_string());
                for (tool, n) in &limits.per_tool_overrides {
                    body.push(format!("  {tool:<22} {}", cap_u(*n)));
                }
            }
            let _ = r.commit_panel("limits", &body, false);
        }
        Ok(other) => render_error(r, other),
        Err(e) => note(r, &format!("✗ {e}")),
    }
}

#[path = "slash_session.rs"]
mod session;
use session::{cmd_run, cmd_runs, cmd_session, cmd_stop};

#[path = "slash_sandbox.rs"]
pub(crate) mod sandbox;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_switch_updates_the_status_bar() {
        let mut sb = crate::cli::status_bar::StatusModel {
            model: "claude-sonnet".to_string(),
            context_window: 200_000,
            ..Default::default()
        };
        let mut model = "claude-sonnet".to_string();
        let mut context_window = 200_000u32;
        let entry = ModelEntry {
            model: "deepseek-v4".to_string(),
            context_window_tokens: Some(64_000),
            ..ModelEntry::default()
        };
        apply_model_switch(&entry, &mut model, &mut context_window, &mut sb);
        assert_eq!(
            sb.model, "deepseek-v4",
            "the status bar names the new model"
        );
        assert_eq!(
            sb.context_window, 64_000,
            "the status bar shows the new context window"
        );
        assert_eq!(model, "deepseek-v4", "the chat local names the new model");
        assert_eq!(
            context_window, 64_000,
            "the chat local holds the new context window"
        );
    }

    fn shell(id: &str, host: &str, owner: &str, started_unix: u64) -> crate::ipc::ShellInfo {
        crate::ipc::ShellInfo {
            id: id.to_string(),
            host: host.to_string(),
            owner: owner.to_string(),
            started_unix,
            dedicated: false,
            exited_unix: None,
            last_command: None,
            foreground: None,
            last_line: None,
            programs: Vec::new(),
            sandbox: None,
            profile: None,
        }
    }

    const NOW: u64 = 1_790_000_000;

    fn host(name: &str, ssh: &str, master: bool) -> HostView {
        HostView {
            name: name.to_string(),
            ssh: ssh.to_string(),
            master,
        }
    }

    #[test]
    fn render_host_list_lists_local_first_then_configured_hosts() {
        let mut gone = shell("s3", "pinky", "chat:x", NOW);
        gone.exited_unix = Some(NOW);
        let shells = vec![
            shell("s0", "local", "chat:x", NOW),
            shell("s1", "local", "chat:x", NOW),
            shell("s2", "pinky", "chat:x", NOW),
            gone,
        ];
        let hosts = [host("pinky", "pinky", true), host("db", "admin@db", false)];
        let rows = render_host_list(&hosts, Some(&shells));
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows[0].starts_with("local"), "{}", rows[0]);
        assert!(rows[0].contains("shells:2"), "{}", rows[0]);
        for want in ["pinky", "ssh:pinky", "master:up", "shells:1"] {
            assert!(rows[1].contains(want), "row 1 has {want:?}: {}", rows[1]);
        }
        for want in ["db", "ssh:admin@db", "master:down", "shells:0"] {
            assert!(rows[2].contains(want), "row 2 has {want:?}: {}", rows[2]);
        }
    }

    #[test]
    fn render_host_list_without_the_daemon_shows_unknown_counts() {
        let rows = render_host_list(&[host("pinky", "pinky", false)], None);
        assert!(rows[0].contains("shells:?"), "{}", rows[0]);
        assert!(rows[1].contains("shells:?"), "{}", rows[1]);
    }

    #[test]
    fn render_host_list_explains_when_no_hosts_are_configured() {
        let rows = render_host_list(&[], Some(&[]));
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows[0].contains("shells:0"), "{}", rows[0]);
        assert!(rows[1].contains("hosts.<name>.ssh"), "{}", rows[1]);
        assert!(!rows[1].contains("config.toml"), "{}", rows[1]);
    }

    #[test]
    fn render_shell_list_names_a_shells_sandbox() {
        let mut profiled = shell("s1", "local", "user", NOW - 60);
        profiled.sandbox = Some("de-shell-0123456789ab".to_string());
        profiled.profile = Some("dev".to_string());
        let mut bare = shell("s2", "local", "user", NOW - 60);
        bare.sandbox = Some("de-shell-ba5eba5eba5e".to_string());
        let host = shell("s3", "local", "user", NOW - 60);
        assert_eq!(
            render_shell_list(&[profiled, bare, host], "mine", NOW),
            vec![
                "s1  host:local  sandbox:dev  owner:user  live  age:1m  last:—".to_string(),
                "s2  host:local  sandbox:de-shell-ba5eba5eba5e  owner:user  live  age:1m  last:—"
                    .to_string(),
                "s3  host:local  owner:user  live  age:1m  last:—".to_string(),
            ]
        );
    }

    #[test]
    fn render_shell_list_shows_each_shells_fields() {
        let mut live = shell("s0", "local", "chat:other", NOW - 300);
        live.last_command = Some("cargo build".to_string());
        let mut gone = shell("s2", "pinky", "ghost:job7", NOW - 7200);
        gone.exited_unix = Some(NOW - 120);
        let rows = render_shell_list(&[live, gone], "mine", NOW);
        assert_eq!(rows.len(), 2, "one row per shell: {rows:?}");
        for want in [
            "s0",
            "host:local",
            "owner:chat:other",
            "live",
            "age:5m",
            "last:cargo build",
        ] {
            assert!(rows[0].contains(want), "row 0 has {want:?}: {}", rows[0]);
        }
        for want in [
            "s2",
            "host:pinky",
            "owner:ghost:job7",
            "exited 2m ago",
            "age:2h0m",
            "last:—",
        ] {
            assert!(rows[1].contains(want), "row 1 has {want:?}: {}", rows[1]);
        }
        assert!(
            !rows[0].contains("exited"),
            "a live shell is not exited: {}",
            rows[0]
        );
    }

    #[test]
    fn render_shell_list_marks_this_sessions_shells() {
        let rows = render_shell_list(
            &[shell("s1", "local", "chat:sess-1", NOW - 5)],
            "sess-1",
            NOW,
        );
        assert!(rows[0].contains("owner:this session"), "{}", rows[0]);
        assert!(
            !rows[0].contains("chat:sess-1"),
            "the raw key is replaced: {}",
            rows[0]
        );
        let others = render_shell_list(
            &[shell("s1", "local", "chat:sess-1", NOW - 5)],
            "sess-2",
            NOW,
        );
        assert!(others[0].contains("owner:chat:sess-1"), "{}", others[0]);
    }

    #[test]
    fn render_shell_list_says_when_there_are_none() {
        let rows = render_shell_list(&[], "mine", NOW);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].contains("no shells"), "{}", rows[0]);
    }

    #[test]
    fn parse_logs_args_reads_host_owner_and_since() {
        let q = parse_logs_args("pinky --owner ghost --since 2h", 10_000).unwrap();
        assert_eq!(
            q,
            LogsQuery {
                host: Some("pinky".into()),
                owner: Some("ghost".into()),
                since: Some(10_000 - 7200),
            }
        );
        assert_eq!(
            parse_logs_args("", NOW).unwrap(),
            LogsQuery {
                host: None,
                owner: None,
                since: None,
            }
        );
        assert_eq!(parse_age("90s"), Some(90));
        assert_eq!(parse_age("30m"), Some(1800));
        assert_eq!(parse_age("7d"), Some(604_800));
    }

    #[test]
    fn parse_logs_args_rejects_what_it_cannot_honour() {
        for bad in [
            "--owner sched",
            "--owner robot",
            "--owner",
            "--since",
            "--since 2",
            "--since h",
            "--since 2ĥ",
            "--host pinky",
            "pinky local",
        ] {
            assert!(
                parse_logs_args(bad, NOW).is_err(),
                "{bad:?} must be refused"
            );
        }
        let sched = parse_logs_args("--owner sched", NOW).unwrap_err();
        assert!(sched.contains("--owner ghost"), "{sched}");
    }

    fn log(id: &str, started_unix: u64) -> crate::ipc::ShellLogInfo {
        crate::ipc::ShellLogInfo {
            id: id.to_string(),
            started_unix,
            owner: Some("ghost:job-1".to_string()),
            host: Some("pinky".to_string()),
            commands: Some(2),
            first_command: Some("uptime".to_string()),
        }
    }

    #[test]
    fn render_log_list_shows_each_recordings_fields() {
        let mut unindexed = log("s3-300", NOW - 60);
        unindexed.owner = None;
        unindexed.host = None;
        unindexed.commands = None;
        unindexed.first_command = None;
        let rows = render_log_list(&[unindexed, log("s2-200", NOW - 7200)], 5, NOW);
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(
            rows[0].starts_with("s3-300  host:?  owner:?"),
            "{}",
            rows[0]
        );
        assert!(rows[0].contains("commands: unknown"), "{}", rows[0]);
        assert!(
            rows[1].starts_with("s2-200  host:pinky  owner:ghost:job-1"),
            "{}",
            rows[1]
        );
        assert!(rows[1].contains("2 commands  first:uptime"), "{}", rows[1]);
        assert!(rows[2].contains("3 more"), "{}", rows[2]);
        assert_eq!(render_log_list(&[], 0, NOW), ["no shell recordings match"]);
    }

    #[test]
    fn render_shell_list_elides_a_long_last_command() {
        let mut wide = shell("s0", "local", "chat:x", NOW);
        wide.last_command = Some("é".repeat(60));
        let mut two = shell("s1", "local", "chat:x", NOW);
        two.last_command = Some("echo a\necho b".to_string());
        let rows = render_shell_list(&[wide, two], "mine", NOW);
        let shown = rows[0].split("last:").nth(1).unwrap_or_default();
        assert_eq!(shown.chars().count(), 40, "cut to 40 characters: {shown:?}");
        assert!(shown.ends_with('…'), "{shown:?}");
        assert!(
            rows[1].ends_with("last:echo a…"),
            "only the first line shows: {}",
            rows[1]
        );
    }

    #[test]
    fn command_shaped_accepts_plain_commands() {
        assert!(is_command_shaped("/pane"));
        assert!(is_command_shaped("/session"));
        assert!(is_command_shaped("/model"));
        assert!(is_command_shaped("/a-b_c"));
    }

    #[test]
    fn command_shaped_rejects_paths_and_prose() {
        assert!(!is_command_shaped("/etc/passwd"));
        assert!(!is_command_shaped("/"));
        assert!(!is_command_shaped("/path/to/file"));
        assert!(!is_command_shaped("not a command"));
    }

    #[test]
    fn error_line_passes_through_daemon_error() {
        assert_eq!(error_line(&Response::Error("boom".into())), "✗ boom");
    }

    #[test]
    fn error_line_names_unexpected_variant_without_dump() {
        let resp = Response::ApprovalPrompt(crate::ipc::ApprovalPromptFrame {
            id: "x".into(),
            ..Default::default()
        });
        let line = error_line(&resp);
        assert!(line.contains("ApprovalPrompt"), "should name variant");
        assert!(
            !line.contains('{'),
            "should not contain debug-struct braces"
        );
    }

    #[test]
    fn sandbox_command_parses_list_open_and_agent() {
        assert_eq!(
            sandbox::sandbox_command("/sandbox"),
            Some(sandbox::SandboxCommand::List)
        );
        assert_eq!(
            sandbox::sandbox_command("/sandbox dev"),
            Some(sandbox::SandboxCommand::Open {
                profile: "dev",
                agent: None
            })
        );
        assert_eq!(
            sandbox::sandbox_command("  /sandbox  dev  claude "),
            Some(sandbox::SandboxCommand::Open {
                profile: "dev",
                agent: Some("claude")
            })
        );
    }

    #[test]
    fn sandbox_command_refuses_extra_words_and_other_commands() {
        assert_eq!(
            sandbox::sandbox_command("/sandbox a b c"),
            Some(sandbox::SandboxCommand::Usage)
        );
        for other in [
            "/sandboxes",
            "/sandboxx",
            "sandbox dev",
            "/shells",
            "/sandbox?",
        ] {
            assert_eq!(
                sandbox::sandbox_command(other),
                None,
                "{other:?} is not /sandbox"
            );
        }
    }

    #[test]
    fn the_sandbox_list_shows_only_sandbox_shells() {
        let mut host = shell("s3", "local", "user", NOW - 60);
        host.owner = "user".to_string();
        let mut s1 = shell("s1", "local", "user", NOW - 60);
        s1.sandbox = Some("de-shell-0123456789ab".to_string());
        s1.profile = Some("dev".to_string());
        let mut s2 = shell("s2", "local", "user", NOW - 60);
        s2.sandbox = Some("de-shell-ba5eba5eba5e".to_string());
        let (_guard, dir) = crate::test_home();
        std::fs::write(
            dir.path().join(".daemoneye/etc/config.toml"),
            "[sandbox]\nenabled = true\n[sandbox.profile.dev]\n[sandbox.profile.ci]\n",
        )
        .expect("write config");
        let rows = sandbox::render_sandbox_list(&[host, s1, s2], "mine", NOW);
        assert_eq!(
            rows,
            vec![
                "s1  host:local  sandbox:dev  owner:user  live  age:1m  last:—".to_string(),
                "s2  host:local  sandbox:de-shell-ba5eba5eba5e  owner:user  live  age:1m  last:—"
                    .to_string(),
                "profiles: ci, dev".to_string(),
            ],
            "only the sandbox shells, then the sorted profile names"
        );
    }

    #[test]
    fn an_empty_sandbox_list_says_how_to_open_one() {
        let (_guard, dir) = crate::test_home();
        std::fs::write(
            dir.path().join(".daemoneye/etc/config.toml"),
            "[models.default]\n",
        )
        .expect("write config");
        let rows = sandbox::render_sandbox_list(&[], "mine", NOW);
        assert_eq!(
            rows,
            vec![
                "no sandbox shells — /sandbox <profile> [agent] opens one".to_string(),
                "profiles: none configured".to_string(),
            ],
            "the exact empty-list lines: {rows:?}"
        );
    }

    #[test]
    fn approvals_reply_lines_render_the_daemons_answer() {
        let shown = approvals_shown(Ok(Response::Approvals {
            lines: vec!["approvals: commands auto".to_string()],
            state: Default::default(),
        }));
        assert_eq!(
            shown,
            ApprovalsShown::Panel(vec!["approvals: commands auto".to_string()]),
            "an Approvals reply passes its lines through unchanged, as the panel"
        );
    }

    #[test]
    fn a_failed_approvals_reply_is_a_note_line() {
        // /approvals and chat --yolo both show a reply through approvals_shown.
        match approvals_shown(Ok(Response::Error("unknown gate".to_string()))) {
            ApprovalsShown::Note(line) => assert!(
                line.contains("unknown gate"),
                "the note carries the daemon's message: {line}"
            ),
            other => panic!("an Error reply is one note line, got {other:?}"),
        }
        match approvals_shown(Ok(Response::Ok)) {
            ApprovalsShown::Note(line) => assert!(
                line.contains("unexpected reply") && !line.contains('{'),
                "a foreign variant is named without a Debug dump: {line}"
            ),
            other => panic!("a foreign variant is one note line, got {other:?}"),
        }
        match approvals_shown(Err(anyhow::anyhow!("socket missing"))) {
            ApprovalsShown::Note(line) => assert!(
                line.contains("socket missing"),
                "the note names the failure: {line}"
            ),
            other => panic!("a failed request is one note line, got {other:?}"),
        }
    }
}
