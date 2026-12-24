//! The memory budget's `ensure_sandbox` tests (M52 09f4, bug-09f4-1 and
//! bug-09f4-2): every test owns a fresh `SandboxState`, never
//! `test_sandboxes()`. A child module of `ghost_sandbox.rs`.

use super::test_support::{self, CreatedSet, enabled_sbx, fake, ok_run, push_ready};
use super::*;
use crate::daemon::executor::sbx;
use crate::daemon::executor::sbx_lifecycle::profile_for;

/// A fresh state plus a created ghost sandbox of `bytes`: what the
/// budget tests seed the running set with. The state is the test's own,
/// never `test_sandboxes()` — a budget test must not move the shared
/// maps other tests read.
fn seeded_state(name: &str, bytes: u64) -> SandboxState {
    let state = SandboxState::default();
    state.created.lock().unwrap().insert(name.to_string());
    state.memory.lock().unwrap().insert(name.to_string(), bytes);
    state
}

#[test]
fn running_memory_names_every_created_local_sandbox() {
    let state = seeded_state("de-ghost-a", 1024 * 1024 * 1024);
    state
        .created
        .lock()
        .unwrap()
        .insert("de-chat-b".to_string());
    state
        .memory
        .lock()
        .unwrap()
        .insert("de-chat-b".to_string(), 2 * 1024 * 1024 * 1024);
    state
        .created
        .lock()
        .unwrap()
        .insert("de-cloud-x".to_string());

    assert_eq!(
        crate::daemon::executor::sbx_budget::running_memory(&state),
        vec![
            ("de-chat-b".to_string(), 2 * 1024 * 1024 * 1024),
            ("de-ghost-a".to_string(), 1024 * 1024 * 1024),
        ],
        "the cloud name takes none; the list is sorted"
    );
}

#[tokio::test]
async fn a_create_reads_the_callers_sandbox_state() {
    // The daemon's state, not some process-wide default (bug-09f4-1):
    // the same create is refused against a state holding the whole
    // budget and passes against an empty one.
    let (_home, _dir) = crate::test_home();
    let name = sbx::sandbox_name(SandboxKind::Ghost, "t-callers-state");
    let _guard = CreatedSet::from_name(&name);
    let gib = 1024 * 1024 * 1024u64;
    let mut cfg = enabled_sbx();
    cfg.max_memory = crate::config::MaxMemory::Sized(gib);
    cfg.limits.memory = crate::config::ByteSize::from_bytes(gib);
    let (runner, calls, canned) = fake();

    let held = seeded_state("de-ghost-other", gib);
    let refused = ensure_sandbox(
        &held,
        &runner,
        &cfg,
        SandboxKind::Ghost,
        "t-callers-state",
        None,
        None,
    )
    .await;
    assert!(
        refused.as_ref().is_err_and(|r| r.contains("max_memory")),
        "a state holding the whole budget refuses the create: {refused:?}"
    );
    assert!(
        calls.lock().unwrap().is_empty(),
        "the refusal comes before any sbx call: {:?}",
        calls.lock().unwrap()
    );

    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("")); // the create
    let empty = SandboxState::default();
    let created = ensure_sandbox(
        &empty,
        &runner,
        &cfg,
        SandboxKind::Ghost,
        "t-callers-state",
        None,
        None,
    )
    .await;
    assert_eq!(created, Ok(name.clone()), "an empty state has room");
    assert_eq!(
        crate::daemon::executor::sbx_budget::running_memory(&empty),
        vec![(name.clone(), gib)],
        "the create recorded its memory in the caller's state"
    );
    assert!(
        crate::daemon::executor::sbx_budget::running_memory(&held)
            .iter()
            .all(|(n, _)| n != &name),
        "the other state is untouched"
    );
}

