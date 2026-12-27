//! The notice bus's three consumers (M38 phase 02): the chat-history
//! sink (inline), the chat-notice sink (queued) and the command sink
//! (queued, configured `command` routes only). [`register_default_sinks`]
//! subscribes them on the bus `run_daemon` builds, alongside the
//! `AlertRegistry` it hands the alert-registry sink, with
//! [`default_routes`] reproducing what 2.9.0 delivers. Nothing publishes
//! until phases 03–05 wire the producers.

use crate::ai::Message;
use crate::bus::{Bus, Filter, Notice, Severity, Source};
use crate::daemon::session::{SessionStore, append_session_message, with_sessions};

/// How long the command-sink test polls the file the route's command
/// writes before giving up.
#[cfg(test)]
const ON_ALERT_POLL: std::time::Duration = std::time::Duration::from_secs(5);

/// Per-sink route lists. A notice reaches a sink when **any** of the sink's
/// filters matches. The command sink has no built-in routes: it runs only
/// configured `command` routes.
#[derive(Debug, Clone, Default)]
pub struct SinkRoutes {
    pub history: Vec<Filter>,
    pub chat_notice: Vec<Filter>,
    pub alert_registry: Vec<Filter>,
    pub analyze: Vec<Filter>,
}

/// Whether `n` is routed to a sink whose routes are `routes`: any matching
/// filter routes it; an empty list matches nothing.
pub fn routes_match(routes: &[Filter], n: &Notice) -> bool {
    routes.iter().any(|f| f.matches(n))
}

/// The analyze gate the alert producer and the ghost-trigger consumer
/// share: true when the notice is a webhook alert (`kind` = `alert`) and
/// [`sink_routed`] matches `default_routes(Severity::Warning).analyze`
/// (webhook, firing or resolved, at or above `warning`) against the
/// config the caller read per notice. The `kind` rule lives here because
/// a configured route with no `statuses` — `sink = "analyze"` filtered
/// only by `names` — matches an analysis notice too, and an analysis
/// triggering another analysis would loop for ever.
pub fn analyze_routed(cfg: &crate::config::NotificationsConfig, n: &Notice) -> bool {
    n.labels.get("kind").map(String::as_str) == Some("alert")
        && sink_routed(
            cfg,
            &default_routes(Severity::Warning).analyze,
            crate::config::RouteSink::Analyze,
            n,
        )
}

/// Whether `sink` receives `n`: the built-in defaults when
/// `[notifications] default_routes` is on, plus every configured
/// `[[notifications.route]]` for that sink whose filter matches. A
/// configured route **adds to** the defaults.
pub fn sink_routed(
    cfg: &crate::config::NotificationsConfig,
    defaults: &[Filter],
    sink: crate::config::RouteSink,
    n: &Notice,
) -> bool {
    let mut routed = cfg.default_routes && routes_match(defaults, n);
    if !routed {
        routed = cfg
            .route
            .iter()
            .any(|r| r.sink == sink && r.filter().matches(n));
    }
    routed
}

/// The commands the command sink runs for `n`, in order: each matching
/// configured `command` route's command, in config order. Each distinct
/// command appears once, first occurrence wins; a blank command never runs.
pub fn command_targets(cfg: &crate::config::NotificationsConfig, n: &Notice) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for route in &cfg.route {
        if route.sink == crate::config::RouteSink::Command
            && route.filter().matches(n)
            && let Some(cmd) = &route.command
        {
            let cmd = cmd.trim();
            if !cmd.is_empty() && !out.iter().any(|c| c == cmd) {
                out.push(cmd.to_string());
            }
        }
    }
    out
}

/// The routes that reproduce what 2.9.0 delivers, given the webhook
/// severity threshold:
/// - history: webhook ≥ threshold; ghost (any); background (any).
/// - chat_notice: webhook ≥ threshold; ghost; scheduler; watchdog.
/// - alert_registry: webhook firing/resolved at **any** severity — a
///   below-threshold alert is still recorded, as in 2.9.0.
pub fn default_routes(threshold: Severity) -> SinkRoutes {
    let webhook_at_or_above = Filter {
        min_severity: Some(threshold),
        sources: vec![Source::Webhook],
        ..Filter::default()
    };
    let ghost_any = Filter {
        sources: vec![Source::Ghost],
        ..Filter::default()
    };
    let background_any = Filter {
        sources: vec![Source::Background],
        ..Filter::default()
    };
    let scheduler_any = Filter {
        sources: vec![Source::Scheduler],
        ..Filter::default()
    };
    let watchdog_any = Filter {
        sources: vec![Source::Watchdog],
        ..Filter::default()
    };
    let factory_park = Filter {
        sources: vec![Source::Factory],
        names: vec!["factory_park".to_string()],
        ..Filter::default()
    };
    SinkRoutes {
        history: vec![
            webhook_at_or_above.clone(),
            ghost_any.clone(),
            background_any,
            factory_park.clone(),
        ],
        chat_notice: vec![
            webhook_at_or_above,
            ghost_any,
            scheduler_any,
            watchdog_any,
            factory_park,
        ],
        alert_registry: vec![Filter {
            sources: vec![Source::Webhook],
            statuses: vec![
                crate::bus::NoticeStatus::Firing,
                crate::bus::NoticeStatus::Resolved,
            ],
            ..Filter::default()
        }],
        analyze: vec![Filter {
            min_severity: Some(threshold),
            sources: vec![Source::Webhook],
            statuses: vec![
                crate::bus::NoticeStatus::Firing,
                crate::bus::NoticeStatus::Resolved,
            ],
            ..Filter::default()
        }],
    }
}

/// The `Message` a history sink appends for `notice`. A webhook notice's
/// text is attacker-controlled, so it enters the history inside an
/// untrusted-data block; every other source passes through unchanged.
fn history_message(notice: &Notice) -> Message {
    let content = if notice.source == Source::Webhook {
        crate::daemon::webhook::untrusted_alert_block(&notice.history_text())
    } else {
        notice.history_text()
    };
    Message {
        role: "user".to_string(),
        content,
        tool_calls: None,
        tool_results: None,
        turn: None,
    }
}

