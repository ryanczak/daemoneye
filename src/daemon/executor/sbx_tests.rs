use super::*;
use crate::config::SandboxProfile;
use crate::shell::sbx;
use crate::shell::sbx::CreateShape;

const RUNNING_JSON: &str =
    include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json");
const STOPPED_JSON: &str =
    include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-stopped.json");

fn probe(exit_ok: bool, stdout: &str, stderr: &str) -> Probe {
    Probe {
        spawn_error: None,
        exit_ok,
        stdout: stdout.to_string(),
        stderr: stderr.to_string(),
    }
}

#[test]
fn kit_validate_args_lists_kit_args_sorted_before_json() {
    let mut args = std::collections::BTreeMap::new();
    args.insert("scripts_dir".to_string(), "/de/scripts".to_string());
    args.insert("alpha".to_string(), "1".to_string());
    assert_eq!(
        kit_validate_args("./argkit", &args),
        vec![
            "kit".to_string(),
            "validate".to_string(),
            "./argkit".to_string(),
            "--kit-arg".to_string(),
            "alpha=1".to_string(),
            "--kit-arg".to_string(),
            "scripts_dir=/de/scripts".to_string(),
            "--json".to_string(),
        ],
        "the reference first, then one --kit-arg per argument in sorted order, then --json"
    );
    assert_eq!(
        kit_validate_args("./daemoneye", &Default::default()),
        vec![
            "kit".to_string(),
            "validate".to_string(),
            "./daemoneye".to_string(),
            "--json".to_string(),
        ],
        "no arguments means no --kit-arg flags"
    );
}

#[test]
fn parse_kit_validate_reads_the_captured_outputs() {
    let valid = parse_kit_validate(
        Some(0),
        include_str!("../../../tests/fixtures/sbx/v0.55.0/kit-validate-valid.json"),
        "",
    );
    assert_eq!(
        valid,
        KitValidation::Valid {
            warnings: Vec::new()
        },
        "the captured valid answer is Valid with no warnings"
    );

    let invalid_arg = parse_kit_validate(
        Some(1),
        include_str!("../../../tests/fixtures/sbx/v0.55.0/kit-validate-invalid-arg.json"),
        include_str!("../../../tests/fixtures/sbx/v0.55.0/kit-validate-invalid-arg-stderr.txt"),
    );
    assert_eq!(
        invalid_arg,
        KitValidation::Invalid {
            error: "kit arg \"scripts_dir\": value \"bad path\" does not match pattern \
                    \"^/[A-Za-z0-9_/.-]+$\""
                .to_string()
        },
        "the JSON answer wins over the stderr: {invalid_arg:?}"
    );

    let undeclared = parse_kit_validate(
        Some(1),
        include_str!("../../../tests/fixtures/sbx/v0.55.0/kit-validate-undeclared-arg.json"),
        "",
    );
    assert_eq!(
        undeclared,
        KitValidation::Invalid {
            error: "--kit-arg nosuch: no kit declares this argument".to_string()
        },
        "the undeclared-arg answer reads the same shape: {undeclared:?}"
    );

    let missing = parse_kit_validate(
        Some(1),
        "",
        include_str!("../../../tests/fixtures/sbx/v0.55.0/kit-validate-missing-stderr.txt"),
    );
    assert_eq!(
        missing,
        KitValidation::Invalid {
            error: "kit path ./nonexistent does not exist".to_string()
        },
        "the missing-kit stderr line, `error: ` removed: {missing:?}"
    );

    let no_error_field = parse_kit_validate(
        Some(1),
        r#"{"reference": "./x", "kind": "directory", "valid": false}"#,
        "",
    );
    assert_eq!(
        no_error_field,
        KitValidation::Invalid {
            error: "sbx reported the kit invalid without a reason".to_string()
        },
        "an invalid answer with no `error` names that: {no_error_field:?}"
    );
}

#[test]
fn parse_kit_validate_reads_the_v0_56_0_captures() {
    let valid = parse_kit_validate(
        Some(0),
        include_str!("../../../tests/fixtures/sbx/v0.56.0/kit-validate-valid.json"),
        "",
    );
    assert_eq!(
        valid,
        KitValidation::Valid {
            warnings: Vec::new()
        },
        "the v0.56.0 valid answer is Valid with no warnings"
    );

    let cases: &[(&str, Option<i32>)] = &[
        ("kit-validate-invalid-arg.json", Some(1)),
        ("kit-validate-required-arg.json", Some(1)),
        ("kit-validate-schema-error.json", Some(1)),
        ("kit-validate-undeclared-arg.json", Some(1)),
    ];
    for (name, code) in cases {
        let (json, stderr) = match *name {
            "kit-validate-invalid-arg.json" => (
                include_str!("../../../tests/fixtures/sbx/v0.56.0/kit-validate-invalid-arg.json"),
                "",
            ),
            "kit-validate-required-arg.json" => (
                include_str!("../../../tests/fixtures/sbx/v0.56.0/kit-validate-required-arg.json"),
                "",
            ),
            "kit-validate-schema-error.json" => (
                include_str!("../../../tests/fixtures/sbx/v0.56.0/kit-validate-schema-error.json"),
                "",
            ),
            "kit-validate-undeclared-arg.json" => (
                include_str!(
                    "../../../tests/fixtures/sbx/v0.56.0/kit-validate-undeclared-arg.json"
                ),
                "",
            ),
            other => panic!("unknown capture {other}"),
        };
        let invalid = parse_kit_validate(*code, json, stderr);
        match &invalid {
            KitValidation::Invalid { error } => {
                assert!(
                    !error.trim().is_empty(),
                    "{name} is invalid with a non-empty reason"
                );
            }
            other => panic!("{name} must read as Invalid, got {other:?}"),
        }
    }

    let missing = parse_kit_validate(
        Some(1),
        "",
        include_str!("../../../tests/fixtures/sbx/v0.56.0/kit-validate-missing-stderr.txt"),
    );
    assert!(
        matches!(&missing, KitValidation::Invalid { error } if !error.trim().is_empty()),
        "the missing-kit stderr reads as invalid with a reason: {missing:?}"
    );
}

#[test]
fn parse_kit_validate_reads_the_v0_57_0_captures() {
    let valid = parse_kit_validate(
        Some(0),
        include_str!("../../../tests/fixtures/sbx/v0.57.0/kit-validate-valid.json"),
        "",
    );
    assert_eq!(
        valid,
        KitValidation::Valid {
            warnings: Vec::new()
        },
        "the v0.57.0 valid answer is Valid with no warnings"
    );

    let invalid_arg = parse_kit_validate(
        Some(1),
        include_str!("../../../tests/fixtures/sbx/v0.57.0/kit-validate-invalid-arg.json"),
        "",
    );
    match &invalid_arg {
        KitValidation::Invalid { error } => assert!(
            !error.trim().is_empty(),
            "invalid-arg is invalid with a non-empty reason: {error:?}"
        ),
        other => panic!("invalid-arg must read as Invalid, got {other:?}"),
    }

    let required_arg = parse_kit_validate(
        Some(1),
        include_str!("../../../tests/fixtures/sbx/v0.57.0/kit-validate-required-arg.json"),
        "",
    );
    match &required_arg {
        KitValidation::Invalid { error } => assert!(
            !error.trim().is_empty(),
            "required-arg is invalid with a non-empty reason: {error:?}"
        ),
        other => panic!("required-arg must read as Invalid, got {other:?}"),
    }

    let schema_error = parse_kit_validate(
        Some(1),
        include_str!("../../../tests/fixtures/sbx/v0.57.0/kit-validate-schema-error.json"),
        "",
    );
    match &schema_error {
        KitValidation::Invalid { error } => assert!(
            !error.trim().is_empty(),
            "schema-error is invalid with a non-empty reason: {error:?}"
        ),
        other => panic!("schema-error must read as Invalid, got {other:?}"),
    }

    let undeclared_arg = parse_kit_validate(
        Some(1),
        include_str!("../../../tests/fixtures/sbx/v0.57.0/kit-validate-undeclared-arg.json"),
        "",
    );
    match &undeclared_arg {
        KitValidation::Invalid { error } => assert!(
            !error.trim().is_empty(),
            "undeclared-arg is invalid with a non-empty reason: {error:?}"
        ),
        other => panic!("undeclared-arg must read as Invalid, got {other:?}"),
    }

    let missing = parse_kit_validate(
        Some(1),
        "",
        include_str!("../../../tests/fixtures/sbx/v0.57.0/kit-validate-missing-stderr.txt"),
    );
    assert!(
        matches!(&missing, KitValidation::Invalid { error } if !error.trim().is_empty()),
        "the missing-kit stderr reads as invalid with a reason: {missing:?}"
    );
}

#[test]
fn parse_kit_validate_reports_no_answer_as_unchecked() {
    let spawn_error = parse_kit_validate(None, "", "spawning sbx: No such file");
    assert_eq!(
        spawn_error,
        KitValidation::Unchecked {
            reason: "spawning sbx: No such file".to_string()
        },
        "a run with no exit code is Unchecked, with the stderr trimmed: {spawn_error:?}"
    );

    let unreadable = parse_kit_validate(Some(0), "not json", "");
    assert_eq!(
        unreadable,
        KitValidation::Unchecked {
            reason: "unreadable sbx kit validate output".to_string()
        },
        "exit 0 with unreadable output is never Valid: {unreadable:?}"
    );

    let blank = parse_kit_validate(Some(0), "", "");
    assert_eq!(
        blank,
        KitValidation::Unchecked {
            reason: "unreadable sbx kit validate output".to_string()
        },
        "exit 0 with no output at all is also unreadable: {blank:?}"
    );
}

#[test]
fn staged_script_command_points_at_the_sandbox_copy() {
    assert_eq!(
        staged_script_command("restart.sh", " --now"),
        "/de/scripts/restart.sh --now"
    );
    assert_eq!(
        staged_script_command("a.sh", ""),
        "/de/scripts/a.sh",
        "an argument-less invocation appends nothing"
    );
    assert_eq!(
        staged_script_command("restart.sh", " --now"),
        format!("{STAGED_SCRIPTS_DIR}/restart.sh --now"),
        "the dir constant is the source of the path"
    );
}

#[test]
fn stage_args_match_the_measured_shapes() {
    assert_eq!(
        stage_cp_args("/h/s.sh", "de-ghost-r1", "/de/scripts/s.sh"),
        vec![
            "cp".to_string(),
            "/h/s.sh".to_string(),
            "de-ghost-r1:/de/scripts/s.sh".to_string(),
        ]
    );
}

#[test]
fn script_name_is_safe_rejects_path_and_shell_characters() {
    for ok in ["ok.sh", "backup-db_2.sh"] {
        assert!(script_name_is_safe(ok), "`{ok}` is a safe name");
    }
    for bad in [
        "", "../x", "a/b", "a b", "a;b", "a&b", "a|b", "$(x)", "a`b", "a'b", "a\"b", "a\nb",
    ] {
        assert!(!script_name_is_safe(bad), "`{bad:?}` is not a safe name");
    }
}

