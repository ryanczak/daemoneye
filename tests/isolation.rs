//! End-to-end isolation tests.
//!
//! Verifies that the test harness runs a real `daemoneye` daemon against a
//! throwaway `$HOME` and a private tmux server, touching neither the
//! operator's `~/.daemoneye/` nor their default tmux server.

mod harness;

use harness::IsolatedEnv;

/// Check whether tmux is available on this host.
fn tmux_available() -> bool {
    std::process::Command::new("tmux")
        .arg("-V")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Snapshot the default tmux server state.
///
/// Returns the combined stdout, stderr, and exit status of `list-sessions`
/// and `show-hooks -g`. Captures stderr and status, not just stdout: when no
/// default server is running, tmux writes to stderr and exits non-zero, and
/// that is a perfectly valid snapshot to compare.
fn snapshot_default_server(env: &IsolatedEnv) -> String {
    let ls_out = env
        .default_tmux(&["list-sessions", "-F", "#S"])
        .output()
        .expect("run list-sessions");
    let hooks_out = env
        .default_tmux(&["show-hooks", "-g"])
        .output()
        .expect("run show-hooks -g");

    format!(
        "{}:{}:{}:{}:{}",
        String::from_utf8_lossy(&ls_out.stdout),
        String::from_utf8_lossy(&ls_out.stderr),
        ls_out.status,
        String::from_utf8_lossy(&hooks_out.stdout),
        String::from_utf8_lossy(&hooks_out.stderr)
    )
}

/// The daemon boots entirely inside the throwaway root.
///
/// After `start_daemon`, the socket and PID file exist under
/// `<root>/.daemoneye/var/run/`, and `daemoneye ping` through the harness succeeds.
#[test]
fn daemon_boots_in_throwaway_root() {
    if !tmux_available() {
        eprintln!("SKIP: tmux not available");
        return;
    }

    let mut env = IsolatedEnv::new();
    env.start_daemon("de-test-boot");

    // Verify socket and PID file exist under the throwaway root.
    let run_dir = env.root().join(".daemoneye/var/run");
    assert!(
        run_dir.join("daemoneye.sock").exists(),
        "socket not found at {}",
        run_dir.join("daemoneye.sock").display()
    );
    assert!(
        run_dir.join("daemoneye.pid").exists(),
        "PID file not found at {}",
        run_dir.join("daemoneye.pid").display()
    );

    // Verify ping succeeds through the isolated socket.
    let ping_out = env
        .daemoneye(&["ping"])
        .output()
        .expect("run daemoneye ping");
    assert!(
        ping_out.status.success(),
        "daemoneye ping failed: {}",
        String::from_utf8_lossy(&ping_out.stderr)
    );
}

/// The daemon installs no tmux hooks anywhere.
///
/// M27 phase 05b removed every hook install: the daemon is a read-only
/// observer. A private tmux server that existed before the daemon started
/// (started here by the fixture) must still carry no `daemoneye notify`
/// hooks after the daemon boots.
#[test]
fn daemon_installs_no_tmux_hooks() {
    if !tmux_available() {
        eprintln!("SKIP: tmux not available");
        return;
    }

    let mut env = IsolatedEnv::new();
    env.start_daemon("de-test-hooks");

    let out = env
        .tmux(&["show-hooks", "-g"])
        .output()
        .expect("run show-hooks -g");
    let hooks = String::from_utf8_lossy(&out.stdout);
    assert!(
        !hooks.contains("daemoneye notify"),
        "the daemon installed hooks: {}",
        hooks
    );
}

/// The default tmux server is unchanged by the isolated daemon.
///
/// Snapshot the default server **before** and **after** the full scenario
/// and assert the two snapshots are byte-equal. The property is *unchanged*,
/// not *nonexistent* — the operator may have a server running.
///
/// Must-NOT: assert the default server is absent, or that its session list is
/// empty. Must-NOT call `kill-server`, `kill-session`, or any `set-hook`
/// through `default_tmux`.
#[test]
fn default_server_unchanged() {
    if !tmux_available() {
        eprintln!("SKIP: tmux not available");
        return;
    }

    let mut env = IsolatedEnv::new();

    // Snapshot the default server before starting the daemon.
    let before = snapshot_default_server(&env);

    // Start and stop the daemon in the isolated environment.
    env.start_daemon("de-test-default");
    env.stop_daemon();

    // Snapshot the default server after the daemon has been torn down.
    let after = snapshot_default_server(&env);

    assert_eq!(
        before, after,
        "default server changed after isolated daemon run.\n\
         before: {}\nafter: {}",
        before, after
    );
}

// ---------------------------------------------------------------------------
// Phase 06a tests: stub server, webhook plumbing, port allocation
// ---------------------------------------------------------------------------

/// Two environments constructed in the same process get different webhook ports.
#[test]
fn webhook_ports_differ_between_environments() {
    let env_a = IsolatedEnv::new();
    let env_b = IsolatedEnv::new();
    assert_ne!(
        env_a.webhook_port(),
        env_b.webhook_port(),
        "two environments should get different webhook ports"
    );
    assert_ne!(
        env_a.stub_port(),
        env_b.stub_port(),
        "two environments should get different stub ports"
    );
}

/// The written config.toml contains the webhook section with the allocated port
/// and a base_url pointing at the stub.
#[tokio::test]
async fn config_contains_webhook_and_stub_url() {
    let mut env = IsolatedEnv::new();
    env.start_stub().await;
    env.start_daemon("de-test-config");

    let config_path = env.root().join(".daemoneye/etc/config.toml");
    let config_text = std::fs::read_to_string(&config_path).expect("read config.toml");

    assert!(
        config_text.contains("[webhook]"),
        "config.toml missing [webhook] section"
    );
    assert!(
        config_text.contains("enabled = true"),
        "config.toml missing webhook enabled = true"
    );
    assert!(
        config_text.contains(&format!("port = {}", env.webhook_port())),
        "config.toml missing webhook port"
    );
    assert!(
        config_text.contains(&env.stub_base_url()),
        "config.toml missing stub base_url"
    );
}

/// Drive `make_client(...)` directly against the stub and assert the
/// concatenated `AiEvent::Token` text equals the supplied canned string.
#[tokio::test]
async fn stub_returns_canned_response_via_make_client() {
    let mut env = IsolatedEnv::new();
    let canned = "GHOST_TRIGGER: YES";
    env.set_stub_response(canned.to_string());
    env.start_stub().await;

    // Verify the stub is reachable before calling through make_client.
    let chat_url = format!("{}/chat/completions", env.stub_base_url());
    let resp = reqwest::get(&chat_url).await.expect("health check to stub");
    // 405 Method Not Allowed is expected for GET on POST-only route.
    assert!(
        resp.status() == 405 || resp.status() == 404,
        "stub should be reachable at {}",
        chat_url
    );

    let client = daemoneye::ai::make_client(
        "openai",
        "test-key".to_string(),
        "test-model".to_string(),
        env.stub_base_url(),
        4096,
        None,
    );

    let system = "You are a watchdog.";
    let messages = vec![daemoneye::ai::Message {
        role: "user".to_string(),
        content: "test".to_string(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    }];

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    client
        .chat(
            system,
            messages,
            tx,
            false,
            daemoneye::ai::ToolSelection::default(),
        )
        .await
        .expect("chat call to stub succeeded");

    let mut response = String::new();
    while let Some(ev) = rx.recv().await {
        if let daemoneye::ai::AiEvent::Token(t) = ev {
            response.push_str(&t);
        }
    }

    assert_eq!(
        response, canned,
        "stub response mismatch: got {:?}, expected {:?}",
        response, canned
    );
}

/// A started daemon accepts a POST to the allocated webhook port and returns 200.
#[tokio::test]
async fn daemon_webhook_returns_200() {
    if !tmux_available() {
        eprintln!("SKIP: tmux not available");
        return;
    }

    let mut env = IsolatedEnv::new();
    env.set_stub_response("ok".to_string());
    env.start_stub().await;
    env.start_daemon("de-test-webhook");

    let body = serde_json::json!({
        "alerts": [{
    "status": "firing",
            "alertname": "test-alert",
            "labels": {}
        }]
    });

    let (status, _body_text) = env.post_webhook(&body).await;
    assert_eq!(
        status, 200,
        "webhook POST returned status {} instead of 200",
        status
    );
}

/// A real daemon indexes the events it logs: `main` installs the event-index
/// sink, and `log_event` hands every entry to it (M43 09c, bug-09c-1).
#[tokio::test]
async fn a_daemon_indexes_the_events_it_logs() {
    if !tmux_available() {
        eprintln!("SKIP: tmux not available");
        return;
    }

    let mut env = IsolatedEnv::new();
    env.set_stub_response("ok".to_string());
    env.start_stub().await;
    env.start_daemon("de-test-event-index");

    let body = serde_json::json!({
        "alerts": [{
            "status": "firing",
            "alertname": "event-index-alert",
            "labels": {}
        }]
    });
    let (status, _body_text) = env.post_webhook(&body).await;
    assert_eq!(status, 200, "webhook POST returned status {status}");
    env.stop_daemon();

    let db = env.root().join(".daemoneye/var/index/memory.db");
    let conn = rusqlite::Connection::open(&db).expect("open the memory index");
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM events_map", [], |r| r.get(0))
        .expect("events_map exists: the daemon indexed its events");
    assert!(
        rows >= 1,
        "no event was indexed: events_map has {rows} rows"
    );
}

// ---------------------------------------------------------------------------
// M6 Phase 06b: Webhook → Ghost End-to-End
// ---------------------------------------------------------------------------

/// A severity-less alert reaches a ghost shell through the full pipeline.
///
/// Drives `process_alert` in-process with a private tmux server, waits on the
/// bus for the ghost's lifecycle notice, and asserts the event chain:
/// `webhook_alert` → `webhook_analysis{ghost_trigger:true}` → `ghost_start`.
///
/// The analysis is run by the queued `ghost_trigger` bus consumer: the test
/// registers it, subscribes its own queued receiver for `Ghost` notices
/// **before** calling `process_alert`, and awaits the first notice whose
/// title starts `[Ghost Shell Completed]` / `[Ghost Shell Failed]` /
/// `[Ghost Shell Skipped]` under a timeout. Deterministic — the bus is the
/// completion signal, no sleep or polling.
///
/// It sets both `HOME` and `TMUX_TMPDIR` under `test_home_guard()` so any tmux
/// subprocess the daemon itself may shell out to lands in a private server,
/// not the operator's. Ghosts start no tmux session of their own; what this
/// guards is `TMUX_TMPDIR` isolation. The guard is held through all
/// environment-dependent work and dropped at the end; both variables are
/// restored afterwards.
#[test]
fn webhook_ghost_e2e_deterministic() {
    use daemoneye::webhook::{WebhookState, parse_payload, process_alert};

    daemoneye::ai::filter::init_masking(&[]);

    let mut env = IsolatedEnv::new();
    let _lock = daemoneye::test_home_guard();

    // Snapshot the default tmux server before any work.
    let before = snapshot_default_server(&env);

    let old_home = std::env::var("HOME").ok();
    let old_tmux_tmpdir = std::env::var("TMUX_TMPDIR").ok();
    let entry_tmux = std::env::var("TMUX").ok();
    let entry_tmux_pane = std::env::var("TMUX_PANE").ok();
    unsafe {
        std::env::set_var("HOME", env.root().to_str().unwrap());
        std::env::set_var("TMUX_TMPDIR", env.root().to_str().unwrap());
        std::env::remove_var("TMUX");
        std::env::remove_var("TMUX_PANE");
    }

    daemoneye::config::Config::ensure_dirs().expect("ensure dirs");

    // Create a runbook that resolves for alert name "DiskFull" (kebab: disk-full).
    let runbooks_dir = daemoneye::config::config_dir().join("runbooks");
    std::fs::create_dir_all(&runbooks_dir).expect("create runbooks dir");
    let runbook_content = r#"---
enabled: true
max_ghost_turns: 1
---
# Runbook: disk-full

## Alert Criteria
- Disk usage above 90%

## Remediation Steps
1. Check large files
"#;
    std::fs::write(runbooks_dir.join("disk-full.md"), runbook_content).expect("write runbook");

    // Start the canned-AI stub server using the harness.
    env.set_stub_response("ALERT: Disk usage critical\n\nGHOST_TRIGGER: YES".to_string());

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    let _rt_guard = rt.enter();
    rt.block_on(env.start_stub());

    // Build WebhookState pointing at the harness stub.
    let mut config = daemoneye::config::Config::default();
    config.webhook.auto_analyze = true;
    config.models.insert(
        "default".to_string(),
        daemoneye::config::ModelEntry {
            provider: daemoneye::config::ModelProvider::Openai(
                daemoneye::config::CompatibleProvider {
                    base_url: Some(env.stub_base_url()),
                },
            ),
            api_key: Some(daemoneye::config::Secret::literal("test-key")),
            model: "test-model".to_string(),
            input_cost_per_mtok: Some(3.0),
            output_cost_per_mtok: Some(15.0),
            cache_read_cost_per_mtok: Some(0.3),
            cache_write_cost_per_mtok: Some(3.75),
            context_window_tokens: None,
            max_tokens: None,
            reasoning_effort: None,
        },
    );

    // The gate is fixed at `warning`; the payload carries a rankable
    // `warning` severity so the alert is admitted.

    let sessions = daemoneye::daemon::session::SessionStore::default();
    let schedule_store = std::sync::Arc::new(daemoneye::scheduler::ScheduleStore::new_empty());
    let bus = daemoneye::daemon::notice_sinks::test_bus(
        sessions.clone(),
        daemoneye::bus::Severity::Warning,
    );
    let state = std::sync::Arc::new(WebhookState {
        daemon: daemoneye::daemon::DaemonState::new_for_test_with(
            std::sync::Arc::new(daemoneye::config::ConfigHandle::new(config.clone())),
            sessions,
            schedule_store,
            bus.clone(),
        ),
        dedup: std::sync::Mutex::new(std::collections::HashMap::new()),
        rate_limit: std::sync::Mutex::new(std::collections::HashMap::new()),
        ip_limits: std::sync::Mutex::new(std::collections::HashMap::new()),
    });

    let body = serde_json::json!({
        "status": "firing",
        "alerts": [{
            "status": "firing",
            "labels": {
                "alertname": "DiskFull",
                "severity": "warning",
                "instance": "web-01"
            },
            "annotations": {
                "summary": "Disk usage above 90%"
            },
            "fingerprint": "test-fp-diskfull"
        }]
    });
    let alerts = parse_payload(&body);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].alert_name, "DiskFull");
    assert_eq!(alerts[0].severity, "warning");

    // The analysis is run by the queued `ghost_trigger` consumer, so the
    // ghost's lifecycle notices arrive on the bus. Subscribe a receiver for
    // them **before** publishing the alert.
    let mut ghost_rx = bus.subscribe(
        "isolation-ghost-watcher",
        daemoneye::bus::Filter {
            sources: vec![daemoneye::bus::Source::Ghost],
            ..Default::default()
        },
        64,
    );

    // The ghost trigger registers after `rt.enter()` (so its queued task
    // runs on this current-thread runtime) and before the alert is
    // published (a subscriber sees only what is published after it).
    daemoneye::webhook::register_ghost_trigger(state.clone());
    rt.block_on(process_alert(alerts[0].clone(), state.clone()));

    // Wait for the ghost's lifecycle notice — the bus is the completion
    // signal, deterministic, no sleep or polling.
    rt.block_on(async {
        let wait = async {
            while let Some(notice) = ghost_rx.recv().await {
                if notice.title.starts_with("[Ghost Shell Completed]")
                    || notice.title.starts_with("[Ghost Shell Failed]")
                    || notice.title.starts_with("[Ghost Shell Skipped]")
                {
                    return;
                }
            }
            panic!("the ghost watcher's queue closed before the ghost finished");
        };
        tokio::time::timeout(std::time::Duration::from_secs(120), wait)
            .await
            .expect("the ghost never finished — no lifecycle notice within 120s");
    });

    let path = daemoneye::config::current_event_segment_path();
    let content = std::fs::read_to_string(&path).expect("read event segment");

    // Assert webhook_alert exists.
    let webhook_alert = content.lines().find_map(|line| {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        (v.get("event").and_then(|e| e.as_str()) == Some("webhook_alert")).then_some(v)
    });
    assert!(
        webhook_alert.is_some(),
        "webhook_alert record not found in event segment:\n{}",
        content
    );

    // Assert webhook_analysis with ghost_trigger == true and ghost_enabled == true.
    let webhook_analysis = content.lines().find_map(|line| {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        (v.get("event").and_then(|e| e.as_str()) == Some("webhook_analysis")).then_some(v)
    });
    let webhook_analysis = webhook_analysis.unwrap_or_else(|| {
        panic!(
            "webhook_analysis record not found in event segment:\n{}",
            content
        )
    });
    assert_eq!(
        webhook_analysis["ghost_trigger"], true,
        "ghost_trigger should be true in webhook_analysis"
    );
    assert_eq!(
        webhook_analysis["ghost_enabled"], true,
        "ghost_enabled should be true in webhook_analysis"
    );

    // Assert ghost_start exists with matching alert_name.
    let ghost_start = content.lines().find_map(|line| {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        (v.get("event").and_then(|e| e.as_str()) == Some("ghost_start")).then_some(v)
    });
    let ghost_start = ghost_start.unwrap_or_else(|| {
        panic!(
            "ghost_start record not found in event segment:\n{}",
            content
        )
    });
    assert_eq!(
        ghost_start["alert_name"], "disk-full",
        "ghost_start alert_name should be 'disk-full'"
    );

    // Print the ghost_start record for the completion log.
    eprintln!(
        "ghost_start record: {}",
        serde_json::to_string_pretty(&ghost_start).unwrap_or_default()
    );

    // Assert the default tmux server is unchanged.
    let after = snapshot_default_server(&env);
    assert_eq!(
        before, after,
        "default tmux server changed after isolated ghost run.\nbefore: {}\nafter: {}",
        before, after
    );

    // Restore environment.
    match old_home {
        Some(v) => unsafe { std::env::set_var("HOME", v) },
        None => unsafe { std::env::remove_var("HOME") },
    }
    match old_tmux_tmpdir {
        Some(v) => unsafe { std::env::set_var("TMUX_TMPDIR", v) },
        None => unsafe { std::env::remove_var("TMUX_TMPDIR") },
    }
    match &entry_tmux {
        Some(v) => unsafe { std::env::set_var("TMUX", v) },
        None => unsafe { std::env::remove_var("TMUX") },
    }
    match &entry_tmux_pane {
        Some(v) => unsafe { std::env::set_var("TMUX_PANE", v) },
        None => unsafe { std::env::remove_var("TMUX_PANE") },
    }

    // Assert the isolation cleanup restored the operator's tmux environment.
    assert_eq!(
        std::env::var("TMUX").ok(),
        entry_tmux,
        "TMUX must hold its entry value after the test"
    );
    assert_eq!(
        std::env::var("TMUX_PANE").ok(),
        entry_tmux_pane,
        "TMUX_PANE must hold its entry value after the test"
    );

    drop(_lock);
}

