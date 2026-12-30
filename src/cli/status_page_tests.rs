//! The page's tests (M52 09e): pure, no daemon, no HOME — a report, a
//! snapshot, a sandbox report and the agent list are built by hand.

use super::{StatusPage, page};
use crate::agents::AgentInfo;
use crate::cli::commands::{
    AlertsPanel, BudgetPanel, ChatsPanel, DaemonHeader, FailureRow, ShellsPanel, SpendPanel,
    TopSnapshot,
};
use crate::cli::palette::{ColorDepth, Palette};
use crate::cli::status_glyphs::EMOJI;
use crate::ipc::{
    ContainerInfo, ContainerStatusReport, DaemonStatusReport, LimitsSummary, McpServerInfo,
};

/// The wall clock the tests' ages run from.
const NOW_UNIX: u64 = 1_800_000_000;

/// The palette the tests draw with, borrowed.
fn palette_ref() -> &'static Palette {
    PALETTE.get_or_init(|| Palette::for_depth(ColorDepth::Truecolor))
}

static PALETTE: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();

fn text_of(row: &crate::cli::commands::PageRow) -> String {
    row.line.spans.iter().map(|s| s.content.clone()).collect()
}

fn rows_text(rows: &[crate::cli::commands::PageRow]) -> Vec<String> {
    rows.iter().map(text_of).collect()
}

/// The report constructor the wire tests use, verbatim: `DaemonStatusReport`
/// does not derive `Default`, so the tests spell every field out.
fn report() -> DaemonStatusReport {
    DaemonStatusReport {
        uptime_secs: 3661,
        pid: 12345,
        active_sessions: 2,
        total_turns: 42,
        provider: "anthropic".to_string(),
        model: "claude-sonnet-4-6".to_string(),
        available_models: vec!["default".to_string(), "opus".to_string()],
        socket_path: "/tmp/daemoneye.sock".to_string(),
        schedule_count: 3,
        commands_fg_succeeded: 5,
        commands_fg_failed: 1,
        commands_fg_approved: 6,
        commands_fg_denied: 2,
        commands_bg_succeeded: 3,
        commands_bg_failed: 1,
        commands_bg_approved: 4,
        commands_bg_denied: 1,
        commands_sched_succeeded: 2,
        commands_sched_failed: 0,
        webhooks_received: 5,
        webhooks_rejected: 1,
        webhook_url: "http://127.0.0.1:8000/webhook".to_string(),
        runbook_count: 2,
        runbooks_created: 1,
        runbooks_executed: 4,
        runbooks_deleted: 0,
        script_count: 3,
        scripts_created: 2,
        scripts_executed: 6,
        scripts_deleted: 1,
        memories_created: 3,
        memories_recalled: 7,
        memories_deleted: 1,
        schedules_created: 2,
        schedules_executed: 5,
        schedules_deleted: 0,
        ghosts_launched: 1,
        ghosts_active: 0,
        ghosts_completed: 1,
        ghosts_failed: 0,
        active_prompt_tokens: 1000,
        context_window_tokens: 4000,
        recent_commands: Vec::new(),
        memory_breakdown: std::collections::HashMap::new(),
        redaction_counts: {
            let mut m = std::collections::HashMap::new();
            m.insert("JWT".to_string(), 3);
            m.insert("Secret".to_string(), 0);
            m
        },
        compactions: 2,
        compaction_ratio: 3.5,
        scripts_approved: 0,
        scripts_denied: 0,
        runbooks_approved: 0,
        runbooks_denied: 0,
        file_edits_approved: 0,
        file_edits_denied: 0,
        limits: LimitsSummary::default(),
        active_agents: vec![("disk-monitor".to_string(), "checking disk".to_string())],
        daemon_session_costs: Vec::new(),
        daemon_total_cost_today_usd: 0.60,
        daemon_cost_by_provider: vec![("anthropic".to_string(), 0.45)],
        daemon_cost_by_agent: vec![("chat".to_string(), 0.35)],
        daemon_spend_today_usd: 0.60,
        daemon_cost_cap_usd: 5.0,
        protocol: crate::ipc::PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").to_string(),
        mcp: Vec::new(),
        exe_replaced: false,
    }
}

