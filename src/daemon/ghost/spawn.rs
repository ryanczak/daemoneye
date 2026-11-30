//! The one spawner every Ghost Shell spawn path goes through.
//!
//! Each path's lifecycle notices differ, so a [`SpawnNotices`] impl carries
//! what that path publishes and logs; `reserve`, `start` and `run_turn` own
//! the shared sequence (reserve slot → start session → run turn).

use crate::config::Config;
use crate::daemon::ghost::{GhostManager, reserve_ghost_slot, trigger_ghost_turn};
use crate::daemon::session::SessionStore;
use crate::runbook::Runbook;
use crate::scheduler::ScheduleStore;
use crate::webhook::{GhostEvent, publish_ghost_event};
use std::sync::Arc;

/// What a spawn path publishes and logs at each lifecycle moment.
///
/// Every hook defaults to doing nothing; each path implements exactly the
/// moments it reports today.
pub(crate) trait SpawnNotices {
    /// The concurrency cap was reached and the ghost is skipped.
    fn skipped(&self, _max: usize) {}

    /// The session started.
    fn started(&self, _session_id: &str, _session_log: &str) {}

    /// The turn completed.
    fn completed(&self, _session_id: &str, _session_log: &str) {}

    /// The turn failed.
    fn failed(&self, _session_id: &str, _session_log: &str, _error: &anyhow::Error) {}
}

/// A session the spawner started: its id and the path of its session log.
pub(crate) struct StartedGhost {
    pub session_id: String,
    pub session_log: String,
}

/// Reserve a concurrency slot, reporting `skipped` when the cap is reached.
pub(crate) fn reserve(
    config: &Config,
    notices: &impl SpawnNotices,
) -> Option<crate::daemon::stats::GhostSlot> {
    let max = config.ghost.max_concurrent_ghosts;
    match reserve_ghost_slot(config) {
        Some(slot) => Some(slot),
        None => {
            notices.skipped(max);
            None
        }
    }
}

/// The arguments `start` passes through to `start_session_with_config`.
pub(crate) struct StartArgs<'a> {
    pub runbook: &'a Runbook,
    pub ghost_config: &'a crate::ipc::GhostConfig,
    pub message: &'a str,
    pub trigger: crate::daemon::GhostTrigger,
    pub ghost_commands_default: bool,
}

/// Start the session and report `started`.
pub(crate) async fn start(
    sessions: SessionStore,
    args: StartArgs<'_>,
    slot: crate::daemon::stats::GhostSlot,
    notices: &impl SpawnNotices,
) -> StartedGhost {
    let session_id = GhostManager::start_session_with_config(
        sessions,
        args.runbook,
        args.ghost_config,
        args.message,
        args.trigger,
        args.ghost_commands_default,
        slot,
    )
    .await;
    let session_log = crate::daemon::session::session_file(&session_id)
        .display()
        .to_string();
    notices.started(&session_id, &session_log);
    StartedGhost {
        session_id,
        session_log,
    }
}

/// Run the ghost's first turn and report `completed` or `failed`. The turn's
/// own `Result` comes back so the path can do its bookkeeping (`mark_done`).
pub(crate) async fn run_turn(
    session_id: &str,
    sessions: &SessionStore,
    config: &Config,
    schedule_store: &Arc<ScheduleStore>,
    notices: &impl SpawnNotices,
) -> anyhow::Result<()> {
    let session_log = crate::daemon::session::session_file(session_id)
        .display()
        .to_string();
    match trigger_ghost_turn(session_id, sessions, config, schedule_store).await {
        Ok(()) => {
            notices.completed(session_id, &session_log);
            Ok(())
        }
        Err(e) => {
            notices.failed(session_id, &session_log, &e);
            Err(e)
        }
    }
}

// ---------------------------------------------------------------------------
// Per-path notice impls
// ---------------------------------------------------------------------------

/// The webhook path: publishes on the webhook state's bus, names the alert.
pub(crate) struct WebhookNotices<'a> {
    pub bus: &'a crate::bus::Bus,
    pub alert_name: &'a str,
}