/// The door test for row 08a: a real alert → `process_alert` →
/// `start_session_with_config` → the ghost's turn, with `[hosts.e2e-host]`
/// in the isolated `config.toml` and a runbook whose `ssh_target` names it.
/// The stub reply carries no tool call, so no command runs and the host is
/// never contacted — the assertion is only that ghost **start** recorded how
/// the value resolved: one `ghost_ssh_target_resolved` record with
/// `resolution == "configured"` and `host == "e2e-host"`. Copied from
/// `webhook_ghost_e2e_deterministic` on purpose, not refactored.
#[test]
fn webhook_ghost_records_its_ssh_target_resolution() {
    use daemoneye::webhook::{WebhookState, parse_payload, process_alert};

    daemoneye::ai::filter::init_masking(&[]);

    let mut env = IsolatedEnv::new();
    let _lock = daemoneye::test_home_guard();

    // Snapshot the default tmux server before any work.
    let before = snapshot_default_server(&env);

    let old_home = std::env::var("HOME").ok();
    let old_tmux_tmpdir = std::env::var("TMUX_TMPDIR").ok();
    let entry_tmux = std::env::var("TMUX").ok();
    let entry_tmux_pane = std::env::var("TMUX_PANE").ok();
    unsafe {
        std::env::set_var("HOME", env.root().to_str().unwrap());
        std::env::set_var("TMUX_TMPDIR", env.root().to_str().unwrap());
        std::env::remove_var("TMUX");
        std::env::remove_var("TMUX_PANE");
    }

    daemoneye::config::Config::ensure_dirs().expect("ensure dirs");

    // Only the `[hosts]` table: the ghost turn takes its model from the
    // in-memory WebhookState, so the file needs nothing else.
    std::fs::write(
        daemoneye::config::etc_dir().join("config.toml"),
        "[hosts.e2e-host]\nssh = \"e2e-host.invalid\"\n",
    )
    .expect("write isolated config.toml");

    // Create a runbook that resolves for alert name "DiskFull" (kebab:
    // disk-full), carrying the ssh_target this row resolves.
    let runbooks_dir = daemoneye::config::config_dir().join("runbooks");
    std::fs::create_dir_all(&runbooks_dir).expect("create runbooks dir");
    let runbook_content = r#"---
enabled: true
max_ghost_turns: 1
ssh_target: e2e-host
---
# Runbook: disk-full

## Alert Criteria
- Disk usage above 90%

## Remediation Steps
1. Check large files
"#;
    std::fs::write(runbooks_dir.join("disk-full.md"), runbook_content).expect("write runbook");

    // Start the canned-AI stub server using the harness.
    env.set_stub_response("ALERT: Disk usage critical\n\nGHOST_TRIGGER: YES".to_string());

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    let _rt_guard = rt.enter();
    rt.block_on(env.start_stub());

    // Build WebhookState pointing at the harness stub.
    let mut config = daemoneye::config::Config::default();
    config.models.insert(
        "default".to_string(),
        daemoneye::config::ModelEntry {
            provider: daemoneye::config::ModelProvider::Openai(
                daemoneye::config::CompatibleProvider {
                    base_url: Some(env.stub_base_url()),
                },
            ),
            api_key: Some(daemoneye::config::Secret::literal("test-key")),
            model: "test-model".to_string(),
            input_cost_per_mtok: Some(3.0),
            output_cost_per_mtok: Some(15.0),
            cache_read_cost_per_mtok: Some(0.3),
            cache_write_cost_per_mtok: Some(3.75),
            context_window_tokens: None,
            max_tokens: None,
            reasoning_effort: None,
        },
    );

    // The gate is fixed at `warning`; this test exercises the analysis
    // pipeline, so the payload carries a rankable `warning` severity.

    let sessions = daemoneye::daemon::session::SessionStore::default();
    let schedule_store = std::sync::Arc::new(daemoneye::scheduler::ScheduleStore::new_empty());
    let bus = daemoneye::daemon::notice_sinks::test_bus(
        sessions.clone(),
        daemoneye::bus::Severity::Warning,
    );
    let state = std::sync::Arc::new(WebhookState {
        daemon: daemoneye::daemon::DaemonState::new_for_test_with(
            std::sync::Arc::new(daemoneye::config::ConfigHandle::new(config.clone())),
            sessions,
            schedule_store,
            bus.clone(),
        ),
        dedup: std::sync::Mutex::new(std::collections::HashMap::new()),
        rate_limit: std::sync::Mutex::new(std::collections::HashMap::new()),
        ip_limits: std::sync::Mutex::new(std::collections::HashMap::new()),
    });

    let body = serde_json::json!({
        "status": "firing",
        "alerts": [{
            "status": "firing",
            "labels": {
                "alertname": "DiskFull",
                "severity": "warning",
                "instance": "web-01"
            },
            "annotations": {
                "summary": "Disk usage above 90%"
            },
            "fingerprint": "test-fp-ssh-target"
        }]
    });
    let alerts = parse_payload(&body);
    assert_eq!(alerts.len(), 1);

    // The analysis is run by the queued `ghost_trigger` consumer, so the
    // ghost's lifecycle notices arrive on the bus. Subscribe a receiver for
    // them **before** publishing the alert.
    let mut ghost_rx = bus.subscribe(
        "isolation-ghost-watcher-ssh",
        daemoneye::bus::Filter {
            sources: vec![daemoneye::bus::Source::Ghost],
            ..Default::default()
        },
        64,
    );

    // The alert carries severity "warning", which the fixed gate admits.
    // The ghost trigger registers after `rt.enter()` (so its queued task
    // runs on this current-thread runtime) and before the alert is
    // published (a subscriber sees only what is published after it).
    daemoneye::webhook::register_ghost_trigger(state.clone());
    rt.block_on(process_alert(alerts[0].clone(), state.clone()));

    // Wait for the ghost's lifecycle notice — the bus is the completion
    // signal, deterministic, no sleep or polling.
    rt.block_on(async {
        let wait = async {
            while let Some(notice) = ghost_rx.recv().await {
                if notice.title.starts_with("[Ghost Shell Completed]")
                    || notice.title.starts_with("[Ghost Shell Failed]")
                    || notice.title.starts_with("[Ghost Shell Skipped]")
                {
                    return;
                }
            }
            panic!("the ghost watcher's queue closed before the ghost finished");
        };
        tokio::time::timeout(std::time::Duration::from_secs(120), wait)
            .await
            .expect("the ghost never finished — no lifecycle notice within 120s");
    });

    // Read the event segment and assert the resolution record.
    let path = daemoneye::config::current_event_segment_path();
    let content = std::fs::read_to_string(&path).expect("read event segment");

    let resolved = content.lines().find_map(|line| {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        (v.get("event").and_then(|e| e.as_str()) == Some("ghost_ssh_target_resolved")).then_some(v)
    });
    let resolved = resolved.unwrap_or_else(|| {
        panic!(
            "ghost_ssh_target_resolved record not found in event segment:\n{}",
            content
        )
    });
    assert_eq!(
        resolved["resolution"], "configured",
        "the ssh_target must have resolved"
    );
    assert_eq!(
        resolved["host"], "e2e-host",
        "the ssh_target must have resolved to the [hosts] key it names"
    );
    assert_eq!(
        resolved["ssh_target"], "e2e-host",
        "the record carries the raw runbook value"
    );

    // The ghost must actually have started (the chain is intact).
    let ghost_start = content.lines().find_map(|line| {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        (v.get("event").and_then(|e| e.as_str()) == Some("ghost_start")).then_some(v)
    });
    assert!(
        ghost_start.is_some(),
        "ghost_start record not found in event segment:\n{}",
        content
    );

    // Assert the default tmux server is unchanged.
    let after = snapshot_default_server(&env);
    assert_eq!(
        before, after,
        "default tmux server changed after isolated ghost run.\nbefore: {}\nafter: {}",
        before, after
    );

    // Restore environment.
    match old_home {
        Some(v) => unsafe { std::env::set_var("HOME", v) },
        None => unsafe { std::env::remove_var("HOME") },
    }
    match old_tmux_tmpdir {
        Some(v) => unsafe { std::env::set_var("TMUX_TMPDIR", v) },
        None => unsafe { std::env::remove_var("TMUX_TMPDIR") },
    }
    match &entry_tmux {
        Some(v) => unsafe { std::env::set_var("TMUX", v) },
        None => unsafe { std::env::remove_var("TMUX") },
    }
    match &entry_tmux_pane {
        Some(v) => unsafe { std::env::set_var("TMUX_PANE", v) },
        None => unsafe { std::env::remove_var("TMUX_PANE") },
    }

    // Assert the isolation cleanup restored the operator's tmux environment.
    assert_eq!(
        std::env::var("TMUX").ok(),
        entry_tmux,
        "TMUX must hold its entry value after the test"
    );
    assert_eq!(
        std::env::var("TMUX_PANE").ok(),
        entry_tmux_pane,
        "TMUX_PANE must hold its entry value after the test"
    );

    drop(_lock);
}