/// A snapshot with the header's minimum: a daemon and no panels.
fn snapshot() -> TopSnapshot {
    let taken_at = chrono::DateTime::from_timestamp(NOW_UNIX as i64, 0).expect("a fixed time");
    TopSnapshot {
        taken_at,
        runs: Vec::new(),
        budget: BudgetPanel {
            ai_cost: 0.5,
            cap: 5.0,
            tokens: 100,
            refused: 0,
            tok_per_s: 0.0,
        },
        activity: Vec::new(),
        shells: ShellsPanel::Rows(Vec::new()),
        alerts: AlertsPanel::Rows(Vec::new()),
        daemon: Some(DaemonHeader {
            pid: 4242,
            uptime_secs: 95,
            provider: "anthropic".to_string(),
            model: "claude-opus-4-6".to_string(),
        }),
        chats: ChatsPanel::Rows(Vec::new()),
        in_flight_runs: Some(Vec::new()),
        jobs: Vec::new(),
        failures: Vec::new(),
        spend: SpendPanel::default(),
        factory: Vec::new(),
    }
}

fn sandbox() -> ContainerStatusReport {
    ContainerStatusReport {
        enabled: false,
        runtime_ok: true,
        runtime_detail: "sbx v0.46.0".to_string(),
        image_detail: "not used by sbx".to_string(),
        containers: Vec::new(),
        secrets: Vec::new(),
        cloud_detail: None,
    }
}

fn agents() -> Vec<AgentInfo> {
    vec![AgentInfo {
        name: "disk-monitor".to_string(),
        description: "watches disk".to_string(),
        model: None,
        sandbox: None,
    }]
}

fn input<'a>(
    report: &'a DaemonStatusReport,
    snapshot: &'a TopSnapshot,
    sandbox: Option<&'a ContainerStatusReport>,
    agents: &'a [AgentInfo],
    all: bool,
) -> StatusPage<'a> {
    StatusPage {
        report,
        snapshot,
        sandbox,
        agents,
        all,
        g: &EMOJI,
        palette: palette_ref(),
        width: 120,
    }
}

fn draw(report: &DaemonStatusReport, all: bool) -> Vec<String> {
    let snap = snapshot();
    let sbx = sandbox();
    let ags = agents();
    rows_text(&page(&input(report, &snap, Some(&sbx), &ags, all)))
}

fn mcp(name: &str, state: &str, detail: &str) -> McpServerInfo {
    McpServerInfo {
        name: name.to_string(),
        transport: "stdio".to_string(),
        state: state.to_string(),
        detail: detail.to_string(),
        tools: Vec::new(),
    }
}

fn container(name: &str, state: &str) -> ContainerInfo {
    ContainerInfo {
        id: name.to_string(),
        state: state.to_string(),
        image: "shell".to_string(),
        session: None,
        is_ghost: false,
    }
}

// ── The header ───────────────────────────────────────────────────────────────

/// Row 0 is `top`'s header row for the same snapshot: the two builders draw
/// the same line from the same pieces.
#[test]
fn status_opens_with_tops_header() {
    let snap = snapshot();
    let r = report();
    let sbx = sandbox();
    let ags = agents();
    let rows = page(&input(&r, &snap, Some(&sbx), &ags, false));
    let own = crate::cli::commands::header(&snap, &EMOJI, 120);
    let own_text: String = own.spans.iter().map(|s| s.content.clone()).collect();
    assert_eq!(text_of(&rows[0]), own_text, "row 0 is top's header row");
}

// ── Problem order ────────────────────────────────────────────────────────────

