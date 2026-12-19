//! `daemoneye doctor` — one line per readiness check, so a new host answers
//! "can DaemonEye run here?" with a single command. Runs without a daemon.
//!
//! The split is strict: [`gather`] does every probe (config load, PATH
//! lookups, the daemon socket, the sbx preflight) and hands the facts to the
//! pure [`evaluate`], which decides levels and details with no I/O. The tests
//! build [`DoctorInputs`] by hand and call [`evaluate`] directly, so they are
//! hermetic whatever tmux, sbx or daemon the host has.

use anyhow::Result;

use crate::cli::palette::{self, ColorDepth};

#[path = "doctor_approvals.rs"]
mod doctor_approvals;
#[path = "doctor_config.rs"]
mod doctor_config;
#[path = "doctor_daemon.rs"]
mod doctor_daemon;
#[path = "doctor_diagnose.rs"]
mod doctor_diagnose;
#[path = "doctor_secrets.rs"]
mod doctor_secrets;
#[path = "doctor_skills.rs"]
mod doctor_skills;
use doctor_approvals::approvals_check;
use doctor_config::{binary_present, config_check};
use doctor_daemon::{daemon_check, daemon_status};
use doctor_diagnose::diagnose_check;
use doctor_secrets::secrets_check;
use doctor_skills::{SkillsForCheck, skills_check};

/// How ready one check says the host is. `Warn` is reported, never counted
/// against the exit code: doctor checks readiness, not uptime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

/// One readiness check: what was probed, what was found, and (when there is a
/// concrete remedy) how to fix it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub detail: String,
    pub fix: Option<String>,
}

impl Check {
    fn ok(name: &'static str, detail: impl Into<String>) -> Self {
        Check {
            name,
            level: Level::Ok,
            detail: detail.into(),
            fix: None,
        }
    }

    fn warn(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Check {
            name,
            level: Level::Warn,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }

    fn fail(name: &'static str, detail: impl Into<String>, fix: Option<String>) -> Self {
        Check {
            name,
            level: Level::Fail,
            detail: detail.into(),
            fix,
        }
    }
}

/// The facts every check reads, gathered once by [`gather`]. Plain data, so
/// `evaluate` stays pure and the tests can hand-build it.
#[derive(Debug, Clone, PartialEq)]
pub struct DoctorInputs {
    /// Each `Error` diagnostic's `Display` text from the config report.
    pub config_errors: Vec<String>,
    /// Each `Warning` diagnostic's `Display` text from the config report.
    pub config_warnings: Vec<String>,
    /// The default model's resolved key: empty when absent.
    pub api_key: String,
    /// The env var holding the default provider's key ("" for local providers).
    pub api_key_env_var: &'static str,
    /// The default provider's name, for the api-key detail.
    pub api_provider: String,
    /// The login shell PTY hosts start (`shell::login_shell()`).
    pub login_shell: String,
    /// The login shell exists and is executable.
    pub shell_executable: bool,
    /// The daemon's liveness, already probed.
    pub daemon_running: bool,
    /// The daemon answered the socket but not like a DaemonEye daemon.
    pub daemon_unresponsive: bool,
    /// The daemon's status says its own binary was replaced on disk.
    pub daemon_exe_replaced: bool,
    /// `[sandbox] enabled`.
    pub sandbox_enabled: bool,
    /// The sbx preflight's version line when it ran and passed; `None` when
    /// the sandbox is disabled or preflight did not run.
    pub sandbox_preflight_ok: Option<String>,
    /// The `SbxUnavailable` operator-facing reason when preflight ran and
    /// failed.
    pub sandbox_unavailable: Option<String>,
    /// How many `[hosts.*]` entries are configured.
    pub host_count: usize,
    /// Whether `ssh` is on `PATH`.
    pub ssh_present: bool,
    /// Whether the `tmux` binary is on `PATH`.
    pub tmux_present: bool,
    /// Whether `$TMUX` is set (inside a tmux session).
    pub inside_tmux: bool,
    /// The status-bar glyph dialect the session actually speaks (M37 02a):
    /// the configured one, ASCII when the locale is not UTF-8.
    pub glyphs: String,
    /// One entry per installed root-owned sudo copy, with its drift against
    /// `~/.daemoneye/scripts/`.
    pub sudo_script_copies: Vec<crate::scripts::CopyDriftEntry>,
    /// Every configured MCP server: its name, transport, command / url and
    /// the bearer token's variable name, with the problems
    /// `validate_mcp()` found (M44 04b).
    pub mcp_servers: Vec<McpServerForCheck>,
    /// One `(label, answer)` pair per kit the profiles name, in the order
    /// `kits_to_validate` lists them. Filled only when the sandbox preflight
    /// passed.
    pub kits: Vec<(String, crate::daemon::executor::sbx::KitValidation)>,
    /// The global secrets `sbx secret ls -g --json` listed, by label.
    /// Filled only when the sandbox preflight passed.
    pub global_secrets: Vec<String>,
    /// The service names the sbx credential binding file
    /// (`~/.config/sbx/credentials.yaml`, read only) lists: the global
    /// secrets a fitted kit's binding names, which are expected.
    pub bound_services: Vec<String>,
    /// The reason `read_bound_services` could not answer, when the binding
    /// file exists but could not be read or understood.
    pub bound_services_error: Option<String>,
    /// One `(label, answer)` pair per profile secret: the label, and the
    /// `SandboxSecret::check()` result.
    pub profile_secrets: Vec<(String, Result<(), String>)>,
    /// Every `from_env` variable a profile names that is unset or empty in
    /// doctor's own environment. The daemon's environment may differ.
    pub unset_from_env: Vec<String>,
    /// The `sbx diagnose --json` answer when it ran; `None` when the sandbox
    /// is disabled or the call failed. Filled whatever preflight said —
    /// diagnose explains a preflight failure too.
    pub sandbox_diagnose: Option<doctor_diagnose::DiagnoseReport>,
    /// The installed skills' facts for the `skills` row (M47 11).
    pub skills: Option<SkillsForCheck>,
    /// `[skills] enabled`.
    pub skills_enabled: bool,
    /// The `[approvals]` section, for the `approvals` row (M51 08a).
    pub approvals: crate::config::ApprovalsConfig,
}

/// The facts the `mcp` doctor row needs about one configured server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerForCheck {
    pub name: String,
    pub transport: crate::config::McpTransport,
    pub command: Option<String>,
    pub url: Option<String>,
    /// The bearer token's variable name, when its `Secret` is the env form.
    pub bearer_token_env: Option<String>,
    pub enabled: bool,
    /// The problems `Config::validate_mcp()` named for this entry.
    pub problems: Vec<String>,
}

