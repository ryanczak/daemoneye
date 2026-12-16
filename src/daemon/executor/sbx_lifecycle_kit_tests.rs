use super::*;
use crate::daemon::executor::sbx::{self, SandboxKind};
use crate::shell::{SbxRunner, VmRun};
use futures_util::FutureExt;
use std::sync::Arc;
use std::sync::Mutex;

type CannedRuns = Arc<Mutex<Vec<VmRun>>>;

fn fake_runner(canned: CannedRuns, calls: Arc<Mutex<Vec<Vec<String>>>>) -> SbxRunner {
    Arc::new(move |argv: Vec<String>| {
        calls.lock().unwrap().push(argv.clone());
        let run = canned.lock().unwrap().remove(0);
        async move { run }.boxed()
    })
}

#[test]
fn resolve_kit_ref_prefers_a_directory_under_the_kits_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("argkit")).expect("kit dir");
    let got = resolve_kit_ref("argkit", dir.path());
    assert_eq!(
        got,
        dir.path()
            .join("argkit")
            .canonicalize()
            .unwrap()
            .to_string_lossy(),
        "a bare name whose directory exists resolves to the absolute path"
    );
}

#[test]
fn resolve_kit_ref_passes_other_references_through() {
    let dir = tempfile::tempdir().expect("tempdir");
    for name in [
        "shell",
        "./x",
        "../x",
        "org/kit:tag",
        "https://example.com/kit.git",
        "argkit.zip",
    ] {
        assert_eq!(
            resolve_kit_ref(name, dir.path()),
            name,
            "{name} is never rewritten"
        );
    }
    assert_eq!(
        resolve_kit_ref("missing", dir.path()),
        "missing",
        "a bare name with no directory under kits_dir passes through"
    );
}

fn profiled_config(
    name: &str,
    profile: crate::config::SandboxProfile,
) -> crate::config::SandboxConfig {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(name.to_string(), profile);
    cfg
}

#[tokio::test]
async fn create_sandbox_passes_the_profile_kits() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("argkit")).expect("kit dir");
    let daemoneye = dir.path().join("daemoneye");
    std::fs::create_dir_all(&daemoneye).expect("mixin dir");
    let mut kit_args = std::collections::BTreeMap::new();
    let mut args = std::collections::BTreeMap::new();
    args.insert("verbose".to_string(), "true".to_string());
    kit_args.insert("argkit".to_string(), args);
    let cfg = profiled_config(
        "researcher",
        crate::config::SandboxProfile {
            kit: "argkit".to_string(),
            mixins: vec!["./extra".to_string(), "daemoneye".to_string()],
            kit_args,
            ..Default::default()
        },
    );
    let calls = Arc::new(Mutex::new(Vec::new()));
    let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
        code: Some(0),
        stdout: String::new(),
        stderr: String::new(),
    }]));
    let runner = fake_runner(canned, Arc::clone(&calls));

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        dir.path(),
        None,
    )
    .await
    .expect("the create succeeds");

    assert_eq!(got, "de-ghost-r1");
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1, "only the create ran: {calls:?}");
    let argv = &calls[0];
    let kit_refs: Vec<&String> = argv
        .iter()
        .skip_while(|a| a.as_str() != "--kit")
        .take_while(|a| a.as_str() != "--kit-arg")
        .filter(|a| a.as_str() != "--kit")
        .collect();
    assert_eq!(
        kit_refs,
        vec![
            &daemoneye
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            &"./extra".to_string(),
        ],
        "the resolved daemoneye mixin is first, then the profile mixins, \
             and the duplicate daemoneye is skipped: {argv:?}"
    );
    assert!(
        argv.contains(&"--kit-arg".to_string())
            && argv.contains(&"argkit.verbose=true".to_string()),
        "the profile's kit args are passed qualified: {argv:?}"
    );
    assert_eq!(
        argv.last().unwrap(),
        &dir.path()
            .join("argkit")
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        "the workload is the resolved kit: {argv:?}"
    );
}

#[tokio::test]
async fn create_sandbox_reports_an_undeclared_kit_arg() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut kit_args = std::collections::BTreeMap::new();
    let mut args = std::collections::BTreeMap::new();
    args.insert("nosuch".to_string(), "x".to_string());
    kit_args.insert("nosuchkit".to_string(), args);
    let cfg = profiled_config(
        "researcher",
        crate::config::SandboxProfile {
            kit_args,
            ..Default::default()
        },
    );
    let calls = Arc::new(Mutex::new(Vec::new()));
    let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
        code: Some(1),
        stdout: String::new(),
        stderr: include_str!(
            "../../../tests/fixtures/sbx/v0.55.0/create-undeclared-kit-arg-stderr.txt"
        )
        .to_string(),
    }]));
    let runner = fake_runner(canned, Arc::clone(&calls));

    let got = create_sandbox(
        &runner,
        &cfg,
        Some("researcher"),
        SandboxKind::Ghost,
        "r1",
        dir.path(),
        None,
    )
    .await;

    let err = got.expect_err("sbx refused the undeclared kit arg");
    assert!(
        err.to_string().contains("no kit declares this argument"),
        "the error carries sbx's refusal: {err}"
    );
    assert_eq!(
        calls.lock().unwrap().len(),
        1,
        "only the create ran, and it failed: {calls:?}"
    );
}