#[test]
fn script_invocation_skips_sudo_and_unknown_scripts() {
    let exists = |n: &str| n == "restart.sh";
    assert_eq!(
        script_invocation("restart.sh --now", exists),
        Some(("restart.sh".to_string(), " --now".to_string())),
        "a bare script name followed by its arguments"
    );
    assert_eq!(
        script_invocation("restart.sh", exists),
        Some(("restart.sh".to_string(), String::new())),
        "a bare script name with no arguments"
    );
    assert_eq!(
        script_invocation("sudo restart.sh --now", exists),
        None,
        "sudo is never staged"
    );
    assert_eq!(
        script_invocation("unknown.sh --flag", exists),
        None,
        "an unknown script is an ordinary command"
    );
    assert_eq!(
        script_invocation("ls -la", exists),
        None,
        "a basename that is not a script is an ordinary command"
    );
}

#[test]
fn script_invocation_accepts_an_absolute_path_under_scripts_dir() {
    let _home = crate::test_home_guard();
    let exists = |n: &str| n == "restart.sh";
    let cmd = format!(
        "{}/restart.sh --now",
        crate::config::scripts_dir().display()
    );
    assert_eq!(
        script_invocation(&cmd, exists),
        Some(("restart.sh".to_string(), " --now".to_string())),
        "a resolved path inside the scripts directory stages like a bare name"
    );
}

#[test]
fn script_invocation_rejects_an_absolute_path_outside_scripts_dir() {
    let exists = |n: &str| n == "restart.sh";
    assert_eq!(
        script_invocation("/usr/bin/restart.sh --now", exists),
        None,
        "an absolute path outside the scripts directory is never staged"
    );
}

fn spawn_probe(kind: std::io::ErrorKind) -> Probe {
    Probe {
        spawn_error: Some(kind),
        exit_ok: false,
        stdout: String::new(),
        stderr: String::new(),
    }
}

pub(crate) fn profile(allow: &[&str], deny: &[&str]) -> SandboxProfile {
    SandboxProfile {
        network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
            allow: allow.iter().map(|s| s.to_string()).collect(),
            deny: deny.iter().map(|s| s.to_string()).collect(),
        }),
        ..SandboxProfile::default()
    }
}

pub(crate) fn none_profile() -> SandboxProfile {
    SandboxProfile::default()
}

#[test]
fn sandbox_name_prefixes_by_kind() {
    assert_eq!(sandbox_name(SandboxKind::Ghost, "r1"), "de-ghost-r1");
    assert_eq!(sandbox_name(SandboxKind::Chat, "s1"), "de-chat-s1");
}

#[test]
fn sandbox_name_sanitizes_the_id() {
    assert_eq!(
        sandbox_name(SandboxKind::Ghost, "Run_7.x/y z"),
        "de-ghost-run-7-x-y-z"
    );
    assert_eq!(sandbox_name(SandboxKind::Ghost, "é"), "de-ghost--");
    assert_eq!(sandbox_name(SandboxKind::Ghost, ""), "de-ghost-x");
}

#[test]
fn sandbox_name_caps_at_63_characters() {
    let id = "a".repeat(100);
    let name = sandbox_name(SandboxKind::Ghost, &id);
    assert_eq!(name.len(), 63);
    assert!(name.starts_with("de-ghost-"));
}

#[test]
fn sandbox_name_never_contains_an_underscore() {
    for id in ["a_b", "__", "x_y_z"] {
        let name = sandbox_name(SandboxKind::Ghost, id);
        assert!(!name.contains('_'), "id `{id}` gave `{name}`");
    }
}

#[test]
fn is_daemon_sandbox_matches_only_daemon_prefixes() {
    for name in ["de-ghost-r1", "de-chat-s1", "de-fit-x"] {
        assert!(is_daemon_sandbox(name), "`{name}` should match");
    }
    for name in [
        "de-probe-a",
        "de-ghost",
        "my-de-ghost-1",
        "De-Ghost-1",
        "claude-daemoneye",
    ] {
        assert!(!is_daemon_sandbox(name), "`{name}` should not match");
    }
}

#[test]
fn cloud_names_are_daemon_sandboxes_and_only_they_are_cloud() {
    assert_eq!(sandbox_name(SandboxKind::CloudGhost, "r1"), "de-cloud-r1");
    assert_eq!(
        sandbox_name(SandboxKind::CloudGhost, "Run_7.x/y z"),
        "de-cloud-run-7-x-y-z",
        "the cloud id sanitises and caps like the others"
    );
    let id = "a".repeat(100);
    let name = sandbox_name(SandboxKind::CloudGhost, &id);
    assert_eq!(name.len(), 63);
    assert!(name.starts_with("de-cloud-"));

    assert!(is_daemon_sandbox("de-cloud-r1"));
    assert!(is_cloud_sandbox("de-cloud-r1"));
    for name in ["de-ghost-r1", "de-chat-s1", "de-cloud-r1"] {
        assert!(is_daemon_sandbox(name), "`{name}` is a daemon sandbox");
    }
    for name in [
        "de-ghost-r1",
        "de-chat-s1",
        "de-cloudx",
        "cloud-x",
        "my-de-cloud-x",
    ] {
        assert!(!is_cloud_sandbox(name), "`{name}` is not a cloud name");
    }
}

#[test]
fn fit_sandboxes_are_daemon_sandboxes_and_not_cloud() {
    assert_eq!(sandbox_name(SandboxKind::Fit, "Ab_1"), "de-fit-ab-1");
    let name = sandbox_name(SandboxKind::Fit, "Ab_1");
    assert!(is_daemon_sandbox(&name), "`{name}` is a daemon sandbox");
    assert!(is_fit_sandbox(&name), "`{name}` is a fit sandbox");
    assert!(!is_cloud_sandbox(&name), "`{name}` is not a cloud name");
    for name in ["de-ghost-r1", "de-fitx", "my-de-fit-1"] {
        assert!(!is_fit_sandbox(name), "`{name}` is not a fit sandbox");
    }
}

#[test]
fn network_plan_none_ignores_lists() {
    let p = none_profile();
    assert_eq!(network_plan(&p), Ok(NetworkPlan::None));
}

#[test]
fn network_plan_proxy_copies_and_trims() {
    let p = profile(&[" a.example ", "", "  "], &["b.example"]);
    assert_eq!(
        network_plan(&p),
        Ok(NetworkPlan::Proxy {
            allow: vec!["a.example".to_string()],
            deny: vec!["b.example".to_string()],
        })
    );
}

#[test]
fn create_args_proxy_with_no_deny_has_no_deny_flag() {
    let plan = NetworkPlan::Proxy {
        allow: vec!["a.example".to_string()],
        deny: vec![],
    };
    let argv = create_args(
        "n",
        &plan,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    assert!(!argv.iter().any(|a| a == "--deny-network"));
}

#[test]
fn create_args_always_pulls_missing_and_ends_with_shell() {
    let plans = [
        NetworkPlan::None,
        NetworkPlan::Proxy {
            allow: vec!["a.example".to_string()],
            deny: vec!["b.example".to_string()],
        },
    ];
    for plan in &plans {
        let argv = create_args(
            "n",
            plan,
            &CreateShape::Local {
                memory: "1g".to_string(),
                cpus: 2.0,
            },
            "shell",
            &["daemoneye".to_string()],
            &Default::default(),
        );
        assert_eq!(argv.last().unwrap(), "shell");
        let i = argv.iter().position(|a| a == "--pull").unwrap();
        assert_eq!(argv[i + 1], "missing");
    }
}

#[test]
fn create_args_renders_cpus_as_an_integer() {
    let plan = NetworkPlan::None;
    for (cpus, expected) in [
        (2.0, "2"),
        (1.5, "2"),
        (0.0, "1"),
        (-3.0, "1"),
        (f64::NAN, "1"),
        (f64::INFINITY, "1"),
    ] {
        let argv = create_args(
            "n",
            &plan,
            &CreateShape::Local {
                memory: "1g".to_string(),
                cpus,
            },
            "shell",
            &["daemoneye".to_string()],
            &Default::default(),
        );
        let i = argv.iter().position(|a| a == "--cpus").unwrap();
        assert_eq!(argv[i + 1], expected, "cpus {cpus}");
        assert!(!argv[i + 1].contains('.'), "cpus {cpus} has a decimal");
    }
}

#[test]
fn create_args_puts_the_daemoneye_mixin_first_and_the_workload_last() {
    let argv = create_args(
        "de-ghost-r1",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &[
            "/tmp/kits/daemoneye".to_string(),
            "./extra".to_string(),
            "/tmp/kits/daemoneye".to_string(),
        ],
        &Default::default(),
    );
    let kit_at: Vec<usize> = argv
        .iter()
        .enumerate()
        .filter(|(_, a)| a.as_str() == "--kit")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        kit_at,
        vec![12, 14],
        "two --kit flags, after the base flags and --static-mcp none: {argv:?}"
    );
    assert_eq!(argv[13], "/tmp/kits/daemoneye", "daemoneye first: {argv:?}");
    assert_eq!(argv[15], "./extra", "the profile mixin second: {argv:?}");
    assert_eq!(
        argv.last().unwrap(),
        "shell",
        "the workload is the last positional: {argv:?}"
    );
    assert_eq!(
        argv.iter()
            .filter(|a| a.as_str() == "/tmp/kits/daemoneye")
            .count(),
        1,
        "a mixin that repeats the daemoneye reference is passed once: {argv:?}"
    );
}

#[test]
fn create_args_qualifies_kit_args_by_kit_name() {
    let mut args = std::collections::BTreeMap::new();
    let mut argkit = std::collections::BTreeMap::new();
    argkit.insert("verbose".to_string(), "true".to_string());
    args.insert("argkit".to_string(), argkit);
    let mut daemoneye = std::collections::BTreeMap::new();
    daemoneye.insert("level".to_string(), "debug".to_string());
    args.insert("daemoneye".to_string(), daemoneye);
    let argv = create_args(
        "n",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["/tmp/kits/daemoneye".to_string()],
        &args,
    );
    let qualified: Vec<&String> = argv
        .iter()
        .skip_while(|a| a.as_str() != "--kit-arg")
        .collect();
    assert_eq!(
        qualified,
        vec![
            &"--kit-arg".to_string(),
            &"argkit.verbose=true".to_string(),
            &"--kit-arg".to_string(),
            &"daemoneye.level=debug".to_string(),
            &"--deny-network".to_string(),
            &"**".to_string(),
            &"shell".to_string(),
        ],
        "each argument is <kit>.<arg>=<value>, sorted by kit then argument: {argv:?}"
    );
    let workload = argv.last().unwrap();
    assert_eq!(
        workload, "shell",
        "kit args come before the workload: {argv:?}"
    );
    assert!(
        argv.iter().position(|a| a == "--deny-network").unwrap()
            > argv.iter().position(|a| a == "--kit-arg").unwrap(),
        "network flags come after the kit args: {argv:?}"
    );
}