/// Full-daemon HTTP variant of the webhook→ghost pipeline.
///
/// This test exercises the real HTTP path: `start_daemon()`, `start_stub()`,
/// `post_webhook()` with a severity-less payload, then waits for `ghost_start`
/// to appear in the event segment.
///
/// This test is `#[ignore]` because it cannot be deterministic — the daemon
/// spawns per alert so the 200 response carries no completion signal, and
/// STANDARDS.md §3.3 forbids `sleep` and real wall-clock waits in tests.
/// It covers the HTTP handler path that the deterministic test cannot reach
/// (the `server.rs` spawn-and-return-200 path).
///
/// Run with: `cargo test --test isolation -- --ignored webhook_ghost_e2e_http`
#[tokio::test]
#[ignore]
async fn webhook_ghost_e2e_http() {
    let mut env = IsolatedEnv::new();

    // Create a runbook that resolves for alert name "DiskFull" (kebab: disk-full).
    let runbooks_dir = env.root().join(".daemoneye/runbooks");
    std::fs::create_dir_all(&runbooks_dir).expect("create runbooks dir");
    let runbook_content = r#"---
enabled: true
max_ghost_turns: 1
---
# Runbook: disk-full

## Alert Criteria
- Disk usage above 90%

## Remediation Steps
1. Check large files
"#;
    std::fs::write(runbooks_dir.join("disk-full.md"), runbook_content).expect("write runbook");

    env.set_stub_response("ALERT: Disk usage critical\n\nGHOST_TRIGGER: YES".to_string());
    env.start_stub().await;
    env.start_daemon("de-test-ghost-http");

    // Payload carrying a rankable `warning` severity, which the fixed gate
    // admits.
    let body = serde_json::json!({
        "status": "firing",
        "alerts": [{
            "status": "firing",
            "labels": {
                "alertname": "DiskFull",
                "severity": "warning",
                "instance": "web-01"
            },
            "annotations": {
                "summary": "Disk usage above 90%"
            },
            "fingerprint": "test-fp-diskfull-http"
        }]
    });

    let (status, _body_text) = env.post_webhook(&body).await;
    assert_eq!(status, 200, "webhook POST should return 200");

    // Wait for ghost_start to appear in the event segment.
    // Bound the wait so a failure fails loudly rather than hanging.
    let event_dir = env.root().join(".daemoneye/var/log/events");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut found = false;
    while std::time::Instant::now() < deadline {
        if let Ok(entries) = std::fs::read_dir(&event_dir) {
            for entry in entries.flatten() {
                if let Ok(content) = std::fs::read_to_string(entry.path())
                    && content.lines().any(|line| {
                        serde_json::from_str::<serde_json::Value>(line)
                            .ok()
                            .map(|v| v.get("event").and_then(|e| e.as_str()) == Some("ghost_start"))
                            .unwrap_or(false)
                    })
                {
                    found = true;
                    break;
                }
            }
        }
        if found {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert!(
        found,
        "ghost_start did not appear in the event segment within 30 seconds"
    );
}

/// Direct proof that the stub listener is genuinely held: attempting to bind
/// the same port must fail with AddrInUse. If the allocator ever reverts to
/// dropping the listener before returning, this fails immediately.
#[test]
fn held_port_cannot_be_rebound() {
    let env = IsolatedEnv::new();
    let err = std::net::TcpListener::bind(("127.0.0.1", env.stub_port()))
        .expect_err("stub port must still be held by the env");
    assert_eq!(
        err.kind(),
        std::io::ErrorKind::AddrInUse,
        "expected AddrInUse, got {err:?}"
    );
}

/// An empty `--session` starts no tmux server at all.
///
/// `--session ""` means no tmux: the daemon adopts nothing and never runs
/// `tmux new-session`, so no tmux server is started under the private
/// `TMUX_TMPDIR` and no hooks are installed. The daemon itself still boots
/// and answers `ping`.
///
/// Deliberately has **no** `tmux_available()` guard: with no tmux installed
/// there is trivially no server, and the daemon must still boot and answer.
#[test]
fn an_empty_session_starts_no_tmux_server() {
    let mut env = IsolatedEnv::new();
    env.start_daemon("");

    // The daemon is up and answering through the isolated socket.
    let ping_out = env
        .daemoneye(&["ping"])
        .output()
        .expect("run daemoneye ping");
    assert!(
        ping_out.status.success(),
        "daemoneye ping failed with an empty session: {}",
        String::from_utf8_lossy(&ping_out.stderr)
    );

    // No tmux server was started: a server creates `tmux-<uid>/` directly
    // under the throwaway root (the env's TMUX_TMPDIR).
    let tmux_dirs: Vec<String> = std::fs::read_dir(env.root())
        .expect("read throwaway root")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("tmux-"))
        .collect();
    assert!(
        tmux_dirs.is_empty(),
        "an empty session name must not start a tmux server, found {tmux_dirs:?}"
    );

    // The startup path no longer mentions tmux at all.
    let log = env.daemon_log();
    assert!(
        !log.contains("tmux"),
        "daemon.log must not mention tmux with no session configured:\n{log}"
    );
}

/// The daemon rebuilds the active-alert registry from the notice journal at
/// startup (M38 phase 08a).
///
/// Before `start_daemon`, journal one firing webhook notice an hour old with
/// a fingerprint no other test uses, into the throwaway root's current event
/// segment. After the daemon is up, `Request::AlertList` over its socket must
/// carry that fingerprint.
#[tokio::test]
async fn daemon_start_replays_active_alerts() {
    let env = IsolatedEnv::new();

    // The notice, journaled exactly as `Bus::new` journals it: the serialized
    // `Notice` (its `ts` is the record's `ts`) plus the `event` and `pid`
    // keys `log_event` stamps. An hour old — inside the registry's TTL
    // window, so the replay must pick it up.
    let notice = daemoneye::bus::Notice::new(
        daemoneye::bus::Severity::Warning,
        daemoneye::bus::Source::Webhook,
        "ReplayHighCPU",
        "CPU high on web-01",
    )
    .status(daemoneye::bus::NoticeStatus::Firing)
    .fingerprint("fp-08a-replay-e2e")
    .label("severity", "warning")
    .ts_refire(chrono::Utc::now().timestamp() - 3600);

    let mut record = serde_json::to_value(&notice).expect("serialize notice");
    let obj = record.as_object_mut().expect("notice is an object");
    let mut stamped = serde_json::Map::new();
    stamped.insert(
        "ts".to_string(),
        serde_json::Value::String(notice.ts.to_rfc3339()),
    );
    stamped.insert(
        "event".to_string(),
        serde_json::Value::String("notice".to_string()),
    );
    stamped.insert("pid".to_string(), serde_json::Value::from(1));
    for (k, v) in obj.clone() {
        stamped.insert(k, v);
    }

    // The harness's `start_daemon` runs `daemoneye setup` and writes the test
    // config, both HOME-confined — the directory tree exists after that, so
    // start the daemon first, stop it, then write the journal line and start
    // again. The stop is clean: the registry is rebuilt only from the journal
    // at startup, never persisted, so the second boot replays it.
    let mut env = env;
    env.start_daemon("de-test-replay");
    env.stop_daemon();

    let segment = env.root().join(".daemoneye/var/log/events").join(format!(
        "events-{}.jsonl",
        chrono::Utc::now().format("%Y%m%d")
    ));
    std::fs::create_dir_all(segment.parent().expect("segment has a parent"))
        .expect("create events dir");
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&segment)
        .expect("open the current event segment");
    writeln!(
        file,
        "{}",
        serde_json::to_string(&stamped).expect("serialize record")
    )
    .expect("append the journal record");

    env.start_daemon("de-test-replay-2");

    // Ask the daemon over its socket, serialized with the crate's own type.
    let socket = env.root().join(".daemoneye/var/run/daemoneye.sock");
    let stream = tokio::net::UnixStream::connect(&socket)
        .await
        .expect("connect to the daemon socket");
    let (rx, mut tx) = stream.into_split();
    let mut rx = tokio::io::BufReader::new(rx);
    daemoneye::cli::commands::send_request(&mut tx, daemoneye::ipc::Request::AlertList)
        .await
        .expect("send AlertList");
    let reply = daemoneye::cli::commands::recv(&mut rx)
        .await
        .expect("read the AlertList reply");

    let daemoneye::ipc::Response::AlertState { alerts } = reply else {
        panic!("expected Response::AlertState, got {reply:?}");
    };
    assert!(
        alerts.iter().any(|a| a.fingerprint == "fp-08a-replay-e2e"),
        "the journaled firing alert must be in the AlertList reply (root {}): {alerts:?}",
        env.root().display()
    );
}

