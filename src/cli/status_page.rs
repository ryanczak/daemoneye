//! `daemoneye status`'s page (M52 09e): one input struct turned into
//! `Vec<PageRow>` out of `top`'s pieces — its header row, its heading,
//! indent and tone helpers and its slot builders — so the two commands
//! share one look and one rendering code. Problems first, zero counters
//! hidden, the lifetime counters under `--all`.

use ratatui::text::{Line, Span};

use crate::cli::commands::{
    ChatsPanel, PageRow, Section, Tone, attention, factory, header, heading, indent, one_line,
    plain, shown, spend, tone_line,
};
use crate::cli::palette::Palette;
use crate::cli::status_bar::fit_slots;
use crate::cli::status_bar::words::{TwoFormPart, clip_to_width};
use crate::cli::status_glyphs::GlyphSet;
use crate::ipc::{ContainerStatusReport, DaemonStatusReport, PROTOCOL_VERSION};

/// The facts one `status` page is built from: the daemon's report, `top`'s
/// snapshot taken the way `top --once` takes it, the sandbox report when the
/// daemon answered, the defined agents, `--all`, and the frame's glyphs,
/// palette and width.
pub(crate) struct StatusPage<'a> {
    pub(crate) report: &'a DaemonStatusReport,
    pub(crate) snapshot: &'a crate::cli::commands::TopSnapshot,
    pub(crate) sandbox: Option<&'a ContainerStatusReport>,
    pub(crate) agents: &'a [crate::agents::AgentInfo],
    pub(crate) all: bool,
    pub(crate) g: &'static GlyphSet,
    pub(crate) palette: &'a Palette,
    pub(crate) width: u16,
}

/// The page: `top`'s header row, then the sections in order — `NEEDS YOU`
/// (`top`'s items, then status's own problems), `DAEMON`, `NOW`, `FACTORY`, `SPEND`,
/// and under `--all` `LIFETIME`, `REDACTIONS`, `LIMITS`, `AGENTS` and
/// `COST`. A section with nothing to show is left out.
pub(crate) fn page(input: &StatusPage) -> Vec<PageRow> {
    let item_w = input.width.saturating_sub(2);
    let mut rows = vec![PageRow {
        line: header(input.snapshot, input.g, input.width),
        target: None,
    }];

    let now_unix = input.snapshot.taken_at.timestamp().max(0) as u64;
    let mut problems: Vec<PageRow> = attention(input.snapshot, input.g, now_unix, item_w)
        .into_iter()
        .map(|item| shown(item, input.palette))
        .collect();
    problems.extend(own_problems(input, item_w));
    if !problems.is_empty() {
        rows.push(heading(Section::NeedsYou, None));
        rows.extend(problems);
    }

    section(&mut rows, "DAEMON", daemon_rows(input.report, item_w));
    section(&mut rows, "NOW", now_rows(input, item_w));

    let projects = factory(&input.snapshot.factory, now_unix, item_w);
    if !projects.is_empty() {
        rows.push(heading(Section::Factory, None));
        rows.extend(projects.into_iter().map(|item| shown(item, input.palette)));
    }

    let spend_rows: Vec<PageRow> = spend(
        &input.snapshot.spend,
        &input.snapshot.budget,
        input.g,
        item_w,
    )
    .into_iter()
    .map(|item| shown(item, input.palette))
    .collect();
    if !spend_rows.is_empty() {
        rows.push(heading(Section::Spend, None));
        rows.extend(spend_rows);
    }

    if input.all {
        section(&mut rows, "LIFETIME", lifetime_rows(input.report, item_w));
        section(
            &mut rows,
            "REDACTIONS",
            redaction_rows(input.report, item_w),
        );
        section(&mut rows, "LIMITS", limit_rows(input.report, item_w));
        section(
            &mut rows,
            "AGENTS",
            agent_rows(input.report, input.agents, item_w),
        );
        section(&mut rows, "COST", cost_rows(input.report, item_w));
    }
    rows
}

/// One bold-labelled section: its heading, then each row indented. Left out
/// when it has nothing to show.
fn section(rows: &mut Vec<PageRow>, label: &str, items: Vec<Line<'static>>) {
    if items.is_empty() {
        return;
    }
    rows.push(heading(Section::Working, Some(label)));
    rows.extend(items.into_iter().map(|line| PageRow {
        line: indent(line),
        target: None,
    }));
}

