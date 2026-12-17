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

use super::sbx::{cloud_first, is_cloud_sandbox};
use crate::config::{SandboxSecret, SecretSource};

/// Argv for `sbx --no-input secret set … --sandbox <name>` (service) or
/// `sbx --no-input secret set-custom --sandbox <name> …` (custom). The bool
/// is `true` when the value must go to sbx on stdin (`from_env`); the argv
/// never holds a value.
pub fn secret_set_args(sandbox: &str, secret: &SandboxSecret) -> (Vec<String>, bool) {
    let mut argv = cloud_first(sandbox);
    argv.push("--no-input".to_string());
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
    let (source, stdin) = match &secret.source {
        SecretSource::Command(command) => (vec!["--command".to_string(), command.clone()], false),
        SecretSource::Ref(reference) => (vec!["--ref".to_string(), reference.clone()], false),
        SecretSource::FromEnv(_) => (vec!["--value-stdin".to_string()], true),
    };
    (source, stdin)
}

/// Argv for one sandbox's secret listing: `sbx secret ls --sandbox <n> --json`.
pub fn secret_ls_args(sandbox: &str) -> Vec<String> {
    let mut argv = cloud_first(sandbox);
    argv.extend([
        "secret".to_string(),
        "ls".to_string(),
        "--sandbox".to_string(),
        sandbox.to_string(),
        "--json".to_string(),
    ]);
    argv
}

/// Argv for the every-scope secret listing: `sbx secret ls --json` with no
/// scope flag, which lists every scope. The same caveats as
/// [`secret_ls_args`] apply to its stdout.
pub fn secret_ls_all_args() -> Vec<String> {
    vec!["secret".to_string(), "ls".to_string(), "--json".to_string()]
}

