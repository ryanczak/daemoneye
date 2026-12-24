use super::*;

use crate::daemon::executor::ghost_sandbox::test_support::push_ready;
use crate::shell::sbx::CreateShape;
use futures_util::FutureExt;
use std::sync::Arc;
use std::sync::Mutex;

type CannedRuns = Arc<Mutex<Vec<VmRun>>>;

fn fake_runner(canned: CannedRuns, calls: Arc<Mutex<Vec<Vec<String>>>>) -> SbxRunner {
    Arc::new(move |argv: Vec<String>| {
        calls.lock().unwrap().push(argv.clone());
        let mut queue = canned.lock().unwrap();
        let run = if queue.is_empty() {
            queue.last().cloned().unwrap_or_else(|| VmRun {
                code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        } else {
            queue.remove(0)
        };
        async move { run }.boxed()
    })
}

/// A runner plus the handles a test reads: every argv in order, and the
/// FIFO queue of runs the fake hands back (a drained queue answers
/// `Some(0)` with empty output, so late teardowns succeed by default).
fn fake() -> (SbxRunner, Arc<Mutex<Vec<Vec<String>>>>, CannedRuns) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let canned: CannedRuns = Arc::new(Mutex::new(Vec::new()));
    let runner = fake_runner(Arc::clone(&canned), Arc::clone(&calls));
    (runner, calls, canned)
}

fn run(code: Option<i32>, stdout: &str, stderr: &str) -> VmRun {
    VmRun {
        code,
        stdout: stdout.to_string(),
        stderr: stderr.to_string(),
    }
}

fn ok_run(stdout: &str) -> VmRun {
    run(Some(0), stdout, "")
}

fn ok_daemon_running() -> VmRun {
    ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"
    ))
}

fn ok_daemon_stopped() -> VmRun {
    ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/daemon-status-stopped.json"
    ))
}

fn default_config() -> crate::config::SandboxConfig {
    crate::config::SandboxConfig::default()
}

/// A fake whose first call (the create) fails with the given stderr;
/// later calls (teardowns) succeed by default.
fn fake_failing_create() -> (SbxRunner, Arc<Mutex<Vec<Vec<String>>>>, CannedRuns) {
    let (runner, calls, canned) = fake();
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "create failed: no such image"));
    (runner, calls, canned)
}

fn proxy_profile(allow: &[&str]) -> crate::config::SandboxProfile {
    crate::config::SandboxProfile {
        network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
            allow: allow.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn profiled_config(
    profile: &str,
    p: crate::config::SandboxProfile,
) -> crate::config::SandboxConfig {
    let mut cfg = default_config();
    cfg.profile.insert(profile.to_string(), p);
    cfg
}

#[tokio::test]
async fn read_egress_parses_a_successful_log() {
    let sandbox = "de-ghost-r1";
    let log = format!(
        r#"{{"blocked_hosts": [], "allowed_hosts": [
            {{"host": "github.com:443", "vm_name": "{sandbox}", "count_since": 1}}
        ]}}"#
    );
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(&log));

    let got = read_egress(&runner, sandbox).await;

    assert_eq!(
        got,
        Some(sbx::EgressAudit {
            allowed: vec![sbx::EgressEntry {
                host: "github.com:443".to_string(),
                vm_name: sandbox.to_string(),
                count_since: 1,
            }],
            blocked: Vec::new(),
        }),
        "the one-entry log parses to that entry"
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::policy_log_args(sandbox)],
        "exactly one `policy log <name> --json` call"
    );
}

#[tokio::test]
async fn read_egress_is_none_on_failure() {
    let (runner, calls, canned) = fake();
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "error: daemon gone"));
    let got = read_egress(&runner, "de-ghost-r1").await;
    assert_eq!(
        got, None,
        "a failed sbx run is None, never an error for the caller"
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::policy_log_args("de-ghost-r1")]
    );

    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("garbage"));
    let got = read_egress(&runner, "de-ghost-r1").await;
    assert_eq!(
        got, None,
        "unrecognised output is None, never an error for the caller"
    );
}

#[test]
fn the_builtin_chat_profile_allows_its_hosts() {
    let cfg = crate::config::SandboxConfig::default();
    let profile = profile_for(&cfg, Some("chat"));
    assert!(
        matches!(profile.network, crate::config::SandboxNetwork::Proxy(_)),
        "with no [sandbox.profile.chat], the built-in reaches the network through the proxy"
    );
    let crate::config::SandboxNetwork::Proxy(rules) = &profile.network else {
        panic!("the built-in profile is a proxy profile");
    };
    assert_eq!(
        rules.allow,
        crate::config::BUILTIN_CHAT_ALLOW
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
        "the allow list is exactly the five built-in hosts, in order: {:?}",
        rules.allow
    );
    assert!(rules.deny.is_empty(), "deny stays empty: {:?}", rules.deny);
    let plan = crate::shell::sbx::network_plan(&profile).expect("the plan builds");
    let crate::shell::sbx::NetworkPlan::Proxy { allow, deny } = plan else {
        panic!("a proxy profile plans a proxy network");
    };
    assert_eq!(
        allow,
        crate::config::BUILTIN_CHAT_ALLOW
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
        "sbx's network plan carries the same allow list: {allow:?}"
    );
    assert!(deny.is_empty(), "the plan denies nothing: {deny:?}");
    assert_eq!(
        profile_for(&cfg, Some("other")).network,
        crate::config::SandboxNetwork::None,
        "an undefined other name is still the default profile"
    );
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile
        .insert("chat".to_string(), crate::config::SandboxProfile::default());
    assert_eq!(
        profile_for(&cfg, Some("chat")).network,
        crate::config::SandboxNetwork::None,
        "a defined [sandbox.profile.chat] replaces the built-in whole"
    );
}