impl SpawnNotices for WebhookNotices<'_> {
    fn skipped(&self, max: usize) {
        log::warn!(
            "Webhook: ghost shell skipped for '{}' — concurrency limit ({}) reached",
            self.alert_name,
            max
        );
        publish_ghost_event(
            self.bus,
            GhostEvent::Skipped,
            self.alert_name,
            &format!(
                "[Ghost Shell Skipped] Concurrency limit reached for alert: {}",
                self.alert_name
            ),
        );
    }

    fn started(&self, _session_id: &str, session_log: &str) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Started,
            self.alert_name,
            &format!(
                "[Ghost Shell Started] Autonomous remediation triggered for alert: {} — session log: {}",
                self.alert_name, session_log
            ),
        );
    }

    fn completed(&self, _session_id: &str, session_log: &str) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Completed,
            self.alert_name,
            &format!(
                "[Ghost Shell Completed] Autonomous remediation finished for alert: {} — session log: {}",
                self.alert_name, session_log
            ),
        );
    }

    fn failed(&self, session_id: &str, session_log: &str, error: &anyhow::Error) {
        log::error!("Ghost Turn: failed for {}: {}", session_id, error);
        publish_ghost_event(
            self.bus,
            GhostEvent::Failed,
            self.alert_name,
            &format!(
                "[Ghost Shell Failed] Autonomous remediation failed for alert: {} — {} — session log: {}",
                self.alert_name, error, session_log
            ),
        );
    }
}

/// The scheduler path: publishes on the scheduler's bus, names the job.
/// `mark_done` stays at the scheduler site.
pub(crate) struct ScheduledNotices<'a> {
    pub bus: &'a crate::bus::Bus,
    pub job_name: &'a str,
}

impl SpawnNotices for ScheduledNotices<'_> {
    fn skipped(&self, max: usize) {
        log::warn!(
            "Scheduled ghost job '{}': skipped — concurrency limit ({}) reached",
            self.job_name,
            max
        );
        publish_ghost_event(
            self.bus,
            GhostEvent::Skipped,
            self.job_name,
            &format!(
                "[Ghost Shell Skipped] Scheduled job '{}' skipped — concurrency limit reached",
                self.job_name
            ),
        );
    }

    fn started(&self, _session_id: &str, session_log: &str) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Started,
            self.job_name,
            &format!(
                "[Ghost Shell Started] Scheduled job '{}' started autonomous session — session log: {}",
                self.job_name, session_log
            ),
        );
    }

    fn completed(&self, _session_id: &str, session_log: &str) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Completed,
            self.job_name,
            &format!(
                "[Ghost Shell Completed] Scheduled job '{}' finished — session log: {}",
                self.job_name, session_log
            ),
        );
    }

    fn failed(&self, _session_id: &str, session_log: &str, error: &anyhow::Error) {
        log::error!("Scheduled ghost job '{}' failed: {}", self.job_name, error);
        publish_ghost_event(
            self.bus,
            GhostEvent::Failed,
            self.job_name,
            &format!(
                "[Ghost Shell Failed] Scheduled job '{}' error: {} — session log: {}",
                self.job_name, error, session_log
            ),
        );
    }
}

/// The resume path: publishes on the resume run's bus (production passes
/// `crate::bus::global()`; tests inject a private bus), named after the
/// runbook; its turn failure keeps the log line.
pub(crate) struct ResumeNotices<'a> {
    pub bus: &'a crate::bus::Bus,
    pub run_id: String,
    pub runbook_name: String,
}

impl SpawnNotices for ResumeNotices<'_> {
    fn skipped(&self, _max: usize) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Skipped,
            &self.runbook_name,
            &format!(
                "[Ghost Shell Skipped] Resumed run {} skipped — concurrency limit reached",
                self.run_id
            ),
        );
    }

    fn started(&self, session_id: &str, session_log: &str) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Started,
            &self.runbook_name,
            &format!(
                "[Ghost Shell Started] Resumed run {} as ghost session {} — session log: {}",
                self.run_id, session_id, session_log
            ),
        );
    }

    fn completed(&self, _session_id: &str, session_log: &str) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Completed,
            &self.runbook_name,
            &format!(
                "[Ghost Shell Completed] Resumed run {} finished — session log: {}",
                self.run_id, session_log
            ),
        );
    }

    fn failed(&self, session_id: &str, session_log: &str, error: &anyhow::Error) {
        log::error!("resumed ghost turn failed for {session_id}: {error}");
        publish_ghost_event(
            self.bus,
            GhostEvent::Failed,
            &self.runbook_name,
            &format!(
                "[Ghost Shell Failed] Resumed run {} error: {} — session log: {}",
                self.run_id, error, session_log
            ),
        );
    }
}

