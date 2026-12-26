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
    // Whether Ctrl-B, the hand-off key, is also tmux's prefix (M53 05a).
    crate::cli::tmux_client::probe_ctrl_b_prefix(
        std::env::var("TMUX").is_ok_and(|v| !v.is_empty()),
    );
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
    yolo_panel: Option<super::slash::ApprovalsShown>,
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
    yolo_panel: Option<super::slash::ApprovalsShown>,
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
use crate::ipc::Request;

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

/// Send `yolo_request` and return what the chat shows: the daemon's lines
/// as the panel, or one note line for a failure (the chat goes on).
async fn yolo_panel(session_id: &str) -> super::slash::ApprovalsShown {
    super::slash::approvals_shown(request_once(yolo_request(session_id)).await)
}

const TAGLINE: &str = "AI AGENCY, ON YOUR TERMS, AT SCALE";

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
    let subtitle = TAGLINE;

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

    // Subtitle: same block offset as logo lines, then centered within
    // logo_w. On a pane too narrow for it the line is left out rather than
    // wrapped or cut.
    let sub_len = subtitle.chars().count();
    let sub_width = pad.len() + logo_w.saturating_sub(sub_len) / 2 + sub_len;
    if sub_width <= chat_width {
        let sub_pad = pad.clone() + &" ".repeat(logo_w.saturating_sub(sub_len) / 2);
        lines.push(Line::from(vec![
            Span::raw(sub_pad),
            Span::styled(subtitle, dim),
        ]));
    }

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
    crate::slash_commands::echoes(query)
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
    use super::yolo_request;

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

    // ── banner_lines ───────────────────────────────────────────────────

    #[test]
    fn the_banner_carries_the_tagline() {
        let palette = crate::cli::palette::Palette::from_env();
        let lines = super::banner_lines(120, &palette);
        let tagline = super::TAGLINE;
        let subtitle_line = lines
            .iter()
            .find(|l| l.spans.iter().any(|s| s.content.contains(tagline)))
            .expect("the banner carries the tagline");
        let plain: String = subtitle_line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(
            plain.contains(tagline),
            "the subtitle line shows the tagline: {plain:?}"
        );
    }

    #[test]
    fn a_narrow_banner_leaves_the_tagline_out() {
        let palette = crate::cli::palette::Palette::from_env();
        let lines = super::banner_lines(40, &palette);
        for line in &lines {
            for span in &line.spans {
                assert!(
                    !span.content.contains(super::TAGLINE),
                    "a narrow banner leaves the tagline out: {:?}",
                    span.content
                );
            }
        }
    }
}
