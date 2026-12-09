//! `skill update`: re-run the install pipeline from a lock entry's
//! re-parsed source, refuse a locally modified skill without `--force`,
//! and swap the directory and the lock entry in one `lock_update`.

use std::cell::Cell;
use std::path::Path;

use super::source::rewrite_spec_ref;
use super::{Outcome, Plan, QuarantineDir, Refusal, prepare_source};
use crate::skills::index::reindex_skill;
use crate::skills::lock::{
    LockEntry, LockError, LockFile, LockSource, LockSourceKind, Origin, lock_update, read_lock,
};
use crate::skills::store::content_hash;

/// What an update found before the plan: the skill is already current.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpToDate {
    pub name: String,
    /// The commit for a git source, the content hash otherwise.
    pub current: String,
}

/// Why the prepared update is not a plain `Prepared`: it may be `up to
/// date`, in which case there is nothing to show or commit.
pub enum UpdateOutcome {
    UpToDate(UpToDate),
    /// An update plan plus the fetched tree in its quarantine, ready to
    /// commit after approval.
    Prepared(Box<PreparedUpdate>),
}

/// One prepared update: the plan with the old and the new commit (or
/// hash), and the quarantine holding the fetched tree.
pub struct PreparedUpdate {
    pub update: UpdatePlan,
    pub quarantine: QuarantineDir,
    /// The selected candidate inside the quarantine.
    pub selected: super::Candidate,
    /// The installed directory's hash read at prepare: the entry's hash,
    /// or the modified one a `--force` update replaces. The commit
    /// refuses if the directory changed since.
    disk_hash: String,
    /// The lock's source kind the update was prepared from.
    kind: LockSourceKind,
}

impl PreparedUpdate {
    /// The update plan's text as the CLI prints it.
    pub fn render(&self) -> String {
        render_update_plan(&self.update)
    }

    /// The quarantine directory holding the fetched tree.
    pub fn quarantine_path(&self) -> &Path {
        &self.quarantine.path
    }
}

/// One prepared update, with the old state it replaces: the CLI shows the
/// old and the new commit (or hash), and the commit re-checks the old
/// hash inside the lock.
pub struct UpdatePlan {
    pub plan: Plan,
    /// The installed content hash read at prepare time.
    pub old_hash: String,
    /// The installed commit, when the source is git.
    pub old_commit: Option<String>,
    /// The fetched commit, when the source is git.
    pub new_commit: Option<String>,
}

/// Render the update plan: like the install plan, with the old and the
/// new commit (or hash) and `replaces: yes`. Pure.
pub fn render_update_plan(update: &UpdatePlan) -> String {
    let mut out = String::new();
    out.push_str(&format!("update {}\n", update.plan.name));
    out.push_str(&format!(
        "source: {} {}\n",
        update.plan.source_kind, update.plan.source_spec
    ));
    let old = update
        .old_commit
        .clone()
        .unwrap_or_else(|| update.old_hash.clone());
    let new = update
        .new_commit
        .clone()
        .unwrap_or_else(|| update.plan.content_hash.clone());
    out.push_str(&format!("old: {old}\n"));
    out.push_str(&format!("new: {new}\n"));
    out.push_str(&format!("content_hash: {}\n", update.plan.content_hash));
    out.push_str(&format!(
        "files: {} file{}, {} bytes\n",
        update.plan.files.len(),
        if update.plan.files.len() == 1 {
            ""
        } else {
            "s"
        },
        update.plan.total_bytes
    ));
    for file in &update.plan.files {
        out.push_str(&format!("  {file}\n"));
    }
    out.push_str(&format!(
        "ignored: {}\n",
        if update.plan.ignored.is_empty() {
            "(none)".to_string()
        } else {
            update.plan.ignored.join(", ")
        }
    ));
    out.push_str(&super::plan::render_audit_lines(&update.plan.audit));
    out.push_str(&format!("readiness: {}\n", update.plan.readiness));
    out.push_str("replaces: yes\n");
    out
}