/// `daemoneye notices --follow` streams a live notice over `Request::Subscribe`
/// (M38 phase 10b).
///
/// Start an isolated daemon, connect to its socket, send `Subscribe` filtered
/// to webhook sources and read the ack, then post a firing alert to its
/// webhook. Within 10 s a `Response::Notice` carrying the alert's name must
/// arrive on the subscription.
#[tokio::test]
async fn notices_follow_streams_a_webhook_alert() {
    let mut env = IsolatedEnv::new();
    env.set_stub_response("ok".to_string());
    env.start_stub().await;
    env.start_daemon("de-test-follow");

    let socket = env.root().join(".daemoneye/var/run/daemoneye.sock");
    let stream = tokio::net::UnixStream::connect(&socket)
        .await
        .expect("connect to the daemon socket");
    let (rx, mut tx) = stream.into_split();
    let mut rx = tokio::io::BufReader::new(rx);
    daemoneye::cli::commands::send_request(
        &mut tx,
        daemoneye::ipc::Request::Subscribe {
            filter: daemoneye::bus::Filter {
                sources: vec![daemoneye::bus::Source::Webhook],
                ..daemoneye::bus::Filter::default()
            },
        },
    )
    .await
    .expect("send Subscribe");
    let ack = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        daemoneye::cli::commands::recv(&mut rx),
    )
    .await
    .expect("the Subscribe ack arrives in time")
    .expect("read the Subscribe ack");
    assert!(
        matches!(ack, daemoneye::ipc::Response::Ok),
        "the first reply is the ack, got {ack:?}"
    );

    let body = serde_json::json!({
        "alerts": [{
            "status": "firing",
            "alertname": "FollowDiskFull",
            "labels": {"severity": "warning", "alertname": "FollowDiskFull"}
        }]
    });
    let (status, _) = env.post_webhook(&body).await;
    assert_eq!(status, 200, "the webhook accepted the alert");

    let notice = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match daemoneye::cli::commands::recv(&mut rx).await {
                Ok(daemoneye::ipc::Response::Notice { notice }) => return Ok(notice),
                Ok(_) => continue,
                Err(e) => return Err(e),
            }
        }
    })
    .await
    .expect("a Response::Notice arrives within 10 s")
    .expect("read the streamed notice");
    assert_eq!(
        notice.name, "FollowDiskFull",
        "the streamed notice is the posted alert"
    );
}

