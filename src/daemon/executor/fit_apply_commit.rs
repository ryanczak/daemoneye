//! The commit writer for a sandbox fit apply (M49 phase 09b2): takes the
//! plan (`crate::config::fit_apply::ApplyPlan`) and the paths, writes each
//! part in a fixed order — kit, sbx credential binding, runbook,
//! `config.toml`, the job's sandbox — and on the first failure undoes every
//! earlier write in reverse order, so the write is all-or-nothing (M49
//! README Decisions, "Binding").

use std::path::{Path, PathBuf};

use crate::config::edit::write_config_atomically;
use crate::scheduler::{JobSandbox, ScheduleStore};

use crate::config::fit_apply::ApplyPlan;

/// How to undo one step: owns everything it needs (or borrows the job
/// store, which outlives the commit).
type Undo<'a> = Box<dyn FnOnce() -> Result<(), String> + 'a>;

/// Where the fit's target binding goes: a scheduled job (by id, in the
/// given store) or a runbook file.
pub enum ApplyTarget<'a> {
    Job {
        store: &'a ScheduleStore,
        id: &'a str,
    },
    Runbook {
        path: &'a Path,
    },
}

/// The paths the commit writes beyond the kit: the `config.toml` to edit
/// (`config_text` is the text the plan was made from) and the sbx
/// credential binding file.
pub struct ApplyPaths<'a> {
    pub config_path: &'a Path,
    pub config_text: &'a str,
    pub credentials_path: &'a Path,
}

/// An atomic owner-only file write: a sibling `.<name>.de_tmp` written,
/// fsynced, set to `mode`, then renamed over `path`.
fn write_atomic(path: &Path, text: &str, mode: u32) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let tmp = dir.join(format!(".{file_name}.de_tmp"));
    let result = write_tmp_and_rename(&tmp, path, text, mode);
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn write_tmp_and_rename(tmp: &Path, path: &Path, text: &str, mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)?;
    file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(tmp, path)
}

/// A file's state before the commit touched it: its text, or its absence —
/// with whether the commit created the directory it lives in, so the undo
/// removes exactly what was created.
enum Old {
    Text(String),
    Absent { created_dir: bool },
}

/// Read a file's old text, creating its directory first (at `dir_mode`)
/// when the step calls for it.
fn old_text(path: &Path, dir_mode: Option<u32>) -> Result<Old, String> {
    let dir_existed = path.parent().is_none_or(|d| d.is_dir());
    if let Some(mode) = dir_mode
        && let Some(dir) = path.parent()
    {
        std::fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        if !dir_existed {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode));
        }
    }
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Old::Text(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Old::Absent {
            created_dir: !dir_existed,
        }),
        Err(e) => Err(format!("reading {}: {e}", path.display())),
    }
}

/// Put a file back the way it was: its old text rewritten, or an
/// absent-file removed (and the directory this commit created removed with
/// it).
fn restore(path: PathBuf, old: Old) -> Result<(), String> {
    match old {
        Old::Text(text) => write_atomic(&path, &text, 0o600)
            .map_err(|e| format!("writing {}: {e}", path.display())),
        Old::Absent { created_dir } => {
            std::fs::remove_file(&path).map_err(|e| format!("removing {}: {e}", path.display()))?;
            if created_dir && let Some(dir) = path.parent() {
                std::fs::remove_dir(dir).map_err(|e| format!("removing {}: {e}", dir.display()))?;
            }
            Ok(())
        }
    }
}

/// The kit step: write `kit.yaml` into a directory created `0700` when
/// missing, remembering the old text (or absence, plus whether the
/// directory had to be created) for the undo.
fn kit_step(plan: &ApplyPlan) -> Result<(Undo<'static>, String), String> {
    let kit_path = plan.kit_path.clone();
    let old = old_text(&kit_path, Some(0o700))?;
    write_atomic(&kit_path, &plan.kit_text, 0o600)
        .map_err(|e| format!("writing {}: {e}", kit_path.display()))?;
    let undo = move || restore(kit_path, old);
    Ok((Box::new(undo), format!("kit: {}", plan.kit_path.display())))
}