/// The history sink's inline delivery.
///
/// `session: None` → the same set `inject_into_sessions` reaches.
/// `session: Some(id)` → that session only: the file append, then the
/// in-memory `push_event` when the entry is resident — the same sequence
/// the background-completion delivery uses.
///
/// **A producer must not publish while holding the `SessionStore` lock.**
/// This sink takes that lock, so `Bus::publish` panics when it is called
/// with the lock held, instead of deadlocking.
fn deliver_history(
    sessions: &SessionStore,
    presence: &crate::daemon::session::PresenceRegistry,
    notice: &Notice,
) {
    let msg = history_message(notice);
    match &notice.session {
        None => crate::daemon::webhook::inject_into_sessions(sessions, presence, &msg),
        Some(id) => {
            append_session_message(id, &msg);
            with_sessions(sessions, |store| {
                if let Some(entry) = store.get_mut(id) {
                    entry.push_event(msg);
                }
            });
        }
    }
}

/// The chat-notice sink's queued delivery: the presence push `notify_chats` does.
async fn deliver_chat_notice(presence: crate::daemon::session::PresenceRegistry, line: String) {
    let _ = crate::process::off_runtime("notify-chats", move || {
        crate::daemon::webhook::notify_chats(&presence, &line)
    })
    .await;
}

/// A route command's environment, in pair form so the test asserts
/// the names and values without spawning anything.
pub fn command_env(notice: &Notice) -> Vec<(&'static str, String)> {
    vec![
        ("DAEMONEYE_JOB", notice.name.clone()),
        ("DAEMONEYE_MSG", notice.history_text()),
        ("DAEMONEYE_SEVERITY", notice.severity.as_str().to_string()),
        ("DAEMONEYE_SOURCE", notice.source.as_str().to_string()),
    ]
}

/// One command sink delivery: spawn `sh -c <cmd>` with the notice's
/// environment, minus the provider API-key variables, so a key the daemon
/// inherited never reaches a process the model could read. The command
/// comes from `command_targets` (a configured `command` route).
async fn deliver_command(cmd: String, notice: Notice) {
    let mut command = tokio::process::Command::new("sh");
    command.arg("-c").arg(cmd);
    for name in crate::config::PROVIDER_KEY_VARS {
        command.env_remove(name);
    }
    for (key, value) in command_env(&notice) {
        command.env(key, value);
    }
    let _ = command.spawn();
}

/// The registry update both paths share: a firing notice records the alert
/// at the notice's `ts`, a resolved notice removes it, an event notice does
/// neither. The severity recorded is the raw label (`labels["severity"]`),
/// falling back to the parsed severity's name, so an unrankable raw string
/// is preserved for the snapshot's ranking.
pub(crate) fn apply_notice_to_registry_in(
    map: &std::sync::Mutex<std::collections::HashMap<String, crate::daemon::webhook::ActiveAlert>>,
) -> impl Fn(&Notice) -> bool + '_ {
    move |notice: &Notice| {
        let severity = notice
            .labels
            .get("severity")
            .cloned()
            .unwrap_or_else(|| notice.severity.as_str().to_string());
        match notice.status {
            crate::bus::NoticeStatus::Firing => crate::daemon::webhook::active_alerts_firing_in(
                map,
                &notice.fingerprint,
                &notice.name,
                &severity,
                notice.ts.timestamp() as u64,
            ),
            crate::bus::NoticeStatus::Resolved => {
                crate::daemon::webhook::active_alerts_resolved_in(map, &notice.fingerprint)
            }
            crate::bus::NoticeStatus::Event => false,
        }
    }
}

/// The `alert_registry` sink body: a firing notice records the alert, a
/// resolved notice removes it. When either changes the registry, broadcast
/// the new snapshot to every attached chat over the presence connection —
/// the same frame `process_alert` used to send.
fn record_alert_registry(
    notice: &Notice,
    alerts: &crate::daemon::webhook::AlertRegistry,
    presence: &crate::daemon::session::PresenceRegistry,
) {
    let changed = apply_notice_to_registry_in(alerts.inner())(notice);
    if changed {
        let frame = crate::ipc::Response::AlertState {
            alerts: alerts.snapshot(),
        };
        presence.broadcast_frame(&frame);
    }
}

/// Rebuild the active-alert registry from the notice journal at daemon
/// startup: replay every notice in `[now - ACTIVE_ALERT_TTL_SECS, now)` the
/// registry's route matches, in journal order, into `alerts`.
///
/// The replay never broadcasts: no chat is attached yet at startup, and the
/// attach flow reads the registry it just rebuilt.
pub(crate) fn replay_alert_registry(alerts: &crate::daemon::webhook::AlertRegistry) -> usize {
    let routes = default_routes(crate::bus::Severity::Warning).alert_registry;
    let now = chrono::Utc::now();
    let from =
        now - chrono::Duration::seconds(crate::daemon::webhook::ACTIVE_ALERT_TTL_SECS as i64);

    let apply = apply_notice_to_registry_in(alerts.inner());
    crate::bus::for_each_notice_between(Some(from), Some(now), &mut |notice| {
        if routes_match(&routes, notice) {
            apply(notice);
        }
    });
    // What survived the replay — a fire later resolved restores nothing.
    let restored = alerts.len();
    if restored > 0 {
        log::info!("Alert registry replay: {restored} alert(s) restored");
    }
    restored
}

/// An isolated bus with the default sinks registered on it, for tests.
///
/// `register_default_sinks` spawns tasks, so this must run inside a Tokio
/// runtime (inside `rt.block_on(async { .. })` or after `rt.enter()`).
/// Every `test_bus` registers the sinks on its own `SessionStore` and its
/// own `AlertRegistry`, so one test's notices and alerts never reach
/// another test's sessions or registry.
pub fn test_bus(sessions: SessionStore, threshold: Severity) -> std::sync::Arc<Bus> {
    test_bus_parts(
        sessions,
        crate::daemon::webhook::AlertRegistry::new(),
        crate::daemon::session::PresenceRegistry::new(),
        threshold,
    )
}

/// [`test_bus`] with the caller's `AlertRegistry`: the alert-registry sink
/// records into it instead of a shared registry. Tests that read alerts pass
/// their own registry and snapshot it; tests that don't use [`test_bus`].
pub fn test_bus_with_alerts(
    sessions: SessionStore,
    alerts: crate::daemon::webhook::AlertRegistry,
    threshold: Severity,
) -> std::sync::Arc<Bus> {
    test_bus_parts(
        sessions,
        alerts,
        crate::daemon::session::PresenceRegistry::new(),
        threshold,
    )
}

/// [`test_bus_with_alerts`] with the caller's `PresenceRegistry` too: the
/// chat-notice sink pushes into it, so a test that attaches on the global
/// registry and reads back through the free functions shares it.
pub fn test_bus_parts(
    sessions: SessionStore,
    alerts: crate::daemon::webhook::AlertRegistry,
    presence: crate::daemon::session::PresenceRegistry,
    threshold: Severity,
) -> std::sync::Arc<Bus> {
    let bus = std::sync::Arc::new(Bus::with_journal(|_| {}));
    register_default_sinks(&bus, sessions, alerts, presence, default_routes(threshold));
    bus
}

