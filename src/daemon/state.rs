//! Consolidated runtime state for a DaemonEye daemon instance (`DaemonState`).

use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::bus::Bus;
use crate::config::{Config, ConfigHandle};
use crate::daemon::counters::CountersTracker;
use crate::daemon::run::RunRegistry;
use crate::daemon::session::{PresenceRegistry, SessionStore};
use crate::daemon::stats::DaemonMetrics;
use crate::daemon::webhook::AlertRegistry;
use crate::scheduler::ScheduleStore;
use crate::shell::ShellRegistry;

/// Consolidated runtime state for a DaemonEye daemon instance.
///
/// Constructed once in [`crate::daemon::run_daemon`] (or via
/// [`DaemonState::new_for_test`] in isolated unit/integration tests) and
/// shared across the IPC accept loop, background supervisor tasks, scheduler,
/// and webhook server via `Arc<DaemonState>`.
pub struct DaemonState {
    pub config: Arc<ConfigHandle>,
    pub sessions: SessionStore,
    pub presence: PresenceRegistry,
    pub shells: ShellRegistry,
    pub schedules: Arc<ScheduleStore>,
    pub bus: Arc<Bus>,
    pub alerts: AlertRegistry,
    pub runs: RunRegistry,
    pub metrics: Arc<DaemonMetrics>,
    pub counters: Mutex<CountersTracker>,
    pub spend: Arc<crate::daemon::spend::SpendLedger>,
    pub sandboxes: std::sync::Arc<crate::daemon::executor::ghost_sandbox::SandboxState>,
    pub mcp: Arc<crate::mcp::McpSupervisor>,
    pub started_at: Instant,
    /// The restart notice this daemon's startup took, undelivered until a
    /// chat attach takes it.
    pub restart_notice: Mutex<Option<crate::daemon::restart_notice::PendingNotice>>,
    /// The factory's run registry: live runs, their ledgers and runner.
    pub factory: crate::daemon::factory::FactoryRuns,
}

impl DaemonState {
    /// Construct a `DaemonState` from the daemon's initialized subsystems.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: Arc<ConfigHandle>,
        sessions: SessionStore,
        presence: PresenceRegistry,
        shells: ShellRegistry,
        schedules: Arc<ScheduleStore>,
        bus: Arc<Bus>,
        alerts: AlertRegistry,
        runs: RunRegistry,
        metrics: Arc<DaemonMetrics>,
        spend: Arc<crate::daemon::spend::SpendLedger>,
        sandboxes: std::sync::Arc<crate::daemon::executor::ghost_sandbox::SandboxState>,
        mcp: Arc<crate::mcp::McpSupervisor>,
        started_at: Instant,
    ) -> Arc<Self> {
        let factory = crate::daemon::factory::FactoryRuns::for_daemon(
            Arc::clone(&config),
            Arc::clone(&spend),
            Arc::clone(&sandboxes),
        );
        Arc::new(Self {
            config,
            sessions,
            presence,
            shells,
            schedules,
            bus,
            alerts,
            runs,
            metrics,
            spend,
            sandboxes,
            mcp,
            counters: Mutex::new(CountersTracker::default()),
            started_at,
            restart_notice: Mutex::new(None),
            factory,
        })
    }

    /// Construct a fresh, isolated `Arc<DaemonState>` for tests with no shared
    /// globals across instances.
    pub fn new_for_test(config: Config) -> Arc<Self> {
        Self::new_for_test_with(
            Arc::new(ConfigHandle::new(config)),
            SessionStore::new(),
            Arc::new(ScheduleStore::new_empty()),
            Arc::new(Bus::new()),
        )
    }

    /// Construct a fresh, isolated `Arc<DaemonState>` for tests that supply
    /// their own config handle, sessions, schedule store and bus; every other
    /// field is built fresh.
    pub fn new_for_test_with(
        config: Arc<ConfigHandle>,
        sessions: SessionStore,
        schedules: Arc<ScheduleStore>,
        bus: Arc<Bus>,
    ) -> Arc<Self> {
        Self::new_for_test_parts(config, sessions, schedules, bus, PresenceRegistry::new())
    }

    /// [`new_for_test_with`] with the caller's `PresenceRegistry`: a test
    /// that attaches through `handle_chat_attach` and reads presence through
    /// the `#[cfg(test)]` free functions passes the shared registry here.
    pub fn new_for_test_parts(
        config: Arc<ConfigHandle>,
        sessions: SessionStore,
        schedules: Arc<ScheduleStore>,
        bus: Arc<Bus>,
        presence: PresenceRegistry,
    ) -> Arc<Self> {
        Arc::new(Self {
            config,
            sessions,
            presence,
            shells: ShellRegistry::default(),
            schedules,
            bus,
            alerts: AlertRegistry::new(),
            runs: RunRegistry::default(),
            metrics: Arc::new(DaemonMetrics::new()),
            spend: Arc::new(crate::daemon::spend::SpendLedger::new()),
            sandboxes: std::sync::Arc::new(
                crate::daemon::executor::ghost_sandbox::SandboxState::default(),
            ),
            mcp: crate::mcp::McpSupervisor::new(),
            counters: Mutex::new(CountersTracker::default()),
            started_at: Instant::now(),
            restart_notice: Mutex::new(None),
            factory: crate::daemon::factory::FactoryRuns::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_for_test_creates_isolated_state_instances() {
        let a = DaemonState::new_for_test(Config::default());
        let b = DaemonState::new_for_test(Config::default());

        a.metrics.ghosts.inc_launched();
        assert_eq!(a.metrics.ghosts.launched(), 1);
        assert_eq!(b.metrics.ghosts.launched(), 0);
        assert_eq!(a.presence.count("s1"), 0);
        assert!(a.alerts.snapshot().is_empty());
    }
}
