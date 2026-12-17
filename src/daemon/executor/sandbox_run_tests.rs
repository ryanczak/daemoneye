use crate::daemon::executor::ghost_sandbox::test_support::enabled_sbx;
use crate::daemon::executor::ghost_sandbox::test_support::{fake, ok_run, push_ready, run};
use crate::daemon::executor::sbx;
use crate::daemon::executor::sbx_lifecycle::Teardown;
use crate::daemon::executor::shell_sandbox::SandboxRunReport;
use crate::daemon::executor::shell_sandbox::run_in_sandbox;

fn run_profile() -> crate::config::SandboxProfile {
    crate::config::SandboxProfile {
        kit: "shell-kit".to_string(),
        ..Default::default()
    }
}

fn profiled_config(profile: &str) -> crate::config::SandboxConfig {
    let mut cfg = enabled_sbx();
    cfg.profile.insert(profile.to_string(), run_profile());
    cfg
}

#[tokio::test]
async fn run_in_sandbox_refuses_an_unknown_profile_with_no_sbx_call() {
    let (_home, _dir) = crate::test_home();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (runner, calls, _canned) = fake();
    let cfg = enabled_sbx();

    let report = run_in_sandbox(&sandboxes, &runner, &cfg, "nosuch", "echo hi", 60).await;

    let refused = report.refused.as_deref().expect("the profile is refused");
    assert!(
        refused.contains("nosuch"),
        "the refusal names the profile: {refused}"
    );
    assert_eq!(report.sandbox, None, "no sandbox was created");
    assert!(
        calls.lock().unwrap().is_empty(),
        "no sbx call is made: {:?}",
        calls.lock().unwrap()
    );
}

#[tokio::test]
async fn run_in_sandbox_runs_the_command_and_tears_down() {
    let (_home, _dir) = crate::test_home();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (runner, calls, canned) = fake();
    let cfg = profiled_config("runp");
    push_ready(&canned);
    // The create, then the exec; the drained queue answers the empty policy
    // log and the rm.
    canned.lock().unwrap().push(ok_run(""));
    canned.lock().unwrap().push(run(Some(0), "hello\n", ""));

    let report = run_in_sandbox(&sandboxes, &runner, &cfg, "runp", "echo hello", 60).await;

    assert_eq!(report.refused, None, "the run went ahead");
    assert_eq!(report.exit_code, Some(0), "the command exited 0");
    assert!(!report.timed_out, "the command did not time out");
    assert_eq!(report.stdout, "hello\n", "the stdout is kept verbatim");
    assert_eq!(
        report.teardown,
        Some(Teardown::Removed),
        "the sandbox is torn down"
    );
    assert_eq!(report.blocked, Vec::new(), "no host was blocked");

    let recorded = calls.lock().unwrap().clone();
    let name = report.sandbox.as_deref().expect("the run names a sandbox");
    assert!(
        name.strip_prefix("de-run-")
            .is_some_and(|hex| hex.len() == 12
                && hex
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())),
        "the sandbox is de-run- plus 12 lowercase hex: {name}"
    );
    let mut expected: Vec<Vec<String>> = Vec::new();
    expected.push(sbx::version_args());
    expected.push(sbx::daemon_status_args());
    expected.push(sbx::ls_args());
    let create = recorded.get(3).cloned().expect("the create argv exists");
    // The kit reference is resolved against the test HOME's kits dir, so the
    // argv's `--kit` value is asserted through `create_args` with the
    // resolved daemoneye path the create actually used.
    let daemon_kit = create
        .iter()
        .position(|a| a == "--kit")
        .and_then(|i| create.get(i + 1))
        .cloned()
        .expect("the create names its kit");
    let expected_create = sbx::create_args(
        name,
        &sbx::NetworkPlan::None,
        &sbx::CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell-kit",
        &[daemon_kit],
        &Default::default(),
    );
    assert_eq!(
        create, expected_create,
        "the create names the profile's kit and its scratch workspace: {create:?}"
    );
    expected.push(create);
    expected.push(sbx::exec_args(name, &["bash", "-c", "echo hello"]));
    expected.push(sbx::policy_log_args(name));
    expected.push(sbx::rm_args(&[name.to_string()]));
    assert_eq!(
        recorded, expected,
        "the argv order is preflight, create, exec, policy log, rm: {recorded:?}"
    );
}

