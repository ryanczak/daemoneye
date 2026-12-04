//! Cloud preflight, cloud teardown's secret removal and the cloud egress
//! lookup (M45 phase 04b), against the fake runner and the sbx captures. A
//! child module of `sbx_lifecycle.rs`.

use super::*;
use crate::daemon::executor::ghost_sandbox::test_support::{fake, ok_run, run};

const VERSION: &str = include_str!("../../../tests/fixtures/sbx/v0.55.0/version.txt");
const CLOUD_LS_EMPTY: &str =
    include_str!("../../../tests/fixtures/sbx/v0.55.0/cloud-ls-empty.json");
const CLOUD_LS_ONE: &str = include_str!("../../../tests/fixtures/sbx/v0.55.0/cloud-ls-one.json");
const CLOUD_SECRETS: &str =
    include_str!("../../../tests/fixtures/sbx/v0.55.0/cloud-secret-ls-sandbox.json");
const CLOUD_RM_MISSING: &str =
    include_str!("../../../tests/fixtures/sbx/v0.55.0/cloud-rm-missing-stderr.txt");
const CLOUD_POLICY_LOG: &str =
    include_str!("../../../tests/fixtures/sbx/v0.54.1/cloud-policy-log-one-blocked.json");
const NOT_SIGNED_IN: &str =
    include_str!("../../../tests/fixtures/sbx/v0.54.1/not-signed-in-stderr.txt");

/// The fixtures' probe sandbox names and id, replaced per test.
const FIXTURE_SECRET_SCOPE: &str = "de-probe-c4";
const FIXTURE_LS_NAME: &str = "de-probe-m45c";
const FIXTURE_LS_ID: &str = "sbx_001m8z38c3dd5tbxvxpzhmrshw2";
const FIXTURE_LOG_ID: &str = "sbx_001m8yfy79sb7nxe40fes3r7xbp";

fn cloud_name(id: &str) -> String {
    sbx::sandbox_name(SandboxKind::CloudGhost, id)
}

#[tokio::test]
async fn cloud_preflight_needs_no_local_daemon() {
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(VERSION));
    canned.lock().unwrap().push(ok_run(CLOUD_LS_EMPTY));
    let version = cloud_preflight(&runner)
        .await
        .expect("the version and the cloud listing are healthy");
    assert!(version.starts_with('v'), "{version}");
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::version_args(), sbx::cloud_ls_args()],
        "the version probe, then the cloud listing: no daemon status"
    );

    let (runner, _calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(VERSION));
    canned.lock().unwrap().push(run(Some(1), "", NOT_SIGNED_IN));
    assert_eq!(
        cloud_preflight(&runner).await,
        Err(SbxUnavailable::NotAuthenticated),
        "a signed-out cloud listing is the sign-in reason"
    );
}

#[tokio::test]
async fn cloud_teardown_removes_the_scoped_secrets() {
    let name = cloud_name("t-cloud-rm");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("Removed sandbox"));
    canned
        .lock()
        .unwrap()
        .push(ok_run(&CLOUD_SECRETS.replace(FIXTURE_SECRET_SCOPE, &name)));
    canned.lock().unwrap().push(ok_run(""));

    assert_eq!(teardown_sandbox(&runner, &name).await, Teardown::Removed);
    let calls = calls.lock().unwrap();
    assert_eq!(calls[0], sbx::rm_args(std::slice::from_ref(&name)));
    assert_eq!(calls[1], sbx::secret_ls_args(&name), "{calls:?}");
    assert_eq!(&calls[1][..1], ["--cloud"]);
    assert_eq!(
        calls[2],
        [
            "--cloud",
            "--no-input",
            "secret",
            "rm",
            "api-example-com",
            "--sandbox",
            name.as_str(),
            "-f"
        ],
        "the custom secret is removed by its listed name, never --placeholder"
    );
    assert_eq!(calls.len(), 3, "{calls:?}");
}

