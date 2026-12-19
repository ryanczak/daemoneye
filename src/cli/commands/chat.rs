use anyhow::Result;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::cli::input::*;
use crate::cli::render::*;
use crate::cli::render_ratatui::RatatuiRendererStdout;
use crate::config::Config;

use super::chat_presence;
use super::ipc_client::new_session_id;
use super::slash;
use super::stream::{QueryArgs, RatatuiQueryCtx, Typeahead, ask_with_session_ratatui};

/// `/log` and its log id: `Some(Some(id))` for `/log <id>`, `Some(None)` for a
/// bare `/log`, `None` for anything else — `/logs` included.
fn log_command(query: &str) -> Option<Option<&str>> {
    let mut words = query.split_whitespace();
    if words.next() != Some("/log") {
        return None;
    }
    Some(words.next())
}

/// `/attach` and its shell id: `Some(Some(id))` for `/attach <id>`,
/// `Some(None)` for a bare `/attach`, `None` for anything else.
fn attach_command(query: &str) -> Option<Option<&str>> {
    let mut words = query.split_whitespace();
    if words.next() != Some("/attach") {
        return None;
    }
    Some(words.next())
}

/// `/shell` and its host: `Some(None)` for a bare `/shell` (the daemon
/// host), `Some(Some(host))` for `/shell <host>`, `None` for anything else —
/// `/shells` included.
fn shell_command(query: &str) -> Option<Option<&str>> {
    let mut words = query.split_whitespace();
    if words.next() != Some("/shell") {
        return None;
    }
    Some(words.next())
}

/// What to attach to: `Some(Some(id))` for `/attach <id>`, `Some(None)` for
/// the picker (`/agents`, or a bare `/attach`), `None` for anything else.
fn attach_target(query: &str) -> Option<Option<&str>> {
    if query.trim() == "/agents" {
        return Some(None);
    }
    attach_command(query)
}

const HELP_TEXT: &str = "\
Commands:
  /help      show this list           /exit      quit
  /clear     reset session            /refresh   resync host context
  /model     list or switch model
  /approvals <category>|all on|off, host <name> [sudo] on|off,
             revoke [category]   /prompt    list or switch system prompt
  /limits    show active limits       /session   save/load/list/delete/rename
  /shells    list the agent's shells  /hosts     configured hosts and ssh state
  /tail      live view of a shell     (alias /watch; f follow, esc to close)
  /logs      past shell recordings    [host] [--owner chat|ghost] [--since 2h]
  /skills    list the installed skills (and their readiness)
  /skill     run one skill this turn  (/skill <name> [args]; see /skills)
  /log       open one recording       (/log <id>; n/p commands, space replays)
  /attach    type into a live shell   (/attach <id>; ctrl-] detach —
             [chat] attach_detach_key; shift-pgup scrolls back)
  /shell     open your own shell      (/shell [host]; attaches; agents see it)
  /sandbox   sandbox shells           (/sandbox [profile] [agent]; opens and attaches)
  /agents    pick a shell to attach   (alias: a bare /attach; ↑↓ enter esc)

Aliases: /models /sessions /approval /new /quit (and help, ? open help).

At a tool-approval prompt, type a message instead of Y/A/N to redirect the agent.
Tool output is capped at 10 lines on screen (… N more lines · ctrl+o opens the full transcript).

Up/Down navigate the input; at the top/bottom edge they recall history.
";