/// The sbx credential binding step: the binding file's directory is
/// created `0700` when missing, the file written `0600` — the way sbx
/// itself writes it (`tests/fixtures/sbx/v0.56.0/README.md`).
fn credentials_step(text: &str, path: &Path) -> Result<(Undo<'static>, String), String> {
    let old = old_text(path, Some(0o700))?;
    write_atomic(path, text, 0o600).map_err(|e| format!("writing {}: {e}", path.display()))?;
    let undo_path = path.to_path_buf();
    let line = format!("sbx credential binding: {}", path.display());
    let undo = move || restore(undo_path, old);
    Ok((Box::new(undo), line))
}

/// The runbook step: the whole new runbook text, replacing the old. A plan
/// with no runbook text cannot serve a runbook target.
fn runbook_step(plan: &ApplyPlan, path: &Path) -> Result<(Undo<'static>, String), String> {
    let text = plan.runbook_text.clone().ok_or_else(|| {
        "the plan has no runbook text, so it cannot serve a runbook target".to_string()
    })?;
    let old = old_text(path, None)?;
    write_atomic(path, &text, 0o600).map_err(|e| format!("writing {}: {e}", path.display()))?;
    let undo_path = path.to_path_buf();
    let line = format!("runbook: {}", path.display());
    let undo = move || restore(undo_path, old);
    Ok((Box::new(undo), line))
}

/// The `config.toml` step, through the config module's own atomic write.
/// The undo swaps the arguments: the candidate is now what is expected, the
/// old text what is written back.
fn config_step(plan: &ApplyPlan, paths: &ApplyPaths) -> Result<(Undo<'static>, String), String> {
    write_config_atomically(paths.config_path, paths.config_text, &plan.config_candidate)
        .map_err(|e| format!("{e:#}"))?;
    let config_path = paths.config_path.to_path_buf();
    let config_text = paths.config_text.to_string();
    let candidate = plan.config_candidate.clone();
    let undo = move || {
        write_config_atomically(&config_path, &candidate, &config_text)
            .map_err(|e| format!("{e:#}"))
    };
    Ok((
        Box::new(undo),
        format!("config.toml: profile {}", plan.profile),
    ))
}

/// The job step: the job's current sandbox is remembered from the store,
/// then the job is bound to the fit's profile. `Ok(false)` (an unknown id)
/// and `Err` both fail the step.
fn job_step<'a>(
    plan: &ApplyPlan,
    store: &'a ScheduleStore,
    id: &str,
) -> Result<(Undo<'a>, String), String> {
    let old = store
        .list()
        .into_iter()
        .find(|j| j.id == id)
        .map(|j| j.sandbox)
        .ok_or_else(|| format!("job {id} is not in the schedule store"))?;
    let set = store.set_sandbox(id, JobSandbox::Profile(plan.profile.clone()));
    match set {
        Ok(true) => {}
        Ok(false) => return Err(format!("job {id} is not in the schedule store")),
        Err(e) => return Err(format!("{e:#}")),
    }
    let store_id = id.to_string();
    let line = format!("job {id}: sandbox {}", plan.profile);
    let undo = move || {
        store
            .set_sandbox(&store_id, old)
            .map(|_| ())
            .map_err(|e| format!("{e:#}"))
    };
    Ok((Box::new(undo), line))
}

/// Write the plan all-or-nothing. On success, one line per write in step
/// order. On the first failing step, every earlier write is undone in
/// reverse order, and the error names the step and the reason; a failed
/// undo is reported in place of "nothing changed".
pub fn commit_apply(
    plan: &ApplyPlan,
    paths: &ApplyPaths,
    target: &ApplyTarget<'_>,
) -> Result<Vec<String>, String> {
    let mut undos: Vec<(Undo<'_>, &'static str)> = Vec::new();
    let mut lines: Vec<String> = Vec::new();

    macro_rules! push {
        ($step:expr, $name:literal) => {
            match $step {
                Ok((undo, line)) => {
                    undos.push((undo, $name));
                    lines.push(line);
                    None
                }
                Err(e) => Some(e),
            }
        };
    }

    if let Some(e) = push!(kit_step(plan), "kit") {
        return Err(fail("kit", e, undos));
    }
    if let Some(text) = plan.credentials.as_deref()
        && let Some(e) = push!(
            credentials_step(text, paths.credentials_path),
            "credential binding"
        )
    {
        return Err(fail("credential binding", e, undos));
    }
    if let ApplyTarget::Runbook { path } = target
        && let Some(e) = push!(runbook_step(plan, path), "runbook")
    {
        return Err(fail("runbook", e, undos));
    }
    if let Some(e) = push!(config_step(plan, paths), "config.toml") {
        return Err(fail("config.toml", e, undos));
    }
    if let ApplyTarget::Job { store, id } = target
        && let Some(e) = push!(job_step(plan, store, id), "job")
    {
        return Err(fail("job", e, undos));
    }
    Ok(lines)
}