impl Default for DoctorInputs {
    fn default() -> Self {
        Self {
            config_errors: Vec::new(),
            config_warnings: Vec::new(),
            api_key: String::new(),
            api_key_env_var: "",
            api_provider: "anthropic".to_string(),
            login_shell: String::new(),
            shell_executable: false,
            daemon_running: false,
            daemon_unresponsive: false,
            daemon_exe_replaced: false,
            sandbox_enabled: false,
            sandbox_preflight_ok: None,
            sandbox_unavailable: None,
            host_count: 0,
            ssh_present: false,
            tmux_present: false,
            inside_tmux: false,
            glyphs: String::new(),
            sudo_script_copies: Vec::new(),
            mcp_servers: Vec::new(),
            kits: Vec::new(),
            global_secrets: Vec::new(),
            bound_services: Vec::new(),
            bound_services_error: None,
            profile_secrets: Vec::new(),
            unset_from_env: Vec::new(),
            sandbox_diagnose: None,
            skills: None,
            skills_enabled: true,
            approvals: crate::config::ApprovalsConfig::default(),
        }
    }
}

/// The 1 when any check is `Fail`, the 0 otherwise.
pub fn exit_code(checks: &[Check]) -> i32 {
    if checks.iter().any(|c| c.level == Level::Fail) {
        1
    } else {
        0
    }
}

/// The pure decision: facts in, checks out, in the Spec's fixed order.
pub fn evaluate(inputs: &DoctorInputs) -> Vec<Check> {
    vec![
        config_check(inputs),
        api_key_check(inputs),
        shell_check(inputs),
        daemon_check(inputs),
        sandbox_check(inputs),
        diagnose_check(inputs),
        kits_check(inputs),
        secrets_check(inputs),
        hosts_check(inputs),
        mcp_check(inputs),
        skills_check(inputs),
        tmux_check(inputs),
        glyphs_check(inputs),
        sudo_scripts_check(inputs),
        approvals_check(&inputs.approvals),
    ]
}

/// The dialect the status bar speaks and a one-line sample of its glyphs, so
/// the user sees what their terminal does with the set before they rely on
/// it. Always an `Ok` row: a dialect choice is a preference, not a problem.
fn glyphs_check(inputs: &DoctorInputs) -> Check {
    Check::ok("status bar glyphs", inputs.glyphs.clone())
}

/// One doctor row over the installed root-owned sudo copies. The copy stays
/// authoritative; this only makes drift from the source script visible.
/// `Warn` never changes the exit code.
pub fn sudo_scripts_check(inputs: &DoctorInputs) -> Check {
    let drifted: Vec<&crate::scripts::CopyDriftEntry> = inputs
        .sudo_script_copies
        .iter()
        .filter(|e| !matches!(e.drift, crate::scripts::CopyDrift::Current))
        .collect();
    if drifted.is_empty() {
        return Check::ok(
            "sudo scripts",
            if inputs.sudo_script_copies.is_empty() {
                "no sudo copies installed".to_string()
            } else {
                format!(
                    "{} installed sudo copy(ies) match their source",
                    inputs.sudo_script_copies.len()
                )
            },
        );
    }
    let named: Vec<String> = drifted
        .iter()
        .map(|e| {
            format!(
                "{} ({})",
                e.name,
                match e.drift {
                    crate::scripts::CopyDrift::Stale => "stale",
                    crate::scripts::CopyDrift::Orphaned => "source removed",
                    crate::scripts::CopyDrift::Unknown => "cannot compare (unreadable)",
                    crate::scripts::CopyDrift::Current => "current",
                }
            )
        })
        .collect();
    Check::warn(
        "sudo scripts",
        format!("sudo copies differ from their source: {}", named.join(", ")),
        "re-run `daemoneye install-sudoers <name>` for each stale copy",
    )
}

/// The dialect name and its glyph sample, `name · sample`, with the locale
/// rule applied — the same set the chat bar would speak in this environment.
fn glyph_report_line() -> String {
    let utf8 = crate::cli::status_bar::locale_is_utf8(
        std::env::var("LANG").ok().as_deref(),
        std::env::var("LC_ALL").ok().as_deref(),
        std::env::var("LC_CTYPE").ok().as_deref(),
    );
    let configured = crate::config::Config::load()
        .ok()
        .map_or(&crate::cli::status_glyphs::EMOJI, |cfg| {
            cfg.chat.glyph_set()
        });
    let set = crate::cli::status_bar::glyph_set_for_locale(configured, utf8);
    let forced = if utf8 {
        String::new()
    } else {
        " (locale is not UTF-8 — ASCII forced)".to_string()
    };
    format!(
        "{}{forced} · {}",
        crate::cli::status_bar::glyph_set_name(set),
        crate::cli::status_glyphs::glyph_sample(set)
    )
}

