//! The doctor `skills` row (M47 phase 11), split out of `doctor.rs` to keep
//! the file under the M31 hygiene cap. Never a FAIL.

use super::{Check, DoctorInputs};

/// The facts the `skills` row needs, gathered once by `gather` in
/// `doctor.rs` (via [`skills_facts`]): plain data, so the tests hand-build
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SkillsForCheck {
    /// One entry per installed skill, in scan order.
    pub entries: Vec<SkillForCheck>,
}

/// The facts about one installed skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillForCheck {
    /// The directory name — the skill's identity.
    pub name: String,
    /// `true` when the `SKILL.md` parsed with no `Error` diagnostic.
    pub valid: bool,
    /// The first `Error` diagnostic's message, when invalid.
    pub error: Option<String>,
    /// The lock status: `tracked`, `modified` or `untracked`.
    pub status: &'static str,
    /// The missing readiness requirements, rendered.
    pub missing: Vec<String>,
    /// The audit findings' counts: warnings and dangerous.
    pub audit_warnings: usize,
    pub audit_dangerous: usize,
}

impl SkillsForCheck {
    /// The collected facts over a scan of `skills_dir`, probed against the
    /// real host for readiness. `gather` calls this; tests never do.
    pub fn collect(skills_dir: &std::path::Path) -> Self {
        let scan = crate::skills::store::scan(skills_dir);
        let host = crate::skills::readiness::RealHost;
        let entries = scan
            .entries
            .iter()
            .map(|entry| {
                let error = entry
                    .diagnostics
                    .iter()
                    .find(|d| d.severity == crate::config::diagnostic::Severity::Error)
                    .map(|d| d.message.clone());
                let missing = entry
                    .skill
                    .as_ref()
                    .map(|s| {
                        s.requirements
                            .missing(&host)
                            .iter()
                            .map(|m| m.to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                let findings = entry
                    .skill
                    .as_ref()
                    .map(|s| crate::skills::audit::audit_dir(&entry.path, &s.ignored))
                    .unwrap_or_default();
                SkillForCheck {
                    name: entry.name.clone(),
                    valid: entry.is_valid(),
                    error,
                    status: entry.status.render(),
                    missing,
                    audit_warnings: findings
                        .iter()
                        .filter(|f| f.level == crate::skills::audit::Level::Warning)
                        .count(),
                    audit_dangerous: findings
                        .iter()
                        .filter(|f| f.level == crate::skills::audit::Level::Dangerous)
                        .count(),
                }
            })
            .collect();
        SkillsForCheck { entries }
    }
}

/// The doctor `skills` row: what the installed skills look like. It never
/// FAILs, so it never changes doctor's exit code.
pub(super) fn skills_check(inputs: &DoctorInputs) -> Check {
    let Some(skills) = &inputs.skills else {
        return Check::ok("skills", "none installed");
    };
    if !inputs.skills_enabled {
        return Check::ok("skills", "disabled");
    }
    if skills.entries.is_empty() {
        return Check::ok("skills", "none installed");
    }
    let mut problems: Vec<String> = Vec::new();
    for entry in &skills.entries {
        if !entry.valid {
            problems.push(format!(
                "{}: {}",
                entry.name,
                entry.error.as_deref().unwrap_or("invalid")
            ));
        }
        if entry.status == "modified" {
            problems.push(format!("{}: modified", entry.name));
        }
        if !entry.missing.is_empty() {
            problems.push(format!(
                "{}: not ready — missing: {}",
                entry.name,
                entry.missing.join(", ")
            ));
        }
        if entry.audit_dangerous > 0 {
            problems.push(format!(
                "{}: audit: {} dangerous",
                entry.name, entry.audit_dangerous
            ));
        } else if entry.audit_warnings > 0 {
            problems.push(format!(
                "{}: audit: {} warning(s)",
                entry.name, entry.audit_warnings
            ));
        }
    }
    if problems.is_empty() {
        let count = if skills.entries.len() == 1 {
            "1 installed".to_string()
        } else {
            format!("{} installed", skills.entries.len())
        };
        Check::ok("skills", format!("{count}, all valid and ready"))
    } else {
        Check::warn("skills", problems.join("; "), "run daemoneye skill check")
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::inputs_base;
    use super::super::{DoctorInputs, Level, exit_code};
    use super::{SkillForCheck, SkillsForCheck, skills_check};

    fn skill(name: &str) -> SkillForCheck {
        SkillForCheck {
            name: name.to_string(),
            valid: true,
            error: None,
            status: "tracked",
            missing: Vec::new(),
            audit_warnings: 0,
            audit_dangerous: 0,
        }
    }

    #[test]
    fn skills_check_ok_when_disabled() {
        let inputs = DoctorInputs {
            skills_enabled: false,
            skills: Some(SkillsForCheck {
                entries: vec![skill("anything")],
            }),
            ..inputs_base()
        };
        let row = skills_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "disabled", "{row:?}");
        assert_eq!(exit_code(std::slice::from_ref(&row)), 0);
    }

    #[test]
    fn skills_check_ok_when_none_installed() {
        let inputs = DoctorInputs {
            skills_enabled: true,
            skills: Some(SkillsForCheck {
                entries: Vec::new(),
            }),
            ..inputs_base()
        };
        let row = skills_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "none installed", "{row:?}");
    }

    #[test]
    fn skills_check_warns_naming_each_problem() {
        let invalid = SkillForCheck {
            error: Some("the directory holds no SKILL.md (or skill.md)".to_string()),
            valid: false,
            ..skill("broken")
        };
        let modified = SkillForCheck {
            status: "modified",
            ..skill("edited")
        };
        let not_ready = SkillForCheck {
            missing: vec!["bin: jq".to_string()],
            ..skill("needy")
        };
        let audited = SkillForCheck {
            audit_warnings: 2,
            ..skill("risky")
        };
        let inputs = DoctorInputs {
            skills_enabled: true,
            skills: Some(SkillsForCheck {
                entries: vec![invalid, modified, not_ready, audited],
            }),
            ..inputs_base()
        };
        let row = skills_check(&inputs);
        assert_eq!(row.level, Level::Warn, "never a FAIL: {row:?}");
        assert_eq!(exit_code(std::slice::from_ref(&row)), 0);
        for name in ["broken", "edited", "needy", "risky"] {
            assert!(
                row.detail.contains(name),
                "the warn must name {name}: {}",
                row.detail
            );
        }
        assert!(row.detail.contains("modified"), "{row:?}");
        assert!(row.detail.contains("not ready"), "{row:?}");
        assert!(row.detail.contains("audit: 2 warning(s)"), "{row:?}");
    }

    #[test]
    fn skills_check_warns_on_a_dangerous_audit_finding() {
        let audited = SkillForCheck {
            audit_dangerous: 1,
            ..skill("dangerous")
        };
        let inputs = DoctorInputs {
            skills_enabled: true,
            skills: Some(SkillsForCheck {
                entries: vec![audited],
            }),
            ..inputs_base()
        };
        let row = skills_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert!(row.detail.contains("1 dangerous"), "{row:?}");
    }

    #[test]
    fn skills_check_ok_when_all_valid_and_ready() {
        let inputs = DoctorInputs {
            skills_enabled: true,
            skills: Some(SkillsForCheck {
                entries: vec![skill("alpha"), skill("beta")],
            }),
            ..inputs_base()
        };
        let row = skills_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "2 installed, all valid and ready", "{row:?}");
    }
}
