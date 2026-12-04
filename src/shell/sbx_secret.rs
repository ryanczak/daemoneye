//! `sbx secret` — argv builders and the `secret ls --json` parser, pure.
//! A child module of `src/shell/mod.rs`, re-exported from `shell::sbx`.
//!
//! Secrets are scoped per sandbox and set before `create`, so a profile's
//! declared secrets exist before the sandbox that reads them. No argv here
//! ever carries a value: a `from_env` value goes to sbx on stdin, and
//! `command` / `ref` are resolved by sbx itself. The parse side reads
//! names, scopes and placeholders only — sbx's `secret` field leaks a
//! custom value's first six characters and must never be read, stored or
//! printed.

use crate::config::SandboxSecret;

/// Argv for `sbx --no-input secret set … --sandbox <name>` (service) or
/// `sbx --no-input secret set-custom --sandbox <name> …` (custom). The bool
/// is `true` when the value must go to sbx on stdin (`from_env`); the argv
/// never holds a value.
pub fn secret_set_args(sandbox: &str, secret: &SandboxSecret) -> (Vec<String>, bool) {
    let mut argv = vec!["--no-input".to_string()];
    if let Some(service) = &secret.service {
        argv.extend([
            "secret".to_string(),
            "set".to_string(),
            service.clone(),
            "--sandbox".to_string(),
            sandbox.to_string(),
        ]);
        // `secret set` reads a value from stdin when it is not a tty; it has
        // no `--value-stdin` flag (that is `set-custom`'s).
        let (source, stdin) = source_args(secret);
        if !stdin {
            argv.extend(source);
        }
        argv.push("-f".to_string());
        return (argv, stdin);
    }
    argv.extend([
        "secret".to_string(),
        "set-custom".to_string(),
        "--sandbox".to_string(),
        sandbox.to_string(),
    ]);
    for host in &secret.host {
        argv.push("--host".to_string());
        argv.push(host.clone());
    }
    argv.push("--env".to_string());
    argv.push(secret.env.clone().unwrap_or_default());
    for header in &secret.header {
        argv.push("--header".to_string());
        argv.push(header.clone());
    }
    let (source, stdin) = source_args(secret);
    argv.extend(source);
    (argv, stdin)
}

/// The source flags for one secret: `--value-stdin` (custom secrets only)
/// + `true` when the value comes on stdin, `--command <cmd>` or `--ref <ref>` + `false` otherwise.
fn source_args(secret: &SandboxSecret) -> (Vec<String>, bool) {
    if let Some(command) = &secret.command {
        return (vec!["--command".to_string(), command.clone()], false);
    }
    if let Some(reference) = &secret.reference {
        return (vec!["--ref".to_string(), reference.clone()], false);
    }
    (vec!["--value-stdin".to_string()], true)
}

/// Argv for one sandbox's secret listing: `sbx secret ls --sandbox <n> --json`.
pub fn secret_ls_args(sandbox: &str) -> Vec<String> {
    vec![
        "secret".to_string(),
        "ls".to_string(),
        "--sandbox".to_string(),
        sandbox.to_string(),
        "--json".to_string(),
    ]
}

/// Argv for the every-scope secret listing: `sbx secret ls --json` with no
/// scope flag, which lists every scope. The same caveats as
/// [`secret_ls_args`] apply to its stdout.
pub fn secret_ls_all_args() -> Vec<String> {
    vec!["secret".to_string(), "ls".to_string(), "--json".to_string()]
}

/// Argv for the global-only secret listing: `sbx secret ls -g --json`. The
/// same caveats as [`secret_ls_args`] apply to its stdout.
pub fn secret_ls_global_args() -> Vec<String> {
    vec![
        "secret".to_string(),
        "ls".to_string(),
        "-g".to_string(),
        "--json".to_string(),
    ]
}

/// One secret sbx has stored, as `secret ls --json` shows it. There is no
/// field for the `secret` value on purpose: sbx leaks a custom value's
/// first six characters there, and nothing may read or carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSecret {
    pub scope: String,
    pub kind: StoredKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredKind {
    Service {
        name: String,
    },
    Custom {
        env: String,
        targets: Vec<String>,
        placeholder: String,
    },
}

