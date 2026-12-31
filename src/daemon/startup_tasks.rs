//! Background supervisor tasks spawned by `run_daemon`: scheduler ticks,
//! webhook server, session counters, OSC 7501 program notices, and periodic
//! session/artifact/sandbox cleanup.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::config::{Config, Secret};
use crate::daemon::scheduled::run_scheduled_job;
use crate::daemon::{DaemonState, scheduled, supervise};

pub(super) fn spawn_scheduler_task(shutdown: Arc<AtomicBool>, state: Arc<DaemonState>) {
    tokio::spawn(supervise("scheduler", shutdown, move || {
        let state_sched = Arc::clone(&state);
        async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                let due = scheduled::due_jobs_for_tick(&state_sched.schedules);
                for job in due {
                    let state2 = Arc::clone(&state_sched);
                    tokio::spawn(async move {
                        let _ = run_scheduled_job(job, &state2).await;
                    });
                }
            }
        }
    }));
}

pub(super) async fn spawn_webhook_task(
    shutdown: Arc<AtomicBool>,
    state: Arc<DaemonState>,
    startup_config: &Config,
) -> Result<()> {
    if !startup_config.webhook.enabled {
        return Ok(());
    }
    let listener = crate::daemon::webhook::bind(startup_config).await?;
    if startup_config
        .webhook
        .secret
        .as_ref()
        .map(Secret::expose)
        .unwrap_or_default()
        .is_empty()
    {
        log::warn!(
            "Webhook listener enabled on port {} — no auth (ask DaemonEye in \
             `daemoneye chat` to set webhook.secret, or run \
             `daemoneye config set-secret webhook.secret`)",
            startup_config.webhook.port
        );
    } else {
        log::info!(
            "Webhook listener enabled on port {} — Bearer token auth required",
            startup_config.webhook.port
        );
    }
    tokio::spawn(crate::daemon::run_once(
        "webhook",
        shutdown,
        crate::daemon::webhook::serve(listener, state),
    ));
    Ok(())
}

async fn session_counters_loop(state: Arc<DaemonState>) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tick.tick().await;
        let session_ids = state.presence.session_ids();
        crate::daemon::counters::counters_tick_with_state(
            &state,
            &state.shells,
            state.metrics.ghosts.active() as u32,
            &session_ids,
            |sid, frame| {
                crate::daemon::counters::presence_push_to_session(&state.presence, sid, frame);
            },
        );
        if !session_ids.is_empty() {
            push_factory_counts(&state).await;
        }
    }
}

/// The ledgers are files, so they are looked at off the runtime.
async fn push_factory_counts(state: &Arc<DaemonState>) {
    let seen = Arc::clone(state);
    let counts = tokio::task::spawn_blocking(move || seen.factory.counts()).await;
    match counts {
        Ok(counts) => state.factory.push_counts(counts, |frame| {
            state.presence.broadcast_frame(frame);
        }),
        Err(e) => log::warn!("cannot count the factory's runs: {e}"),
    }
}

pub(super) fn spawn_session_counters_task(shutdown: Arc<AtomicBool>, state: Arc<DaemonState>) {
    tokio::spawn(supervise("session-counters", shutdown, move || {
        session_counters_loop(Arc::clone(&state))
    }));
}

pub(super) fn spawn_program_notices_task(shutdown: Arc<AtomicBool>, state: &DaemonState) {
    crate::daemon::program_notices::spawn_program_notices_task(
        shutdown,
        state.shells.clone(),
        state.bus.clone(),
    );
}