#[test]
fn command_timeout_gives_create_ten_minutes_and_the_rest_ten_seconds() {
    assert_eq!(
        sbx::command_timeout(&["create".to_string(), "--name".to_string(), "x".to_string()]),
        std::time::Duration::from_secs(600),
        "a create may pull a cold kit, which takes minutes"
    );
    assert_eq!(
        sbx::command_timeout(&["exec".to_string(), "de-x".to_string(), "sh".to_string()]),
        std::time::Duration::from_secs(10),
        "every other command keeps the 10 s bound"
    );
    assert_eq!(
        sbx::command_timeout(&[]),
        std::time::Duration::from_secs(10),
        "an empty argv is not a create"
    );
}

#[test]
fn command_timeout_gives_a_trial_exec_the_trial_bound() {
    let trial_exec = [
        "exec".to_string(),
        "de-fit-t1".to_string(),
        "bash".to_string(),
        "-c".to_string(),
        "x".to_string(),
    ];
    assert_eq!(
        sbx::command_timeout(&trial_exec),
        std::time::Duration::from_secs(crate::shell::TRIAL_RUN_SECS),
        "a trial's exec of a de-fit-* sandbox runs a script, not a probe"
    );
    for argv in [
        vec![
            "exec".to_string(),
            "de-ghost-r1".to_string(),
            "sh".to_string(),
        ],
        vec![
            "cp".to_string(),
            "/h/x".to_string(),
            "de-fit-t1:/de/scripts/x".to_string(),
        ],
    ] {
        assert_eq!(
            sbx::command_timeout(&argv),
            std::time::Duration::from_secs(10),
            "a non-exec, or an exec of a non-fit sandbox, keeps the 10 s bound: {argv:?}"
        );
    }
    assert_eq!(
        sbx::command_timeout(&[
            "create".to_string(),
            "--name".to_string(),
            "de-fit-t1".to_string()
        ]),
        std::time::Duration::from_secs(600),
        "a create keeps the 600 s bound even for a fit sandbox"
    );
}

#[test]
fn create_args_suppress_progress_without_q() {
    let argv = create_args(
        "n",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    assert!(
        argv.contains(&"--no-progress".to_string()),
        "v0.54.1's create suppresses progress with --no-progress: {argv:?}"
    );
    assert!(
        !argv.contains(&"-q".to_string()),
        "-q no longer exists on create: {argv:?}"
    );
    assert!(
        !argv.iter().any(|a| a.starts_with('-') && a.contains('q')),
        "no flag carries a q shorthand: {argv:?}"
    );
}

#[test]
fn exec_and_policy_args_match_the_measured_shapes() {
    assert_eq!(
        policy_allow_args("de-ghost-r1", "api.github.com"),
        vec![
            "policy",
            "allow",
            "network",
            "--sandbox",
            "de-ghost-r1",
            "api.github.com"
        ]
    );
    assert_eq!(
        shell_exec_args("de-ghost-r1", None),
        vec!["exec", "-it", "de-ghost-r1", "bash"]
    );
    assert_eq!(
        shell_exec_args("de-ghost-r1", Some("/w")),
        vec!["exec", "-it", "-w", "/w", "de-ghost-r1", "bash"]
    );
    assert_eq!(
        exec_args("de-ghost-r1", &["kill", "-STOP", "--", "-42"]),
        vec!["exec", "de-ghost-r1", "kill", "-STOP", "--", "-42"]
    );
}

#[test]
fn stop_and_rm_args_are_empty_for_no_names() {
    assert!(stop_args(&[]).is_empty());
    assert!(rm_args(&[]).is_empty());
    let names = vec!["a".to_string(), "b".to_string()];
    assert_eq!(stop_args(&names), vec!["stop", "a", "b"]);
    assert_eq!(rm_args(&names), vec!["rm", "-f", "a", "b"]);
}

#[test]
fn parse_ls_json_reads_the_captured_v0_54_1_list() {
    let listed = parse_ls_json(include_str!(
        "../../../tests/fixtures/sbx/v0.54.1/ls-one.json"
    ))
    .expect("the captured bare array parses");
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0],
        SandboxInfo {
            name: "de-probe-m45".into(),
            status: "running".into(),
            id: Some("fb811574-b433-427f-b1ee-c65a0615a14d".into()),
        }
    );
}

#[test]
fn parse_ls_json_reads_the_captured_empty_list() {
    assert_eq!(
        parse_ls_json(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/ls-empty.json"
        )),
        Some(vec![])
    );
}

#[test]
fn parse_ls_json_reads_the_v0_56_0_captures() {
    let listed = parse_ls_json(include_str!(
        "../../../tests/fixtures/sbx/v0.56.0/ls-one.json"
    ))
    .expect("the captured bare array parses");
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0],
        SandboxInfo {
            name: "m49-probe-a".into(),
            status: "running".into(),
            id: Some("38239c37-7325-44dd-8bd5-a0b7fae887f4".into()),
        }
    );
    assert_eq!(
        parse_ls_json(include_str!(
            "../../../tests/fixtures/sbx/v0.56.0/ls-empty.json"
        )),
        Some(vec![]),
        "the empty capture reads as no sandboxes"
    );
}

#[test]
fn parse_ls_json_reads_the_v0_57_0_captures() {
    let listed = parse_ls_json(include_str!(
        "../../../tests/fixtures/sbx/v0.57.0/ls-one.json"
    ))
    .expect("the captured bare array parses");
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0],
        SandboxInfo {
            name: "m57-probe-a".into(),
            status: "running".into(),
            id: Some("a9f0d08a-3d9c-4441-aa85-863d3181947d".into()),
        }
    );
    assert_eq!(
        parse_ls_json(include_str!(
            "../../../tests/fixtures/sbx/v0.57.0/ls-stopped.json"
        )),
        Some(vec![SandboxInfo {
            name: "m57-probe-a".into(),
            status: "stopped".into(),
            id: Some("a9f0d08a-3d9c-4441-aa85-863d3181947d".into()),
        }]),
        "the stopped capture reads as one stopped sandbox"
    );
    assert_eq!(
        parse_ls_json(include_str!(
            "../../../tests/fixtures/sbx/v0.57.0/ls-empty.json"
        )),
        Some(vec![]),
        "the empty capture reads as no sandboxes"
    );
}

#[test]
fn parse_ls_json_reads_the_measured_shape() {
    let text = r#"{"sandboxes": [
            {"name": "a", "id": "id-a", "agent": "shell", "status": "running",
             "last_used_at": "t1", "created_at": "t2", "workspaces": ["/w"]},
            {"name": "b", "id": "id-b", "agent": "shell", "status": "exited",
             "last_used_at": "t3", "created_at": "t4"}
        ]}"#;
    let listed = parse_ls_json(text).expect("measured shape parses");
    assert_eq!(listed.len(), 2);
    assert_eq!(
        listed[0],
        SandboxInfo {
            name: "a".into(),
            status: "running".into(),
            id: Some("id-a".into()),
        }
    );
    assert_eq!(
        listed[1],
        SandboxInfo {
            name: "b".into(),
            status: "exited".into(),
            id: Some("id-b".into()),
        }
    );
}

#[test]
fn parse_ls_json_reads_an_empty_list() {
    assert_eq!(parse_ls_json(r#"{"sandboxes": []}"#), Some(Vec::new()));
}

#[test]
fn parse_ls_json_rejects_non_json_and_wrong_shapes() {
    assert_eq!(parse_ls_json("No sandboxes found."), None);
    assert_eq!(parse_ls_json("{}"), None);
    assert_eq!(parse_ls_json("[]"), Some(Vec::new()));
}

#[test]
fn stale_daemon_sandboxes_skips_live_and_foreign() {
    let listed = vec![
        SandboxInfo {
            name: "de-ghost-a".into(),
            status: "running".into(),
            id: None,
        },
        SandboxInfo {
            name: "de-ghost-b".into(),
            status: "running".into(),
            id: None,
        },
        SandboxInfo {
            name: "de-probe-a".into(),
            status: "running".into(),
            id: None,
        },
        SandboxInfo {
            name: "claude-x".into(),
            status: "running".into(),
            id: None,
        },
    ];
    let live = vec!["de-ghost-b".to_string()];
    assert_eq!(
        stale_daemon_sandboxes(&listed, &live),
        vec!["de-ghost-a".to_string()]
    );
}

/// A `de-shell-*` sandbox no live shell names is a sweep target; one a
/// surviving shell still names is kept, and an operator's sandbox is never
/// touched (M50 02b).
#[test]
fn the_startup_sweep_removes_an_unowned_shell_sandbox() {
    let listed = vec![
        SandboxInfo {
            name: "de-shell-aaaaaaaaaaaa".into(),
            status: "running".into(),
            id: None,
        },
        SandboxInfo {
            name: "de-shell-bbbbbbbbbbbb".into(),
            status: "running".into(),
            id: None,
        },
        SandboxInfo {
            name: "mybox".into(),
            status: "running".into(),
            id: None,
        },
    ];
    let live = vec!["de-shell-bbbbbbbbbbbb".to_string()];
    assert_eq!(
        stale_daemon_sandboxes(&listed, &live),
        vec!["de-shell-aaaaaaaaaaaa".to_string()],
        "only the shell sandbox no live shell names is swept; mybox is not ours"
    );
}

/// A kept sandbox (`de-shell-keep-<profile>`) is spared by the sweep in any
/// status: it is removed only by `sbx rm` (M50 11b).
#[test]
fn the_sweep_spares_kept_sandboxes() {
    let listed = vec![
        SandboxInfo {
            name: "de-shell-keep-web".into(),
            status: "stopped".into(),
            id: None,
        },
        SandboxInfo {
            name: "de-shell-0123456789ab".into(),
            status: "running".into(),
            id: None,
        },
        SandboxInfo {
            name: "de-chat-x".into(),
            status: "running".into(),
            id: None,
        },
    ];
    let live: Vec<String> = Vec::new();
    assert_eq!(
        stale_daemon_sandboxes(&listed, &live),
        vec!["de-shell-0123456789ab".to_string(), "de-chat-x".to_string(),],
        "the kept sandbox is spared; the unused random shell and the chat ghost are swept"
    );
}

#[test]
fn classify_preflight_accepts_the_captured_v0_54_1_outputs() {
    let version = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.54.1/version.txt"),
        "",
    );
    let daemon = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"),
        "",
    );
    assert_eq!(
        classify_preflight(&version, &daemon),
        Ok("v0.54.1".to_string())
    );
}

#[test]
fn classify_preflight_accepts_the_captured_v0_55_0_outputs() {
    let version = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.55.0/version.txt"),
        "",
    );
    let daemon = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.55.0/daemon-status-running.json"),
        "",
    );
    assert_eq!(
        classify_preflight(&version, &daemon),
        Ok("v0.55.0".to_string())
    );
}