#[test]
fn profile_for_defaults_to_no_egress() {
    let cfg = default_config();
    assert_eq!(
        profile_for(&cfg, None).network,
        crate::config::SandboxNetwork::None
    );
    assert_eq!(
        profile_for(&cfg, Some("researcher")).network,
        crate::config::SandboxNetwork::None,
        "an unconfigured name must not acquire egress"
    );

    let cfg = profiled_config("researcher", proxy_profile(&["a.example"]));
    let p = profile_for(&cfg, Some("researcher"));
    assert_eq!(
        p.network,
        crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
            allow: vec!["a.example".to_string()],
            deny: Vec::new(),
        })
    );
}

#[tokio::test]
async fn preflight_accepts_the_measured_outputs() {
    let (runner, calls, canned) = fake();
    push_ready(&canned);

    let got = preflight(&runner).await;

    assert_eq!(got, Ok("v0.54.1".to_string()));
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            sbx::version_args(),
            sbx::daemon_status_args(),
            sbx::ls_args()
        ],
        "preflight must run the version probe, the daemon probe, then the list probe"
    );
}

#[tokio::test]
async fn startup_preflight_warning_is_silent_when_sbx_is_ready() {
    let (runner, _calls, canned) = fake();
    push_ready(&canned);

    let got = startup_preflight_warning(&runner).await;

    assert_eq!(got, None);
}

#[tokio::test]
async fn startup_preflight_warning_names_a_stopped_daemon() {
    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/version.txt"
    )));
    canned.lock().unwrap().push(ok_daemon_stopped());

    let got = startup_preflight_warning(&runner).await;

    let text = got.expect("the stopped daemon is a warning");
    assert!(
        text.contains("not running"),
        "the warning names the daemon: {text}"
    );
}

#[tokio::test]
async fn preflight_reports_a_spawn_failure() {
    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/version.txt"
    )));
    canned
        .lock()
        .unwrap()
        .push(run(None, "", "spawning sbx: No such file"));

    let got = preflight(&runner).await;

    assert_eq!(
        got,
        Err(SbxUnavailable::SpawnFailed {
            detail: "spawning sbx: No such file".to_string()
        })
    );
}

#[tokio::test]
async fn preflight_reports_a_daemon_spawn_failure() {
    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/version.txt"
    )));
    canned.lock().unwrap().push(run(None, "", "timed out"));

    let got = preflight(&runner).await;

    assert_eq!(
        got,
        Err(SbxUnavailable::SpawnFailed {
            detail: "timed out".to_string()
        }),
        "the daemon probe's spawn failure must surface too"
    );
}

#[tokio::test]
async fn preflight_reports_a_locked_keychain() {
    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/version.txt"
    )));
    canned.lock().unwrap().push(run(
        Some(0),
        include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"),
        "WARN: failed to list stored credentials … the OS keychain is locked\n",
    ));

    let got = preflight(&runner).await;

    assert_eq!(got, Err(SbxUnavailable::KeychainLocked));
}

#[tokio::test]
async fn preflight_does_not_list_when_the_daemon_is_stopped() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/version.txt"
    )));
    canned.lock().unwrap().push(ok_daemon_stopped());

    let got = preflight(&runner).await;

    assert_eq!(
        got,
        Err(SbxUnavailable::DaemonNotRunning {
            detail: "stopped".to_string()
        })
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::version_args(), sbx::daemon_status_args()],
        "the list probe must not run: it would start the stopped daemon"
    );
}

#[tokio::test]
async fn preflight_lists_after_a_ready_daemon() {
    let (runner, calls, canned) = fake();
    push_ready(&canned);

    let got = preflight(&runner).await;

    assert_eq!(got, Ok("v0.54.1".to_string()));
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            sbx::version_args(),
            sbx::daemon_status_args(),
            sbx::ls_args(),
        ],
        "the list probe runs third, after version and daemon classified Ok"
    );
}

#[tokio::test]
async fn preflight_reports_a_signed_out_sbx() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/version.txt"
    )));
    canned.lock().unwrap().push(ok_daemon_running());
    canned.lock().unwrap().push(run(
        Some(1),
        "",
        include_str!("../../../tests/fixtures/sbx/v0.54.1/not-signed-in-stderr.txt"),
    ));

    let got = preflight(&runner).await;

    assert_eq!(got, Err(SbxUnavailable::NotAuthenticated));
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            sbx::version_args(),
            sbx::daemon_status_args(),
            sbx::ls_args(),
        ],
        "the signed-out error only shows on the list probe"
    );
    assert!(
        sbx::describe_unavailable(&SbxUnavailable::NotAuthenticated).contains("sbx login"),
        "the message names the fix"
    );
}

#[tokio::test]
async fn create_sandbox_runs_create_with_limits_and_no_egress() {
    let (runner, calls, _canned) = fake();
    let cfg = default_config();
    let kits = std::path::Path::new("/nonexistent-kits");

    let got = create_sandbox(&runner, &cfg, None, SandboxKind::Ghost, "r1", kits, None)
        .await
        .expect("the default profile is network none");

    assert_eq!(got, "de-ghost-r1");
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::create_args(
            "de-ghost-r1",
            &NetworkPlan::None,
            &CreateShape::Local {
                memory: "1g".to_string(),
                cpus: 2.0,
            },
            "shell",
            &["daemoneye".to_string()],
            &Default::default(),
        )],
        "a network-none profile needs no follow-up policy calls"
    );
}

#[tokio::test]
async fn a_workload_override_replaces_only_the_positional() {
    let (_home, _dir) = crate::test_home();
    let profile = crate::config::SandboxProfile {
        kit: "ghost-kit".to_string(),
        mixins: vec!["extra-kit".to_string()],
        network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
            allow: vec!["a.example".to_string()],
            ..Default::default()
        }),
        ..Default::default()
    };
    let cfg = profiled_config("researcher", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("")); // the create succeeds

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        Some("codex"),
    )
    .await
    .expect("an agent workload creates as the profile would");

    assert_eq!(got, "de-ghost-r1");
    let create = calls.lock().unwrap()[0].clone();
    assert_eq!(
        create.last().map(String::as_str),
        Some("codex"),
        "the agent is the create's positional workload: {create:?}"
    );
    assert!(
        create.iter().any(|a| a == "daemoneye"),
        "the daemon mixin is still present: {create:?}"
    );
    assert!(
        create.iter().any(|a| a == "extra-kit"),
        "the profile's mixins are still present: {create:?}"
    );
    assert!(
        calls
            .lock()
            .unwrap()
            .iter()
            .skip(1)
            .any(|a| a.contains(&"a.example".to_string())),
        "the profile's allow list is applied after the create: {:?}",
        calls.lock().unwrap()
    );

    calls.lock().unwrap().clear();
    canned.lock().unwrap().push(ok_run("")); // the create succeeds
    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect("the profile's own kit creates as before");

    assert_eq!(got, "de-ghost-r1");
    let create = calls.lock().unwrap()[0].clone();
    assert_eq!(
        create.last().map(String::as_str),
        Some("ghost-kit"),
        "None keeps the profile's kit as the workload: {create:?}"
    );
}

