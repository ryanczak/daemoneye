//! `ensure_sandbox`, the run's teardown name and script staging for a
//! cloud profile, one with `cloud = { … }` (M45 phase 04b), against the fake runner and
//! the sbx v0.55.0 captures. A child module of `ghost_sandbox.rs`.

use super::test_support::{CreatedSet, enabled_sbx, fake, ok_run, push_ready, run};
use super::*;
use crate::config::SecretSource;
use crate::daemon::executor::sbx;
use futures_util::FutureExt;

const VERSION: &str = include_str!("../../../tests/fixtures/sbx/v0.55.0/version.txt");
const CLOUD_LS_EMPTY: &str =
    include_str!("../../../tests/fixtures/sbx/v0.55.0/cloud-ls-empty.json");

/// The two healthy cloud preflight answers: the version, then the listing.
fn push_cloud_ready(canned: &super::test_support::CannedRuns) {
    let mut queue = canned.lock().unwrap();
    queue.push(ok_run(VERSION));
    queue.push(ok_run(CLOUD_LS_EMPTY));
}

/// A cloud proxy profile with one allow host and a 30-minute ttl.
fn cloud_profile() -> crate::config::SandboxProfile {
    crate::config::SandboxProfile {
        cloud: Some(crate::config::CloudProfile {
            ttl: crate::config::ConfigDuration::from_secs(1800),
            size: crate::config::CloudSize::Micro,
            ..Default::default()
        }),
        network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
            allow: vec!["a.example".into()],
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn is_verb(argv: &[String], words: &[&str]) -> bool {
    argv.windows(words.len())
        .any(|w| w.iter().zip(words).all(|(a, b)| a == b))
}

#[tokio::test]
async fn cloud_profile_ghost_gets_a_cloud_sandbox() {
    let (_home, _dir) = crate::test_home();
    let session = "t-cloud-ensure";
    let name = sbx::sandbox_name(SandboxKind::CloudGhost, session);
    let _guard = CreatedSet::from_name(&name);
    let (runner, calls, canned) = fake();
    push_cloud_ready(&canned);
    let mut cfg = enabled_sbx();
    cfg.profile.insert("cloudy".into(), cloud_profile());

    let got = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &cfg,
        SandboxKind::Ghost,
        session,
        Some("cloudy"),
        None,
    )
    .await
    .expect("a valid cloud profile creates");

    assert_eq!(got, format!("de-cloud-{session}"));
    assert!(is_created(test_sandboxes(), &got));
    let calls = calls.lock().unwrap();
    assert!(
        !calls.iter().any(|a| is_verb(a, &["daemon", "status"])),
        "a cloud preflight never asks the local daemon: {calls:?}"
    );
    assert!(
        calls.contains(&sbx::cloud_ls_args()),
        "the cloud listing is the preflight's sign-in probe: {calls:?}"
    );
    let create = calls
        .iter()
        .find(|a| is_verb(a, &["create"]))
        .expect("the create runs");
    assert_eq!(&create[..2], ["--cloud", "create"], "{create:?}");
    assert!(
        is_verb(create, &["--allow-network", "a.example"]),
        "the allow host rides on the cloud create: {create:?}"
    );
    assert!(
        !calls.iter().any(|a| is_verb(a, &["policy", "allow"])),
        "cloud has no post-create policy command: {calls:?}"
    );
}

#[tokio::test]
async fn cloud_profile_with_a_bad_ttl_is_refused_before_any_sbx_call() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let mut cfg = enabled_sbx();
    cfg.profile.insert(
        "forever".into(),
        crate::config::SandboxProfile {
            cloud: Some(crate::config::CloudProfile {
                ttl: crate::config::ConfigDuration::from_secs(0),
                ..crate::config::CloudProfile::default()
            }),
            ..cloud_profile()
        },
    );

    let got = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &cfg,
        SandboxKind::Ghost,
        "t-cloud-bad-ttl",
        Some("forever"),
        None,
    )
    .await
    .expect_err("ttl none has no deadline, so the cloud create is refused");

    assert!(got.starts_with("sandbox unavailable:"), "{got}");
    assert!(got.contains("ttl"), "the reason names the key: {got}");
    assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
}