fn api_key_check(inputs: &DoctorInputs) -> Check {
    if !inputs.api_key.is_empty() {
        return Check::ok("api key", format!("set ({})", inputs.api_provider));
    }
    let fix = if inputs.api_key_env_var.is_empty() {
        format!(
            "ask DaemonEye in `daemoneye chat` to set models.default.api_key (it \
             prompts privately), or run `daemoneye config set-secret \
             models.default.api_key` ({})",
            inputs.api_provider
        )
    } else {
        format!(
            "export {}=<your-key> (or ask DaemonEye to set models.default.api_key)",
            inputs.api_key_env_var
        )
    };
    Check::fail(
        "api key",
        format!("no key for provider {}", inputs.api_provider),
        Some(fix),
    )
}

fn shell_check(inputs: &DoctorInputs) -> Check {
    if inputs.shell_executable {
        Check::ok("shell", inputs.login_shell.clone())
    } else {
        Check::fail(
            "shell",
            format!("{} not found or not executable", inputs.login_shell),
            Some("set SHELL to an existing shell".to_string()),
        )
    }
}

fn sandbox_check(inputs: &DoctorInputs) -> Check {
    if !inputs.sandbox_enabled {
        return Check::ok("sandbox", "disabled");
    }
    if let Some(version) = &inputs.sandbox_preflight_ok {
        return Check::ok("sandbox", version.clone());
    }
    match &inputs.sandbox_unavailable {
        Some(reason) => Check::fail("sandbox", reason.clone(), None),
        None => Check::fail(
            "sandbox",
            "enabled but its preflight never ran".to_string(),
            None,
        ),
    }
}

/// One doctor row over the kits the profiles name. Validates each local kit
/// with `sbx kit validate`, with that profile's arguments for it. FAIL on an
/// invalid kit; WARN when a kit could not be checked (the sandbox is
/// unavailable, or sbx gave no readable answer) — never silently OK.
fn kits_check(inputs: &DoctorInputs) -> Check {
    use crate::daemon::executor::sbx::KitValidation;
    if !inputs.sandbox_enabled {
        return Check::ok("kits", "sandbox disabled");
    }
    if inputs.sandbox_preflight_ok.is_none() {
        let reason = inputs
            .sandbox_unavailable
            .as_deref()
            .unwrap_or("the sandbox is unavailable");
        return Check::warn(
            "kits",
            format!("not checked: {reason}"),
            "fix the sandbox, then re-run daemoneye doctor",
        );
    }
    let invalid: Vec<String> = inputs
        .kits
        .iter()
        .filter_map(|(label, v)| match v {
            KitValidation::Invalid { error } => Some(format!("{label}: {error}")),
            _ => None,
        })
        .collect();
    if !invalid.is_empty() {
        return Check::fail("kits", invalid.join("; "), None);
    }
    let unchecked: Vec<String> = inputs
        .kits
        .iter()
        .filter_map(|(label, v)| match v {
            KitValidation::Unchecked { reason } => Some(format!("{label}: {reason}")),
            _ => None,
        })
        .collect();
    if !unchecked.is_empty() {
        return Check::warn(
            "kits",
            format!("not checked: {}", unchecked.join("; ")),
            "run `sbx kit validate --json <reference>` to see why the answer was unreadable",
        );
    }
    let warnings: usize = inputs
        .kits
        .iter()
        .filter_map(|(_, v)| match v {
            KitValidation::Valid { warnings } => Some(warnings.len()),
            _ => None,
        })
        .sum();
    let count = if inputs.kits.len() == 1 {
        "1 valid".to_string()
    } else {
        format!("{} valid", inputs.kits.len())
    };
    Check::ok(
        "kits",
        if warnings > 0 {
            format!("{count} ({warnings} warnings)")
        } else {
            count
        },
    )
}

fn hosts_check(inputs: &DoctorInputs) -> Check {
    if inputs.host_count == 0 {
        return Check::ok("hosts", "none configured");
    }
    let count = if inputs.host_count == 1 {
        "1 host".to_string()
    } else {
        format!("{} hosts", inputs.host_count)
    };
    if inputs.ssh_present {
        Check::ok("hosts", format!("{count} configured; ssh found"))
    } else {
        Check::fail(
            "hosts",
            format!("{count} configured but ssh is not on PATH"),
            Some("install openssh-clients or add ssh to PATH".to_string()),
        )
    }
}

