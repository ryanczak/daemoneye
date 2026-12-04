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

use crate::daemon::executor::sbx_cloud_ledger as ledger;

const LS_EMPTY: &str = include_str!("../../../tests/fixtures/sbx/v0.55.0/ls-empty.json");
const DAEMON_RUNNING: &str =
    include_str!("../../../tests/fixtures/sbx/v0.55.0/daemon-status-running.json");
const SECRET_LS_EMPTY: &str =
    include_str!("../../../tests/fixtures/sbx/v0.55.0/secret-ls-empty.json");

/// The cloud listing fixture with one row per name, each row the captured
/// row renamed.
fn cloud_listing(names: &[&str]) -> String {
    let rows: Vec<serde_json::Value> = serde_json::from_str(CLOUD_LS_ONE).unwrap();
    let out: Vec<serde_json::Value> = names
        .iter()
        .map(|n| {
            let mut row = rows[0].clone();
            row["name"] = (*n).into();
            row
        })
        .collect();
    serde_json::to_string(&out).unwrap()
}

/// The cloud secret listing fixture with one entry per scope.
fn cloud_secrets(scopes: &[&str]) -> String {
    let mut doc: serde_json::Value = serde_json::from_str(CLOUD_SECRETS).unwrap();
    let entry = doc["secrets"][0].clone();
    doc["secrets"] = scopes
        .iter()
        .map(|s| {
            let mut e = entry.clone();
            e["scope"] = (*s).into();
            e
        })
        .collect();
    doc.to_string()
}

fn touches(calls: &[Vec<String>], name: &str) -> bool {
    calls.iter().any(|a| a.iter().any(|w| w == name))
}

#[tokio::test]
async fn cloud_sweep_touches_only_ledger_names() {
    let (_home, _dir) = crate::test_home();
    let stale = cloud_name("t-sweep-stale");
    let live = cloud_name("t-sweep-live");
    let foreign = cloud_name("t-sweep-other-machine");
    ledger::record(&stale);
    ledger::record(&live);
    let (runner, calls, canned) = fake();
    canned
        .lock()
        .unwrap()
        .push(ok_run(&cloud_listing(&[&stale, &live, &foreign])));
    canned.lock().unwrap().push(ok_run("Removed sandbox"));
    canned.lock().unwrap().push(ok_run(&cloud_secrets(&[])));

    let report = sweep_cloud_sandboxes(&runner, std::slice::from_ref(&live)).await;

    assert_eq!(report.removed, vec![stale.clone()], "{report:?}");
    assert!(report.failed.is_empty() && report.list_error.is_none());
    let calls = calls.lock().unwrap();
    assert_eq!(calls[0], sbx::cloud_ls_args());
    assert_eq!(calls[1], sbx::rm_args(std::slice::from_ref(&stale)));
    assert!(
        !touches(&calls, &live),
        "a live name gets no argv: {calls:?}"
    );
    assert!(
        !touches(&calls, &foreign),
        "another machine's sandbox gets no argv: {calls:?}"
    );
    assert_eq!(ledger::names(), vec![live], "the removed name is forgotten");
}

#[tokio::test]
async fn cloud_sweep_cleans_the_secrets_of_a_ttl_deleted_sandbox() {
    let (_home, _dir) = crate::test_home();
    let gone = cloud_name("t-sweep-ttl");
    ledger::record(&gone);
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(CLOUD_LS_EMPTY));
    canned
        .lock()
        .unwrap()
        .push(ok_run(&cloud_secrets(&[&gone])));
    canned.lock().unwrap().push(ok_run(""));

    let report = sweep_cloud_sandboxes(&runner, &[]).await;

    assert_eq!(
        report.secret_scopes_removed,
        vec![gone.clone()],
        "{report:?}"
    );
    assert!(report.removed.is_empty());
    let calls = calls.lock().unwrap();
    assert!(
        !calls.contains(&sbx::rm_args(std::slice::from_ref(&gone))),
        "an unlisted sandbox is not rm'd: {calls:?}"
    );
    assert_eq!(calls[1], sbx::secret_ls_args(&gone));
    assert!(calls[2].iter().any(|w| w == "api-example-com"), "{calls:?}");
    assert!(ledger::names().is_empty(), "the name is forgotten");
}

#[tokio::test]
async fn cloud_sweep_with_an_empty_ledger_makes_no_sbx_call() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    assert_eq!(
        sweep_cloud_sandboxes(&runner, &[]).await,
        SweepReport::default()
    );
    assert!(calls.lock().unwrap().is_empty());

    // Every ledger name is live: no targets, no call either.
    let live = cloud_name("t-sweep-all-live");
    ledger::record(&live);
    let report = sweep_cloud_sandboxes(&runner, std::slice::from_ref(&live)).await;
    assert_eq!(report, SweepReport::default());
    assert!(calls.lock().unwrap().is_empty());
    assert!(
        startup_cloud_sweep(&runner, &[]).await.is_some(),
        "a non-empty ledger runs the startup cloud sweep"
    );
}

