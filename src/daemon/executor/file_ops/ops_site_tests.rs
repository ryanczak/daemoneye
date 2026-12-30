//! Site-level tests for the file gate (bug-05b1-1, bug-05b1-2): each test
//! drives a production `run_*` entry point and asserts the
//! `ApprovalPrompt` frame the site itself builds — its `session_offer`
//! (the scope a `Session` answer grants) and its `where_label` — plus the
//! `human` link from `route.rs` to every site.

use super::tests::{auto_approve_channel, remote_write_test_home, spawn_in_process_host};
use super::*;
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::executor::ToolCallOutcome;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::executor::command_gate::approvals_guard;

fn cfg(mode: ApprovalMode) -> ApprovalsConfig {
    ApprovalsConfig {
        file_edits: GateSetting::new(mode),
        ..ApprovalsConfig::default()
    }
}

/// The single recorded prompt line: `edit:<where_label>:gate=…` plus the
/// offer, which the pump records from the frame.
fn one_prompt(prompts: &std::sync::Mutex<Vec<String>>) -> String {
    let got = prompts.lock().unwrap().clone();
    let edits: Vec<_> = got.iter().filter(|l| l.starts_with("edit:")).collect();
    assert_eq!(edits.len(), 1, "exactly one prompt fired: {got:?}");
    edits[0].clone()
}

// ── bug-05b1-1: each site's scope and where-label ───────────────────────

/// The local edit and local create sites key their offer and where-label
/// on the plain path.
#[tokio::test]
async fn a_local_edit_and_create_offer_their_path() {
    let (_home, dir) = remote_write_test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));

    let file = dir.path().join("site-edit.txt");
    std::fs::write(&file, "old-line\n").unwrap();
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    run_edit_with_spawn(
        crate::shell::registry(),
        RunEditArgs {
            id: "st-1",
            path: file.to_str().unwrap(),
            old_string: "old-line",
            new_string: "new-line",
            host: &crate::host::HostId::Local,
            sudo: false,
        },
        Some("sess-st"),
        &crate::daemon::session::SessionStore::default(),
        true,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await
    .unwrap_or_else(|e| panic!("run_edit must not error: {e}"));
    let prompt = one_prompt(&prompts);
    assert!(
        prompt.starts_with(&format!("edit:{}:gate=file_edits", file.to_str().unwrap())),
        "the local edit's where-label is the bare path: {prompt:?}"
    );
    assert!(
        prompt.contains(&format!("offer=Some({:?})", file.to_str().unwrap())),
        "the local edit's offer is the bare path: {prompt:?}"
    );

    let fresh = dir.path().join("site-create.txt");
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    run_create_with_spawn(
        crate::shell::registry(),
        "st-2",
        fresh.to_str().unwrap(),
        Some("hello\n"),
        &crate::host::HostId::Local,
        Some("sess-st"),
        &crate::daemon::session::SessionStore::default(),
        true,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await
    .unwrap_or_else(|e| panic!("run_create must not error: {e}"));
    let prompt = one_prompt(&prompts);
    assert!(
        prompt.starts_with(&format!("edit:{}:gate=file_edits", fresh.to_str().unwrap())),
        "the local create's where-label is the bare path: {prompt:?}"
    );
    assert!(
        prompt.contains(&format!("offer=Some({:?})", fresh.to_str().unwrap())),
        "the local create's offer is the bare path: {prompt:?}"
    );
}

/// The remote edit site qualifies its scope with the host name.
#[tokio::test]
async fn a_remote_edit_offers_host_and_path() {
    let (_home, dir) = remote_write_test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let file = dir.path().join("site-remote-edit.txt");
    std::fs::write(&file, "old-line\n").unwrap();
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    run_edit_with_spawn(
        crate::shell::registry(),
        RunEditArgs {
            id: "st-3",
            path: file.to_str().unwrap(),
            old_string: "old-line",
            new_string: "new-line",
            host: &crate::host::HostId::Named("web01".to_string()),
            sudo: false,
        },
        Some("sess-st"),
        &crate::daemon::session::SessionStore::default(),
        true,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|id| Box::pin(spawn_in_process_host(id))),
    )
    .await
    .unwrap_or_else(|e| panic!("run_edit must not error: {e}"));
    let prompt = one_prompt(&prompts);
    let label = format!("web01:{}", file.to_str().unwrap());
    assert!(
        prompt.starts_with(&format!("edit:{label}:gate=file_edits")),
        "the remote edit's where-label is host:path: {prompt:?}"
    );
    assert!(
        prompt.contains(&format!("offer=Some({label:?})")),
        "the remote edit's offer is host:path: {prompt:?}"
    );
}

