//! `sbx kit validate`: its argv and the parse of its `--json` answer, pure.
//! A child module of `src/shell/mod.rs`, re-exported from `shell::sbx`.

use super::sbx::first_non_empty_line;

/// Argv for `sbx kit validate <reference> --json` with one unqualified
/// `--kit-arg <arg>=<value>` per argument. A local kit is one kit, so its
/// arguments are never qualified with a kit name. A `BTreeMap` iterates in
/// key order, so the arguments land sorted. `--offline` is never passed: it
/// refuses v3 source kits ("no kit builder configured").
pub fn kit_validate_args(
    reference: &str,
    args: &std::collections::BTreeMap<String, String>,
) -> Vec<String> {
    let mut argv = vec![
        "kit".to_string(),
        "validate".to_string(),
        reference.to_string(),
    ];
    for (arg, value) in args {
        argv.push("--kit-arg".to_string());
        argv.push(format!("{arg}={value}"));
    }
    argv.push("--json".to_string());
    argv
}

/// The answer `sbx kit validate` gave about one kit. `Unchecked` means sbx
/// gave no answer DaemonEye could read; output DaemonEye cannot read is
/// never reported as valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KitValidation {
    Valid { warnings: Vec<String> },
    Invalid { error: String },
    Unchecked { reason: String },
}

/// Parse one `sbx kit validate --json` run. Pure. A JSON object with a
/// boolean `valid` is the answer; a non-zero exit without one is the
/// first non-empty stderr line (a leading `error: ` removed); anything
/// else — no exit code (spawn error or timeout), or exit 0 with output
/// that cannot be read — is `Unchecked`.
pub fn parse_kit_validate(code: Option<i32>, stdout: &str, stderr: &str) -> KitValidation {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(stdout.trim())
        && let Some(valid) = value.get("valid").and_then(serde_json::Value::as_bool)
    {
        return if valid {
            KitValidation::Valid {
                warnings: value
                    .get("warnings")
                    .and_then(serde_json::Value::as_array)
                    .map(|list| list.iter().map(warning_text).collect())
                    .unwrap_or_default(),
            }
        } else {
            KitValidation::Invalid {
                error: value
                    .get("error")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("sbx reported the kit invalid without a reason")
                    .to_string(),
            }
        };
    }
    match code {
        None => KitValidation::Unchecked {
            reason: stderr.trim().to_string(),
        },
        Some(0) => KitValidation::Unchecked {
            reason: "unreadable sbx kit validate output".to_string(),
        },
        Some(_) => KitValidation::Invalid {
            error: first_non_empty_line(stderr)
                .map(|l| l.strip_prefix("error: ").map(str::to_string).unwrap_or(l))
                .unwrap_or_default(),
        },
    }
}

/// One element of a validate answer's `warnings` list: its string when it
/// is one, its JSON text otherwise.
fn warning_text(value: &serde_json::Value) -> String {
    match value.as_str() {
        Some(s) => s.to_string(),
        None => value.to_string(),
    }
}