/// The cloud form of [`secret_ls_all_args`]: `sbx --cloud secret ls --json`.
pub fn cloud_secret_ls_all_args() -> Vec<String> {
    vec![
        "--cloud".to_string(),
        "secret".to_string(),
        "ls".to_string(),
        "--json".to_string(),
    ]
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

/// The cloud form of [`secret_ls_global_args`]: `sbx --cloud secret ls -g --json`.
pub fn cloud_secret_ls_global_args() -> Vec<String> {
    vec![
        "--cloud".to_string(),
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
        /// The listed name a cloud listing gives a custom secret (derived
        /// from the host, e.g. `api-example-com`). Cloud removal is by this
        /// name — `--placeholder` is refused there. `None` from a local
        /// listing, which removes by placeholder.
        name: Option<String>,
    },
}

/// Argv to remove one stored secret from its scope: by service name, or by
/// the custom secret's placeholder. `--no-input … -f` per the captures. In
/// cloud, `--placeholder` is refused, so a custom secret is removed by its
/// listed name; a cloud custom secret with no name cannot be removed and
/// yields no argv at all (the caller counts nothing removed).
pub fn secret_rm_args(sandbox: &str, secret: &StoredSecret) -> Option<Vec<String>> {
    let is_cloud = is_cloud_sandbox(sandbox);
    let mut argv = if is_cloud {
        vec!["--cloud".to_string(), "--no-input".to_string()]
    } else {
        vec!["--no-input".to_string()]
    };
    argv.extend(["secret".to_string(), "rm".to_string()]);
    match &secret.kind {
        StoredKind::Service { name } => argv.push(name.clone()),
        StoredKind::Custom {
            placeholder, name, ..
        } => {
            if is_cloud {
                // Cloud refuses --placeholder; removal is by the listed name.
                argv.push(name.as_ref()?.clone());
            } else {
                argv.push("--placeholder".to_string());
                argv.push(placeholder.clone());
            }
        }
    }
    argv.extend([
        "--sandbox".to_string(),
        sandbox.to_string(),
        "-f".to_string(),
    ]);
    Some(argv)
}

#[derive(serde::Deserialize)]
struct LsOutput {
    #[serde(default)]
    secrets: Vec<ServiceEntry>,
    #[serde(default)]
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

#[derive(serde::Deserialize)]
struct CloudEntry {
    scope: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    secret_type: Option<String>,
    // Custom-only fields; a service entry omits them.
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    env: Option<String>,
    #[serde(default)]
    placeholder: Option<String>,
}

/// Parse `sbx secret ls … --json` output into the stored secrets, in listed
/// order. Two shapes, told apart by the `custom_secrets` key: the local
/// listing (services first, then custom, matching sbx's own order) and the
/// cloud listing, whose flat `secrets` array marks a custom secret with
/// `secret_type: "custom"` and has no `secret` value field. `None` when the
/// output is neither: not JSON at all, a missing / mistyped list, a cloud
/// entry with no `scope`, or a cloud custom entry missing `env` or
/// `placeholder`.
pub fn parse_secret_ls(stdout: &str) -> Option<Vec<StoredSecret>> {
    let trimmed = stdout.trim();
    let trimmed = trimmed
        .rsplit_once("}\n{")
        .map(|(_, tail)| format!("{{\n{tail}"))
        .unwrap_or_else(|| trimmed.to_string());
    let value: serde_json::Value = serde_json::from_str(trimmed.as_str()).ok()?;
    if value.get("custom_secrets").is_none() {
        let shape_ok = serde_json::from_value::<Vec<CloudEntry>>(
            value.get("secrets").cloned().unwrap_or_default(),
        )
        .ok();
        let entries = shape_ok?;
        value.get("secrets")?;
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            let scope = entry.scope?;
            let kind = if entry.secret_type.as_deref() == Some("custom") {
                StoredKind::Custom {
                    env: entry.env?,
                    targets: entry.hosts,
                    placeholder: entry.placeholder?,
                    name: entry.name,
                }
            } else {
                StoredKind::Service { name: entry.name? }
            };
            out.push(StoredSecret { scope, kind });
        }
        return Some(out);
    }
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
                name: None,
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
            source: SecretSource::FromEnv("GH_TOKEN".into()),
            ..Default::default()
        }
    }

    fn custom_from_env() -> SandboxSecret {
        SandboxSecret {
            host: vec!["api.example.com".into(), "www.example.com".into()],
            env: Some("DE_TEST_KEY".into()),
            header: vec!["X-Trace".into()],
            source: SecretSource::FromEnv("DE_TEST_VALUE".into()),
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
            source: SecretSource::Command("/usr/local/bin/get-gh".into()),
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
            source: SecretSource::Ref("op://vault/item/field".into()),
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
    fn secret_source_argv_is_unchanged() {
        // A `Command` source: the same `--command <cmd>` argv as before.
        let command = SandboxSecret {
            service: Some("github".into()),
            source: SecretSource::Command("/usr/local/bin/get-gh".into()),
            ..Default::default()
        };
        let (argv, stdin) = secret_set_args("de-ghost-t", &command);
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
            ],
            "the command argv is byte-for-byte what it was"
        );
        assert!(!stdin);

        // A `Ref` source: the same `--ref <ref>` argv as before.
        let reference = SandboxSecret {
            service: Some("github".into()),
            source: SecretSource::Ref("op://vault/item/field".into()),
            ..Default::default()
        };
        let (argv, stdin) = secret_set_args("de-ghost-t", &reference);
        assert_eq!(
            argv,
            vec![
                "--no-input",
                "secret",
                "set",
                "github",
                "--sandbox",
                "de-ghost-t",
                "--ref",
                "op://vault/item/field",
                "-f"
            ],
            "the ref argv is byte-for-byte what it was"
        );
        assert!(!stdin);

        // A `FromEnv` source: a service secret sends its value on stdin
        // (no `--value-stdin` flag); only a custom secret takes that flag.
        let from_env = SandboxSecret {
            service: Some("github".into()),
            source: SecretSource::FromEnv("GH_TOKEN".into()),
            ..Default::default()
        };
        let (argv, stdin) = secret_set_args("de-ghost-t", &from_env);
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
            ],
            "the service from_env argv is byte-for-byte what it was"
        );
        assert!(stdin, "a from_env value goes on stdin");

        let custom_from_env = SandboxSecret {
            host: vec!["api.example.com".into()],
            env: Some("DE_TEST_KEY".into()),
            source: SecretSource::FromEnv("GH_TOKEN".into()),
            ..Default::default()
        };
        let (argv, stdin) = secret_set_args("de-ghost-t", &custom_from_env);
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
                "--value-stdin"
            ],
            "the custom from_env argv is byte-for-byte what it was"
        );
        assert!(stdin, "a from_env value goes on stdin");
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
                        name: None,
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
    fn parse_secret_ls_reads_the_v0_56_0_capture() {
        let sandbox = parse_secret_ls(include_str!(
            "../../tests/fixtures/sbx/v0.56.0/secret-ls-sandbox.json"
        ))
        .expect("the v0.56.0 sandbox capture parses");
        assert_eq!(
            sandbox,
            vec![
                StoredSecret {
                    scope: "m49-probe-orphan".into(),
                    kind: StoredKind::Service {
                        name: "github".into()
                    },
                },
                StoredSecret {
                    scope: "m49-probe-orphan".into(),
                    kind: StoredKind::Custom {
                        env: "DE_TEST_KEY".into(),
                        targets: vec!["httpbin.org".into()],
                        placeholder: "sbx-cs-Sd25Uho2UaVnTkLq".into(),
                        name: None,
                    },
                },
            ],
            "one service entry and one custom entry, whose new `header_binding` key must not stop the parse",
        );

        let empty = parse_secret_ls(include_str!(
            "../../tests/fixtures/sbx/v0.56.0/secret-ls-empty.json"
        ))
        .expect("the v0.56.0 empty capture parses");
        assert!(empty.is_empty(), "an empty listing is an empty list");
    }

    #[test]
    fn parse_secret_ls_reads_the_v0_57_0_capture() {
        let sandbox = parse_secret_ls(include_str!(
            "../../tests/fixtures/sbx/v0.57.0/secret-ls-sandbox.json"
        ))
        .expect("the v0.57.0 sandbox capture parses");
        assert_eq!(
            sandbox,
            vec![
                StoredSecret {
                    scope: "m57-probe-orphan".into(),
                    kind: StoredKind::Service {
                        name: "github".into()
                    },
                },
                StoredSecret {
                    scope: "m57-probe-orphan".into(),
                    kind: StoredKind::Custom {
                        env: "DE_TEST_KEY".into(),
                        targets: vec!["httpbin.org".into()],
                        placeholder: "sbx-cs-M6hAJGIBCrwrbgvb".into(),
                        name: None,
                    },
                },
            ],
            "one service entry and one custom entry, scoped to the orphan probe",
        );

        let empty = parse_secret_ls(include_str!(
            "../../tests/fixtures/sbx/v0.57.0/secret-ls-empty.json"
        ))
        .expect("the v0.57.0 empty capture parses");
        assert_eq!(empty, Vec::new(), "an empty listing is an empty list");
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
            Some(vec![
                "--no-input".to_string(),
                "secret".to_string(),
                "rm".to_string(),
                "github".to_string(),
                "--sandbox".to_string(),
                "de-ghost-t".to_string(),
                "-f".to_string(),
            ])
        );
        let custom = StoredSecret {
            scope: "de-ghost-t".into(),
            kind: StoredKind::Custom {
                env: "DE_TEST_KEY".into(),
                targets: vec!["api.example.com".into()],
                placeholder: "sbx-cs-JVVBy80kcXS6JzhC".into(),
                name: None,
            },
        };
        assert_eq!(
            secret_rm_args("de-ghost-t", &custom),
            Some(vec![
                "--no-input".to_string(),
                "secret".to_string(),
                "rm".to_string(),
                "--placeholder".to_string(),
                "sbx-cs-JVVBy80kcXS6JzhC".to_string(),
                "--sandbox".to_string(),
                "de-ghost-t".to_string(),
                "-f".to_string(),
            ])
        );
    }
}
