//! Config sections: [shells] and [limits].

use serde::{Deserialize, Serialize};

/// Shell-engine settings (`[shells]`).
/// These values control the PTY-backed shell engine shipped by M20; `rows` and
/// `cols` are the geometry every production spawn reads (`ShellsConfig::size`,
/// via `spawn_size`), and the screen model reads `scrollback_lines`.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ShellsConfig {
    /// Max concurrent shells one owner (a chat session, a ghost) may hold.
    /// 0 = unlimited. Default: 5.
    #[serde(default = "default_shells_max_per_owner")]
    pub max_per_owner: u32,
    /// How long an exited shell stays listed before it is reaped.
    /// Default: `"5m"`.
    #[serde(default = "default_shells_exited_retention")]
    pub exited_retention: super::units::ConfigDuration,
    /// How long a chat session's non-dedicated shells survive its last
    /// presence detach. The daemon closes them when the window passes with
    /// no presence for the session. `"0s"` = never close on detach.
    /// Default: `"1m"`.
    #[serde(default = "default_shells_detach_close")]
    pub detach_close: super::units::ConfigDuration,
    /// How long a shell's recording must have been silent — no bytes added to
    /// its `.cast` — before the maintenance tick closes it, when it is not a
    /// user shell, has no command in flight and its host still answers at a
    /// prompt. `"0s"` = never reap.
    /// Default: `"1h"`.
    #[serde(default = "default_shells_idle_reap")]
    pub idle_reap: super::units::ConfigDuration,
    /// How long to keep `var/log/shells/<id>.cast`, to the second (never rounded
    /// to whole days). `"0s"` = keep forever. Default: `"7d"`.
    #[serde(default = "default_shells_log_retention")]
    pub log_retention: super::units::ConfigDuration,
    /// How long after a shell last completed a sudo command it counts as
    /// holding a live sudo session — sudo caches the credential per tty and
    /// every PTY shell is its own tty, so a sudo command with no `shell`
    /// argument is routed to this session's shell whose sudo is still inside
    /// this window. `"0s"` turns the routing off.
    /// Default: `"15m"`.
    #[serde(default = "default_shells_sudo_window")]
    pub sudo_window: super::units::ConfigDuration,
    /// Rows of scrollback the screen model retains per shell.
    /// Default: 5000.
    #[serde(default = "default_shells_scrollback_lines")]
    pub scrollback_lines: u32,
    /// Rows of the PTY every production spawn opens. Default: 40.
    #[serde(default = "default_shells_rows")]
    pub rows: u16,
    /// Columns of the PTY every production spawn opens. Default: 120.
    #[serde(default = "default_shells_cols")]
    pub cols: u16,
    /// How long a foreground `run_terminal_command` in an interactive chat may
    /// keep the turn waiting before the command is handed off instead: the
    /// call returns at once with a still-running notice and the command keeps
    /// running in the session's shell, its result arriving later as a
    /// completion notice. The call's own `timeout_secs` wins when given.
    /// `0` turns the hand-off off. Default: 15.
    #[serde(default = "default_shells_handoff_secs")]
    #[schemars(extend("x-reload" = "live"))]
    pub handoff_secs: u32,
}

/// Default per-owner concurrent shell cap (5).
fn default_shells_max_per_owner() -> u32 {
    5
}

/// Default exited-shell retention (300 s = 5 min).
fn default_shells_exited_retention() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(300)
}

/// Default detach-close grace (60 s = 1 min).
fn default_shells_detach_close() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(60)
}

/// Default idle-reap limit (3600 s = 1 h). 0 = never reap.
fn default_shells_idle_reap() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(3600)
}

/// Default shell recording retention (7 days).
fn default_shells_log_retention() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(7 * 86_400)
}

/// Default live-sudo routing window (900 s = 15 min).
fn default_shells_sudo_window() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(900)
}

/// Default scrollback depth (5000 rows per shell).
fn default_shells_scrollback_lines() -> u32 {
    5000
}

/// Default shell PTY height (40 rows).
fn default_shells_rows() -> u16 {
    40
}

/// Default shell PTY width (120 columns).
fn default_shells_cols() -> u16 {
    120
}

/// Default foreground hand-off point (15 s). 0 = no hand-off.
fn default_shells_handoff_secs() -> u32 {
    15
}

impl Default for ShellsConfig {
    fn default() -> Self {
        Self {
            max_per_owner: default_shells_max_per_owner(),
            exited_retention: default_shells_exited_retention(),
            detach_close: default_shells_detach_close(),
            idle_reap: default_shells_idle_reap(),
            log_retention: default_shells_log_retention(),
            sudo_window: default_shells_sudo_window(),
            scrollback_lines: default_shells_scrollback_lines(),
            rows: default_shells_rows(),
            cols: default_shells_cols(),
            handoff_secs: default_shells_handoff_secs(),
        }
    }
}

impl ShellsConfig {
    /// The `(rows, cols)` a shell spawns with: `rows` clamped to `10..=200`
    /// and `cols` to `40..=500`, so `rows = 0` cannot open an unusable
    /// terminal and a nonsense value cannot exceed any screen.
    pub fn size(&self) -> (u16, u16) {
        (self.rows.clamp(10, 200), self.cols.clamp(40, 500))
    }
}