#[tokio::test]
async fn create_sandbox_passes_each_mount_as_a_workspace_after_the_workload() {
    let (_home, _dir) = crate::test_home();
    let host_ro = tempfile::tempdir().expect("a temp host directory outside any HOME");
    let host_rw = tempfile::tempdir().expect("a second temp host directory");
    let profile = crate::config::SandboxProfile {
        mounts: vec![
            crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: host_ro.path().display().to_string(),
                path: "/mnt/ro".to_string(),
            },
            crate::config::sandbox_mount::SandboxMount {
                writable: true,
                host: host_rw.path().display().to_string(),
                path: "/mnt/rw".to_string(),
            },
        ],
        ..Default::default()
    };
    let cfg = profiled_config("researcher", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, _canned) = fake();

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect("a mount of a real tempdir succeeds");

    assert_eq!(got, "de-ghost-r1");
    let argv = &calls.lock().unwrap()[0];
    assert!(
        !argv.iter().any(|a| a == "--mount"),
        "a mount is a positional workspace, never a `--mount` flag: {argv:?}"
    );
    let mut expected = sbx::create_args(
        "de-ghost-r1",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    // The workload is the argv's last element, and workspaces follow
    // it: the scratch primary first, then the profile's mounts.
    let primary = workspace_dir("de-ghost-r1");
    expected.push(primary.display().to_string());
    expected.push(format!("{}:/mnt/ro:ro", host_ro.path().display()));
    expected.push(format!("{}:/mnt/rw", host_rw.path().display()));
    assert_eq!(
        argv, &expected,
        "the workspaces follow the workload: {argv:?}"
    );
    let meta = std::fs::metadata(&primary).expect("the scratch primary exists");
    assert!(meta.is_dir(), "the scratch primary is a directory");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        meta.permissions().mode() & 0o777,
        0o700,
        "the scratch primary is 0700: {:o}",
        meta.permissions().mode()
    );
}

#[tokio::test]
async fn create_sandbox_without_mounts_makes_no_workspace() {
    let (_home, _dir) = crate::test_home();
    let cfg = default_config();
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, _canned) = fake();

    create_sandbox(&runner, &cfg, None, SandboxKind::Ghost, "r1", kits, None)
        .await
        .expect("a profile without mounts creates as before");

    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::create_args(
            "de-ghost-r1",
            &NetworkPlan::None,
            &CreateShape::Local {
                memory: "1g".to_string(),
                cpus: 2.0,
            },
            "shell",
            &["daemoneye".to_string()],
            &Default::default(),
        )],
        "no mount: today's argv exactly, no workspace argument"
    );
    assert!(
        !workspace_root().exists(),
        "no mounts: no workspace directory and no root"
    );
}

#[tokio::test]
async fn create_sandbox_removes_the_workspace_when_the_create_fails() {
    let (_home, _dir) = crate::test_home();
    let host = tempfile::tempdir().expect("a temp host directory outside any HOME");
    let profile = crate::config::SandboxProfile {
        mounts: vec![crate::config::sandbox_mount::SandboxMount {
            writable: false,
            host: host.path().display().to_string(),
            path: "/mnt/data".to_string(),
        }],
        ..Default::default()
    };
    let cfg = profiled_config("researcher", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, _canned) = fake_failing_create();

    let err = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect_err("a failing create is an Err");

    assert!(
        err.to_string().contains("creating sandbox"),
        "the create failure is reported: {err}"
    );
    assert!(
        !workspace_dir("de-ghost-r1").exists(),
        "the scratch primary is removed after a failed create"
    );
    assert_eq!(calls.lock().unwrap().len(), 1, "only the create ran");
}

#[tokio::test]
async fn create_sandbox_expands_a_tilde_mount_against_home() {
    let (_guard, home) = crate::test_home();
    std::fs::create_dir_all(home.path().join("etc")).expect("create $HOME/etc");
    std::fs::create_dir_all(home.path().join(".daemoneye/etc"))
        .expect("create $HOME/.daemoneye/etc");
    let profile = crate::config::SandboxProfile {
        mounts: vec![crate::config::sandbox_mount::SandboxMount {
            writable: false,
            host: "~/etc".to_string(),
            path: "/mnt/etc".to_string(),
        }],
        ..Default::default()
    };
    let cfg = profiled_config("researcher", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, _canned) = fake();

    create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect("a `~/etc` mount of a real directory succeeds");

    let argv = &calls.lock().unwrap()[0];
    let canonical_home = home.path().canonicalize().expect("a canonical temp HOME");
    let expected = format!("{}:/mnt/etc:ro", canonical_home.join("etc").display());
    assert!(
        argv.contains(&expected),
        "the workspace spec binds `$HOME/etc`, canonicalized: {argv:?}"
    );
    assert!(
        !argv.iter().any(|a| a.contains(".daemoneye/etc")),
        "no argument binds anything under `.daemoneye/etc`: {argv:?}"
    );
}