#[test]
fn classify_preflight_accepts_the_captured_v0_56_0_outputs() {
    let version = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.56.0/version.txt"),
        "",
    );
    let daemon = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.56.0/daemon-status-running.json"),
        "",
    );
    assert_eq!(
        classify_preflight(&version, &daemon),
        Ok("v0.56.0".to_string())
    );
}

#[test]
fn classify_preflight_accepts_the_captured_v0_57_0_outputs() {
    let version = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.57.0/version.txt"),
        "",
    );
    let daemon = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.57.0/daemon-status-running.json"),
        "",
    );
    assert_eq!(
        classify_preflight(&version, &daemon),
        Ok("v0.57.0".to_string())
    );
}

#[test]
fn classify_daemon_reports_the_captured_stopped_json_as_not_running() {
    let daemon = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-stopped.json"),
        "",
    );
    assert_eq!(
        classify_preflight(&probe(true, "sbx version v0.54.1 3df8\n", ""), &daemon),
        Err(SbxUnavailable::DaemonNotRunning {
            detail: "stopped".to_string()
        })
    );
}

#[test]
fn classify_daemon_refuses_the_text_status_line() {
    let daemon = probe(
        true,
        include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.txt"),
        "",
    );
    assert!(matches!(
        classify_preflight(&probe(true, "sbx version v0.54.1 3df8\n", ""), &daemon),
        Err(SbxUnavailable::UnrecognisedDaemonStatus { .. })
    ));
}

