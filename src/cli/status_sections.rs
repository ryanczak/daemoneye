//! Section builders and renderers for `daemoneye status`, extracted from
//! `src/cli/status.rs` to keep `run_status` and every section helper concise.

use super::*;

use crate::ipc::{DaemonStatusReport, PROTOCOL_VERSION};

/// The daemon's version/protocol line and whether it mismatches this
/// client: `protocol == 0` means the daemon predates protocol versioning.
fn version_line(protocol: u32, version: &str) -> (String, bool) {
    if protocol == PROTOCOL_VERSION {
        (format!("daemoneye {version} · protocol {protocol}"), false)
    } else if protocol == 0 {
        (
            "daemon predates protocol versioning; restart it (daemoneye stop, then daemoneye daemon)"
                .to_string(),
            true,
        )
    } else {
        (
            format!(
                "daemon speaks protocol {protocol}, this client {PROTOCOL_VERSION}; \
                 restart the daemon (daemoneye stop, then daemoneye daemon)"
            ),
            true,
        )
    }
}

fn render_header_and_core_sections(tw: usize, s: &DaemonStatusReport) {
    let home = std::env::var("HOME").unwrap_or_default();
    let socket_disp = if !home.is_empty() && s.socket_path.starts_with(&home) {
        s.socket_path.replacen(&home, "~", 1)
    } else {
        s.socket_path.clone()
    };
    println!();
    println!(
        "  {}  {}{}{}  {}{}{}  {}",
        c_accent("DAEMONEYE"),
        c_key("pid "),
        c_val(&s.pid.to_string()),
        dsep(),
        c_key("uptime "),
        c_val(&fmt_uptime(s.uptime_secs)),
        dsep(),
        c_dim(&socket_disp),
    );
    println!();

    let mut runtime = Section::new("RUNTIME");
    runtime.kv(
        "model",
        format!("{}{}{}", c_dim(&s.provider), c_dim(" / "), c_val(&s.model)),
    );
    if let Some(line) = crate::daemon::restart::failure_record_line() {
        runtime.kv("restart", c_err(&line));
    }
    let (version_text, mismatch) = version_line(s.protocol, &s.version);
    let version_value = if mismatch {
        c_warn(&version_text)
    } else {
        c_val(&version_text)
    };
    runtime.kv("version", version_value);
    runtime.render(tw);

    let mut session_sec = Section::new("SESSION");
    session_sec.kv("active", c_num(&s.active_sessions.to_string()));
    let cmp_str = if s.compactions == 0 {
        c_dim("none")
    } else {
        format!(
            "{}{}{}",
            c_num(&s.compactions.to_string()),
            c_dim(" compactions  "),
            c_dim(&format!("({:.1}:1 ratio)", s.compaction_ratio))
        )
    };
    session_sec.kv(
        "turns",
        format!("{}{}{}", c_num(&s.total_turns.to_string()), dsep(), cmp_str),
    );
    let tokens_pct = if s.context_window_tokens > 0 {
        (s.active_prompt_tokens as f64 / s.context_window_tokens as f64 * 100.0) as u32
    } else {
        0
    };
    let pct_s = if tokens_pct > 80 {
        c_err(&format!("{}%", tokens_pct))
    } else if tokens_pct > 60 {
        c_warn(&format!("{}%", tokens_pct))
    } else {
        c_ok(&format!("{}%", tokens_pct))
    };
    session_sec.kv(
        "context",
        format!(
            "{} {} {} {}  {}",
            c_num(&s.active_prompt_tokens.to_string()),
            c_dim("/"),
            c_num(&s.context_window_tokens.to_string()),
            c_dim("tokens"),
            pct_s,
        ),
    );
    session_sec.render(tw);

    let mut exec = Section::new("EXECUTION");
    exec.kv(
        "foreground",
        format!(
            "{}{}{}",
            fmt_appr_denied(s.commands_fg_approved, s.commands_fg_denied),
            dsep(),
            fmt_ok_fail(s.commands_fg_succeeded, s.commands_fg_failed),
        ),
    );
    exec.kv(
        "background",
        format!(
            "{}{}{}",
            fmt_appr_denied(s.commands_bg_approved, s.commands_bg_denied),
            dsep(),
            fmt_ok_fail(s.commands_bg_succeeded, s.commands_bg_failed),
        ),
    );
    exec.kv(
        "scheduled",
        fmt_ok_fail(s.commands_sched_succeeded, s.commands_sched_failed),
    );
    exec.render(tw);
}

