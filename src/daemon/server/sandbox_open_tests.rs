//! The `/sandbox` daemon handler: the refusal gate, the user-owned open,
//! and the cloud-profile refusal. The sbx seam is `SandboxState`'s own
//! runner (`set_sbx_runner`), set to the ghost test-support fake.

use super::handle_sandbox_open;
use crate::daemon::server::shells::tests::{parse_response, spawn_in_process_host};
use crate::ipc::Response;
use crate::shell::{Owner, with_shells};

/// A HOME whose config declares `[sandbox]` with a `dev` profile, so
/// `config::current()` (uninstalled in tests: it re-reads the file per
/// call) sees the sandbox on and the profile configured.
fn home_with_dev_profile() -> (crate::TestHomeGuard, tempfile::TempDir) {
    let (guard, dir) = crate::test_home();
    let path = dir.path().join(".daemoneye/etc/config.toml");
    std::fs::write(&path, "[sandbox]\nenabled = true\n[sandbox.profile.dev]\n")
        .expect("write config");
    (guard, dir)
}

fn fake_sbx(
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
) -> (
    std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
    crate::daemon::executor::ghost_sandbox::test_support::CannedRuns,
) {
    let (runner, calls, canned) = crate::daemon::executor::ghost_sandbox::test_support::fake();
    sandboxes.set_sbx_runner(runner);
    (calls, canned)
}

#[tokio::test]
async fn a_sandbox_open_refuses_an_unknown_profile_with_no_sbx_call() {
    let (_guard, _home) = home_with_dev_profile();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (calls, _canned) = fake_sbx(&sandboxes);
    let reg = crate::shell::ShellRegistry::default();
    let mut tx: Vec<u8> = Vec::new();

    handle_sandbox_open(
        &mut tx,
        &sandboxes,
        &reg,
        "nope",
        None,
        |id, _s| async move { spawn_in_process_host(id).await },
    )
    .await
    .unwrap();

    match parse_response(&tx) {
        Response::Error(msg) => {
            let want = crate::daemon::executor::shell_sandbox::sandbox_shell_refusal(
                &crate::config::current().sandbox,
                "nope",
                None,
            )
            .expect("an unknown profile is refused");
            assert_eq!(msg, want, "the reply is the refusal, whole");
            assert!(want.contains("\"nope\""), "it names the profile: {want}");
        }
        other => panic!("expected an Error, got {other:?}"),
    }
    assert!(
        calls.lock().unwrap().is_empty(),
        "a refusal makes no sbx call: {:?}",
        calls.lock().unwrap()
    );
}

#[tokio::test]
async fn a_sandbox_open_refuses_a_cloud_profile() {
    let (_guard, home) = crate::test_home();
    let path = home.path().join(".daemoneye/etc/config.toml");
    std::fs::write(
        &path,
        "[sandbox]\nenabled = true\n[sandbox.profile.cloudy.cloud]\nttl = \"1h\"\nsize = \"micro\"\n",
    )
    .expect("write config");
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (calls, _canned) = fake_sbx(&sandboxes);
    let reg = crate::shell::ShellRegistry::default();
    let mut tx: Vec<u8> = Vec::new();

    handle_sandbox_open(
        &mut tx,
        &sandboxes,
        &reg,
        "cloudy",
        None,
        |id, _s| async move { spawn_in_process_host(id).await },
    )
    .await
    .unwrap();

    match parse_response(&tx) {
        Response::Error(msg) => {
            assert_eq!(
                msg,
                "sandbox unavailable: profile \"cloudy\" is a cloud profile, and sandbox shells run locally"
            );
        }
        other => panic!("expected an Error, got {other:?}"),
    }
    assert!(
        calls.lock().unwrap().is_empty(),
        "a refusal makes no sbx call: {:?}",
        calls.lock().unwrap()
    );
}

#[tokio::test]
async fn a_sandbox_open_opens_a_user_shell_in_the_profile() {
    let (_guard, _home) = home_with_dev_profile();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (_calls, canned) = fake_sbx(&sandboxes);
    crate::daemon::executor::ghost_sandbox::test_support::push_ready(&canned);
    canned
        .lock()
        .unwrap()
        .push(crate::daemon::executor::ghost_sandbox::test_support::ok_run(""));
    let reg = crate::shell::ShellRegistry::default();
    let mut tx: Vec<u8> = Vec::new();

    handle_sandbox_open(
        &mut tx,
        &sandboxes,
        &reg,
        "dev",
        None,
        |id, _s| async move { spawn_in_process_host(id).await },
    )
    .await
    .unwrap();

    let id = match parse_response(&tx) {
        Response::ShellOpened { id } => id,
        other => panic!("expected ShellOpened, got {other:?}"),
    };
    let (owner, sandbox, profile) = with_shells(&reg, |store| {
        let record = store.get(id.as_str()).expect("the shell registered");
        (
            record.owner.key(),
            record.sandbox.clone(),
            record.profile.clone(),
        )
    });
    assert_eq!(owner, Owner::User.key(), "the user owns the shell");
    let sandbox = sandbox.expect("a sandbox shell names its sandbox");
    assert!(
        sandbox.starts_with("de-shell-"),
        "the sandbox is a de-shell-* name: {sandbox}"
    );
    assert_eq!(
        profile.as_deref(),
        Some("dev"),
        "the record names the profile"
    );

    let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
        &sandboxes,
        &sandboxes.sbx_runner(),
        &sandbox,
    )
    .await;
}