/// Argv to remove one stored secret from its scope: by service name, or by
/// the custom secret's placeholder. `--no-input … -f` per the captures.
pub fn secret_rm_args(sandbox: &str, secret: &StoredSecret) -> Vec<String> {
    let mut argv = vec![
        "--no-input".to_string(),
        "secret".to_string(),
        "rm".to_string(),
    ];
    match &secret.kind {
        StoredKind::Service { name } => argv.push(name.clone()),
        StoredKind::Custom { placeholder, .. } => {
            argv.push("--placeholder".to_string());
            argv.push(placeholder.clone());
        }
    }
    argv.extend([
        "--sandbox".to_string(),
        sandbox.to_string(),
        "-f".to_string(),
    ]);
    argv
}

#[derive(serde::Deserialize)]
struct LsOutput {
    secrets: Vec<ServiceEntry>,
    custom_secrets: Vec<CustomEntry>,
}

#[derive(serde::Deserialize)]
struct ServiceEntry {
    scope: String,
    name: String,
}

#[derive(serde::Deserialize)]
struct CustomEntry {
    scope: String,
    targets: Vec<String>,
    env: String,
    placeholder: String,
}

/// Parse `sbx secret ls … --json` output into the stored secrets, in listed
/// order (services first, then custom, matching sbx's own order). `None`
/// when the output is not the object sbx prints: not JSON at all, or a
/// missing / mistyped list. The `secret` field of every entry is ignored.
pub fn parse_secret_ls(stdout: &str) -> Option<Vec<StoredSecret>> {
    let trimmed = stdout.trim();
    let trimmed = trimmed
        .rsplit_once("}\n{")
        .map(|(_, tail)| format!("{{\n{tail}"))
        .unwrap_or_else(|| trimmed.to_string());
    let output: LsOutput = serde_json::from_str(trimmed.as_str()).ok()?;
    let mut out = Vec::with_capacity(output.secrets.len() + output.custom_secrets.len());
    for entry in output.secrets {
        out.push(StoredSecret {
            scope: entry.scope,
            kind: StoredKind::Service { name: entry.name },
        });
    }
    for entry in output.custom_secrets {
        out.push(StoredSecret {
            scope: entry.scope,
            kind: StoredKind::Custom {
                env: entry.env,
                targets: entry.targets,
                placeholder: entry.placeholder,
            },
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service_from_env() -> SandboxSecret {
        SandboxSecret {
            service: Some("github".into()),
            from_env: Some("GH_TOKEN".into()),
            ..Default::default()
        }
    }

    fn custom_from_env() -> SandboxSecret {
        SandboxSecret {
            host: vec!["api.example.com".into(), "www.example.com".into()],
            env: Some("DE_TEST_KEY".into()),
            header: vec!["X-Trace".into()],
            from_env: Some("DE_TEST_VALUE".into()),
            ..Default::default()
        }
    }

    #[test]
    fn secret_set_args_never_carry_a_value() {
        let (argv, stdin) = secret_set_args("de-ghost-t", &service_from_env());
        assert_eq!(
            argv,
            vec![
                "--no-input",
                "secret",
                "set",
                "github",
                "--sandbox",
                "de-ghost-t",
                "-f"
            ]
        );
        assert!(stdin, "a from_env service secret sends its value on stdin");
        assert!(
            !argv.contains(&"dummy-secret-value".to_string()),
            "the argv must never hold a value: {argv:?}"
        );

        let (argv, stdin) = secret_set_args("de-ghost-t", &custom_from_env());
        assert_eq!(
            argv,
            vec![
                "--no-input",
                "secret",
                "set-custom",
                "--sandbox",
                "de-ghost-t",
                "--host",
                "api.example.com",
                "--host",
                "www.example.com",
                "--env",
                "DE_TEST_KEY",
                "--header",
                "X-Trace",
                "--value-stdin"
            ]
        );
        assert!(stdin, "a from_env custom secret sends its value on stdin");
        assert!(
            !argv.contains(&"dummy-secret-value".to_string()),
            "the argv must never hold a value: {argv:?}"
        );
    }

    #[test]
    fn secret_set_args_pass_command_and_ref_through() {
        let service_command = SandboxSecret {
            service: Some("github".into()),
            command: Some("/usr/local/bin/get-gh".into()),
            ..Default::default()
        };
        let (argv, stdin) = secret_set_args("de-ghost-t", &service_command);
        assert_eq!(
            argv,
            vec![
                "--no-input",
                "secret",
                "set",
                "github",
                "--sandbox",
                "de-ghost-t",
                "--command",
                "/usr/local/bin/get-gh",
                "-f"
            ]
        );
        assert!(!stdin, "sbx resolves a command secret itself");

        let custom_ref = SandboxSecret {
            host: vec!["api.example.com".into()],
            env: Some("DE_TEST_KEY".into()),
            reference: Some("op://vault/item/field".into()),
            ..Default::default()
        };
        let (argv, stdin) = secret_set_args("de-ghost-t", &custom_ref);
        assert_eq!(
            argv,
            vec![
                "--no-input",
                "secret",
                "set-custom",
                "--sandbox",
                "de-ghost-t",
                "--host",
                "api.example.com",
                "--env",
                "DE_TEST_KEY",
                "--ref",
                "op://vault/item/field"
            ]
        );
        assert!(!stdin, "sbx resolves a ref secret itself");
    }

    #[test]
    fn parse_secret_ls_reads_the_captures() {
        let sandbox = parse_secret_ls(include_str!(
            "../../tests/fixtures/sbx/v0.55.0/secret-ls-sandbox.json"
        ))
        .expect("the sandbox capture parses");
        assert_eq!(
            sandbox,
            vec![
                StoredSecret {
                    scope: "de-probe-orphan".into(),
                    kind: StoredKind::Service {
                        name: "github".into()
                    },
                },
                StoredSecret {
                    scope: "de-probe-orphan".into(),
                    kind: StoredKind::Custom {
                        env: "DE_TEST_KEY".into(),
                        targets: vec!["api.example.com".into()],
                        placeholder: "sbx-cs-JVVBy80kcXS6JzhC".into(),
                    },
                },
            ],
            "one service entry and one custom entry with its placeholder"
        );

        let empty = parse_secret_ls(include_str!(
            "../../tests/fixtures/sbx/v0.55.0/secret-ls-empty.json"
        ))
        .expect("the empty capture parses");
        assert!(empty.is_empty(), "an empty listing is an empty list");

        let global = parse_secret_ls(include_str!(
            "../../tests/fixtures/sbx/v0.55.0/secret-ls-global.json"
        ))
        .expect("the global capture parses");
        assert_eq!(global.len(), 1, "one custom entry");
        assert_eq!(global[0].scope, "global", "the global scope is `global`");
    }

    #[test]
    fn parse_secret_ls_is_none_for_unreadable_output() {
        assert_eq!(parse_secret_ls(""), None, "empty output is unreadable");
        assert_eq!(
            parse_secret_ls("No secrets found."),
            None,
            "human text is unreadable"
        );
        assert_eq!(parse_secret_ls("{}"), None, "a missing list is unreadable");
        assert_eq!(
            parse_secret_ls("{\"secrets\": \"x\", \"custom_secrets\": []}"),
            None,
            "a mistyped list is unreadable"
        );
    }

    #[test]
    fn secret_rm_args_target_one_scope() {
        let service = StoredSecret {
            scope: "de-ghost-t".into(),
            kind: StoredKind::Service {
                name: "github".into(),
            },
        };
        assert_eq!(
            secret_rm_args("de-ghost-t", &service),
            vec![
                "--no-input",
                "secret",
                "rm",
                "github",
                "--sandbox",
                "de-ghost-t",
                "-f"
            ]
        );
        let custom = StoredSecret {
            scope: "de-ghost-t".into(),
            kind: StoredKind::Custom {
                env: "DE_TEST_KEY".into(),
                targets: vec!["api.example.com".into()],
                placeholder: "sbx-cs-JVVBy80kcXS6JzhC".into(),
            },
        };
        assert_eq!(
            secret_rm_args("de-ghost-t", &custom),
            vec![
                "--no-input",
                "secret",
                "rm",
                "--placeholder",
                "sbx-cs-JVVBy80kcXS6JzhC",
                "--sandbox",
                "de-ghost-t",
                "-f"
            ]
        );
    }
}