fn render_knowledge_and_ghosts_sections(tw: usize, s: &DaemonStatusReport) {
    let mut knowledge = Section::new("KNOWLEDGE");
    const KNOWN_CATS: &[&str] = &["knowledge", "session", "incident"];
    let mut cat_parts: Vec<String> = KNOWN_CATS
        .iter()
        .map(|cat| {
            let n = s.memory_breakdown.get(*cat).copied().unwrap_or(0);
            format!("{} {}", c_key(cat), c_num(&n.to_string()))
        })
        .collect();
    let mut extra: Vec<_> = s
        .memory_breakdown
        .iter()
        .filter(|(k, _)| !KNOWN_CATS.contains(&k.as_str()))
        .collect();
    extra.sort_by_key(|(k, _)| k.as_str());
    for (cat, n) in extra {
        cat_parts.push(format!("{} {}", c_key(cat), c_num(&n.to_string())));
    }
    knowledge.kv("namespaces", cat_parts.join(&dsep()));
    knowledge.kv(
        "ops",
        format!(
            "{}{}{}{}{}",
            c_num(&s.memories_created.to_string()),
            c_dim(" created"),
            dsep(),
            c_num(&s.memories_recalled.to_string()),
            c_dim(" recalled"),
        ),
    );
    if s.memories_deleted > 0 {
        knowledge.cont(format!(
            "{}{}",
            c_num(&s.memories_deleted.to_string()),
            c_dim(" deleted"),
        ));
    }
    knowledge.render(tw);

    let mut ghosts = Section::new("GHOST SHELLS");
    let active_s = if s.ghosts_active > 0 {
        c_warn(&format!("{} active", s.ghosts_active))
    } else {
        c_dim("0 active")
    };
    let failed_s = if s.ghosts_failed > 0 {
        c_err(&format!("{} failed", s.ghosts_failed))
    } else {
        c_dim("0 failed")
    };
    ghosts.kv(
        "activity",
        format!(
            "{}{}{}{}{}{}{}",
            active_s,
            dsep(),
            c_num(&s.ghosts_launched.to_string()),
            c_dim(" launched"),
            dsep(),
            c_ok(&format!("{} completed", s.ghosts_completed)),
            if s.ghosts_failed > 0 {
                format!("{}{}", dsep(), failed_s)
            } else {
                String::new()
            },
        ),
    );
    ghosts.render(tw);
}

fn render_agents_and_tooling_sections(tw: usize, s: &DaemonStatusReport) {
    let agents_defined = crate::agents::list_agents().unwrap_or_default();
    if !agents_defined.is_empty() || !s.active_agents.is_empty() {
        let mut agents = Section::new("AGENTS");
        let active_set: std::collections::HashSet<&str> =
            s.active_agents.iter().map(|(n, _)| n.as_str()).collect();
        for info in &agents_defined {
            let status = if active_set.contains(info.name.as_str()) {
                let job = s
                    .active_agents
                    .iter()
                    .find(|(n, _)| n == &info.name)
                    .map(|(_, j)| j.as_str())
                    .unwrap_or("running");
                format!("{}{}{}", c_warn("active"), c_dim("  "), c_dim(job))
            } else {
                c_dim("idle")
            };
            agents.kv(&info.name, status);
        }
        agents.render(tw);
    }

    let mut tooling = Section::new("TOOLING");
    tooling.kv(
        "runbooks",
        format!(
            "{}{}{}{}{}{}{}{}{}",
            c_num(&s.runbook_count.to_string()),
            c_dim(" stored"),
            dsep(),
            c_num(&s.runbooks_created.to_string()),
            c_dim(" created  "),
            c_num(&s.runbooks_executed.to_string()),
            c_dim(" executed  "),
            c_num(&s.runbooks_deleted.to_string()),
            c_dim(" deleted"),
        ),
    );
    tooling.cont(fmt_appr_denied(s.runbooks_approved, s.runbooks_denied));
    tooling.kv(
        "scripts",
        format!(
            "{}{}{}{}{}{}{}{}{}",
            c_num(&s.script_count.to_string()),
            c_dim(" stored"),
            dsep(),
            c_num(&s.scripts_created.to_string()),
            c_dim(" created  "),
            c_num(&s.scripts_executed.to_string()),
            c_dim(" executed  "),
            c_num(&s.scripts_deleted.to_string()),
            c_dim(" deleted"),
        ),
    );
    tooling.cont(fmt_appr_denied(s.scripts_approved, s.scripts_denied));
    tooling.kv(
        "schedules",
        format!(
            "{}{}{}{}{}{}{}{}{}",
            c_num(&s.schedule_count.to_string()),
            c_dim(" active"),
            dsep(),
            c_num(&s.schedules_created.to_string()),
            c_dim(" created  "),
            c_num(&s.schedules_executed.to_string()),
            c_dim(" executed  "),
            c_num(&s.schedules_deleted.to_string()),
            c_dim(" deleted"),
        ),
    );
    tooling.kv(
        "file edits",
        fmt_appr_denied(s.file_edits_approved, s.file_edits_denied),
    );
    tooling.render(tw);

    let mut webhooks = Section::new("WEBHOOKS");
    webhooks.kv("endpoint", c_dim(&s.webhook_url));
    let rejected_s = if s.webhooks_rejected > 0 {
        c_err(&format!("{} rejected", s.webhooks_rejected))
    } else {
        c_dim("0 rejected")
    };
    webhooks.kv(
        "traffic",
        format!(
            "{}{}{}",
            c_num(&s.webhooks_received.to_string()),
            c_dim(" received"),
            if s.webhooks_rejected > 0 {
                format!("{}{}", dsep(), rejected_s)
            } else {
                String::new()
            },
        ),
    );
    webhooks.render(tw);

    let mut redact_sorted: Vec<_> = s.redaction_counts.iter().collect();
    redact_sorted.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let nonzero: Vec<_> = redact_sorted.iter().filter(|(_, n)| **n > 0).collect();
    if !nonzero.is_empty() {
        let mut redactions = Section::new("REDACTIONS");
        let parts: Vec<String> = nonzero
            .iter()
            .map(|(t, n)| format!("{} {}", c_key(t), c_num(&n.to_string())))
            .collect();
        redactions.kv("counts", parts.join(&dsep()));
        redactions.render(tw);
    }
}