/// A critical alert and a protocol mismatch: `NEEDS YOU` is the first
/// heading after the header and holds both.
#[test]
fn status_puts_problems_first() {
    let mut r = report();
    r.protocol = 7;
    let mut snap = snapshot();
    snap.alerts = AlertsPanel::Rows(vec![crate::ipc::AlertBadge {
        fingerprint: "fp-1".to_string(),
        name: "DiskFull".to_string(),
        severity: "critical".to_string(),
        first_seen_unix: NOW_UNIX - 60,
        last_seen_unix: NOW_UNIX - 10,
    }]);
    let sbx = sandbox();
    let ags = agents();
    let rows = page(&input(&r, &snap, Some(&sbx), &ags, false));
    let texts = rows_text(&rows);
    assert_eq!(
        texts.get(1).map(String::as_str),
        Some("NEEDS YOU"),
        "the first heading after the header is NEEDS YOU: {texts:?}"
    );
    let needs_you = &texts[2..texts
        .iter()
        .position(|t| t == "DAEMON")
        .expect("a DAEMON heading")];
    assert!(
        needs_you.iter().any(|t| t.contains("DiskFull")),
        "the alert is in NEEDS YOU: {needs_you:?}"
    );
    assert!(
        needs_you
            .iter()
            .any(|t| t.contains("protocol 7") && t.contains("this client 2")),
        "the mismatch is in NEEDS YOU: {needs_you:?}"
    );
}

/// Neither problem: no `NEEDS YOU` heading at all.
#[test]
fn no_problems_gives_no_needs_you() {
    let texts = draw(&report(), false);
    assert!(
        !texts.iter().any(|t| t.as_str() == "NEEDS YOU"),
        "no NEEDS YOU without a problem: {texts:?}"
    );
}

/// An invalid MCP server and an enabled-but-unusable sandbox each give a
/// `NEEDS YOU` item naming their detail; a connected server gives none.
#[test]
fn status_names_an_unhealthy_mcp_server_and_sandbox() {
    let mut r = report();
    r.mcp = vec![
        mcp("ok", "connected", "pid 1"),
        mcp(
            "bad",
            "invalid",
            "[mcp.servers.bad] http transport needs a url",
        ),
    ];
    let mut sbx = sandbox();
    sbx.enabled = true;
    sbx.runtime_ok = false;
    sbx.runtime_detail = "sbx not installed".to_string();
    let snap = snapshot();
    let ags = agents();
    let rows = page(&input(&r, &snap, Some(&sbx), &ags, false));
    let texts = rows_text(&rows);
    let needs_you: Vec<&String> = texts
        .iter()
        .skip_while(|t| t.as_str() != "NEEDS YOU")
        .skip(1)
        .take_while(|t| t.as_str() != "DAEMON")
        .collect();
    assert!(
        needs_you.iter().any(
            |t| t.contains("bad") && t.contains("[mcp.servers.bad] http transport needs a url")
        ),
        "the invalid server's detail is named: {needs_you:?}"
    );
    assert!(
        needs_you
            .iter()
            .any(|t| t.contains("sandbox unavailable") && t.contains("sbx not installed")),
        "the runtime detail is named: {needs_you:?}"
    );
    assert!(
        !needs_you.iter().any(|t| t.contains("ok:")),
        "a connected server is not a problem: {needs_you:?}"
    );

    // A healthy sandbox and a connected server give no item for either.
    let mut healthy = sandbox();
    healthy.enabled = true;
    let rows = page(&input(&r, &snap, Some(&healthy), &ags, false));
    let texts = rows_text(&rows);
    let needs_you: Vec<&String> = texts
        .iter()
        .skip_while(|t| t.as_str() != "NEEDS YOU")
        .skip(1)
        .take_while(|t| t.as_str() != "DAEMON")
        .collect();
    assert!(
        !needs_you.iter().any(|t| t.contains("sandbox unavailable")),
        "a usable sandbox is not a problem: {needs_you:?}"
    );
}

// ── Zero counters ────────────────────────────────────────────────────────────

/// A report with 2 sessions and 0 scripts: the `NOW` line names the sessions
/// and has no `scripts`.
#[test]
fn status_hides_zero_counters() {
    let mut r = report();
    r.script_count = 0;
    let texts = draw(&r, false);
    let now: Vec<&String> = texts
        .iter()
        .skip_while(|t| t.as_str() != "NOW")
        .skip(1)
        .take_while(|t| t.as_str() != "SPEND")
        .collect();
    assert!(
        now.iter().any(|t| t.contains("2 sessions")),
        "the NOW line names the sessions: {now:?}"
    );
    assert!(
        !now.iter().any(|t| t.contains("script")),
        "a zero count is left out: {now:?}"
    );
}