/// `daemoneye restart` hands over to a successor: the CLI exits 0 printing
/// `restarted: pid`, `daemoneye status` afterwards succeeds against a
/// daemon whose pid differs from the first, and a chat attaching to the
/// successor gets the restart notice naming both pids (M46 08f2).
#[tokio::test]
async fn restart_hands_over_to_a_new_daemon() {
    if !tmux_available() {
        eprintln!("SKIP: tmux not available");
        return;
    }

    let mut env = IsolatedEnv::new();
    env.start_daemon("de-test-restart");
    let pid_file = env.root().join(".daemoneye/var/run/daemoneye.pid");
    let old_pid = std::fs::read_to_string(&pid_file)
        .unwrap_or_default()
        .trim()
        .to_string();
    assert!(!old_pid.is_empty(), "the pid file names the first daemon");

    let out = env
        .daemoneye(&["restart"])
        .output()
        .expect("run daemoneye restart");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "restart failed (exit {}): stdout: {stdout} stderr: {} log: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr),
        env.daemon_log()
    );
    assert!(
        stdout.contains("restarted: pid"),
        "the success line names the handover: {stdout}"
    );

    // The successor's pid differs from the first daemon's.
    let new_pid = std::fs::read_to_string(&pid_file)
        .unwrap_or_default()
        .trim()
        .to_string();
    assert_ne!(old_pid, new_pid, "the successor replaced the first daemon");

    // A chat attaching to the successor sees the handover in the attach
    // reply's one SystemMsg (M46 08f2).
    let socket = env.root().join(".daemoneye/var/run/daemoneye.sock");
    let stream = tokio::net::UnixStream::connect(&socket)
        .await
        .expect("connect to the successor's socket");
    let (rx, mut tx) = stream.into_split();
    let mut rx = tokio::io::BufReader::new(rx);
    daemoneye::cli::commands::send_request(
        &mut tx,
        daemoneye::ipc::Request::ChatAttach {
            session_id: "de-attach-restart".to_string(),
            protocol: daemoneye::ipc::PROTOCOL_VERSION,
        },
    )
    .await
    .expect("send ChatAttach");
    let first = daemoneye::cli::commands::recv(&mut rx)
        .await
        .expect("read the attach reply");
    let daemoneye::ipc::Response::SystemMsg(msg) = first else {
        panic!("expected a SystemMsg with the restart notice, got {first:?}");
    };
    assert!(
        msg.contains(&old_pid),
        "the notice names the old pid ({old_pid}): {msg}"
    );
    assert!(
        msg.contains(&new_pid),
        "the notice names the new pid ({new_pid}): {msg}"
    );
    let ok = daemoneye::cli::commands::recv(&mut rx)
        .await
        .expect("read the Ok after the notice");
    assert!(
        matches!(ok, daemoneye::ipc::Response::Ok),
        "one SystemMsg then Ok, got {ok:?}"
    );

    // `daemoneye status` succeeds against the successor.
    let status_out = env
        .daemoneye(&["status"])
        .output()
        .expect("run daemoneye status");
    assert!(
        status_out.status.success(),
        "status failed after the restart: {}",
        String::from_utf8_lossy(&status_out.stderr)
    );
}