fn render_limits_and_cost_sections(tw: usize, s: &DaemonStatusReport) {
    let mut lims = Section::new("LIMITS");
    lims.kv(
        "batch / turn",
        format!(
            "{} {} {}",
            fmt_unlimited_u32(s.limits.per_tool_batch),
            c_dim("/"),
            fmt_unlimited_u32(s.limits.total_tool_calls_per_turn),
        ),
    );
    lims.kv(
        "result chars",
        fmt_unlimited_usize(s.limits.tool_result_chars),
    );
    lims.kv("max turns", fmt_unlimited_usize(s.limits.max_turns));
    lims.kv(
        "session tools",
        fmt_unlimited_usize(s.limits.max_tool_calls_per_session),
    );
    if !s.limits.per_tool_overrides.is_empty() {
        let ovr: Vec<String> = s
            .limits
            .per_tool_overrides
            .iter()
            .map(|(t, c)| format!("{} {}", c_key(t), fmt_unlimited_u32(*c)))
            .collect();
        lims.kv("overrides", ovr.join(&dsep()));
    }
    lims.render(tw);

    if s.daemon_total_cost_today_usd > 0.0 || s.daemon_cost_cap_usd > 0.0 {
        let mut cost = Section::new("COST TODAY");
        cost.kv(
            "total",
            c_warn(&format!("${:.4}", s.daemon_total_cost_today_usd)),
        );
        if s.daemon_cost_cap_usd > 0.0 {
            cost.kv(
                "cap",
                cap_line(s.daemon_spend_today_usd, s.daemon_cost_cap_usd),
            );
        }
        if !s.daemon_cost_by_provider.is_empty() {
            let parts: Vec<String> = s
                .daemon_cost_by_provider
                .iter()
                .map(|(p, c)| format!("{} {}", c_key(p), c_warn(&format!("${:.4}", c))))
                .collect();
            cost.kv("by provider", parts.join(&dsep()));
        }
        if !s.daemon_cost_by_agent.is_empty() {
            let parts: Vec<String> = s
                .daemon_cost_by_agent
                .iter()
                .map(|(a, c)| format!("{} {}", c_key(a), c_warn(&format!("${:.4}", c))))
                .collect();
            cost.kv("by agent", parts.join(&dsep()));
        }
        cost.render(tw);
    }
}

/// The MCP section (M44 04b): one count line over the server states, then a
/// detail line per restarting or invalid server. Empty for no servers.
pub(super) fn mcp_section(s: &[crate::ipc::McpServerInfo]) -> Option<Section> {
    if s.is_empty() {
        return None;
    }
    let count = |state: &str| s.iter().filter(|m| m.state == state).count();
    let mut parts: Vec<String> = Vec::new();
    let mut push = |n: usize, label: &str| {
        if n > 0 {
            parts.push(format!("{} {}", c_num(&n.to_string()), label));
        }
    };
    push(count("connected"), "connected");
    push(count("restarting"), "restarting");
    push(count("invalid"), "invalid");
    push(count("disabled"), "disabled");
    let mut section = Section::new("MCP");
    section.kv("servers", parts.join(&dsep()));
    for m in s {
        if m.state == "restarting" || m.state == "invalid" {
            section.cont(format!("{}: {}", m.name, m.detail));
        }
    }
    Some(section)
}

