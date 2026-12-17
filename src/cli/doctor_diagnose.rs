//! The doctor `sbx diagnose` row (M45 05), split out of `doctor.rs` to keep
//! the file under the M31 hygiene cap.

use super::{Check, DoctorInputs, Level};

/// Argv for `sbx diagnose --json`. Read-only: it never starts the daemon.
pub fn diagnose_args() -> Vec<String> {
    vec!["diagnose".to_string(), "--json".to_string()]
}

/// One named check sbx ran, narrowed to what the row shows: name, status,
/// message, hint. `detail` and `id` are dropped — the row never prints raw
/// sbx output, and `detail` can carry host paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnoseCheck {
    pub name: String,
    pub status: String,
    pub message: String,
    pub hint: String,
}

/// The parsed `sbx diagnose --json` answer: the summary counts and the
/// checks that carried a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnoseReport {
    pub checks: Vec<DiagnoseCheck>,
    pub pass: u64,
    pub warn: u64,
    pub fail: u64,
    pub skip: u64,
}

impl DiagnoseReport {
    /// The first non-empty hint of a warn or fail check, `run sbx diagnose`
    /// when none of them has one.
    fn fix(&self) -> String {
        self.checks
            .iter()
            .filter(|c| c.status == "warn" || c.status == "fail")
            .map(|c| c.hint.trim())
            .find(|h| !h.is_empty())
            .map(|h| h.to_string())
            .unwrap_or_else(|| "run sbx diagnose".to_string())
    }
}

/// Parse `sbx diagnose --json` stdout: `{version, summary: {pass, warn,
/// fail, skip}, checks: [{id, name, status, message, detail, hint}, …]}`.
/// `None` when the text is not that shape — sbx exits 1 whenever a check
/// fails, so the caller parses whatever the exit code.
pub fn parse_diagnose(stdout: &str) -> Option<DiagnoseReport> {
    let v: serde_json::Value = serde_json::from_str(stdout).ok()?;
    let summary = v.get("summary")?;
    let checks = v.get("checks")?.as_array()?;
    let mut parsed = Vec::new();
    for c in checks {
        let (name, status, message, hint) = (
            c.get("name")?.as_str()?,
            c.get("status")?.as_str()?,
            c.get("message")?.as_str()?,
            c.get("hint")?.as_str()?,
        );
        parsed.push(DiagnoseCheck {
            name: name.to_string(),
            status: status.to_string(),
            message: message.to_string(),
            hint: hint.to_string(),
        });
    }
    let count = |key: &str| summary.get(key)?.as_u64();
    Some(DiagnoseReport {
        checks: parsed,
        pass: count("pass")?,
        warn: count("warn")?,
        fail: count("fail")?,
        skip: count("skip")?,
    })
}