#[tokio::test]
async fn chat_sandbox_on_a_cloud_profile_is_refused() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let mut cfg = enabled_sbx();
    cfg.profile.insert("cloudy".into(), cloud_profile());

    let got = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &cfg,
        SandboxKind::Chat,
        "t-cloud-chat",
        Some("cloudy"),
        None,
    )
    .await
    .expect_err("chat sandboxes are local");

    assert!(got.starts_with("sandbox unavailable:"), "{got}");
    assert!(got.contains("cloudy") && got.contains("cloud"), "{got}");
    assert!(
        got.contains("chat sandboxes run locally"),
        "a chat keeps its own refusal: {got}"
    );
    assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
}

#[tokio::test]
async fn local_profile_ensure_is_unchanged() {
    let (_home, _dir) = crate::test_home();
    let session = "t-local-ensure";
    let name = sbx::sandbox_name(SandboxKind::Ghost, session);
    let _guard = CreatedSet::from_name(&name);
    let (runner, calls, canned) = fake();
    push_ready(&canned);
    let mut cfg = enabled_sbx();
    cfg.profile.insert(
        "near".into(),
        crate::config::SandboxProfile {
            network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
                allow: vec!["a.example".into(), "b.example".into()],
                ..Default::default()
            }),
            ..Default::default()
        },
    );

    let got = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &cfg,
        SandboxKind::Ghost,
        session,
        Some("near"),
        None,
    )
    .await
    .expect("a local proxy profile creates");

    assert_eq!(got, name);
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 6, "{calls:?}");
    assert_eq!(calls[0], sbx::version_args());
    assert_eq!(calls[1], sbx::daemon_status_args());
    assert_eq!(calls[2], sbx::ls_args());
    assert_eq!(&calls[3][..1], ["create"], "a local create has no --cloud");
    assert!(calls[3].iter().any(|a| a == "--pull"), "{:?}", calls[3]);
    assert_eq!(calls[4], sbx::policy_allow_args(&name, "a.example"));
    assert_eq!(calls[5], sbx::policy_allow_args(&name, "b.example"));
}

#[tokio::test]
async fn cloud_secrets_are_set_before_the_cloud_create() {
    let (_home, _dir) = crate::test_home();
    let session = "t-cloud-secrets";
    let name = sbx::sandbox_name(SandboxKind::CloudGhost, session);
    let _guard = CreatedSet::from_name(&name);
    let (runner, calls, canned) = fake();
    push_cloud_ready(&canned);
    let log = Arc::clone(&calls);
    let stdin_runner: crate::shell::SbxStdinRunner = Arc::new(move |argv: Vec<String>, _v| {
        log.lock().unwrap().push(argv);
        async { ok_run("") }.boxed()
    });
    *test_sandboxes().secret_runner.lock().unwrap() = Some(stdin_runner);
    let mut cfg = enabled_sbx();
    cfg.profile.insert(
        "cloudy".into(),
        crate::config::SandboxProfile {
            secrets: vec![crate::config::SandboxSecret {
                service: Some("github".into()),
                source: SecretSource::FromEnv("DE_04B_TEST_GH_TOKEN".into()),
                ..Default::default()
            }],
            ..cloud_profile()
        },
    );
    // A test-only variable, set under the HOME guard and removed right after.
    unsafe { std::env::set_var("DE_04B_TEST_GH_TOKEN", "dummy-cloud-value") };
    let result = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &cfg,
        SandboxKind::Ghost,
        session,
        Some("cloudy"),
        None,
    )
    .await;
    unsafe { std::env::remove_var("DE_04B_TEST_GH_TOKEN") };
    *test_sandboxes().secret_runner.lock().unwrap() = None;
    assert_eq!(result.expect("the set and the create succeed"), name);

    let calls = calls.lock().unwrap();
    let set_at = calls
        .iter()
        .position(|a| is_verb(a, &["secret", "set"]))
        .expect("the secret is set");
    let create_at = calls
        .iter()
        .position(|a| is_verb(a, &["create"]))
        .expect("the create runs");
    assert!(set_at < create_at, "the set precedes the create: {calls:?}");
    assert_eq!(
        &calls[set_at][..3],
        ["--cloud", "--no-input", "secret"],
        "{:?}",
        calls[set_at]
    );
    assert!(
        !calls[set_at].iter().any(|a| a == "dummy-cloud-value"),
        "the value is never in an argv"
    );
    assert_eq!(&calls[create_at][..2], ["--cloud", "create"]);
}

