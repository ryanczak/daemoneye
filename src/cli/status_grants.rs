//! The grants segment's summary types and part builder: a child module of
//! `status_bar.rs`, re-exported from it so callers keep the
//! `crate::cli::status_bar::GrantSummary` path.

use ratatui::style::{Color, Style};

use super::fit::{RANK_GRANT_DETAIL, RANK_GRANTS};
use super::words::{TwoFormPart as Part, two_form as part_two_form, word};
use super::{StatusModel, gray};
use crate::cli::palette::Palette;
use crate::cli::status_glyphs::GlyphSet;

/// How the session's command grants stand. `None` is the shipped default and
/// carries no glyph; a commands grant and a sudo grant both show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CmdGrant {
    /// No command grant: a mode of `safe`, `ask` or `deny`, or an `allow`
    /// whose source is `yolo` (YOLO has its own badge).
    #[default]
    None,
    /// The `commands` gate reads `allow` from the session or the config.
    Cmds,
    /// The `sudo` gate reads `allow` from the session or the config.
    Sudo,
    /// Both gates do.
    All,
}

/// How wide one class-wide write grant is: nothing, `n` named artifacts, or
/// the whole class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    /// No grant of this kind.
    #[default]
    None,
    /// `n` named artifacts approved for the session.
    Named(u32),
    /// The whole class pre-approved (`*_all` flag or an all-covering grant).
    All,
}

/// The session's grant state as the bar reads it: a snapshot, not a
/// pre-formatted string, so the segment speaks the bar's glyph dialect and
/// degrades by tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GrantSummary {
    /// The command grants (daemon-host classes).
    pub cmds: CmdGrant,
    /// Script writes.
    pub scripts: Scope,
    /// Runbook writes.
    pub runbooks: Scope,
    /// File edits.
    pub files: Scope,
    /// Agent config writes.
    pub agents: Scope,
    /// Schedule writes: boolean, no per-name state.
    pub schedules: bool,
    /// Every delete kind: boolean, no per-name state.
    pub deletes: bool,
    /// Distinct remote hosts granted commands or sudo commands.
    pub hosts: u32,
    /// YOLO is in effect for this session (M51 07c); the red badge.
    pub yolo: bool,
}

impl GrantSummary {
    /// Whether this is the shipped default state (no command grant, nothing
    /// granted): the segment hides entirely.
    pub fn is_default(&self) -> bool {
        self.cmds == CmdGrant::None
            && self.scripts == Scope::None
            && self.runbooks == Scope::None
            && self.files == Scope::None
            && self.agents == Scope::None
            && !self.schedules
            && !self.deletes
            && self.hosts == 0
            && !self.yolo
    }

    /// The number of active grant kinds the core counts: a commands or sudo
    /// grant, each non-`None` scope, each boolean, and hosts when granted.
    pub fn active_kinds(&self) -> u32 {
        grants_active_kinds(self)
    }

    /// Read the daemon's pushed `ApprovalState` (M51 07c). Only the
    /// session's own grants count: a config `allow` is not a grant.
    pub fn from_state(state: &crate::ipc::ApprovalState) -> Self {
        let gate = |key: &str| -> Option<&crate::ipc::GateState> {
            state.gates.iter().find(|g| g.gate == key)
        };
        let mut s = Self::default();

        // A grant is an `allow` whose source is `session` or `config`; YOLO's
        // `allow`s have their own badge and a mode of safe/ask/deny is no
        // grant at all.
        let cmds = gate("commands");
        let sudo = gate("sudo");
        let granted = |g: Option<&crate::ipc::GateState>| {
            g.is_some_and(|g| g.mode == "allow" && g.source != "yolo")
        };
        let cmds_on = granted(cmds);
        let sudo_on = granted(sudo);
        s.cmds = match (cmds_on, sudo_on) {
            (true, true) => CmdGrant::All,
            (false, true) => CmdGrant::Sudo,
            (true, false) => CmdGrant::Cmds,
            (false, false) => CmdGrant::None,
        };

        // Class-wide write gates: `All` when the gate reads allow from the
        // session (the whole-gate grant or the gate's session override),
        // `Named(n)` for the scopes other than `*`, `None` otherwise.
        let scope_of = |g: Option<&crate::ipc::GateState>| -> Scope {
            let Some(g) = g else { return Scope::None };
            if g.source == "session" && g.mode == "allow" {
                return Scope::All;
            }
            let named = g.scopes.iter().filter(|s| s.as_str() != "*").count() as u32;
            if named > 0 {
                Scope::Named(named)
            } else {
                Scope::None
            }
        };
        s.scripts = scope_of(gate("scripts"));
        s.runbooks = scope_of(gate("runbooks"));
        s.files = scope_of(gate("file_edits"));
        s.agents = scope_of(gate("agents"));

        // Booleans: a session allow read or any granted scope lights them.
        let boolean = |g: Option<&crate::ipc::GateState>| -> bool {
            g.is_some_and(|g| (g.source == "session" && g.mode == "allow") || !g.scopes.is_empty())
        };
        s.schedules = boolean(gate("schedules"));
        s.deletes = boolean(gate("deletes"));

        // Hosts: the distinct scopes of remote_commands and remote_sudo.
        let mut hosts: Vec<&str> = Vec::new();
        for key in ["remote_commands", "remote_sudo"] {
            if let Some(g) = gate(key) {
                for scope in &g.scopes {
                    if scope != "*" && !hosts.contains(&scope.as_str()) {
                        hosts.push(scope);
                    }
                }
            }
        }
        s.hosts = hosts.len() as u32;
        s.yolo = state.yolo;
        s
    }
}

