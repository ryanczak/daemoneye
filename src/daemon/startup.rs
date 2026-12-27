//! Daemon startup: `run_daemon` and the background tasks it spawns.

#[path = "startup_tasks.rs"]
mod tasks;

use super::server::handle_client;
use super::session::SessionStore;
use super::utils::log_event;
use super::{DaemonState, instance, ready};
use crate::config::ModelProvider;
use crate::config::{Config, default_socket_path};
use crate::daemon::run::RunRegistry;
use crate::scheduler::ScheduleStore;
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::net::UnixListener;

use tasks::{
    spawn_program_notices_task, spawn_scheduler_task, spawn_session_cleanup_task,
    spawn_session_counters_task, spawn_webhook_task,
};

/// The startup host warnings (M37 phase-06): each entry whose `ssh` names the
/// daemon's own machine — that entry's `host:` is refused by the host gate.
/// The other host and MCP problems are in the startup config report.
fn warn_host_problems(startup_config: &crate::config::Config) {
    for warn in startup_config.self_host_problems(&crate::daemon::utils::daemon_hostname()) {
        log::warn!("{warn}");
    }
}

/// Reconcile the schedule store right after it loads: jobs a daemon restart
/// left `Running` must not stay `Running` forever.
fn recover_schedules(store: &ScheduleStore) {
    let recovered = store.recover_interrupted();
    if !recovered.is_empty() {
        log::info!(
            "Scheduler startup recovery: {} job(s) reconciled",
            recovered.len()
        );
    }
}