/// The local delete site asks through the file_edits gate, on the path.
#[tokio::test]
async fn a_local_delete_asks_the_file_edits_gate() {
    let (_home, dir) = remote_write_test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let file = dir.path().join("site-delete.txt");
    std::fs::write(&file, "gone\n").unwrap();
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    run_delete_with_spawn(
        crate::shell::registry(),
        "st-4",
        file.to_str().unwrap(),
        &crate::host::HostId::Local,
        Some("sess-st"),
        &crate::daemon::session::SessionStore::default(),
        true,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await
    .unwrap_or_else(|e| panic!("run_delete must not error: {e}"));
    let prompt = one_prompt(&prompts);
    assert!(
        prompt.starts_with(&format!("edit:{}:gate=file_edits", file.to_str().unwrap())),
        "the local delete's where-label is the bare path: {prompt:?}"
    );
    assert!(
        prompt.contains("title=Delete file"),
        "a delete's panel is titled Delete file: {prompt:?}"
    );
    assert!(
        prompt.contains(&format!("offer=Some({:?})", file.to_str().unwrap())),
        "the local delete's offer is the path: {prompt:?}"
    );
}

/// The remote delete site qualifies its scope with the host name.
#[tokio::test]
async fn a_remote_delete_offers_host_and_path() {
    let (_home, dir) = remote_write_test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let file = dir.path().join("site-remote-delete.txt");
    std::fs::write(&file, "gone\n").unwrap();
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    run_delete_with_spawn(
        crate::shell::registry(),
        "st-5",
        file.to_str().unwrap(),
        &crate::host::HostId::Named("web01".to_string()),
        Some("sess-st"),
        &crate::daemon::session::SessionStore::default(),
        true,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|id| Box::pin(spawn_in_process_host(id))),
    )
    .await
    .unwrap_or_else(|e| panic!("run_delete must not error: {e}"));
    let prompt = one_prompt(&prompts);
    let label = format!("web01:{}", file.to_str().unwrap());
    assert!(
        prompt.starts_with(&format!("edit:{label}:gate=file_edits")),
        "the remote delete's where-label is host:path: {prompt:?}"
    );
    assert!(
        prompt.contains(&format!("offer=Some({label:?})")),
        "the remote delete's offer is host:path: {prompt:?}"
    );
}

/// The local copy site keys its scope and offer on the destination.
#[tokio::test]
async fn a_local_copy_offers_its_destination() {
    let (_home, dir) = remote_write_test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let src = dir.path().join("site-src.txt");
    std::fs::write(&src, "copied\n").unwrap();
    let dst = dir.path().join("site-dst.txt");
    let _ = std::fs::remove_file(&dst);
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    run_copy_with_spawn(
        crate::shell::registry(),
        "st-6",
        src.to_str().unwrap(),
        Some(dst.to_str().unwrap()),
        &crate::host::HostId::Local,
        Some("sess-st"),
        &crate::daemon::session::SessionStore::default(),
        true,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await
    .unwrap_or_else(|e| panic!("run_copy must not error: {e}"));
    let prompt = one_prompt(&prompts);
    assert!(
        prompt.starts_with(&format!("edit:{}:gate=file_edits", dst.to_str().unwrap())),
        "the local copy's where-label is the destination: {prompt:?}"
    );
    assert!(
        prompt.contains(&format!("offer=Some({:?})", dst.to_str().unwrap())),
        "the local copy's offer is the destination, not the source: {prompt:?}"
    );
    assert!(
        prompt.contains(&format!(
            "{} → {}",
            src.to_str().unwrap(),
            dst.to_str().unwrap()
        )),
        "the copy panel names the transfer: {prompt:?}"
    );
}

/// The remote copy site qualifies its destination with the host name.
#[tokio::test]
async fn a_remote_copy_offers_host_and_destination() {
    let (_home, dir) = remote_write_test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let src = dir.path().join("site-remote-src.txt");
    std::fs::write(&src, "copied\n").unwrap();
    let dst = dir.path().join("site-remote-dst.txt");
    let _ = std::fs::remove_file(&dst);
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    run_copy_with_spawn(
        crate::shell::registry(),
        "st-7",
        src.to_str().unwrap(),
        Some(dst.to_str().unwrap()),
        &crate::host::HostId::Named("web01".to_string()),
        Some("sess-st"),
        &crate::daemon::session::SessionStore::default(),
        true,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|id| Box::pin(spawn_in_process_host(id))),
    )
    .await
    .unwrap_or_else(|e| panic!("run_copy must not error: {e}"));
    let prompt = one_prompt(&prompts);
    let label = format!("web01:{}", dst.to_str().unwrap());
    assert!(
        prompt.starts_with(&format!("edit:{label}:gate=file_edits")),
        "the remote copy's where-label is host:<destination>: {prompt:?}"
    );
    assert!(
        prompt.contains(&format!("offer=Some({label:?})")),
        "the remote copy's offer is host:<destination>: {prompt:?}"
    );
}

