//! The doctor `approvals` row (M51 08a), split out of `doctor.rs` to keep
//! the file under the M31 hygiene cap. Never a FAIL: a malformed
//! `[approvals]` is already an `Error` on the `config` row.

use super::Check;

/// The doctor `approvals` row: what the `[approvals]` table says. It never
/// FAILs, so it never changes doctor's exit code.
pub(super) fn approvals_check(cfg: &crate::config::ApprovalsConfig) -> Check {
    if cfg.yolo {
        return Check::warn(
            "approvals",
            "yolo = true — every chat session starts in YOLO (the floor still asks)",
            "set [approvals] yolo = false and turn YOLO on per session with \
             `daemoneye chat --yolo` or /approvals yolo on",
        );
    }
    let mut allow: Vec<&str> = Vec::new();
    let mut deny: Vec<&str> = Vec::new();
    for (name, gate) in cfg.gates() {
        if name == "commands" {
            continue;
        }
        match gate.mode().as_str() {
            "allow" => allow.push(name),
            "deny" => deny.push(name),
            _ => {}
        }
    }
    Check::ok(
        "approvals",
        format!(
            "commands {}; allow: {}; deny: {}",
            cfg.commands.mode().as_str(),
            if allow.is_empty() {
                "none".to_string()
            } else {
                allow.join(", ")
            },
            if deny.is_empty() {
                "none".to_string()
            } else {
                deny.join(", ")
            },
        ),
    )
}

/// The `approvals` row's own test coverage lives here, with the wiring
/// covered by `doctor.rs`'s order test.
#[cfg(test)]
mod tests {
    use super::super::Level;
    use super::approvals_check;
    use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};

    #[test]
    fn doctor_approvals_warns_while_yolo_is_set() {
        let cfg = ApprovalsConfig {
            yolo: true,
            ..ApprovalsConfig::default()
        };
        let row = approvals_check(&cfg);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(row.detail.contains("yolo"), "{row:?}");
        let fix = row.fix.as_deref().expect("the yolo fix must exist");
        assert!(fix.contains("--yolo"), "{fix}");
    }

    #[test]
    fn doctor_approvals_summarises_the_gates() {
        let cfg = ApprovalsConfig::default();
        let row = approvals_check(&cfg);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(
            row.detail, "commands safe; allow: none; deny: none",
            "{row:?}"
        );

        let cfg = ApprovalsConfig {
            scripts: GateSetting::new(ApprovalMode::Allow),
            runbooks: GateSetting::new(ApprovalMode::Allow),
            deletes: GateSetting::new(ApprovalMode::Deny),
            ..ApprovalsConfig::default()
        };
        let row = approvals_check(&cfg);
        assert_eq!(
            row.detail, "commands safe; allow: scripts, runbooks; deny: deletes",
            "{row:?}"
        );
    }

    #[test]
    fn doctor_approvals_never_fails() {
        let cfg = ApprovalsConfig {
            yolo: true,
            commands: GateSetting::new(ApprovalMode::Deny),
            ..ApprovalsConfig::default()
        };
        let row = approvals_check(&cfg);
        assert_ne!(row.level, Level::Fail, "{row:?}");
    }
}