pub(super) async fn run_chat_inner(resume_id: Option<String>, yolo: bool) -> Result<()> {
    // `--resume <id>` reuses the given id; a fresh chat mints one (M27 phase 03).
    let session_id = match resume_id.as_deref() {
        Some(id) => id.to_string(),
        None => new_session_id(),
    };
    // None = use daemon's configured default prompt; Some(name) = override.
    let current_prompt: Option<String> = None;
    let stdin = crate::cli::input::AsyncStdin::new()?;
    let mut input_state = InputState::new();
    // Register the SIGWINCH listener before doing anything that depends on
    // terminal size.  tokio queues signals from the moment the listener is
    // created, so no resize event can slip through the gap between process
    // start and our first poll.
    let mut sigwinch = {
        use tokio::signal::unix::{SignalKind, signal};
        signal(SignalKind::window_change())?
    };

    // Resolve the tmux session name before any terminal setup.
    let tmux_session = crate::cli::tmux_client::current_session_name();
    let pane_id_opt = std::env::var("TMUX_PANE").ok();
    let mut chat_width: usize;
    if let Some(ref pane_id) = pane_id_opt {
        chat_width =
            crate::cli::tmux_client::query_pane_width(pane_id).unwrap_or_else(|_| terminal_width());
    } else {
        chat_width = terminal_width();
    }

    // When running inside tmux a new split pane triggers one or more SIGWINCH
    // signals as the layout is negotiated.  Wait here until no SIGWINCH has
    // arrived for SETTLE_MS milliseconds so we know the final dimensions before
    // printing anything.  Re-query on every signal so we always end up with
    // the correct settled size.
    if pane_id_opt.is_some() {
        const SETTLE_MS: u64 = 500;
        while tokio::time::timeout(std::time::Duration::from_millis(SETTLE_MS), sigwinch.recv())
            .await
            .is_ok()
        {
            // Another resize — update dims and restart the quiet timer.
            chat_width = match &pane_id_opt {
                Some(pid) => crate::cli::tmux_client::query_pane_width(pid)
                    .unwrap_or_else(|_| terminal_width()),
                None => terminal_width(),
            };
        } // stable for SETTLE_MS — proceed
    }

    // Ratatui path: create the inline-viewport renderer (enters raw mode
    // internally).
    let mut renderer = match RatatuiRendererStdout::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Failed to initialise ratatui renderer: {e}");
            return Err(e.into());
        }
    };

    // Chat presence (M27 phase 03): attach before the first prompt. The reply
    // carries the catch-up brief when the session was away ≥ 30 s; a failed
    // attach must not stop chat from running.
    let (attach_brief, parked) = attach_and_park(&session_id).await;
    if let Some(brief) = attach_brief {
        let _ = renderer.commit(&format!("\n⚙ {brief}\n"));
    }

    // `--yolo`: hand YOLO on to the session after the attach created its
    // entry. The reply carries the daemon's warning; a failure leaves the
    // session's YOLO as the config set it and must not stop chat.
    let yolo_panel = if yolo {
        Some(yolo_panel(&session_id).await)
    } else {
        None
    };

    // A resumed chat counts on: seed the turn counter from the daemon's count
    // before its first turn. A fresh chat sends nothing and starts at 0, and
    // a failed or foreign reply also starts at 0 — a label must not stop chat.
    let turn_seed = match resume_id.as_deref() {
        Some(id) => resumed_turn(
            request_once(Request::QueryLimits {
                session_id: id.to_string(),
            })
            .await,
        ),
        None => 0,
    };

    let result = run_chat_inner_raw(
        session_id,
        current_prompt,
        turn_seed,
        RawChatArgs {
            handles: InputHandles {
                state: &mut input_state,
                stdin: &stdin,
                sigwinch: &mut sigwinch,
            },
            term: TerminalCtx { chat_width },
            yolo_panel,
            tmux: TmuxCtx {
                session: tmux_session,
            },
            renderer,
            parked,
        },
    )
    .await;
    // Ratatui renderer is consumed by run_chat_inner_raw (restores on exit).
    result
}

struct InputHandles<'a> {
    state: &'a mut InputState,
    stdin: &'a AsyncStdin,
    sigwinch: &'a mut tokio::signal::unix::Signal,
}

struct TerminalCtx {
    chat_width: usize,
}

struct TmuxCtx {
    session: Option<String>,
}

struct RatatuiCtx<'a> {
    input_state: &'a mut InputState,
    stdin: &'a AsyncStdin,
    sigwinch: &'a mut tokio::signal::unix::Signal,
    renderer: RatatuiRendererStdout,
    chat_width: usize,
    session_id: String,
    current_prompt: Option<String>,
    /// The turn number a resumed chat counts on: the daemon's count for the
    /// session, seeded by `run_chat_inner` before the first turn.
    turn_seed: usize,
    yolo_panel: Option<Vec<String>>,
    tmux_session: Option<String>,
    /// The parked presence connection (M27 phase 03b): its background task
    /// forwards every pushed `Response::SystemMsg` onto the channel; the chat
    /// loop selects on it and renders each push through the renderer it owns.
    /// Kept whole (guard + receiver) so the presence hold lives exactly as
    /// long as the loop — bug-03b-1.
    parked: Option<super::chat_presence::ParkedPresence>,
}