#[tokio::test]
async fn create_sandbox_refuses_sbx_state_under_home() {
    let (_guard, home) = crate::test_home();
    let sbx_dir = home.path().join(".sbx");
    std::fs::create_dir_all(&sbx_dir).expect("create $HOME/.sbx");
    let profile = crate::config::SandboxProfile {
        mounts: vec![crate::config::sandbox_mount::SandboxMount {
            writable: false,
            host: sbx_dir.display().to_string(),
            path: "/mnt/sbx".to_string(),
        }],
        ..Default::default()
    };
    let cfg = profiled_config("researcher", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, _canned) = fake();

    let err = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect_err("a mount of sbx's own state is refused");

    assert!(
        err.to_string().contains(".sbx"),
        "the refusal names `.sbx`: {err}"
    );
    assert!(
        calls.lock().unwrap().is_empty(),
        "a refused mount makes no sbx call at all"
    );
}

#[tokio::test]
async fn create_sandbox_refuses_a_refused_mount_before_any_sbx_call() {
    // A temp HOME: were the refusal to regress, the create would make
    // its scratch workspace under `HOME`.
    let (_home, _dir) = crate::test_home();
    let profile = crate::config::SandboxProfile {
        mounts: vec![crate::config::sandbox_mount::SandboxMount {
            writable: false,
            host: "/".to_string(),
            path: "/mnt/root".to_string(),
        }],
        ..Default::default()
    };
    let cfg = profiled_config("researcher", profile);
    let (runner, calls, _canned) = fake();
    let kits = std::path::Path::new("/nonexistent-kits");

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect_err("a `/` mount must refuse");

    assert!(
        got.to_string().contains('/'),
        "the refusal names the refused path: {got}"
    );
    assert!(
        calls.lock().unwrap().is_empty(),
        "no sbx call runs before the refusal: {:?}",
        calls.lock().unwrap()
    );
}

#[tokio::test]
async fn teardown_sandbox_removes_the_workspace() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, canned) = fake();
    let name = "de-ghost-r1";
    let dir = workspace_dir(name);
    std::fs::create_dir_all(&dir).expect("create the scratch primary");
    std::fs::write(dir.join("marker"), "x").expect("a file inside the primary");

    let got = teardown_sandbox(&runner, name).await;
    assert_eq!(
        got,
        Teardown::Removed,
        "a successful rm removes the sandbox"
    );
    assert!(
        !dir.exists(),
        "the scratch primary is gone after a successful teardown"
    );

    let second = "de-ghost-r2";
    let second_dir = workspace_dir(second);
    std::fs::create_dir_all(&second_dir).expect("create the second primary");
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "rm failed: sandbox is running"));
    canned.lock().unwrap().push(run(Some(0), "", ""));

    let got = teardown_sandbox(&runner, second).await;
    assert!(
        matches!(got, Teardown::StoppedOnly { .. }),
        "a failed rm with a successful stop leaves the sandbox stopped: {got:?}"
    );
    assert!(
        second_dir.exists(),
        "a stopped-only sandbox keeps its scratch primary for the next sweep"
    );
    assert_eq!(calls.lock().unwrap().len(), 3, "rm, rm, stop");
}

#[test]
fn sweep_orphaned_workspaces_keeps_live_and_removes_the_rest() {
    let root = tempfile::tempdir().expect("a temp workspace root");
    let root = root.path();
    for name in ["de-ghost-a", "de-ghost-b", "notours"] {
        std::fs::create_dir_all(root.join(name)).expect("create the workspace directory");
    }
    std::fs::write(root.join("de-file"), "x").expect("a regular file");

    let got = sweep_orphaned_workspaces(root, &["de-ghost-a".to_string()]);
    assert_eq!(got, vec!["de-ghost-b".to_string()]);
    assert!(root.join("de-ghost-a").exists(), "the live workspace stays");
    assert!(!root.join("de-ghost-b").exists(), "the orphan goes");
    assert!(root.join("notours").exists(), "a non-`de-` name stays");
    assert!(
        root.join("de-file").is_file(),
        "a regular file is never removed"
    );
    assert_eq!(
        sweep_orphaned_workspaces(&root.join("missing"), &[]),
        Vec::<String>::new(),
        "a missing root removes nothing"
    );
}

#[test]
fn resolve_mounts_refuses_a_missing_host_and_a_cloud_profile() {
    let missing = crate::config::SandboxProfile {
        mounts: vec![crate::config::sandbox_mount::SandboxMount {
            writable: false,
            host: "/nonexistent-mount-host-xyz".to_string(),
            path: "/mnt/x".to_string(),
        }],
        ..Default::default()
    };
    let home = std::path::Path::new("/home/u");
    let got = resolve_mounts(&missing, home).expect_err("a missing host refuses");
    assert!(
        got.contains("/nonexistent-mount-host-xyz") && got.contains("does not exist"),
        "the refusal names the missing path: {got}"
    );

    let cloud = crate::config::SandboxProfile {
        mounts: vec![crate::config::sandbox_mount::SandboxMount {
            writable: false,
            host: "/srv/x".to_string(),
            path: "/mnt/x".to_string(),
        }],
        cloud: Some(crate::config::CloudProfile::default()),
        ..Default::default()
    };
    let got = resolve_mounts(&cloud, home).expect_err("a cloud profile with a mount refuses");
    assert!(
        got.contains("a cloud sandbox has no host mounts"),
        "the refusal names the cloud rule: {got}"
    );
}

#[tokio::test]
async fn create_sandbox_applies_each_allow_after_create() {
    let (runner, calls, _canned) = fake();
    let cfg = profiled_config("researcher", proxy_profile(&["a.example", "b.example"]));
    let kits = std::path::Path::new("/nonexistent-kits");

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect("both allows succeed");

    assert_eq!(got, "de-ghost-r1");
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            sbx::create_args(
                "de-ghost-r1",
                &NetworkPlan::Proxy {
                    allow: vec!["a.example".to_string(), "b.example".to_string()],
                    deny: Vec::new(),
                },
                &CreateShape::Local {
                    memory: "1g".to_string(),
                    cpus: 2.0,
                },
                "shell",
                &["daemoneye".to_string()],
                &Default::default(),
            ),
            sbx::policy_allow_args("de-ghost-r1", "a.example"),
            sbx::policy_allow_args("de-ghost-r1", "b.example"),
        ],
        "create first, then each allow in the profile's order"
    );
}