#[tokio::test]
async fn a_reused_stopped_sandbox_counts_again() {
    // stop_sandbox drops the record and keeps the name in `created`;
    // the next exec starts the VM again, so the reuse records it again
    // instead of running outside the budget.
    let (_home, _dir) = crate::test_home();
    let name = sbx::sandbox_name(SandboxKind::Chat, "t-reuse-stopped");
    let _guard = CreatedSet::from_name(&name);
    let gib = 1024 * 1024 * 1024u64;
    let mut cfg = enabled_sbx();
    cfg.limits.memory = crate::config::ByteSize::from_bytes(gib);
    let (runner, calls, _canned) = fake();
    let sandboxes = SandboxState::default();
    sandboxes.created.lock().unwrap().insert(name.clone());

    let reused = ensure_sandbox(
        &sandboxes,
        &runner,
        &cfg,
        SandboxKind::Chat,
        "t-reuse-stopped",
        None,
        None,
    )
    .await;
    assert_eq!(reused, Ok(name.clone()), "the created set answers");
    assert!(
        calls.lock().unwrap().is_empty(),
        "a reuse makes no sbx call"
    );
    assert_eq!(
        crate::daemon::executor::sbx_budget::running_memory(&sandboxes),
        vec![(name.clone(), gib)],
        "the reused sandbox is counted again"
    );
}

#[tokio::test]
async fn ensure_sandbox_refuses_over_budget_before_create() {
    let (_home, _dir) = crate::test_home();
    let session = "t-budget";
    let first = sbx::sandbox_name(SandboxKind::Ghost, session);
    let second = sbx::sandbox_name(SandboxKind::Ghost, "t-budget-2");
    let third = sbx::sandbox_name(SandboxKind::Ghost, "t-budget-3");
    let _guard = CreatedSet::from_name(&first);
    let _guard2 = CreatedSet::from_name(&second);
    let _guard3 = CreatedSet::from_name(&third);
    let (runner, calls, canned) = fake();
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("")); // the first create
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("")); // the second create
    let mut cfg = enabled_sbx();
    cfg.max_memory = crate::config::MaxMemory::Sized(2 * 1024 * 1024 * 1024);
    cfg.limits.memory = crate::config::ByteSize::from_bytes(1024 * 1024 * 1024);
    // A fresh state: a budget test never moves `test_sandboxes()`'s
    // shared maps (bug-09f4-1). Two 1 GiB sandboxes against a 2 GiB
    // budget: the third create must be refused before any sbx call.
    let sandboxes = SandboxState::default();
    sandboxes.created.lock().unwrap().insert(first.clone());
    sandboxes
        .memory
        .lock()
        .unwrap()
        .insert(first.clone(), 1024 * 1024 * 1024);
    sandboxes.created.lock().unwrap().insert(second.clone());
    sandboxes
        .memory
        .lock()
        .unwrap()
        .insert(second.clone(), 1024 * 1024 * 1024);

    let again = ensure_sandbox(
        &sandboxes,
        &runner,
        &cfg,
        SandboxKind::Ghost,
        "t-budget-3",
        None,
        None,
    )
    .await;
    let msg = again.expect_err("2 GiB running passes a 2 GiB budget for another 1 GiB");

    assert!(
        msg.starts_with("sandbox unavailable:"),
        "the refusal is operator-facing: {msg}"
    );
    assert_eq!(
        msg.matches("sandbox unavailable:").count(),
        1,
        "no caller wraps the refusal again: {msg}"
    );
    assert!(
        !calls
            .lock()
            .unwrap()
            .iter()
            .any(|argv| argv.contains(&third)),
        "no create reached the runner after the refusal: {:?}",
        calls.lock().unwrap()
    );

    // Reusing the recorded sandbox is not a new create: never refused.
    sandboxes.created.lock().unwrap().remove(&second);
    sandboxes.memory.lock().unwrap().remove(&second);
    let reused = ensure_sandbox(
        &sandboxes,
        &runner,
        &cfg,
        SandboxKind::Ghost,
        session,
        None,
        None,
    )
    .await;
    assert_eq!(
        reused,
        Ok(first.clone()),
        "the created set holds it, so no budget question arises"
    );
}

/// The concurrency test's runner: every create sleeps once, so two
/// creates started together both reach the budget check before either
/// records. Without the gate, both pass on headroom for one. The queue
/// holds each task's full preflight-then-create run.
fn slow_create_runner() -> (
    SbxRunner,
    std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
) {
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut canned: Vec<crate::shell::VmRun> = Vec::new();
    for _ in 0..2 {
        canned.push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        canned.push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"
        )));
        canned.push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/ls-empty.json"
        )));
        canned.push(ok_run(""));
    }
    let canned: test_support::CannedRuns = std::sync::Arc::new(std::sync::Mutex::new(canned));
    let runner = test_support::fake_runner_with(
        Arc::clone(&canned),
        Arc::clone(&calls),
        std::time::Duration::from_millis(100),
    );
    (runner, calls)
}