/// A report whose counts are all zero has no `NOW` heading.
#[test]
fn an_all_zero_report_has_no_now_heading() {
    let mut r = report();
    r.active_sessions = 0;
    r.context_window_tokens = 0;
    r.schedule_count = 0;
    r.runbook_count = 0;
    r.script_count = 0;
    r.ghosts_active = 0;
    r.mcp = Vec::new();
    let snap = snapshot();
    let sbx = sandbox();
    let ags = agents();
    let rows = page(&input(&r, &snap, Some(&sbx), &ags, false));
    let texts = rows_text(&rows);
    assert!(
        !texts.iter().any(|t| t.as_str() == "NOW"),
        "no NOW heading with every count zero: {texts:?}"
    );
}

// ── The lifetime counters ────────────────────────────────────────────────────

/// Runbooks created: without `--all` no `LIFETIME` heading and no `created`;
/// with it, a line naming the runbooks and their created count.
#[test]
fn status_keeps_lifetime_counters_under_all() {
    let r = report();
    let plain_texts = draw(&r, false);
    assert!(
        !plain_texts.iter().any(|t| t.as_str() == "LIFETIME"),
        "no LIFETIME heading without --all: {plain_texts:?}"
    );
    assert!(
        !plain_texts.iter().any(|t| t.contains("created")),
        "no created counter without --all: {plain_texts:?}"
    );

    let all_texts = draw(&r, true);
    assert!(
        all_texts.iter().any(|t| t.as_str() == "LIFETIME"),
        "a LIFETIME heading under --all: {all_texts:?}"
    );
    assert!(
        all_texts
            .iter()
            .any(|t| t.contains("runbooks") && t.contains("1 created")),
        "the runbooks' created count is named: {all_texts:?}"
    );
}

/// A family whose counters are all zero is absent from `LIFETIME`.
#[test]
fn an_all_zero_family_is_absent_from_lifetime() {
    let mut r = report();
    r.schedules_created = 0;
    r.schedules_executed = 0;
    r.schedules_deleted = 0;
    let texts = draw(&r, true);
    let lifetime: Vec<&String> = texts
        .iter()
        .skip_while(|t| t.as_str() != "LIFETIME")
        .skip(1)
        .take_while(|t| t.as_str() != "REDACTIONS")
        .collect();
    assert!(
        !lifetime
            .iter()
            .any(|t| t.trim_start().starts_with("schedules")),
        "a zero family is left out: {lifetime:?}"
    );
    assert!(
        lifetime
            .iter()
            .any(|t| t.trim_start().starts_with("runbooks")),
        "a family with a nonzero counter stays: {lifetime:?}"
    );
}

// ── Plain text ───────────────────────────────────────────────────────────────

/// The rows hold no ESC or BEL byte — including when an alert's name carries
/// one — and the page opens with `daemoneye`.
#[test]
fn status_prints_plain_text_into_a_pipe() {
    let mut r = report();
    r.protocol = 0;
    let mut snap = snapshot();
    snap.alerts = AlertsPanel::Rows(vec![crate::ipc::AlertBadge {
        fingerprint: "fp".to_string(),
        name: "bad\x1b[31mname\x07".to_string(),
        severity: "critical".to_string(),
        first_seen_unix: NOW_UNIX - 60,
        last_seen_unix: NOW_UNIX - 10,
    }]);
    let sbx = sandbox();
    let ags = agents();
    let rows = page(&input(&r, &snap, Some(&sbx), &ags, false));
    let text = crate::cli::commands::rows_to_plain_text(&rows);
    let escaped = crate::cli::render::escape_controls(&text);
    assert!(
        !escaped.bytes().any(|b| b == 0x1b || b == 0x07),
        "no ESC or BEL byte survives: {escaped:?}"
    );
    assert!(
        escaped.starts_with("daemoneye"),
        "the page opens with the header: {escaped:?}"
    );
}