/// Everything `run_chat_inner_raw` needs that is not a plain value: the input
/// handles, the terminal width, the tmux context and the parked presence
/// connection. Grouped so the function stays at seven arguments (clippy's
/// `too_many_arguments`), which phase 04 left it at.
struct RawChatArgs<'a> {
    handles: InputHandles<'a>,
    term: TerminalCtx,
    yolo_panel: Option<Vec<String>>,
    tmux: TmuxCtx,
    renderer: RatatuiRendererStdout,
    parked: Option<super::chat_presence::ParkedPresence>,
}

async fn run_chat_inner_raw(
    session_id: String,
    current_prompt: Option<String>,
    turn_seed: usize,
    args: RawChatArgs<'_>,
) -> Result<()> {
    let RawChatArgs {
        handles,
        term,
        yolo_panel,
        tmux,
        renderer,
        parked,
    } = args;
    let InputHandles {
        state: input_state,
        stdin,
        sigwinch,
    } = handles;
    let TerminalCtx { chat_width } = term;
    let TmuxCtx {
        session: tmux_session,
    } = tmux;

    run_chat_ratatui(RatatuiCtx {
        input_state,
        stdin,
        sigwinch,
        renderer,
        chat_width,
        session_id,
        current_prompt,
        turn_seed,
        yolo_panel,
        tmux_session,
        parked,
    })
    .await
}
#[path = "chat_loop.rs"]
mod chat_loop;
use chat_loop::{resumed_turn, run_chat_ratatui};
// The loop reaches these sibling modules as `super::…`, through this import.
use super::ipc_client::request_once;
use super::{agents, ipc_client, resume_hint};
use crate::ipc::{Request, Response};

/// The chat's attach-and-park step, shared by startup and `/clear`/`/new`:
/// attach to the named session and park the connection with the production
/// reconnect. A failed attach does not stop the chat — it returns no brief
/// and no park, and the caller commits its own failure line.
pub(super) async fn attach_and_park(
    session_id: &str,
) -> (Option<String>, Option<super::chat_presence::ParkedPresence>) {
    match chat_presence::attach(session_id).await {
        Ok((brief, held)) => (
            brief,
            Some(held.park_with_default_reconnect(session_id.to_string())),
        ),
        Err(e) => {
            log::warn!("chat presence attach failed (chat continues): {e}");
            (None, None)
        }
    }
}

/// The `Request::Approvals` command that turns YOLO on for `session_id`.
fn yolo_request(session_id: &str) -> Request {
    Request::Approvals {
        session_id: session_id.to_string(),
        args: "yolo on".to_string(),
    }
}

/// Send `yolo_request` and return the daemon's reply lines for the panel; a
/// failed request or an unexpected reply becomes one note line instead.
async fn yolo_panel(session_id: &str) -> Vec<String> {
    let reply = request_once(yolo_request(session_id)).await;
    match reply {
        Ok(Response::Approvals { lines, .. }) => lines,
        Ok(Response::Error(e)) => vec![format!("✗ {e}")],
        Ok(other) => vec![format!("✗ unexpected reply from daemon ({})", other.kind())],
        Err(e) => vec![format!("✗ {e}")],
    }
}

