use super::*;
use serde::{Deserialize, Serialize};

/// Top-level configuration loaded from `~/.daemoneye/etc/config.toml`.
/// All sections default to sensible values so the file is optional.
#[derive(Debug, Deserialize, Serialize, Clone, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    pub ai: AiConfig,
    /// Named model configurations.  At minimum a `[models.default]` entry should
    /// be present; it is used when no session-level override is active.
    #[serde(default = "default_models")]
    #[schemars(extend("x-reload" = "live"))]
    pub models: std::collections::HashMap<String, ModelEntry>,
    /// Named remote execution targets, keyed by host name.  Empty by default —
    /// no `[hosts]` section is required.
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    pub hosts: std::collections::HashMap<String, HostEntry>,
    /// The `[mcp]` section: MCP servers the daemon may connect to
    /// (`[mcp.servers.<name>]`). Empty by default — no `[mcp]` section is
    /// required.
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    pub mcp: McpConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[masking]` section: extra regexes redacted from context before it reaches the AI.
    pub masking: MaskingConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[context]` section: which environment (personal, development, staging or production) the daemon runs in.
    pub context: ContextConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[notifications]` section: where notices go, beyond the built-in default routes.
    pub notifications: NotificationsConfig,
    #[serde(default)]
    /// The `[webhook]` section: the HTTP endpoint that ingests alerts from external monitoring tools.
    /// Restart-only: the listener binds its address and port once, at startup.
    #[schemars(extend("x-reload" = "restart"))]
    pub webhook: WebhookConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[ghost]` section: daemon-wide ceilings on autonomous ghost shells.
    pub ghost: GhostDaemonConfig,
    #[serde(default)]
    /// The `[daemon]` section: daemon startup settings.
    /// Restart-only: these are the daemon process's own settings.
    #[schemars(extend("x-reload" = "restart"))]
    pub daemon: DaemonConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[digest]` section: session-compaction digest behaviour, including the AI narrative summary.
    pub digest: DigestConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[approvals]` section: which action classes auto-approve at the start of each chat session.
    pub approvals: ApprovalsConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[limits]` section: daemon-wide caps on tool call frequency and result size.
    pub limits: LimitsConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[compaction]` section: when the session context compacts and what it targets.
    pub compaction: CompactionConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[sessions]` section: named session persistence, auto-naming and history retention.
    pub sessions: SessionsConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[events]` section: the event log's rotation and retention.
    pub events: EventsConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[logging]` section: the daemon log's rotation size and how many rotations are kept.
    pub logging: LoggingConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[retention]` section: how long pane logs and agent mailbox entries are kept.
    pub retention: RetentionConfig,
    #[serde(default)]
    /// The `[sandbox]` section: Docker Sandboxes (sbx) microVMs for agent work — on/off, profiles, network rules and secrets.
    /// Restart-only: whether sandboxing is enabled latches at startup.
    #[schemars(extend("x-reload" = "restart"))]
    pub sandbox: SandboxConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[shells]` section: PTY shell engine settings — caps, PTY geometry and reaping.
    pub shells: ShellsConfig,
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    /// The `[skills]` section: agent-skills settings.
    pub skills: SkillsConfig,
    /// Daily spend cap. Default: off (`0.0`).
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    pub budget: BudgetConfig,
    /// The chat surface's own knobs (`[chat]`): today the status bar's glyph
    /// dialect. Runtime-swappable.
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    pub chat: ChatConfig,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            ai: AiConfig::default(),
            models: default_models(),
            hosts: std::collections::HashMap::new(),
            mcp: McpConfig::default(),
            masking: MaskingConfig::default(),
            context: ContextConfig::default(),
            notifications: NotificationsConfig::default(),
            webhook: WebhookConfig::default(),
            ghost: GhostDaemonConfig::default(),
            daemon: DaemonConfig::default(),
            digest: DigestConfig::default(),
            approvals: ApprovalsConfig::default(),
            limits: LimitsConfig::default(),
            compaction: CompactionConfig::default(),
            sessions: SessionsConfig::default(),
            events: EventsConfig::default(),
            logging: LoggingConfig::default(),
            retention: RetentionConfig::default(),
            sandbox: SandboxConfig::default(),
            shells: ShellsConfig::default(),
            skills: SkillsConfig::default(),
            budget: BudgetConfig::default(),
            chat: ChatConfig::default(),
        }
    }
}

/// The status bar's glyph dialect (`[chat] glyphs`).
#[derive(
    Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, Copy, PartialEq, Eq, Default,
)]
#[serde(rename_all = "lowercase")]
pub enum GlyphDialect {
    #[default]
    Emoji,
    Symbols,
    Ascii,
}

impl GlyphDialect {
    pub fn as_str(&self) -> &'static str {
        match self {
            GlyphDialect::Emoji => "emoji",
            GlyphDialect::Symbols => "symbols",
            GlyphDialect::Ascii => "ascii",
        }
    }
}

/// Chat-surface configuration (`[chat]` in config.toml).
///
/// The status bar's glyph dialect. When the locale (`LANG`, `LC_ALL`,
/// `LC_CTYPE`) is not UTF-8 the bar speaks `ascii` whatever `glyphs` says.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
#[derive(Default)]
pub struct ChatConfig {
    /// The status bar's glyph dialect: `emoji`, `symbols` or `ascii`. Any
    /// other value is a load error naming the three. Default: `emoji`. When
    /// the locale is not UTF-8 the bar speaks ASCII whatever this says.
    #[serde(default)]
    pub glyphs: GlyphDialect,
}

impl ChatConfig {
    /// The configured dialect.
    pub fn glyph_set(&self) -> &'static super::glyphs::GlyphSet {
        super::glyphs::glyph_set_for(self.glyphs)
    }
}

/// Daily spend budget (`[budget]` in config.toml).
///
/// The cap is compared against the ledger's *local*-day total
/// ([`crate::daemon::spend::SpendLedger::spent_today`]), not the UTC day the
/// `status` cost breakdowns use.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BudgetConfig {
    /// Maximum USD spend per local calendar day. `0` (the default) means
    /// off — nothing is ever refused. A negative value is warned about at
    /// load and treated as `0`.
    #[serde(default)]
    pub max_cost_per_day: f64,
}

impl Default for BudgetConfig {
    fn default() -> Self {
        BudgetConfig {
            max_cost_per_day: 0.0,
        }
    }
}

/// Whether today's spend sits under a configured daily cap.
///
/// Phase 06 (daily-cap) consults this at every model call to decide
/// whether to refuse; phase 05 only displays it.
#[derive(Debug, Clone, PartialEq)]
pub enum CapStatus {
    /// No cap configured (`cap <= 0`) — nothing is ever refused.
    Off,
    /// Today's spend has reached the cap.
    Over {
        /// Total spend for the local day, USD.
        spent: f64,
        /// The configured cap, USD.
        cap: f64,
    },
    /// Today's spend is below the cap.
    Under {
        /// Total spend for the local day, USD.
        spent: f64,
        /// The configured cap, USD.
        cap: f64,
    },
}

/// Pure cap decision: `Off` at `cap <= 0`, `Over` at `spent >= cap`,
/// `Under` below it.
pub fn cap_status(spent: f64, cap: f64) -> CapStatus {
    if cap <= 0.0 {
        CapStatus::Off
    } else if spent >= cap {
        CapStatus::Over { spent, cap }
    } else {
        CapStatus::Under { spent, cap }
    }
}

/// Named session persistence configuration (`[sessions]` in config.toml).
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct SessionsConfig {
    /// Automatically propose a session name after this many turns.
    /// Set to 0 to disable auto-naming.  Default: 10.
    #[serde(default = "default_auto_name_turn_threshold")]
    pub auto_name_turn_threshold: usize,
    /// Enable the auto-naming suggestion.  Default: true.
    #[serde(default = "default_true")]
    pub auto_name_enabled: bool,
    /// Number of most-recent messages loaded when resuming a saved session.
    /// Set to 0 to load the complete history (may exceed context window).  Default: 10.
    #[serde(default = "default_load_recent_turns")]
    pub load_recent_turns: usize,
    /// Delete session archive files whose mtime is older than this
    /// duration. `"0s"` = keep forever (default).
    #[serde(default)]
    pub archive_retention: ConfigDuration,
    /// Delete an inactive session's chat log (`<id>.jsonl`) and its resume
    /// state (`<id>.meta.json`) once the log has not been written for this
    /// duration. `"0s"` = keep forever (default). Archives and epoch files
    /// are never touched: they have their own lifecycle and feed the index.
    #[serde(default)]
    pub log_retention: ConfigDuration,
}

fn default_auto_name_turn_threshold() -> usize {
    10
}

fn default_load_recent_turns() -> usize {
    10
}

/// Event log rotation and retention configuration (`[events]` in config.toml).
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct EventsConfig {
    /// Delete dated event segments whose day is older than the date of
    /// `now − retention`. `"0s"` = keep forever. The legacy
    /// single-file event log is never deleted. Default: `"90d"`.
    #[serde(default = "default_events_retention")]
    pub retention: ConfigDuration,
}

fn default_events_retention() -> ConfigDuration {
    ConfigDuration::from_secs(90 * 86_400)
}

impl Default for EventsConfig {
    fn default() -> Self {
        Self {
            retention: default_events_retention(),
        }
    }
}

impl Default for SessionsConfig {
    fn default() -> Self {
        Self {
            auto_name_turn_threshold: default_auto_name_turn_threshold(),
            auto_name_enabled: default_true(),
            load_recent_turns: default_load_recent_turns(),
            archive_retention: ConfigDuration::from_secs(0),
            log_retention: ConfigDuration::from_secs(0),
        }
    }
}

/// Daemon log rotation configuration (`[logging]` in config.toml).
///
/// The live `var/log/daemon.log` reached 25.8 MB in ~12 weeks (May–Aug 2025).
/// A 5 MB bound with 5 kept rotations caps total disk usage at ~25 MB while
/// preserving enough history for debugging.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct LoggingConfig {
    /// Rotate `daemon.log` when it exceeds this size. Default: `"5MiB"`.
    #[serde(default = "default_log_max_size")]
    pub log_max_size: ByteSize,
    /// Number of rotated files to keep (`daemon.log.1` … `daemon.log.N`).
    /// Default: 5.
    #[serde(default = "default_log_keep_count")]
    pub log_keep_count: u32,
}

/// 5 MiB — bounds the observed 25.8 MB growth to a single rotation cycle.
fn default_log_max_size() -> ByteSize {
    ByteSize::from_bytes(5 * 1024 * 1024)
}

/// Keep 5 rotated copies, giving ~25 MB total on disk at default size.
fn default_log_keep_count() -> u32 {
    5
}

/// Retention settings for artifact classes that are swept periodically.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct RetentionConfig {
    /// Keep pane log files (`var/log/panes/<name>.log`) this long. `"0s"` =
    /// keep forever. Default: `"7d"`.
    #[serde(default = "default_pane_log_retention")]
    pub pane_log_retention: ConfigDuration,
    /// Keep agent mailbox entries (`agents/<name>/mailbox/<job_id>.json`) this long.
    /// `"0s"` = keep forever. Default: `"7d"`.
    #[serde(default = "default_mailbox_retention")]
    pub mailbox_retention: ConfigDuration,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        RetentionConfig {
            pane_log_retention: default_pane_log_retention(),
            mailbox_retention: default_mailbox_retention(),
        }
    }
}

fn default_pane_log_retention() -> ConfigDuration {
    ConfigDuration::from_secs(7 * 86_400)
}

fn default_mailbox_retention() -> ConfigDuration {
    ConfigDuration::from_secs(7 * 86_400)
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            log_max_size: default_log_max_size(),
            log_keep_count: default_log_keep_count(),
        }
    }
}

/// Session-compaction digest configuration.
///
/// The structured digest (event tallies + artifact scans) always runs when
/// token pressure crosses the digest threshold.  The optional *narrative*
/// step calls a cheap AI model to turn the about-to-be-dropped turns into a
/// short natural-language summary.  With async compaction (phase 08), the
/// narrative cost is per-epoch and off the interactive path, so it defaults
/// to `true`.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct DigestConfig {
    /// When true, each digest pass calls the `[models.digest]` entry (falling
    /// back to `[models.default]`) to generate a narrative summary of the
    /// compacted turns; the narrative is prepended to the structured tally.
    /// Default: true (cost is per-epoch and off the interactive path as of
    /// phase 08).
    #[serde(default = "default_narrative_enabled")]
    pub narrative_enabled: bool,
}

fn default_narrative_enabled() -> bool {
    true
}

impl Default for DigestConfig {
    fn default() -> Self {
        Self {
            narrative_enabled: default_narrative_enabled(),
        }
    }
}

/// Compaction budget and threshold configuration.
///
/// Controls token-pressure-driven compaction: when to elide, when to compact,
/// and what the post-compaction target should be.  The `emergency_pct` field
/// is parsed now but consumed in phase 08 (async emergency compaction).
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct CompactionConfig {
    /// Elide oversized old tool_results at this % of the context window.
    #[serde(default = "default_elide_at_pct")]
    pub elide_at_pct: u32,
    /// Build a digest and cut the working set at this %.
    #[serde(default = "default_compact_at_pct")]
    pub compact_at_pct: u32,
    /// Post-compaction working-set target as % of the context window. It
    /// must not be below `compact_at_pct`; a pair that is gets both reset.
    #[serde(default = "default_target_pct")]
    #[schemars(extend("x-depends-on" = ["compaction.compact_at_pct"]))]
    pub target_pct: u32,
    /// Synchronous emergency compaction threshold (consumed in phase 08;
    /// parsed now so configs written today keep working).
    #[serde(default = "default_emergency_pct")]
    pub emergency_pct: u32,
    /// Number of uncovered epochs that triggers a chapter rollup.
    /// When the count of uncovered epochs exceeds this value, the oldest
    /// ROLLUP_FOLD (5) uncovered epochs are folded into one chapter record.
    /// Default: 10.
    #[serde(default = "default_rollup_after")]
    pub rollup_after: u32,
    /// When true, each (interactive, async) epoch build asks the digest model to
    /// propose 0–3 durable facts, written to persistent memory (category
    /// "knowledge", source "compaction"). Off by default — one small-model call
    /// per epoch, and it writes to shared memory.
    #[serde(default)]
    pub extract_memories: bool,
}

fn default_elide_at_pct() -> u32 {
    50
}
fn default_compact_at_pct() -> u32 {
    60
}
fn default_target_pct() -> u32 {
    40
}
fn default_emergency_pct() -> u32 {
    85
}
fn default_rollup_after() -> u32 {
    10
}

impl Default for CompactionConfig {
    fn default() -> Self {
        Self {
            elide_at_pct: default_elide_at_pct(),
            compact_at_pct: default_compact_at_pct(),
            target_pct: default_target_pct(),
            emergency_pct: default_emergency_pct(),
            rollup_after: default_rollup_after(),
            extract_memories: false,
        }
    }
}

/// Default approval state for each action class at the start of every chat session.
///
/// All defaults preserve current behaviour — only `commands` starts as `true` because
/// non-sudo commands are bounded by OS permissions and require no additional trust grant.
/// Set any field to `true` to skip the per-call approval prompt for that class from the
/// moment a new session opens.  Individual approvals can always be revoked at runtime
/// with `/approvals revoke [class]`; `revoke` always gates everything regardless of
/// these defaults.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsConfig {
    /// Non-sudo terminal commands auto-approve at session start.
    /// Default: `true` — non-sudo commands run as the daemon user and are bounded
    /// by OS file permissions, the same trust model used by ghost shells.
    #[serde(default = "default_true")]
    pub commands: bool,
    /// Sudo terminal commands auto-approve at session start.  Default: `false`.
    #[serde(default)]
    pub sudo: bool,
    /// All `write_script` calls auto-approve at session start.  Default: `false`.
    #[serde(default)]
    pub scripts: bool,
    /// All `write_runbook` calls auto-approve at session start.  Default: `false`.
    #[serde(default)]
    pub runbooks: bool,
    /// All `edit_file` calls auto-approve at session start.  Default: `false`.
    #[serde(default)]
    pub file_edits: bool,
    /// Ghost shells: allow non-sudo commands without requiring the script to be
    /// listed in `auto_approve_scripts`.  Can also be set per-runbook via the
    /// `auto_approve_commands: true` frontmatter field.  Default: `false`.
    #[serde(default)]
    pub ghost_commands: bool,
}

impl Default for ApprovalsConfig {
    fn default() -> Self {
        Self {
            commands: default_true(),
            sudo: false,
            scripts: false,
            runbooks: false,
            file_edits: false,
            ghost_commands: false,
        }
    }
}

/// Daemon startup configuration.
///
/// No keys. Daemon behaviour is configured in the other sections.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct DaemonConfig {
    // no keys
}

/// Daemon-wide limits for autonomous Ghost Shells.
/// These are hard ceilings that individual runbooks cannot exceed.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct GhostDaemonConfig {
    /// Hard upper limit on AI turns per ghost shell.
    /// Individual runbooks may set a lower value with `max_ghost_turns`
    /// but can never exceed this ceiling. Default: 20.
    #[serde(default = "default_max_ghost_turns")]
    pub max_ghost_turns: usize,
    /// Maximum number of ghost shells that may run concurrently.
    /// New ghost shells are dropped (with a warning) when this limit is reached.
    /// Set to 0 to disable the cap. Default: 3.
    #[serde(default = "default_max_concurrent_ghosts")]
    pub max_concurrent_ghosts: usize,
}

fn default_max_ghost_turns() -> usize {
    20
}

fn default_max_concurrent_ghosts() -> usize {
    3
}

impl Default for GhostDaemonConfig {
    fn default() -> Self {
        Self {
            max_ghost_turns: default_max_ghost_turns(),
            max_concurrent_ghosts: default_max_concurrent_ghosts(),
        }
    }
}

/// Notification routing: built-in defaults plus user `[[notifications.route]]`
/// tables.
///
/// Each route table has a `sink` and filter keys:
/// - `min_severity`: one of `debug`, `info`, `warning`, `error` or
///   `critical`, from lowest to highest.
/// - `sources`: any of `webhook`, `scheduler`, `watchdog`, `ghost`,
///   `background`, `shell` and `daemon`.
/// - `names`.
/// - `statuses`: any of `firing`, `resolved` and `event`.
///
/// An empty list matches anything. A `command` route also needs a `command`
/// key, and only a `command` route may have one. Configured routes add to
/// the default routes:
///
/// | Sink | Default routes (a notice matching any one is routed) |
/// |---|---|
/// | `history` | webhook at `warning` or above; any ghost notice; any background notice |
/// | `chat_notice` | webhook at `warning` or above; any ghost, scheduler or watchdog notice |
/// | `analyze` | webhook alerts, firing or resolved, at `warning` or above |
/// | `command` | none: command routes exist only when configured |
///
/// With `default_routes = false` only the configured routes apply, so ghost
/// triggering stops unless an `analyze` route is configured. The alert
/// registry is not routed: it records every webhook alert at every severity.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct NotificationsConfig {
    /// Whether the built-in default routes stay on. Default: `true`.
    #[serde(default = "default_true")]
    pub default_routes: bool,
    /// User-configured routes, one `[[notifications.route]]` table each.
    /// Additive to the built-in defaults while `default_routes` is on.
    #[serde(default)]
    #[schemars(extend("x-depends-on" = ["notifications.default_routes"]))]
    pub route: Vec<RouteConfig>,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        NotificationsConfig {
            default_routes: true,
            route: Vec::new(),
        }
    }
}

/// The sink a `[[notifications.route]]` table routes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "snake_case")]
pub enum RouteSink {
    History,
    ChatNotice,
    Command,
    Analyze,
}

/// One `[[notifications.route]]` table: a sink paired with a filter over
/// the notice fields. `deny_unknown_fields` refuses a typo'd key at load;
/// the filter fields are repeated from [`crate::bus::Filter`] because serde
/// does not support `flatten` together with `deny_unknown_fields`.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RouteConfig {
    pub sink: RouteSink,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub min_severity: Option<crate::bus::Severity>,
    #[serde(default)]
    pub sources: Vec<crate::bus::Source>,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub statuses: Vec<crate::bus::NoticeStatus>,
}

impl RouteConfig {
    /// The route's filter over the notice fields, as the bus's
    /// [`crate::bus::Filter`] sees it.
    pub fn filter(&self) -> crate::bus::Filter {
        crate::bus::Filter {
            min_severity: self.min_severity,
            sources: self.sources.clone(),
            names: self.names.clone(),
            statuses: self.statuses.clone(),
        }
    }
}

/// Webhook ingestion configuration.
/// When enabled, DaemonEye listens for HTTP POST alerts from Prometheus
/// Alertmanager, Grafana, or any generic JSON alerting tool.
#[derive(Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct WebhookConfig {
    /// Whether the webhook endpoint is active. Disabled by default.
    #[serde(default)]
    pub enabled: bool,
    /// TCP port to listen on. Default 9393.
    #[serde(default = "default_webhook_port")]
    pub port: u16,
    /// Bearer token: a literal, `{ env = "NAME" }` or `{ file = "PATH" }`.
    /// Absent (or `""`) = no auth required. Live: a reload rotates it.
    /// Needed when the listener is enabled on a non-loopback `bind_addr`.
    #[serde(default, deserialize_with = "super::secret::empty_literal_is_absent")]
    #[schemars(extend("x-reload" = "live"))]
    #[schemars(extend("x-depends-on" = ["webhook.bind_addr", "webhook.enabled"]))]
    pub secret: Option<super::secret::Secret>,
    /// Run runbook-based AI analysis when a matching runbook is found.
    #[serde(default = "default_true")]
    pub auto_analyze: bool,
    /// Suppress duplicate alerts by fingerprint for this duration.
    /// Default: `"5m"`.
    #[serde(default = "default_dedup_window")]
    pub dedup_window: ConfigDuration,
    /// IP address to bind the webhook listener to. Default "127.0.0.1" (localhost only).
    /// Set to "0.0.0.0" to accept connections from all interfaces.
    #[serde(default = "default_webhook_bind")]
    pub bind_addr: String,
}

impl std::fmt::Debug for WebhookConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("WebhookConfig");
        d.field("enabled", &self.enabled);
        d.field("port", &self.port);
        // The secret is a bearer token: shown only as a placeholder, or ""
        // when unset, so a config dump never prints it.
        match &self.secret {
            None => d.field("secret", &""),
            Some(_) => d.field("secret", &"<redacted>"),
        };
        d.field("auto_analyze", &self.auto_analyze);
        d.field("dedup_window", &self.dedup_window);
        d.field("bind_addr", &self.bind_addr);
        d.finish()
    }
}

fn default_webhook_port() -> u16 {
    9393
}
pub(super) fn default_true() -> bool {
    true
}
fn default_dedup_window() -> ConfigDuration {
    ConfigDuration::from_secs(5 * 60)
}
fn default_webhook_bind() -> String {
    "127.0.0.1".to_string()
}

impl Default for WebhookConfig {
    fn default() -> Self {
        WebhookConfig {
            enabled: false,
            port: default_webhook_port(),
            secret: None,
            auto_analyze: default_true(),
            dedup_window: default_dedup_window(),
            bind_addr: default_webhook_bind(),
        }
    }
}

/// Runtime environment declaration — tells the AI how to calibrate caution,
/// blast-radius assessment, and security posture.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
#[derive(Default)]
pub struct ContextConfig {
    /// One of: `personal`, `development`, `staging`, `production`. Any other
    /// value is a load error naming the four. Defaults to `personal`.
    #[serde(default)]
    pub environment: Environment,
}

/// The deployment environment (`[context] environment`).
#[derive(
    Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, Copy, PartialEq, Eq, Default,
)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    #[default]
    Personal,
    Development,
    Staging,
    Production,
}

impl Environment {
    pub fn as_str(&self) -> &'static str {
        match self {
            Environment::Personal => "personal",
            Environment::Development => "development",
            Environment::Staging => "staging",
            Environment::Production => "production",
        }
    }
}

/// User-defined additions to the sensitive-data masking filter.
/// Built-in patterns always run; these are appended to the set.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct MaskingConfig {
    /// Additional regex patterns to redact before sending context to the AI.
    /// Each matching substring is replaced with `<REDACTED>`.
    /// Example: `["MYCO-[A-Z0-9]{32}", "sk_live_[A-Za-z0-9]{32}"]`
    #[serde(default)]
    pub extra_patterns: Vec<String>,
}

#[cfg(test)]
mod chat_tests {
    use super::*;

    #[test]
    fn chat_config_rejects_an_unknown_glyph_set() {
        let ok: Config = toml::from_str("[chat]\nglyphs = \"emoji\"\n").unwrap();
        assert_eq!(
            super::glyphs::glyph_set_name(ok.chat.glyph_set()),
            "emoji",
            "\"emoji\" must load"
        );
        let err = toml::from_str::<Config>("[chat]\nglyphs = \"fancy\"\n")
            .expect_err("\"fancy\" must not load");
        let message = err.to_string();
        assert!(
            message.contains("emoji") && message.contains("symbols") && message.contains("ascii"),
            "the error names all three dialects, got: {message}"
        );
    }

    #[test]
    fn choices_round_trip_as_lowercase_words() {
        for (word, dialect) in [
            ("emoji", GlyphDialect::Emoji),
            ("symbols", GlyphDialect::Symbols),
            ("ascii", GlyphDialect::Ascii),
        ] {
            let cfg: Config = toml::from_str(&format!("[chat]\nglyphs = \"{word}\"\n")).unwrap();
            assert_eq!(cfg.chat.glyphs, dialect, "`{word}` parses");
            assert_eq!(cfg.chat.glyphs.as_str(), word, "and writes back");
            let written = toml::to_string(&cfg.chat).unwrap();
            assert!(
                written.contains(&format!("glyphs = \"{word}\"")),
                "serializes as the lowercase word: {written}"
            );
        }
        for (word, environment) in [
            ("personal", Environment::Personal),
            ("development", Environment::Development),
            ("staging", Environment::Staging),
            ("production", Environment::Production),
        ] {
            let cfg: Config =
                toml::from_str(&format!("[context]\nenvironment = \"{word}\"\n")).unwrap();
            assert_eq!(cfg.context.environment, environment, "`{word}` parses");
            assert_eq!(cfg.context.environment.as_str(), word, "and writes back");
            let written = toml::to_string(&cfg.context).unwrap();
            assert!(
                written.contains(&format!("environment = \"{word}\"")),
                "serializes as the lowercase word: {written}"
            );
        }
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    #[test]
    fn budget_defaults_to_no_cap() {
        let cfg: Config = toml::from_str("").unwrap();
        assert_eq!(
            cfg.budget.max_cost_per_day, 0.0,
            "a config with no [budget] section has no cap"
        );
    }

    #[test]
    fn budget_max_cost_per_day_parses() {
        let cfg: Config = toml::from_str("[budget]\nmax_cost_per_day = 5.0\n").unwrap();
        assert_eq!(cfg.budget.max_cost_per_day, 5.0);
    }
}