/// A restart whose successor failed leaves `var/run/restart-failed`, and no
/// daemon runs: `daemoneye status` names the recorded reason after the
/// not-running line.
#[test]
fn status_shows_a_failed_restart_with_no_daemon() {
    let env = IsolatedEnv::new();
    let run_dir = env.root().join(".daemoneye/var/run");
    std::fs::create_dir_all(&run_dir).expect("create var/run");
    std::fs::write(run_dir.join("restart-failed"), "1796500000 lock held\n")
        .expect("write the failure record");

    let out = env
        .daemoneye(&["status"])
        .output()
        .expect("run daemoneye status");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "no daemon runs: {stderr}");
    assert!(
        stderr.contains("last restart failed: lock held"),
        "status names the failed restart: {stderr}"
    );
}

/// With a `restart-notice` and a `restart-failed` file written into
/// `var/run` before a hand-started daemon starts, a `ChatAttach` gets a
/// `SystemMsg` naming the failure reason, and both files are gone afterwards
/// (M46 08f2, the failed-restart case).
#[tokio::test]
async fn restart_failure_record_is_delivered_to_the_next_chat() {
    failed_restart_reaches_the_next_chat(0, "de-attach-failed-restart").await;
}

/// The same, with the handover an hour before the daemon is started by hand:
/// the delivery bound counts from this daemon's start, not from the notice's
/// `ts` (bug-08f2-1).
#[tokio::test]
async fn a_failed_restart_is_reported_long_after_the_handover() {
    failed_restart_reaches_the_next_chat(3600, "de-attach-late-start").await;
}