fn banner_lines(chat_width: usize, palette: &crate::cli::palette::Palette) -> Vec<Line<'static>> {
    let logo: &[&str] = &[
        "                        ▄      ▄",
        "                       ██▄    ▄██",
        "                      █████▄▄█████",
        "                   ▄████████████████▄",
        "                  ████████████████████",
        "                 ████████  ▀▀  ████████",
        "                ██████▀   ▄██▄   ▀██████",
        "                █████    ███ ██    █████",
        "                █████    ▀████▀    █████",
        "                ██████▄   ▀██▀   ▄██████",
        "                 ████████▄▄  ▄▄████████",
        "                  ████████████████████",
        "                   ▀████▀▀████▀▀████▀",
        "                   ▄▀  █  █  █  █  ▀▄",
        "                  █    █  █  █  █    █",
        "                 ▄▀   ▄▀  █  █  ▀▄   ▀▄",
        "                 █   █    █  █    █   █",
        "",
        "████▄   ▄▄▄  ▄▄▄▄▄ ▄▄   ▄▄  ▄▄▄  ▄▄  ▄▄ ██████ ▄▄ ▄▄ ▄▄▄▄▄",
        "██  ██ ██▀██ ██▄▄  ██▀▄▀██ ██▀██ ███▄██ ██▄▄   ▀███▀ ██▄▄",
        "████▀  ██▀██ ██▄▄▄ ██   ██ ▀███▀ ██ ▀██ ██▄▄▄▄   █   ██▄▄▄",
    ];
    let subtitle = "AGENTIC OPERATOR";

    let logo_w = logo.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let pad = " ".repeat((chat_width.saturating_sub(logo_w)) / 2);

    let blood_red = Style::default()
        .fg(palette.red())
        .add_modifier(Modifier::BOLD);
    let deep_yellow = Style::default().fg(palette.yellow());
    let title_style = Style::default()
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);
    let dim = Style::default().add_modifier(Modifier::DIM);

    // Eye highlights: which string to color per line index.
    let eye_markers: &[(usize, &str)] = &[(6, "▄██▄"), (7, "███ ██"), (8, "▀████▀"), (9, "▀██▀")];

    let mut lines: Vec<Line<'static>> = Vec::with_capacity(logo.len() + 4);

    lines.push(Line::raw(""));

    for (i, &raw) in logo.iter().enumerate() {
        let eye_opt = eye_markers
            .iter()
            .find(|&&(idx, _)| idx == i)
            .map(|&(_, s)| s);

        let spans: Vec<Span<'static>> = if let Some(eye) = eye_opt {
            // Line has an eye highlight: split into pre/eye/post.
            if let Some(byte_pos) = raw.find(eye) {
                let pre = raw[..byte_pos].to_owned();
                let post = raw[byte_pos + eye.len()..].to_owned();
                vec![
                    Span::styled(pad.clone(), Style::default()),
                    Span::styled(pre, blood_red),
                    Span::styled(eye.to_owned(), deep_yellow),
                    Span::styled(post, blood_red),
                ]
            } else {
                vec![
                    Span::styled(pad.clone(), Style::default()),
                    Span::styled(raw.to_owned(), blood_red),
                ]
            }
        } else if i >= 18 {
            // DAEMONEYE word-mark lines.
            vec![
                Span::styled(pad.clone(), Style::default()),
                Span::styled(raw.to_owned(), title_style),
            ]
        } else {
            vec![
                Span::styled(pad.clone(), Style::default()),
                Span::styled(raw.to_owned(), blood_red),
            ]
        };

        lines.push(Line::from(spans));
    }

    // Subtitle: same block offset as logo lines, then centered within logo_w.
    let sub_pad = pad.clone() + &" ".repeat(logo_w.saturating_sub(subtitle.chars().count()) / 2);
    lines.push(Line::from(vec![
        Span::raw(sub_pad),
        Span::styled(subtitle, dim),
    ]));

    // Blank line then slash-command hint.
    lines.push(Line::raw(""));

    let hint_plain = "/help  — list commands      /exit  — quit";
    let hint_pad = " ".repeat((chat_width.saturating_sub(hint_plain.chars().count())) / 2);
    lines.push(Line::from(vec![
        Span::raw(hint_pad),
        Span::styled("/help".to_owned(), Style::default().fg(Color::Cyan)),
        Span::styled("  — list commands      ".to_owned(), dim),
        Span::styled("/exit".to_owned(), Style::default().fg(Color::Cyan)),
        Span::styled("  — quit".to_owned(), dim),
    ]));

    lines.push(Line::raw(""));

    lines
}

/// Build the chat-history attribution label from identity parts.
/// `host` is domain-stripped (`pinky.home.planetfoo.org` → `pinky`).
/// A missing/`"unknown"` host degrades to the bare user; a missing user
/// degrades to the literal `you`.
fn user_host_label(user: Option<&str>, host: Option<&str>) -> String {
    let Some(user) = user.filter(|u| !u.is_empty()) else {
        return "you".to_string();
    };
    let short = host
        .map(|h| h.split('.').next().unwrap_or("").to_string())
        .unwrap_or_default();
    if short.is_empty() || short == "unknown" {
        user.to_string()
    } else {
        format!("{user}@{short}")
    }
}

/// The label for this CLI process's host — the machine `daemoneye chat`
/// runs on, which can differ from the daemon host.
fn local_user_host() -> String {
    let user = std::env::var("USER").ok();
    let host = crate::daemon::utils::daemon_hostname();
    user_host_label(user.as_deref(), Some(&host))
}

fn echo_body(query: &str) -> Vec<String> {
    query.lines().map(str::to_string).collect()
}