#[test]
fn classify_daemon_only_accepts_running() {
    let p = |status: &str| probe(true, &format!(r#"{{"status": "{status}"}}"#), "");
    for status in ["starting", "not running", "Running "] {
        assert!(
            matches!(
                classify_daemon(&p(status)),
                Err(SbxUnavailable::DaemonNotRunning { .. })
            ),
            "`{status}` is not running"
        );
    }
    assert_eq!(classify_daemon(&p("RUNNING")), Ok(()));
}

#[test]
fn classify_daemon_reports_unreadable_output_as_unrecognised() {
    for text in ["", "{}", r#"{"status": 1}"#, "error: socket"] {
        assert!(
            matches!(
                classify_daemon(&probe(true, text, "")),
                Err(SbxUnavailable::UnrecognisedDaemonStatus { .. })
            ),
            "`{text}` is unreadable"
        );
    }
}

#[test]
fn classify_preflight_accepts_the_colonless_version_line() {
    let version = probe(
        true,
        "sbx version v0.54.0 4bec4a5ce093466e54b034146965b143d065dc09\n",
        "",
    );
    let daemon = probe(true, RUNNING_JSON, "");
    assert_eq!(
        classify_preflight(&version, &daemon),
        Ok("v0.54.0".to_string())
    );
}

#[test]
fn classify_preflight_takes_the_first_v_token() {
    let version = probe(true, "sbx version: (beta) v0.60.0 abc\n", "");
    let daemon = probe(true, RUNNING_JSON, "");
    assert_eq!(
        classify_preflight(&version, &daemon),
        Ok("v0.60.0".to_string())
    );
}

#[test]
fn classify_preflight_rejects_a_version_line_without_a_v_token() {
    let daemon = probe(true, RUNNING_JSON, "");
    let version = probe(true, "sbx version 0.54.0\n", "");
    assert_eq!(
        classify_preflight(&version, &daemon),
        Err(SbxUnavailable::UnrecognisedVersion {
            output: "sbx version 0.54.0".to_string()
        })
    );
    let version = probe(true, "sbx versions v1\n", "");
    assert!(matches!(
        classify_preflight(&version, &daemon),
        Err(SbxUnavailable::UnrecognisedVersion { .. })
    ));
}

#[test]
fn classify_preflight_reports_the_version_before_the_daemon() {
    let version = probe(true, "sbx 0.46\n", "");
    let daemon = probe(true, STOPPED_JSON, "");
    assert_eq!(
        classify_preflight(&version, &daemon),
        Err(SbxUnavailable::UnrecognisedVersion {
            output: "sbx 0.46".to_string()
        }),
        "both probes fail: the version probe is reported, as it is checked first"
    );
}

#[test]
fn classify_preflight_accepts_the_measured_outputs() {
    let version = probe(
        true,
        "sbx version v0.54.1 3df896d5784200e8dfe6dca28ebd7102fe064169\n",
        "",
    );
    let daemon = probe(true, RUNNING_JSON, "");
    assert_eq!(
        classify_preflight(&version, &daemon),
        Ok("v0.54.1".to_string())
    );
}

#[test]
fn classify_preflight_maps_each_failure() {
    let daemon = probe(true, RUNNING_JSON, "");
    let version = probe(
        true,
        "sbx version v0.54.1 3df896d5784200e8dfe6dca28ebd7102fe064169\n",
        "",
    );

    // Version probe wins: keychain WARN printed by a still-successful run.
    let warn = probe(
        true,
        "sbx version v0.54.1 x\n",
        "WARN the OS keychain is locked; unlock your keyring and retry\n",
    );
    assert_eq!(
        classify_preflight(&warn, &daemon),
        Err(SbxUnavailable::KeychainLocked)
    );

    let auth = probe(
        true,
        "sbx version v0.54.1 x\n",
        "error: Not authenticated to Docker\n",
    );
    assert_eq!(
        classify_preflight(&auth, &daemon),
        Err(SbxUnavailable::NotAuthenticated)
    );

    let both = probe(
        true,
        "sbx version v0.54.1 x\n",
        "Not authenticated to Docker; the OS keychain is locked\n",
    );
    assert_eq!(
        classify_preflight(&both, &daemon),
        Err(SbxUnavailable::KeychainLocked)
    );

    // Daemon probe wins over a good version probe.
    let daemon_locked = probe(true, RUNNING_JSON, "WARN the OS keychain is locked\n");
    assert_eq!(
        classify_preflight(&version, &daemon_locked),
        Err(SbxUnavailable::KeychainLocked)
    );
    let daemon_auth = probe(true, RUNNING_JSON, "error: Not authenticated to Docker\n");
    assert_eq!(
        classify_preflight(&version, &daemon_auth),
        Err(SbxUnavailable::NotAuthenticated)
    );

    assert_eq!(
        classify_preflight(&spawn_probe(std::io::ErrorKind::NotFound), &daemon),
        Err(SbxUnavailable::NotInstalled)
    );
    assert_eq!(
        classify_preflight(&version, &spawn_probe(std::io::ErrorKind::PermissionDenied)),
        Err(SbxUnavailable::SpawnFailed {
            detail: "PermissionDenied".to_string()
        })
    );

    let stopped = probe(true, STOPPED_JSON, "");
    assert_eq!(
        classify_preflight(&version, &stopped),
        Err(SbxUnavailable::DaemonNotRunning {
            detail: "stopped".to_string()
        })
    );

    let wrong = probe(true, "sbx 0.46\n", "");
    assert_eq!(
        classify_preflight(&wrong, &daemon),
        Err(SbxUnavailable::UnrecognisedVersion {
            output: "sbx 0.46".to_string()
        })
    );
}

#[test]
fn describe_unavailable_names_unrecognised_daemon_output() {
    let msg = describe_unavailable(&SbxUnavailable::UnrecognisedDaemonStatus {
        output: "  Status:  ● running".to_string(),
    });
    assert!(
        msg.contains("daemon status --json"),
        "`{msg}` does not name the probe"
    );
    assert!(
        msg.contains("Status:  ● running"),
        "`{msg}` does not carry the output"
    );
}

#[test]
fn describe_unavailable_names_the_fix() {
    let cases = vec![
        (SbxUnavailable::NotInstalled, vec!["sbx"]),
        (
            SbxUnavailable::SpawnFailed {
                detail: "d".to_string(),
            },
            vec!["d"],
        ),
        (SbxUnavailable::NotAuthenticated, vec!["sbx login"]),
        (SbxUnavailable::KeychainLocked, vec!["keychain", "unlock"]),
        (
            SbxUnavailable::DaemonNotRunning {
                detail: "x".to_string(),
            },
            vec!["sbx daemon start --detach", "x"],
        ),
        (
            SbxUnavailable::UnrecognisedVersion {
                output: "y".to_string(),
            },
            vec!["y"],
        ),
        (
            SbxUnavailable::UnrecognisedDaemonStatus {
                output: "z".to_string(),
            },
            vec!["daemon status --json", "z"],
        ),
        (
            SbxUnavailable::ListFailed {
                detail: "w".to_string(),
            },
            vec!["sbx ls", "w", "sbx diagnose"],
        ),
    ];
    for (reason, must_contain) in cases {
        let msg = describe_unavailable(&reason);
        assert!(
            msg.starts_with("sandbox unavailable: "),
            "`{msg}` has no prefix for {reason:?}"
        );
        for needle in must_contain {
            assert!(
                msg.contains(needle),
                "`{msg}` misses `{needle}` for {reason:?}"
            );
        }
    }
}

#[test]
fn classify_list_reads_the_captured_signed_out_error() {
    let list = probe(
        false,
        "",
        include_str!("../../../tests/fixtures/sbx/v0.54.1/not-signed-in-stderr.txt"),
    );
    assert_eq!(
        classify_list(&list),
        Err(SbxUnavailable::NotAuthenticated),
        "the v0.54.1 signed-out marker, not only the older `Not authenticated to Docker`"
    );
}

#[test]
fn classify_list_reports_other_failures() {
    let list = probe(false, "", "error: something else went wrong\n");
    assert_eq!(
        classify_list(&list),
        Err(SbxUnavailable::ListFailed {
            detail: "error: something else went wrong".to_string()
        }),
        "the detail is the first non-empty stderr line"
    );

    let stdout_only = probe(false, "stdout has it\n", "  \n");
    assert_eq!(
        classify_list(&stdout_only),
        Err(SbxUnavailable::ListFailed {
            detail: "stdout has it".to_string()
        }),
        "no stderr: the first non-empty stdout line is the detail"
    );

    assert_eq!(classify_list(&probe(true, "[]", "")), Ok(()));

    let locked = probe(false, "", "the OS keychain is locked\n");
    assert_eq!(classify_list(&locked), Err(SbxUnavailable::KeychainLocked));
}

#[test]
fn tagged_shell_exec_args_match_the_measured_shape() {
    let argv = tagged_shell_exec_args("de-ghost-r1", "s3", &ExecOpts::default());
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    assert_eq!(
        refs,
        vec!["exec", "-it", "-e", "DE_SHELL=s3", "de-ghost-r1", "bash"]
    );
}

#[test]
fn vm_signal_args_pass_tag_and_op_as_positionals() {
    for (op, word) in [
        (VmOp::Find, "FIND"),
        (VmOp::Stop, "STOP"),
        (VmOp::Cont, "CONT"),
        (VmOp::Hup, "HUP"),
    ] {
        let argv = vm_signal_args("de-ghost-r1", "s3", None, op);
        let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        assert_eq!(
            refs,
            vec![
                "exec",
                "de-ghost-r1",
                "sh",
                "-c",
                VM_SIGNAL_SCRIPT,
                "vmsig",
                "s3",
                word
            ],
            "op {word}"
        );
    }
}

#[test]
fn vm_signal_script_is_valid_posix_sh() {
    let status = std::process::Command::new("sh")
        .args(["-n", "-c", VM_SIGNAL_SCRIPT])
        .status()
        .unwrap_or_else(|e| panic!("sh should spawn: {e}"));
    assert!(status.success(), "sh -n rejected the script: {status}");
}

#[test]
fn vm_signal_script_matches_the_measured_text() {
    for line in [
        r#"[ "$sid" = "$pid" ] || continue"#,
        r#"tr '\0' '\n' 2>/dev/null < "/proc/$ppid/environ" | grep -qx "DE_SHELL=$id" && continue"#,
        r#"[ -n "$bash_pid" ] || { echo "no-shell"; exit 3; }"#,
        r#"STOP) kill -STOP "$bash_pid"; [ "$fg" -gt 0 ] 2>/dev/null && [ "$fg" != "$bash_pid" ] && kill -STOP "-$fg"; echo "stopped bash=$bash_pid fg=$fg";;"#,
    ] {
        assert!(
            VM_SIGNAL_SCRIPT.contains(line),
            "script misses the measured line `{line}`"
        );
    }
}

#[test]
fn parse_vm_find_reads_the_measured_lines() {
    let idle = parse_vm_find("bash=366 fg=366 state=S\n").expect("idle line parses");
    assert_eq!(
        idle,
        VmShellState {
            bash_pid: 366,
            fg_pgid: 366,
            state: 'S'
        }
    );
    assert!(!idle.is_paused());
    assert!(!idle.has_foreground_job());

    let running = parse_vm_find("bash=366 fg=414 state=S").expect("running line parses");
    assert_eq!(running.fg_pgid, 414);
    assert!(running.has_foreground_job());
    assert!(!running.is_paused());

    let paused = parse_vm_find("bash=366 fg=450 state=T").expect("paused line parses");
    assert!(paused.is_paused());
    assert!(paused.has_foreground_job());
}

#[test]
fn parse_vm_find_rejects_other_output() {
    for text in [
        "no-shell",
        "",
        "bash=x fg=1 state=S",
        "bash=1 fg=1",
        "bash=1 fg=1 state=ST",
        "fg=1 bash=1 state=S",
    ] {
        assert_eq!(parse_vm_find(text), None, "text `{text}` should reject");
    }
}

#[test]
fn vm_op_outcome_maps_exit_codes() {
    assert_eq!(
        vm_op_outcome(Some(0), "stopped bash=1 fg=2", ""),
        VmOpOutcome::Done
    );
    assert_eq!(
        vm_op_outcome(Some(3), "no-shell\n", ""),
        VmOpOutcome::NoShell
    );
    assert_eq!(
        vm_op_outcome(Some(3), "other", ""),
        VmOpOutcome::Failed("other".to_string())
    );
    assert_eq!(
        vm_op_outcome(Some(1), "", "error: sandbox 'x' not found"),
        VmOpOutcome::Failed("error: sandbox 'x' not found".to_string())
    );
    assert_eq!(
        vm_op_outcome(None, "", ""),
        VmOpOutcome::Failed("killed by a signal".to_string())
    );
}

#[test]
fn sbx_target_from_host_reads_a_tagged_shell() {
    let args: Vec<String> = tagged_shell_exec_args("de-ghost-r1", "s3", &ExecOpts::default());
    assert_eq!(
        sbx_target_from_host("/usr/bin/sbx", &args),
        Some(SbxTarget {
            sandbox: "de-ghost-r1".to_string(),
            tag: "s3".to_string(),
            user: None
        })
    );
    assert_eq!(
        sbx_target_from_host("sbx", &args),
        Some(SbxTarget {
            sandbox: "de-ghost-r1".to_string(),
            tag: "s3".to_string(),
            user: None
        })
    );
}

#[test]
fn sbx_target_from_host_rejects_everything_else() {
    let tagged: Vec<String> = tagged_shell_exec_args("de-ghost-r1", "s3", &ExecOpts::default());
    assert_eq!(
        sbx_target_from_host("/usr/bin/ssh", &tagged),
        None,
        "wrong program"
    );
    let untagged = vec![
        "exec".to_string(),
        "-it".to_string(),
        "de-ghost-r1".to_string(),
        "bash".to_string(),
    ];
    assert_eq!(sbx_target_from_host("sbx", &untagged), None, "untagged");
    let wrong_var = vec![
        "exec".to_string(),
        "-it".to_string(),
        "-e".to_string(),
        "FOO=s3".to_string(),
        "de-ghost-r1".to_string(),
        "bash".to_string(),
    ];
    assert_eq!(sbx_target_from_host("sbx", &wrong_var), None, "wrong var");
    let empty_tag = vec![
        "exec".to_string(),
        "-it".to_string(),
        "-e".to_string(),
        "DE_SHELL=".to_string(),
        "de-ghost-r1".to_string(),
        "bash".to_string(),
    ];
    assert_eq!(sbx_target_from_host("sbx", &empty_tag), None, "empty tag");
    let seventh: Vec<String> = tagged
        .iter()
        .chain(["extra".to_string()].iter())
        .cloned()
        .collect();
    assert_eq!(sbx_target_from_host("sbx", &seventh), None, "seventh arg");
    assert_eq!(
        sbx_target_from_host("/usr/bin/sbx-helper", &tagged),
        None,
        "sbx-helper program"
    );
}

#[test]
fn sbx_target_round_trips_the_builder() {
    let args = tagged_shell_exec_args("de-chat-x", "s7", &ExecOpts::default());
    assert_eq!(
        sbx_target_from_host("sbx", &args),
        Some(SbxTarget {
            sandbox: "de-chat-x".to_string(),
            tag: "s7".to_string(),
            user: None
        })
    );
}

#[test]
fn policy_log_args_match_the_measured_shape() {
    assert_eq!(
        policy_log_args("de-ghost-r1"),
        vec![
            "policy".to_string(),
            "log".to_string(),
            "de-ghost-r1".to_string(),
            "--json".to_string(),
        ]
    );
}

#[test]
fn parse_policy_log_reads_the_measured_output() {
    let text = r#"{
  "blocked_hosts": [
    {
      "host": "example.com:443",
      "vm_name": "de-probe-audit",
      "proxy_type": "forward",
      "rule": "no applicable policies for op(action=net:connect:tcp, resource=net:domain:example.com:443)",
      "last_seen": "2026-10-07T13:22:09.930609713-07:00",
      "since": "2026-10-07T13:22:09.930609713-07:00",
      "count_since": 1,
      "reason": "No matching allow rule (default deny)"
    }
  ],
  "allowed_hosts": [
    {
      "host": "github.com:443",
      "vm_name": "de-probe-audit",
      "proxy_type": "forward-bypass",
      "rule": "",
      "last_seen": "2026-10-07T13:22:10.315805171-07:00",
      "since": "2026-10-07T13:22:10.315805171-07:00",
      "count_since": 1
    },
    {
      "host": "security.ubuntu.com:80",
      "vm_name": "de-probe-audit",
      "proxy_type": "forward",
      "rule": "",
      "last_seen": "2026-10-07T13:22:10.14940568-07:00",
      "since": "2026-10-07T13:22:10.14940568-07:00",
      "count_since": 1
    },
    {
      "host": "download.docker.com:443",
      "vm_name": "de-probe-audit",
      "proxy_type": "forward-bypass",
      "rule": "",
      "last_seen": "2026-10-07T13:22:09.71884377-07:00",
      "since": "2026-10-07T13:22:09.71884377-07:00",
      "count_since": 1
    }
  ]
}"#;

    let audit = parse_policy_log(text, "de-probe-audit").expect("the measured output parses");

    assert_eq!(
        audit.blocked,
        vec![EgressEntry {
            host: "example.com:443".to_string(),
            vm_name: "de-probe-audit".to_string(),
            count_since: 1,
        }],
        "the blocked host carries its count"
    );
    assert_eq!(audit.allowed.len(), 3, "three allowed hosts");
    assert_eq!(audit.allowed[0].host, "github.com:443");
    assert_eq!(
        audit.allowed[0],
        EgressEntry {
            host: "github.com:443".to_string(),
            vm_name: "de-probe-audit".to_string(),
            count_since: 1,
        },
        "the extra fields, including `reason`, must not break parsing"
    );
}

#[test]
fn parse_policy_log_drops_other_sandboxes_and_rejects_garbage() {
    let text = r#"{"blocked_hosts": [], "allowed_hosts": [
            {"host": "a.example:443", "vm_name": "de-ghost-a", "count_since": 2},
            {"host": "b.example:443", "vm_name": "de-ghost-b", "count_since": 5}
        ]}"#;

    let audit = parse_policy_log(text, "de-ghost-a").expect("the log parses");

    assert_eq!(
        audit,
        EgressAudit {
            allowed: vec![EgressEntry {
                host: "a.example:443".to_string(),
                vm_name: "de-ghost-a".to_string(),
                count_since: 2,
            }],
            blocked: Vec::new(),
        },
        "the entry naming another sandbox is dropped"
    );

    assert_eq!(parse_policy_log("not json", "de-ghost-a"), None);

    assert_eq!(
        parse_policy_log(
            r#"{"blocked_hosts": [], "allowed_hosts": []}"#,
            "de-ghost-a"
        ),
        Some(EgressAudit::default()),
        "a sandbox that never existed still parses to an empty audit"
    );
}

#[test]
fn parse_policy_log_reads_the_captured_v0_54_1_output() {
    let audit = parse_policy_log(
        include_str!("../../../tests/fixtures/sbx/v0.54.1/policy-log-one-blocked.json"),
        "de-probe-m45",
    )
    .expect("the captured v0.54.1 output parses");

    assert!(
        audit.allowed.is_empty(),
        "the captured log allows nothing: {audit:?}"
    );
    assert_eq!(
        audit.blocked,
        vec![EgressEntry {
            host: "example.com:443".to_string(),
            vm_name: "de-probe-m45".to_string(),
            count_since: 2,
        }],
        "the renamed fields (`sandbox_id`, `count`) read into the unchanged Rust names"
    );
}

#[test]
fn parse_policy_log_reads_the_v0_56_0_capture() {
    let audit = parse_policy_log(
        include_str!("../../../tests/fixtures/sbx/v0.56.0/policy-log-one-blocked.json"),
        "m49-probe-a",
    )
    .expect("the captured v0.56.0 output parses");

    assert!(
        audit.allowed.is_empty(),
        "the captured log allows nothing: {audit:?}"
    );
    let hosts = audit
        .blocked
        .iter()
        .map(|e| e.host.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        hosts,
        vec!["example.org:443", "example.com:443"],
        "both blocked hosts read, in capture order: {hosts:?}"
    );
    assert!(
        audit
            .blocked
            .iter()
            .all(|e| e.vm_name == "m49-probe-a" && e.count_since == 1),
        "each entry carries the sandbox and its count: {audit:?}"
    );
}