/// One doctor row over the configured MCP servers (M44 04b): reads the
/// config, never the daemon, and is never a `Fail`.
fn mcp_check(inputs: &DoctorInputs) -> Check {
    if inputs.mcp_servers.is_empty() {
        return Check::ok("mcp", "none configured");
    }
    let mut warns: Vec<String> = Vec::new();
    let invalid: Vec<String> = inputs
        .mcp_servers
        .iter()
        .filter(|s| !s.problems.is_empty())
        .map(|s| format!("{}: {}", s.name, s.problems.join("; ")))
        .collect();
    if !invalid.is_empty() {
        warns.push(format!(
            "{} invalid — {}",
            invalid.len(),
            invalid.join("; ")
        ));
    }
    for s in &inputs.mcp_servers {
        if !s.enabled || !s.problems.is_empty() {
            continue;
        }
        match s.transport {
            crate::config::McpTransport::Stdio => {
                if let Some(command) = &s.command
                    && !command.starts_with('/')
                    && !crate::util::on_path(command)
                {
                    warns.push(format!(
                        "{name}: command {command:?} is not on PATH — the daemon will \
                             not find it unless its environment differs",
                        name = s.name
                    ));
                }
            }
            crate::config::McpTransport::Http => {
                if let Some(var) = &s.bearer_token_env
                    && std::env::var_os(var).is_none()
                {
                    warns.push(format!(
                        "{name}: bearer_token {var:?} is not set in this shell — \
                             the daemon's environment may differ",
                        name = s.name
                    ));
                }
            }
        }
    }
    let count = format!(
        "{} configured",
        if inputs.mcp_servers.len() == 1 {
            "1 server".to_string()
        } else {
            format!("{} servers", inputs.mcp_servers.len())
        }
    );
    if warns.is_empty() {
        Check::ok("mcp", count)
    } else {
        Check::warn(
            "mcp",
            format!("{count}; {}", warns.join("; ")),
            "ask DaemonEye in `daemoneye chat` to fix the [mcp.servers.*] entries \
             (config keys can also be set with `daemoneye config set`)",
        )
    }
}

fn tmux_check(inputs: &DoctorInputs) -> Check {
    match (inputs.tmux_present, inputs.inside_tmux) {
        (false, false) => Check::ok("tmux", "not installed (optional)"),
        (true, false) => Check::ok("tmux", "installed; not inside a session"),
        (true, true) => Check::ok(
            "tmux",
            "inside a session; the chat client uses it as its terminal",
        ),
        (false, true) => Check::warn(
            "tmux",
            "$TMUX is set but the tmux binary is missing",
            "install tmux or unset $TMUX".to_string(),
        ),
    }
}

/// The facts the `mcp` doctor row needs, from the loaded config (M44 04b).
fn mcp_server_facts(cfg: &crate::config::Config) -> Vec<McpServerForCheck> {
    cfg.mcp
        .servers
        .iter()
        .map(|(name, entry)| McpServerForCheck {
            name: name.clone(),
            transport: entry.transport.kind(),
            command: entry.stdio().map(|s| s.command.clone()),
            url: entry.http().map(|h| h.url.clone()),
            bearer_token_env: entry
                .http()
                .and_then(|h| h.bearer_token.as_ref())
                .and_then(|s| s.env_name().map(str::to_string)),
            enabled: entry.enabled,
            problems: entry.problems(name),
        })
        .collect()
}

/// The I/O side: run every probe, keep going when one errors, hand the facts
/// to [`evaluate`]. Never fails as a whole — a probe that errors becomes that
/// check's `Fail` or `Warn`.
pub async fn gather() -> DoctorInputs {
    let check = crate::config::Config::check_file();
    let path = crate::config::etc_dir().join("config.toml");
    let mut config_errors: Vec<String> = check
        .diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .map(|d| d.to_string())
        .collect();
    let mut config_warnings: Vec<String> = check.warnings().map(|d| d.to_string()).collect();
    let (
        api_key,
        api_key_env_var,
        api_provider,
        sandbox_cfg,
        host_count,
        mcp_servers,
        cfg_skills_enabled,
        cfg_approvals,
    ) = match check.into_config(&path) {
        Ok(cfg) => {
            doctor_config::add_workspace(&cfg, &mut config_errors, &mut config_warnings);
            let model = cfg.resolve_model(None);
            let skills_enabled = cfg.skills.enabled;
            (
                model.resolve_api_key(),
                model.api_key_env_var(),
                model.provider.name().to_string(),
                cfg.sandbox.clone(),
                cfg.hosts.len(),
                mcp_server_facts(&cfg),
                skills_enabled,
                cfg.approvals.clone(),
            )
        }
        // A broken config fails only the config check; the rest of the
        // probes still run, because doctor reports rather than stops.
        Err(_) => (
            String::new(),
            "",
            "anthropic".to_string(),
            crate::config::SandboxConfig::default(),
            0,
            Vec::new(),
            true,
            crate::config::ApprovalsConfig::default(),
        ),
    };

    let daemon = crate::daemon::daemon_liveness().await;
    let login_shell = crate::shell::login_shell();
    let shell_executable = doctor_config::login_shell_executable(&login_shell);

    let mut inputs = DoctorInputs {
        config_errors,
        config_warnings,
        api_key,
        api_key_env_var,
        api_provider,
        login_shell,
        shell_executable,
        daemon_running: daemon == crate::daemon::DaemonLiveness::Running,
        daemon_unresponsive: matches!(
            daemon,
            crate::daemon::DaemonLiveness::Unresponsive | crate::daemon::DaemonLiveness::Confused
        ),
        daemon_exe_replaced: daemon == crate::daemon::DaemonLiveness::Running
            && daemon_status().await.is_some_and(|r| r.exe_replaced),
        sandbox_enabled: sandbox_cfg.enabled,
        sandbox_preflight_ok: None,
        sandbox_unavailable: None,
        host_count,
        ssh_present: binary_present("ssh"),
        tmux_present: binary_present("tmux"),
        inside_tmux: std::env::var("TMUX").is_ok_and(|v| !v.is_empty()),
        glyphs: glyph_report_line(),
        sudo_script_copies: crate::scripts::installed_copies_drift(
            crate::scripts::root_script_path("x")
                .parent()
                .unwrap_or_else(|| std::path::Path::new("/usr/local/libexec/daemoneye")),
            &crate::scripts::scripts_dir(),
        ),
        mcp_servers,
        kits: Vec::new(),
        global_secrets: Vec::new(),
        bound_services: Vec::new(),
        bound_services_error: None,
        profile_secrets: Vec::new(),
        unset_from_env: Vec::new(),
        sandbox_diagnose: None,
        skills: None,
        skills_enabled: cfg_skills_enabled,
        approvals: cfg_approvals,
    };

    if inputs.sandbox_enabled {
        let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
        let run = crate::shell::real_runner(program);
        match crate::daemon::executor::sbx_lifecycle::preflight(&run).await {
            Ok(version) => inputs.sandbox_preflight_ok = Some(version),
            Err(reason) => {
                inputs.sandbox_unavailable =
                    Some(crate::daemon::executor::sbx::describe_unavailable(&reason))
            }
        }
        let answered = run(doctor_diagnose::diagnose_args()).await;
        inputs.sandbox_diagnose = doctor_diagnose::parse_diagnose(&answered.stdout);
        if inputs.sandbox_preflight_ok.is_some() {
            for crate::daemon::executor::sbx_lifecycle::KitCheck {
                label,
                reference,
                args,
            } in crate::daemon::executor::sbx_lifecycle::kits_to_validate(
                &sandbox_cfg,
                &crate::config::kits_dir(),
            ) {
                let answer =
                    crate::daemon::executor::sbx_lifecycle::validate_kit(&run, &reference, &args)
                        .await;
                inputs.kits.push((label, answer));
            }
            inputs.global_secrets = doctor_secrets::global_secret_labels(&run).await;
            match doctor_secrets::read_bound_services(
                &crate::daemon::executor::sbx_lifecycle::mount_home(),
            ) {
                Ok(services) => inputs.bound_services = services,
                Err(e) => inputs.bound_services_error = Some(e),
            }
        }
    }
    inputs.skills = Some(doctor_skills::SkillsForCheck::collect(
        &crate::config::skills_dir(),
    ));
    for profile in sandbox_cfg.profile.values() {
        for secret in &profile.secrets {
            inputs
                .profile_secrets
                .push((secret.label(), secret.check()));
            if let crate::config::SecretSource::FromEnv(var) = &secret.source
                && std::env::var(var).map(|v| v.is_empty()) != Ok(false)
            {
                inputs.unset_from_env.push(var.clone());
            }
        }
    }
    inputs
}