/// Return `true` when a query should be echoed into scrollback.
///
/// Client-only commands (`/exit`, `/help`, `/clear`, …) never reach the model
/// so they must not be echoed.  Prose that merely starts with `/` (a file path)
/// or with a keyword like `help` or `clear` *does* reach the model and is
/// echoed.
fn should_echo(query: &str) -> bool {
    !matches!(
        query,
        "/exit" | "/quit" | "exit" | "quit" | "/help" | "help" | "?" | "/?" | "/clear" | "/new"
    )
}

/// Bottom-border context label for the user-echo panel.
fn turn_budget_label(turn: usize, prompt_tokens: u32, context_window: u32) -> String {
    let budget = if prompt_tokens == 0 {
        "new session".to_string()
    } else {
        let pct = (prompt_tokens as f64 / f64::from(context_window.max(1)) * 100.0) as u32;
        format!("{prompt_tokens} / {context_window} ({pct}%)")
    };
    format!("turn {turn} · {budget}")
}

#[cfg(test)]
mod tests {
    use super::{
        HELP_TEXT, attach_command, attach_target, log_command, shell_command, yolo_request,
    };

    #[test]
    fn the_yolo_request_turns_yolo_on() {
        match yolo_request("abc123") {
            crate::ipc::Request::Approvals { session_id, args } => {
                assert_eq!(session_id, "abc123", "the request names the chat's session");
                assert_eq!(args, "yolo on", "the request turns YOLO on");
            }
            other => panic!("yolo_request sends Request::Approvals, got {other:?}"),
        }
    }

    #[test]
    fn help_text_lists_shells() {
        assert!(
            HELP_TEXT.contains("/shells"),
            "HELP_TEXT must list '/shells'"
        );
    }

    #[test]
    fn help_text_lists_tail() {
        assert!(HELP_TEXT.contains("/tail"), "HELP_TEXT must list '/tail'");
        assert!(
            HELP_TEXT.contains("/watch"),
            "HELP_TEXT must name the /watch alias"
        );
    }

    #[test]
    fn help_text_lists_hosts() {
        assert!(HELP_TEXT.contains("/hosts"), "HELP_TEXT must list '/hosts'");
    }

    #[test]
    fn attach_target_opens_the_picker_for_agents_and_bare_attach() {
        assert_eq!(attach_target("/agents"), Some(None));
        assert_eq!(attach_target("  /agents "), Some(None));
        assert_eq!(attach_target("/attach"), Some(None));
        assert_eq!(attach_target("/attach s3"), Some(Some("s3")));
        for other in ["/agentsx", "/agents s3", "/agent", "/shells"] {
            assert_eq!(attach_target(other), None, "{other:?} opens nothing");
        }
        assert!(
            HELP_TEXT.contains("/agents"),
            "HELP_TEXT must list '/agents'"
        );
    }

    #[test]
    fn shell_command_matches_shell_and_not_shells() {
        assert_eq!(
            shell_command("/shell"),
            Some(None),
            "bare /shell is the daemon host"
        );
        assert_eq!(shell_command("/shell pinky"), Some(Some("pinky")));
        assert_eq!(shell_command("  /shell   pinky "), Some(Some("pinky")));
        for other in ["/shells", "/shells mine", "/shellx", "shell pinky", "/sh"] {
            assert_eq!(shell_command(other), None, "{other:?} is not /shell");
        }
        assert!(
            HELP_TEXT.contains("/shell "),
            "HELP_TEXT must list '/shell'"
        );
    }

    #[test]
    fn help_lists_sandbox() {
        assert!(
            HELP_TEXT
                .contains("  /sandbox   sandbox shells           (/sandbox [profile] [agent]; opens and attaches)"),
            "HELP_TEXT must list the exact /sandbox line"
        );
    }

    #[test]
    fn attach_command_matches_attach_only() {
        assert_eq!(
            attach_command("/attach"),
            Some(None),
            "a bare /attach opens the picker"
        );
        assert_eq!(attach_command("/attach s3"), Some(Some("s3")));
        assert_eq!(attach_command("  /attach   s12 "), Some(Some("s12")));
        for other in [
            "/attachx s3",
            "/attach-s3",
            "attach s3",
            "/agents",
            "/tail s3",
        ] {
            assert_eq!(attach_command(other), None, "{other:?} is not /attach");
        }
        assert!(
            HELP_TEXT.contains("/attach "),
            "HELP_TEXT must list '/attach'"
        );
    }