#[test]
fn parse_policy_log_reads_the_v0_57_0_capture() {
    let audit = parse_policy_log(
        include_str!("../../../tests/fixtures/sbx/v0.57.0/policy-log-one-blocked.json"),
        "m57-probe-a",
    )
    .expect("the captured v0.57.0 output parses");

    assert!(
        audit.allowed.is_empty(),
        "the captured log allows nothing: {audit:?}"
    );
    assert_eq!(
        audit
            .blocked
            .iter()
            .map(|e| (e.host.as_str(), e.vm_name.as_str(), e.count_since))
            .collect::<Vec<_>>(),
        vec![
            ("example.org:443", "m57-probe-a", 1),
            ("example.com:443", "m57-probe-a", 1),
        ],
        "both blocked hosts read, in capture order, with their sandbox and count"
    );
}

#[test]
fn describe_unavailable_tells_how_to_start_the_daemon_detached() {
    let msg = describe_unavailable(&SbxUnavailable::DaemonNotRunning {
        detail: "stopped".to_string(),
    });
    assert!(
        msg.contains("`sbx daemon start --detach`"),
        "the bare `sbx daemon start` runs in the foreground and never returns: {msg}"
    );
}

#[test]
fn parse_policy_log_refuses_an_unreadable_entry() {
    let captured = include_str!("../../../tests/fixtures/sbx/v0.54.1/policy-log-one-blocked.json");
    let renamed = captured.replace("\"count\"", "\"hits\"");
    assert_ne!(captured, renamed, "the fixture carries a `count` field");
    assert_eq!(
        parse_policy_log(&renamed, "de-probe-m45"),
        None,
        "an entry sbx renamed a field in is unreadable, not silently dropped"
    );
}

#[test]
fn parse_policy_log_refuses_json_without_either_list() {
    for text in ["{}", r#"{"hosts": []}"#] {
        assert_eq!(
            parse_policy_log(text, "de-ghost-a"),
            None,
            "`{text}` names neither list under either name: unreadable, not empty"
        );
    }
}

#[test]
fn egress_event_keeps_its_field_names() {
    let audit = parse_policy_log(
        include_str!("../../../tests/fixtures/sbx/v0.54.1/policy-log-one-blocked.json"),
        "de-probe-m45",
    )
    .expect("the captured v0.54.1 output parses");

    let event = egress_event("de-probe-m45", &audit);

    assert_eq!(
        event["blocked"][0]["vm_name"], "de-probe-m45",
        "the sandbox_egress event keeps `vm_name`"
    );
    assert_eq!(
        event["blocked"][0]["count_since"], 2,
        "it keeps `count_since`"
    );
    assert!(
        event["blocked"][0].get("sandbox_id").is_none()
            && event["blocked"][0].get("count").is_none(),
        "no v0.54.1 name leaks into the event: {event}"
    );
}

#[test]
fn egress_summary_lists_hosts_sorted_with_counts() {
    let audit =
        |allowed: Vec<EgressEntry>, blocked: Vec<EgressEntry>| EgressAudit { allowed, blocked };
    let entry = |host: &str, count: u64| EgressEntry {
        host: host.to_string(),
        vm_name: "de-ghost-r1".to_string(),
        count_since: count,
    };

    assert_eq!(
        egress_summary(&audit(
            vec![entry("zeta.io:443", 2), entry("alpha.io:443", 1)],
            vec![entry("example.com:443", 1)],
        )),
        "sandbox egress: allowed alpha.io:443 (1), zeta.io:443 (2); blocked example.com:443 (1)",
        "hosts render sorted by host, each with its count"
    );
    assert_eq!(
        egress_summary(&audit(vec![entry("a.io:443", 3)], Vec::new())),
        "sandbox egress: allowed a.io:443 (3); blocked none",
        "an empty side renders as none"
    );
    assert_eq!(
        egress_summary(&EgressAudit::default()),
        "sandbox egress: no network requests",
        "an empty audit is the no-requests note"
    );
}

#[test]
fn egress_event_carries_the_sandbox_and_hosts() {
    let audit = EgressAudit {
        allowed: vec![EgressEntry {
            host: "github.com:443".to_string(),
            vm_name: "de-ghost-r1".to_string(),
            count_since: 1,
        }],
        blocked: vec![EgressEntry {
            host: "example.com:443".to_string(),
            vm_name: "de-ghost-r1".to_string(),
            count_since: 1,
        }],
    };

    let event = egress_event("de-ghost-r1", &audit);

    assert_eq!(event["sandbox"], "de-ghost-r1");
    assert_eq!(event["allowed"][0]["host"], "github.com:443");
    assert_eq!(event["allowed"][0]["count_since"], 1);
    assert_eq!(event["blocked"].as_array().map(Vec::len), Some(1));
}