#[tokio::test]
async fn cloud_teardown_of_a_missing_sandbox_still_removes_secrets() {
    let name = cloud_name("t-cloud-rm-missing");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(run(
        Some(1),
        "",
        &CLOUD_RM_MISSING.replace("de-probe-sig", &name),
    ));
    canned
        .lock()
        .unwrap()
        .push(ok_run(&CLOUD_SECRETS.replace(FIXTURE_SECRET_SCOPE, &name)));
    canned.lock().unwrap().push(ok_run(""));

    assert_eq!(
        teardown_sandbox(&runner, &name).await,
        Teardown::Removed,
        "`not found` is an already-removed sandbox"
    );
    let calls = calls.lock().unwrap();
    assert_eq!(calls[1], sbx::secret_ls_args(&name), "{calls:?}");
    assert!(
        calls[2].iter().any(|a| a == "api-example-com"),
        "the scope's secret is still removed: {calls:?}"
    );
    assert!(
        !calls.iter().any(|a| a.iter().any(|w| w == "stop")),
        "a missing sandbox is not stopped: {calls:?}"
    );
}

#[tokio::test]
async fn local_teardown_makes_no_secret_call() {
    let name = sbx::sandbox_name(SandboxKind::Ghost, "t-local-rm");
    let (runner, calls, _canned) = fake();
    assert_eq!(teardown_sandbox(&runner, &name).await, Teardown::Removed);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::rm_args(std::slice::from_ref(&name))],
        "local rm removes the scope's secrets itself"
    );
}

#[tokio::test]
async fn cloud_egress_keeps_only_this_sandboxs_id() {
    let name = cloud_name("t-cloud-egress");
    // One entry under this sandbox's id, one under another sandbox's.
    let mut log: serde_json::Value = serde_json::from_str(CLOUD_POLICY_LOG).unwrap();
    let entry = log["blocked"][0].clone();
    let mut other = entry.clone();
    other["host"] = "other.example".into();
    log["blocked"][0]["sandbox_id"] = FIXTURE_LS_ID.into();
    log["blocked"].as_array_mut().unwrap().push(other);
    assert_eq!(log["blocked"][1]["sandbox_id"], FIXTURE_LOG_ID);
    let listing = CLOUD_LS_ONE.replace(FIXTURE_LS_NAME, &name);

    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(&listing));
    canned.lock().unwrap().push(ok_run(&log.to_string()));
    let audit = read_egress(&runner, &name)
        .await
        .expect("the listing names the sandbox and the log parses");
    assert_eq!(audit.blocked.len(), 1, "{audit:?}");
    assert_eq!(audit.blocked[0].host, "example.com");
    assert!(audit.allowed.is_empty());
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::cloud_ls_args(), sbx::policy_log_args(&name)]
    );

    // A listing without this sandbox: no id, so no audit and no log read.
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(CLOUD_LS_ONE));
    assert_eq!(read_egress(&runner, &name).await, None);
    assert_eq!(*calls.lock().unwrap(), vec![sbx::cloud_ls_args()]);
}

/// The in-VM signal script runs under the VM's dash (measured, v0.55.0):
/// dash's `kill` takes no `--`, a redirect fails before a trailing
/// `2>/dev/null` silences it, and a terminal-less shell's `fg` is `-1`/`0`.
#[test]
fn vm_signal_script_is_dash_safe() {
    let script = sbx::VM_SIGNAL_SCRIPT;
    for line in script.lines() {
        for kill in line.split("kill ").skip(1) {
            let args = kill.split(';').next().unwrap_or_default();
            assert!(
                !args.split_whitespace().any(|w| w == "--"),
                "dash's kill rejects `--`: {line}"
            );
        }
        if line.contains("environ") {
            let quiet = line
                .find("2>/dev/null")
                .expect("environ reads are silenced");
            let read = line.find("< ").expect("environ is read by redirect");
            assert!(quiet < read, "silence stderr before the `<`: {line}");
        }
    }
    for op in ["HUP)", "STOP)", "CONT)"] {
        let line = script
            .lines()
            .find(|l| l.trim_start().starts_with(op))
            .unwrap_or_else(|| panic!("the {op} arm"));
        assert!(
            line.contains(r#"[ "$fg" -gt 0 ]"#) && line.contains(r#"[ "$fg" != "$bash_pid" ]"#),
            "the group is signalled only for a positive fg other than bash: {line}"
        );
        let guard = line.find(r#"[ "$fg" -gt 0 ]"#).unwrap();
        let group = line.find(r#""-$fg""#).expect("the group kill");
        assert!(guard < group, "the guard precedes the group kill: {line}");
    }
}