/// Prepare an update for the installed skill `name`: refuse with no fetch
/// when the skill is not installed from a source, is authored, its
/// directory is missing, or it is locally modified without `--force`.
/// Otherwise re-fetch from the lock's source, with `new_ref` replacing
/// the recorded ref when given, and build the update plan. Production
/// goes through `prepare_update`; the `with_transport` form exists for
/// the tests, whose only file-allowing transport lives under
/// `#[cfg(test)]`.
pub fn prepare_update(
    name: &str,
    new_ref: Option<&str>,
    force: bool,
    skills_dir: &Path,
    quarantine_root: &Path,
) -> Result<UpdateOutcome, Refusal> {
    prepare_update_with_transport(
        name,
        new_ref,
        force,
        skills_dir,
        quarantine_root,
        &super::SourceOptions::from_config(),
    )
}

/// The transport seam. The only file-allowing value lives under
/// `#[cfg(test)]`; production callers reach this only with `Never`.
pub(crate) fn prepare_update_with_transport(
    name: &str,
    new_ref: Option<&str>,
    force: bool,
    skills_dir: &Path,
    quarantine_root: &Path,
    options: &super::SourceOptions,
) -> Result<UpdateOutcome, Refusal> {
    check_update_name(name)?;
    let (lock, _) = read_lock(skills_dir);
    let Some(entry) = lock.skills.get(name) else {
        return Err(Refusal(format!(
            "no skill named {name:?} is installed from a source; only an installed skill can be updated"
        )));
    };
    let Some(source) = &entry.source else {
        return Err(Refusal(format!(
            "the skill {name:?} has no recorded source; it cannot be updated"
        )));
    };
    if entry.origin == Origin::Authored {
        return Err(Refusal(format!(
            "the skill {name:?} is authored, not installed; it cannot be updated"
        )));
    }
    let dir = skills_dir.join(name);
    if !dir.symlink_metadata().is_ok() {
        return Err(Refusal(format!(
            "the skill directory {name:?} is missing from {}",
            skills_dir.display()
        )));
    }
    let disk_hash = content_hash(&dir);
    if disk_hash != entry.content_hash && !force {
        return Err(Refusal(format!(
            "the skill {name:?} has been modified since it was installed; pass --force to replace the local changes"
        )));
    }
    if new_ref.is_some() && source.kind != LockSourceKind::Git {
        return Err(Refusal(format!(
            "--ref applies only to a git source; {name:?} was installed from {}",
            match source.kind {
                LockSourceKind::Local => "a local directory",
                LockSourceKind::Git => "a git source",
                LockSourceKind::Archive => "an archive",
                LockSourceKind::Url => "a URL",
                LockSourceKind::Authored => "an authored skill",
            }
        )));
    }

    let spec = match new_ref {
        Some(r) => rewrite_spec_ref(&source.spec, r),
        None => source.spec.clone(),
    };
    let parsed = super::source::Source::from_lock(source.kind, &spec)?;
    let prepared = prepare_source(
        &parsed,
        Some(name),
        true,
        skills_dir,
        quarantine_root,
        options,
    )?;
    // The selected skill's frontmatter name must equal the installed
    // name: update replaces a directory, it does not rename.
    if prepared.plan.name != name {
        return Err(Refusal(format!(
            "the source's skill is named {:?}, not {name:?}; the installed name would change",
            prepared.plan.name
        )));
    }
    let new_commit = prepared.commit.clone();
    // Up to date: the fetched hash equals the installed one, the commit
    // is unchanged (or the source is local) and no new ref was given. A
    // --force update always prepares, even when the source is unchanged —
    // the user asked for the local changes to be replaced.
    let commit_unchanged = match (&entry.commit, &new_commit) {
        (Some(old), Some(new)) => old == new,
        (None, _) => true,
        (Some(_), None) => false,
    };
    if new_ref.is_none()
        && !force
        && commit_unchanged
        && prepared.plan.content_hash == entry.content_hash
    {
        return Ok(UpdateOutcome::UpToDate(UpToDate {
            name: name.to_string(),
            current: new_commit.unwrap_or_else(|| entry.content_hash.clone()),
        }));
    }
    let update = UpdatePlan {
        plan: prepared.plan,
        old_hash: entry.content_hash.clone(),
        old_commit: entry.commit.clone(),
        new_commit,
    };
    Ok(UpdateOutcome::Prepared(Box::new(PreparedUpdate {
        update,
        quarantine: prepared.quarantine,
        selected: prepared.selected,
        disk_hash,
        kind: prepared.kind,
    })))
}

