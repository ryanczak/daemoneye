//! The status bar's glyph dialects (M37 phase 02a): one slot table per
//! dialect — `EMOJI` (the default), `SYMBOLS`, `ASCII` — sharing one field
//! per slot. No glyph contains U+FE0F or U+FE0E. The working state's `⏱`
//! mark went with phase 09's words.

/// A glyph dialect's slot table: one field per glyph the bar can lead a
/// segment with. No glyph contains U+FE0F or U+FE0E.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlyphSet {
    pub idle: &'static str,
    pub working: &'static str,
    pub awaiting_approval: &'static str,
    pub daemon_down: &'static str,
    pub reconnecting: &'static str,
    pub alert_critical: &'static str,
    pub alert_warning: &'static str,
    pub alert_info: &'static str,
    pub alert_unknown: &'static str,
    /// The resolve flash shown for ten seconds after an alert leaves the
    /// snapshot.
    pub alert_resolved: &'static str,
    pub context_empty: &'static str,
    pub context_1: &'static str,
    pub context_2: &'static str,
    pub context_3: &'static str,
    pub context_full: &'static str,
    pub context_growth: &'static str,
    pub cost: &'static str,
    pub cost_burn: &'static str,
    pub turn: &'static str,
    pub throughput_fast: &'static str,
    pub throughput_slow: &'static str,
    pub background: &'static str,
    /// The mark that leads each running background command's line under
    /// the spinner row (`cli::background_lines`).
    pub background_line: &'static str,
    pub ghosts: &'static str,
    /// The factory's unfinished runs.
    pub factories: &'static str,
    pub tools: &'static str,
    pub shells: &'static str,
    /// The live sandbox shells the session or the user owns (05c).
    pub sandboxes: &'static str,
    pub vendor_anthropic: &'static str,
    pub vendor_openai: &'static str,
    pub vendor_gemini: &'static str,
    /// The local (non-cloud) mark; a dialect without one shows the name bare.
    pub vendor_local: &'static str,
    pub session: &'static str,
    /// The dirty mark beside a saved session's name.
    pub session_dirty: &'static str,
    /// The grants segment: the lead glyph, then one glyph per grant kind and
    /// the "every one" mark.
    pub grants: &'static str,
    pub grant_sudo: &'static str,
    pub grant_scripts: &'static str,
    pub grant_runbooks: &'static str,
    pub grant_files: &'static str,
    pub grant_schedules: &'static str,
    pub grant_agents: &'static str,
    pub grant_deletes: &'static str,
    pub grant_hosts: &'static str,
    /// The "every one" mark after a kind whose grant covers the whole class.
    pub grant_all: &'static str,
    /// The commands-gate grant (an `allow` from the session or the config).
    pub grant_cmds: &'static str,
    /// A job-history run that finished complete.
    pub job_ok: &'static str,
    /// A job-history run that hard-failed or ran out of budget.
    pub job_failed: &'static str,
    /// A job-history run that was cancelled.
    pub job_cancelled: &'static str,
    /// A job-history run still going.
    pub job_running: &'static str,
    /// A job-history run whose process is gone.
    pub job_dead: &'static str,
    /// The spend sparkline's cells, lowest to highest.
    pub spark: [&'static str; 8],
}

/// The emoji dialect: the default.
pub static EMOJI: GlyphSet = GlyphSet {
    idle: "💤",
    working: "🧠",
    awaiting_approval: "✋",
    daemon_down: "💀",
    reconnecting: "📡",
    alert_critical: "🔥",
    alert_warning: "⚠",
    alert_info: "⚠",
    alert_unknown: "❔",
    alert_resolved: "🧯",
    context_empty: "🌑",
    context_1: "🌒",
    context_2: "🌓",
    context_3: "🌔",
    context_full: "🌕",
    context_growth: "📈",
    cost: "💰",
    cost_burn: "💸",
    turn: "🔄",
    throughput_fast: "🐇",
    throughput_slow: "🐢",
    background: "⏳",
    background_line: "⛭",
    ghosts: "👻",
    factories: "🏭",
    tools: "🔧",
    shells: "🐚",
    sandboxes: "📦",
    vendor_anthropic: "⟡",
    vendor_openai: "◎",
    vendor_gemini: "♊",
    vendor_local: "🦙",
    session: "📌",
    session_dirty: "✎",
    grants: "🔒",
    grant_sudo: "🔑",
    grant_scripts: "📜",
    grant_runbooks: "📖",
    grant_files: "📄",
    grant_schedules: "📅",
    grant_agents: "🤖",
    grant_deletes: "🗑",
    grant_hosts: "🌐",
    grant_all: "∗",
    grant_cmds: "💻",
    job_ok: "✅",
    job_failed: "❌",
    job_cancelled: "🚫",
    job_running: "🏃",
    job_dead: "💀",
    spark: ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"],
};