/// The problems only `status` sees: a version or protocol mismatch, each MCP
/// server restarting or invalid, and a sandbox that is on but unusable.
/// `top`'s items come before these in the section.
fn own_problems(input: &StatusPage, width: u16) -> Vec<PageRow> {
    let mut rows = Vec::new();
    let r = input.report;
    if r.protocol != PROTOCOL_VERSION {
        let text = if r.protocol == 0 {
            "daemon predates protocol versioning; restart it (daemoneye stop, then daemoneye daemon)"
                .to_string()
        } else {
            format!(
                "daemon speaks protocol {}, this client {PROTOCOL_VERSION}; \
                 restart the daemon (daemoneye stop, then daemoneye daemon)",
                r.protocol
            )
        };
        rows.push(problem(text, Tone::Bad, width, input.palette));
    } else if r.version != env!("CARGO_PKG_VERSION") {
        rows.push(problem(
            format!(
                "daemon is {}, this client {}; restart the daemon (daemoneye restart)",
                r.version,
                env!("CARGO_PKG_VERSION")
            ),
            Tone::Warn,
            width,
            input.palette,
        ));
    }
    for m in &r.mcp {
        if m.state == "restarting" || m.state == "invalid" {
            let detail = if m.detail.is_empty() {
                m.state.clone()
            } else {
                m.detail.clone()
            };
            rows.push(problem(
                format!("{}: {}", m.name, detail),
                Tone::Warn,
                width,
                input.palette,
            ));
        }
    }
    if let Some(sbx) = input.sandbox
        && sbx.enabled
        && !sbx.runtime_ok
    {
        rows.push(problem(
            format!("sandbox unavailable: {}", sbx.runtime_detail),
            Tone::Warn,
            width,
            input.palette,
        ));
    }
    rows
}

/// One problem row: one line, clipped, in its tone.
fn problem(text: String, tone: Tone, width: u16, palette: &Palette) -> PageRow {
    let text = clip_to_width(&one_line(&text), width.max(1) as usize);
    PageRow {
        line: tone_line(indent(Line::from(Span::raw(text))), tone, palette),
        target: None,
    }
}

/// A plain one-line row clipped to `width`.
fn plain_line(text: String, width: u16) -> Line<'static> {
    Line::from(Span::raw(clip_to_width(
        &one_line(&text),
        width.max(1) as usize,
    )))
}

/// The daemon's identity: its version and protocol, its pid, its socket (at
/// `~` for HOME) and its webhook endpoint when one is set.
fn daemon_rows(r: &DaemonStatusReport, width: u16) -> Vec<Line<'static>> {
    let mut rows = vec![
        plain_line(
            format!("version {} · protocol {}", r.version, r.protocol),
            width,
        ),
        plain_line(format!("pid {}", r.pid), width),
    ];
    let home = std::env::var("HOME").unwrap_or_default();
    let socket = if !home.is_empty() && r.socket_path.starts_with(&home) {
        r.socket_path.replacen(&home, "~", 1)
    } else {
        r.socket_path.clone()
    };
    rows.push(plain_line(socket, width));
    if !r.webhook_url.is_empty() {
        rows.push(plain_line(format!("webhook {}", r.webhook_url), width));
    }
    rows
}

