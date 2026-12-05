//! Apply a profile's declared secrets to a sandbox before `create`, and
//! clean the scope up when anything fails. Every `sbx` call goes through the
//! injected [`SbxRunner`](crate::shell::SbxRunner); a `from_env` value goes
//! through the injected [`SbxStdinRunner`](crate::shell::SbxStdinRunner), so
//! it reaches sbx on stdin and never in an argv, a log line or an event.
//!
//! Failure is fail-closed: any refusal first removes every secret scoped to
//! the sandbox, so a sandbox that is never created leaves no secret behind.

use crate::config::SandboxSecret;
use crate::shell::{SbxRunner, SbxStdinRunner, VmRun};

/// Set every declared secret on `sandbox`, in declaration order.
///
/// Before any `sbx` call, every secret passes `check` and every `from_env`
/// variable is read from `env_lookup` and must be set and non-empty — a
/// half-configured profile refuses without touching sbx. Then each secret
/// is set: `from_env` through `set` (the value on stdin via `stdin_runner`),
/// everything else through `run`. On the first refusal the secrets already
/// scoped to `sandbox` are removed and `Err` carries the label, sbx's
/// stderr with every occurrence of the value replaced by `<SECRET>`, and
/// nothing else.
pub async fn apply_secrets(
    run: &SbxRunner,
    stdin_runner: &SbxStdinRunner,
    sandbox: &str,
    secrets: &[SandboxSecret],
    env_lookup: &(dyn Fn(&str) -> Option<String> + Send + Sync),
) -> Result<(), String> {
    for secret in secrets {
        secret
            .check()
            .map_err(|e| format!("sandbox unavailable: {e}"))?;
    }
    let mut values: Vec<(usize, String)> = Vec::new();
    for (i, secret) in secrets.iter().enumerate() {
        if let crate::config::SecretSource::FromEnv(var) = &secret.source {
            match env_lookup(var) {
                Some(value) if !value.is_empty() => values.push((i, value)),
                _ => {
                    return Err(format!(
                        "sandbox unavailable: secret {}: environment variable {var} is not set",
                        secret.label()
                    ));
                }
            }
        }
    }
    for (i, secret) in secrets.iter().enumerate() {
        let (argv, use_stdin) = crate::shell::sbx::secret_set_args(sandbox, secret);
        let outcome = if use_stdin {
            let value = values
                .iter()
                .find(|(j, _)| *j == i)
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            stdin_runner(argv, value).await
        } else {
            run(argv).await
        };
        if outcome.code != Some(0) {
            let detail = mask_stderr(&outcome, &values, i);
            let _ = remove_scoped_secrets(run, sandbox).await;
            return Err(format!(
                "sandbox unavailable: secret {}: sbx refused it: {detail}",
                secret.label()
            ));
        }
    }
    Ok(())
}

/// sbx's refusal detail for one failed set: its stderr, trimmed and masked —
/// every occurrence of that secret's value replaced by `<SECRET>`, plus the
/// daemon's own masking. sbx echoes values back in errors, so the detail
/// must never carry one.
fn mask_stderr(outcome: &VmRun, values: &[(usize, String)], index: usize) -> String {
    let mut detail = outcome.stderr.trim().to_string();
    if let Some(value) = values.iter().find(|(i, _)| *i == index) {
        detail = detail.replace(&value.1, "<SECRET>");
    }
    crate::ai::mask_sensitive(&detail)
}