#[test]
fn cloud_name_puts_cloud_first_on_every_sandbox_builder() {
    let cloud_name = sandbox_name(SandboxKind::CloudGhost, "r1");
    let local_name = sandbox_name(SandboxKind::Ghost, "r1");
    assert_eq!(cloud_name, "de-cloud-r1");

    let cloud_argv = create_args(
        &cloud_name,
        &NetworkPlan::None,
        &CreateShape::Cloud(CloudPlan {
            ttl: "1h".to_string(),
            size: "medium".to_string(),
            platform: None,
            volumes: Vec::new(),
        }),
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    assert_eq!(cloud_argv.first().map(String::as_str), Some("--cloud"));
    for built in [
        exec_args(&cloud_name, &["sh", "-c", "exit 7"]),
        shell_exec_args(&cloud_name, None),
        shell_exec_args(&cloud_name, Some("/w")),
        tagged_shell_exec_args(&cloud_name, "s3", &ExecOpts::default()),
        stage_cp_args("/h/s.sh", &cloud_name, "/de/scripts/s.sh"),
        policy_log_args(&cloud_name),
        policy_allow_args(&cloud_name, "api.github.com"),
        vm_signal_args(&cloud_name, "s3", None, VmOp::Stop),
    ] {
        assert_eq!(
            built.first().map(String::as_str),
            Some("--cloud"),
            "{built:?} must carry --cloud first for {cloud_name}"
        );
    }

    // The same builders on a de-ghost-* name are unchanged: no --cloud, and
    // the local argv is what it was before this phase.
    assert_eq!(
        exec_args(&local_name, &["sh", "-c", "exit 7"]),
        vec!["exec", "de-ghost-r1", "sh", "-c", "exit 7"]
    );
    assert_eq!(
        shell_exec_args(&local_name, None),
        vec!["exec", "-it", "de-ghost-r1", "bash"]
    );
    assert_eq!(
        tagged_shell_exec_args(&local_name, "s3", &ExecOpts::default()),
        vec!["exec", "-it", "-e", "DE_SHELL=s3", "de-ghost-r1", "bash"]
    );
    assert_eq!(
        stage_cp_args("/h/s.sh", &local_name, "/de/scripts/s.sh"),
        vec!["cp", "/h/s.sh", "de-ghost-r1:/de/scripts/s.sh"]
    );
    assert_eq!(
        policy_log_args(&local_name),
        vec!["policy", "log", "de-ghost-r1", "--json"]
    );
    assert_eq!(
        policy_allow_args(&local_name, "api.github.com"),
        vec![
            "policy",
            "allow",
            "network",
            "--sandbox",
            "de-ghost-r1",
            "api.github.com"
        ]
    );
    assert_eq!(
        vm_signal_args(&local_name, "s3", None, VmOp::Stop)
            .first()
            .map(String::as_str),
        Some("exec")
    );
    assert_eq!(
        sbx::cloud_ls_args(),
        vec!["--cloud", "ls", "--json"],
        "the cloud ls twin"
    );
}

#[test]
fn cloud_secret_builders_put_cloud_before_no_input() {
    let cloud_name = sandbox_name(SandboxKind::CloudGhost, "s");
    let secret = crate::config::SandboxSecret {
        service: Some("github".to_string()),
        ..Default::default()
    };
    let (set_args, stdin) = secret_set_args(&cloud_name, &secret);
    assert_eq!(
        set_args[..2],
        ["--cloud".to_string(), "--no-input".to_string()],
        "--cloud before --no-input: {set_args:?}"
    );
    assert!(stdin);

    assert_eq!(
        sbx::cloud_secret_ls_all_args(),
        vec!["--cloud", "secret", "ls", "--json"]
    );
    assert_eq!(
        sbx::cloud_secret_ls_global_args(),
        vec!["--cloud", "secret", "ls", "-g", "--json"]
    );

    // The local builders are unchanged.
    let local_name = sandbox_name(SandboxKind::Ghost, "s");
    let (local_args, _) = secret_set_args(&local_name, &secret);
    assert_eq!(
        local_args.first().map(String::as_str),
        Some("--no-input"),
        "a local set starts with --no-input, as before: {local_args:?}"
    );
}

#[test]
fn rm_and_stop_args_take_cloud_for_cloud_names() {
    let cloud = vec![sandbox_name(SandboxKind::CloudGhost, "r1")];
    assert_eq!(stop_args(&cloud), vec!["--cloud", "stop", "de-cloud-r1"]);
    assert_eq!(rm_args(&cloud), vec!["--cloud", "rm", "-f", "de-cloud-r1"]);
    let many = vec![
        sandbox_name(SandboxKind::CloudGhost, "r1"),
        sandbox_name(SandboxKind::CloudGhost, "r2"),
    ];
    assert_eq!(
        stop_args(&many),
        vec!["--cloud", "stop", "de-cloud-r1", "de-cloud-r2"]
    );
    assert_eq!(
        rm_args(&many),
        vec!["--cloud", "rm", "-f", "de-cloud-r1", "de-cloud-r2"]
    );

    // Local names are unchanged.
    let local = vec!["de-ghost-r1".to_string(), "de-chat-s1".to_string()];
    assert_eq!(stop_args(&local), vec!["stop", "de-ghost-r1", "de-chat-s1"]);
    assert_eq!(
        rm_args(&local),
        vec!["rm", "-f", "de-ghost-r1", "de-chat-s1"]
    );
}

fn cloud_profile_with(ttl_secs: u64, size: crate::config::CloudSize) -> SandboxProfile {
    SandboxProfile {
        cloud: Some(crate::config::CloudProfile {
            ttl: crate::config::ConfigDuration::from_secs(ttl_secs),
            size,
            ..Default::default()
        }),
        ..SandboxProfile::default()
    }
}

#[test]
fn the_cloud_plan_carries_platform_and_volumes() {
    let mut p = cloud_profile_with(1800, crate::config::CloudSize::Small);
    let cloud = p.cloud.as_mut().expect("the profile is cloud");
    cloud.platform = Some("linux/arm64".to_string());
    cloud.volumes = vec!["cache:/cache".to_string(), "data:/data".to_string()];
    assert_eq!(
        sbx::cloud_plan(&p),
        Ok(Some(CloudPlan {
            ttl: "30m".to_string(),
            size: "small".to_string(),
            platform: Some("linux/arm64".to_string()),
            volumes: vec!["cache:/cache".to_string(), "data:/data".to_string()],
        })),
        "the plan copies the platform and the volumes, in order"
    );
}

#[test]
fn a_cloud_create_sends_the_size_as_type() {
    let argv = create_args(
        "de-cloud-x",
        &NetworkPlan::None,
        &CreateShape::Cloud(CloudPlan {
            ttl: "30m".to_string(),
            size: "medium".to_string(),
            platform: None,
            volumes: Vec::new(),
        }),
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    assert_eq!(
        refs,
        vec![
            "--cloud",
            "create",
            "--name",
            "de-cloud-x",
            "--no-progress",
            "--ttl",
            "30m",
            "--on-timeout",
            "delete",
            "--type",
            "medium",
            "--kit",
            "daemoneye",
            "--deny-network",
            "**",
            "shell",
        ],
        "the size goes to sbx as `--type medium`, with no `--cpus` and no `--memory`"
    );
}

#[test]
fn a_cloud_create_sends_platform_and_volumes() {
    let shape = |platform: Option<&str>, volumes: &[&str]| {
        CreateShape::Cloud(CloudPlan {
            ttl: "30m".to_string(),
            size: "small".to_string(),
            platform: platform.map(str::to_string),
            volumes: volumes.iter().map(|v| v.to_string()).collect(),
        })
    };
    let name = sandbox_name(SandboxKind::CloudGhost, "x");
    assert_eq!(name, "de-cloud-x");
    let argv = create_args(
        &name,
        &NetworkPlan::None,
        &shape(Some("linux/arm64"), &["cache:/cache", "data:/data"]),
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    assert_eq!(
        refs,
        vec![
            "--cloud",
            "create",
            "--name",
            "de-cloud-x",
            "--no-progress",
            "--ttl",
            "30m",
            "--on-timeout",
            "delete",
            "--type",
            "small",
            "--platform",
            "linux/arm64",
            "-v",
            "cache:/cache",
            "-v",
            "data:/data",
            "--kit",
            "daemoneye",
            "--deny-network",
            "**",
            "shell",
        ],
        "`--platform` then one `-v` per volume, right after `--type`"
    );

    let argv = create_args(
        &name,
        &NetworkPlan::None,
        &shape(None, &[]),
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    assert_eq!(
        refs,
        vec![
            "--cloud",
            "create",
            "--name",
            "de-cloud-x",
            "--no-progress",
            "--ttl",
            "30m",
            "--on-timeout",
            "delete",
            "--type",
            "small",
            "--kit",
            "daemoneye",
            "--deny-network",
            "**",
            "shell",
        ],
        "no `--platform` and no `-v` when neither is set"
    );
}

#[test]
fn cloud_create_carries_ttl_on_timeout_delete_and_a_shape() {
    let cloud = cloud_profile_with(3600, crate::config::CloudSize::Small);
    let plan = sbx::cloud_plan(&cloud)
        .expect("a good cloud profile plans")
        .expect("…with a plan");
    let name = sandbox_name(SandboxKind::CloudGhost, "r1");
    let argv = create_args(
        &name,
        &NetworkPlan::None,
        &CreateShape::Cloud(plan),
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    assert_eq!(
        refs,
        vec![
            "--cloud",
            "create",
            "--name",
            "de-cloud-r1",
            "--no-progress",
            "--ttl",
            "1h",
            "--on-timeout",
            "delete",
            "--type",
            "small",
            "--kit",
            "daemoneye",
            "--deny-network",
            "**",
            "shell",
        ],
        "the cloud create carries the ttl, the delete-on-timeout, the small shape, no --pull"
    );
}

#[test]
fn cloud_create_puts_allow_hosts_on_create() {
    let mut proxy = profile(&["a.example", "b.example"], &["c.example"]);
    proxy.cloud = Some(crate::config::CloudProfile::default());
    let plan = sbx::cloud_plan(&proxy)
        .expect("a good cloud profile plans")
        .expect("…with a plan");
    let name = sandbox_name(SandboxKind::CloudGhost, "r1");
    let argv = create_args(
        &name,
        &sbx::network_plan(&proxy).expect("proxy is a known mode"),
        &CreateShape::Cloud(plan),
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    assert!(
        !refs.contains(&"policy"),
        "a cloud create needs no post-create policy call: {refs:?}"
    );
    let allow_pos = argv
        .iter()
        .position(|a| a == "--allow-network")
        .expect("allow hosts go on the create");
    assert_eq!(
        &refs[allow_pos..allow_pos + 4],
        &[
            "--allow-network",
            "a.example",
            "--allow-network",
            "b.example"
        ],
        "one --allow-network per host: {refs:?}"
    );
    assert_eq!(
        argv.iter()
            .filter(|a| a.as_str() == "--deny-network")
            .count(),
        1,
        "deny stays --deny-network: {refs:?}"
    );
    assert_eq!(
        argv.iter()
            .rev()
            .take(3)
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["shell", "b.example", "--allow-network"],
        "the workload is last, after the deny and allow flags"
    );

    let argv = create_args(
        &name,
        &NetworkPlan::None,
        &CreateShape::Cloud(CloudPlan {
            ttl: "1h".to_string(),
            size: "small".to_string(),
            platform: None,
            volumes: Vec::new(),
        }),
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    assert!(
        argv.contains(&"--deny-network".to_string()) && argv.contains(&"**".to_string()),
        "`none` stays --deny-network **: {argv:?}"
    );
    assert!(!argv.contains(&"--allow-network".to_string()));
}

#[test]
fn included_is_a_cloud_size() {
    let sized: crate::config::Config =
        toml::from_str("[sandbox.profile.ci]\ncloud = { ttl = \"1h\", size = \"included\" }\n")
            .unwrap_or_else(|e| panic!("`included` loads: {e}"));
    assert_eq!(
        sized.sandbox.profile["ci"].cloud.as_ref().map(|c| c.size),
        Some(crate::config::CloudSize::Included),
        "`included` loads as CloudSize::Included"
    );
    assert_eq!(
        sbx::cloud_plan(&sized.sandbox.profile["ci"]),
        Ok(Some(CloudPlan {
            ttl: "1h".to_string(),
            size: "included".to_string(),
            platform: None,
            volumes: Vec::new()
        })),
        "the plan carries the included size whole"
    );
}

#[test]
fn cloud_plan_maps_a_local_profile_to_none_and_a_cloud_one_to_its_shape() {
    let local = SandboxProfile::default();
    assert_eq!(sbx::cloud_plan(&local), Ok(None));

    let p = cloud_profile_with(1800, crate::config::CloudSize::Small);
    assert_eq!(
        sbx::cloud_plan(&p),
        Ok(Some(CloudPlan {
            ttl: "30m".to_string(),
            size: "small".to_string(),
            platform: None,
            volumes: Vec::new()
        }))
    );

    use crate::config::CloudSize as Cs;
    for size in [Cs::Micro, Cs::Small, Cs::Medium, Cs::Large, Cs::Xl] {
        let p = cloud_profile_with(3600, size);
        assert!(sbx::cloud_plan(&p).is_ok(), "{size:?} is a billable shape");
    }

    let zero = cloud_profile_with(0, Cs::Small);
    let err = sbx::cloud_plan(&zero).expect_err("a zero ttl is refused");
    assert!(err.contains("ttl"), "`{err}` names the bad key");
}

#[test]
fn command_timeout_reads_past_cloud() {
    let cloud_create = vec![
        "--cloud".to_string(),
        "create".to_string(),
        "--name".to_string(),
        "de-cloud-r1".to_string(),
    ];
    assert_eq!(
        sbx::command_timeout(&cloud_create),
        std::time::Duration::from_secs(600),
        "a cloud create gets the create bound"
    );
    let cloud_exec = vec![
        "--cloud".to_string(),
        "--no-input".to_string(),
        "secret".to_string(),
        "ls".to_string(),
    ];
    assert_eq!(
        sbx::command_timeout(&cloud_exec),
        std::time::Duration::from_secs(10),
        "a cloud non-create keeps the 10 s bound"
    );
}

#[test]
fn sbx_target_from_host_reads_a_cloud_tagged_shell() {
    let cloud_name = sandbox_name(SandboxKind::CloudGhost, "r1");
    let args = tagged_shell_exec_args(&cloud_name, "s3", &ExecOpts::default());
    assert_eq!(
        args.first().map(String::as_str),
        Some("--cloud"),
        "the builder emits the cloud form"
    );
    assert_eq!(
        sbx_target_from_host("/usr/bin/sbx", &args),
        Some(SbxTarget {
            sandbox: cloud_name.clone(),
            tag: "s3".to_string(),
            user: None
        })
    );

    // A `--cloud` anywhere else, or doubled, is refused.
    let mut doubled = vec!["--cloud".to_string()];
    doubled.extend(args.iter().cloned());
    assert_eq!(
        sbx_target_from_host("sbx", &doubled),
        None,
        "a doubled --cloud is not a shape we act on"
    );
    let mut misplaced = args.clone();
    misplaced.insert(2, "--cloud".to_string());
    assert_eq!(
        sbx_target_from_host("sbx", &misplaced),
        None,
        "a --cloud after exec is refused"
    );
    // A cloud-prefixed argv naming a local sandbox is refused too.
    let mut local_prefixed = vec!["--cloud".to_string()];
    local_prefixed.extend(tagged_shell_exec_args(
        "de-ghost-r1",
        "s3",
        &ExecOpts::default(),
    ));
    assert_eq!(
        sbx_target_from_host("sbx", &local_prefixed),
        None,
        "--cloud exec de-ghost-r1 is not a real shape"
    );
}

#[test]
fn parse_ls_json_reads_the_cloud_id() {
    let listed = parse_ls_json(include_str!(
        "../../../tests/fixtures/sbx/v0.55.0/cloud-ls-one.json"
    ))
    .expect("the cloud row parses");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "de-probe-m45c");
    assert_eq!(
        listed[0].id.as_deref(),
        Some("sbx_001m8z38c3dd5tbxvxpzhmrshw2"),
        "the cloud row's sbx_… id is read"
    );
}

#[test]
fn parse_secret_ls_reads_the_cloud_shape() {
    let stored = parse_secret_ls(include_str!(
        "../../../tests/fixtures/sbx/v0.55.0/cloud-secret-ls-sandbox.json"
    ))
    .expect("the cloud custom capture parses");
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].scope, "de-probe-c4");
    match &stored[0].kind {
        StoredKind::Custom {
            env,
            targets,
            placeholder,
            name,
        } => {
            assert_eq!(env, "DE_TEST_KEY");
            assert_eq!(targets, &vec!["api.example.com".to_string()]);
            assert_eq!(placeholder, "sbx-cs-KKgIZVmy2HW5BmwC");
            assert_eq!(name.as_deref(), Some("api-example-com"));
        }
        other => panic!("a custom entry, got {other:?}"),
    }

    let service = parse_secret_ls(include_str!(
        "../../../tests/fixtures/sbx/v0.55.0/cloud-secret-ls-service.json"
    ))
    .expect("the cloud service capture parses");
    assert_eq!(
        service[0].kind,
        StoredKind::Service {
            name: "github".to_string()
        },
        "secret_type token is a service secret"
    );

    let empty = parse_secret_ls(include_str!(
        "../../../tests/fixtures/sbx/v0.55.0/cloud-secret-ls-global.json"
    ))
    .expect("the empty cloud capture parses");
    assert!(empty.is_empty(), "an empty cloud listing is an empty list");
}

#[test]
fn parse_secret_ls_local_shape_is_unchanged() {
    let stored = parse_secret_ls(include_str!(
        "../../../tests/fixtures/sbx/v0.55.0/secret-ls-sandbox.json"
    ))
    .expect("the local capture parses");
    assert_eq!(stored.len(), 2);
    assert_eq!(
        stored[0].kind,
        StoredKind::Service {
            name: "github".to_string()
        }
    );
    match &stored[1].kind {
        StoredKind::Custom {
            env,
            targets,
            placeholder,
            name,
        } => {
            assert_eq!(env, "DE_TEST_KEY");
            assert_eq!(targets, &vec!["api.example.com".to_string()]);
            assert_eq!(placeholder, "sbx-cs-JVVBy80kcXS6JzhC");
            assert_eq!(name, &None, "a local listing has no listed name");
        }
        other => panic!("a custom entry, got {other:?}"),
    }
}

#[test]
fn cloud_secret_rm_uses_the_name_never_the_placeholder() {
    let cloud_name = sandbox_name(SandboxKind::CloudGhost, "r1");
    let service = StoredSecret {
        scope: cloud_name.clone(),
        kind: StoredKind::Service {
            name: "github".to_string(),
        },
    };
    assert_eq!(
        sbx::secret_rm_args(&cloud_name, &service),
        Some(vec![
            "--cloud".to_string(),
            "--no-input".to_string(),
            "secret".to_string(),
            "rm".to_string(),
            "github".to_string(),
            "--sandbox".to_string(),
            cloud_name.clone(),
            "-f".to_string(),
        ]),
        "a cloud service secret is removed by name"
    );

    let custom = StoredSecret {
        scope: cloud_name.clone(),
        kind: StoredKind::Custom {
            env: "DE_TEST_KEY".to_string(),
            targets: vec!["api.example.com".to_string()],
            placeholder: "sbx-cs-KKgIZVmy2HW5BmwC".to_string(),
            name: Some("api-example-com".to_string()),
        },
    };
    let argv = sbx::secret_rm_args(&cloud_name, &custom).expect("a named custom removes");
    assert!(
        !argv.contains(&"--placeholder".to_string()),
        "--placeholder is refused in cloud: {argv:?}"
    );
    assert_eq!(
        argv,
        vec![
            "--cloud".to_string(),
            "--no-input".to_string(),
            "secret".to_string(),
            "rm".to_string(),
            "api-example-com".to_string(),
            "--sandbox".to_string(),
            cloud_name.clone(),
            "-f".to_string(),
        ]
    );

    let nameless = StoredSecret {
        scope: cloud_name.clone(),
        kind: StoredKind::Custom {
            env: "DE_TEST_KEY".to_string(),
            targets: vec!["api.example.com".to_string()],
            placeholder: "sbx-cs-KKgIZVmy2HW5BmwC".to_string(),
            name: None,
        },
    };
    assert_eq!(
        sbx::secret_rm_args(&cloud_name, &nameless),
        None,
        "a cloud custom secret with no listed name cannot be removed by name"
    );

    // The local form is unchanged: --placeholder, no --cloud.
    let local = "de-ghost-r1".to_string();
    let argv = sbx::secret_rm_args(&local, &custom).expect("a local custom removes");
    assert_eq!(
        argv,
        vec![
            "--no-input".to_string(),
            "secret".to_string(),
            "rm".to_string(),
            "--placeholder".to_string(),
            "sbx-cs-KKgIZVmy2HW5BmwC".to_string(),
            "--sandbox".to_string(),
            local,
            "-f".to_string(),
        ]
    );
}

// ── exec options (M50 10b)

use crate::shell::sbx::ExecOpts;

#[test]
fn a_tagged_shell_carries_the_exec_opts() {
    let both = ExecOpts {
        workdir: Some("/srv".to_string()),
        user: Some("root".to_string()),
    };
    let argv = tagged_shell_exec_args("de-ghost-r1", "s3", &both);
    assert_eq!(
        argv,
        vec![
            "exec",
            "-it",
            "-e",
            "DE_SHELL=s3",
            "-u",
            "root",
            "-w",
            "/srv",
            "de-ghost-r1",
            "bash"
        ],
        "user then workdir, after the tag and before the sandbox"
    );
    let user_only = ExecOpts {
        workdir: None,
        user: Some("root".to_string()),
    };
    assert_eq!(
        tagged_shell_exec_args("de-ghost-r1", "s3", &user_only),
        vec![
            "exec",
            "-it",
            "-e",
            "DE_SHELL=s3",
            "-u",
            "root",
            "de-ghost-r1",
            "bash"
        ],
        "the user pair alone"
    );
    let workdir_only = ExecOpts {
        workdir: Some("/srv".to_string()),
        user: None,
    };
    assert_eq!(
        tagged_shell_exec_args("de-ghost-r1", "s3", &workdir_only),
        vec![
            "exec",
            "-it",
            "-e",
            "DE_SHELL=s3",
            "-w",
            "/srv",
            "de-ghost-r1",
            "bash"
        ],
        "the workdir pair alone"
    );
    assert_eq!(
        tagged_shell_exec_args("de-ghost-r1", "s3", &ExecOpts::default()),
        vec!["exec", "-it", "-e", "DE_SHELL=s3", "de-ghost-r1", "bash"],
        "neither option leaves today's argv"
    );
}

#[test]
fn a_tagged_shell_with_exec_opts_is_still_a_target() {
    let both = ExecOpts {
        workdir: Some("/srv".to_string()),
        user: Some("root".to_string()),
    };
    let argv = tagged_shell_exec_args("de-ghost-r1", "s3", &both);
    assert_eq!(
        sbx_target_from_host("/usr/bin/sbx", &argv),
        Some(SbxTarget {
            sandbox: "de-ghost-r1".to_string(),
            tag: "s3".to_string(),
            user: Some("root".to_string())
        }),
        "both options parse back, user set"
    );
    let user_only = ExecOpts {
        workdir: None,
        user: Some("agent".to_string()),
    };
    assert_eq!(
        sbx_target_from_host(
            "sbx",
            &tagged_shell_exec_args("de-ghost-r1", "s3", &user_only)
        ),
        Some(SbxTarget {
            sandbox: "de-ghost-r1".to_string(),
            tag: "s3".to_string(),
            user: Some("agent".to_string())
        }),
        "the user pair alone parses back"
    );
    let workdir_only = ExecOpts {
        workdir: Some("/srv".to_string()),
        user: None,
    };
    assert_eq!(
        sbx_target_from_host(
            "sbx",
            &tagged_shell_exec_args("de-ghost-r1", "s3", &workdir_only)
        ),
        Some(SbxTarget {
            sandbox: "de-ghost-r1".to_string(),
            tag: "s3".to_string(),
            user: None
        }),
        "workdir alone parses back with no user"
    );
    assert_eq!(
        sbx_target_from_host(
            "sbx",
            &tagged_shell_exec_args("de-ghost-r1", "s3", &ExecOpts::default())
        ),
        Some(SbxTarget {
            sandbox: "de-ghost-r1".to_string(),
            tag: "s3".to_string(),
            user: None
        }),
        "no options parse back as today"
    );
}

#[test]
fn odd_tagged_shell_shapes_are_not_targets() {
    let base: Vec<String> = ["exec", "-it", "-e", "DE_SHELL=s3"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let mk = |tail: &[&str]| {
        let mut argv = base.clone();
        argv.extend(tail.iter().map(|s| s.to_string()));
        argv
    };
    assert_eq!(
        sbx_target_from_host(
            "sbx",
            &mk(&["-w", "/srv", "-u", "root", "de-ghost-r1", "bash"])
        ),
        None,
        "-w before -u is not the shape"
    );
    assert_eq!(
        sbx_target_from_host(
            "sbx",
            &mk(&["-u", "root", "-u", "agent", "de-ghost-r1", "bash"])
        ),
        None,
        "a doubled -u is not the shape"
    );
    assert_eq!(
        sbx_target_from_host("sbx", &mk(&["-u", "de-ghost-r1", "bash"])),
        None,
        "-u with no value before the sandbox is not the shape"
    );
    assert_eq!(
        sbx_target_from_host("sbx", &mk(&["-x", "y", "de-ghost-r1", "bash"])),
        None,
        "any other flag is not the shape"
    );
}

#[test]
fn vm_signals_run_as_the_shells_user() {
    assert_eq!(
        vm_signal_args("de-ghost-r1", "s3", Some("root"), VmOp::Stop),
        vec![
            "exec",
            "-u",
            "root",
            "de-ghost-r1",
            "sh",
            "-c",
            VM_SIGNAL_SCRIPT,
            "vmsig",
            "s3",
            "STOP"
        ],
        "the -u pair sits straight after exec"
    );
    assert_eq!(
        vm_signal_args("de-ghost-r1", "s3", None, VmOp::Stop),
        vec![
            "exec",
            "de-ghost-r1",
            "sh",
            "-c",
            VM_SIGNAL_SCRIPT,
            "vmsig",
            "s3",
            "STOP"
        ],
        "no user leaves today's argv"
    );
}

#[test]
fn command_execs_carry_the_exec_opts() {
    let both = ExecOpts {
        workdir: Some("/srv".to_string()),
        user: Some("root".to_string()),
    };
    assert_eq!(
        command_exec_args("de-run-0123456789ab", &["bash", "-c", "echo hi"], &both),
        vec![
            "exec",
            "-u",
            "root",
            "-w",
            "/srv",
            "de-run-0123456789ab",
            "bash",
            "-c",
            "echo hi"
        ],
        "user then workdir, before the sandbox and its argv"
    );
    assert_eq!(
        command_exec_args(
            "de-run-0123456789ab",
            &["bash", "-c", "echo hi"],
            &ExecOpts::default()
        ),
        vec!["exec", "de-run-0123456789ab", "bash", "-c", "echo hi"],
        "no options leaves today's argv"
    );
}
