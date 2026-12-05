//! The MCP supervisor (M44 phase 04a): one task per configured server.
//!
//! `McpSupervisor::reconcile` is the one entry point for both daemon startup
//! and `daemoneye reload`: it starts added servers, stops removed ones, and
//! restarts any whose entry changed. Each task reconnects its server with
//! capped backoff (1 s → 30 s, reset after 60 s stable) until shutdown.
//! Layer L4 (`mcp`): this module names `config` and the foundation only.

use crate::config::McpServerEntry;
use crate::mcp::{McpConnection, McpToolInfo};
use crate::util::UnpoisonExt;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::watch;

/// One server's state, in DaemonEye's own terms. Phase 04b converts these
/// for IPC.
#[derive(Debug, Clone)]
pub enum McpServerState {
    /// `enabled = false`: never started.
    Disabled,
    /// The entry has problems; named, never started.
    Invalid { problems: Vec<String> },
    /// A connect is in flight.
    Connecting,
    /// Live. `pid` is the stdio child's, `None` over HTTP; `since` is when
    /// this connection came up.
    Connected {
        tools: Vec<crate::mcp::McpToolInfo>,
        pid: Option<u32>,
        since: SystemTime,
    },
    /// Down, waiting on the backoff before the next connect.
    Restarting {
        attempt: u32,
        last_error: String,
        retry_at: SystemTime,
    },
}

/// One server's status for a snapshot.
#[derive(Debug, Clone)]
pub struct McpServerStatus {
    pub name: String,
    pub transport: crate::config::McpTransport,
    pub state: McpServerState,
}

/// What a server task shares with the supervisor: its status and, once
/// connected, the live connection. Locked only briefly, never across an
/// `.await`.
struct Shared {
    state: McpServerState,
    connection: Option<Arc<McpConnection>>,
}

/// A task slot: its config entry, stop signal, join handle and shared state.
struct ServerSlot {
    entry: McpServerEntry,
    stop: watch::Sender<bool>,
    handle: tokio::task::JoinHandle<()>,
    shared: Arc<Mutex<Shared>>,
}

impl ServerSlot {
    fn status(&self, name: &str) -> McpServerStatus {
        McpServerStatus {
            name: name.to_string(),
            transport: self.entry.transport.kind(),
            state: self.shared.lock().unwrap_or_log().state.clone(),
        }
    }
}

const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// A connection that stayed up this long resets the backoff.
const STABLE_THRESHOLD: Duration = Duration::from_secs(60);
const WATCH_POLL: Duration = Duration::from_millis(500);

/// Keeps every configured MCP server connected: one task per server.
pub struct McpSupervisor {
    servers: Mutex<HashMap<String, ServerSlot>>,
}

impl McpSupervisor {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            servers: Mutex::new(HashMap::new()),
        })
    }

    /// Start added servers, stop removed ones, and restart changed ones.
    /// Synchronous: it spawns and signals, never awaiting a connect, so it
    /// is safe from sync contexts and cheap on reload.
    pub fn reconcile(&self, servers: &BTreeMap<String, McpServerEntry>) {
        let mut slots = self.servers.lock().unwrap_or_log();
        let mut to_start: Vec<(String, McpServerEntry)> = Vec::new();
        let names: Vec<String> = slots.keys().cloned().collect();
        for name in names {
            if !servers.contains_key(&name)
                && let Some(slot) = slots.remove(&name)
            {
                let _ = slot.stop.send(true);
                log::info!("mcp server {name}: removed from config — stopping");
            }
        }
        for (name, entry) in servers {
            match slots.get(name) {
                Some(slot) if slot.entry == *entry => {}
                Some(_) => {
                    if let Some(slot) = slots.remove(name) {
                        let _ = slot.stop.send(true);
                    }
                    to_start.push((name.clone(), entry.clone()));
                }
                None => to_start.push((name.clone(), entry.clone())),
            }
        }
        for (name, entry) in to_start {
            let problems = entry.problems(&name);
            let shared = |state| {
                Arc::new(Mutex::new(Shared {
                    state,
                    connection: None,
                }))
            };
            if !problems.is_empty() {
                log::warn!("mcp server {name}: not started — {}", problems.join("; "));
                let (stop, _) = watch::channel(true);
                slots.insert(
                    name,
                    ServerSlot {
                        entry,
                        stop,
                        handle: tokio::task::spawn(async {}),
                        shared: shared(McpServerState::Invalid { problems }),
                    },
                );
                continue;
            }
            if !entry.enabled {
                log::info!("mcp server {name}: disabled — not started");
                let (stop, _) = watch::channel(true);
                slots.insert(
                    name,
                    ServerSlot {
                        entry,
                        stop,
                        handle: tokio::task::spawn(async {}),
                        shared: shared(McpServerState::Disabled),
                    },
                );
                continue;
            }
            let (stop, stop_rx) = watch::channel(false);
            let task_shared = shared(McpServerState::Connecting);
            let handle = tokio::spawn(server_task(
                name.clone(),
                entry.clone(),
                stop_rx,
                Arc::clone(&task_shared),
            ));
            slots.insert(
                name,
                ServerSlot {
                    entry,
                    stop,
                    handle,
                    shared: task_shared,
                },
            );
        }
    }

    /// The live connection for `name`, when it is `Connected`.
    pub fn connection(&self, name: &str) -> Option<Arc<McpConnection>> {
        let slots = self.servers.lock().unwrap_or_log();
        let slot = slots.get(name)?;
        slot.shared.lock().unwrap_or_log().connection.clone()
    }

    /// Every server's status, sorted by name.
    pub fn snapshot(&self) -> Vec<McpServerStatus> {
        let slots = self.servers.lock().unwrap_or_log();
        let mut statuses: Vec<McpServerStatus> =
            slots.iter().map(|(name, slot)| slot.status(name)).collect();
        statuses.sort_by(|a, b| a.name.cmp(&b.name));
        statuses
    }

    /// The catalog of every `Connected` server's tools, in name order; other
    /// states contribute nothing. Lock order matches `snapshot`: the slots
    /// map, then each slot's shared state, neither held across `build`.
    pub fn catalog(&self) -> crate::mcp::McpCatalog {
        let slots = self.servers.lock().unwrap_or_log();
        let mut servers: Vec<(String, McpServerEntry, Vec<crate::mcp::McpToolInfo>)> = slots
            .iter()
            .filter_map(|(name, slot)| {
                let state = slot.shared.lock().unwrap_or_log().state.clone();
                match state {
                    McpServerState::Connected { tools, .. } => {
                        Some((name.clone(), slot.entry.clone(), tools))
                    }
                    _ => None,
                }
            })
            .collect();
        drop(slots);
        servers.sort_by(|a, b| a.0.cmp(&b.0));
        let refs: Vec<(&str, &McpServerEntry, &[McpToolInfo])> = servers
            .iter()
            .map(|(n, e, t)| (n.as_str(), e, t.as_slice()))
            .collect();
        crate::mcp::McpCatalog::build(&refs)
    }

    /// Signal every task to stop and await them, bounded by 15 s; a task
    /// still running after that is aborted (dropping its connection, whose
    /// drop guard kills the stdio child).
    pub async fn shutdown(&self) {
        let handles: Vec<(String, tokio::task::JoinHandle<()>)> = {
            let mut slots = self.servers.lock().unwrap_or_log();
            slots
                .drain()
                .map(|(name, slot)| {
                    let _ = slot.stop.send(true);
                    (name, slot.handle)
                })
                .collect()
        };

        let deadline = tokio::time::sleep(Duration::from_secs(15));
        tokio::pin!(deadline);
        for (name, mut handle) in handles {
            tokio::select! {
                _ = &mut handle => {}
                _ = &mut deadline => {
                    handle.abort();
                    log::warn!("mcp server {name}: still running at shutdown — aborted");
                }
            }
        }
    }
}