/// The doctor `sbx diagnose` row: sbx's own installation check, in sbx's own
/// words. It never FAILs — the `sandbox` row owns failure — and it shows only
/// check names, messages and hints, never the raw JSON.
pub(super) fn diagnose_check(inputs: &DoctorInputs) -> Check {
    if !inputs.sandbox_enabled {
        return Check::ok("sbx diagnose", "sandbox disabled");
    }
    let Some(report) = &inputs.sandbox_diagnose else {
        let reason = inputs
            .sandbox_unavailable
            .as_deref()
            .unwrap_or("sbx diagnose gave no readable answer");
        return Check::warn(
            "sbx diagnose",
            format!("not checked: {reason}"),
            "fix the sandbox, then re-run daemoneye doctor",
        );
    };
    let DiagnoseReport {
        checks,
        pass,
        warn,
        fail,
        skip,
    } = report;
    if *warn == 0 && *fail == 0 {
        return Check::ok("sbx diagnose", format!("{pass} pass, {skip} skip"));
    }
    let named = checks
        .iter()
        .filter(|c| c.status == "warn" || c.status == "fail")
        .map(|c| format!("{}: {}", c.name, c.message))
        .collect::<Vec<_>>()
        .join("; ");
    Check {
        name: "sbx diagnose",
        level: Level::Warn,
        detail: named,
        fix: Some(report.fix()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::inputs_base;
    use super::super::{DoctorInputs, Level};
    use super::{DiagnoseReport, diagnose_args, diagnose_check, parse_diagnose};

    fn stopped() -> &'static str {
        include_str!("../../tests/fixtures/sbx/v0.55.0/diagnose-daemon-stopped.json")
    }

    fn running() -> &'static str {
        include_str!("../../tests/fixtures/sbx/v0.55.0/diagnose-daemon-running.json")
    }

    #[test]
    fn diagnose_args_answer_diagnose_json() {
        assert_eq!(
            diagnose_args(),
            vec!["diagnose".to_string(), "--json".to_string()]
        );
    }

    #[test]
    fn parse_diagnose_reads_both_captures() {
        let stopped_report = parse_diagnose(stopped()).expect("the stopped capture parses");
        assert_eq!(stopped_report.pass, 11);
        assert_eq!(stopped_report.warn, 0);
        assert_eq!(stopped_report.fail, 1);
        assert_eq!(stopped_report.skip, 8);
        let daemon = stopped_report
            .checks
            .iter()
            .filter(|c| c.status == "fail")
            .collect::<Vec<_>>();
        assert_eq!(daemon.len(), 1);
        assert_eq!(daemon[0].name, "Daemon");
        assert_eq!(daemon[0].message, "not reachable");

        let running_report = parse_diagnose(running()).expect("the running capture parses");
        assert_eq!(
            running_report,
            DiagnoseReport {
                checks: running_report.checks.clone(),
                pass: 16,
                warn: 0,
                fail: 0,
                skip: 4,
            }
        );
        assert!(
            !running_report
                .checks
                .iter()
                .any(|c| c.status == "fail" || c.status == "warn"),
            "the running capture has no failing or warning check"
        );
    }

    #[test]
    fn parse_diagnose_reads_the_v0_56_0_capture() {
        let report = parse_diagnose(include_str!(
            "../../tests/fixtures/sbx/v0.56.0/diagnose-daemon-running.json"
        ))
        .expect("the v0.56.0 running capture parses");
        assert_eq!(
            (report.pass, report.warn, report.fail, report.skip),
            (17, 0, 0, 4),
            "the summary is the capture's own summary"
        );
        assert!(
            !report
                .checks
                .iter()
                .any(|c| c.status == "fail" || c.status == "warn"),
            "the v0.56.0 running capture reports no failed check"
        );
    }

    #[test]
    fn parse_diagnose_reads_the_v0_57_0_capture() {
        let report = parse_diagnose(include_str!(
            "../../tests/fixtures/sbx/v0.57.0/diagnose-daemon-running.json"
        ))
        .expect("the v0.57.0 running capture parses");
        assert_eq!(
            (report.pass, report.warn, report.fail, report.skip),
            (17, 0, 0, 4),
            "the summary is the capture's own summary"
        );
        assert!(
            !report
                .checks
                .iter()
                .any(|c| c.status == "fail" || c.status == "warn"),
            "the v0.57.0 running capture reports no failed check"
        );
    }

    #[test]
    fn parse_diagnose_refuses_unreadable_output() {
        for junk in [
            "",
            "No sandboxes found.",
            "{}",
            r#"{"summary": {"pass": 1}}"#,
            r#"{"summary": {"pass": "1", "warn": 0, "fail": 0, "skip": 0}, "checks": []}"#,
            r#"{"summary": {"pass": 1, "warn": 0, "fail": 0, "skip": 0}, "checks": [{"name": "x"}]}"#,
        ] {
            assert!(
                parse_diagnose(junk).is_none(),
                "`{junk}` must not read as a report"
            );
        }
    }

    #[test]
    fn diagnose_row_warns_naming_failing_checks() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: None,
            sandbox_unavailable: Some(
                "sandbox unavailable: the sbx daemon is not running".to_string(),
            ),
            sandbox_diagnose: parse_diagnose(stopped()),
            ..inputs_base()
        };
        let row = diagnose_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(
            row.detail.contains("Daemon: not reachable"),
            "the warn names the failing check: {}",
            row.detail
        );
        assert_ne!(row.level, Level::Fail, "diagnose never FAILs");
        assert_eq!(
            row.fix.as_deref(),
            Some("Run: sbx daemon start"),
            "the fix is the check's own hint: {row:?}"
        );
    }

    #[test]
    fn diagnose_row_ok_when_nothing_fails() {
        let inputs = DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: Some("sbx v0.55.0".to_string()),
            sandbox_diagnose: parse_diagnose(running()),
            ..inputs_base()
        };
        let row = diagnose_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert!(
            row.detail.contains("16 pass"),
            "the detail counts the passes: {}",
            row.detail
        );
    }

    #[test]
    fn diagnose_row_disabled_and_unchecked() {
        let disabled = diagnose_check(&DoctorInputs {
            sandbox_enabled: false,
            ..inputs_base()
        });
        assert_eq!(disabled.level, Level::Ok, "{disabled:?}");
        assert_eq!(disabled.detail, "sandbox disabled", "{disabled:?}");

        let unchecked = diagnose_check(&DoctorInputs {
            sandbox_enabled: true,
            sandbox_preflight_ok: None,
            sandbox_unavailable: Some("sbx not found".to_string()),
            sandbox_diagnose: None,
            ..inputs_base()
        });
        assert_eq!(unchecked.level, Level::Warn, "{unchecked:?}");
        assert!(
            unchecked.detail.contains("not checked:"),
            "the warn says it could not run: {unchecked:?}"
        );
        assert!(
            unchecked.detail.contains("sbx not found"),
            "the warn carries the reason: {unchecked:?}"
        );
        assert_ne!(unchecked.level, Level::Fail, "diagnose never FAILs");
    }
}