/// The `NOW` line: the current counts that are not zero — sessions, chats
/// attached, the context window, active ghosts, connected MCP servers,
/// schedules, runbooks, scripts and running sandboxes — built as slots and
/// fitted like `top`'s lines, so a narrow terminal drops the least important
/// count first. No counts, no section.
fn now_rows(input: &StatusPage, width: u16) -> Vec<Line<'static>> {
    let r = input.report;
    let mut slots: Vec<Vec<TwoFormPart>> = Vec::new();
    // The ranks drop lowest first: the sessions and the context outlast the
    // script and sandbox counts on a narrow terminal.
    if r.active_sessions > 0 {
        slots.push(vec![plain(plural(r.active_sessions, "session"), 11)]);
    }
    if r.context_window_tokens > 0 {
        let pct = (r.active_prompt_tokens as f64 / r.context_window_tokens as f64 * 100.0) as u32;
        slots.push(vec![plain(
            format!(
                "ctx {}/{} {pct}%",
                r.active_prompt_tokens, r.context_window_tokens
            ),
            10,
        )]);
    }
    let attached = match &input.snapshot.chats {
        ChatsPanel::Rows(rows) => rows.iter().filter(|c| c.attached).count(),
        ChatsPanel::DaemonDown => 0,
    };
    if attached > 0 {
        slots.push(vec![plain(plural(attached, "attached chat"), 9)]);
    }
    if r.ghosts_active > 0 {
        slots.push(vec![plain(plural(r.ghosts_active, "active ghost"), 8)]);
    }
    let connected = r.mcp.iter().filter(|m| m.state == "connected").count();
    if connected > 0 {
        slots.push(vec![plain(plural(connected, "mcp server"), 7)]);
    }
    if r.schedule_count > 0 {
        slots.push(vec![plain(plural(r.schedule_count, "schedule"), 6)]);
    }
    if r.runbook_count > 0 {
        slots.push(vec![plain(plural(r.runbook_count, "runbook"), 5)]);
    }
    if r.script_count > 0 {
        slots.push(vec![plain(plural(r.script_count, "script"), 4)]);
    }
    let memories: usize = r.memory_breakdown.values().sum();
    if memories > 0 {
        let word = if memories == 1 { "memory" } else { "memories" };
        slots.push(vec![plain(format!("{memories} {word}"), 2)]);
    }
    if let Some(sbx) = input.sandbox {
        let running = sbx
            .containers
            .iter()
            .filter(|c| c.state == "running")
            .count();
        if running > 0 {
            slots.push(vec![plain(plural(running, "running sandbox"), 3)]);
        }
    }
    if slots.is_empty() {
        return Vec::new();
    }
    vec![fit_slots(slots, width)]
}

/// The lifetime families under `--all`: one line per family with a nonzero
/// counter. A family whose counters are all zero is left out.
fn lifetime_rows(r: &DaemonStatusReport, width: u16) -> Vec<Line<'static>> {
    let families: Vec<(&str, Vec<(usize, &str)>)> = vec![
        (
            "foreground",
            vec![
                (r.commands_fg_approved, "approved"),
                (r.commands_fg_denied, "denied"),
                (r.commands_fg_succeeded, "ok"),
                (r.commands_fg_failed, "failed"),
            ],
        ),
        (
            "background",
            vec![
                (r.commands_bg_approved, "approved"),
                (r.commands_bg_denied, "denied"),
                (r.commands_bg_succeeded, "ok"),
                (r.commands_bg_failed, "failed"),
            ],
        ),
        (
            "scheduled",
            vec![
                (r.commands_sched_succeeded, "ok"),
                (r.commands_sched_failed, "failed"),
            ],
        ),
        (
            "ghosts",
            vec![
                (r.ghosts_launched, "launched"),
                (r.ghosts_completed, "completed"),
                (r.ghosts_failed, "failed"),
            ],
        ),
        (
            "webhooks",
            vec![
                (r.webhooks_received, "received"),
                (r.webhooks_rejected, "rejected"),
            ],
        ),
        (
            "runbooks",
            vec![
                (r.runbooks_created, "created"),
                (r.runbooks_executed, "executed"),
                (r.runbooks_deleted, "deleted"),
                (r.runbooks_approved, "approved"),
                (r.runbooks_denied, "denied"),
            ],
        ),
        (
            "scripts",
            vec![
                (r.scripts_created, "created"),
                (r.scripts_executed, "executed"),
                (r.scripts_deleted, "deleted"),
                (r.scripts_approved, "approved"),
                (r.scripts_denied, "denied"),
            ],
        ),
        (
            "schedules",
            vec![
                (r.schedules_created, "created"),
                (r.schedules_executed, "executed"),
                (r.schedules_deleted, "deleted"),
            ],
        ),
        (
            "memories",
            vec![
                (r.memories_created, "created"),
                (r.memories_recalled, "recalled"),
                (r.memories_deleted, "deleted"),
            ],
        ),
        (
            "file edits",
            vec![
                (r.file_edits_approved, "approved"),
                (r.file_edits_denied, "denied"),
            ],
        ),
        (
            "session",
            vec![(r.total_turns, "turns"), (r.compactions, "compactions")],
        ),
    ];
    families
        .iter()
        .filter_map(|(name, counters)| {
            let parts: Vec<String> = counters
                .iter()
                .filter(|(n, _)| *n > 0)
                .map(|(n, w)| format!("{n} {w}"))
                .collect();
            (!parts.is_empty()).then(|| plain_line(format!("{name}  {}", parts.join(" · ")), width))
        })
        .collect()
}