/// Seed a notice written `handover_age_secs` ago plus a failure record,
/// start a daemon, attach a chat, and check the reply names the failure.
async fn failed_restart_reaches_the_next_chat(handover_age_secs: u64, daemon: &str) {
    let mut env = IsolatedEnv::new();
    let run_dir = env.root().join(".daemoneye/var/run");
    std::fs::create_dir_all(&run_dir).expect("create var/run");

    // The notice shape `signal_handover` writes: the JSON line
    // `restart_notice::serialize` puts on disk. `HOME` is not yet pointed at
    // this root from this process, so the file is written by hand.
    let notice = serde_json::json!({
        "old_pid": 4242,
        "keys": ["sandbox.enabled"],
        "sessions": [],
        "ts": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
            .saturating_sub(handover_age_secs),
    });
    std::fs::write(run_dir.join("restart-notice"), format!("{notice}\n"))
        .expect("write the restart notice");
    std::fs::write(run_dir.join("restart-failed"), "1796500001 lock held\n")
        .expect("write the failure record");

    env.start_daemon(daemon);

    // A session the notice does not name, with a live chat: the failure-only
    // delivery names no session, but this notice names none either, so any
    // session gets it.
    let socket = env.root().join(".daemoneye/var/run/daemoneye.sock");
    let stream = tokio::net::UnixStream::connect(&socket)
        .await
        .expect("connect to the daemon socket");
    let (rx, mut tx) = stream.into_split();
    let mut rx = tokio::io::BufReader::new(rx);
    daemoneye::cli::commands::send_request(
        &mut tx,
        daemoneye::ipc::Request::ChatAttach {
            session_id: "de-attach-failed".to_string(),
            protocol: daemoneye::ipc::PROTOCOL_VERSION,
        },
    )
    .await
    .expect("send ChatAttach");
    let first = daemoneye::cli::commands::recv(&mut rx)
        .await
        .expect("read the attach reply");
    let daemoneye::ipc::Response::SystemMsg(msg) = first else {
        panic!("expected a SystemMsg naming the failure, got {first:?}");
    };
    assert!(msg.contains("4242"), "the notice names the old pid: {msg}");
    assert!(
        msg.contains("lock held"),
        "the notice names the failure reason: {msg}"
    );
    let ok = daemoneye::cli::commands::recv(&mut rx)
        .await
        .expect("read the Ok after the notice");
    assert!(
        matches!(ok, daemoneye::ipc::Response::Ok),
        "one SystemMsg then Ok, got {ok:?}"
    );

    assert!(
        !run_dir.join("restart-notice").exists(),
        "the notice file is gone after the daemon read it"
    );
    assert!(
        !run_dir.join("restart-failed").exists(),
        "the failure record is gone after the daemon read it"
    );
}