pub(super) async fn query_and_render_sandbox_section(tw: usize) {
    let sbx_conn = connect().await.ok();
    if let Some(stream) = sbx_conn {
        let (srx, mut stx) = stream.into_split();
        let mut srx = BufReader::new(srx);
        if let Ok(Response::ContainerStatus { report }) =
            match send_request(&mut stx, Request::ContainerStatus).await {
                Ok(()) => recv(&mut srx).await,
                Err(e) => Err(e),
            }
        {
            sandbox_section(&report).render(tw);
        }
    }
}

pub(super) async fn render_daemon_status(resp: Response) -> bool {
    let tw = terminal_width();
    let Response::DaemonStatus(s) = resp else {
        return false;
    };
    render_header_and_core_sections(tw, &s);
    if let Some(section) = mcp_section(&s.mcp) {
        section.render(tw);
    }
    render_knowledge_and_ghosts_sections(tw, &s);
    render_agents_and_tooling_sections(tw, &s);
    render_limits_and_cost_sections(tw, &s);
    query_and_render_sandbox_section(tw).await;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_version_line_names_a_mismatch() {
        let (matching, mismatch) = version_line(PROTOCOL_VERSION, "2.14.0");
        assert!(!mismatch, "the current protocol is not a mismatch");
        assert_eq!(
            matching, "daemoneye 2.14.0 · protocol 1",
            "the matching case names the version and the protocol"
        );
        let (pre, pre_mismatch) = version_line(0, "2.14.0");
        assert!(
            pre_mismatch,
            "a daemon from before versioning is a mismatch worth flagging"
        );
        assert_eq!(
            pre,
            "daemon predates protocol versioning; restart it (daemoneye stop, then daemoneye daemon)",
            "the pre-versioning case says what to do"
        );
        let (other, other_mismatch) = version_line(7, "2.14.0");
        assert!(other_mismatch, "a different protocol is a mismatch");
        assert!(
            other.contains("protocol 7") && other.contains("this client 1"),
            "names both protocols: {other}"
        );
        assert!(
            other.contains("daemoneye stop"),
            "says how to restart: {other}"
        );
    }
}

#[cfg(test)]
mod mcp_tests {
    use super::*;

    fn server(name: &str, state: &str, detail: &str) -> crate::ipc::McpServerInfo {
        crate::ipc::McpServerInfo {
            name: name.to_string(),
            transport: "stdio".to_string(),
            state: state.to_string(),
            detail: detail.to_string(),
            tools: Vec::new(),
        }
    }

    fn plain(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for c in chars.by_ref() {
                    if c == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn status_mcp_line_counts_by_state() {
        let s = vec![
            server("a", "connected", "pid 1"),
            server("b", "connected", "http"),
            server("c", "restarting", "attempt 3: connect timed out after 120s"),
            server("d", "invalid", "[mcp.servers.d] http transport needs a url"),
            server("e", "disabled", ""),
        ];
        let section = mcp_section(&s).expect("a non-empty list renders a section");
        let kv_values = |key: &str| -> Vec<String> {
            section
                .rows
                .iter()
                .filter_map(|r| match r {
                    Row::KV(k, v) if k == key => Some(v.clone()),
                    _ => None,
                })
                .collect()
        };
        let servers = &plain(&kv_values("servers")[0]);
        assert!(
            servers.contains("2 connected"),
            "the count line counts each state: {servers}"
        );
        assert!(
            servers.contains("1 restarting") && servers.contains("1 invalid"),
            "the count line counts restarting and invalid: {servers}"
        );
        assert!(
            servers.contains("1 disabled"),
            "the count line counts disabled: {servers}"
        );
        assert!(!servers.contains("0 "), "no zero counts appear: {servers}");
        let conts: Vec<&String> = section
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Cont(text) => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(
            conts.len(),
            2,
            "one detail line per restarting or invalid server: {conts:?}"
        );
        assert!(conts[0].contains("c: attempt 3"));
        assert!(conts[1].contains("d: [mcp.servers.d]"));
    }

    #[test]
    fn status_mcp_line_leaves_out_zero_counts() {
        let s = vec![server("a", "connected", "pid 1")];
        let section = mcp_section(&s).expect("a non-empty list renders a section");
        let servers = section
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::KV(k, v) if k == "servers" => Some(v.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let text = &servers[0];
        let text = plain(text);
        assert!(
            text.contains("1 connected"),
            "no zero counts appear: {text}"
        );
        assert!(!text.contains("0 "), "no zero counts appear: {text}");
        assert!(
            !section.rows.iter().any(|r| matches!(r, Row::Cont(_))),
            "no detail lines without a restarting or invalid server"
        );
    }

    #[test]
    fn status_mcp_line_renders_nothing_when_empty() {
        assert!(
            mcp_section(&[]).is_none(),
            "an empty list renders no section"
        );
    }
}
