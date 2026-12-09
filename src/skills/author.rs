//! The authoring library (design § 7): `write_skill`'s checks and write,
//! kept out of the executor arm so the logic is unit-testable without a
//! client. The plan makes no change and refuses; the commit writes one
//! file inside one `lock_update`.

use std::path::{Path, PathBuf};

use crate::skills::audit::{self, Level, MAX_AUDIT_FILE_BYTES};
use crate::skills::index::reindex_skill;
use crate::skills::install::{Outcome, Refusal, check_remove_name, now_rfc3339};
use crate::skills::load::parse_skill;
use crate::skills::lock::{LockEntry, LockError, LockFile, Origin, lock_update};
use crate::skills::parse::Strictness;
use crate::skills::store::content_hash;
use crate::skills::validate::check_name;

/// What the plan decided: where the file goes, what it replaces, and
/// whether the skill is new.
pub struct AuthorPlan {
    /// The file's absolute path under `skills/<name>/`.
    pub target: PathBuf,
    /// The existing file's text, when it exists — the panel's diff side.
    pub existing: Option<String>,
    /// True when `skills/<name>/` did not exist before this call.
    pub new_skill: bool,
}

/// The plan (no side effect): every refusal, then the target path, the
/// existing text and whether the skill is new. Writing `SKILL.md`
/// validates at install strictness; the returned warnings (from that
/// validation) ride along to the panel and the result.
pub fn plan_write_skill(
    skills_dir: &Path,
    name: &str,
    path: &str,
    content: &str,
) -> Outcome<(AuthorPlan, Vec<String>)> {
    check_remove_name(name)?;
    check_content_size(content)?;
    let (_lock, lock_diagnostics) = crate::skills::lock::read_lock(skills_dir);
    if let Some(d) = lock_diagnostics.first() {
        return Err(Refusal(d.message.clone()));
    }
    {
        let file = format!("{name}/SKILL.md");
        let bad = check_name(name, name, &file, Strictness::Install)
            .into_iter()
            .filter(|d| d.severity == crate::config::diagnostic::Severity::Error)
            .map(|d| d.to_string())
            .collect::<Vec<_>>();
        if !bad.is_empty() {
            return Err(Refusal(format!(
                "the skill name {name:?} does not meet the standard:\n{}",
                bad.join("\n")
            )));
        }
    }

    let rel = check_rel_path(path)?;
    let dir = skills_dir.join(name);
    let target = dir.join(&rel);
    let exists = dir.symlink_metadata().is_ok();
    let rel_render = rel.to_string_lossy();

    if !exists && rel_render != "SKILL.md" {
        return Err(Refusal(format!(
            "a new skill starts with SKILL.md: skills/{name}/ does not exist, so the first \
             write must be SKILL.md, not {rel_render}"
        )));
    }

    let mut warnings = Vec::new();
    if rel_render.eq_ignore_ascii_case("SKILL.md") {
        let (skill, diagnostics) = parse_skill(name, content, Strictness::Install);
        warnings = diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::diagnostic::Severity::Warning)
            .map(|d| d.to_string())
            .collect();
        let errors: Vec<String> = diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::diagnostic::Severity::Error)
            .map(|d| d.to_string())
            .collect();
        if skill.is_none() || !errors.is_empty() {
            return Err(Refusal(format!(
                "the SKILL.md is not valid at install strictness:\n{}",
                if errors.is_empty() {
                    diagnostics
                        .iter()
                        .map(|d| d.to_string())
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    errors.join("\n")
                }
            )));
        }
    }

    if !exists {
        check_new_skill_free(skills_dir, name)?;
    } else {
        check_authored(skills_dir, name)?;
        check_target_ancestors(&dir, &target)?;
    }

    let existing = std::fs::read_to_string(&target).ok();
    Ok((
        AuthorPlan {
            target,
            existing,
            new_skill: !exists,
        },
        warnings,
    ))
}

/// A write into a skill whose directory exists but the lock does not
/// record (or records as installed) would make the lock lie about where
/// the skill came from.
fn check_new_skill_free(skills_dir: &Path, name: &str) -> Outcome<()> {
    let (lock, _) = crate::skills::lock::read_lock(skills_dir);
    if lock.skills.contains_key(name) {
        return Err(Refusal(format!(
            "the lock records a skill named {name:?} whose directory is missing; \
             remove it with `daemoneye skill remove {name}` first"
        )));
    }
    Ok(())
}