#[tokio::test]
async fn create_sandbox_tears_down_when_an_allow_fails() {
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("")); // create succeeds
    canned.lock().unwrap().push(run(Some(1), "", "boom")); // the first allow fails
    let cfg = profiled_config("researcher", proxy_profile(&["a.example", "b.example"]));

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await;

    let err = got.expect_err("a failed allow must not hand back the sandbox");
    let msg = err.to_string();
    assert!(
        msg.contains("a.example"),
        "the error must name the host that failed: {msg}"
    );
    assert!(
        msg.contains("boom"),
        "the error must carry sbx's detail: {msg}"
    );
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 3, "create, the failed allow, then the rm");
    assert_eq!(
        calls[2],
        sbx::rm_args(&["de-ghost-r1".to_string()]),
        "a half-configured sandbox must be torn down, never handed back"
    );
}

#[tokio::test]
async fn create_sandbox_rejects_an_invalid_profile_without_running_sbx() {
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, _canned) = fake();
    let cfg = profiled_config(
        "researcher",
        crate::config::SandboxProfile {
            cloud: Some(crate::config::CloudProfile {
                ttl: crate::config::ConfigDuration::from_secs(0),
                ..Default::default()
            }),
            ..Default::default()
        },
    );

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await;

    assert!(got.is_err(), "a zero cloud ttl must be an Err");
    assert!(
        calls.lock().unwrap().is_empty(),
        "a rejected profile must never reach sbx"
    );
}

#[tokio::test]
async fn create_sandbox_reports_a_failed_create() {
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(run(Some(1), "", "boom"));

    let got = create_sandbox(
        &runner,
        &default_config(),
        None,
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await;

    let err = got.expect_err("a failed create must be an Err");
    assert!(
        err.to_string().contains("boom"),
        "the error must carry sbx's stderr: {err}"
    );
    assert_eq!(
        calls.lock().unwrap().len(),
        1,
        "a failed create must not run any follow-up call"
    );
}

#[tokio::test]
async fn teardown_removes_or_treats_not_found_as_removed() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(""));

    assert_eq!(
        teardown_sandbox(&runner, "de-ghost-r1").await,
        Teardown::Removed
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::rm_args(&["de-ghost-r1".to_string()])],
        "a clean rm needs no stop"
    );

    calls.lock().unwrap().clear();
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "error: sandbox 'de-ghost-r1' not found"));
    assert_eq!(
        teardown_sandbox(&runner, "de-ghost-r1").await,
        Teardown::Removed,
        "already gone is removed"
    );
    assert_eq!(
        calls.lock().unwrap().len(),
        1,
        "a not-found rm must not fall back to stop"
    );
}

#[tokio::test]
async fn teardown_falls_back_to_stop_when_rm_fails() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(run(
        Some(1),
        "",
        "error: rm de-ghost-r1: snapshot associated scoped secrets: … the OS keychain is locked …",
    ));
    canned.lock().unwrap().push(ok_run(""));

    let got = teardown_sandbox(&runner, "de-ghost-r1").await;

    assert_eq!(
            got,
            Teardown::StoppedOnly {
                rm_error: "error: rm de-ghost-r1: snapshot associated scoped secrets: … the OS keychain is locked …".to_string()
            },
            "the locked keychain stops the VM; removal is the next sweep's job"
        );
    assert!(
        matches!(&got, Teardown::StoppedOnly { rm_error } if rm_error.contains("keychain")),
        "the rm detail is carried for the operator: {got:?}"
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            sbx::rm_args(&["de-ghost-r1".to_string()]),
            sbx::stop_args(&["de-ghost-r1".to_string()]),
        ],
        "the stop fallback must actually run"
    );
}

#[tokio::test]
async fn teardown_reports_when_rm_and_stop_both_fail() {
    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(run(Some(1), "", "rm-boom"));
    canned.lock().unwrap().push(run(Some(1), "", "stop-boom"));

    let got = teardown_sandbox(&runner, "de-ghost-r1").await;

    assert_eq!(
        got,
        Teardown::Failed {
            error: "rm: rm-boom ; stop: stop-boom".to_string()
        }
    );
}

#[tokio::test]
async fn sweep_removes_only_stale_daemon_sandboxes() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(
            r#"{"sandboxes":[{"name":"de-ghost-a","status":"running"},{"name":"de-ghost-b","status":"running"},{"name":"de-probe-a","status":"running"},{"name":"claude-x","status":"stopped"}]}"#,
        ));

    let report = sweep_daemon_sandboxes(&runner, &["de-ghost-b".to_string()]).await;

    assert_eq!(report.removed, vec!["de-ghost-a".to_string()]);
    assert!(report.stopped.is_empty());
    assert!(report.failed.is_empty());
    assert_eq!(report.list_error, None);
    for argv in calls.lock().unwrap().iter() {
        for name in ["de-probe-a", "claude-x", "de-ghost-b"] {
            assert!(
                !argv.iter().any(|a| a.contains(name)),
                "the sweep must never touch {name}: argv {argv:?}"
            );
        }
    }
}

#[tokio::test]
async fn sweep_reports_an_unreadable_listing() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(run(Some(1), "", "ls-boom"));

    let report = sweep_daemon_sandboxes(&runner, &[]).await;

    assert_eq!(report.list_error, Some("ls-boom".to_string()));
    assert!(report.removed.is_empty() && report.stopped.is_empty() && report.failed.is_empty());
    assert_eq!(
        calls.lock().unwrap().len(),
        1,
        "a failed listing must not be followed by any teardown call"
    );
}

#[tokio::test]
async fn sweep_reports_an_unparsable_listing() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("No sandboxes found."));

    let report = sweep_daemon_sandboxes(&runner, &[]).await;

    assert_eq!(
        report.list_error,
        Some("unrecognised sbx ls output".to_string())
    );
    assert!(report.removed.is_empty() && report.stopped.is_empty() && report.failed.is_empty());
    assert_eq!(calls.lock().unwrap().len(), 1, "no teardown call follows");
}