/// Publishes nothing at any moment: for a path that reports `started`
/// itself once the values its notice needs exist (the tool path's job id
/// is the session id `start` returns).
pub(crate) struct SilentNotices;

impl SpawnNotices for SilentNotices {}

/// The spawn-ghost-shell tool path: publishes Started (with the job id) on
/// the global bus; its consumer reports Completed/Failed. Production passes
/// `crate::bus::global()`; tests inject a private bus.
pub(crate) struct ToolNotices<'a> {
    pub bus: &'a crate::bus::Bus,
    pub runbook_name: String,
    pub job_id: String,
}

impl SpawnNotices for ToolNotices<'_> {
    fn skipped(&self, _max: usize) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Skipped,
            &self.runbook_name,
            &format!(
                "[Ghost Shell Skipped] AI-requested ghost shell skipped for runbook: {} — concurrency limit reached",
                self.runbook_name
            ),
        );
    }

    fn started(&self, _session_id: &str, _session_log: &str) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Started,
            &self.runbook_name,
            &format!(
                "[Ghost Shell Started] AI-requested ghost shell started for runbook: {} (job_id: {})",
                self.runbook_name, self.job_id
            ),
        );
    }
}

/// The tool's chat consumer: publishes on the global bus. Production passes
/// `crate::bus::global()`; tests inject a private bus.
pub(crate) struct ChatSpawnNotices<'a> {
    pub bus: &'a crate::bus::Bus,
    pub runbook_name: String,
}

impl SpawnNotices for ChatSpawnNotices<'_> {
    fn completed(&self, _session_id: &str, session_log: &str) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Completed,
            &self.runbook_name,
            &format!(
                "[Ghost Shell Completed] AI-requested ghost shell finished for runbook: {} — session log: {}",
                self.runbook_name, session_log
            ),
        );
    }

    fn failed(&self, session_id: &str, session_log: &str, error: &anyhow::Error) {
        log::error!(
            "SpawnGhost: ghost turn failed for {}: {}",
            session_id,
            error
        );
        self.publish_failed(session_log, error);
    }
}

impl ChatSpawnNotices<'_> {
    /// The tool's Failed notice alone, without the chat consumer's log line:
    /// the nested consumer shares the title but logs its own line.
    fn publish_failed(&self, session_log: &str, error: &anyhow::Error) {
        publish_ghost_event(
            self.bus,
            GhostEvent::Failed,
            &self.runbook_name,
            &format!(
                "[Ghost Shell Failed] AI-requested ghost shell error for runbook: {} — {} — session log: {}",
                self.runbook_name, error, session_log
            ),
        );
    }
}

/// The tool's nested-ghost consumer: publishes the same Completed/Failed
/// titles as the chat consumer (the same tool, a different consumer), keeps
/// the `ghost_error` log pair, and names its skipped/started silent.
pub(crate) struct NestedSpawnNotices<'a> {
    pub bus: &'a crate::bus::Bus,
    pub runbook_name: String,
    pub session_id: String,
    pub turn: usize,
}