fn check_authored(skills_dir: &Path, name: &str) -> Outcome<()> {
    let (lock, _) = crate::skills::lock::read_lock(skills_dir);
    match lock.skills.get(name) {
        None => Err(Refusal(format!(
            "skills/{name}/ exists but the lock does not record it; \
             an authored skill must start from nothing — remove it with \
             `daemoneye skill remove {name}` first"
        ))),
        Some(entry) if entry.origin != Origin::Authored => Err(Refusal(format!(
            "skills/{name}/ was installed (origin {:?}), not authored; \
             update it with `daemoneye skill update {name}` or remove it with \
             `daemoneye skill remove {name}`",
            entry.origin
        ))),
        Some(_) => Ok(()),
    }
}

/// The path must be relative, forward-slash, dot-free and non-empty, and
/// every existing ancestor between `skills/<name>/` and the target must
/// be a real directory, not a symlink.
fn check_rel_path(path: &str) -> Outcome<PathBuf> {
    if path.is_empty() {
        return Err(Refusal("the path is empty".to_string()));
    }
    if path.contains('\\') {
        return Err(Refusal(format!(
            "the path must use `/`, not `\\`: {path:?}"
        )));
    }
    if path.starts_with('/') {
        return Err(Refusal(format!(
            "the path must be relative to the skill directory, not absolute: {path:?}"
        )));
    }
    let mut rel = PathBuf::new();
    for component in path.split('/') {
        if component.is_empty() || component == "." {
            return Err(Refusal(format!(
                "the path has an empty or `.` component: {path:?}"
            )));
        }
        if component == ".." || component.starts_with('.') {
            return Err(Refusal(format!(
                "the path must not escape the skill directory: {path:?}"
            )));
        }
        rel.push(component);
    }
    Ok(rel)
}

/// Every existing ancestor from `dir` (`skills/<name>` itself) down to
/// `target` — including a target that is itself a symlink — is checked
/// with `symlink_metadata`: a symlinked `skills/<name>` or
/// `skills/<name>/scripts` would send the write outside `skills/`.
fn check_target_ancestors(dir: &Path, target: &Path) -> Outcome<()> {
    if target
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(Refusal(format!(
            "{} is a symlink; a skill file must be a regular file",
            target.display()
        )));
    }
    let mut ancestor = target.parent();
    while let Some(p) = ancestor {
        if !p.starts_with(dir) {
            break;
        }
        match std::fs::symlink_metadata(p) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(Refusal(format!(
                    "{} is a symlink; a skill file must stay inside skills/",
                    p.display()
                )));
            }
            Ok(meta) if !meta.is_dir() => {
                return Err(Refusal(format!(
                    "{} exists and is not a directory",
                    p.display()
                )));
            }
            Ok(_) => {}
            Err(_) => {}
        }
        ancestor = p.parent();
    }
    Ok(())
}

/// Why a write was refused before the panel: too much content.
fn check_content_size(content: &str) -> Outcome<()> {
    let bytes = content.len() as u64;
    if bytes > MAX_AUDIT_FILE_BYTES {
        return Err(Refusal(format!(
            "the content is {bytes} bytes, over the per-file audit cap of \
             {MAX_AUDIT_FILE_BYTES} bytes"
        )));
    }
    Ok(())
}

/// The commit: create the directories, write the file atomically (mode
/// `0644`, `0755` when the content starts with `#!`), recompute the
/// content hash and upsert the lock entry — all inside one `lock_update`.
/// Returns the audit findings rendered over the skill after the write,
/// one line per finding, with the `dangerous` note after a dangerous one.
///
/// A failure puts back what the call changed: an edited file gets its old
/// bytes and mode back, a created file is removed, and the directories the
/// call created are removed when empty. A file that existed before the
/// call is never removed.
pub fn commit_write_skill(
    skills_dir: &Path,
    name: &str,
    path: &str,
    content: &str,
) -> Outcome<Vec<String>> {
    check_content_size(content)?;
    let (plan, _) = plan_write_skill(skills_dir, name, path, content)?;
    let dir = skills_dir.join(name);
    let target = plan.target.clone();
    let parent = target
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| dir.clone());
    let before = Before::capture(skills_dir, &parent, &target);
    let wrote = std::cell::Cell::new(false);

    let result = lock_update(
        skills_dir,
        |file: &mut LockFile| -> Result<Vec<String>, LockError> {
            std::fs::create_dir_all(&parent).map_err(|e| {
                LockError(format!("{} could not be created: {e}", parent.display()))
            })?;
            write_atomic(&target, content.as_bytes(), mode_for(content)).map_err(|e| {
                LockError(format!("{} could not be written: {e}", target.display()))
            })?;
            wrote.set(true);
            let ignored = ignored_fields(&dir, name);
            let findings = audit::audit_dir(&dir, &ignored);
            let mut rendered: Vec<String> = Vec::new();
            for finding in &findings {
                rendered.push(finding.render());
                if finding.level == Level::Dangerous {
                    rendered.push(dangerous_note().to_string());
                }
            }
            let entry = file.skills.get(name).cloned().unwrap_or_else(|| LockEntry {
                source: None,
                commit: None,
                sha256: None,
                content_hash: String::new(),
                installed_at: now_rfc3339(),
                origin: Origin::Authored,
                audit_warnings: Vec::new(),
            });
            let entry = LockEntry {
                content_hash: content_hash(&dir),
                audit_warnings: rendered.clone(),
                ..entry
            };
            file.skills.insert(name.to_string(), entry);
            Ok(rendered)
        },
    );

    match result {
        Ok((findings, _)) => {
            reindex_skill(skills_dir, name);
            Ok(findings)
        }
        Err(e) => {
            before.restore(&target, wrote.get());
            Err(Refusal(format!("the write was not committed: {e}")))
        }
    }
}