/// A config file with an `Error` refuses the restart: the CLI exits 1
/// printing `restart refused`, and the original pid still answers.
#[test]
fn restart_refuses_on_a_config_with_errors() {
    if !tmux_available() {
        eprintln!("SKIP: tmux not available");
        return;
    }

    let mut env = IsolatedEnv::new();
    env.start_daemon("de-test-restart-refuse");
    let pid_file = env.root().join(".daemoneye/var/run/daemoneye.pid");
    let old_pid = std::fs::read_to_string(&pid_file)
        .unwrap_or_default()
        .trim()
        .to_string();

    // Write a config with an unknown key (an `Error` diagnostic).
    let config_path = env.root().join(".daemoneye/etc/config.toml");
    let config = std::fs::read_to_string(&config_path).expect("read config.toml");
    std::fs::write(&config_path, format!("{config}\nbogus_key = 1\n")).expect("append error key");

    let out = env
        .daemoneye(&["restart"])
        .output()
        .expect("run daemoneye restart");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "the restart must fail closed: stdout {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        stderr.contains("restart refused"),
        "the refusal names itself: {stderr}"
    );

    // The original pid still answers.
    let pid_now = std::fs::read_to_string(&pid_file)
        .unwrap_or_default()
        .trim()
        .to_string();
    assert_eq!(old_pid, pid_now, "the daemon kept running");
    let ping_out = env
        .daemoneye(&["ping"])
        .output()
        .expect("run daemoneye ping");
    assert!(
        ping_out.status.success(),
        "the refused daemon still answers: {}",
        String::from_utf8_lossy(&ping_out.stderr)
    );
}

/// `daemoneye restart --cancel-running` hands over to a successor when
/// nothing is in flight: exit 0, prints `restarted: pid`, and the daemon
/// is stopped afterwards. An in-flight ghost run needs a model, so the
/// cancellation itself is tested in-process against `check_in_flight`, the
/// function `handle_restart` calls:
/// `daemon::restart::tests::cancel_running_cancels_ghost_runs_and_waits_for_their_guards`.
#[test]
fn restart_with_cancel_running_hands_over_when_nothing_is_in_flight() {
    if !tmux_available() {
        eprintln!("SKIP: tmux not available");
        return;
    }

    let mut env = IsolatedEnv::new();
    env.start_daemon("de-test-restart-cancel");

    let out = env
        .daemoneye(&["restart", "--cancel-running"])
        .output()
        .expect("run daemoneye restart --cancel-running");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "restart --cancel-running failed (exit {}): stdout: {stdout} stderr: {} log: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr),
        env.daemon_log()
    );
    assert!(
        stdout.contains("restarted: pid"),
        "the success line names the handover: {stdout}"
    );

    env.stop_daemon();
}

/// `daemoneye stop` returns once the daemon is gone, not when it has agreed to
/// go: what it writes on its way out is there, and another can start.
#[test]
fn stop_returns_when_the_daemon_is_gone() {
    let mut env = IsolatedEnv::new();
    env.start_daemon("de-test-stop");
    let stop = env.daemoneye(&["stop"]).output().expect("run stop");
    assert!(stop.status.success(), "{stop:?}");
    let lock = env.root().join(".daemoneye/var/run/daemoneye.pid");
    let lock = std::fs::File::open(lock).expect("the lock file");
    assert!(lock.try_lock().is_ok(), "the daemon still holds its lock");
}