#[tokio::test]
async fn run_sandbox_runs_as_the_profiles_user() {
    let (_home, _dir) = crate::test_home();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (runner, calls, canned) = fake();
    let mut cfg = profiled_config("runp");
    cfg.profile.insert(
        "runp".to_string(),
        crate::config::SandboxProfile {
            kit: "shell-kit".to_string(),
            user: Some("root".to_string()),
            workdir: Some("/srv".to_string()),
            ..Default::default()
        },
    );
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("")); // the create
    canned.lock().unwrap().push(run(Some(0), "hello\n", ""));

    let report = run_in_sandbox(&sandboxes, &runner, &cfg, "runp", "echo hello", 60).await;

    assert_eq!(report.refused, None, "the run went ahead");
    assert_eq!(report.exit_code, Some(0), "the command ran");
    let name = report.sandbox.clone().expect("the run names a sandbox");
    let expected_exec = sbx::command_exec_args(
        &name,
        &["bash", "-c", "echo hello"],
        &crate::shell::sbx::ExecOpts {
            user: Some("root".to_string()),
            workdir: Some("/srv".to_string()),
        },
    );
    let recorded = calls.lock().unwrap();
    let exec = recorded
        .iter()
        .find(|argv| argv.first().map(String::as_str) == Some("exec"))
        .expect("the run execs its command");
    assert_eq!(
        exec, &expected_exec,
        "the run's exec is the whole profile's command_exec_args argv: {exec:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn run_in_sandbox_times_out_and_still_tears_down() {
    let (_home, _dir) = crate::test_home();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (runner, calls, canned) = fake();
    let cfg = profiled_config("runp");
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("")); // the create
    // The exec never answers: the engine's timeout fires first.
    let calls_for_exec = calls.clone();
    let exec_runner: crate::shell::SbxRunner = std::sync::Arc::new(move |argv: Vec<String>| {
        calls_for_exec.lock().unwrap().push(argv);
        std::boxed::Box::pin(std::future::pending())
    });
    // Calls before the exec go through the canned fake, which records them
    // itself; the exec hangs. Each call is recorded exactly once.
    let pre_runner = runner.clone();
    let combined: crate::shell::SbxRunner = std::sync::Arc::new(move |argv: Vec<String>| {
        let is_exec = argv.first().map(String::as_str) == Some("exec");
        if is_exec {
            exec_runner(argv)
        } else {
            pre_runner(argv)
        }
    });

    let report = run_in_sandbox(&sandboxes, &combined, &cfg, "runp", "echo hello", 5).await;

    assert!(report.timed_out, "the run timed out");
    assert_eq!(report.exit_code, None, "a timed-out run has no exit code");
    assert_eq!(
        report.teardown,
        Some(Teardown::Removed),
        "the timeout path still tears the sandbox down"
    );
    let name = report.sandbox.clone().expect("the sandbox was minted");
    let recorded = calls.lock().unwrap();
    assert!(
        recorded
            .iter()
            .any(|argv| argv.first().map(String::as_str) == Some("exec") && argv.contains(&name)),
        "the exec of {name} was recorded: {recorded:?}"
    );
    assert_eq!(
        recorded[recorded.len().saturating_sub(2)..].to_vec(),
        vec![
            sbx::policy_log_args(&name),
            sbx::rm_args(std::slice::from_ref(&name))
        ],
        "the run ends with the policy log, then the rm"
    );
}

#[tokio::test]
async fn a_run_with_no_exit_code_is_not_a_timeout() {
    let (_home, _dir) = crate::test_home();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (runner, _calls, canned) = fake();
    let cfg = profiled_config("runp");
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("")); // the create
    canned
        .lock()
        .unwrap()
        .push(run(None, "", "running sbx: killed\n")); // the exec

    let report = run_in_sandbox(&sandboxes, &runner, &cfg, "runp", "sleep 1", 60).await;

    assert!(!report.timed_out, "no code is not the engine's timeout");
    assert_eq!(report.exit_code, None);
    assert_eq!(report.teardown, Some(Teardown::Removed));
    let text = report.render();
    assert!(
        !text.contains("timed out"),
        "the result line claims no timeout: {text}"
    );
}

