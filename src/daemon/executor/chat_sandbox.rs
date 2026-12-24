//! A chat session's `wait: false` commands run in that session's own sbx
//! sandbox: created on first use, and removed by the reaper once no shell
//! record names it and it has gone unused for the grace period.

use std::collections::{HashMap, HashSet};

use crate::shell::{SbxRunner, ShellRegistry};
use crate::util::UnpoisonExt;

use super::ghost_sandbox::SandboxState;
#[cfg(test)]
use super::ghost_sandbox::test_sandboxes;

#[cfg(test)]
fn lifecycle() -> &'static tokio::sync::Mutex<()> {
    &super::ghost_sandbox::test_sandboxes().lifecycle
}

/// How long a chat sandbox stays after its last background command, so
/// back-to-back commands reuse one sandbox instead of paying a create each
/// time. The reaper removes it after this much disuse.
pub const CHAT_SANDBOX_IDLE_GRACE_SECS: u64 = 600;

/// When each chat sandbox was last handed out, in unix seconds. Test-only:
/// production reads `SandboxState.last_used`.
#[cfg(test)]
fn last_used() -> &'static std::sync::Mutex<HashMap<String, u64>> {
    &super::ghost_sandbox::test_sandboxes().last_used
}

/// True when a chat's commands run in its chat sandbox: `[sandbox]` is
/// enabled and `[sandbox] chat` is on.
pub fn chat_sandbox_enabled(cfg: &crate::config::SandboxConfig) -> bool {
    cfg.enabled && cfg.chat
}

/// Make sure the chat session's sandbox exists and stamp it as just used.
/// `Err` is an operator-facing reason, ready to hand to the model, starting
/// `sandbox unavailable:`. A failure stamps nothing, so the reaper never
/// sees a sandbox that was never created. The lifecycle lock is held from
/// before the create until after the stamp is written, so a concurrent
/// reaper pass cannot tear the sandbox down between the two.
pub async fn ensure_chat_sandbox(
    sandboxes: &SandboxState,
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    session: &str,
    now_unix: u64,
) -> Result<String, String> {
    let _lifecycle = sandboxes.lifecycle.lock().await;
    let name = super::ghost_sandbox::ensure_sandbox(
        sandboxes,
        run,
        cfg,
        super::sbx::SandboxKind::Chat,
        session,
        Some(cfg.chat_profile.as_str()),
        None,
    )
    .await?;
    sandboxes
        .last_used
        .lock()
        .unwrap_or_log()
        .insert(name.clone(), now_unix);
    Ok(name)
}