#[tokio::test]
async fn cloud_sweep_keeps_the_ledger_when_the_listing_fails() {
    let (_home, _dir) = crate::test_home();
    let name = cloud_name("t-sweep-list-fails");
    ledger::record(&name);
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(run(Some(1), "", NOT_SIGNED_IN));

    let report = sweep_cloud_sandboxes(&runner, &[]).await;
    assert!(report.list_error.is_some(), "{report:?}");
    assert_eq!(calls.lock().unwrap().len(), 1, "the listing only");
    assert_eq!(ledger::names(), vec![name.clone()]);

    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run("not json"));
    let report = sweep_cloud_sandboxes(&runner, &[]).await;
    assert!(report.list_error.is_some(), "{report:?}");
    assert_eq!(calls.lock().unwrap().len(), 1);
    assert_eq!(ledger::names(), vec![name]);
}

#[tokio::test]
async fn local_sweep_never_touches_a_cloud_name() {
    let (_home, _dir) = crate::test_home();
    let cloud = cloud_name("t-local-sweep");
    let (runner, calls, canned) = fake();
    canned.lock().unwrap().push(ok_run(&format!(
        r#"{{"sandboxes":[{{"name":"de-ghost-a","status":"running"}},{{"name":"{cloud}","status":"running"}}]}}"#
    )));
    canned.lock().unwrap().push(ok_run("")); // rm de-ghost-a
    canned
        .lock()
        .unwrap()
        .push(ok_run(&cloud_secrets(&[&cloud])));

    let report = sweep_daemon_sandboxes(&runner, &[]).await;

    assert_eq!(report.removed, vec!["de-ghost-a".to_string()]);
    assert!(report.secret_scopes_removed.is_empty(), "{report:?}");
    let calls = calls.lock().unwrap();
    assert!(!touches(&calls, &cloud), "{calls:?}");
}

/// The local status answers: preflight, the listing, the secret listing.
fn push_local_status(canned: &crate::daemon::executor::ghost_sandbox::test_support::CannedRuns) {
    let mut q = canned.lock().unwrap();
    q.push(ok_run(VERSION));
    q.push(ok_run(DAEMON_RUNNING));
    q.push(ok_run(LS_EMPTY));
    q.push(ok_run(LS_EMPTY));
    q.push(ok_run(SECRET_LS_EMPTY));
}

#[tokio::test]
async fn status_lists_the_ledgers_cloud_sandboxes_and_secrets() {
    let (_home, _dir) = crate::test_home();
    let ours = cloud_name("t-status-ours");
    let foreign = cloud_name("t-status-foreign");
    ledger::record(&ours);
    let (runner, calls, canned) = fake();
    push_local_status(&canned);
    {
        let mut q = canned.lock().unwrap();
        q.push(ok_run(VERSION));
        q.push(ok_run(CLOUD_LS_EMPTY));
        q.push(ok_run(&cloud_listing(&[&ours, &foreign])));
        q.push(ok_run(&cloud_secrets(&[&ours, &foreign])));
    }
    let cfg = crate::config::SandboxConfig {
        enabled: true,
        ..Default::default()
    };

    let report = collect_sbx_status(&runner, &cfg).await;

    assert!(report.runtime_ok, "{report:?}");
    assert_eq!(report.cloud_detail.as_deref(), Some("sbx cloud ok"));
    let ids: Vec<&str> = report.containers.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, vec![ours.as_str()], "only the ledger's sandbox");
    assert_eq!(
        report.containers[0].session.as_deref(),
        Some("t-status-ours")
    );
    let scopes: Vec<&str> = report.secrets.iter().map(|s| s.scope.as_str()).collect();
    assert_eq!(scopes, vec![ours.as_str()], "only the ledger's secrets");
    {
        let calls = calls.lock().unwrap();
        assert!(
            calls.contains(&sbx::cloud_secret_ls_all_args()),
            "{calls:?}"
        );
    }

    // A failed cloud preflight is the cloud line's reason; local is kept.
    let (runner, _calls, canned) = fake();
    push_local_status(&canned);
    canned.lock().unwrap().push(ok_run(VERSION));
    canned.lock().unwrap().push(run(Some(1), "", NOT_SIGNED_IN));
    let report = collect_sbx_status(&runner, &cfg).await;
    assert!(report.runtime_ok);
    let detail = report.cloud_detail.expect("a cloud line");
    assert_ne!(detail, "sbx cloud ok");
    assert!(report.containers.is_empty());
}

#[tokio::test]
async fn status_makes_no_cloud_call_without_cloud() {
    let (_home, _dir) = crate::test_home();
    let (runner, calls, canned) = fake();
    push_local_status(&canned);
    let cfg = crate::config::SandboxConfig {
        enabled: true,
        ..Default::default()
    };

    let report = collect_sbx_status(&runner, &cfg).await;

    assert_eq!(report.cloud_detail, None);
    let calls = calls.lock().unwrap();
    assert!(
        !calls
            .iter()
            .any(|a| a.first().is_some_and(|w| w == "--cloud")),
        "no cloud call: {calls:?}"
    );
    assert_eq!(calls.len(), 5, "{calls:?}");
}