#[tokio::test]
async fn sweep_reports_a_stopped_only_teardown_and_a_failure() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(
            r#"{"sandboxes":[{"name":"de-ghost-a","status":"running"},{"name":"de-ghost-b","status":"running"}]}"#,
        ));
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "rm: keychain locked"));
    canned.lock().unwrap().push(ok_run("")); // stop of a
    canned.lock().unwrap().push(run(Some(1), "", "nope")); // rm of b
    canned.lock().unwrap().push(run(Some(1), "", "nope")); // stop of b

    let report = sweep_daemon_sandboxes(&runner, &[]).await;

    assert_eq!(report.removed, Vec::<String>::new());
    assert_eq!(report.stopped, vec!["de-ghost-a".to_string()]);
    assert_eq!(
        report.failed,
        vec![(
            "de-ghost-b".to_string(),
            "rm: nope ; stop: nope".to_string()
        )]
    );
    let stopped_only = calls.lock().unwrap();
    assert_eq!(stopped_only[0], sbx::ls_args(), "the sweep must list first");
    assert_eq!(
        stopped_only[2],
        sbx::stop_args(&["de-ghost-a".to_string()]),
        "the locked-keychain sandbox gets the stop fallback"
    );
}

fn daemon_sandbox(name: &str, status: &str) -> sbx::SandboxInfo {
    sbx::SandboxInfo {
        name: name.to_string(),
        status: status.to_string(),
        id: None,
    }
}

/// The every-scope secret listing the tests name: the `global` capture
/// plus the sandbox capture re-scoped to `scope`, merged into the single
/// object the no-scope-flag `sbx secret ls --json` prints. Built from
/// the fixture JSON, never by hand.
fn mixed_secret_listing(scope: &str) -> String {
    fn json(file: &str) -> serde_json::Value {
        serde_json::from_str(file).expect("fixture secret ls json")
    }
    let mut merged = json(include_str!(
        "../../../tests/fixtures/sbx/v0.55.0/secret-ls-global.json"
    ));
    let sandbox = json(include_str!(
        "../../../tests/fixtures/sbx/v0.55.0/secret-ls-sandbox.json"
    ));
    for key in ["secrets", "custom_secrets"] {
        if let (Some(dst), Some(src)) = (
            merged.get_mut(key).and_then(|v| v.as_array_mut()),
            sandbox.get(key).and_then(|v| v.as_array().cloned()),
        ) {
            let mut src = src;
            for entry in &mut src {
                if let Some(s) = entry.get_mut("scope") {
                    *s = serde_json::Value::String(scope.to_string());
                }
            }
            dst.extend(src);
        }
    }
    // A foreign scope (`my-sandbox`) the daemon must never touch or
    // show, appended last so the filter is what keeps it out.
    if let Some(customs) = merged
        .get_mut("custom_secrets")
        .and_then(|v| v.as_array_mut())
    {
        let mut foreign = customs[0].clone();
        if let Some(s) = foreign.get_mut("scope") {
            *s = serde_json::Value::String("my-sandbox".to_string());
        }
        if let Some(e) = foreign.get_mut("env") {
            *e = serde_json::Value::String("DE_FOREIGN".to_string());
        }
        customs.push(foreign);
    }
    serde_json::to_string(&merged).expect("merged listing")
}

#[tokio::test]
async fn collect_sbx_status_lists_daemon_and_global_secrets() {
    let (_home, _dir) = crate::test_home();
    let (runner, _calls, canned) = fake();
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run(
            r#"[{"name":"de-ghost-r1","id":"d8831e0c-c782-4df2-a998-d3bbcf146c13","agent":"shell","status":"running","last_used_at":"t1","cpus":2,"memory":"1g","memory_mib":1024,"created_at":"t2"}]"#,
        ));
    canned
        .lock()
        .unwrap()
        .push(ok_run(&mixed_secret_listing("de-ghost-r1")));

    let report = collect_sbx_status(&runner, &default_config()).await;

    assert_eq!(
        report.secrets,
        vec![
            crate::ipc::SecretInfo {
                scope: "de-ghost-r1".to_string(),
                kind: "service".to_string(),
                name: "github".to_string(),
                targets: Vec::new(),
            },
            crate::ipc::SecretInfo {
                scope: "global".to_string(),
                kind: "custom".to_string(),
                name: "DE_PROBE_GLOBAL".to_string(),
                targets: vec!["api.example.invalid".to_string()],
            },
            crate::ipc::SecretInfo {
                scope: "de-ghost-r1".to_string(),
                kind: "custom".to_string(),
                name: "DE_TEST_KEY".to_string(),
                targets: vec!["api.example.com".to_string()],
            },
        ],
        "the daemon scope and the global scope are kept, in the parse order (services, then custom)"
    );

    // The same listing with a foreign scope (`my-sandbox`): nothing but
    // the `global` entry survives the filter.
    let (runner, _calls, canned) = fake();
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("[]"));
    canned
        .lock()
        .unwrap()
        .push(ok_run(&mixed_secret_listing("my-sandbox")));

    let report = collect_sbx_status(&runner, &default_config()).await;

    assert_eq!(
        report.secrets,
        vec![crate::ipc::SecretInfo {
            scope: "global".to_string(),
            kind: "custom".to_string(),
            name: "DE_PROBE_GLOBAL".to_string(),
            targets: vec!["api.example.invalid".to_string()],
        }],
        "a foreign scope is not the daemon's to show"
    );
}

#[tokio::test]
async fn collect_sbx_status_survives_an_unreadable_secret_listing() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, canned) = fake();
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("[]"));
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "secret-ls-boom"));

    let report = collect_sbx_status(&runner, &default_config()).await;

    assert!(
        report.runtime_ok,
        "a failed secret listing must not fail the status"
    );
    assert!(report.secrets.is_empty());
    assert_eq!(
        calls.lock().unwrap().last(),
        Some(&sbx::secret_ls_all_args()),
        "the secret listing is the last call, failed or not"
    );
    assert_eq!(
        calls.lock().unwrap().len(),
        5,
        "nothing follows the failure"
    );
}