#[tokio::test]
async fn ghost_teardown_finds_the_cloud_name() {
    let (_home, _dir) = crate::test_home();
    let session = "t-cloud-teardown";
    let cloud = sbx::sandbox_name(SandboxKind::CloudGhost, session);
    let ghost = sbx::sandbox_name(SandboxKind::Ghost, session);
    let _guard = CreatedSet::from_name(&cloud);
    created().lock().unwrap().insert(cloud.clone());
    let (runner, calls, _canned) = fake();

    assert_eq!(run_sandbox_name(test_sandboxes(), session), cloud);
    teardown_ghost_sandbox(test_sandboxes(), &runner, session).await;
    let first = calls.lock().unwrap()[0].clone();
    assert_eq!(first, sbx::rm_args(std::slice::from_ref(&cloud)));
    assert_eq!(&first[..2], ["--cloud", "rm"], "{first:?}");
    assert!(
        !is_created(test_sandboxes(), &cloud),
        "the name is forgotten"
    );

    // Nothing created: the run's local name, as before cloud sandboxes.
    assert_eq!(run_sandbox_name(test_sandboxes(), session), ghost);
    calls.lock().unwrap().clear();
    teardown_ghost_sandbox(test_sandboxes(), &runner, session).await;
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::rm_args(std::slice::from_ref(&ghost))],
        "a local teardown is one rm and no secret call"
    );
}

#[tokio::test]
async fn cloud_stage_chmods_after_the_copy() {
    let cloud = sbx::sandbox_name(SandboxKind::CloudGhost, "t-cloud-stage");
    let (runner, calls, _canned) = fake();
    stage_script(&runner, &cloud, "check.sh", "/h/check.sh")
        .await
        .expect("the copy and the chmod succeed");
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            sbx::stage_cp_args("/h/check.sh", &cloud, "/de/scripts/check.sh"),
            sbx::exec_args(&cloud, &["chmod", "700", "/de/scripts/check.sh"]),
        ]
    );
    assert_eq!(&calls.lock().unwrap()[1][..2], ["--cloud", "exec"]);

    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(""));
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "chmod: permission denied"));
    let err = stage_script(&runner, &cloud, "check.sh", "/h/check.sh")
        .await
        .expect_err("a failed chmod fails the staging");
    assert!(
        err.starts_with("sandbox staging failed for `check.sh`"),
        "{err}"
    );

    let local = sbx::sandbox_name(SandboxKind::Ghost, "t-local-stage");
    let (runner, calls, _canned) = fake();
    stage_script(&runner, &local, "check.sh", "/h/check.sh")
        .await
        .expect("a local copy keeps its mode");
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::stage_cp_args(
            "/h/check.sh",
            &local,
            "/de/scripts/check.sh"
        )],
        "a local stage is one cp"
    );
}

use crate::daemon::executor::sbx_cloud_ledger as ledger;
use crate::daemon::executor::sbx_lifecycle::Teardown;