fn kit_dir(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join(name)).expect("kit dir");
    dir
}

#[test]
fn kits_to_validate_takes_local_kits_with_their_args() {
    let dir = kit_dir("argkit");
    std::fs::create_dir_all(dir.path().join("daemoneye")).expect("mixin dir");
    let mut argkit_args = std::collections::BTreeMap::new();
    argkit_args.insert("scripts_dir".to_string(), "/de/scripts".to_string());
    let cfg = profiled_config(
        "researcher",
        crate::config::SandboxProfile {
            kit: "argkit".to_string(),
            mixins: vec!["daemoneye".to_string()],
            kit_args: std::iter::once(("argkit".to_string(), argkit_args)).collect(),
            ..Default::default()
        },
    );

    let got = kits_to_validate(&cfg, dir.path());

    let daemoneye = dir
        .path()
        .join("daemoneye")
        .canonicalize()
        .expect("canonical mixin dir")
        .to_string_lossy()
        .into_owned();
    let argkit = dir
        .path()
        .join("argkit")
        .canonicalize()
        .expect("canonical kit dir")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        got,
        vec![
            KitCheck {
                label: "daemoneye".to_string(),
                reference: daemoneye,
                args: Default::default(),
            },
            KitCheck {
                label: "argkit (profile researcher)".to_string(),
                reference: argkit,
                args: std::iter::once(("scripts_dir".to_string(), "/de/scripts".to_string()))
                    .collect(),
            },
        ],
        "daemoneye first with no args, then the profile's local kits with theirs; \
             the duplicate daemoneye mixin is dropped: {got:?}"
    );
}

#[test]
fn kits_to_validate_skips_references_outside_the_kits_dir() {
    let dir = kit_dir("argkit");
    let cfg = profiled_config(
        "researcher",
        crate::config::SandboxProfile {
            kit: "argkit".to_string(),
            mixins: vec![
                "shell".to_string(),
                "org/kit:tag".to_string(),
                "./outside".to_string(),
                "./argkit".to_string(),
                "missing".to_string(),
            ],
            ..Default::default()
        },
    );

    let got = kits_to_validate(&cfg, dir.path());

    let argkit = dir
        .path()
        .join("argkit")
        .canonicalize()
        .expect("canonical kit dir")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        got,
        vec![KitCheck {
            label: "argkit (profile researcher)".to_string(),
            reference: argkit,
            args: Default::default(),
        },],
        "`shell`, `org/kit:tag`, paths, a missing name and an unseeded `daemoneye` \
             are never validated, since sbx would fetch them: {got:?}"
    );
    assert!(
        !got.iter().any(|k| k.label.contains("shell")),
        "the `shell` workload is not a kit and is never listed: {got:?}"
    );
}

#[tokio::test]
async fn validate_kit_runs_the_validate_argv() {
    let dir = kit_dir("argkit");
    let reference = dir
        .path()
        .join("argkit")
        .canonicalize()
        .expect("canonical kit dir")
        .to_string_lossy()
        .into_owned();
    let mut args = std::collections::BTreeMap::new();
    args.insert("scripts_dir".to_string(), "bad path".to_string());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
        code: Some(1),
        stdout: include_str!("../../../tests/fixtures/sbx/v0.55.0/kit-validate-invalid-arg.json")
            .to_string(),
        stderr: include_str!(
            "../../../tests/fixtures/sbx/v0.55.0/kit-validate-invalid-arg-stderr.txt"
        )
        .to_string(),
    }]));
    let runner = fake_runner(canned, Arc::clone(&calls));

    let got = validate_kit(&runner, &reference, &args).await;

    assert_eq!(
        got,
        sbx::KitValidation::Invalid {
            error: "kit arg \"scripts_dir\": value \"bad path\" does not match pattern \
                        \"^/[A-Za-z0-9_/.-]+$\""
                .to_string()
        },
        "the parsed answer comes back: {got:?}"
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![sbx::kit_validate_args(&reference, &args)],
        "the argv is exactly kit_validate_args's, through the runner: {calls:?}"
    );
}