#[tokio::test]
async fn sweep_removes_orphaned_secret_scopes() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(
            r#"[{"name":"de-ghost-a","id":"d8831e0c-c782-4df2-a998-d3bbcf146c13","agent":"shell","status":"running","last_used_at":"t1","cpus":2,"memory":"1g","memory_mib":1024,"created_at":"t2"}]"#,
        ));
    // Secret scopes: `de-ghost-a` (a sandbox that still exists), the
    // orphaned `de-ghost-gone` (the fixture's sandbox capture
    // re-scoped), `global` and `my-sandbox`.
    canned
        .lock()
        .unwrap()
        .push(ok_run(&mixed_secret_listing("de-ghost-gone")));
    // `remove_scoped_secrets` lists the orphaned scope itself; its two
    // rms drain the queue to the default `Some(0)` answers.
    canned
        .lock()
        .unwrap()
        .push(ok_run(&mixed_secret_listing("de-ghost-gone")));

    // `de-ghost-a` is in `live`, so the sandbox sweep leaves it — and
    // so does the secret sweep.
    let report = sweep_daemon_sandboxes(&runner, &["de-ghost-a".to_string()]).await;

    assert!(report.removed.is_empty());
    assert_eq!(
        report.secret_scopes_removed,
        vec!["de-ghost-gone".to_string()],
        "only the orphaned daemon scope goes: global is never touched, a foreign scope is not the daemon's, and a live sandbox keeps its secrets"
    );
    let calls = calls.lock().unwrap();
    assert_eq!(
        calls[1],
        sbx::secret_ls_all_args(),
        "the sweep lists every scope after the teardowns"
    );
    assert!(
        calls.len() >= 4,
        "the orphaned scope's own listing plus its rms follow: {calls:?}"
    );
    assert!(
        !calls.iter().any(|argv| argv.contains(&"-g".to_string())),
        "the sweep must list every scope, not only global: {calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|argv| argv.contains(&"my-sandbox".to_string())),
        "a foreign scope must never be touched, whatever the sweep's filter does: {calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|argv| argv.contains(&"sbx-cs-jXQh2ftaTzqL0Eaz".to_string())),
        "the global entry's placeholder must never be removed: {calls:?}"
    );
}

#[tokio::test]
async fn sweep_keeps_its_result_when_the_secret_listing_fails() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(
            r#"[{"name":"de-ghost-a","id":"d8831e0c-c782-4df2-a998-d3bbcf146c13","agent":"shell","status":"running","last_used_at":"t1","cpus":2,"memory":"1g","memory_mib":1024,"created_at":"t2"}]"#,
        ));
    canned.lock().unwrap().push(ok_run("")); // rm of de-ghost-a
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "secret-ls-boom"));

    let report = sweep_daemon_sandboxes(&runner, &[]).await;

    assert_eq!(
        report.removed,
        vec!["de-ghost-a".to_string()],
        "the sandbox sweep's result survives the failed secret listing"
    );
    assert!(report.secret_scopes_removed.is_empty());
    assert_eq!(calls.lock().unwrap().len(), 3);
}

#[test]
fn sandbox_rows_lists_only_daemon_sandboxes() {
    let listed = vec![
        daemon_sandbox("de-ghost-r1", "running"),
        daemon_sandbox("de-probe-x", "running"),
        daemon_sandbox("de-chat-s7", "stopped"),
    ];

    let rows = sandbox_rows(&listed);

    assert_eq!(
        rows,
        vec![
            crate::ipc::ContainerInfo {
                id: "de-ghost-r1".to_string(),
                state: "running".to_string(),
                image: "shell".to_string(),
                session: Some("r1".to_string()),
                is_ghost: true,
            },
            crate::ipc::ContainerInfo {
                id: "de-chat-s7".to_string(),
                state: "stopped".to_string(),
                image: "shell".to_string(),
                session: Some("s7".to_string()),
                is_ghost: false,
            },
        ],
        "the foreign de-probe-x must be dropped"
    );
}

#[tokio::test]
async fn collect_sbx_status_reports_the_daemon_sandboxes() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, canned) = fake();
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run(
            r#"[{"name":"de-ghost-r1","id":"d8831e0c-c782-4df2-a998-d3bbcf146c13","agent":"shell","status":"running","last_used_at":"t1","cpus":2,"memory":"1g","memory_mib":1024,"created_at":"t2"}]"#,
        ));

    let report = collect_sbx_status(&runner, &default_config()).await;

    assert!(report.runtime_ok);
    assert_eq!(report.runtime_detail, "sbx v0.54.1");
    assert_eq!(report.image_detail, "not used by sbx");
    assert_eq!(
        report
            .containers
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        vec!["de-ghost-r1"]
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            sbx::version_args(),
            sbx::daemon_status_args(),
            sbx::ls_args(),
            sbx::ls_args(),
            sbx::secret_ls_all_args(),
        ],
        "the preflight probes (version, daemon, list) run before the listing, then the secret listing"
    );
}

#[tokio::test]
async fn collect_sbx_status_reports_an_unusable_sbx_without_listing() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/version.txt"
    )));
    canned.lock().unwrap().push(run(
        Some(0),
        include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"),
        "WARN: failed to list stored credentials … the OS keychain is locked\n",
    ));

    let report = collect_sbx_status(&runner, &default_config()).await;

    assert!(!report.runtime_ok);
    assert!(
        report.runtime_detail.starts_with("sandbox unavailable:"),
        "`{}` must name the fix",
        report.runtime_detail
    );
    assert!(report.containers.is_empty());
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::version_args(), sbx::daemon_status_args(),],
        "an unusable sbx must not be listed"
    );
}

#[tokio::test]
async fn collect_sbx_status_survives_a_failed_listing() {
    let (_home, _dir) = crate::test_home();
    let (runner, _calls, canned) = fake();
    push_ready(&canned);
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "error: daemon gone"));
    let report = collect_sbx_status(&runner, &default_config()).await;

    assert!(
        report.runtime_ok,
        "a failed listing must not fail the runtime"
    );
    assert!(report.containers.is_empty());
}