/// The chat sandboxes in `last_used` that are idle: the name starts with
/// `de-chat-`, it is not in `live`, and it has been unused for at least
/// `grace_secs`. Sorted ascending.
pub fn idle_chat_sandboxes(
    last_used: &HashMap<String, u64>,
    live: &HashSet<String>,
    now_unix: u64,
    grace_secs: u64,
) -> Vec<String> {
    let mut idle: Vec<String> = last_used
        .iter()
        .filter(|(name, stamp)| {
            name.starts_with("de-chat-")
                && !live.contains(*name)
                && now_unix.saturating_sub(**stamp) >= grace_secs
        })
        .map(|(name, _)| name.clone())
        .collect();
    idle.sort();
    idle
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReapedSandbox {
    pub name: String,
    pub egress: Option<super::sbx::EgressAudit>,
    pub teardown: super::sbx_lifecycle::Teardown,
}

/// One reaper pass over `map`. The idle names are picked first, then each is
/// re-checked under the lifecycle lock immediately before its teardown — the
/// selection snapshot is only a candidate list, and a sandbox restamped or
/// taken by a shell between the two moments is skipped, stamp untouched. The
/// log is read **before** `rm`, because it survives `rm` and accumulates
/// across sandboxes that reuse a name, so a post-teardown read could pick up
/// the next sandbox's entries. Returns one [`ReapedSandbox`] per teardown
/// that ran, in sorted order.
pub async fn reap_idle_in(
    sandboxes: &SandboxState,
    run: &SbxRunner,
    in_use: &(dyn Fn(&str) -> bool + Send + Sync),
    now_unix: u64,
) -> Vec<ReapedSandbox> {
    let map = &sandboxes.last_used;
    let candidates = {
        let stamps = map.lock().unwrap_or_log();
        idle_chat_sandboxes(
            &stamps,
            &HashSet::new(),
            now_unix,
            CHAT_SANDBOX_IDLE_GRACE_SECS,
        )
    };
    let mut reaped = Vec::with_capacity(candidates.len());
    for name in candidates {
        let _lifecycle = sandboxes.lifecycle.lock().await;
        // The stamp is read under the map's mutex and the guard is gone before
        // the probe runs: the production probe takes the shell registry's
        // lock, and the two are never held together (bug-12b-1).
        let stale =
            map.lock().unwrap_or_log().get(&name).is_some_and(|stamp| {
                now_unix.saturating_sub(*stamp) >= CHAT_SANDBOX_IDLE_GRACE_SECS
            });
        let still_idle = stale && !in_use(&name);
        if !still_idle {
            continue;
        }
        let egress = super::sbx_lifecycle::read_egress(run, &name).await;
        let teardown = super::ghost_sandbox::forget_and_teardown(sandboxes, run, &name).await;
        if matches!(teardown, super::sbx_lifecycle::Teardown::Removed) {
            map.lock().unwrap_or_log().remove(&name);
        }
        reaped.push(ReapedSandbox {
            name,
            egress,
            teardown,
        });
    }
    reaped
}

/// The production form: `in_use` reads `reg` live at each check, then one
/// pass over the state's stamp map. Registry and map locks are never held
/// together: the probe takes the registry lock only inside its own closure,
/// and the stamp mutex is never held across `.await`.
pub async fn reap_idle_chat_sandboxes(
    sandboxes: &SandboxState,
    run: &SbxRunner,
    reg: &ShellRegistry,
    now_unix: u64,
) -> Vec<ReapedSandbox> {
    reap_idle_in(
        sandboxes,
        run,
        &|name: &str| {
            crate::shell::with_shells(reg, |store| {
                store.values().any(|record| {
                    record
                        .sandbox
                        .as_deref()
                        .is_some_and(|sandbox| sandbox == name)
                })
            })
        },
        now_unix,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::super::ghost_sandbox::test_support::{
        CreatedSet, fake, ok_run, push_ready, resolved_policy, run,
    };
    use super::*;
    use crate::daemon::executor::sbx::{self, CreateShape, NetworkPlan, SandboxKind};
    use crate::daemon::executor::sbx_lifecycle::Teardown;

    /// The `daemoneye` mixin reference `create_sandbox` passes: the seeded
    /// kit under the test's temporary HOME (take `test_home` first).
    fn daemoneye_mixin() -> Vec<String> {
        vec![crate::daemon::executor::sbx_lifecycle::resolve_kit_ref(
            "daemoneye",
            &crate::config::kits_dir(),
        )]
    }

    #[test]
    fn chat_sandbox_follows_the_chat_key() {
        let on = crate::config::SandboxConfig {
            enabled: true,
            ..Default::default()
        };
        assert!(
            chat_sandbox_enabled(&on),
            "enabled alone sandboxes the chat"
        );
        let off = crate::config::SandboxConfig {
            enabled: true,
            chat: false,
            ..Default::default()
        };
        assert!(
            !chat_sandbox_enabled(&off),
            "chat = false keeps the chat on the host"
        );
        let disabled = crate::config::SandboxConfig {
            enabled: false,
            ..Default::default()
        };
        assert!(
            !chat_sandbox_enabled(&disabled),
            "sandbox disabled means every command stays on the host"
        );
    }
    #[test]
    fn idle_chat_sandboxes_skips_referenced_recent_and_non_chat() {
        let map: HashMap<String, u64> = [
            ("de-chat-a".to_string(), 1000),
            ("de-chat-b".to_string(), 1000),
            ("de-chat-c".to_string(), 9500),
            ("de-chat-d".to_string(), 9400),
            ("de-ghost-x".to_string(), 1000),
        ]
        .into_iter()
        .collect();
        let live: HashSet<String> = ["de-chat-b".to_string()].into_iter().collect();

        let idle = idle_chat_sandboxes(&map, &live, 10000, 600);

        assert_eq!(
            idle,
            vec!["de-chat-a".to_string(), "de-chat-d".to_string()],
            "d is idle at exactly the grace, c is too recent, b is referenced, \
             and x is not a chat sandbox"
        );
    }

    #[tokio::test]
    async fn ensure_chat_sandbox_stamps_last_used() {
        let (_home, _dir) = crate::test_home();
        let session = "t-chat-stamp";
        let name = sbx::sandbox_name(SandboxKind::Chat, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let cfg = crate::config::SandboxConfig::default();
        assert!(!chat_sandbox_enabled(&cfg));

        let got =
            ensure_chat_sandbox(test_sandboxes(), &runner, &cfg, session, 4_000_000_000).await;

        assert_eq!(
            got,
            Ok(name.clone()),
            "the chat sandbox is created behind the same fail-closed preflight"
        );
        assert_eq!(
            *calls.lock().expect("calls"),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::create_args(
                    &name,
                    &NetworkPlan::Proxy {
                        allow: Vec::new(),
                        deny: Vec::new()
                    },
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0
                    },
                    "shell",
                    &daemoneye_mixin(),
                    &Default::default(),
                ),
            ],
            "preflight's two probes, then the create with the built-in chat profile's proxy plan"
        );
        assert_eq!(
            last_used().lock().expect("last_used").get(&name).copied(),
            Some(4_000_000_000),
            "the stamp is what the reaper's idle test reads"
        );

        last_used().lock().expect("last_used").remove(&name);
        CreatedSet::from_name(&name).forget();
        test_sandboxes()
            .memory
            .lock()
            .expect("memory")
            .remove(&name);
    }

    #[tokio::test]
    async fn ensure_chat_sandbox_failure_stamps_nothing() {
        let session = "t-chat-fail";
        let name = sbx::sandbox_name(SandboxKind::Chat, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .expect("canned")
            .push(run(None, "", "spawning sbx: No such file"));
        let cfg = crate::config::SandboxConfig::default();

        let got =
            ensure_chat_sandbox(test_sandboxes(), &runner, &cfg, session, 4_000_000_001).await;

        let msg = got.expect_err("a failed preflight must fail closed");
        assert!(
            msg.starts_with("sandbox unavailable:"),
            "the reason is operator-facing: {msg}"
        );
        assert!(
            msg.contains("spawning sbx: No such file"),
            "the reason carries the detail: {msg}"
        );
        assert_eq!(
            *calls.lock().expect("calls"),
            vec![sbx::version_args(), sbx::daemon_status_args()],
            "only the two preflight probes ran; no create followed a failed preflight"
        );
        assert!(
            last_used().lock().expect("last_used").get(&name).is_none(),
            "a sandbox that was never created must never be stamped, so the \
             reaper can never see it"
        );
    }

    #[tokio::test]
    async fn reap_idle_in_tears_down_only_idle_sandboxes() {
        let sandboxes = SandboxState::default();
        *sandboxes.last_used.lock().expect("map lock") = HashMap::from([
            ("de-chat-t-old".to_string(), 1000),
            ("de-chat-t-new".to_string(), 9900),
        ]);
        let not_in_use = |_name: &str| false;
        let (runner, calls, _canned) = fake();

        let got = reap_idle_in(&sandboxes, &runner, &not_in_use, 10000).await;

        assert_eq!(
            got,
            vec![ReapedSandbox {
                name: "de-chat-t-old".into(),
                egress: None,
                teardown: Teardown::Removed,
            }],
            "only the idle sandbox is torn down, and a drained queue answers rm 0; \
             the fake answers the policy-log call with empty stdout, so egress is None"
        );
        assert_eq!(
            *calls.lock().expect("calls"),
            vec![
                sbx::policy_log_args("de-chat-t-old"),
                sbx::rm_args(&["de-chat-t-old".to_string()]),
            ],
            "the log is read before the removal, and the reaper removes, it does not stop"
        );
        let stamps = sandboxes.last_used.lock().expect("map lock");
        assert!(
            stamps.contains_key("de-chat-t-new"),
            "the recent sandbox keeps its stamp"
        );
        assert!(
            !stamps.contains_key("de-chat-t-old"),
            "the torn-down sandbox's stamp is gone with it"
        );
    }

    /// bug-12b-1: the in-use probe takes the registry lock in production, so
    /// it must never run while the stamp map's mutex is held.
    #[tokio::test]
    async fn reap_probe_runs_without_the_stamp_map_held() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let sandboxes = Arc::new(SandboxState::default());
        *sandboxes.last_used.lock().expect("map lock") =
            HashMap::from([("de-chat-t-probe-lock".to_string(), 1000)]);
        let called = Arc::new(AtomicBool::new(false));
        let held = Arc::new(AtomicBool::new(false));
        let probe = {
            let (sandboxes, called, held) = (
                Arc::clone(&sandboxes),
                Arc::clone(&called),
                Arc::clone(&held),
            );
            move |_: &str| {
                called.store(true, Ordering::SeqCst);
                if sandboxes.last_used.try_lock().is_err() {
                    held.store(true, Ordering::SeqCst);
                }
                false
            }
        };
        let (runner, _calls, _canned) = fake();

        reap_idle_in(&sandboxes, &runner, &probe, 10000).await;

        assert!(
            called.load(Ordering::SeqCst),
            "the reaper consults the probe"
        );
        assert!(
            !held.load(Ordering::SeqCst),
            "the probe ran while the stamp map's mutex was held"
        );
    }

    #[tokio::test]
    async fn reap_keeps_a_failed_removal_for_the_next_pass() {
        let name = "de-chat-t-failed".to_string();
        let sandboxes = SandboxState::default();
        *sandboxes.last_used.lock().expect("map lock") = HashMap::from([(name.clone(), 1000)]);
        let not_in_use = |_n: &str| false;
        let (runner, calls, canned) = fake();
        canned.lock().expect("canned").push(ok_run("")); // the policy log
        canned
            .lock()
            .expect("canned")
            .push(run(Some(1), "", "rm boom")); // rm
        canned
            .lock()
            .expect("canned")
            .push(run(Some(1), "", "stop boom")); // stop

        let got = reap_idle_in(&sandboxes, &runner, &not_in_use, 10000).await;

        assert_eq!(
            got,
            vec![ReapedSandbox {
                name: name.clone(),
                egress: None,
                teardown: Teardown::Failed {
                    error: "rm: rm boom ; stop: stop boom".to_string(),
                },
            }],
            "both rm and its stop fallback failed, so the teardown is Failed"
        );
        assert_eq!(
            *calls.lock().expect("calls"),
            vec![
                sbx::policy_log_args(&name),
                sbx::rm_args(std::slice::from_ref(&name)),
                sbx::stop_args(std::slice::from_ref(&name)),
            ],
            "the log is read, then rm, then stop"
        );
        assert!(
            sandboxes
                .last_used
                .lock()
                .expect("map lock")
                .contains_key(&name),
            "a failed removal keeps its stamp so the next pass tries again"
        );

        calls.lock().expect("calls").clear();
        let again = reap_idle_in(&sandboxes, &runner, &not_in_use, 10000).await;

        assert_eq!(
            again,
            vec![ReapedSandbox {
                name: name.clone(),
                egress: None,
                teardown: Teardown::Removed,
            }],
            "the second pass retries the removal: a drained queue answers rm 0"
        );
        assert_eq!(
            *calls.lock().expect("calls"),
            vec![
                sbx::policy_log_args(&name),
                sbx::rm_args(std::slice::from_ref(&name)),
            ],
            "the retry reads the log again, then rm"
        );
        assert!(
            !sandboxes
                .last_used
                .lock()
                .expect("map lock")
                .contains_key(&name),
            "only a confirmed removal takes the stamp away"
        );
    }

    #[tokio::test]
    async fn reap_skips_a_sandbox_restamped_before_its_teardown() {
        let name = "de-chat-t-restamp".to_string();
        let not_in_use = |_n: &str| false;
        let (runner, calls, _canned) = fake();

        let sandboxes = std::sync::Arc::new(SandboxState::default());
        *sandboxes.last_used.lock().expect("map lock") = HashMap::from([(name.clone(), 1000)]);
        let held = sandboxes.lifecycle.lock().await;
        let task_state = std::sync::Arc::clone(&sandboxes);
        let task =
            tokio::spawn(
                async move { reap_idle_in(&task_state, &runner, &not_in_use, 10000).await },
            );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        sandboxes
            .last_used
            .lock()
            .expect("map lock")
            .insert(name.clone(), 9999);
        drop(held);

        let got = task.await.expect("reaper task");

        assert!(
            got.is_empty(),
            "a sandbox restamped under the reaper's lock is skipped: {got:?}"
        );
        assert!(
            calls.lock().expect("calls").is_empty(),
            "no sbx call runs for a skipped sandbox"
        );
        assert_eq!(
            sandboxes
                .last_used
                .lock()
                .expect("map lock")
                .get(&name)
                .copied(),
            Some(9999),
            "the fresh stamp survives the pass"
        );
    }

    #[tokio::test]
    async fn reap_skips_a_sandbox_a_shell_took_before_its_teardown() {
        let name = "de-chat-t-shell".to_string();
        let sandboxes = std::sync::Arc::new(SandboxState::default());
        *sandboxes.last_used.lock().expect("map lock") = HashMap::from([(name.clone(), 1000)]);
        let in_use = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let probe_in_use = std::sync::Arc::clone(&in_use);
        let map_name = name.clone();
        let probe = move |n: &str| {
            assert_eq!(
                n,
                map_name.as_str(),
                "the probe is asked only about the candidate"
            );
            probe_in_use.load(std::sync::atomic::Ordering::SeqCst)
        };
        let (runner, calls, _canned) = fake();

        let held = sandboxes.lifecycle.lock().await;
        let task_state = std::sync::Arc::clone(&sandboxes);
        let task =
            tokio::spawn(async move { reap_idle_in(&task_state, &runner, &probe, 10000).await });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        in_use.store(true, std::sync::atomic::Ordering::SeqCst);
        drop(held);

        let got = task.await.expect("reaper task");

        assert!(
            got.is_empty(),
            "a sandbox a shell took under the reaper's lock is skipped: {got:?}"
        );
        assert!(
            calls.lock().expect("calls").is_empty(),
            "no sbx call runs for a skipped sandbox"
        );
        assert!(
            sandboxes
                .last_used
                .lock()
                .expect("map lock")
                .contains_key(&name),
            "the stamp is kept as it is"
        );
    }

    #[tokio::test]
    async fn ensure_chat_sandbox_waits_for_the_lifecycle_lock() {
        let (_home, _dir) = crate::test_home();
        let session = "t-lifecycle-lock";
        let name = sbx::sandbox_name(SandboxKind::Chat, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().expect("canned").push(ok_run("")); // the create
        let cfg = crate::config::SandboxConfig::default();
        assert!(!chat_sandbox_enabled(&cfg));

        let held = lifecycle().lock().await;
        let task_runner = std::sync::Arc::clone(&runner);
        let task = tokio::spawn(async move {
            ensure_chat_sandbox(test_sandboxes(), &task_runner, &cfg, session, 10_000).await
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(
            !task.is_finished(),
            "the create waits for the lifecycle lock instead of stamping early"
        );
        drop(held);

        let got = task
            .await
            .expect("ensure task")
            .expect("the canned preflight and create accept the call");

        assert_eq!(got, name);
        assert_eq!(
            *calls.lock().expect("calls"),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::create_args(
                    &name,
                    &NetworkPlan::Proxy {
                        allow: Vec::new(),
                        deny: Vec::new()
                    },
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0
                    },
                    "shell",
                    &daemoneye_mixin(),
                    &Default::default(),
                ),
            ],
            "the create ran only after the lock was dropped"
        );
        assert_eq!(
            last_used().lock().expect("last_used").get(&name).copied(),
            Some(10_000),
            "the stamp is written once the lock is held"
        );
        last_used().lock().expect("last_used").remove(&name);
        test_sandboxes()
            .memory
            .lock()
            .expect("memory")
            .remove(&name);
    }

    #[tokio::test]
    async fn the_chat_reaper_never_reaps_a_shell_sandbox() {
        let sandboxes = SandboxState::default();
        let name = "de-shell-aaaaaaaaaaaa".to_string();
        *sandboxes.last_used.lock().expect("map lock") = HashMap::from([(name.clone(), 1000)]);
        super::super::ghost_sandbox::adopt_created(&sandboxes, &name);
        let not_in_use = |_n: &str| false;
        let (runner, calls, _canned) = fake();

        let got = reap_idle_in(&sandboxes, &runner, &not_in_use, 10000).await;

        assert!(
            got.is_empty(),
            "a de-shell-* sandbox is never a chat-reaper candidate: {got:?}"
        );
        assert!(
            calls.lock().expect("calls").is_empty(),
            "the chat reaper made no sbx call for a shell sandbox"
        );
    }

    #[tokio::test]
    async fn ensure_chat_sandbox_adopts_the_profile_deny_default() {
        let cfg = crate::config::SandboxConfig::default();
        assert_eq!(
            super::super::sbx_lifecycle::profile_for(&cfg, None).network,
            crate::config::SandboxNetwork::None,
            "a chat sandbox acquires no egress: profile_for's default is network none"
        );
        assert!(resolved_policy().ssh_target.is_some());
    }
}