/// The symbols dialect.
pub static SYMBOLS: GlyphSet = GlyphSet {
    idle: "○",
    working: "◐",
    awaiting_approval: "⏸",
    daemon_down: "✖",
    reconnecting: "⟳",
    alert_critical: "●",
    alert_warning: "●",
    alert_info: "●",
    alert_unknown: "●",
    alert_resolved: "✓",
    context_empty: "◔",
    context_1: "◑",
    context_2: "◕",
    context_3: "●",
    context_full: "●",
    context_growth: "↗",
    cost: "$",
    cost_burn: "$/h",
    turn: "↻",
    throughput_fast: "»",
    throughput_slow: "›",
    background: "⧖",
    background_line: "⛭",
    ghosts: "◆",
    factories: "▥",
    tools: "⚒",
    shells: "⌨",
    sandboxes: "⊡",
    vendor_anthropic: "⟡",
    vendor_openai: "◎",
    vendor_gemini: "♊",
    vendor_local: "",
    session: "▣",
    session_dirty: "✎",
    grants: "⚡",
    grant_sudo: "#",
    grant_scripts: "§",
    grant_runbooks: "¶",
    grant_files: "▤",
    grant_schedules: "◷",
    grant_agents: "⚉",
    grant_deletes: "⌫",
    grant_hosts: "⌂",
    grant_all: "∗",
    grant_cmds: "▸",
    job_ok: "✓",
    job_failed: "✗",
    job_cancelled: "⊘",
    job_running: "▶",
    job_dead: "†",
    spark: ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"],
};

/// The ascii dialect, forced when the locale is not UTF-8.
pub static ASCII: GlyphSet = GlyphSet {
    idle: "-",
    working: "*",
    awaiting_approval: "?",
    daemon_down: "X",
    reconnecting: "~",
    alert_critical: "!!",
    alert_warning: "!",
    alert_info: "i",
    alert_unknown: "?",
    alert_resolved: "✓",
    context_empty: "ctx",
    context_1: "ctx",
    context_2: "ctx",
    context_3: "ctx",
    context_full: "ctx",
    context_growth: "",
    cost: "$",
    cost_burn: "$/h",
    turn: "t",
    throughput_fast: "t/s",
    throughput_slow: "t/s",
    background: "bg",
    background_line: "bg:",
    ghosts: "gh",
    factories: "fa",
    tools: "tl",
    shells: "sh",
    sandboxes: "sb",
    vendor_anthropic: "",
    vendor_openai: "",
    vendor_gemini: "",
    vendor_local: "",
    session: "@",
    session_dirty: "*",
    grants: "A",
    grant_sudo: "#",
    grant_scripts: "s",
    grant_runbooks: "r",
    grant_files: "f",
    grant_schedules: "c",
    grant_agents: "g",
    grant_deletes: "d",
    grant_hosts: "h",
    grant_all: "*",
    grant_cmds: "x",
    job_ok: "+",
    job_failed: "x",
    job_cancelled: "-",
    job_running: ">",
    job_dead: "!",
    spark: ["_", ".", "-", ":", "=", "+", "*", "#"],
};

/// A one-line sample of `g`'s glyphs, for `doctor` — the user sees what their
/// terminal does with the set before they rely on it. The five history
/// marks and the sparkline cells ride along (M52 09c2), so `top`'s jobs and
/// spend rows read before the user relies on them too.
pub fn glyph_sample(g: &GlyphSet) -> String {
    let mut marks = vec![
        g.idle,
        g.working,
        g.awaiting_approval,
        g.daemon_down,
        g.reconnecting,
        g.alert_critical,
        g.alert_warning,
        g.alert_info,
        g.context_empty,
        g.context_full,
        g.cost,
        g.turn,
        g.background,
        g.background_line,
        g.ghosts,
        g.factories,
        g.tools,
        g.shells,
        g.sandboxes,
        g.session,
        g.grants,
        g.grant_sudo,
        g.grant_scripts,
        g.grant_runbooks,
        g.grant_files,
        g.grant_schedules,
        g.grant_agents,
        g.grant_deletes,
        g.grant_hosts,
        g.grant_all,
        g.grant_cmds,
        g.job_ok,
        g.job_failed,
        g.job_cancelled,
        g.job_running,
        g.job_dead,
    ];
    marks.extend(g.spark);
    marks.join(" ")
}