// ── bug-05b1-2: the human link ──────────────────────────────────────────

/// An unattended turn is refused instead of asked, for every `edit_file`
/// operation: edit, create, delete and copy, local and on a named host,
/// and sudo where it applies. Each comes back refused with no
/// `ApprovalPrompt` frame, with text naming `/approvals`, and with the
/// file untouched.
#[tokio::test]
async fn an_unattended_edit_file_refuses_every_operation() {
    let (_home, dir) = remote_write_test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = crate::daemon::session::SessionStore::default();

    async fn assert_refused(
        outcome: anyhow::Result<ToolCallOutcome>,
        prompts: &std::sync::Mutex<Vec<String>>,
        what: &str,
    ) {
        let text = match outcome.expect("the run must not error") {
            ToolCallOutcome::Result(text) => text,
            other => panic!("{what}: an unattended turn is refused, got {other:?}"),
        };
        assert!(
            text.contains("/approvals"),
            "{what}: the refusal names how to allow the gate: {text:?}"
        );
        assert!(
            prompts.lock().unwrap().is_empty(),
            "{what}: no human, no panel: {:?}",
            prompts.lock().unwrap()
        );
    }

    let file = dir.path().join("unattended.txt");
    std::fs::write(&file, "old-line\n").unwrap();

    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_edit_with_spawn(
        crate::shell::registry(),
        RunEditArgs {
            id: "uh-1",
            path: file.to_str().unwrap(),
            old_string: "old-line",
            new_string: "new-line",
            host: &crate::host::HostId::Local,
            sudo: false,
        },
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await;
    assert_refused(outcome, &prompts, "local edit").await;
    assert!(
        std::fs::read_to_string(&file).unwrap().contains("old-line"),
        "the local edit's file is untouched"
    );

    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_edit_with_spawn(
        crate::shell::registry(),
        RunEditArgs {
            id: "uh-2",
            path: file.to_str().unwrap(),
            old_string: "old-line",
            new_string: "new-line",
            host: &crate::host::HostId::Named("web01".to_string()),
            sudo: false,
        },
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|id| Box::pin(spawn_in_process_host(id))),
    )
    .await;
    assert_refused(outcome, &prompts, "remote edit").await;

    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_edit_with_spawn(
        crate::shell::registry(),
        RunEditArgs {
            id: "uh-3",
            path: file.to_str().unwrap(),
            old_string: "old-line",
            new_string: "new-line",
            host: &crate::host::HostId::Named("web01".to_string()),
            sudo: true,
        },
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await;
    assert_refused(outcome, &prompts, "sudo edit").await;

    let fresh = dir.path().join("unattended-create.txt");
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_create_with_spawn(
        crate::shell::registry(),
        "uh-4",
        fresh.to_str().unwrap(),
        Some("hello\n"),
        &crate::host::HostId::Local,
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await;
    assert_refused(outcome, &prompts, "local create").await;
    assert!(
        !fresh.exists(),
        "the unattended create never wrote the file"
    );

    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_create_with_spawn(
        crate::shell::registry(),
        "uh-5",
        fresh.to_str().unwrap(),
        Some("hello\n"),
        &crate::host::HostId::Named("web01".to_string()),
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|id| Box::pin(spawn_in_process_host(id))),
    )
    .await;
    assert_refused(outcome, &prompts, "remote create").await;

    let doomed = dir.path().join("unattended-delete.txt");
    std::fs::write(&doomed, "still here\n").unwrap();
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_delete_with_spawn(
        crate::shell::registry(),
        "uh-6",
        doomed.to_str().unwrap(),
        &crate::host::HostId::Local,
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await;
    assert_refused(outcome, &prompts, "local delete").await;
    assert!(
        doomed.exists(),
        "the unattended delete never removed the file"
    );

    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_delete_with_spawn(
        crate::shell::registry(),
        "uh-7",
        doomed.to_str().unwrap(),
        &crate::host::HostId::Named("web01".to_string()),
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|id| Box::pin(spawn_in_process_host(id))),
    )
    .await;
    assert_refused(outcome, &prompts, "remote delete").await;
    assert!(doomed.exists(), "the remote delete never ran");

    let src = dir.path().join("unattended-src.txt");
    std::fs::write(&src, "copied\n").unwrap();
    let dst = dir.path().join("unattended-dst.txt");
    let _ = std::fs::remove_file(&dst);
    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_copy_with_spawn(
        crate::shell::registry(),
        "uh-8",
        src.to_str().unwrap(),
        Some(dst.to_str().unwrap()),
        &crate::host::HostId::Local,
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|_id| Box::pin(async { Ok(()) })),
    )
    .await;
    assert_refused(outcome, &prompts, "local copy").await;
    assert!(!dst.exists(), "the unattended copy never wrote");

    let (mut tx, mut rx, prompts) = auto_approve_channel().await.unwrap();
    let outcome = run_copy_with_spawn(
        crate::shell::registry(),
        "uh-9",
        src.to_str().unwrap(),
        Some(dst.to_str().unwrap()),
        &crate::host::HostId::Named("web01".to_string()),
        Some("sess-uh"),
        &sessions,
        false,
        &mut StreamClient::new(&mut tx, &mut rx),
        Box::new(|id| Box::pin(spawn_in_process_host(id))),
    )
    .await;
    assert_refused(outcome, &prompts, "remote copy").await;
    assert!(!dst.exists(), "the remote copy never wrote");
}