#[tokio::test]
async fn two_creates_cannot_pass_on_the_same_headroom() {
    let (_home, _dir) = crate::test_home();
    let first = sbx::sandbox_name(SandboxKind::Ghost, "t-race-1");
    let second = sbx::sandbox_name(SandboxKind::Ghost, "t-race-2");
    let _guard = CreatedSet::from_name(&first);
    let _guard2 = CreatedSet::from_name(&second);
    let (runner, _calls) = slow_create_runner();
    let mut cfg = enabled_sbx();
    cfg.max_memory = crate::config::MaxMemory::Sized(1024 * 1024 * 1024);
    cfg.limits.memory = crate::config::ByteSize::from_bytes(1024 * 1024 * 1024);
    let sandboxes = Arc::new(SandboxState::default());

    // Headroom for exactly one 1 GiB sandbox: two concurrent creates
    // must not both record it. Without the gate, both reads happen
    // before either record (the fake's create sleeps).
    let a = {
        let sandboxes = Arc::clone(&sandboxes);
        let runner = Arc::clone(&runner);
        let cfg = cfg.clone();
        tokio::spawn(async move {
            ensure_sandbox(
                &sandboxes,
                &runner,
                &cfg,
                SandboxKind::Ghost,
                "t-race-1",
                None,
                None,
            )
            .await
        })
    };
    let b = {
        let sandboxes = Arc::clone(&sandboxes);
        let runner = Arc::clone(&runner);
        let cfg = cfg.clone();
        tokio::spawn(async move {
            ensure_sandbox(
                &sandboxes,
                &runner,
                &cfg,
                SandboxKind::Ghost,
                "t-race-2",
                None,
                None,
            )
            .await
        })
    };
    let (a, b) = tokio::join!(a, b);
    let a = a.expect("task a");
    let b = b.expect("task b");
    let refusals = [a.as_ref().err(), b.as_ref().err()]
        .into_iter()
        .flatten()
        .count();
    assert_eq!(
        refusals, 1,
        "exactly one create passes on the headroom: {a:?} / {b:?}"
    );
    assert_eq!(
        crate::daemon::executor::sbx_budget::running_memory(&sandboxes).len(),
        1,
        "the passing create's record is the only one"
    );
}

#[tokio::test]
async fn a_removed_sandbox_frees_its_memory() {
    let (_home, _dir) = crate::test_home();
    let first = sbx::sandbox_name(SandboxKind::Ghost, "t-free-1");
    let second = sbx::sandbox_name(SandboxKind::Ghost, "t-free-2");
    let third = sbx::sandbox_name(SandboxKind::Ghost, "t-free-3");
    let _guard = CreatedSet::from_name(&first);
    let _guard2 = CreatedSet::from_name(&second);
    let _guard3 = CreatedSet::from_name(&third);
    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("")); // the stop
    let mut cfg = enabled_sbx();
    cfg.max_memory = crate::config::MaxMemory::Sized(2 * 1024 * 1024 * 1024);
    let sandboxes = seeded_state(&first, 1024 * 1024 * 1024);
    sandboxes.created.lock().unwrap().insert(second.clone());
    sandboxes
        .memory
        .lock()
        .unwrap()
        .insert(second.clone(), 1024 * 1024 * 1024);

    let refusal = crate::daemon::executor::sbx_budget::create_refusal(
        &cfg,
        &third,
        &profile_for(&cfg, None),
        Some("MemTotal: 1 kB\n"),
        &crate::daemon::executor::sbx_budget::running_memory(&sandboxes),
    );
    assert!(
        refusal.is_some(),
        "2 GiB running passes a 2 GiB budget for another 1 GiB"
    );

    forget_and_teardown(&sandboxes, &runner, &first).await;
    let freed = crate::daemon::executor::sbx_budget::create_refusal(
        &cfg,
        &third,
        &profile_for(&cfg, None),
        Some("MemTotal: 1 kB\n"),
        &crate::daemon::executor::sbx_budget::running_memory(&sandboxes),
    );
    assert!(
        freed.is_none(),
        "the teardown dropped the record, so the create passes: {freed:?}"
    );
}