#[test]
fn a_failed_create_renders_no_blocked_hosts_line() {
    let report = SandboxRunReport {
        profile: "runp".to_string(),
        command: "echo hi".to_string(),
        sandbox: Some("de-run-0123456789ab".to_string()),
        refused: Some("sandbox unavailable: create failed".to_string()),
        ..Default::default()
    };
    assert_eq!(
        report.render(),
        "Sandbox run (profile runp): echo hi\nsandbox: de-run-0123456789ab\nresult: not run — sandbox unavailable: create failed\n"
    );
}

#[tokio::test]
async fn run_in_sandbox_reports_missing_commands_and_masks_output() {
    crate::ai::filter::init_masking(&[]);
    let (_home, _dir) = crate::test_home();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (runner, _calls, canned) = fake();
    let cfg = profiled_config("runp");
    push_ready(&canned);
    canned.lock().unwrap().push(ok_run("")); // the create
    canned.lock().unwrap().push(run(
        Some(127),
        "",
        "bash: line 1: jq: command not found\npassword=hunter2\n",
    ));

    let report = run_in_sandbox(&sandboxes, &runner, &cfg, "runp", "jq .x", 60).await;

    assert_eq!(
        report.missing_commands,
        vec!["jq".to_string()],
        "the stderr's missing command is reported: {:?}",
        report.missing_commands
    );
    assert!(
        report.stderr.contains("<REDACTED>"),
        "the secret is masked: {:?}",
        report.stderr
    );
    assert!(
        !report.stderr.contains("hunter2"),
        "the secret never appears: {:?}",
        report.stderr
    );
}

#[tokio::test]
async fn a_failed_create_runs_nothing() {
    let (_home, _dir) = crate::test_home();
    let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
    let (runner, calls, canned) = fake();
    let cfg = profiled_config("runp");
    push_ready(&canned);
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "create failed: no such image"));

    let report = run_in_sandbox(&sandboxes, &runner, &cfg, "runp", "echo hello", 60).await;

    assert!(
        report.refused.is_some(),
        "the failed create is reported: {:?}",
        report.refused
    );
    assert_eq!(report.exit_code, None, "nothing ran");
    assert!(
        calls
            .lock()
            .unwrap()
            .iter()
            .all(|argv| argv.first().map(String::as_str) != Some("exec")),
        "no argv is an exec: {:?}",
        calls.lock().unwrap()
    );
}

#[test]
fn the_run_report_renders_every_line() {
    let report = SandboxRunReport {
        profile: "runp".to_string(),
        command: "echo hello; export SECRET=abc123xyz".to_string(),
        sandbox: Some("de-run-0123456789ab".to_string()),
        refused: None,
        exit_code: Some(0),
        timed_out: false,
        timeout_secs: 60,
        stdout: "hello\n".to_string(),
        stderr: "warn: deprecated\n".to_string(),
        blocked: vec![sbx::EgressEntry {
            host: "example.com:443".to_string(),
            vm_name: "de-run-0123456789ab".to_string(),
            count_since: 2,
        }],
        missing_commands: vec!["jq".to_string()],
        missing_paths: Vec::new(),
        teardown: Some(Teardown::Removed),
    };

    crate::ai::filter::init_masking(&[]);
    assert_eq!(
        report.render(),
        "Sandbox run (profile runp): echo hello; export <REDACTED>\n\
         sandbox: de-run-0123456789ab\n\
         result: exit 0\n\
         blocked hosts: example.com:443 (2)\n\
         missing commands: jq\n\
         teardown: removed\n\
         stdout:\n\
         hello\n\
         \n\
         stderr:\n\
         warn: deprecated\n\
         \n",
        "every line renders in the report's own order"
    );

    crate::ai::filter::init_masking(&[]);
    let refused = SandboxRunReport {
        profile: "runp".to_string(),
        command: "echo hi".to_string(),
        sandbox: None,
        refused: Some(
            "sandbox unavailable: profile \"nosuch\" is not configured (configured profiles: \
             (none)), and a sandbox shell runs from a named profile"
                .to_string(),
        ),
        ..Default::default()
    };
    assert_eq!(
        refused.render(),
        "Sandbox run (profile runp): echo hi\n\
         result: not run — sandbox unavailable: profile \"nosuch\" is not configured \
         (configured profiles: (none)), and a sandbox shell runs from a named profile\n",
        "a refused report renders exactly two lines"
    );
}