/// Subscribe the four sinks on `bus` and spawn the two queued tasks.
///
/// The inline sinks (`history`, `alert_registry`) run inside `publish`;
/// each queued sink gets capacity 256 and its subscriber name
/// (`chat_notice`, `command`). Called once by `run_daemon`, on the
/// `Arc<Bus>` it builds, with the `AlertRegistry` the replay filled and
/// `DaemonState.alerts` shares — the sink records into that registry, not
/// a global.
pub fn register_default_sinks(
    bus: &Bus,
    sessions: SessionStore,
    alerts: crate::daemon::webhook::AlertRegistry,
    presence: crate::daemon::session::PresenceRegistry,
    routes: SinkRoutes,
) {
    let sessions_history = sessions.clone();
    let history_presence = presence.clone();
    let alert_presence = presence.clone();
    let wake_sessions = sessions.clone();
    let wake_presence = presence.clone();
    let history_routes = routes.history.clone();
    bus.subscribe_inline("history", Filter::default(), move |n| {
        let cfg = crate::config::current().notifications.clone();
        if sink_routed(&cfg, &history_routes, crate::config::RouteSink::History, n) {
            deliver_history(&sessions_history, &history_presence, n);
        }
    });

    let background_routes = routes.history.clone();
    bus.subscribe_inline("wake", Filter::default(), move |n| {
        if n.source != Source::Background {
            return;
        }
        let cfg = crate::config::current().notifications.clone();
        if !sink_routed(
            &cfg,
            &background_routes,
            crate::config::RouteSink::History,
            n,
        ) {
            return;
        }
        crate::daemon::auto_turn::deliver_wake(
            &wake_sessions,
            &wake_presence,
            n,
            crate::config::current().chat.max_auto_turns,
        );
    });

    let registry_routes = routes.alert_registry.clone();
    bus.subscribe_inline("alert_registry", Filter::default(), move |n| {
        if routes_match(&registry_routes, n) {
            record_alert_registry(n, &alerts, &alert_presence);
        }
    });

    let chat_presence = presence.clone();
    let chat_rx = bus.subscribe("chat_notice", Filter::default(), 256);
    let chat_routes = routes.chat_notice.clone();
    tokio::spawn(async move {
        let mut rx = chat_rx;
        while let Some(notice) = rx.recv().await {
            let cfg = crate::config::current().notifications.clone();
            if sink_routed(
                &cfg,
                &chat_routes,
                crate::config::RouteSink::ChatNotice,
                &notice,
            ) {
                let line = notice.line().to_string();
                deliver_chat_notice(chat_presence.clone(), line).await;
            }
        }
    });
    let cmd_rx = bus.subscribe("command", Filter::default(), 256);
    tokio::spawn(async move {
        let mut rx = cmd_rx;
        while let Some(notice) = rx.recv().await {
            let cfg = crate::config::current().notifications.clone();
            for cmd in command_targets(&cfg, &notice) {
                deliver_command(cmd, notice.as_ref().clone()).await;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::{NoticeStatus, Source};
    use crate::daemon::session::SessionEntry;

    fn webhook(severity: Severity, name: &str) -> Notice {
        Notice::new(severity, Source::Webhook, name, "title")
            .status(NoticeStatus::Firing)
            .label("kind", "alert")
    }

    fn fresh_registry_map()
    -> std::sync::Mutex<std::collections::HashMap<String, crate::webhook::ActiveAlert>> {
        std::sync::Mutex::new(std::collections::HashMap::new())
    }

    #[test]
    fn replay_rebuilds_what_is_still_firing() {
        let map = fresh_registry_map();
        let a = webhook(Severity::Warning, "AlertA").fingerprint("fp-replay-a");
        let b = webhook(Severity::Warning, "AlertB").fingerprint("fp-replay-b");
        let resolved_a = Notice {
            status: NoticeStatus::Resolved,
            ..a.clone()
        };

        let apply = apply_notice_to_registry_in(&map);
        apply(&a);
        apply(&b);
        apply(&resolved_a);

        let snapshot = crate::webhook::active_alerts_snapshot_in(&map, crate::webhook::now_secs());
        let fingerprints: Vec<&str> = snapshot
            .iter()
            .map(|alert| alert.fingerprint.as_str())
            .collect();
        assert_eq!(fingerprints, vec!["fp-replay-b"], "only B is still firing");
    }

    #[test]
    fn replay_keeps_first_seen_across_refires() {
        let map = fresh_registry_map();
        let b1 = webhook(Severity::Warning, "AlertB")
            .fingerprint("fp-replay-refire")
            .ts_refire(1_000);
        let b2 = webhook(Severity::Warning, "AlertB")
            .fingerprint("fp-replay-refire")
            .ts_refire(2_000);

        let apply = apply_notice_to_registry_in(&map);
        apply(&b1);
        apply(&b2);

        let snapshot = crate::webhook::active_alerts_snapshot_in(&map, 2_000);
        let entry = snapshot
            .iter()
            .find(|a| a.fingerprint == "fp-replay-refire")
            .expect("the refired alert is in the snapshot");
        assert_eq!(entry.first_seen_unix, 1_000, "first_seen is the first fire");
        assert_eq!(entry.last_seen_unix, 2_000, "last_seen is the latest fire");
    }

    /// Journal `notices` as `Bus::new` journals them, then run the real
    /// replay into a fresh map; return what it restored and the snapshot's
    /// fingerprints.
    fn journal_and_replay(notices: &[&Notice]) -> (usize, Vec<String>) {
        for notice in notices {
            crate::daemon::utils::log_event(
                "notice",
                serde_json::to_value(notice).expect("serialize notice"),
            );
        }
        let alerts = crate::webhook::AlertRegistry::new();
        let restored = replay_alert_registry(&alerts);
        let fingerprints = alerts
            .snapshot_at(crate::webhook::now_secs())
            .into_iter()
            .map(|alert| alert.fingerprint)
            .collect();
        (restored, fingerprints)
    }

    #[test]
    fn replay_ignores_what_the_registry_route_does_not_match() {
        let _guard = crate::test_home();
        let hour_ago = (crate::webhook::now_secs() - 3600) as i64;

        // A webhook `Event` notice (an analysis) and a scheduler notice marked
        // `Firing`: the registry route matches only firing/resolved webhook
        // notices, so the replay must record neither.
        let analysis = Notice::new(Severity::Info, Source::Webhook, "AnalysisDone", "analysis")
            .fingerprint("fp-replay-analysis")
            .ts_refire(hour_ago);
        let scheduler_firing = Notice::new(Severity::Warning, Source::Scheduler, "JobDone", "job")
            .fingerprint("fp-replay-scheduler")
            .status(NoticeStatus::Firing)
            .ts_refire(hour_ago);
        // The positive control: a firing webhook notice the route does match.
        let control = webhook(Severity::Warning, "Control")
            .fingerprint("fp-replay-control")
            .ts_refire(hour_ago);

        let (restored, fingerprints) =
            journal_and_replay(&[&analysis, &scheduler_firing, &control]);
        assert_eq!(
            fingerprints,
            vec!["fp-replay-control".to_string()],
            "only the firing webhook notice is replayed"
        );
        assert_eq!(restored, 1, "the replay reports what it restored");
    }

    #[test]
    fn replay_reads_only_the_ttl_window() {
        let _guard = crate::test_home();
        let now = crate::webhook::now_secs();
        let inside = webhook(Severity::Warning, "InsideTTL")
            .fingerprint("fp-replay-inside")
            .ts_refire((now - 3600) as i64);
        let outside = webhook(Severity::Warning, "OutsideTTL")
            .fingerprint("fp-replay-outside")
            .ts_refire((now - crate::webhook::ACTIVE_ALERT_TTL_SECS - 60) as i64);

        let (restored, fingerprints) = journal_and_replay(&[&inside, &outside]);
        assert_eq!(
            fingerprints,
            vec!["fp-replay-inside".to_string()],
            "the notice older than the TTL never enters the registry"
        );
        assert_eq!(restored, 1, "only the notice inside the window is restored");
    }

    #[test]
    fn replay_counts_survivors_not_changes() {
        let _guard = crate::test_home();
        let hour_ago = (crate::webhook::now_secs() - 3600) as i64;
        let fired = webhook(Severity::Warning, "Gone")
            .fingerprint("fp-replay-gone")
            .ts_refire(hour_ago);
        let resolved = Notice {
            status: NoticeStatus::Resolved,
            ..fired.clone()
        };
        let (restored, fingerprints) = journal_and_replay(&[&fired, &resolved]);
        assert!(fingerprints.is_empty(), "a resolved alert is not restored");
        assert_eq!(restored, 0, "a fire then resolve restores nothing");
    }

    fn resident_entry() -> SessionEntry {
        SessionEntry::new_interactive()
    }

    fn insert_resident(sessions: &SessionStore, id: &str) {
        with_sessions(sessions, |store| {
            store.insert(id.to_string(), resident_entry());
        });
    }

    fn message_count(sessions: &SessionStore, id: &str) -> usize {
        with_sessions(sessions, |store| {
            store.get(id).map(|e| e.history.messages.len()).unwrap_or(0)
        })
    }

    #[test]
    fn routes_match_is_any_of_and_empty_matches_nothing() {
        let ghost = Filter {
            sources: vec![Source::Ghost],
            ..Filter::default()
        };
        let scheduler = Filter {
            sources: vec![Source::Scheduler],
            ..Filter::default()
        };
        let n = Notice::new(Severity::Info, Source::Ghost, "j", "t");
        assert!(
            routes_match(std::slice::from_ref(&ghost), &n),
            "ghost matches ghost"
        );
        assert!(
            routes_match(&[ghost.clone(), scheduler], &n),
            "any match routes the notice"
        );
        assert!(
            !routes_match(&[], &n),
            "an empty route list matches nothing"
        );
        let other = Notice::new(Severity::Info, Source::Webhook, "j", "t");
        assert!(!routes_match(&[ghost], &other), "no filter matches");
    }

    #[test]
    fn default_routes_reproduce_2_9_0() {
        let routes = default_routes(Severity::Warning);

        let web_info = webhook(Severity::Info, "HighCPU");
        assert!(
            !routes_match(&routes.history, &web_info)
                && !routes_match(&routes.chat_notice, &web_info),
            "webhook info is below the warning threshold: no sink"
        );

        let web_warning = webhook(Severity::Warning, "HighCPU");
        assert!(
            routes_match(&routes.history, &web_warning)
                && routes_match(&routes.chat_notice, &web_warning),
            "webhook warning reaches history and chat_notice"
        );

        let ghost = Notice::new(Severity::Debug, Source::Ghost, "ghost-exit", "t");
        assert!(
            routes_match(&routes.history, &ghost) && routes_match(&routes.chat_notice, &ghost),
            "ghost (any severity) reaches history and chat_notice"
        );

        let background = Notice::new(Severity::Info, Source::Background, "bg-done", "t");
        assert!(
            routes_match(&routes.history, &background)
                && !routes_match(&routes.chat_notice, &background),
            "background reaches history only"
        );

        for source in [Source::Scheduler, Source::Watchdog] {
            let n = Notice::new(Severity::Info, source, "job", "t");
            assert!(
                !routes_match(&routes.history, &n) && routes_match(&routes.chat_notice, &n),
                "{source:?} reaches chat_notice, not history"
            );
        }

        let resolved = webhook(Severity::Warning, "HighCPU").status(NoticeStatus::Resolved);
        assert!(
            routes_match(&routes.analyze, &web_warning),
            "a webhook warning firing alert matches the analyze route"
        );
        assert!(
            routes_match(&routes.analyze, &resolved),
            "a webhook warning resolved alert matches the analyze route"
        );
        assert!(
            !routes_match(&routes.analyze, &web_info),
            "a webhook info alert is below the analyze threshold"
        );
    }

    /// A webhook analysis notice (status `Event`, `kind` = `analysis`) must
    /// not match the analyze route: an analysis triggering another analysis
    /// would loop for ever.
    #[test]
    fn analyze_route_skips_analysis_notices() {
        let analysis = Notice::new(
            Severity::Warning,
            Source::Webhook,
            "HighCPU",
            "[Webhook Analysis] HighCPU: spike traced",
        )
        .label("kind", "analysis");
        assert_eq!(analysis.status, NoticeStatus::Event);
        assert!(
            !default_routes(Severity::Warning)
                .analyze
                .iter()
                .any(|f| f.matches(&analysis)),
            "an analysis notice does not match the analyze route"
        );
        assert!(
            !crate::daemon::notice_sinks::analyze_routed(
                &crate::config::NotificationsConfig::default(),
                &analysis
            ),
            "analyze_routed rejects the analysis notice"
        );
    }

    /// The analyze gate honours the config: the default routes keep the
    /// warning threshold; `default_routes = false` drops them; a configured
    /// `analyze` route adds to (or replaces) them.
    #[test]
    fn analyze_routed_honours_configured_routes() {
        let warning = webhook(Severity::Warning, "HighCPU");
        let info_other = webhook(Severity::Info, "DiskFull");

        let default_cfg = crate::config::NotificationsConfig::default();
        assert!(
            crate::daemon::notice_sinks::analyze_routed(&default_cfg, &warning),
            "default config routes a webhook warning alert"
        );
        assert!(
            !crate::daemon::notice_sinks::analyze_routed(&default_cfg, &info_other),
            "default config does not route a webhook info alert"
        );

        let cfg: crate::config::Config = toml::from_str(
            r#"
            [notifications]
            default_routes = false
        "#,
        )
        .expect("valid notifications config");
        assert!(
            !crate::daemon::notice_sinks::analyze_routed(&cfg.notifications, &warning),
            "with default_routes off and no routes, nothing is analyzed"
        );

        let cfg: crate::config::Config = toml::from_str(
            r#"
            [notifications]
            default_routes = false

            [[notifications.route]]
            sink = "analyze"
            names = ["LowCPU"]
        "#,
        )
        .expect("valid analyze route config");
        let info_low = webhook(Severity::Info, "LowCPU");
        assert!(
            crate::daemon::notice_sinks::analyze_routed(&cfg.notifications, &info_low),
            "the configured analyze route routes the info LowCPU alert"
        );
        assert!(
            !crate::daemon::notice_sinks::analyze_routed(&cfg.notifications, &info_other),
            "the configured analyze route does not route another name"
        );
    }

    /// A configured `analyze` route with no `statuses` matches an analysis
    /// notice too — the gate's `kind` rule is what keeps an analysis from
    /// triggering another.
    #[test]
    fn analyze_routed_never_routes_an_analysis() {
        let cfg: crate::config::Config = toml::from_str(
            r#"
            [[notifications.route]]
            sink = "analyze"
            names = ["HighCPU"]
        "#,
        )
        .expect("valid analyze route config");
        let analysis = Notice::new(
            Severity::Warning,
            Source::Webhook,
            "HighCPU",
            "[Webhook Analysis] HighCPU: spike traced",
        )
        .label("kind", "analysis");
        assert_eq!(analysis.status, NoticeStatus::Event);
        assert!(
            cfg.notifications.route[0].filter().matches(&analysis),
            "precondition: the configured route's filter alone matches the analysis notice"
        );
        assert!(
            !crate::daemon::notice_sinks::analyze_routed(&cfg.notifications, &analysis),
            "the gate never routes an analysis notice"
        );
    }

    /// A configured route reaches a notice the defaults ignore, while the
    /// defaults still deliver what they always did.
    #[test]
    fn configured_route_adds_to_the_defaults() {
        let cfg: crate::config::Config = toml::from_str(
            r#"
            [[notifications.route]]
            sink = "history"
            sources = ["shell"]
        "#,
        )
        .expect("valid route config");
        let defaults = default_routes(Severity::Warning);

        let shell = Notice::new(Severity::Info, Source::Shell, "sh-1", "t");
        assert!(
            !routes_match(&defaults.history, &shell),
            "precondition: the defaults do not route a shell notice"
        );
        assert!(
            sink_routed(
                &cfg.notifications,
                &defaults.history,
                crate::config::RouteSink::History,
                &shell
            ),
            "the configured shell route delivers it"
        );

        let ghost = Notice::new(Severity::Debug, Source::Ghost, "ghost-exit", "t");
        assert!(
            routes_match(&defaults.history, &ghost),
            "precondition: the defaults route a ghost notice"
        );
        assert!(
            sink_routed(
                &cfg.notifications,
                &defaults.history,
                crate::config::RouteSink::History,
                &ghost
            ),
            "the ghost notice still reaches history through the defaults"
        );
    }

    /// `default_routes = false` drops only the defaults; configured routes
    /// still deliver.
    #[test]
    fn default_routes_false_drops_only_the_defaults() {
        let cfg: crate::config::Config = toml::from_str(
            r#"
            [notifications]
            default_routes = false

            [[notifications.route]]
            sink = "history"
            sources = ["shell"]
        "#,
        )
        .expect("valid route config");
        let defaults = default_routes(Severity::Warning);

        let shell = Notice::new(Severity::Info, Source::Shell, "sh-1", "t");
        assert!(
            sink_routed(
                &cfg.notifications,
                &defaults.history,
                crate::config::RouteSink::History,
                &shell
            ),
            "the configured shell route survives the switch"
        );

        let ghost = Notice::new(Severity::Debug, Source::Ghost, "ghost-exit", "t");
        assert!(
            !sink_routed(
                &cfg.notifications,
                &defaults.history,
                crate::config::RouteSink::History,
                &ghost
            ),
            "with the switch off, the defaults route nothing"
        );
    }

    /// Two matching routes with the same command give it once; a route
    /// filtered to `watchdog` stays absent for a scheduler notice.
    #[test]
    fn command_targets_order_and_dedup() {
        let cfg: crate::config::Config = toml::from_str(
            r#"
            [[notifications.route]]
            sink = "command"
            command = "echo alert"

            [[notifications.route]]
            sink = "command"
            command = "echo alert"

            [[notifications.route]]
            sink = "command"
            command = "echo route-b"
            sources = ["watchdog"]
        "#,
        )
        .expect("valid route config");

        let n = Notice::new(Severity::Info, Source::Scheduler, "job", "t");
        let targets = command_targets(&cfg.notifications, &n);
        assert_eq!(
            targets,
            vec!["echo alert".to_string()],
            "the repeated command appears once; the watchdog-filtered third \
             route does not fire for a scheduler notice: {targets:?}"
        );
    }

    /// A configured `command` route contributes its command only when its
    /// filter matches the notice.
    #[test]
    fn command_targets_skip_a_route_whose_filter_does_not_match() {
        let cfg: crate::config::Config = toml::from_str(
            r#"
            [[notifications.route]]
            sink = "command"
            command = "echo watchdog-only"
            sources = ["watchdog"]
        "#,
        )
        .expect("valid route config");

        let watchdog = Notice::new(Severity::Info, Source::Watchdog, "disk", "t");
        assert_eq!(
            command_targets(&cfg.notifications, &watchdog),
            vec!["echo watchdog-only".to_string()],
            "the watchdog notice runs the route's command: {watchdog:?}"
        );

        let scheduler = Notice::new(Severity::Info, Source::Scheduler, "job", "t");
        assert!(
            command_targets(&cfg.notifications, &scheduler).is_empty(),
            "the scheduler notice matches no route: {scheduler:?}"
        );
    }

    #[tokio::test]
    async fn history_sink_broadcast_reaches_every_resident_session() {
        let _guard = crate::test_home();
        let sessions = SessionStore::new();
        insert_resident(&sessions, "a");
        insert_resident(&sessions, "b");

        let notice = Notice::new(Severity::Warning, Source::Webhook, "HighCPU", "CPU at 95%")
            .status(NoticeStatus::Firing);
        let bus = Bus::with_journal(|_| {});
        let routes = default_routes(Severity::Warning);
        register_default_sinks(
            &bus,
            sessions.clone(),
            crate::webhook::AlertRegistry::new(),
            crate::daemon::session::global_presence().clone(),
            routes,
        );
        bus.publish(notice.clone());

        for id in ["a", "b"] {
            assert_eq!(
                message_count(&sessions, id),
                1,
                "session {id} gains exactly one message"
            );
        }
        let content = with_sessions(&sessions, |store| {
            store
                .get("a")
                .and_then(|e| e.history.messages.last().map(|m| m.content.clone()))
        });
        assert_eq!(
            content.as_deref(),
            Some(crate::webhook::untrusted_alert_block(&notice.history_text()).as_str()),
            "a webhook notice's message content is its history_text inside the untrusted-data block"
        );
    }

    #[tokio::test]
    async fn history_sink_frames_only_webhook_notices() {
        let _guard = crate::test_home();
        let sessions = SessionStore::new();
        insert_resident(&sessions, "a");

        let webhook = Notice::new(Severity::Warning, Source::Webhook, "HighCPU", "CPU at 95%");
        let scheduler = Notice::new(Severity::Warning, Source::Scheduler, "job", "nightly sweep");
        let bus = Bus::with_journal(|_| {});
        let mut routes = default_routes(Severity::Warning);
        routes.history.push(crate::bus::Filter {
            sources: vec![Source::Scheduler],
            ..crate::bus::Filter::default()
        });
        register_default_sinks(
            &bus,
            sessions.clone(),
            crate::webhook::AlertRegistry::new(),
            crate::daemon::session::global_presence().clone(),
            routes,
        );
        bus.publish(webhook);
        bus.publish(scheduler);

        let contents = with_sessions(&sessions, |store| {
            store.get("a").map(|e| {
                e.history
                    .messages
                    .iter()
                    .map(|m| m.content.clone())
                    .collect::<Vec<_>>()
            })
        })
        .unwrap_or_default();
        assert_eq!(
            contents.len(),
            2,
            "both notices were injected: {contents:?}"
        );
        let expected_webhook = crate::webhook::untrusted_alert_block(
            &Notice::new(Severity::Warning, Source::Webhook, "HighCPU", "CPU at 95%")
                .history_text(),
        );
        assert_eq!(
            contents[0], expected_webhook,
            "the webhook notice's content is framed"
        );
        assert!(
            contents[0].contains("<untrusted-alert-data>"),
            "the webhook notice's content holds the opening marker: {:?}",
            contents[0]
        );
        assert_eq!(
            contents[1], "nightly sweep",
            "the scheduler notice's content is its history_text, byte for byte"
        );
    }

    #[tokio::test]
    async fn history_sink_targeted_reaches_only_its_session() {
        let _guard = crate::test_home();
        let sessions = SessionStore::new();
        insert_resident(&sessions, "a");
        insert_resident(&sessions, "b");

        let notice = Notice::new(Severity::Info, Source::Ghost, "note", "ghost note").session("a");
        let bus = Bus::with_journal(|_| {});
        let routes = default_routes(Severity::Warning);
        register_default_sinks(
            &bus,
            sessions.clone(),
            crate::webhook::AlertRegistry::new(),
            crate::daemon::session::global_presence().clone(),
            routes,
        );
        bus.publish(notice);

        assert_eq!(
            message_count(&sessions, "a"),
            1,
            "the targeted session gains the message"
        );
        assert_eq!(
            message_count(&sessions, "b"),
            0,
            "the other session does not"
        );
        let file = crate::daemon::session::session_file("a");
        let text = std::fs::read_to_string(&file).expect("session a's JSONL exists");
        assert!(
            text.contains("ghost note"),
            "the JSONL file holds the injected message"
        );
    }

    /// Build a bus with the default sinks, a store holding interactive
    /// sessions `a` and `b`, and presence senders registered for each
    /// before anything publishes.
    fn wake_test_bus() -> (
        std::sync::Arc<Bus>,
        SessionStore,
        tokio::sync::mpsc::Receiver<String>,
        tokio::sync::mpsc::Receiver<String>,
    ) {
        let sessions = SessionStore::new();
        insert_resident(&sessions, "a");
        insert_resident(&sessions, "b");
        let presence = crate::daemon::session::PresenceRegistry::new();
        let (tx_a, rx_a) = tokio::sync::mpsc::channel(crate::daemon::session::PRESENCE_QUEUE);
        let (tx_b, rx_b) = tokio::sync::mpsc::channel(crate::daemon::session::PRESENCE_QUEUE);
        presence.register(
            "a",
            crate::daemon::session::PresenceConnection { push: tx_a },
        );
        presence.register(
            "b",
            crate::daemon::session::PresenceConnection { push: tx_b },
        );
        let bus = std::sync::Arc::new(Bus::with_journal(|_| {}));
        register_default_sinks(
            &bus,
            sessions.clone(),
            crate::webhook::AlertRegistry::new(),
            presence,
            default_routes(Severity::Warning),
        );
        (bus, sessions, rx_a, rx_b)
    }

    fn background_notice_for(id: &str) -> Notice {
        Notice::new(
            Severity::Info,
            Source::Background,
            "n",
            "[Background Task Completed]",
        )
        .session(id)
        .body("done")
    }

    async fn next_frame(rx: &mut tokio::sync::mpsc::Receiver<String>) -> crate::ipc::Response {
        let line = rx.recv().await.expect("a frame arrives");
        serde_json::from_str(&line).expect("a valid Response line")
    }

    #[tokio::test]
    async fn background_notice_wakes_only_its_session() {
        let _guard = crate::test_home();
        let (bus, sessions, mut rx_a, mut rx_b) = wake_test_bus();

        bus.publish(background_notice_for("a"));

        // Inline sinks run in registration order, so the history sink has
        // already appended the notice when the wake sink runs.
        assert_eq!(
            message_count(&sessions, "a"),
            1,
            "session a's history holds the notice"
        );
        match next_frame(&mut rx_a).await {
            crate::ipc::Response::Wake { query } => assert!(
                query.starts_with("[Auto-turn] [Background Task Completed]"),
                "session a is woken with the automatic-turn query: {query}"
            ),
            other => panic!("session a expected a Wake frame, got {other:?}"),
        }
        assert!(
            rx_a.try_recv().is_err(),
            "session a gets exactly one frame for one notice"
        );
        assert!(
            rx_b.try_recv().is_err(),
            "session b is not woken by session a's notice"
        );
        assert_eq!(
            message_count(&sessions, "b"),
            0,
            "session b's history holds nothing"
        );
    }

    #[tokio::test]
    async fn background_notice_without_a_chat_only_lands_in_history() {
        let _guard = crate::test_home();
        let sessions = SessionStore::new();
        insert_resident(&sessions, "a");
        let bus = Bus::with_journal(|_| {});
        register_default_sinks(
            &bus,
            sessions.clone(),
            crate::webhook::AlertRegistry::new(),
            crate::daemon::session::PresenceRegistry::new(),
            default_routes(Severity::Warning),
        );

        bus.publish(background_notice_for("a"));

        assert_eq!(
            message_count(&sessions, "a"),
            1,
            "the notice still lands in the session's history"
        );
        let file = crate::daemon::session::session_file("a");
        let text = std::fs::read_to_string(&file).expect("session a's JSONL exists");
        assert!(
            text.contains("[Background Task Completed]"),
            "the JSONL file holds the notice"
        );
    }

    /// A bus with the default sinks over `sessions`, and one presence
    /// sender registered under `id` before anything publishes.
    fn bus_with_presence_for(
        sessions: &SessionStore,
        id: &str,
    ) -> (Bus, tokio::sync::mpsc::Receiver<String>) {
        let presence = crate::daemon::session::PresenceRegistry::new();
        let (tx, rx) = tokio::sync::mpsc::channel(crate::daemon::session::PRESENCE_QUEUE);
        presence.register(id, crate::daemon::session::PresenceConnection { push: tx });
        let bus = Bus::with_journal(|_| {});
        register_default_sinks(
            &bus,
            sessions.clone(),
            crate::webhook::AlertRegistry::new(),
            presence,
            default_routes(Severity::Warning),
        );
        (bus, rx)
    }

    #[tokio::test]
    async fn a_ghost_session_entry_is_not_woken_through_the_sink() {
        let _guard = crate::test_home();
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert(
                "ghost-1".to_string(),
                SessionEntry::new_ghost(
                    "rb",
                    crate::ipc::GhostConfig::default(),
                    crate::daemon::session::GhostTrigger::Webhook,
                    Vec::new(),
                ),
            );
        });
        let (bus, mut rx_ghost) = bus_with_presence_for(&sessions, "ghost-1");

        bus.publish(background_notice_for("ghost-1"));

        assert!(
            rx_ghost.try_recv().is_err(),
            "a ghost session entry is never woken, even with presence registered"
        );
    }

    #[tokio::test]
    async fn a_session_at_the_cap_gets_one_pause_notice_through_the_sink() {
        let _guard = crate::test_home();
        let sessions = SessionStore::new();
        insert_resident(&sessions, "a");
        // Far past any configured cap (the default is 5; 0 would wake
        // nothing at all and fail the frame assertion below).
        with_sessions(&sessions, |store| {
            if let Some(i) = store.get_mut("a").and_then(|e| e.as_interactive_mut()) {
                i.auto_turns = 1000;
            }
        });
        let (bus, mut rx_a) = bus_with_presence_for(&sessions, "a");

        bus.publish(background_notice_for("a"));
        bus.publish(background_notice_for("a"));

        match next_frame(&mut rx_a).await {
            crate::ipc::Response::SystemMsg(msg) => assert!(
                msg.contains("paused"),
                "the one frame is the pause notice: {msg}"
            ),
            other => panic!("expected the pause SystemMsg, got {other:?}"),
        }
        assert!(
            rx_a.try_recv().is_err(),
            "the second notice sends no second pause notice and no Wake"
        );
        let paused = with_sessions(&sessions, |store| {
            store
                .get("a")
                .and_then(|e| e.as_interactive())
                .map(|i| i.auto_paused)
        });
        assert_eq!(paused, Some(true), "the session is marked paused");
    }

    #[tokio::test]
    async fn history_sink_skips_unrouted_notice() {
        let _guard = crate::test_home();
        let sessions = SessionStore::new();
        insert_resident(&sessions, "a");
        insert_resident(&sessions, "b");

        let notice = webhook(Severity::Info, "LowCPU");
        let bus = Bus::with_journal(|_| {});
        let routes = default_routes(Severity::Warning);
        register_default_sinks(
            &bus,
            sessions.clone(),
            crate::webhook::AlertRegistry::new(),
            crate::daemon::session::global_presence().clone(),
            routes,
        );
        bus.publish(notice);

        assert_eq!(
            message_count(&sessions, "a"),
            0,
            "an unrouted webhook info notice leaves session a unchanged"
        );
        assert_eq!(
            message_count(&sessions, "b"),
            0,
            "an unrouted webhook info notice leaves session b unchanged"
        );
    }

    #[test]
    fn command_env_names_the_notice() {
        let n = Notice::new(
            Severity::Error,
            Source::Scheduler,
            "nightly-backup",
            "job failed",
        )
        .body("exit 1");
        let env = command_env(&n);
        assert_eq!(
            env,
            vec![
                ("DAEMONEYE_JOB", "nightly-backup".to_string()),
                ("DAEMONEYE_MSG", "job failed\nexit 1".to_string()),
                ("DAEMONEYE_SEVERITY", "error".to_string()),
                ("DAEMONEYE_SOURCE", "scheduler".to_string()),
            ],
            "the four env pairs carry the notice's identity"
        );
    }

    #[tokio::test]
    async fn command_sink_runs_a_route_command_with_notice_env() {
        let (_guard, home) = crate::test_home();
        let marker = home.path().join("route_cmd_ran");
        let script = format!(
            "echo \"$DAEMONEYE_SEVERITY $DAEMONEYE_SOURCE\" > {}",
            marker.display()
        );
        std::fs::write(
            home.path().join(".daemoneye/etc/config.toml"),
            format!("[[notifications.route]]\nsink = \"command\"\ncommand = {script:?}\n"),
        )
        .expect("the temp HOME's config.toml exists");

        let bus = Bus::with_journal(|_| {});
        let sessions = SessionStore::new();
        register_default_sinks(
            &bus,
            sessions,
            crate::webhook::AlertRegistry::new(),
            crate::daemon::session::global_presence().clone(),
            default_routes(Severity::Warning),
        );
        bus.publish(
            Notice::new(Severity::Error, Source::Scheduler, "nightly", "job failed")
                .status(NoticeStatus::Firing),
        );

        let deadline = std::time::Instant::now() + ON_ALERT_POLL;
        let mut contents = String::new();
        while std::time::Instant::now() < deadline {
            if let Ok(text) = std::fs::read_to_string(&marker) {
                contents = text.trim().to_string();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(contents, "error scheduler");
    }

    #[tokio::test]
    async fn two_test_buses_keep_separate_alert_registries() {
        let _guard = crate::test_home();
        let alerts_a = crate::webhook::AlertRegistry::new();
        let alerts_b = crate::webhook::AlertRegistry::new();
        let sessions = SessionStore::new();
        let bus_a = test_bus_with_alerts(sessions.clone(), alerts_a.clone(), Severity::Warning);
        let _bus_b = test_bus_with_alerts(sessions, alerts_b.clone(), Severity::Warning);

        bus_a.publish(
            webhook(Severity::Warning, "SeparateRegistries")
                .fingerprint("m43-08c2-bus-a")
                .status(NoticeStatus::Firing),
        );

        let snapshot_a = alerts_a.snapshot();
        assert!(
            snapshot_a.iter().any(|a| a.fingerprint == "m43-08c2-bus-a"),
            "bus A's firing alert lands in A's registry: {snapshot_a:?}"
        );
        let snapshot_b = alerts_b.snapshot();
        assert!(
            !snapshot_b.iter().any(|a| a.fingerprint == "m43-08c2-bus-a"),
            "bus A's firing alert must not leak into B's registry: {snapshot_b:?}"
        );
    }

    #[tokio::test]
    async fn alert_registry_sink_records_firing_and_clears_on_resolve() {
        let _guard = crate::test_home();
        let fingerprint = "m38-p03-registry-sink";
        let alerts = crate::webhook::AlertRegistry::new();
        let bus = test_bus_with_alerts(SessionStore::new(), alerts.clone(), Severity::Warning);

        bus.publish(webhook(Severity::Warning, "RegistryHighCPU").fingerprint(fingerprint));
        let snapshot = alerts.snapshot();
        let entry = snapshot
            .iter()
            .find(|a| a.fingerprint == fingerprint)
            .expect("the firing alert appears in the snapshot");
        assert_eq!(entry.name, "RegistryHighCPU");
        assert_eq!(
            entry.severity, "warning",
            "the recorded severity is the raw label"
        );

        bus.publish(
            webhook(Severity::Warning, "RegistryHighCPU")
                .fingerprint(fingerprint)
                .status(NoticeStatus::Resolved),
        );
        let snapshot = alerts.snapshot();
        assert!(
            !snapshot.iter().any(|a| a.fingerprint == fingerprint),
            "the resolved notice removes the entry: {snapshot:?}"
        );
    }
}

/// A command-sink child must see the notice's `DAEMONEYE_*` environment and
/// an unrelated probe variable, but none of the provider key variables —
/// the names, not a cleared environment (M40 phase 02).
#[tokio::test]
async fn command_sink_child_sees_no_provider_keys() {
    let _home = crate::test_home_guard();
    struct Restore(Vec<(&'static str, Option<String>)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            for (name, value) in self.0.drain(..) {
                unsafe {
                    match value {
                        Some(v) => std::env::set_var(name, v),
                        None => std::env::remove_var(name),
                    }
                }
            }
        }
    }
    let mut names: Vec<&'static str> = crate::config::PROVIDER_KEY_VARS.to_vec();
    names.push("DE_ENV_PROBE_KEEP");
    let _restore = Restore(names.iter().map(|n| (*n, std::env::var(n).ok())).collect());
    for (name, value) in [
        ("ANTHROPIC_API_KEY", "sk-ant-PROBE-SENTINEL"),
        ("OPENAI_API_KEY", "sk-PROBE-SENTINEL"),
        ("GEMINI_API_KEY", "sk-gem-PROBE-SENTINEL"),
        ("DE_ENV_PROBE_KEEP", "kept"),
    ] {
        unsafe { std::env::set_var(name, value) };
    }
    let dir = tempfile::tempdir().expect("tempdir for the probe file");
    let out = dir.path().join("out");
    let notice = Notice::new(Severity::Info, Source::Scheduler, "probe-job", "probe");
    deliver_command(
        format!(
            "echo \"K=[$ANTHROPIC_API_KEY$OPENAI_API_KEY$GEMINI_API_KEY] KEEP=[$DE_ENV_PROBE_KEEP] JOB=[$DAEMONEYE_JOB]\" > {}",
            out.display()
        ),
        notice,
    )
    .await;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let text = loop {
        match std::fs::read_to_string(&out) {
            Ok(text) => break text,
            Err(_) if std::time::Instant::now() < deadline => {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Err(e) => panic!("the probe file {out:?} never appeared within the wait: {e}"),
        }
    };
    assert_eq!(
        text.trim(),
        "K=[] KEEP=[kept] JOB=[probe-job]",
        "the child must keep unrelated env, lose the keys, and see the notice's name"
    );
}

/// The default routes send a `factory_park` notice to the history and
/// chat-notice sinks, and nothing else from the factory source; a
/// `Source::Factory` notice serializes as `"factory"`.
#[test]
fn factory_parks_route_to_the_chat_by_default() {
    let defaults = default_routes(Severity::Warning);
    let park = Notice::new(
        Severity::Warning,
        Source::Factory,
        "factory_park",
        "[Factory] R1 parked (infra): no runner",
    );
    let finished = Notice::new(
        Severity::Info,
        Source::Factory,
        "factory_finished",
        "[Factory] R1 finished",
    );
    assert!(
        routes_match(&defaults.history, &park),
        "the park reaches the history sink"
    );
    assert!(
        routes_match(&defaults.chat_notice, &park),
        "the park reaches the chat-notice sink"
    );
    assert!(
        !routes_match(&defaults.history, &finished),
        "no other factory notice reaches the history sink"
    );
    assert!(
        !routes_match(&defaults.chat_notice, &finished),
        "no other factory notice reaches the chat-notice sink"
    );
    assert_eq!(
        serde_json::to_value(&park).expect("serializable")["source"],
        "factory"
    );
}