/// The grants segment: hidden in the default state (no command grant,
/// nothing else); otherwise the lead glyph coloured by the riskiest grant,
/// the word `grants` and the count of active kinds (tier 1, the word
/// exempt), plus — droppable — one part per active kind, glyph then word
/// then count (tier 3). Flush right, as the hint was.
pub(super) fn grants_parts(model: &StatusModel, g: &GlyphSet, palette: &Palette) -> Vec<Part> {
    let s = model.grants;
    if s.is_default() {
        return Vec::new();
    }
    let colour = grants_lead_colour(&s, palette);
    let kinds = s.active_kinds();
    let lead_style = Style::default().fg(colour);
    let mut parts = Vec::new();
    if s.yolo {
        parts.push(part_two_form(
            Style::default().fg(palette.red()),
            "YOLO",
            String::new(),
            None,
            super::fit::RANK_YOLO,
        ));
    }
    let core = part_two_form(
        lead_style,
        g.grants,
        kinds.to_string(),
        Some((format!("{} {kinds}", word::GRANTS), false)),
        RANK_GRANTS,
    );
    let detail = |glyph: &str, wide_word: String, compact_text: String| {
        part_two_form(
            gray(),
            glyph,
            compact_text,
            Some((wide_word, false)),
            RANK_GRANT_DETAIL,
        )
    };
    if kinds > 0 {
        parts.push(core);
    }
    if matches!(s.cmds, CmdGrant::Cmds | CmdGrant::All) {
        parts.push(detail(g.grant_cmds, word::CMDS.into(), String::new()));
    }
    if matches!(s.cmds, CmdGrant::Sudo | CmdGrant::All) {
        parts.push(detail(g.grant_sudo, word::SUDO.into(), String::new()));
    }
    for (scope, glyph, kind) in [
        (s.scripts, g.grant_scripts, word::SCRIPTS),
        (s.runbooks, g.grant_runbooks, word::RUNBOOKS),
        (s.files, g.grant_files, word::FILES),
    ] {
        if scope != Scope::None {
            match scope {
                Scope::All => parts.push(detail(
                    glyph,
                    format!("{kind} {}", word::ALL),
                    g.grant_all.into(),
                )),
                Scope::Named(n) => parts.push(detail(glyph, format!("{kind} {n}"), n.to_string())),
                Scope::None => {}
            }
        }
    }
    if s.schedules {
        parts.push(detail(
            g.grant_schedules,
            word::SCHEDULES.into(),
            String::new(),
        ));
    }
    if s.agents != Scope::None {
        match s.agents {
            Scope::All => parts.push(detail(
                g.grant_agents,
                format!("{} {}", word::AGENTS, word::ALL),
                g.grant_all.into(),
            )),
            Scope::Named(n) => parts.push(detail(
                g.grant_agents,
                format!("{} {n}", word::AGENTS),
                n.to_string(),
            )),
            Scope::None => {}
        }
    }
    if s.deletes {
        parts.push(detail(g.grant_deletes, word::DELETES.into(), String::new()));
    }
    if s.hosts > 0 {
        parts.push(detail(
            g.grant_hosts,
            format!(
                "{} {}",
                s.hosts,
                word::plural(s.hosts, word::HOST, word::HOSTS)
            ),
            s.hosts.to_string(),
        ));
    }
    parts
}

/// The lead colour the grants segment speaks for `s`, over `palette`: red
/// when the riskiest grant is any command grant, deletes or a whole-class
/// scope, amber when only per-name scopes or hosts are held, green when
/// nothing risky is held. Public for the colour tests.
pub fn grants_lead_colour(s: &GrantSummary, palette: &Palette) -> Color {
    let any_named = |sc: Scope| matches!(sc, Scope::Named(_));
    let red = s.cmds != CmdGrant::None
        || s.deletes
        || s.scripts == Scope::All
        || s.runbooks == Scope::All
        || s.files == Scope::All
        || s.agents == Scope::All;
    let amber = !red
        && (any_named(s.scripts)
            || any_named(s.runbooks)
            || any_named(s.files)
            || any_named(s.agents)
            || s.hosts > 0);
    if red {
        palette.red()
    } else if amber {
        palette.yellow()
    } else {
        palette.green()
    }
}

/// The number of active grant kinds the core counts: `Cmds`, `Sudo` or `All`
/// cmds, each non-`None` scope, each boolean, and hosts when granted.
pub fn grants_active_kinds(s: &GrantSummary) -> u32 {
    (s.cmds != CmdGrant::None) as u32
        + (s.scripts != Scope::None) as u32
        + (s.runbooks != Scope::None) as u32
        + (s.files != Scope::None) as u32
        + (s.agents != Scope::None) as u32
        + s.schedules as u32
        + s.deletes as u32
        + (s.hosts > 0) as u32
}

#[cfg(test)]
#[path = "status_grants_tests.rs"]
mod tests;