#[tokio::test]
async fn create_with_publishes_the_profiles_ports() {
    let (_home, _dir) = crate::test_home();
    let profile = crate::config::SandboxProfile {
        publish: vec!["8080".to_string()],
        ..Default::default()
    };
    let cfg = profiled_config("web", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("")); // the create succeeds

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("web"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect("a publish-only profile creates");

    assert_eq!(got, "de-ghost-r1");
    let mut expected = sbx::create_args(
        "de-ghost-r1",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let workload = expected.pop().expect("the workload is the last element");
    expected.extend(["-p".to_string(), "8080".to_string(), workload]);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![expected],
        "the create carries the profile's publish specs before the workload"
    );
}

#[tokio::test]
async fn create_with_sets_the_profiles_environment() {
    let (_home, _dir) = crate::test_home();
    let profile = crate::config::SandboxProfile {
        env: std::collections::BTreeMap::from([("A".to_string(), "1".to_string())]),
        env_file: vec!["~/x.env".to_string()],
        publish: vec!["8080".to_string()],
        ..Default::default()
    };
    let cfg = profiled_config("web", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("")); // the create succeeds

    create_sandbox(
        &runner,
        &cfg,
        Some("web"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect("an env profile creates");

    let mut expected = sbx::create_args(
        "de-ghost-r1",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let workload = expected.pop().expect("the workload is the last element");
    expected.extend([
        "-e".to_string(),
        "A=1".to_string(),
        "--env-file".to_string(),
        format!("{}/x.env", mount_home().display()),
        "-p".to_string(),
        "8080".to_string(),
        workload,
    ]);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![expected],
        "the create carries -e, then --env-file, then -p, all before the workload"
    );
}

#[tokio::test]
async fn create_with_builds_from_the_profiles_template() {
    let (_home, _dir) = crate::test_home();
    let profile = crate::config::SandboxProfile {
        template: Some("my-env:v1".to_string()),
        env: std::collections::BTreeMap::from([("A".to_string(), "1".to_string())]),
        ..Default::default()
    };
    let cfg = profiled_config("web", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("")); // the create succeeds

    create_sandbox(
        &runner,
        &cfg,
        Some("web"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect("a template profile creates");

    let mut expected = sbx::create_args(
        "de-ghost-r1",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let workload = expected.pop().expect("the workload is the last element");
    let pull = expected
        .iter()
        .position(|a| a == "--pull")
        .and_then(|i| expected.get_mut(i + 1))
        .expect("a local create carries --pull");
    *pull = "never".to_string();
    expected.extend([
        "-t".to_string(),
        "my-env:v1".to_string(),
        "-e".to_string(),
        "A=1".to_string(),
        workload,
    ]);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![expected],
        "the create carries -t, then -e, before the workload, and pulls never"
    );
}

#[tokio::test]
async fn create_with_refuses_a_relative_env_file() {
    let (_home, _dir) = crate::test_home();
    let profile = crate::config::SandboxProfile {
        env_file: vec!["rel.env".to_string()],
        ..Default::default()
    };
    let cfg = profiled_config("web", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, _canned) = fake();

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("web"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await;

    assert_eq!(
        got.map_err(|e| e.to_string()).err(),
        Some("env_file entry \"rel.env\": a path is absolute or starts with ~/".to_string()),
        "a relative env_file refuses the create with its reason, carried once"
    );
    assert!(
        calls.lock().unwrap().is_empty(),
        "no create argv is recorded: {:?}",
        calls.lock().unwrap()
    );
}

#[tokio::test]
async fn create_with_clones_the_profiles_repo() {
    let (_home, _dir) = crate::test_home();
    let repo = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(repo.path().join("data")).expect("mkdir");
    let data = repo.path().join("data");
    let profile = crate::config::SandboxProfile {
        keep: true,
        clone: Some(repo.path().to_str().expect("utf-8").to_string()),
        mounts: vec![crate::config::SandboxMount {
            host: data.to_str().expect("utf-8").to_string(),
            path: "/mnt/data".to_string(),
            writable: false,
        }],
        ..Default::default()
    };
    let cfg = profiled_config("web", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("")); // the create succeeds

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("web"),
        SandboxKind::Shell,
        "keep-web",
        kits,
        None,
    )
    .await
    .expect("a clone profile creates");

    assert_eq!(got, "de-shell-keep-web");
    let canonical = std::fs::canonicalize(repo.path()).expect("canonical");
    let data_canonical = std::fs::canonicalize(&data).expect("canonical");
    let mut expected = sbx::create_args(
        "de-shell-keep-web",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let workload = expected.pop().expect("the workload is the last element");
    expected.extend([
        "--clone".to_string(),
        workload,
        canonical.display().to_string(),
        format!("{}:/mnt/data:ro", data_canonical.display()),
    ]);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![expected],
        "the create carries --clone, the workload, then the repo as the first workspace, then the mounts"
    );
    assert!(
        !crate::daemon::executor::sbx_lifecycle::workspace_dir("de-shell-keep-web").exists(),
        "a clone profile makes no scratch workspace"
    );
}

#[tokio::test]
async fn create_with_ignores_clone_for_other_sandboxes() {
    let (_home, _dir) = crate::test_home();
    let repo = tempfile::tempdir().expect("tempdir");
    let profile = crate::config::SandboxProfile {
        keep: true,
        clone: Some(repo.path().to_str().expect("utf-8").to_string()),
        ..Default::default()
    };
    let cfg = profiled_config("web", profile);
    let kits = std::path::Path::new("/nonexistent-kits");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("")); // the create succeeds

    create_sandbox(
        &runner,
        &cfg,
        Some("web"),
        SandboxKind::Ghost,
        "r1",
        kits,
        None,
    )
    .await
    .expect("a ghost ignores the profile's clone");

    let expected = sbx::create_args(
        "de-ghost-r1",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![expected],
        "a ghost's create carries no --clone and no workspace args"
    );
}