// ── Colour helpers (the same palette status.rs renders with) ─────────────────

fn depth() -> ColorDepth {
    static DEPTH: std::sync::OnceLock<ColorDepth> = std::sync::OnceLock::new();
    *DEPTH.get_or_init(palette::detect_from_env)
}

fn c_ok(s: &str) -> String {
    format!(
        "{}{s}\x1b[0m",
        palette::sgr_fg(depth(), (80, 210, 130), 78, 92)
    )
}
fn c_warn(s: &str) -> String {
    format!(
        "{}{s}\x1b[0m",
        palette::sgr_fg(depth(), (250, 190, 50), 214, 93)
    )
}
fn c_err(s: &str) -> String {
    format!(
        "{}{s}\x1b[0m",
        palette::sgr_fg(depth(), (230, 80, 80), 167, 91)
    )
}
fn c_dim(s: &str) -> String {
    format!(
        "{}{s}\x1b[0m",
        palette::sgr_fg(depth(), (80, 80, 105), 60, 90)
    )
}

fn level_tag(level: Level) -> String {
    match level {
        Level::Ok => c_ok("OK "),
        Level::Warn => c_warn("WARN"),
        Level::Fail => c_err("FAIL"),
    }
}

/// Print one line per check plus the `fix:` hints and the summary line.
fn print_report(checks: &[Check]) {
    let mut failed = 0usize;
    let mut warned = 0usize;
    for check in checks {
        println!(
            "{}  {}: {}",
            level_tag(check.level),
            check.name,
            check.detail
        );
        if let Some(fix) = &check.fix {
            println!("         fix: {}", c_dim(fix));
        }
        match check.level {
            Level::Fail => failed += 1,
            Level::Warn => warned += 1,
            Level::Ok => {}
        }
    }
    let ok = checks.len() - failed - warned;
    let failed_s = if failed > 0 {
        c_err(&format!("{failed} failed"))
    } else {
        c_ok(&format!("{failed} failed"))
    };
    println!(
        "\n{}  {}  {}",
        c_ok(&format!("{ok} ok")),
        c_warn(&format!("{warned} warn")),
        failed_s
    );
}