async fn run_hourly_cleanup_sweep(
    state: &DaemonState,
    log_path: &Option<PathBuf>,
    active_ids: &std::collections::HashSet<String>,
) {
    let tick_config = state.config.current();
    crate::daemon::utils::sweep_event_segments(tick_config.events.retention.get());
    crate::daemon::utils::sweep_session_archives(
        tick_config.sessions.archive_retention.get(),
        active_ids,
    );
    crate::daemon::utils::sweep_session_logs(tick_config.sessions.log_retention.get(), active_ids);
    crate::daemon::utils::sweep_pane_logs(tick_config.retention.pane_log_retention.get());
    crate::daemon::utils::sweep_agent_mailboxes(tick_config.retention.mailbox_retention.get());
    crate::factory::results::sweep_conversations(
        &crate::factory::factory_root(),
        chrono::Utc::now(),
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    crate::shell::reap_and_sweep(
        &state.shells,
        &crate::config::shells_dir(),
        tick_config.shells.exited_retention.get().as_secs(),
        now,
    );
    crate::daemon::executor::knowledge::reap_idle_shells(
        &state.shells,
        &state.presence,
        tick_config.shells.idle_reap.get().as_secs(),
        now,
    )
    .await;
    let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
    for reaped in crate::daemon::executor::chat_sandbox::reap_idle_chat_sandboxes(
        &state.sandboxes,
        &crate::shell::real_runner(program),
        &state.shells,
        now,
    )
    .await
    {
        if let Some(audit) = reaped.egress {
            crate::daemon::utils::log_event(
                "sandbox_egress",
                crate::daemon::executor::sbx::egress_event(&reaped.name, &audit),
            );
        }
        crate::daemon::utils::log_event(
            "chat_sandbox_teardown",
            serde_json::json!({ "sandbox": reaped.name, "outcome": format!("{:?}", reaped.teardown) }),
        );
    }
    let mut live_shell_ids = std::collections::BTreeSet::new();
    crate::shell::with_shells(&state.shells, |store| {
        live_shell_ids.extend(store.keys().cloned());
    });
    crate::daemon::utils::sweep_shell_logs(tick_config.shells.log_retention.get(), &live_shell_ids);
    if let Some(lp) = log_path
        && crate::daemon::utils::rotate_log_file(
            lp,
            tick_config.logging.log_max_size.get(),
            tick_config.logging.log_keep_count,
        )
    {
        crate::daemon::utils::reattach_log_fds(lp);
    }
}

pub(super) fn spawn_session_cleanup_task(
    shutdown: Arc<AtomicBool>,
    state: Arc<DaemonState>,
    log_file: Option<PathBuf>,
) {
    tokio::spawn(supervise("session-cleanup", shutdown, move || {
        let state_cleanup = Arc::clone(&state);
        let log_path = log_file.clone();
        async move {
            let mut sweep_counter = 0u32;
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let (_evicted, active_ids) = crate::daemon::session::cleanup_pass(
                    &state_cleanup.sessions,
                    &state_cleanup.presence,
                    Instant::now(),
                    Duration::from_secs(1800),
                );
                sweep_counter = sweep_counter.wrapping_add(1);
                if sweep_counter.is_multiple_of(60) {
                    run_hourly_cleanup_sweep(&state_cleanup, &log_path, &active_ids).await;
                }
                // Every 60 s pass, not only the hourly one: a sandbox
                // shell's sandbox lives as long as its shell, and no live
                // shell naming it means it goes within about a minute. No
                // `de-shell-*` name in `created` makes no sbx call.
                let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
                crate::daemon::executor::shell_sandbox::reap_shell_sandboxes(
                    &state_cleanup.sandboxes,
                    &crate::shell::real_runner(program),
                    &state_cleanup.shells,
                )
                .await;
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_hourly_sweep_removes_old_conversations_of_the_factory() {
        use crate::factory::{FinishReason, LedgerRecord, append, factory_root};
        let (_guard, _home) = crate::test_home();
        let run = factory_root().join("r20260101-000000-aaaa");
        let step = run.join("steps/p01-draft-1");
        std::fs::create_dir_all(&step).expect("mkdir");
        std::fs::write(step.join("conversation.jsonl"), "x").expect("write");
        let ended = LedgerRecord::RunFinished {
            ts: chrono::Utc::now() - chrono::Duration::days(31),
            reason: FinishReason::Finished,
        };
        append(&run.join("ledger.jsonl"), &ended).expect("append");
        let state = DaemonState::new_for_test(Config::default());
        run_hourly_cleanup_sweep(&state, &None, &Default::default()).await;
        assert!(step.exists() && !step.join("conversation.jsonl").exists());
    }
}
