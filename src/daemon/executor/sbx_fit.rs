//! The sbx half of draft validation (M49 phase 06): after DaemonEye's own
//! checks ([`crate::config::fit_drafts::check_draft`]) find no error, the
//! draft's kit is validated by `sbx kit validate` at its draft kit
//! directory. Nothing calls this yet: phase 07a's trial engine and phase
//! 07b's `trial_sandbox` tool are the consumers.

use crate::config::fit_drafts::{DraftProblem, DraftSeverity, FitDraft};
use crate::daemon::executor::sbx_lifecycle::validate_kit;
use crate::shell::SbxRunner;
use crate::shell::sbx::KitValidation;
use std::path::Path;

/// The full answer about one draft: DaemonEye's problems and, when none of
/// them is an Error, sbx's verdict on the draft kit.
#[derive(Debug, Clone)]
pub struct DraftReport {
    pub problems: Vec<DraftProblem>,
    pub sbx: Option<KitValidation>,
}

impl DraftReport {
    /// A draft is valid only when no problem is an Error and sbx said the
    /// kit is valid. An `Unchecked` sbx answer is never valid.
    pub fn is_valid(&self) -> bool {
        self.problems
            .iter()
            .all(|p| p.severity != DraftSeverity::Error)
            && matches!(self.sbx, Some(KitValidation::Valid { .. }))
    }
}

/// Validate one draft: DaemonEye's checks first; only a draft with no
/// Error reaches sbx, exactly one `sbx kit validate` call at the draft's
/// kit directory with the profile's `kit_args` for it.
pub async fn validate_draft(run: &SbxRunner, draft: &FitDraft, home: &Path) -> DraftReport {
    let problems = crate::config::fit_drafts::check_draft(draft, home);
    if problems.iter().any(|p| p.severity == DraftSeverity::Error) {
        return DraftReport {
            problems,
            sbx: None,
        };
    }
    let args = toml::from_str::<crate::config::SandboxProfile>(&draft.profile_toml)
        .ok()
        .and_then(|profile| profile.kit_args.get(&draft.name).cloned())
        .unwrap_or_default();
    let sbx = validate_kit(run, &draft.kit_dir().to_string_lossy(), &args).await;
    DraftReport {
        problems,
        sbx: Some(sbx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::executor::ghost_sandbox::test_support::{self, fake};
    use crate::shell::VmRun;
    use std::path::PathBuf;

    fn draft_with_error() -> FitDraft {
        FitDraft {
            target: crate::config::fit_drafts::FitTarget::Runbook("Disk Check".into()),
            name: "fit-rb-disk-check".into(),
            dir: PathBuf::from("/unused"),
            kit_yaml: "kind: mixin\n".into(),
            profile_toml: "network = \"proxy\"\n".into(),
        }
    }

    fn good_draft(root: &Path) -> FitDraft {
        crate::config::fit_drafts::write_draft(
            root,
            &crate::config::fit_drafts::FitTarget::Runbook("Disk Check".into()),
            "schemaVersion: \"3\"\nkind: mixin\ncapabilities:\n  - type: \
             com.docker.sandbox/network-policy@2\n    config:\n      runtime:\n        allow: \
             [api.example.com]\n  - type: com.docker.sandbox/volume@1\n    config:\n      \
             tmpfs: true\n",
            "network = \"proxy\"\nmixins = [\"fit-rb-disk-check\"]\n",
        )
        .expect("write draft")
    }

    fn valid_json() -> VmRun {
        test_support::run(
            Some(0),
            include_str!("../../../tests/fixtures/sbx/v0.56.0/kit-validate-valid.json"),
            "",
        )
    }

    #[tokio::test]
    async fn a_draft_with_an_error_never_calls_sbx() {
        let tmp = tempfile::tempdir().expect("temp root");
        let (run, calls, _canned) = fake();
        let report = validate_draft(&run, &draft_with_error(), tmp.path()).await;
        assert!(report.sbx.is_none());
        assert!(!report.is_valid());
        assert!(calls.lock().expect("calls").is_empty());
    }

    #[tokio::test]
    async fn a_clean_draft_is_validated_by_sbx_at_its_kit_dir() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = good_draft(tmp.path());
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        let report = validate_draft(&run, &draft, tmp.path()).await;
        assert_eq!(
            calls.lock().expect("calls").clone(),
            vec![vec![
                "kit".to_string(),
                "validate".to_string(),
                draft.kit_dir().to_string_lossy().to_string(),
                "--json".to_string(),
            ]]
        );
        assert!(
            matches!(report.sbx, Some(KitValidation::Valid { .. })),
            "{report:?}"
        );
        assert!(report.is_valid());
    }

    #[tokio::test]
    async fn kit_args_for_the_draft_kit_reach_sbx() {
        let tmp = tempfile::tempdir().expect("temp root");
        let mut draft = good_draft(tmp.path());
        draft.profile_toml = "network = \"proxy\"\nmixins = [\"fit-rb-disk-check\"]\n\n\
                              [kit_args.fit-rb-disk-check]\nregion = \"eu\"\n"
            .into();
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        let report = validate_draft(&run, &draft, tmp.path()).await;
        let argv = &calls.lock().expect("calls")[0];
        let i = argv
            .iter()
            .position(|a| a == "--kit-arg")
            .expect("--kit-arg recorded");
        assert_eq!(argv[i + 1], "region=eu");
        assert!(report.is_valid());
    }

    #[tokio::test]
    async fn an_sbx_refusal_is_not_valid() {
        let tmp = tempfile::tempdir().expect("temp root");
        let (run, _calls, canned) = fake();
        canned.lock().expect("canned").push(test_support::run(
            Some(1),
            include_str!("../../../tests/fixtures/sbx/v0.56.0/kit-validate-schema-error.json"),
            include_str!(
                "../../../tests/fixtures/sbx/v0.56.0/kit-validate-schema-error-stderr.txt"
            ),
        ));
        let report = validate_draft(&run, &good_draft(tmp.path()), tmp.path()).await;
        assert!(matches!(report.sbx, Some(KitValidation::Invalid { .. })));
        assert!(!report.is_valid());

        let (run, _calls, canned) = fake();
        canned
            .lock()
            .expect("canned")
            .push(test_support::run(None, "", ""));
        let report = validate_draft(&run, &good_draft(tmp.path()), tmp.path()).await;
        assert!(matches!(report.sbx, Some(KitValidation::Unchecked { .. })));
        assert!(!report.is_valid());
    }
}