impl SpawnNotices for NestedSpawnNotices<'_> {
    fn completed(&self, session_id: &str, session_log: &str) {
        ChatSpawnNotices {
            bus: self.bus,
            runbook_name: self.runbook_name.clone(),
        }
        .completed(session_id, session_log);
    }

    fn failed(&self, ghost_sid: &str, session_log: &str, error: &anyhow::Error) {
        log::error!("nested SpawnGhost failed for {}: {}", ghost_sid, error);
        crate::daemon::utils::log_event(
            "ghost_error",
            serde_json::json!({
                "session_id": self.session_id,
                "turn": self.turn,
                "error": format!("nested SpawnGhost failed for {ghost_sid}: {error}"),
            }),
        );
        ChatSpawnNotices {
            bus: self.bus,
            runbook_name: self.runbook_name.clone(),
        }
        .publish_failed(session_log, error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::{Bus, Filter, Notice};
    use std::sync::Mutex;

    #[test]
    fn each_paths_notices_name_kind_and_text() {
        let (_guard, _tmp) = crate::test_home();
        let bus = Bus::new();
        let seen: Arc<Mutex<Vec<Notice>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        bus.subscribe_inline("capture", Filter::default(), move |n| {
            sink.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(n.clone());
        });

        let session_log = "/tmp/s.jsonl";
        let error = anyhow::anyhow!("exit 1");
        // Assert the vector's length, then return the newest notice.
        let last = |seen: &Arc<Mutex<Vec<Notice>>>, n: usize, what: &str| -> Notice {
            let v = seen.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(v.len(), n, "expected {} notices after {}", n, what);
            v.last()
                .unwrap_or_else(|| panic!("{} notice missing", what))
                .clone()
        };

        // Webhook: all four moments publish.
        WebhookNotices {
            bus: &bus,
            alert_name: "disk-full",
        }
        .skipped(3);
        let n = last(&seen, 1, "webhook skipped");
        assert_eq!(n.name, "disk-full");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("skipped"));
        assert_eq!(
            n.title,
            "[Ghost Shell Skipped] Concurrency limit reached for alert: disk-full"
        );

        WebhookNotices {
            bus: &bus,
            alert_name: "disk-full",
        }
        .started("g-1", session_log);
        let n = last(&seen, 2, "webhook started");
        assert_eq!(n.name, "disk-full");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("started"));
        assert_eq!(
            n.title,
            "[Ghost Shell Started] Autonomous remediation triggered for alert: disk-full — session log: /tmp/s.jsonl"
        );

        WebhookNotices {
            bus: &bus,
            alert_name: "disk-full",
        }
        .completed("g-1", session_log);
        let n = last(&seen, 3, "webhook completed");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("completed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Completed] Autonomous remediation finished for alert: disk-full — session log: /tmp/s.jsonl"
        );

        WebhookNotices {
            bus: &bus,
            alert_name: "disk-full",
        }
        .failed("g-1", session_log, &error);
        let n = last(&seen, 4, "webhook failed");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("failed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Failed] Autonomous remediation failed for alert: disk-full — exit 1 — session log: /tmp/s.jsonl"
        );

        // Scheduler: all four moments publish.
        ScheduledNotices {
            bus: &bus,
            job_name: "nightly",
        }
        .skipped(3);
        let n = last(&seen, 5, "scheduler skipped");
        assert_eq!(n.name, "nightly");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("skipped"));
        assert_eq!(
            n.title,
            "[Ghost Shell Skipped] Scheduled job 'nightly' skipped — concurrency limit reached"
        );

        ScheduledNotices {
            bus: &bus,
            job_name: "nightly",
        }
        .started("g-1", session_log);
        let n = last(&seen, 6, "scheduler started");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("started"));
        assert_eq!(
            n.title,
            "[Ghost Shell Started] Scheduled job 'nightly' started autonomous session — session log: /tmp/s.jsonl"
        );

        ScheduledNotices {
            bus: &bus,
            job_name: "nightly",
        }
        .completed("g-1", session_log);
        let n = last(&seen, 7, "scheduler completed");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("completed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Completed] Scheduled job 'nightly' finished — session log: /tmp/s.jsonl"
        );

        ScheduledNotices {
            bus: &bus,
            job_name: "nightly",
        }
        .failed("g-1", session_log, &error);
        let n = last(&seen, 8, "scheduler failed");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("failed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Failed] Scheduled job 'nightly' error: exit 1 — session log: /tmp/s.jsonl"
        );
        // Resume: all four moments publish.
        ResumeNotices {
            bus: &bus,
            run_id: "r-1".to_string(),
            runbook_name: "rotate-logs".to_string(),
        }
        .skipped(3);
        let n = last(&seen, 9, "resume skipped");
        assert_eq!(n.name, "rotate-logs");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("skipped"));
        assert_eq!(
            n.title,
            "[Ghost Shell Skipped] Resumed run r-1 skipped — concurrency limit reached"
        );

        ResumeNotices {
            bus: &bus,
            run_id: "r-1".to_string(),
            runbook_name: "rotate-logs".to_string(),
        }
        .started("g-1", session_log);
        let n = last(&seen, 10, "resume started");
        assert_eq!(n.name, "rotate-logs");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("started"));
        assert_eq!(
            n.title,
            "[Ghost Shell Started] Resumed run r-1 as ghost session g-1 — session log: /tmp/s.jsonl"
        );

        ResumeNotices {
            bus: &bus,
            run_id: "r-1".to_string(),
            runbook_name: "rotate-logs".to_string(),
        }
        .completed("g-1", session_log);
        let n = last(&seen, 11, "resume completed");
        assert_eq!(n.name, "rotate-logs");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("completed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Completed] Resumed run r-1 finished — session log: /tmp/s.jsonl"
        );

        ResumeNotices {
            bus: &bus,
            run_id: "r-1".to_string(),
            runbook_name: "rotate-logs".to_string(),
        }
        .failed("g-1", session_log, &error);
        let n = last(&seen, 12, "resume failed");
        assert_eq!(n.name, "rotate-logs");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("failed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Failed] Resumed run r-1 error: exit 1 — session log: /tmp/s.jsonl"
        );

        // Tool: Skipped and Started publish; Completed/Failed stay silent
        // (their consumers report them).
        ToolNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
            job_id: "j-1".to_string(),
        }
        .skipped(3);
        let n = last(&seen, 13, "tool skipped");
        assert_eq!(n.name, "rotate-logs");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("skipped"));
        assert_eq!(
            n.title,
            "[Ghost Shell Skipped] AI-requested ghost shell skipped for runbook: rotate-logs — concurrency limit reached"
        );
        ToolNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
            job_id: "j-1".to_string(),
        }
        .completed("g-1", session_log);
        ToolNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
            job_id: "j-1".to_string(),
        }
        .failed("g-1", session_log, &error);
        last(&seen, 13, "tool completed/failed silence");
        ToolNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
            job_id: "j-1".to_string(),
        }
        .started("g-1", session_log);
        let n = last(&seen, 14, "tool started");
        assert_eq!(n.name, "rotate-logs");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("started"));
        assert_eq!(
            n.title,
            "[Ghost Shell Started] AI-requested ghost shell started for runbook: rotate-logs (job_id: j-1)"
        );

        // Chat consumer: Completed and Failed publish.
        ChatSpawnNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
        }
        .completed("g-1", session_log);
        let n = last(&seen, 15, "chat completed");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("completed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Completed] AI-requested ghost shell finished for runbook: rotate-logs — session log: /tmp/s.jsonl"
        );

        ChatSpawnNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
        }
        .failed("g-1", session_log, &error);
        let n = last(&seen, 16, "chat failed");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("failed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Failed] AI-requested ghost shell error for runbook: rotate-logs — exit 1 — session log: /tmp/s.jsonl"
        );

        // Chat consumer: Skipped and Started publish nothing.
        ChatSpawnNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
        }
        .skipped(3);
        ChatSpawnNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
        }
        .started("g-1", session_log);
        last(&seen, 16, "chat skipped/started silence");

        // The tool path's `start`: nothing publishes.
        SilentNotices.skipped(3);
        SilentNotices.started("g-1", session_log);
        SilentNotices.completed("g-1", session_log);
        SilentNotices.failed("g-1", session_log, &error);
        last(&seen, 16, "silent-notices silence");

        // Nested consumer: Skipped/Started publish nothing;
        // Completed/Failed carry the chat consumer's two titles.
        NestedSpawnNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
            session_id: "g-1".to_string(),
            turn: 1,
        }
        .skipped(3);
        NestedSpawnNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
            session_id: "g-1".to_string(),
            turn: 1,
        }
        .started("g-1", session_log);
        last(&seen, 16, "nested skipped/started silence");
        NestedSpawnNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
            session_id: "g-1".to_string(),
            turn: 1,
        }
        .completed("g-1", session_log);
        let n = last(&seen, 17, "nested completed");
        assert_eq!(n.name, "rotate-logs");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("completed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Completed] AI-requested ghost shell finished for runbook: rotate-logs — session log: /tmp/s.jsonl"
        );
        NestedSpawnNotices {
            bus: &bus,
            runbook_name: "rotate-logs".to_string(),
            session_id: "g-1".to_string(),
            turn: 1,
        }
        .failed("g-1", session_log, &error);
        let n = last(&seen, 18, "nested failed");
        assert_eq!(n.name, "rotate-logs");
        assert_eq!(n.labels.get("kind").map(String::as_str), Some("failed"));
        assert_eq!(
            n.title,
            "[Ghost Shell Failed] AI-requested ghost shell error for runbook: rotate-logs — exit 1 — session log: /tmp/s.jsonl"
        );
    }
}