/// Remove every secret scoped to `sandbox`: list the scope's secrets and
/// remove each listed entry whose scope is exactly `sandbox`. A `global`
/// entry or another scope's entry is never removed, whatever the listing
/// shows. Answers how many entries were removed; `Err` only when the
/// listing itself fails or is unreadable.
pub async fn remove_scoped_secrets(run: &SbxRunner, sandbox: &str) -> Result<usize, String> {
    let listed = run(crate::shell::sbx::secret_ls_args(sandbox)).await;
    if listed.code != Some(0) {
        return Err(format!(
            "listing secrets scoped to {sandbox}: {}",
            listed.stderr.trim()
        ));
    }
    let Some(stored) = crate::shell::sbx::parse_secret_ls(&listed.stdout) else {
        // Never echo the listing: its `secret` field carries the first
        // characters of a custom secret's value.
        return Err(format!("unreadable sbx secret ls output for {sandbox}"));
    };
    let mut removed = 0;
    for secret in stored {
        if secret.scope != sandbox {
            continue;
        }
        let Some(argv) = crate::shell::sbx::secret_rm_args(sandbox, &secret) else {
            continue;
        };
        let outcome = run(argv).await;
        // A missing secret already exits 0 (measured), so a non-zero exit is
        // worth one log line but must not stop the remaining removals.
        if outcome.code != Some(0) {
            log::warn!(
                "removing a secret scoped to {sandbox} failed: {}",
                crate::ai::mask_sensitive(outcome.stderr.trim())
            );
        } else {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SecretSource;
    use futures_util::FutureExt;
    use std::sync::{Arc, Mutex};

    type Calls = Arc<Mutex<Vec<Vec<String>>>>;
    type StdinValues = Arc<Mutex<Vec<(Vec<String>, String)>>>;

    /// A fake argv runner: argv recorded, runs off a FIFO queue, a drained
    /// queue answers `Some(0)` with empty output.
    fn fake_runner(canned: Arc<Mutex<Vec<VmRun>>>, calls: Calls) -> SbxRunner {
        Arc::new(move |argv: Vec<String>| {
            calls.lock().unwrap().push(argv.clone());
            let mut queue = canned.lock().unwrap();
            let run = if queue.is_empty() {
                queue.last().cloned().unwrap_or(VmRun {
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

    /// A fake stdin runner: the argv and the value recorded separately, runs
    /// off the same FIFO queue.
    fn fake_stdin_runner(canned: Arc<Mutex<Vec<VmRun>>>, values: StdinValues) -> SbxStdinRunner {
        Arc::new(move |argv: Vec<String>, value: String| {
            values.lock().unwrap().push((argv.clone(), value.clone()));
            let mut queue = canned.lock().unwrap();
            let run = if queue.is_empty() {
                queue.last().cloned().unwrap_or(VmRun {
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

    fn service_from_env() -> SandboxSecret {
        SandboxSecret {
            service: Some("github".into()),
            source: SecretSource::FromEnv("GH_TOKEN".into()),
            ..Default::default()
        }
    }

    fn custom_from_env() -> SandboxSecret {
        SandboxSecret {
            host: vec!["api.example.com".into()],
            env: Some("DE_TEST_KEY".into()),
            source: SecretSource::FromEnv("DE_TEST_VALUE".into()),
            ..Default::default()
        }
    }

    fn empty_env(_name: &str) -> Option<String> {
        None
    }

    fn env_map(
        map: Vec<(&'static str, &'static str)>,
    ) -> impl Fn(&str) -> Option<String> + 'static {
        move |name: &str| {
            map.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    #[tokio::test]
    async fn apply_secrets_pipes_env_values_on_stdin() {
        let canned = Arc::new(Mutex::new(Vec::new()));
        let calls: Calls = Arc::new(Mutex::new(Vec::new()));
        let values: StdinValues = Arc::new(Mutex::new(Vec::new()));
        let run = fake_runner(Arc::clone(&canned), Arc::clone(&calls));
        let stdin = fake_stdin_runner(canned, Arc::clone(&values));
        let secrets = vec![service_from_env(), custom_from_env()];

        apply_secrets(
            &run,
            &stdin,
            "de-ghost-t",
            &secrets,
            &env_map(vec![
                ("GH_TOKEN", "dummy-secret-value"),
                ("DE_TEST_VALUE", "dummy-custom-value"),
            ]),
        )
        .await
        .expect("both secrets are well-formed and set");

        let calls = calls.lock().unwrap();
        assert!(
            calls.is_empty(),
            "from_env secrets go through the stdin runner only: {calls:?}"
        );
        let values = values.lock().unwrap();
        assert_eq!(values.len(), 2, "one stdin run per secret");
        assert_eq!(
            values[0].1, "dummy-secret-value",
            "the value reached sbx, on stdin"
        );
        for (argv, value) in values.iter() {
            assert!(
                !argv.iter().any(|a| a == value),
                "the value must never appear in an argv: {argv:?}"
            );
        }
        assert_eq!(
            values[0].0,
            crate::shell::sbx::secret_set_args("de-ghost-t", &secrets[0]).0,
            "the service secret's argv matches the Fact-1 shape"
        );
        assert_eq!(
            values[1].0,
            crate::shell::sbx::secret_set_args("de-ghost-t", &secrets[1]).0,
            "the custom secret's argv matches the Fact-1 shape"
        );
    }

    #[tokio::test]
    async fn apply_secrets_refuses_an_unset_env_var_before_any_sbx_call() {
        let canned = Arc::new(Mutex::new(Vec::new()));
        let calls: Calls = Arc::new(Mutex::new(Vec::new()));
        let values: StdinValues = Arc::new(Mutex::new(Vec::new()));
        let run = fake_runner(Arc::clone(&canned), Arc::clone(&calls));
        let stdin = fake_stdin_runner(canned, values);
        let secrets = vec![service_from_env()];

        let err = apply_secrets(&run, &stdin, "de-ghost-t", &secrets, &empty_env)
            .await
            .expect_err("an unset from_env var must refuse");

        assert_eq!(
            err,
            "sandbox unavailable: secret github: environment variable GH_TOKEN is not set"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "the refusal happens before any sbx call: {:?}",
            calls.lock().unwrap()
        );

        // An empty value is the same refusal.
        let err = apply_secrets(
            &run,
            &stdin,
            "de-ghost-t",
            &secrets,
            &env_map(vec![("GH_TOKEN", "")]),
        )
        .await
        .expect_err("an empty from_env value must refuse too");
        assert!(err.contains("is not set"), "got: {err}");
        assert!(
            calls.lock().unwrap().is_empty(),
            "still no sbx call: {:?}",
            calls.lock().unwrap()
        );

        // A bad shape refuses before any call too.
        let bad = vec![SandboxSecret {
            service: Some("github".into()),
            source: SecretSource::FromEnv(String::new()),
            ..Default::default()
        }];
        let err = apply_secrets(&run, &stdin, "de-ghost-t", &bad, &empty_env)
            .await
            .expect_err("an empty env var name must refuse");
        assert!(
            err.contains("is not a valid environment variable name"),
            "got: {err}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "still no sbx call: {:?}",
            calls.lock().unwrap()
        );
    }

    #[tokio::test]
    async fn apply_secrets_cleans_up_after_a_refusal() {
        let canned = Arc::new(Mutex::new(vec![
            // The first set succeeds; the second refuses with the value
            // echoed in its stderr.
            VmRun {
                code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            },
            VmRun {
                code: Some(1),
                stdout: String::new(),
                stderr: "error: sbx rejected the value dummy-custom-value".into(),
            },
            // `secret ls --json` for the cleanup: one scoped service entry.
            VmRun {
                code: Some(0),
                stdout: include_str!("../../../tests/fixtures/sbx/v0.55.0/secret-ls-sandbox.json")
                    .replace("de-probe-orphan", "de-ghost-t"),
                stderr: String::new(),
            },
        ]));
        let calls: Calls = Arc::new(Mutex::new(Vec::new()));
        let values: StdinValues = Arc::new(Mutex::new(Vec::new()));
        let run = fake_runner(Arc::clone(&canned), Arc::clone(&calls));
        let stdin = fake_stdin_runner(canned, values);
        let secrets = vec![service_from_env(), custom_from_env()];

        let err = apply_secrets(
            &run,
            &stdin,
            "de-ghost-t",
            &secrets,
            &env_map(vec![
                ("GH_TOKEN", "dummy-secret-value"),
                ("DE_TEST_VALUE", "dummy-custom-value"),
            ]),
        )
        .await
        .expect_err("the second set refuses");

        assert!(
            err.starts_with("sandbox unavailable: secret DE_TEST_KEY: sbx refused it:"),
            "the error names the label: {err}"
        );
        assert!(
            err.contains("<SECRET>"),
            "the detail masks the value: {err}"
        );
        assert!(
            !err.contains("dummy-custom-value"),
            "the error must not carry the value: {err}"
        );

        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 3, "the listing, then one rm per entry");
        assert_eq!(
            calls[0],
            crate::shell::sbx::secret_ls_args("de-ghost-t"),
            "cleanup first lists the scope: {:?}",
            calls[0]
        );
        assert_eq!(
            calls[1],
            vec![
                "--no-input",
                "secret",
                "rm",
                "github",
                "--sandbox",
                "de-ghost-t",
                "-f"
            ],
            "one rm for the listed service entry: {:?}",
            calls[1]
        );
        assert_eq!(
            calls[2],
            vec![
                "--no-input",
                "secret",
                "rm",
                "--placeholder",
                "sbx-cs-JVVBy80kcXS6JzhC",
                "--sandbox",
                "de-ghost-t",
                "-f"
            ],
            "one rm for the listed custom entry: {:?}",
            calls[2]
        );
    }

    #[tokio::test]
    async fn remove_scoped_secrets_never_touches_global() {
        // The listing mixes a global entry with scoped entries: the global
        // capture's object followed by the sandbox capture's, re-scoped,
        // separated by a newline so the concatenation stays valid JSON.
        let global = include_str!("../../../tests/fixtures/sbx/v0.55.0/secret-ls-global.json");
        let sandbox = include_str!("../../../tests/fixtures/sbx/v0.55.0/secret-ls-sandbox.json")
            .replace("de-probe-orphan", "de-ghost-t");
        let listing = format!("{}\n{}", global.trim_end(), sandbox);
        let canned = Arc::new(Mutex::new(vec![
            VmRun {
                code: Some(0),
                stdout: listing,
                stderr: String::new(),
            },
            VmRun {
                code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            }, // rm of the scoped service secret
            VmRun {
                code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            }, // rm of the scoped custom secret
        ]));
        let calls: Calls = Arc::new(Mutex::new(Vec::new()));
        let run = fake_runner(canned, Arc::clone(&calls));

        let removed = remove_scoped_secrets(&run, "de-ghost-t")
            .await
            .expect("the listing is readable");

        assert_eq!(removed, 2, "only the scoped entries are removed");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 3, "the listing plus two rms: {calls:?}");
        assert!(
            !calls[1..]
                .iter()
                .any(|argv| argv.contains(&"sbx-cs-jXQh2ftaTzqL0Eaz".to_string())),
            "the global entry's placeholder must never be removed: {calls:?}"
        );
        assert!(
            !calls[1..]
                .iter()
                .any(|argv| argv.contains(&"DE_PROBE_GLOBAL".to_string())),
            "the global entry's env must never be removed: {calls:?}"
        );
    }

    #[tokio::test]
    async fn remove_scoped_secrets_errors_when_the_listing_fails() {
        let canned = Arc::new(Mutex::new(vec![VmRun {
            code: Some(1),
            stdout: String::new(),
            stderr: "error: daemon gone".into(),
        }]));
        let calls: Calls = Arc::new(Mutex::new(Vec::new()));
        let run = fake_runner(canned, Arc::clone(&calls));

        let err = remove_scoped_secrets(&run, "de-ghost-t")
            .await
            .expect_err("a failed listing is an error");

        assert!(
            err.contains("listing secrets scoped to de-ghost-t"),
            "got: {err}"
        );
        assert_eq!(calls.lock().unwrap().len(), 1, "no rm after a failed ls");
    }

    #[tokio::test]
    async fn remove_scoped_secrets_errors_on_unreadable_output() {
        let canned = Arc::new(Mutex::new(vec![VmRun {
            code: Some(0),
            stdout: "not json".into(),
            stderr: String::new(),
        }]));
        let run = fake_runner(canned, Arc::new(Mutex::new(Vec::new())));

        let err = remove_scoped_secrets(&run, "de-ghost-t")
            .await
            .expect_err("unreadable output is an error");
        assert!(
            err.contains("unreadable sbx secret ls output"),
            "got: {err}"
        );
    }
}