// ── Sections under --all ─────────────────────────────────────────────────────

/// `REDACTIONS` names only the nonzero counts; `LIMITS` lists the rows;
/// `AGENTS` names each agent's state; `COST` totals the day.
#[test]
fn the_all_sections_show_their_facts() {
    let r = report();
    let texts = draw(&r, true);
    let redactions: Vec<&String> = texts
        .iter()
        .skip_while(|t| t.as_str() != "REDACTIONS")
        .skip(1)
        .take_while(|t| t.as_str() != "LIMITS")
        .collect();
    assert!(
        redactions.iter().any(|t| t.contains("JWT 3")),
        "the nonzero redaction count: {redactions:?}"
    );
    assert!(
        !redactions.iter().any(|t| t.contains("Secret 0")),
        "a zero redaction is left out: {redactions:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("max turns")),
        "the limits rows: {texts:?}"
    );
    let agents_rows: Vec<&String> = texts
        .iter()
        .skip_while(|t| t.as_str() != "AGENTS")
        .skip(1)
        .take_while(|t| t.as_str() != "COST")
        .collect();
    assert!(
        agents_rows
            .iter()
            .any(|t| t.contains("disk-monitor") && t.contains("checking disk")),
        "the active agent's job: {agents_rows:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("today  $0.6000")),
        "the cost total: {texts:?}"
    );
}

// ── Misc ─────────────────────────────────────────────────────────────────────

/// The daemon section names the version, the protocol, the pid and the
/// webhook.
#[test]
fn the_daemon_section_names_the_facts() {
    let r = report();
    let texts = draw(&r, false);
    let daemon: Vec<&String> = texts
        .iter()
        .skip_while(|t| t.as_str() != "DAEMON")
        .skip(1)
        .take_while(|t| t.as_str() != "NOW")
        .collect();
    assert!(
        daemon.iter().any(|t| t.contains(&format!(
            "version {} · protocol 2",
            env!("CARGO_PKG_VERSION")
        ))),
        "the version line: {daemon:?}"
    );
    assert!(daemon.iter().any(|t| t.contains("pid 12345")));
    assert!(daemon.iter().any(|t| t.contains("webhook http://")));
}

/// A running sandbox counts in `NOW`; the sandbox report is optional.
#[test]
fn the_running_sandboxes_count() {
    let mut sbx = sandbox();
    sbx.containers = vec![container("de-ghost-r1", "running")];
    let r = report();
    let snap = snapshot();
    let ags = agents();
    let rows = page(&input(&r, &snap, Some(&sbx), &ags, false));
    let texts = rows_text(&rows);
    let now: Vec<&String> = texts
        .iter()
        .skip_while(|t| t.as_str() != "NOW")
        .skip(1)
        .take_while(|t| t.as_str() != "SPEND")
        .collect();
    assert!(
        now.iter().any(|t| t.contains("1 running sandbox")),
        "the running sandboxes: {now:?}"
    );
}

/// A failure and a shell program in error land in `NEEDS YOU` through the
/// same builders `top` uses.
#[test]
fn needs_you_carries_tops_items() {
    let mut snap = snapshot();
    snap.failures = vec![FailureRow {
        id: "r1".to_string(),
        subject: "job:weather".to_string(),
        outcome: "hard-fail".to_string(),
        summary: Some("exit 1".to_string()),
    }];
    let r = report();
    let sbx = sandbox();
    let ags = agents();
    let rows = page(&input(&r, &snap, Some(&sbx), &ags, false));
    let texts = rows_text(&rows);
    assert!(
        texts.iter().any(|t| t.contains("job:weather")),
        "the failure is a NEEDS YOU item: {texts:?}"
    );
}

