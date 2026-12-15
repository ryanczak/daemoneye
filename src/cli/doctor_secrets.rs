//! The doctor `secrets` row (M45 03b), split out of `doctor.rs` to keep the
//! file under the M31 hygiene cap.

use super::{Check, DoctorInputs};

/// The services the sbx credential binding file under `home` names, in key
/// order — the global secrets a fitted kit asked for. A missing file is no
/// bindings; an unreadable or unparseable one is an `Err` the row warns
/// with. Read only: it never writes and never creates the directory.
pub(super) fn read_bound_services(home: &std::path::Path) -> Result<Vec<String>, String> {
    let path = home.join(".config/sbx/credentials.yaml");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    crate::config::fit_apply::bound_services(&text)
}

/// The doctor `secrets` row: what the sandbox's secret setup looks like.
/// It never FAILs and never prints a value: secrets are named by label
/// only, and sbx's `secret ls` stdout (which leaks a custom value's first
/// characters) is never echoed.
pub(super) fn secrets_check(inputs: &DoctorInputs) -> Check {
    if !inputs.sandbox_enabled {
        return Check::ok("secrets", "sandbox disabled");
    }
    if inputs.sandbox_preflight_ok.is_none() {
        let reason = inputs
            .sandbox_unavailable
            .as_deref()
            .unwrap_or("the sandbox is unavailable");
        return Check::warn(
            "secrets",
            format!("not checked: {reason}"),
            "fix the sandbox, then re-run daemoneye doctor",
        );
    }
    let mut problems: Vec<String> = Vec::new();
    let fitted: Vec<&String> = inputs
        .global_secrets
        .iter()
        .filter(|s| inputs.bound_services.contains(s))
        .collect();
    let unbound: Vec<&String> = inputs
        .global_secrets
        .iter()
        .filter(|s| !inputs.bound_services.contains(s))
        .collect();
    if let Some(e) = &inputs.bound_services_error {
        problems.push(e.clone());
    }
    if !unbound.is_empty() {
        problems.push(format!(
            "{} global secret(s) every sandbox, ghosts included, gets through the proxy: {}",
            unbound.len(),
            unbound
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    for (_label, answer) in &inputs.profile_secrets {
        if let Err(e) = answer {
            problems.push(e.clone());
        }
    }
    for var in &inputs.unset_from_env {
        problems.push(format!(
            "{var} is not set in doctor's environment (the daemon's may differ)"
        ));
    }
    if !problems.is_empty() {
        return Check::warn(
            "secrets",
            problems.join("; "),
            "review the declared secrets",
        );
    }
    if problems.is_empty() && !fitted.is_empty() {
        return Check::ok(
            "secrets",
            format!(
                "{} declared, {} global secret(s) a fitted kit's binding names: {}",
                inputs.profile_secrets.len(),
                fitted.len(),
                fitted
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    Check::ok(
        "secrets",
        format!(
            "{} declared, no global secrets",
            inputs.profile_secrets.len()
        ),
    )
}

/// The global secrets `sbx secret ls -g --json` lists, by label — the
/// service name, or the custom secret's env var. Never a value. `[]` when
/// the listing fails or is unreadable; that is its own warning in the row.
pub(super) async fn global_secret_labels(run: &crate::shell::SbxRunner) -> Vec<String> {
    let listed = run(crate::shell::sbx::secret_ls_global_args()).await;
    if listed.code != Some(0) {
        return Vec::new();
    }
    let Some(stored) = crate::shell::sbx::parse_secret_ls(&listed.stdout) else {
        return Vec::new();
    };
    stored
        .iter()
        .filter(|s| s.scope == "global")
        .map(|s| match &s.kind {
            crate::shell::sbx::StoredKind::Service { name } => name.clone(),
            crate::shell::sbx::StoredKind::Custom { env, .. } => env.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::inputs_base;
    use super::super::{DoctorInputs, Level, exit_code};
    use super::{global_secret_labels, read_bound_services, secrets_check};
    use crate::shell::{SbxRunner, VmRun};
    use futures_util::FutureExt;
    use std::sync::{Arc, Mutex};

    fn runner(canned: Vec<VmRun>) -> SbxRunner {
        let queue = Arc::new(Mutex::new(canned));
        Arc::new(move |_argv: Vec<String>| {
            let run = queue.lock().unwrap().remove(0);
            async move { run }.boxed()
        })
    }

    fn ok_run(stdout: &str) -> VmRun {
        VmRun {
            code: Some(0),
            stdout: stdout.to_string(),
            stderr: String::new(),
        }
    }

    fn global_fixture() -> &'static str {
        include_str!("../../tests/fixtures/sbx/v0.55.0/secret-ls-global.json")
    }

    #[tokio::test]
    async fn global_secret_labels_read_the_fixture_capture() {
        let run = runner(vec![ok_run(global_fixture())]);

        let labels = global_secret_labels(&run).await;

        assert_eq!(labels, vec!["DE_PROBE_GLOBAL".to_string()]);
    }

    #[tokio::test]
    async fn global_secret_labels_answer_empty_when_the_listing_fails() {
        let run = runner(vec![VmRun {
            code: Some(1),
            stdout: String::new(),
            stderr: "keychain locked".to_string(),
        }]);

        let labels = global_secret_labels(&run).await;

        assert!(labels.is_empty(), "a failed listing is doctor's `[]`");
    }

    #[test]
    fn secrets_check_ok_when_sandbox_disabled() {
        let inputs = DoctorInputs {
            sandbox_enabled: false,
            global_secrets: vec!["DE_PROBE_GLOBAL".to_string()],
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "sandbox disabled", "{row:?}");
    }

    #[test]
    fn secrets_check_warns_on_global_secrets() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".to_string()),
            global_secrets: vec!["DE_PROBE_GLOBAL".to_string(), "github".to_string()],
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert_eq!(
            row.detail,
            "2 global secret(s) every sandbox, ghosts included, gets through the proxy: DE_PROBE_GLOBAL, github",
            "{row:?}"
        );
        assert_eq!(
            exit_code(std::slice::from_ref(&row)),
            0,
            "Warn never fails doctor"
        );
        assert!(
            !format!("{row:?}").contains("dummy-"),
            "the row must never carry a value: {row:?}"
        );
    }

    #[test]
    fn secrets_check_warns_on_an_unset_from_env() {
        let var = "DE_SECRETS_DOCTOR_UNSET_XYZ";
        if std::env::var_os(var).is_some() {
            panic!("{var} is set in this environment — the test needs it unset");
        }
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".to_string()),
            unset_from_env: vec![var.to_string()],
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(
            row.detail.contains(var) && row.detail.contains("may differ"),
            "the warn names the variable and the daemon's environment: {row:?}"
        );
    }

    #[test]
    fn secrets_check_warns_on_a_malformed_secret() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".to_string()),
            profile_secrets: vec![(
                "github".to_string(),
                Err("secret github: declare exactly one of `service` or `host`/`env`".to_string()),
            )],
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(
            row.detail.contains("github") && row.detail.contains("declare exactly one"),
            "the warn carries the check's refusal: {row:?}"
        );
        assert_eq!(exit_code(&[row]), 0, "never a FAIL");
    }

    #[test]
    fn secrets_check_ok_with_declared_secrets_and_no_global() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".to_string()),
            profile_secrets: vec![
                ("github".to_string(), Ok(())),
                ("DE_TEST_KEY".to_string(), Ok(())),
            ],
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "2 declared, no global secrets", "{row:?}");
    }

    #[test]
    fn secrets_check_warns_when_not_checked() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: None,
            sandbox_unavailable: Some("sbx not found".to_string()),
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(row.detail.contains("not checked: sbx not found"), "{row:?}");
        assert_eq!(exit_code(&[row]), 0);
    }

    #[test]
    fn read_bound_services_answers_empty_without_a_file() {
        let tmp = tempfile::tempdir().expect("temp dir");

        let services = read_bound_services(tmp.path()).expect("no file is no bindings");

        assert_eq!(services, Vec::<String>::new());
        assert!(
            !tmp.path().join(".config").exists(),
            "read never creates the directory"
        );
    }

    #[test]
    fn a_global_secret_a_binding_names_is_not_a_warning() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".to_string()),
            global_secrets: vec!["github".to_string()],
            bound_services: vec!["github".to_string()],
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert!(
            row.detail.contains("github") && row.detail.contains("fitted kit"),
            "{row:?}"
        );
    }

    #[test]
    fn an_unbound_global_secret_still_warns() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".to_string()),
            global_secrets: vec!["DE_PROBE_GLOBAL".to_string(), "github".to_string()],
            bound_services: vec!["github".to_string()],
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert_eq!(
            row.detail,
            "1 global secret(s) every sandbox, ghosts included, gets through the proxy: DE_PROBE_GLOBAL",
            "{row:?}"
        );
    }

    #[test]
    fn an_unreadable_binding_file_is_a_warning() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("v0.55.0".to_string()),
            bound_services_error: Some(
                "~/.config/sbx/credentials.yaml holds what DaemonEye does not understand, \
                 so it was left alone: unknown"
                    .to_string(),
            ),
            ..inputs_base()
        };
        let row = secrets_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(
            row.detail.contains("does not understand"),
            "the warn carries the reason: {row:?}"
        );
    }
}