#[tokio::test]
async fn cloud_ensure_records_the_name_even_when_create_fails() {
    let (_home, _dir) = crate::test_home();
    let session = "t-cloud-ledger-fail";
    let name = sbx::sandbox_name(SandboxKind::CloudGhost, session);
    let _guard = CreatedSet::from_name(&name);
    let (runner, calls, canned) = fake();
    push_cloud_ready(&canned);
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "create failed: quota"));
    let mut cfg = enabled_sbx();
    cfg.profile.insert("cloudy".into(), cloud_profile());

    let got = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &cfg,
        SandboxKind::Ghost,
        session,
        Some("cloudy"),
        None,
    )
    .await
    .expect_err("the canned create fails");

    assert!(got.starts_with("sandbox unavailable:"), "{got}");
    assert!(
        calls
            .lock()
            .unwrap()
            .iter()
            .any(|a| is_verb(a, &["create"])),
        "the create ran"
    );
    assert_eq!(
        ledger::names(),
        vec![name.clone()],
        "the name stays in the ledger for the sweep"
    );
    assert!(!is_created(test_sandboxes(), &name));
}

#[tokio::test]
async fn local_ensure_records_nothing() {
    let (_home, _dir) = crate::test_home();
    let session = "t-local-ledger";
    let name = sbx::sandbox_name(SandboxKind::Ghost, session);
    let _guard = CreatedSet::from_name(&name);
    let (runner, _calls, canned) = fake();
    push_ready(&canned);

    let got = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &enabled_sbx(),
        SandboxKind::Ghost,
        session,
        None,
        None,
    )
    .await
    .expect("a local create succeeds");

    assert_eq!(got, name);
    assert!(ledger::names().is_empty());
    assert!(
        !crate::config::var_run_dir()
            .join("sbx-cloud-sandboxes")
            .exists(),
        "a local sandbox never writes the ledger"
    );
    test_sandboxes().memory.lock().unwrap().remove(&name);
}

#[tokio::test]
async fn cloud_teardown_forgets_only_when_removed() {
    let (_home, _dir) = crate::test_home();
    let name = sbx::sandbox_name(SandboxKind::CloudGhost, "t-cloud-ledger-rm");
    let _guard = CreatedSet::from_name(&name);
    ledger::record(&name);

    // rm fails, stop succeeds: StoppedOnly keeps the name.
    let (runner, _calls, canned) = fake();
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "error: keychain locked"));
    canned.lock().unwrap().push(ok_run(""));
    let got = forget_and_teardown(test_sandboxes(), &runner, &name).await;
    assert!(matches!(got, Teardown::StoppedOnly { .. }), "{got:?}");
    assert_eq!(ledger::names(), vec![name.clone()], "kept for the sweep");

    // Both fail: Failed keeps it too.
    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(run(Some(1), "", "rm: boom"));
    canned.lock().unwrap().push(run(Some(1), "", "stop: boom"));
    let got = forget_and_teardown(test_sandboxes(), &runner, &name).await;
    assert!(matches!(got, Teardown::Failed { .. }), "{got:?}");
    assert_eq!(ledger::names(), vec![name.clone()]);

    // Removed forgets it.
    let (runner, _calls, _canned) = fake();
    let got = forget_and_teardown(test_sandboxes(), &runner, &name).await;
    assert_eq!(got, Teardown::Removed);
    assert!(ledger::names().is_empty(), "{:?}", ledger::names());
}

#[tokio::test]
async fn a_cloud_profile_is_refused_for_a_sandbox_run() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let mut cfg = enabled_sbx();
    cfg.profile.insert("cloudy".into(), cloud_profile());

    let got = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &cfg,
        SandboxKind::Run,
        "t-cloud-run",
        Some("cloudy"),
        None,
    )
    .await
    .expect_err("sandbox runs are local");

    assert_eq!(
        got,
        "sandbox unavailable: profile \"cloudy\" is a cloud profile (it has a `cloud = { … }` table), and sandbox runs are local"
    );
    assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
}

#[tokio::test]
async fn a_cloud_profile_is_refused_for_a_shell_sandbox() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let mut cfg = enabled_sbx();
    cfg.profile.insert("cloudy".into(), cloud_profile());

    let got = ensure_sandbox(
        test_sandboxes(),
        &runner,
        &cfg,
        SandboxKind::Shell,
        "t-cloud-shell",
        Some("cloudy"),
        None,
    )
    .await
    .expect_err("sandbox shells run locally");

    assert!(
        got.contains("sandbox shells run locally"),
        "the refusal says shells are local: {got}"
    );
    assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
}