/// The `human` link from `route.rs` to `dispatch_files` to `run_edit_file`:
/// with `human = false` the same call that prompts for a human turn is
/// refused without a frame. Cutting either link makes this FAIL.
#[tokio::test]
async fn the_edit_file_route_carries_the_turns_human() {
    let (_home, dir) = remote_write_test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let file = dir.path().join("route-human.txt");
    std::fs::write(&file, "old-line\n").unwrap();

    let (mut daemon_tx, client_rx) = tokio::io::duplex(64 * 1024);
    let mut daemon_rx = tokio::io::BufReader::new(client_rx);
    let outcome = {
        let mut client = StreamClient::new(&mut daemon_tx, &mut daemon_rx);
        crate::daemon::executor::execute_tool_call(
            &crate::ai::PendingCall {
                id: "rh-1".to_string(),
                thought_signature: None,
                kind: crate::ai::CallKind::File(crate::ai::FileCall::EditFile {
                    path: file.to_str().unwrap().to_string(),
                    operation: "edit".to_string(),
                    old_string: Some("old-line".to_string()),
                    new_string: Some("new-line".to_string()),
                    content: None,
                    dest_path: None,
                    host: None,
                    sudo: Some(false),
                }),
            },
            &mut client,
            crate::daemon::executor::SessionCtx {
                session_id: Some("sess-rh"),
                sessions: &crate::daemon::session::SessionStore::default(),
                shells: crate::shell::registry(),
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: false,
            },
            &std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("the route must not error")
    };
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("an unattended edit_file is refused, got the outcome above");
    };
    assert!(
        text.contains("/approvals"),
        "the refusal names how to allow the gate: {text:?}"
    );
    assert!(
        std::fs::read_to_string(&file).unwrap().contains("old-line"),
        "the file is untouched"
    );
}