/// The wait before reconnect attempt `attempt` (0-based): 1, 2, 4, 8, 16,
/// then 30 s for every later attempt.
pub(crate) fn backoff_delay(attempt: u32) -> Duration {
    if attempt >= 5 {
        MAX_BACKOFF
    } else {
        MAX_BACKOFF.min(Duration::from_secs(1u64 << attempt))
    }
}

/// One server's task: connect, watch for death, restart with backoff, until
/// stopped. A connect error and a connection that closed take the same
/// path: `Restarting`, then the backoff sleep.
async fn server_task(
    name: String,
    entry: McpServerEntry,
    mut stop: watch::Receiver<bool>,
    shared: Arc<Mutex<Shared>>,
) {
    let mut attempt: u32 = 0;
    loop {
        set_state(&shared, McpServerState::Connecting);
        let connect = McpConnection::connect(&name, &entry);
        tokio::pin!(connect);
        let outcome = tokio::select! {
            result = &mut connect => Some(result),
            _ = stop.changed() => None,
        };
        let Some(outcome) = outcome else {
            log::info!("mcp server {name}: stopping during connect");
            return;
        };
        let last_error = match outcome {
            Ok(conn) => {
                let conn = Arc::new(conn);
                let up_since = Instant::now();
                {
                    let mut guard = shared.lock().unwrap_or_log();
                    guard.state = McpServerState::Connected {
                        tools: conn.tools().to_vec(),
                        pid: conn.pid(),
                        since: SystemTime::now(),
                    };
                    guard.connection = Some(Arc::clone(&conn));
                }
                log::info!(
                    "mcp server {name}: connected{} with {} tool(s)",
                    conn.pid()
                        .map(|p| format!(" (pid {p})"))
                        .unwrap_or_default(),
                    conn.tools().len()
                );
                // Wait until the transport is dead or we are told to stop.
                loop {
                    if *stop.borrow() {
                        conn.close().await;
                        shared.lock().unwrap_or_log().connection = None;
                        log::info!("mcp server {name}: stopped");
                        return;
                    }
                    if conn.is_closed() {
                        break;
                    }
                    tokio::time::sleep(WATCH_POLL).await;
                }
                shared.lock().unwrap_or_log().connection = None;
                if up_since.elapsed() >= STABLE_THRESHOLD {
                    attempt = 0;
                }
                "the connection closed (the server exited or the transport ended)".to_string()
            }
            Err(e) => format!("{e:#}"),
        };
        let delay = backoff_delay(attempt);
        set_state(
            &shared,
            McpServerState::Restarting {
                attempt: attempt + 1,
                last_error: last_error.clone(),
                retry_at: SystemTime::now() + delay,
            },
        );
        log::warn!(
            "mcp server {name}: {last_error} — retry {} in {delay:?}",
            attempt + 1
        );
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = stop.changed() => {
                log::info!("mcp server {name}: stopped during backoff");
                return;
            }
        }
        attempt = attempt.saturating_add(1);
    }
}

fn set_state(shared: &Arc<Mutex<Shared>>, state: McpServerState) {
    shared.lock().unwrap_or_log().state = state;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_schedule_is_1_2_4_8_16_then_30() {
        let secs: Vec<u64> = (0..8).map(|a| backoff_delay(a).as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(backoff_delay(u32::MAX), MAX_BACKOFF);
    }
}