/// Remove pipe logs and stop sentinels left behind by a previous daemon run.
fn sweep_stale_var_run_artifacts() {
    if let Ok(entries) = std::fs::read_dir(crate::config::pipe_log_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("de-pipe-") && name_str.ends_with(".log") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(crate::config::var_run_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if crate::daemon::run::is_stop_sentinel_name(&name.to_string_lossy()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Load the daemon's config at startup and log the report's warnings, each
/// once. A file with an `Error` runs on the defaults (and the ghost
/// foreground gate fails closed), except a file that still sets a removed
/// key: that refuses the start.
fn load_startup_config() -> Result<Config> {
    let (loaded, warnings) = startup_config();
    for line in &warnings {
        log::warn!("{line}");
    }
    loaded
}

/// The start path's config load: the config (or the refusal), and the
/// report's `Warning` diagnostics in their `Display` form, each once.
fn startup_config() -> (Result<Config>, Vec<String>) {
    let check = Config::check_file();
    let warnings: Vec<String> = check.warnings().map(|d| d.to_string()).collect();
    let loaded = match check.into_config(&crate::config::etc_dir().join("config.toml")) {
        Ok(cfg) => {
            crate::config::set_startup_error(Ok(()));
            Ok(cfg)
        }
        Err(e) => {
            if e.downcast_ref::<crate::config::RemovedKeysError>()
                .is_some()
            {
                log::error!("{e:#}");
                return (Err(e), warnings);
            }
            log::error!("Failed to load config, using defaults: {e:#}");
            crate::config::set_startup_error(Err(anyhow::anyhow!("{e:#}")));
            Ok(Config::default())
        }
    };
    (loaded, warnings)
}

fn init_logging_and_stdio(log_file: &Option<PathBuf>) -> Result<()> {
    if let Err(e) =
        env_logger::Builder::from_env(env_logger::Env::new().filter_or("DAEMONEYE_LOG", "info"))
            .write_style(env_logger::WriteStyle::Never)
            .format(|buf, record| {
                use std::io::Write;
                let ts = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
                writeln!(buf, "{} {:5} {}", ts, record.level(), record.args())
            })
            .try_init()
    {
        eprintln!(
            "daemoneye: logger already initialised: {e} — continuing with the existing logger"
        );
    }

    if let Some(path) = log_file {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("Failed to open log file {}", path.display()))?;
        use std::os::unix::io::AsRawFd;
        let fd = file.as_raw_fd();
        unsafe {
            if libc::dup2(fd, 1) < 0 {
                return Err(std::io::Error::last_os_error()).context(format!(
                    "dup2(log_fd → stdout) failed for {}",
                    path.display()
                ));
            }
            if libc::dup2(fd, 2) < 0 {
                return Err(std::io::Error::last_os_error()).context(format!(
                    "dup2(log_fd → stderr) failed for {}",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

fn validate_and_init_config(startup_config: &Config) -> Result<()> {
    warn_host_problems(startup_config);
    // The workspace check (M46 05b) reports and never refuses the start.
    for d in crate::daemon::workspace_check::check_workspace(startup_config) {
        match d.severity {
            crate::config::Severity::Error => log::error!("{d}"),
            crate::config::Severity::Warning => log::warn!("{d}"),
        }
    }

    for warn in crate::daemon::utils::retention_warnings(startup_config) {
        log::warn!(
            "retention off for {}: {} — {}",
            warn.artifact_class,
            warn.config_key,
            warn.suggestion,
        );
    }

    crate::ai::filter::init_masking(&startup_config.masking.extra_patterns);
    crate::ai::init_stream_timeouts(startup_config.ai.stream_timeouts());

    if let Err(e) = crate::memory::migrate_namespace() {
        log::warn!("Memory namespace migration failed: {e}");
    }

    sweep_stale_var_run_artifacts();

    let default_model = startup_config.resolve_model(None);
    let api_key = default_model.resolve_api_key();
    if api_key.is_empty() {
        let env_var = default_model.api_key_env_var();
        anyhow::bail!(
            "No API key found for provider '{provider}'.\n\
             Export {env_var}=<your-key>, or run\n  \
             daemoneye config set-secret models.default.api_key",
            provider = default_model.provider,
            env_var = env_var,
        );
    }
    match default_model.provider {
        ModelProvider::Anthropic if !api_key.starts_with("sk-ant-") => {
            log::warn!(
                "API key for provider 'anthropic' should start with 'sk-ant-'. \
                 The configured key may be invalid — check your config."
            );
        }
        ModelProvider::Openai(_) if !api_key.starts_with("sk-") => {
            log::warn!(
                "API key for provider 'openai' should start with 'sk-'. \
                 The configured key may be invalid — check your config."
            );
        }
        ModelProvider::Gemini | ModelProvider::Ollama(_) | ModelProvider::Lmstudio(_) => {}
        ModelProvider::Anthropic | ModelProvider::Openai(_) => {}
    }
    log::info!(
        "Provider: {} / {}",
        default_model.provider,
        default_model.model
    );
    Ok(())
}

/// Does the startup sweep run? Only after a preflight that passed: the
/// sweep's `sbx ls` starts a stopped daemon, so sweeping after a failed
/// preflight would undo the warning it just logged.
fn sweep_after_preflight(warning: Option<&str>) -> bool {
    warning.is_none()
}

fn adopt_shells_and_sandboxes(
    sandboxes: std::sync::Arc<crate::daemon::executor::ghost_sandbox::SandboxState>,
    sandbox_enabled: bool,
) -> crate::shell::ShellRegistry {
    let swept = crate::shell::sweep_stale(&crate::config::shells_dir());
    if !swept.is_empty() {
        let ids: Vec<&str> = swept.iter().map(|id| id.as_str()).collect();
        log::info!(
            "shell registry: swept {} dead host(s): {ids:?}",
            swept.len()
        );
    }
    let reg = crate::shell::ShellRegistry::default();
    let adopted = crate::shell::adopt_at_startup(
        &reg,
        &crate::config::shells_dir(),
        &crate::config::shell_logs_dir(),
    );
    if !adopted.is_empty() {
        let ids: Vec<&str> = adopted.iter().map(|id| id.as_str()).collect();
        log::info!(
            "shell registry: adopted {} surviving shell(s): {ids:?}",
            adopted.len()
        );
    }
    if sandbox_enabled {
        let live: Vec<String> = crate::shell::with_shells(&reg, |store| {
            store.values().filter_map(|r| r.sandbox.clone()).collect()
        });
        // A surviving shell names its sandbox, so this daemon adopts the
        // name as created: the reaper reads its egress log, and only a
        // reaper teardown forgets it. Chat and ghost names are adopted by
        // their own ensure paths, never here.
        for name in &live {
            if crate::shell::sbx::is_shell_sandbox(name) {
                crate::daemon::executor::ghost_sandbox::adopt_created(&sandboxes, name);
            }
        }
        let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
        // Close the gate before the daemon serves: every creator waits for
        // the sweep, so nothing makes state the snapshot above never saw.
        sandboxes.close_startup_gate();
        let sandboxes = std::sync::Arc::clone(&sandboxes);
        tokio::spawn(startup_sandbox_sweep(
            crate::shell::real_runner(program),
            live,
            sandboxes,
        ));
    }
    reg
}

/// The startup sweep (M49 10c): today's preflight, sandbox, workspace and
/// cloud sweeps, then the gate opens on every path. Until it opens, no
/// sandbox, secret scope, workspace or trial is made.
pub(crate) async fn startup_sandbox_sweep(
    runner: crate::shell::SbxRunner,
    live: Vec<String>,
    sandboxes: std::sync::Arc<crate::daemon::executor::ghost_sandbox::SandboxState>,
) {
    // Opens the gate however the sweep ends, a panic included.
    let _open = sandboxes.open_gate_on_drop();
    let warning = crate::daemon::executor::sbx_lifecycle::startup_preflight_warning(&runner).await;
    match &warning {
        Some(text) => {
            log::warn!("{text}");
            log_event(
                "sbx_startup_preflight",
                serde_json::json!({ "ok": false, "reason": text }),
            );
        }
        None => {
            log_event("sbx_startup_preflight", serde_json::json!({ "ok": true }));
        }
    }
    if sweep_after_preflight(warning.as_deref()) {
        let report =
            crate::daemon::executor::sbx_lifecycle::sweep_daemon_sandboxes(&runner, &live).await;
        // Nothing is known when the listing failed, so nothing is
        // removed: a workspace removal is only safe against a live
        // listing.
        let workspaces_removed = if report.list_error.is_none() {
            let mut keep = live.clone();
            keep.extend(report.stopped.iter().cloned());
            keep.extend(report.failed.iter().map(|(name, _)| name.clone()));
            crate::daemon::executor::sbx_lifecycle::sweep_orphaned_workspaces(
                &crate::daemon::executor::sbx_lifecycle::workspace_root(),
                &keep,
            )
        } else {
            Vec::new()
        };
        crate::daemon::utils::log_event(
            "sbx_startup_sweep",
            serde_json::json!({
                "removed": report.removed,
                "stopped": report.stopped,
                "failed": report.failed,
                "list_error": report.list_error,
                "secret_scopes_removed": report.secret_scopes_removed,
                "workspaces_removed": workspaces_removed,
            }),
        );
    } else {
        crate::daemon::utils::log_event(
            "sbx_startup_sweep",
            serde_json::json!({ "skipped": "preflight failed" }),
        );
    }
    // Whatever the local preflight said: cloud needs no local daemon.
    match crate::daemon::executor::sbx_lifecycle::startup_cloud_sweep(&runner, &live).await {
        None => {}
        Some(Err(reason)) => {
            log::warn!("{reason}");
            log_event(
                "sbx_cloud_sweep",
                serde_json::json!({ "skipped": "cloud preflight failed", "reason": reason }),
            );
        }
        Some(Ok(report)) => log_event(
            "sbx_cloud_sweep",
            serde_json::json!({
                "removed": report.removed,
                "stopped": report.stopped,
                "failed": report.failed,
                "list_error": report.list_error,
                "secret_scopes_removed": report.secret_scopes_removed,
            }),
        ),
    }
}

async fn bind_and_serve_ipc(state: Arc<DaemonState>, shutdown: Arc<AtomicBool>) -> Result<()> {
    let socket_path: PathBuf = default_socket_path();

    match socket_path.symlink_metadata() {
        Ok(_) => {
            std::fs::remove_file(&socket_path).context("Failed to remove stale socket file")?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).context("Failed to stat socket path"),
    }

    let listener = UnixListener::bind(&socket_path)
        .with_context(|| format!("Failed to bind to socket at {}", socket_path.display()))?;

    let socket_id = socket_path.symlink_metadata().ok().map(|m| {
        (
            std::os::unix::fs::MetadataExt::dev(&m),
            std::os::unix::fs::MetadataExt::ino(&m),
        )
    });

    log::info!("Daemon listening on {}", socket_path.display());
    ready::report_ready();

    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .context("Failed to install SIGTERM handler")?;
    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .context("Failed to install SIGINT handler")?;

    let permits = Arc::new(tokio::sync::Semaphore::new(
        crate::ipc::MAX_DAEMON_CONNECTIONS,
    ));

    loop {
        tokio::select! {
            result = crate::ipc::accept_bounded(&listener, &permits) => {
                match result {
                    Ok((stream, permit)) => {
                        let state_conn = Arc::clone(&state);
                        tokio::spawn(async move {
                            let _permit = permit;
                            if let Err(e) = handle_client(stream, state_conn).await {
                                log::error!("Error handling client: {}", e);
                            }
                        });
                    }
                    Err(e) => {
                        log::error!("Failed to accept incoming connection: {}", e);
                    }
                }
            }
            _ = sigterm.recv() => {
                log::info!("Received SIGTERM, shutting down.");
                log_event("daemon_stop", serde_json::json!({ "reason": "SIGTERM" }));
                crate::memory::index::installed_index_writer()
                    .map(|w| w.flush(std::time::Duration::from_secs(2)));
                shutdown.store(true, Ordering::Relaxed);
                break;
            }
            _ = sigint.recv() => {
                log::info!("Received SIGINT, shutting down.");
                log_event("daemon_stop", serde_json::json!({ "reason": "SIGINT" }));
                crate::memory::index::installed_index_writer()
                    .map(|w| w.flush(std::time::Duration::from_secs(2)));
                shutdown.store(true, Ordering::Relaxed);
                break;
            }
        }
    }

    let current_id = socket_path.symlink_metadata().ok().map(|m| {
        (
            std::os::unix::fs::MetadataExt::dev(&m),
            std::os::unix::fs::MetadataExt::ino(&m),
        )
    });
    if socket_id.is_some() && current_id == socket_id {
        let _ = std::fs::remove_file(&socket_path);
    } else {
        log::warn!(
            "socket at {} is not the one this daemon bound — leaving it in place",
            socket_path.display()
        );
    }

    log::info!("Daemon stopped cleanly.");
    Ok(())
}

/// The normal daemon start: acquire the instance lock, then run.
pub async fn run_daemon(log_file: Option<PathBuf>) -> Result<()> {
    let started_at = std::time::Instant::now();
    init_logging_and_stdio(&log_file)?;

    let instance = match instance::InstanceLock::acquire(&crate::config::default_pid_path()) {
        Ok(lock) => lock,
        Err(e) => {
            log::error!("{e}");
            anyhow::bail!("{e}");
        }
    };

    log::info!(
        "daemoneye {} starting — PID {}, exe {}, log {}",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "<unknown>".to_string()),
        log_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<stdout>".to_string()),
    );

    let result = run_daemon_after_lock(started_at, log_file).await;
    instance.hold_until_exit();
    result
}

/// The start path for a restart's successor (M46 08e1): wait, with a bound,
/// for the old daemon's instance `flock`, record any start failure where
/// `daemoneye status` shows it, and clear the record once the socket is bound.
pub async fn run_successor_daemon(log_file: Option<PathBuf>) -> Result<()> {
    let started_at = std::time::Instant::now();
    init_logging_and_stdio(&log_file)?;

    let instance = match instance::InstanceLock::acquire_waiting(
        &crate::config::default_pid_path(),
        crate::daemon::restart::SUCCESSOR_LOCK_WAIT,
    ) {
        Ok(lock) => lock,
        Err(e) => {
            let reason = format!(
                "the instance lock stayed held for {}s: {e}",
                crate::daemon::restart::SUCCESSOR_LOCK_WAIT.as_secs()
            );
            log::error!("{reason}");
            crate::daemon::restart::record_failure(&reason);
            anyhow::bail!("{reason}");
        }
    };

    log::info!(
        "daemoneye {} starting — successor of a restart, PID {}, exe {}, log {}",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "<unknown>".to_string()),
        log_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<stdout>".to_string()),
    );

    let result = run_daemon_after_lock(started_at, log_file).await;
    instance.hold_until_exit();
    if let Err(e) = &result {
        // The socket was never bound, so no one cleared the record: write
        // why, where `daemoneye status` shows it.
        crate::daemon::restart::record_failure(&format!("{e:#}"));
    }
    result
}

/// Everything `run_daemon` does once the instance lock is held, shared by the
/// normal start and the successor.
async fn run_daemon_after_lock(
    started_at: std::time::Instant,
    log_file: Option<PathBuf>,
) -> Result<()> {
    super::remove_old_prompt_key();
    let startup_config = load_startup_config()?;
    let config_handle = Arc::new(crate::config::ConfigHandle::new(startup_config.clone()));
    crate::config::install(Arc::clone(&config_handle));
    crate::memory::index::install_index_writer();
    validate_and_init_config(&startup_config)?;

    log_event(
        "daemon_start",
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "socket":  default_socket_path().display().to_string(),
        }),
    );

    // The successor's socket is about to bind: the failure record from any
    // earlier successor is now stale. Both records are read before the
    // failure record is cleared, or the failure is lost.
    let notice = crate::daemon::restart_notice::take();
    let failure_line = crate::daemon::restart::failure_record_line();
    let pending_restart_notice = crate::daemon::restart_notice::build_pending(
        notice,
        failure_line,
        std::process::id(),
        crate::daemon::away_digest::now_unix(),
    );
    if let Some(pending) = &pending_restart_notice {
        log::info!(
            "restart notice pending for the next chat attach: {}",
            pending.text
        );
    }
    crate::daemon::restart::clear_failure_record();

    let sandboxes: Arc<crate::daemon::executor::ghost_sandbox::SandboxState> =
        Arc::new(crate::daemon::executor::ghost_sandbox::SandboxState::default());
    let shells = adopt_shells_and_sandboxes(Arc::clone(&sandboxes), startup_config.sandbox.enabled);

    let shutdown: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));

    let sessions: SessionStore = SessionStore::new();
    let alerts = crate::daemon::webhook::AlertRegistry::new();
    crate::daemon::notice_sinks::replay_alert_registry(&alerts);
    let bus = Arc::new(crate::bus::Bus::new());
    let presence = crate::daemon::session::PresenceRegistry::new();
    crate::daemon::notice_sinks::register_default_sinks(
        &bus,
        sessions.clone(),
        alerts.clone(),
        presence.clone(),
        crate::daemon::notice_sinks::default_routes(crate::bus::Severity::Warning),
    );

    let schedule_store = Arc::new(
        ScheduleStore::load_or_create(Config::schedules_path()).unwrap_or_else(|e| {
            log::error!("Could not load schedules from primary path: {e} — schedules will not persist this session");
            ScheduleStore::new_empty()
        }),
    );
    recover_schedules(&schedule_store);

    let state = DaemonState::new(
        config_handle,
        sessions,
        presence,
        shells,
        schedule_store,
        bus,
        alerts,
        RunRegistry::default(),
        crate::daemon::stats::global().clone(),
        Arc::new(crate::daemon::spend::SpendLedger::default()),
        Arc::clone(&sandboxes),
        crate::mcp::McpSupervisor::new(),
        started_at,
    );
    *crate::util::UnpoisonExt::unwrap_or_log(state.restart_notice.lock()) = pending_restart_notice;
    state.sandboxes.set_trial_ghost_runner(
        crate::daemon::executor::fit_trial_ghost::daemon_runner(std::sync::Arc::downgrade(&state)),
    );

    state.mcp.reconcile(&state.config.current().mcp.servers);
    // Factory runs neither parked nor finished pick up where they left off.
    crate::daemon::factory::resume_eligible(&state);
    // A parked quota or infra run resumes itself after its backoff.
    crate::daemon::factory::arm_parked(&state);

    spawn_scheduler_task(Arc::clone(&shutdown), Arc::clone(&state));
    spawn_webhook_task(Arc::clone(&shutdown), Arc::clone(&state), &startup_config).await?;
    spawn_session_counters_task(Arc::clone(&shutdown), Arc::clone(&state));
    spawn_program_notices_task(Arc::clone(&shutdown), &state);
    spawn_session_cleanup_task(Arc::clone(&shutdown), Arc::clone(&state), log_file);

    let mcp = Arc::clone(&state.mcp);
    let factory_state = Arc::clone(&state);
    let served = bind_and_serve_ipc(state, shutdown).await;
    factory_state.factory.stop_all();
    mcp.shutdown().await;
    served
}

#[cfg(test)]
mod tests {
    use super::{startup_config, startup_sandbox_sweep, sweep_after_preflight};
    use crate::daemon::executor::ghost_sandbox::SandboxState;
    use std::sync::Arc;

    #[test]
    fn startup_config_reports_each_warning() {
        let (_guard, _home) = crate::test_home();
        let text = "[models.default]\nprovider = \"anthropic\"\nmodel = \"m\"\n";
        let path = crate::config::etc_dir().join("config.toml");
        std::fs::write(&path, text).expect("write config.toml");
        let expected: Vec<String> = crate::config::check_config_text(&path, text)
            .warnings()
            .map(|d| d.to_string())
            .collect();
        let pricing = expected
            .iter()
            .find(|w| w.contains("pricing"))
            .expect("the fixture warns on the model's pricing");

        let (loaded, warnings) = startup_config();
        assert!(loaded.is_ok(), "a warning never refuses the start");
        assert_eq!(
            warnings.iter().filter(|w| *w == pricing).count(),
            1,
            "the start path logs the warning exactly once: {warnings:?}"
        );
        assert_eq!(warnings, expected, "nothing but the report's warnings");
    }

    #[test]
    fn startup_sweeps_after_a_good_preflight() {
        assert!(
            sweep_after_preflight(None),
            "a healthy preflight lets the sweep run"
        );
    }

    #[test]
    fn startup_skips_the_sweep_after_a_failed_preflight() {
        assert!(
            !sweep_after_preflight(Some("sandbox unavailable: the sbx daemon is not running …")),
            "the sweep's `sbx ls` starts a stopped daemon, undoing the warning"
        );
    }

    #[tokio::test]
    async fn a_panicking_sweep_still_opens_the_gate() {
        let state = Arc::new(SandboxState::default());
        state.close_startup_gate();
        let held = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let _open = held.open_gate_on_drop();
            panic!("the sweep died");
        });
        assert!(task.await.is_err(), "the task panicked");
        assert!(
            state
                .wait_for_startup_sweep(std::time::Duration::from_millis(1))
                .await
                .is_ok(),
            "a sweep that panics still opens the gate"
        );
    }

    #[tokio::test]
    async fn the_startup_sweep_opens_the_gate_on_every_path() {
        let (_home, _dir) = crate::test_home();

        // A failed preflight skips the sweeps, but the gate still opens.
        let state = Arc::new(SandboxState::default());
        state.close_startup_gate();
        let (runner, calls, canned) = crate::daemon::executor::ghost_sandbox::test_support::fake();
        canned
            .lock()
            .unwrap()
            .push(crate::daemon::executor::ghost_sandbox::test_support::run(
                Some(1),
                "",
                "boom",
            ));
        startup_sandbox_sweep(runner, Vec::new(), Arc::clone(&state)).await;
        assert!(
            !state
                .wait_for_startup_sweep(std::time::Duration::from_millis(1))
                .await
                .is_err(),
            "a failed preflight still opens the gate"
        );
        assert!(
            !calls.lock().unwrap().is_empty(),
            "the preflight ran through the fake runner"
        );

        let state = Arc::new(SandboxState::default());
        state.close_startup_gate();
        let (runner, _calls, canned) = crate::daemon::executor::ghost_sandbox::test_support::fake();
        crate::daemon::executor::ghost_sandbox::test_support::push_ready(&canned);
        startup_sandbox_sweep(runner, Vec::new(), Arc::clone(&state)).await;
        assert!(
            state
                .wait_for_startup_sweep(std::time::Duration::from_millis(1))
                .await
                .is_ok(),
            "a good preflight opens the gate too"
        );
    }
}