/// The dialect names `[chat] glyphs` accepts, in the order the load error
/// names them.
pub const GLYPH_DIALECTS: [&str; 3] = ["emoji", "symbols", "ascii"];

/// The set a config name resolves to. `None` for a name that is not one of
/// the three dialects — the config load turns that into an error.
pub fn glyph_set_by_name(name: &str) -> Option<&'static GlyphSet> {
    match name {
        "emoji" => Some(&EMOJI),
        "symbols" => Some(&SYMBOLS),
        "ascii" => Some(&ASCII),
        _ => None,
    }
}

/// The set a [`crate::config::types::GlyphDialect`] resolves to.
pub fn glyph_set_for(dialect: crate::config::types::GlyphDialect) -> &'static GlyphSet {
    match dialect {
        crate::config::types::GlyphDialect::Emoji => &EMOJI,
        crate::config::types::GlyphDialect::Symbols => &SYMBOLS,
        crate::config::types::GlyphDialect::Ascii => &ASCII,
    }
}

/// The dialect's name, for doctor and the config error paths.
pub fn glyph_set_name(g: &GlyphSet) -> &'static str {
    if std::ptr::eq(g, &EMOJI) {
        "emoji"
    } else if std::ptr::eq(g, &SYMBOLS) {
        "symbols"
    } else {
        "ascii"
    }
}

#[cfg(test)]
mod tests {
    use super::{ASCII, EMOJI, GlyphSet, SYMBOLS};

    /// The job-history marks and the sparkline cells (M52 09c1) exist in
    /// every dialect, and the ASCII dialect's are pure ASCII — a terminal
    /// without UTF-8 must still draw a job's history and the spend line.
    #[test]
    fn every_dialect_has_the_history_and_spark_glyphs() {
        let sets: [(&str, &GlyphSet); 3] =
            [("emoji", &EMOJI), ("symbols", &SYMBOLS), ("ascii", &ASCII)];
        for (name, g) in sets {
            for mark in [
                g.job_ok,
                g.job_failed,
                g.job_cancelled,
                g.job_running,
                g.job_dead,
            ] {
                assert!(!mark.is_empty(), "the {name} dialect lacks a history mark");
            }
            for cell in g.spark {
                assert!(!cell.is_empty(), "the {name} dialect lacks a spark cell");
            }
            // No job mark or spark cell carries a variation selector
            // (U+FE0F), as the other slots' test in status_bar_tests pins.
            for mark in [
                g.job_ok,
                g.job_failed,
                g.job_cancelled,
                g.job_running,
                g.job_dead,
            ]
            .into_iter()
            .chain(g.spark)
            {
                assert!(
                    !mark.contains('\u{fe0f}') && !mark.contains('\u{fe0e}'),
                    "a history or spark glyph in the {name} dialect carries a variation selector: {mark:?}"
                );
            }
        }
        for mark in [
            ASCII.job_ok,
            ASCII.job_failed,
            ASCII.job_cancelled,
            ASCII.job_running,
            ASCII.job_dead,
        ]
        .into_iter()
        .chain(ASCII.spark)
        {
            assert!(
                mark.bytes().all(|b| b.is_ascii()),
                "an ascii history mark is not ASCII: {mark:?}"
            );
        }
    }

    /// The sample line doctor shows carries the history marks and the
    /// sparkline cells too (M52 09c2), in every dialect.
    #[test]
    fn the_sample_carries_the_history_and_spark_glyphs() {
        for g in [&EMOJI, &SYMBOLS, &ASCII] {
            let sample = super::glyph_sample(g);
            for mark in [
                g.job_ok,
                g.job_failed,
                g.job_cancelled,
                g.job_running,
                g.job_dead,
            ] {
                assert!(
                    sample.contains(mark),
                    "the sample shows the history mark {mark:?}"
                );
            }
            for cell in g.spark {
                assert!(
                    sample.contains(cell),
                    "the sample shows the spark cell {cell:?}"
                );
            }
        }
    }
}