/// `daemoneye doctor` — run the checks, print them, exit with [`exit_code`].
pub async fn run_doctor() -> Result<()> {
    let inputs = gather().await;
    let checks = evaluate(&inputs);
    print_report(&checks);
    let code = exit_code(&checks);
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn inputs_base() -> DoctorInputs {
        DoctorInputs {
            config_errors: Vec::new(),
            config_warnings: Vec::new(),
            api_key: "sk-test".to_string(),
            api_key_env_var: "ANTHROPIC_API_KEY",
            api_provider: "anthropic".to_string(),
            login_shell: "/bin/bash".to_string(),
            shell_executable: true,
            daemon_running: true,
            daemon_unresponsive: false,
            daemon_exe_replaced: false,
            sandbox_enabled: false,
            sandbox_preflight_ok: None,
            sandbox_unavailable: None,
            host_count: 0,
            ssh_present: true,
            tmux_present: false,
            inside_tmux: false,
            glyphs: "emoji".to_string(),
            sudo_script_copies: Vec::new(),
            mcp_servers: Vec::new(),
            kits: Vec::new(),
            global_secrets: Vec::new(),
            bound_services: Vec::new(),
            bound_services_error: None,
            profile_secrets: Vec::new(),
            unset_from_env: Vec::new(),
            sandbox_diagnose: None,
            skills: None,
            skills_enabled: true,
            approvals: crate::config::ApprovalsConfig::default(),
        }
    }

    pub(super) fn mcp_server(
        name: &str,
        transport: crate::config::McpTransport,
    ) -> McpServerForCheck {
        McpServerForCheck {
            name: name.to_string(),
            transport,
            command: None,
            url: None,
            bearer_token_env: None,
            enabled: true,
            problems: Vec::new(),
        }
    }

    fn find<'a>(checks: &'a [Check], name: &str) -> &'a Check {
        checks
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("no {name} check in {checks:?}"))
    }

    #[test]
    fn doctor_passes_on_a_host_without_tmux() {
        let inputs = DoctorInputs {
            tmux_present: false,
            inside_tmux: false,
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        assert!(
            checks.iter().all(|c| c.level != Level::Fail),
            "no check may fail on a healthy tmux-less host: {checks:?}"
        );
        let tmux = find(&checks, "tmux");
        assert_eq!(tmux.level, Level::Ok);
        assert!(
            tmux.detail.contains("optional"),
            "the tmux detail must say optional: {}",
            tmux.detail
        );
        assert_eq!(exit_code(&checks), 0);
    }

    #[test]
    fn doctor_fails_on_a_missing_api_key() {
        let inputs = DoctorInputs {
            api_key: String::new(),
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let key = find(&checks, "api key");
        assert_eq!(key.level, Level::Fail);
        let fix = key.fix.as_deref().expect("the api-key fix must exist");
        assert!(
            fix.contains("ANTHROPIC_API_KEY"),
            "the fix must name the env var: {fix}"
        );
        assert_eq!(exit_code(&checks), 1);
    }

    #[test]
    fn doctor_fails_when_the_sandbox_is_enabled_but_sbx_is_unavailable() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_unavailable: Some("sandbox unavailable: the OS keychain is locked".into()),
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let sandbox = find(&checks, "sandbox");
        assert_eq!(sandbox.level, Level::Fail);
        assert!(
            sandbox.detail.contains("keychain"),
            "the detail carries the SbxUnavailable reason: {}",
            sandbox.detail
        );
        assert_eq!(exit_code(&checks), 1);
    }

    #[test]
    fn doctor_warns_but_passes_when_the_daemon_is_down() {
        let inputs = DoctorInputs {
            daemon_running: false,
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let daemon = find(&checks, "daemon");
        assert_eq!(daemon.level, Level::Warn);
        assert_eq!(
            daemon.fix.as_deref(),
            Some("daemoneye daemon"),
            "the fix must name the start command"
        );
        assert_eq!(exit_code(&checks), 0);
    }

    #[test]
    fn doctor_never_fails_on_tmux() {
        for (present, inside, want) in [
            (false, false, (Level::Ok, "optional")),
            (true, false, (Level::Ok, "installed")),
            (true, true, (Level::Ok, "its terminal")),
            (false, true, (Level::Warn, "$TMUX")),
        ] {
            let inputs = DoctorInputs {
                tmux_present: present,
                inside_tmux: inside,
                ..inputs_base()
            };
            let checks = evaluate(&inputs);
            let tmux = find(&checks, "tmux");
            assert_eq!(
                tmux.level, want.0,
                "tmux present={present} inside={inside} must be {:?}",
                want.0
            );
            assert!(
                tmux.detail.contains(want.1),
                "detail must mention `{}`: {}",
                want.1,
                tmux.detail
            );
            assert_ne!(
                tmux.level,
                Level::Fail,
                "tmux never fails, at present={present} inside={inside}"
            );
        }
    }

    #[test]
    fn doctor_fails_on_hosts_without_ssh() {
        let inputs = DoctorInputs {
            host_count: 1,
            ssh_present: false,
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let hosts = find(&checks, "hosts");
        assert_eq!(hosts.level, Level::Fail);
        assert_eq!(exit_code(&checks), 1);
    }

    #[test]
    fn doctor_ok_on_hosts_with_ssh() {
        let inputs = DoctorInputs {
            host_count: 2,
            ssh_present: true,
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let hosts = find(&checks, "hosts");
        assert_eq!(hosts.level, Level::Ok);
        assert!(
            hosts.detail.contains('2'),
            "the detail names the count: {}",
            hosts.detail
        );
    }

    #[test]
    fn doctor_shell_fails_when_not_executable() {
        let inputs = DoctorInputs {
            login_shell: "/bin/nope".to_string(),
            shell_executable: false,
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let shell = find(&checks, "shell");
        assert_eq!(shell.level, Level::Fail);
        assert!(
            shell.detail.contains("/bin/nope"),
            "the detail names the shell: {}",
            shell.detail
        );
        assert_eq!(exit_code(&checks), 1);
    }

    #[test]
    fn doctor_sandbox_ok_carries_the_version_line() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("sbx v0.46.0".to_string()),
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let sandbox = find(&checks, "sandbox");
        assert_eq!(sandbox.level, Level::Ok);
        assert!(
            sandbox.detail.contains("v0.46.0"),
            "the Ok detail is the version line: {}",
            sandbox.detail
        );
    }

    #[test]
    fn doctor_local_provider_key_never_fails() {
        let inputs = DoctorInputs {
            api_key: "local".to_string(),
            api_key_env_var: "",
            api_provider: "ollama".to_string(),
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        assert_eq!(find(&checks, "api key").level, Level::Ok);
    }

    #[test]
    fn doctor_orders_the_checks() {
        let checks = evaluate(&inputs_base());
        let names: Vec<&str> = checks.iter().map(|c| c.name).collect();
        assert_eq!(
            names,
            vec![
                "config",
                "api key",
                "shell",
                "daemon",
                "sandbox",
                "sbx diagnose",
                "kits",
                "secrets",
                "hosts",
                "mcp",
                "skills",
                "tmux",
                "status bar glyphs",
                "sudo scripts",
                "approvals"
            ],
            "the Spec's fixed order"
        );
    }

    #[test]
    fn sudo_scripts_check_ok_when_none_or_current() {
        let none = DoctorInputs {
            sudo_script_copies: Vec::new(),
            ..inputs_base()
        };
        let checks = evaluate(&none);
        let row = find(&checks, "sudo scripts");
        assert_eq!(row.level, Level::Ok, "no copies installed is Ok: {row:?}");
        assert!(
            !row.detail.contains("0 installed"),
            "the no-copies detail does not claim a match count: {}",
            row.detail
        );
        assert_eq!(exit_code(&checks), 0);

        let current = DoctorInputs {
            sudo_script_copies: vec![
                crate::scripts::CopyDriftEntry {
                    name: "alpha.sh".to_string(),
                    drift: crate::scripts::CopyDrift::Current,
                },
                crate::scripts::CopyDriftEntry {
                    name: "beta.sh".to_string(),
                    drift: crate::scripts::CopyDrift::Current,
                },
            ],
            ..inputs_base()
        };
        let checks = evaluate(&current);
        let row = find(&checks, "sudo scripts");
        assert_eq!(row.level, Level::Ok);
        assert!(
            row.detail.contains('2'),
            "the Ok detail shows the copy count: {}",
            row.detail
        );
        assert_eq!(exit_code(&checks), 0);
    }

    #[test]
    fn sudo_scripts_check_warns_naming_stale_and_orphaned() {
        let inputs = DoctorInputs {
            sudo_script_copies: vec![
                crate::scripts::CopyDriftEntry {
                    name: "stale.sh".to_string(),
                    drift: crate::scripts::CopyDrift::Stale,
                },
                crate::scripts::CopyDriftEntry {
                    name: "orphaned.sh".to_string(),
                    drift: crate::scripts::CopyDrift::Orphaned,
                },
            ],
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let row = find(&checks, "sudo scripts");
        assert_eq!(row.level, Level::Warn);
        assert!(
            row.detail.contains("stale.sh") && row.detail.contains("orphaned.sh"),
            "the detail names each drifted copy: {}",
            row.detail
        );
        let fix = row
            .fix
            .as_deref()
            .unwrap_or_else(|| panic!("the warn must carry a fix"));
        assert!(
            fix.contains("daemoneye install-sudoers"),
            "the fix names the install command: {fix}"
        );
        assert_eq!(exit_code(&checks), 0, "Warn never changes the exit code");
    }

    #[test]
    fn sudo_scripts_check_reports_unreadable_copies() {
        let inputs = DoctorInputs {
            sudo_script_copies: vec![crate::scripts::CopyDriftEntry {
                name: "dark.sh".to_string(),
                drift: crate::scripts::CopyDrift::Unknown,
            }],
            ..inputs_base()
        };
        let checks = evaluate(&inputs);
        let row = find(&checks, "sudo scripts");
        assert_eq!(
            row.level,
            Level::Warn,
            "an unreadable copy cannot be called matching: {row:?}"
        );
        assert!(
            row.detail.contains("dark.sh"),
            "the detail names the unreadable copy: {}",
            row.detail
        );
        assert!(
            !row.detail.contains("match"),
            "the detail does not claim the copy matches: {}",
            row.detail
        );
        assert!(
            row.detail.contains("unreadable") || row.detail.contains("cannot compare"),
            "the detail says the copy could not be compared: {}",
            row.detail
        );
        assert_eq!(exit_code(&checks), 0, "Warn never changes the exit code");
    }
}

#[cfg(test)]
mod mcp_tests {
    use super::tests::{inputs_base, mcp_server};
    use super::{DoctorInputs, Level, McpServerForCheck, exit_code, mcp_check};

    #[test]
    fn mcp_check_ok_when_none_configured() {
        let inputs = DoctorInputs {
            mcp_servers: Vec::new(),
            ..inputs_base()
        };
        let row = mcp_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "none configured");
    }

    #[test]
    fn mcp_check_ok_for_a_resolvable_command() {
        let inputs = DoctorInputs {
            mcp_servers: vec![McpServerForCheck {
                command: Some("sh".to_string()),
                ..mcp_server("sh-srv", crate::config::McpTransport::Stdio)
            }],
            ..inputs_base()
        };
        let row = mcp_check(&inputs);
        assert_eq!(row.level, Level::Ok, "sh is on PATH: {row:?}");
        assert_eq!(row.detail, "1 server configured");
    }

    #[test]
    fn mcp_check_warns_on_invalid_entries() {
        let inputs = DoctorInputs {
            mcp_servers: vec![
                McpServerForCheck {
                    problems: vec!["[mcp.servers.nourl] http transport needs a url".to_string()],
                    ..mcp_server("nourl", crate::config::McpTransport::Http)
                },
                mcp_server("fine", crate::config::McpTransport::Stdio),
            ],
            ..inputs_base()
        };
        let row = mcp_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(
            row.detail
                .contains("nourl: [mcp.servers.nourl] http transport needs a url"),
            "the warn names the problems: {row:?}"
        );
        assert_eq!(exit_code(&[row]), 0, "Warn never changes the exit code");
    }

    #[test]
    fn mcp_check_warns_on_a_command_not_on_path() {
        let inputs = DoctorInputs {
            mcp_servers: vec![McpServerForCheck {
                command: Some("de-no-such-cmd-xyz".to_string()),
                ..mcp_server("missing", crate::config::McpTransport::Stdio)
            }],
            ..inputs_base()
        };
        let row = mcp_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(
            row.detail.contains("missing") && row.detail.contains("de-no-such-cmd-xyz"),
            "the warn names the server and the command: {row:?}"
        );
    }

    #[test]
    fn mcp_check_warns_on_an_unset_token_variable() {
        let var = "DE_MCP_DOCTOR_UNSET_TOKEN_XYZ";
        if std::env::var_os(var).is_some() {
            panic!("{var} is set in this environment — the test needs it unset");
        }
        let inputs = DoctorInputs {
            mcp_servers: vec![McpServerForCheck {
                bearer_token_env: Some(var.to_string()),
                url: Some("https://127.0.0.1:9999/mcp".to_string()),
                ..mcp_server("remote", crate::config::McpTransport::Http)
            }],
            ..inputs_base()
        };
        let row = mcp_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(
            row.detail.contains(var) && row.detail.contains("may differ"),
            "the warn names the variable and the daemon's environment: {row:?}"
        );
        assert_eq!(exit_code(&[row]), 0, "Warn never changes the exit code");
    }
}

#[cfg(test)]
mod kits_tests {
    use super::tests::inputs_base;
    use super::{DoctorInputs, Level, exit_code, kits_check};
    use crate::daemon::executor::sbx::KitValidation;

    fn kit(label: &str, v: KitValidation) -> (String, KitValidation) {
        (label.to_string(), v)
    }

    #[test]
    fn kits_check_is_ok_when_the_sandbox_is_disabled() {
        let inputs = DoctorInputs {
            sandbox_enabled: false,
            kits: vec![kit(
                "argkit",
                KitValidation::Invalid {
                    error: "never read".to_string(),
                },
            )],
            ..inputs_base()
        };
        let row = kits_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "sandbox disabled", "{row:?}");
    }

    #[test]
    fn kits_check_warns_when_it_cannot_check() {
        let unavailable = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: None,
            sandbox_unavailable: Some("sandbox unavailable: the OS keychain is locked".into()),
            kits: Vec::new(),
            ..inputs_base()
        };
        let row = kits_check(&unavailable);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert_eq!(
            row.detail, "not checked: sandbox unavailable: the OS keychain is locked",
            "{row:?}"
        );

        let unreadable = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".into()),
            kits: vec![
                kit(
                    "daemoneye",
                    KitValidation::Valid {
                        warnings: Vec::new(),
                    },
                ),
                kit(
                    "argkit (profile researcher)",
                    KitValidation::Unchecked {
                        reason: "unreadable sbx kit validate output".to_string(),
                    },
                ),
            ],
            ..inputs_base()
        };
        let row = kits_check(&unreadable);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert_eq!(
            row.detail,
            "not checked: argkit (profile researcher): unreadable sbx kit validate output",
            "{row:?}"
        );
    }

    #[test]
    fn kits_check_fails_on_an_invalid_kit() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".into()),
            kits: vec![
                kit(
                    "daemoneye",
                    KitValidation::Valid {
                        warnings: Vec::new(),
                    },
                ),
                kit(
                    "argkit (profile researcher)",
                    KitValidation::Invalid {
                        error: "kit arg \"scripts_dir\": value \"bad path\" does not match \
                                pattern \"^/[A-Za-z0-9_/.-]+$\""
                            .to_string(),
                    },
                ),
            ],
            ..inputs_base()
        };
        let row = kits_check(&inputs);
        assert_eq!(row.level, Level::Fail, "{row:?}");
        assert_eq!(
            row.detail,
            "argkit (profile researcher): kit arg \"scripts_dir\": value \"bad path\" does not \
             match pattern \"^/[A-Za-z0-9_/.-]+$\"",
            "the fail names each invalid kit as <label>: <error>: {row:?}"
        );
        assert_eq!(exit_code(&[row]), 1);
    }

    #[test]
    fn kits_check_is_ok_when_every_kit_validates() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".into()),
            kits: vec![
                kit(
                    "daemoneye",
                    KitValidation::Valid {
                        warnings: Vec::new(),
                    },
                ),
                kit(
                    "argkit (profile researcher)",
                    KitValidation::Valid {
                        warnings: vec!["deprecated arg".to_string()],
                    },
                ),
            ],
            ..inputs_base()
        };
        let row = kits_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "2 valid (1 warnings)", "{row:?}");

        let quiet = DoctorInputs {
            kits: vec![kit(
                "daemoneye",
                KitValidation::Valid {
                    warnings: Vec::new(),
                },
            )],
            ..inputs.clone()
        };
        let row = kits_check(&quiet);
        assert_eq!(row.detail, "1 valid", "{row:?}");
        assert_eq!(exit_code(&[row]), 0);
    }
}