/// Daemon-wide caps on tool call frequency and result size.
/// All limits default to the values previously baked into the source.
/// Set any field to `0` to remove that cap entirely.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct LimitsConfig {
    /// Maximum times any single no-approval tool (e.g. `read_file`,
    /// `search_repository`) may be called within one assistant turn.
    /// Approval-gated tools (`run_terminal_command`, `edit_file`, etc.) are
    /// always exempt — the user's per-call approval prompt is their gate.
    /// Default: 100.  Set to 0 for no cap.
    #[serde(default = "default_per_tool_batch")]
    pub per_tool_batch: u32,

    /// Maximum total tool calls (across all non-approval-gated tools) the AI
    /// may make in a single assistant turn.
    /// Approval-gated tools are always exempt, same as for `per_tool_batch`.
    /// Default: 0 (no cap).
    #[serde(default)]
    pub total_tool_calls_per_turn: u32,

    /// Maximum characters stored for each tool result in the conversation
    /// history.  The full result is still streamed live to the AI; only the
    /// copy kept in message history is capped to limit context bloat.
    /// Default: 16000.  Set to 0 for no cap.
    #[serde(default = "default_tool_result_chars")]
    pub tool_result_chars: usize,

    /// Maximum AI turns allowed per interactive chat session.
    /// Ghost shells use `[ghost] max_ghost_turns` instead — this field has
    /// no effect on ghost sessions.
    /// Default: 0 (no cap).
    #[serde(default)]
    pub max_turns: usize,

    /// Maximum cumulative tool calls across all turns in a single session.
    /// Default: 0 (no cap).
    #[serde(default)]
    pub max_tool_calls_per_session: usize,

    /// Per-tool overrides for `per_tool_batch`.  Named entries win over the
    /// global value for that tool only.  Approval-gated tools are always
    /// exempt; any entry for them emits a warning at config load.
    /// Example: `read_file = 200` raises the cap for that tool only.
    #[serde(default)]
    pub per_tool: std::collections::HashMap<String, u32>,

    /// Maximum wall-clock duration for a single interactive assistant turn,
    /// including tool execution. On expiry the turn ends with a visible
    /// error. Ghost shells have their own fixed 300 s per-turn budget.
    /// Default: `0s` (no limit). Recommended when enabled: `"1h"`.
    #[serde(default)]
    pub turn_timeout: super::units::ConfigDuration,
}

fn default_per_tool_batch() -> u32 {
    100
}
fn default_tool_result_chars() -> usize {
    16_000
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            per_tool_batch: default_per_tool_batch(),
            total_tool_calls_per_turn: 0,
            tool_result_chars: default_tool_result_chars(),
            max_turns: 0,
            max_tool_calls_per_session: 0,
            per_tool: std::collections::HashMap::new(),
            turn_timeout: super::units::ConfigDuration::from_secs(0),
        }
    }
}

impl LimitsConfig {
    /// Translates the `0 = unlimited` sentinel to `Option`.
    /// Returns `None` (uncapped) when value is 0, `Some(n)` otherwise.
    /// All u32 limit enforcement code should call this rather than comparing to 0 directly.
    pub fn cap_u32(value: u32) -> Option<u32> {
        if value == 0 { None } else { Some(value) }
    }

    /// Same sentinel translation for usize limits (history, turns, session totals).
    pub fn cap_usize(value: usize) -> Option<usize> {
        if value == 0 { None } else { Some(value) }
    }

    /// Effective per-turn batch cap for `tool_name`, applying any per-tool override.
    /// Returns `None` if uncapped.  Callers must check whether the tool is
    /// approval-gated before consulting this — approval-gated tools are always exempt.
    pub fn per_tool_cap(&self, tool_name: &str) -> Option<u32> {
        let raw = self
            .per_tool
            .get(tool_name)
            .copied()
            .unwrap_or(self.per_tool_batch);
        Self::cap_u32(raw)
    }

    /// Every diagnostic for the `[limits] per_tool` check, in a stable order.
    /// A `per_tool` entry for an approval-gated tool is silently ignored at
    /// runtime, so surface the misconfiguration early — shared with the
    /// runtime guard in `daemon::stream`, one list, so the warning can no
    /// longer disagree with the behaviour it describes.
    pub fn diagnostics(&self, file: &str) -> Vec<super::diagnostic::Diagnostic> {
        use super::diagnostic::{Diagnostic, KeyPath, Severity};
        crate::ai::tools::APPROVAL_GATED_TOOLS
            .iter()
            .filter(|tool| self.per_tool.contains_key(**tool))
            .map(|tool| {
                Diagnostic::new(
                    Severity::Warning,
                    KeyPath::new().key("limits").key("per_tool").key(tool),
                    file,
                    format!(
                        "[limits] per_tool.{tool} is set but {tool} is approval-gated and \
                         exempt from per-tool caps — this entry has no effect"
                    ),
                )
            })
            .collect()
    }
}