    #[test]
    fn help_names_attach_scrollback() {
        let line = HELP_TEXT
            .lines()
            .find(|l| l.contains("/attach "))
            .expect("HELP_TEXT must list '/attach'");
        assert_eq!(
            line, "  /attach    type into a live shell   (/attach <id>; ctrl-] detach —",
            "the /attach line names the detach key and wraps"
        );
        let cont = HELP_TEXT
            .lines()
            .skip_while(|l| !l.contains("/attach "))
            .nth(1)
            .expect("the /attach line wraps onto a second line");
        assert_eq!(
            cont, "             [chat] attach_detach_key; shift-pgup scrolls back)",
            "the wrapped line names shift-pgup"
        );
        for l in [line, cont] {
            assert!(
                l.chars().count() <= 80,
                "the /attach lines fit in 80 columns: {l:?}"
            );
        }
    }

    #[test]
    fn log_command_matches_log_and_not_logs() {
        assert_eq!(log_command("/log"), Some(None), "bare /log asks for usage");
        assert_eq!(log_command("/log s3-17"), Some(Some("s3-17")));
        assert_eq!(log_command("/log   s3-17  "), Some(Some("s3-17")));
        for other in ["/logs", "/logs pinky", "/login", "/log-x", "log s3-17"] {
            assert_eq!(log_command(other), None, "{other:?} is not /log");
        }
        assert!(HELP_TEXT.contains("/log "), "HELP_TEXT must list '/log'");
    }

    #[test]
    fn help_text_lists_logs() {
        assert!(HELP_TEXT.contains("/logs"), "HELP_TEXT must list '/logs'");
    }

    #[test]
    fn help_text_documents_aliases_and_behaviors() {
        // Aliases
        for alias in ["/models", "/sessions", "/approval", "/new", "/quit"] {
            assert!(
                HELP_TEXT.contains(alias),
                "HELP_TEXT must contain alias '{alias}'"
            );
        }
        // Approval-prompt redirect
        assert!(
            HELP_TEXT.contains("redirect"),
            "HELP_TEXT must document redirect behavior"
        );
        // Tool-output cap
        assert!(
            HELP_TEXT.contains("10 lines"),
            "HELP_TEXT must document the 10-line tool-output cap"
        );
    }

    #[test]
    fn echo_body_splits_multiline_query() {
        use super::echo_body;

        assert_eq!(echo_body("one line"), vec!["one line"]);

        let parts = echo_body("first\nsecond\nthird");
        assert_eq!(parts, vec!["first", "second", "third"]);

        assert_eq!(echo_body("trailing\n"), vec!["trailing"]);
    }

    #[test]
    fn echo_skips_client_only_commands() {
        use super::should_echo;

        // Must NOT echo — client-only commands
        for cmd in [
            "/exit", "/quit", "exit", "quit", "/help", "help", "?", "/?", "/clear", "/new",
        ] {
            assert!(!should_echo(cmd), "must not echo: {cmd}");
        }

        // Must echo — prose queries
        for q in [
            "what is this error",
            "/etc/hosts is missing",
            "help me debug this",
            "clearly this is wrong",
        ] {
            assert!(should_echo(q), "must echo: {q}");
        }
    }

    #[test]
    fn user_host_label_joins_user_and_shorthost() {
        use super::user_host_label;
        assert_eq!(
            user_host_label(Some("matt"), Some("pinky.home.planetfoo.org")),
            "matt@pinky"
        );
    }

    #[test]
    fn user_host_label_missing_user_falls_back_to_you() {
        use super::user_host_label;
        assert_eq!(user_host_label(None, Some("pinky")), "you");
        assert_eq!(user_host_label(Some(""), Some("pinky")), "you");
    }

    #[test]
    fn user_host_label_unknown_host_degrades_to_bare_user() {
        use super::user_host_label;
        assert_eq!(user_host_label(Some("matt"), Some("unknown")), "matt");
        assert_eq!(user_host_label(Some("matt"), Some("")), "matt");
    }

    // ── turn_budget_label ──────────────────────────────────────────────

    #[test]
    fn turn_budget_label_new_session() {
        use super::turn_budget_label;
        assert_eq!(turn_budget_label(1, 0, 200_000), "turn 1 · new session");
    }

    #[test]
    fn turn_budget_label_reports_usage() {
        use super::turn_budget_label;
        assert_eq!(
            turn_budget_label(3, 50_000, 200_000),
            "turn 3 · 50000 / 200000 (25%)"
        );
    }
}