/// The factory's projects are in the page as in `top`: a question under
/// `NEEDS YOU`, the rest under `FACTORY`.
#[test]
fn the_factorys_projects_are_in_the_page() {
    let project = |name: &str, state: &str| crate::ipc::FactoryProject {
        name: name.to_string(),
        repo: "/src".to_string(),
        present: true,
        run: Some(crate::ipc::FactoryRunSummary {
            state_word: state.to_string(),
            park_gate: Some("ship".to_string()),
            ..Default::default()
        }),
    };
    let mut snap = snapshot();
    snap.factory = vec![project("shop", "running"), project("app", "parked")];
    let r = report();
    let ags = agents();
    let texts = rows_text(&page(&input(&r, &snap, None, &ags, false)));
    let at = |part: &str| texts.iter().position(|t| t.contains(part));
    let order = [
        at("NEEDS YOU"),
        at("app"),
        at("FACTORY"),
        at("shop"),
        at("SPEND"),
    ];
    assert!(order.iter().all(Option::is_some), "{order:?}: {texts:?}");
    assert!(order.is_sorted(), "{order:?}: {texts:?}");
}

/// A daemon on another release with the same protocol is a warning, and a
/// restarting MCP server with no detail names its state.
#[test]
fn status_warns_on_a_version_mismatch_and_a_restarting_server() {
    let mut r = report();
    r.version = "0.0.1".to_string();
    r.mcp = vec![mcp("slow", "restarting", "")];
    let snap = snapshot();
    let ags = agents();
    let texts = rows_text(&page(&input(&r, &snap, None, &ags, false)));
    assert!(
        texts
            .iter()
            .any(|t| t.contains("daemon is 0.0.1") && t.contains(env!("CARGO_PKG_VERSION"))),
        "the release mismatch is named: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("slow: restarting")),
        "a restarting server with no detail names its state: {texts:?}"
    );
}

/// On a terminal the tones are coloured and the headings bold, and text from
/// outside is escaped: no raw OSC survives, only the page's own SGR.
#[test]
fn status_colours_a_problem_on_a_terminal() {
    let mut r = report();
    r.protocol = 0;
    let mut snap = snapshot();
    snap.alerts = crate::cli::commands::AlertsPanel::Rows(vec![crate::ipc::AlertBadge {
        fingerprint: "fp".to_string(),
        name: "Evil\x1b]52;c;aGk=\x07".to_string(),
        severity: "critical".to_string(),
        first_seen_unix: 1,
        last_seen_unix: 2,
    }]);
    let ags = agents();
    let rows = page(&input(&r, &snap, None, &ags, false));
    let ansi = crate::cli::commands::rows_to_ansi(&rows);
    assert!(ansi.contains("\x1b[1m"), "a heading is bold: {ansi:?}");
    assert!(
        ansi.contains("\x1b[31m") || ansi.contains("\x1b[38;"),
        "a Bad line carries a colour: {ansi:?}"
    );
    assert!(!ansi.contains("\x1b]"), "no raw OSC from outside: {ansi:?}");
    assert!(!ansi.contains('\x07'), "no raw BEL from outside: {ansi:?}");
}

/// The memory counts are a current count: they show in NOW.
#[test]
fn status_counts_memories_now() {
    let mut r = report();
    r.memory_breakdown.insert("knowledge".to_string(), 3);
    r.memory_breakdown.insert("incident".to_string(), 1);
    let snap = snapshot();
    let ags = agents();
    let texts = rows_text(&page(&input(&r, &snap, None, &ags, false)));
    assert!(
        texts.iter().any(|t| t.contains("4 memories")),
        "the memories are counted: {texts:?}"
    );
}

/// `rows_to_ansi` escapes a span's own text, whatever built the row: a raw
/// OSC in a span never reaches the terminal.
#[test]
fn rows_to_ansi_escapes_a_raw_span() {
    let row = crate::cli::commands::PageRow {
        line: ratatui::text::Line::from(vec![ratatui::text::Span::styled(
            "ls \x1b]52;c;aGk=\x07",
            ratatui::style::Style::default().fg(ratatui::style::Color::Red),
        )]),
        target: None,
    };
    let ansi = crate::cli::commands::rows_to_ansi(&[row]);
    assert!(ansi.starts_with("\x1b[31m"), "the span's colour: {ansi:?}");
    assert!(!ansi.contains("\x1b]"), "no raw OSC: {ansi:?}");
    assert!(!ansi.contains('\x07'), "no raw BEL: {ansi:?}");
}