/// The nonzero redaction counts, largest first.
fn redaction_rows(r: &DaemonStatusReport, width: u16) -> Vec<Line<'static>> {
    let mut counts: Vec<(&String, &usize)> = r.redaction_counts.iter().collect();
    counts.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let parts: Vec<String> = counts
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(t, n)| format!("{t} {n}"))
        .collect();
    if parts.is_empty() {
        Vec::new()
    } else {
        vec![plain_line(parts.join(" · "), width)]
    }
}

/// The effective limits.
fn limit_rows(r: &DaemonStatusReport, width: u16) -> Vec<Line<'static>> {
    let lim = &r.limits;
    let un_u32 = |v: u32| {
        if v == 0 {
            "unlimited".to_string()
        } else {
            v.to_string()
        }
    };
    let un_usize = |v: usize| {
        if v == 0 {
            "unlimited".to_string()
        } else {
            v.to_string()
        }
    };
    let mut rows = vec![
        plain_line(
            format!(
                "batch / turn  {} / {}",
                un_u32(lim.per_tool_batch),
                un_u32(lim.total_tool_calls_per_turn)
            ),
            width,
        ),
        plain_line(
            format!("result chars  {}", un_usize(lim.tool_result_chars)),
            width,
        ),
        plain_line(format!("max turns  {}", un_usize(lim.max_turns)), width),
        plain_line(
            format!(
                "session tools  {}",
                un_usize(lim.max_tool_calls_per_session)
            ),
            width,
        ),
    ];
    if !lim.per_tool_overrides.is_empty() {
        let parts: Vec<String> = lim
            .per_tool_overrides
            .iter()
            .map(|(t, c)| format!("{t} {}", un_u32(*c)))
            .collect();
        rows.push(plain_line(
            format!("overrides  {}", parts.join(" · ")),
            width,
        ));
    }
    rows
}

/// Each defined agent, active or idle.
fn agent_rows(
    r: &DaemonStatusReport,
    agents: &[crate::agents::AgentInfo],
    width: u16,
) -> Vec<Line<'static>> {
    agents
        .iter()
        .map(|info| {
            let status = match r.active_agents.iter().find(|(n, _)| n == &info.name) {
                Some((_, job)) => format!("active  {job}"),
                None => "idle".to_string(),
            };
            plain_line(format!("{}  {}", info.name, status), width)
        })
        .collect()
}

/// Today's daemon cost: the total, then by provider and by agent, when
/// there is any.
fn cost_rows(r: &DaemonStatusReport, width: u16) -> Vec<Line<'static>> {
    if r.daemon_total_cost_today_usd <= 0.0
        && r.daemon_cost_by_provider.is_empty()
        && r.daemon_cost_by_agent.is_empty()
    {
        return Vec::new();
    }
    let mut rows = vec![plain_line(
        format!("today  ${:.4}", r.daemon_total_cost_today_usd),
        width,
    )];
    if !r.daemon_cost_by_provider.is_empty() {
        let parts: Vec<String> = r
            .daemon_cost_by_provider
            .iter()
            .map(|(p, c)| format!("{p} ${c:.4}"))
            .collect();
        rows.push(plain_line(
            format!("by provider  {}", parts.join(" · ")),
            width,
        ));
    }
    if !r.daemon_cost_by_agent.is_empty() {
        let parts: Vec<String> = r
            .daemon_cost_by_agent
            .iter()
            .map(|(a, c)| format!("{a} ${c:.4}"))
            .collect();
        rows.push(plain_line(
            format!("by agent  {}", parts.join(" · ")),
            width,
        ));
    }
    rows
}

/// A count and its pluralised word: `2 sessions`, `1 session`.
fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("{n} {word}")
    } else {
        format!("{n} {word}s")
    }
}

#[cfg(test)]
#[path = "status_page_tests.rs"]
mod tests;