/// Undo every completed step in reverse order; failed undos are collected
/// into the error text in place of "nothing changed".
fn fail(step_name: &str, reason: String, mut undos: Vec<(Undo<'_>, &'static str)>) -> String {
    let mut failed_undos: Vec<String> = Vec::new();
    for (undo, name) in undos.drain(..).rev() {
        if let Err(e) = undo() {
            failed_undos.push(format!("undo of {name} failed: {e} — check it by hand"));
        }
    }
    if failed_undos.is_empty() {
        format!("{step_name} failed: {reason}; every earlier write was undone, nothing changed")
    } else {
        format!("{step_name} failed: {reason}; {}", failed_undos.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::Utc;

    use crate::config::fit_apply::{ApplyInputs, plan_apply};
    use crate::config::fit_drafts::{FitTarget, write_draft};
    use crate::scheduler::{ActionOn, ScheduleKind, ScheduleStore, ScheduledJob};

    use super::*;

    const KIT: &str = "kind: mixin\ncapabilities:\n";

    const PROFILE_TOML: &str = "network = \"none\"\n";

    fn plan_for(root: &Path, target: &FitTarget, credentials: Option<&str>) -> ApplyPlan {
        let runbook_text = match target {
            FitTarget::Runbook(_) => Some("# old runbook\n"),
            FitTarget::Job(_) => None,
        };
        let draft = write_draft(root, target, KIT, PROFILE_TOML).expect("draft written");
        let config_path = root.join("config.toml");
        let kits_dir = root.join("kits");
        plan_apply_inputs(&draft, &config_path, &kits_dir, credentials, runbook_text)
    }

    fn plan_apply_inputs(
        draft: &crate::config::fit_drafts::FitDraft,
        config_path: &Path,
        kits_dir: &Path,
        credentials: Option<&str>,
        runbook_text: Option<&str>,
    ) -> ApplyPlan {
        plan_apply(&ApplyInputs {
            draft,
            config_path,
            config_text: CONFIG_TEXT,
            kits_dir,
            existing_kit: None,
            credentials_text: credentials,
            runbook_text,
        })
        .expect("plan built")
    }

    const CONFIG_TEXT: &str = "[sandbox]\nenabled = true\n";

    fn credential_grant_kit(service: &str) -> String {
        format!(
            "kind: mixin\ncapabilities:\n  \
             - type: com.docker.sandbox/credential@1\n    config:\n      \
             service: {service}\n      apiKey:\n        inject:\n          \
             - domain: httpbin.org\n"
        )
    }

    fn script_job(store: &ScheduleStore) -> String {
        let job = ScheduledJob::new(
            "scan".to_string(),
            ScheduleKind::Every {
                interval_secs: 300,
                next_run: Utc::now(),
            },
            ActionOn::Script("scan.sh".to_string()),
            None,
        );
        store.add(job).expect("job added")
    }

    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn a_job_fit_writes_every_part() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        std::fs::write(root.join("config.toml"), CONFIG_TEXT).expect("config seeded");
        let target = FitTarget::Job("job-1".into());
        let draft = write_draft(root, &target, &credential_grant_kit("gh"), PROFILE_TOML)
            .expect("draft written");
        let plan = plan_apply_inputs(
            &draft,
            &root.join("config.toml"),
            &root.join("kits"),
            Some("bindings: {}\n"),
            None,
        );
        let store = ScheduleStore::new_empty();
        let id = script_job(&store);
        let credentials_path = root.join(".config/sbx/credentials.yaml");
        let lines = commit_apply(
            &plan,
            &ApplyPaths {
                config_path: &root.join("config.toml"),
                config_text: CONFIG_TEXT,
                credentials_path: &credentials_path,
            },
            &ApplyTarget::Job {
                store: &store,
                id: &id,
            },
        )
        .expect("commit succeeded");

        let kit_path = root.join("kits").join(&plan.profile).join("kit.yaml");
        assert_eq!(
            std::fs::read_to_string(&kit_path).expect("kit read"),
            plan.kit_text
        );
        assert_eq!(mode_of(&kit_path), 0o600, "kit is 0600");
        assert_eq!(
            std::fs::read_to_string(&credentials_path).expect("binding read"),
            plan.credentials.as_deref().expect("binding text")
        );
        assert_eq!(mode_of(&credentials_path), 0o600, "binding is 0600");
        assert_eq!(
            mode_of(credentials_path.parent().expect("dir")),
            0o700,
            "binding dir is 0700"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("config.toml")).expect("config read"),
            plan.config_candidate
        );
        assert_eq!(
            store.list()[0].sandbox,
            JobSandbox::Profile(plan.profile.clone()),
            "job bound to the profile"
        );
        assert_eq!(
            lines,
            vec![
                format!("kit: {}", kit_path.display()),
                format!("sbx credential binding: {}", credentials_path.display()),
                format!("config.toml: profile {}", plan.profile),
                format!("job {id}: sandbox {}", plan.profile),
            ],
            "one line per write, in step order"
        );
    }

    #[test]
    fn a_runbook_fit_writes_the_runbook_and_no_job() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        std::fs::write(root.join("config.toml"), CONFIG_TEXT).expect("config seeded");
        let plan = plan_for(root, &FitTarget::Runbook("Disk Check".into()), None);
        let runbook_path = root.join("runbooks/disk.md");
        std::fs::create_dir_all(runbook_path.parent().expect("dir")).expect("runbook dir");
        std::fs::write(&runbook_path, "# Disk check\n").expect("runbook seeded");
        let credentials_path = root.join(".config/sbx/credentials.yaml");
        let lines = commit_apply(
            &plan,
            &ApplyPaths {
                config_path: &root.join("config.toml"),
                config_text: CONFIG_TEXT,
                credentials_path: &credentials_path,
            },
            &ApplyTarget::Runbook {
                path: &runbook_path,
            },
        )
        .expect("commit succeeded");
        assert_eq!(
            std::fs::read_to_string(&runbook_path).expect("runbook read"),
            plan.runbook_text.as_deref().expect("runbook text")
        );
        assert!(
            !credentials_path.exists(),
            "no binding file when the plan has no credentials"
        );
        assert_eq!(
            lines,
            vec![
                format!("kit: {}", plan.kit_path.display()),
                format!("runbook: {}", runbook_path.display()),
                format!("config.toml: profile {}", plan.profile),
            ],
            "kit, runbook and config.toml, in step order"
        );
    }

    #[test]
    fn a_failed_config_write_undoes_the_kit_binding_and_runbook() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        std::fs::write(root.join("config.toml"), CONFIG_TEXT).expect("config seeded");
        let plan = plan_for(
            root,
            &FitTarget::Runbook("Disk Check".into()),
            Some("bindings: {}\n"),
        );
        let runbook_path = root.join("runbooks/disk.md");
        std::fs::create_dir_all(runbook_path.parent().expect("dir")).expect("runbook dir");
        std::fs::write(&runbook_path, "# old runbook\n").expect("runbook seeded");
        let credentials_path = root.join(".config/sbx/credentials.yaml");
        std::fs::create_dir_all(credentials_path.parent().expect("dir")).expect("dir");
        std::fs::write(&credentials_path, "bindings:\n    gh:\n        apiKey:\n            domains:\n                - api.github.com\n").expect("binding seeded");
        std::fs::write(root.join("config.toml"), "[sandbox]\nenabled = false\n")
            .expect("config on disk changed so step 4 refuses");

        let err = commit_apply(
            &plan,
            &ApplyPaths {
                config_path: &root.join("config.toml"),
                config_text: CONFIG_TEXT,
                credentials_path: &credentials_path,
            },
            &ApplyTarget::Runbook {
                path: &runbook_path,
            },
        )
        .expect_err("config step refuses");
        assert!(err.contains("config.toml failed"), "{err}");
        assert!(err.contains("nothing changed"), "{err}");
        assert!(
            !plan.kit_path.exists(),
            "the kit file the step wrote is gone"
        );
        assert!(
            !plan.kit_path.parent().expect("kit dir").exists(),
            "the kit directory the step created is gone"
        );
        assert_eq!(
            std::fs::read_to_string(&credentials_path).expect("binding read"),
            "bindings:\n    gh:\n        apiKey:\n            domains:\n                - api.github.com\n",
            "the binding file holds its old text"
        );
        assert_eq!(
            std::fs::read_to_string(&runbook_path).expect("runbook read"),
            "# old runbook\n",
            "the runbook holds its old text"
        );
    }

    #[test]
    fn a_missing_job_undoes_everything_before_it() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        std::fs::write(root.join("config.toml"), CONFIG_TEXT).expect("config seeded");
        let plan = plan_for(root, &FitTarget::Job("nope".into()), None);
        let store = ScheduleStore::new_empty();
        let credentials_path = root.join(".config/sbx/credentials.yaml");
        let err = commit_apply(
            &plan,
            &ApplyPaths {
                config_path: &root.join("config.toml"),
                config_text: CONFIG_TEXT,
                credentials_path: &credentials_path,
            },
            &ApplyTarget::Job {
                store: &store,
                id: "nope",
            },
        )
        .expect_err("unknown job id");
        assert!(err.contains("job failed"), "{err}");
        assert_eq!(
            std::fs::read_to_string(root.join("config.toml")).expect("config read"),
            CONFIG_TEXT,
            "the config is back to its old text"
        );
        assert!(!plan.kit_path.exists(), "the kit file is gone");
    }

    #[test]
    fn a_kit_already_there_is_restored_on_failure() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        std::fs::write(root.join("config.toml"), CONFIG_TEXT).expect("config seeded");
        let plan = plan_for(root, &FitTarget::Runbook("Disk Check".into()), None);
        std::fs::create_dir_all(plan.kit_path.parent().expect("kit dir")).expect("kit dir");
        std::fs::write(&plan.kit_path, "old").expect("kit seeded");
        std::fs::create_dir_all(root.join("runbooks")).expect("runbooks dir");
        std::fs::write(root.join("runbooks/disk.md"), "# old runbook\n").expect("runbook seeded");
        std::fs::write(root.join("config.toml"), "[sandbox]\nenabled = false\n")
            .expect("config on disk changed so step 4 refuses");

        let err = commit_apply(
            &plan,
            &ApplyPaths {
                config_path: &root.join("config.toml"),
                config_text: CONFIG_TEXT,
                credentials_path: &root.join(".config/sbx/credentials.yaml"),
            },
            &ApplyTarget::Runbook {
                path: &root.join("runbooks/disk.md"),
            },
        )
        .expect_err("config step refuses");
        assert!(err.contains("config.toml failed"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&plan.kit_path).expect("kit read"),
            "old",
            "the old kit text is back"
        );
        assert!(
            plan.kit_path.parent().expect("kit dir").is_dir(),
            "the kit directory still exists"
        );
    }

    #[test]
    fn a_failed_undo_is_reported_to_check_by_hand() {
        let one: Vec<(super::Undo<'_>, &'static str)> =
            vec![(Box::new(|| Err("boom".to_string())), "kit")];
        let text = super::fail("config.toml", "refused".to_string(), one);
        assert_eq!(
            text,
            "config.toml failed: refused; undo of kit failed: boom — check it by hand"
        );
        assert!(!text.contains("nothing changed"), "{text}");

        let two: Vec<(super::Undo<'_>, &'static str)> = vec![
            (Box::new(|| Err("k".to_string())), "kit"),
            (Box::new(|| Err("b".to_string())), "credential binding"),
        ];
        let text = super::fail("config.toml", "refused".to_string(), two);
        assert_eq!(
            text,
            "config.toml failed: refused; undo of credential binding failed: b — check it by hand; \
             undo of kit failed: k — check it by hand"
        );
        assert!(!text.contains("nothing changed"), "{text}");
    }
}