/// Commit a prepared update inside one `lock_update`: re-check that the
/// entry and the directory still hold the hashes read at prepare, move
/// the installed directory aside into a quarantine directory of its own,
/// move the new tree into `skills/<name>`, and replace the entry. A
/// failure after either move puts both back — the new tree out, the old
/// directory in — and the lock is unchanged; both quarantines are swept
/// on drop.
pub fn commit_update(prepared: PreparedUpdate, skills_dir: &Path) -> Outcome<()> {
    let PreparedUpdate {
        update,
        quarantine,
        selected,
        disk_hash,
        kind: source_kind,
    } = prepared;
    let name = update.plan.name.clone();
    let dir = skills_dir.join(&name);
    let audit_warnings: Vec<String> = update.plan.audit.iter().map(|f| f.render()).collect();
    let new_tree = quarantine.path.join(&selected.rel_dir);
    // The old directory goes to its own quarantine directory: the new
    // tree may be the discovery quarantine itself (a skill at the source's
    // root), so nothing may be moved inside it.
    let quarantine_root = quarantine.path.parent().unwrap_or(&quarantine.path);
    let aside = QuarantineDir::take(quarantine_root).map_err(|e| {
        Refusal(format!(
            "the update could not set the old skill aside under {}: {e}",
            quarantine_root.display()
        ))
    })?;
    let old_aside = aside.path.join("old");

    let moved_old = Cell::new(false);
    let moved_new = Cell::new(false);
    let result = lock_update(skills_dir, |file: &mut LockFile| -> Result<(), LockError> {
        let entry = file
            .skills
            .get(&name)
            .ok_or_else(|| LockError(format!("the lock no longer records the skill {name:?}")))?;
        if entry.content_hash != update.old_hash {
            return Err(LockError(format!(
                "the lock entry of {name:?} changed while the update was prepared"
            )));
        }
        if dir.symlink_metadata().is_err() || content_hash(&dir) != disk_hash {
            return Err(LockError(format!(
                "the skill directory {name:?} changed while the update was prepared"
            )));
        }
        std::fs::rename(&dir, &old_aside)
            .map_err(|e| LockError(format!("the old skill could not be moved aside: {e}")))?;
        moved_old.set(true);
        std::fs::rename(&new_tree, &dir)
            .map_err(|e| LockError(format!("the new skill could not be moved in: {e}")))?;
        moved_new.set(true);
        file.skills.insert(
            name.clone(),
            LockEntry {
                source: Some(LockSource {
                    kind: source_kind,
                    spec: update.plan.source_spec.clone(),
                }),
                commit: update.new_commit.clone(),
                sha256: update.plan.sha256.clone(),
                content_hash: update.plan.content_hash.clone(),
                installed_at: super::now_rfc3339(),
                origin: Origin::Installed,
                audit_warnings,
            },
        );
        Ok(())
    });

    match result {
        Ok(_) => {
            reindex_skill(skills_dir, &name);
            Ok(())
        }
        Err(e) => {
            // The lock was not written. Undo the moves in reverse order.
            if moved_new.get() {
                let _ = std::fs::rename(&dir, &new_tree);
            }
            if moved_old.get() {
                let _ = std::fs::rename(&old_aside, &dir);
            }
            Err(Refusal(format!("the update was not committed: {e}")))
        }
    }
}

/// The update name must be a single path component, as `remove`'s is.
fn check_update_name(name: &str) -> Outcome<()> {
    if name.is_empty() {
        return Err(Refusal("the skill name is empty".to_string()));
    }
    if name.contains('/') || name.contains('\\') {
        return Err(Refusal(format!(
            "the skill name must be one path component, not {name:?}"
        )));
    }
    if name == ".." || name == "." || name.starts_with('.') {
        return Err(Refusal(format!(
            "the skill name must not be a dot-name: {name:?}"
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