/// What the target and its directories were before the commit, so a
/// failed commit can put them back.
struct Before {
    /// The target's bytes and permission bits, when it existed.
    file: Option<(Vec<u8>, u32)>,
    /// The directories between `skills/` and the target that did not
    /// exist, deepest first.
    missing_dirs: Vec<PathBuf>,
}

impl Before {
    fn capture(skills_dir: &Path, parent: &Path, target: &Path) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let file = match (std::fs::read(target), std::fs::metadata(target)) {
            (Ok(bytes), Ok(meta)) => Some((bytes, meta.permissions().mode() & 0o7777)),
            _ => None,
        };
        let mut missing_dirs = Vec::new();
        let mut p = Some(parent);
        while let Some(d) = p {
            if d == skills_dir || !d.starts_with(skills_dir) || d.symlink_metadata().is_ok() {
                break;
            }
            missing_dirs.push(d.to_path_buf());
            p = d.parent();
        }
        Before { file, missing_dirs }
    }

    fn restore(&self, target: &Path, wrote: bool) {
        if wrote {
            match &self.file {
                Some((bytes, mode)) => {
                    let _ = write_atomic(target, bytes, *mode);
                }
                None => {
                    let _ = std::fs::remove_file(target);
                }
            }
        }
        for d in &self.missing_dirs {
            let _ = std::fs::remove_dir(d);
        }
    }
}

/// The readout `ignored` list of the skill's `SKILL.md` as it stands on
/// disk — the audit's `install-recipe` rule reads it (design § 4.1).
fn ignored_fields(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join("SKILL.md"))
        .ok()
        .and_then(|text| parse_skill(name, &text, Strictness::Install).0)
        .map(|skill| skill.ignored)
        .unwrap_or_default()
}

fn mode_for(content: &str) -> u32 {
    if content.starts_with("#!") {
        0o755
    } else {
        0o644
    }
}

/// Write `bytes` to `path` atomically: a temp file in the same directory,
/// set to `mode`, renamed over the target. A failure removes the temp file.
fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("the target has no parent"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("the target has no file name"))?;
    let temp = parent.join(format!(".{}.tmp", file_name.to_string_lossy()));
    let write = || -> std::io::Result<()> {
        {
            let mut f = std::fs::File::create(&temp)?;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(mode))?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        std::fs::rename(&temp, path)
    };
    match write() {
        Ok(()) => Ok(()),
        Err(e) => {
            if std::fs::symlink_metadata(&temp).is_ok() {
                let _ = std::fs::remove_file(&temp);
            }
            Err(e)
        }
    }
}

/// The result's first lines: what was written and how to load it.
pub fn result_text(name: &str, path: &str, new_skill: bool, warnings: &[String]) -> String {
    let mut text = format!("wrote skills/{name}/{path}");
    if new_skill {
        text.push_str(&format!(
            "\n{name} is a new authored skill; load it with activate_skill."
        ));
    }
    for warning in warnings {
        text.push('\n');
        text.push_str(warning);
    }
    text
}

/// `dangerous` gets this extra line after its rendered finding.
fn dangerous_note() -> &'static str {
    "`skill install` would refuse this content; the write is not undone."
}

#[cfg(test)]
#[path = "author_tests.rs"]
mod tests;
