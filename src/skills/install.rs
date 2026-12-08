//! The install pipeline (design § 4): fetch into a quarantine, discover
//! the skills there, validate at install strictness, build a plan, and —
//! after approval — commit into `skills/<name>/` with a lock entry. The
//! local source is the only one in this phase; git (04b) and archives
//! (05) extend `Source` without changing this API.
//!
//! Every pipeline function takes `skills_dir` and the quarantine root as
//! parameters: only the CLI reads the real constructors, so tests pass
//! temp directories and never touch `~/.daemoneye`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::diagnostic::Diagnostic;
use crate::skills::lock::{LockEntry, LockFile, LockSource, LockSourceKind, Origin, lock_update};
use crate::skills::parse::Strictness;
use crate::skills::readiness::RealHost;
use crate::skills::store::content_hash;
use crate::skills::{LockError, parse_skill};

mod discover;
mod download;
mod extract;
mod fetch;
mod git;
mod source;
pub(crate) mod update;

pub(crate) use git::FileTransport;
use git::fetch_git;

pub use discover::{Candidate, discover};
pub use extract::{ArchiveKind, Caps, extract_archive};
pub use fetch::{FetchOutcome, fetch_local};
pub use source::Source;
pub use update::{
    PreparedUpdate, UpToDate, UpdateOutcome, UpdatePlan, commit_update, prepare_update,
    render_update_plan,
};

/// Caps on what a source may contribute: 50 MiB in total and 10 000 files.
pub const MAX_TOTAL_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_FILES: usize = 10_000;

/// Why an install (or a remove) was refused: a message for the operator.
/// Returned as a value, not an error — a refusal is a normal outcome the
/// caller reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A `Result` whose error side is a refusal message.
pub type Outcome<T> = Result<T, Refusal>;

/// One install, prepared: the plan to show, the quarantine directory
/// holding the fetched copy, and the selected candidate inside it.
/// Committing consumes the prepared install; dropping it removes the
/// quarantine.
pub struct Prepared {
    pub plan: Plan,
    quarantine: QuarantineDir,
    pub selected: Candidate,
    /// The lock's source kind for this install.
    pub kind: LockSourceKind,
    /// The resolved commit, for a git source; `None` otherwise.
    pub commit: Option<String>,
}

impl Prepared {
    /// The plan's text as the CLI and the chat panel print it.
    pub fn render_plan(&self) -> String {
        render_plan(&self.plan)
    }

    /// The quarantine directory this prepared install holds.
    pub fn quarantine_path(&self) -> &Path {
        &self.quarantine.path
    }
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared")
            .field("plan", &self.plan)
            .field("quarantine", &self.quarantine.path)
            .finish()
    }
}

/// The plan: what an install would do, shown before approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The installed name — the skill's frontmatter `name`.
    pub name: String,
    /// The source kind (`local` here) and the spec as the user gave it.
    pub source_kind: &'static str,
    pub source_spec: String,
    /// `sha256:…` over the selected directory.
    pub content_hash: String,
    /// The archive's own sha256 (lowercase hex), for an archive source.
    pub sha256: Option<String>,
    /// The selected directory's files, as sorted `/`-joined relative paths.
    pub files: Vec<String>,
    /// The total size of those files, in bytes.
    pub total_bytes: u64,
    /// The frontmatter fields DaemonEye ignores, sorted dotted names.
    pub ignored: Vec<String>,
    /// `Ready.` or `needs: …`.
    pub readiness: String,
    /// Whether this install replaces an already-installed skill of the
    /// same name. Always false in this phase; `update` (04b) sets it.
    pub replaces: bool,
}

/// Render the plan for the CLI and the chat panel. Pure.
pub fn render_plan(plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str(&format!("install {}\n", plan.name));
    out.push_str(&format!(
        "source: {} {}\n",
        plan.source_kind, plan.source_spec
    ));
    if let Some(sha256) = &plan.sha256 {
        out.push_str(&format!("sha256: {sha256}\n"));
    }
    out.push_str(&format!("content_hash: {}\n", plan.content_hash));
    out.push_str(&format!(
        "files: {} file{}, {} bytes\n",
        plan.files.len(),
        if plan.files.len() == 1 { "" } else { "s" },
        plan.total_bytes
    ));
    for file in &plan.files {
        out.push_str(&format!("  {file}\n"));
    }
    out.push_str(&format!(
        "ignored: {}\n",
        if plan.ignored.is_empty() {
            "(none)".to_string()
        } else {
            plan.ignored.join(", ")
        }
    ));
    out.push_str(&format!("readiness: {}\n", plan.readiness));
    out.push_str(&format!(
        "replaces: {}\n",
        if plan.replaces { "yes" } else { "no" }
    ));
    out
}

/// The quarantine: one subdirectory under the quarantine root, mode
/// `0700`, removed on drop — so it goes on every exit path: success,
/// refusal, error, and a plan that is never committed.
pub struct QuarantineDir {
    pub path: PathBuf,
}

impl QuarantineDir {
    /// Take a fresh subdirectory under `root`, first sweeping leftovers
    /// older than 24 hours (a crashed earlier run).
    pub fn take(root: &Path) -> io::Result<Self> {
        sweep_stale(root);
        fs::create_dir_all(root)?;
        let path = root.join(format!(
            "install-{}-{}",
            std::process::id(),
            unique_suffix()
        ));
        fs::create_dir(&path)?;
        set_mode_0700(&path);
        Ok(QuarantineDir { path })
    }
}

impl Drop for QuarantineDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_nanos();
    format!("{now:x}{n:x}")
}

fn set_mode_0700(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

/// Remove quarantine subdirectories older than 24 hours. Best effort: a
/// leftover that cannot be removed now is removed by the next run.
fn sweep_stale(root: &Path) {
    let Ok(read) = fs::read_dir(root) else {
        return;
    };
    let cutoff = std::time::SystemTime::now() - Duration::from_secs(24 * 60 * 60);
    for entry in read.flatten() {
        let path = entry.path();
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::now());
        if modified < cutoff {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

/// Run the pipeline up to (but not past) the commit: fetch the source into
/// a fresh quarantine, discover, select, validate, and build the plan.
/// On any refusal the quarantine is gone — `Prepared` was never built or
/// was dropped.
pub fn prepare_install(
    spec: &str,
    requested_name: Option<&str>,
    skills_dir: &Path,
    quarantine_root: &Path,
) -> Outcome<Prepared> {
    prepare_source(
        &Source::parse(spec)?,
        requested_name,
        false,
        skills_dir,
        quarantine_root,
        &SourceOptions::from_config(),
    )
}

/// The pipeline over a parsed source. `replaces` is set by `update` only:
/// the installed skill of the same name is what the plan replaces, so the
/// name check lets it pass (the update's commit re-checks inside the
/// lock). The options bundle the test seams (`transport`, the URL policy)
/// and the live download cap: production builds it from
/// `config::current().skills`; the only permissive values live under
/// `#[cfg(test)]`.
pub(crate) struct SourceOptions {
    pub transport: FileTransport,
    pub url_policy: download::UrlPolicy,
    pub max_download_bytes: u64,
}

impl SourceOptions {
    /// Production: the file protocol off, `https`-only downloads, the cap
    /// from the running config's `[skills]` section.
    pub fn from_config() -> Self {
        let skills = &crate::config::current().skills;
        SourceOptions {
            transport: FileTransport::Never,
            url_policy: download::UrlPolicy::HttpsOnly,
            max_download_bytes: skills.max_download_bytes.get(),
        }
    }

    /// The test value: the only file-allowing transport and the only
    /// loopback-allowing URL policy, and both exist under `#[cfg(test)]`.
    #[cfg(test)]
    pub fn test() -> Self {
        SourceOptions {
            transport: FileTransport::Allow,
            url_policy: download::UrlPolicy::LoopbackHttpAllowed,
            max_download_bytes: crate::config::ByteSize::from_bytes(1024 * 1024).get(),
        }
    }
}

pub(crate) fn prepare_source(
    source: &Source,
    requested_name: Option<&str>,
    replaces: bool,
    skills_dir: &Path,
    quarantine_root: &Path,
    options: &SourceOptions,
) -> Outcome<Prepared> {
    let quarantine = QuarantineDir::take(quarantine_root).map_err(|e| {
        Refusal(format!(
            "the quarantine could not be created under {}: {e}",
            quarantine_root.display()
        ))
    })?;
    // Git fetches into its own clone directory under the same quarantine
    // root; local copies straight into the discovery quarantine. The
    // source kind, spec and commit come out of the fetch and land in the
    // plan and the lock together.
    let fetched;
    let mut source_kind: &'static str = "";
    let source_spec: String;
    let mut commit: Option<String> = None;
    let mut sha256: Option<String> = None;
    match source {
        Source::Local { path, spec } => {
            fetched = fetch_local(path, &quarantine.path)?;
            source_kind = "local";
            source_spec = spec.clone();
        }
        Source::Git { .. } => {
            // The clone sits in its own quarantine directory, outside the
            // discovery tree; it is dropped (removed) once copied.
            let clone = QuarantineDir::take(quarantine_root).map_err(|e| {
                Refusal(format!(
                    "the git clone directory could not be created under {}: {e}",
                    quarantine_root.display()
                ))
            })?;
            let git_fetched = fetch_git(source, &clone.path, &quarantine.path, options.transport)?;
            fetched = git_fetched.outcome;
            commit = Some(git_fetched.commit);
            source_kind = "git";
            source_spec = source.spec().to_string();
        }
        Source::Archive { spec, path, kind } => {
            sha256 = Some(file_sha256(path)?);
            fetched = extract_archive(path, *kind, &quarantine.path, Caps::DEFAULT)?;
            source_kind = "archive";
            source_spec = spec.clone();
        }
        Source::Download { spec, url, file } => {
            let (held, downloaded) = download::download(
                url,
                quarantine_root,
                options.url_policy,
                options.max_download_bytes,
            )?;
            sha256 = Some(downloaded.sha256.clone());
            fetched = place_download(file, &downloaded.path, &quarantine.path, &mut source_kind)?;
            source_spec = spec.clone();
            drop(held);
        }
    };

    let candidates = discover(&quarantine.path);
    let selected = select_candidate(&candidates, requested_name)?;
    // Both offender lists live in the quarantine-root-relative space: the
    // fetch's (the copy step) and the candidate's (the discovery scan).
    let mut offenders = fetched.offenders;
    offenders.extend(selected.offenders.iter().cloned());
    offenders.sort();
    offenders.dedup();
    validate_inside_skill(&selected, &offenders)?;

    let dir = quarantine.path.join(&selected.rel_dir);
    let skill_md = fs::read_to_string(dir.join(&selected.skill_md_name))
        .map_err(|e| Refusal(format!("the selected SKILL.md could not be read: {e}")))?;
    // The installed name is the frontmatter name; the strict parse runs
    // with that name, so a name/directory mismatch is not an error here.
    let frontmatter_name = selected
        .frontmatter_name
        .clone()
        .unwrap_or_else(|| selected.rel_dir.clone());
    let (skill, diagnostics) = parse_skill(&frontmatter_name, &skill_md, Strictness::Install);
    let errors: Vec<String> = diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::diagnostic::Severity::Error)
        .map(|d| d.to_string())
        .collect();
    if !errors.is_empty() {
        return Err(Refusal(format!(
            "the skill is not valid at install strictness:\n{}",
            errors.join("\n")
        )));
    }
    let skill = skill.ok_or_else(|| Refusal("the skill was skipped: no skill text".into()))?;

    let installed_name = skill.name.clone();
    check_name_free(skills_dir, &installed_name, replaces)?;

    let files = list_files(&dir);
    let total_bytes = files.iter().map(|f| f.size).sum();
    let missing = skill.requirements.missing(&RealHost);
    let readiness = if missing.is_empty() {
        "Ready.".to_string()
    } else {
        format!(
            "needs: {}",
            missing
                .iter()
                .map(|m| m.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };

    Ok(Prepared {
        plan: Plan {
            name: installed_name,
            source_kind,
            source_spec,
            content_hash: content_hash(&dir),
            sha256,
            files: files.into_iter().map(|f| f.rel).collect(),
            total_bytes,
            ignored: skill.ignored.clone(),
            readiness,
            replaces,
        },
        quarantine,
        selected,
        kind: source.kind(),
        commit,
    })
}

/// Put a downloaded file where the discovery tree expects it: an archive
/// is extracted in place; a `SKILL.md` is copied into a fresh
/// subdirectory. Sets `*kind` to `"archive"` or `"url"`.
fn place_download(
    file: &source::DownloadFile,
    downloaded: &Path,
    quarantine: &Path,
    kind: &mut &'static str,
) -> Outcome<FetchOutcome> {
    match file {
        source::DownloadFile::Archive(archive_kind) => {
            *kind = "archive";
            extract_archive(downloaded, *archive_kind, quarantine, Caps::DEFAULT)
        }
        source::DownloadFile::SkillMd => {
            let used = fs::read_dir(quarantine).map(|d| d.count()).unwrap_or(0);
            let sub = quarantine.join(if used > 1 {
                format!("skill-{used}")
            } else {
                "skill".to_string()
            });
            fs::create_dir_all(&sub).map_err(|e| {
                Refusal(format!(
                    "the download's skill directory could not be created: {e}"
                ))
            })?;
            fs::copy(downloaded, sub.join("SKILL.md")).map_err(|e| {
                Refusal(format!("the downloaded SKILL.md could not be written: {e}"))
            })?;
            *kind = "url";
            Ok(FetchOutcome::default())
        }
    }
}

/// The sha256 of a file's bytes, lowercase hex.
fn file_sha256(path: &Path) -> Outcome<String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).map_err(|e| {
        Refusal(format!(
            "the archive {} could not be read: {e}",
            path.display()
        ))
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = io::Read::read(&mut file, &mut buf).map_err(|e| {
            Refusal(format!(
                "the archive {} could not be read: {e}",
                path.display()
            ))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Selection: with a name, the candidate matching it; with one candidate,
/// that one; with several and no name, a refusal listing them.
fn select_candidate(candidates: &[Candidate], requested: Option<&str>) -> Outcome<Candidate> {
    if candidates.is_empty() {
        return Err(Refusal(
            "no skill found in the source: no directory holds a SKILL.md".to_string(),
        ));
    }
    if let Some(name) = requested {
        return candidates
            .iter()
            .find(|c| c.dir_name == name || c.frontmatter_name.as_deref() == Some(name))
            .cloned()
            .ok_or_else(|| {
                Refusal(format!(
                    "no skill named {name:?} in the source. candidates: {}",
                    render_candidates(candidates)
                ))
            });
    }
    if candidates.len() == 1 {
        return Ok(candidates[0].clone());
    }
    Err(Refusal(format!(
        "the source holds {} skills and no --name was given; install none. candidates: {}",
        candidates.len(),
        render_candidates(candidates)
    )))
}

fn render_candidates(candidates: &[Candidate]) -> String {
    candidates
        .iter()
        .map(|c| {
            c.frontmatter_name
                .as_deref()
                .unwrap_or(&c.dir_name)
                .to_string()
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A recorded symlink, hard link or special file inside the selected
/// skill's directory refuses the install; one elsewhere does not.
/// `offenders` combines the fetch's and the discovery scan's lists, both
/// relative to the quarantine root. A root-level skill (the source *is*
/// the skill) has `rel_dir == ""`, so every offender is inside it.
fn validate_inside_skill(selected: &Candidate, offenders: &[String]) -> Outcome<()> {
    let prefix = format!("{}/", selected.rel_dir);
    let inside: Vec<&String> = offenders
        .iter()
        .filter(|rel| {
            if selected.rel_dir.is_empty() {
                // The selected directory is the quarantine root: any
                // offender anywhere in the fetched tree is inside it.
                true
            } else {
                rel.as_str() == selected.rel_dir || rel.starts_with(&prefix)
            }
        })
        .collect();
    if inside.is_empty() {
        return Ok(());
    }
    Err(Refusal(format!(
        "the skill directory holds a file that is not copied: {}",
        inside
            .iter()
            .map(|rel| rel.trim_start_matches(&prefix))
            .collect::<Vec<_>>()
            .join(", ")
    )))
}

/// The name must not already be present in `skills/` or in the lock.
/// When `replaces` (an update), an existing entry and directory are the
/// thing being replaced and pass; the update's commit re-checks both
/// inside the lock.
fn check_name_free(skills_dir: &Path, name: &str, replaces: bool) -> Outcome<()> {
    if skills_dir.join(name).symlink_metadata().is_ok() && !replaces {
        return Err(Refusal(format!(
            "a skill directory named {name:?} already exists in {}",
            skills_dir.display()
        )));
    }
    let (lock, _) = crate::skills::lock::read_lock(skills_dir);
    if lock.skills.contains_key(name) && !replaces {
        return Err(Refusal(format!(
            "the lock already records a skill named {name:?}; update it with `daemoneye skill update {name}`, or remove it first"
        )));
    }
    Ok(())
}

/// One file of the selected directory, with its `/`-joined relative path.
#[derive(Debug, Clone)]
pub struct PlanFile {
    pub rel: String,
    pub size: u64,
}

/// Every file under `dir`, as sorted `/`-joined relative paths with sizes.
/// Symlinks are recorded as entries without a size (they are never
/// followed); they were refused earlier when inside the skill.
fn list_files(dir: &Path) -> Vec<PlanFile> {
    let mut out = Vec::new();
    collect(dir, dir, &mut out);
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<PlanFile>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let rel = match path.strip_prefix(root) {
            Ok(rel) => rel.to_string_lossy().into_owned(),
            Err(_) => continue,
        };
        let file_type = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if file_type.is_dir() {
            collect(root, &path, out);
        } else {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(PlanFile { rel, size });
        }
    }
}

/// Commit a prepared install: rename the selected directory into
/// `skills/<name>` and write the lock entry inside one `lock_update`. The
/// `Prepared` is consumed; the quarantine goes with it. A lock write that
/// fails after *this* install's rename moves the directory back out of
/// `skills/`, so a skill is never installed without its lock entry. A
/// refusal from the in-lock re-check happens before the rename, so
/// `skills/` is untouched — the rollback must not touch another install's
/// directory that the re-check found there.
pub fn commit_install(prepared: Prepared, skills_dir: &Path) -> Outcome<()> {
    let commit = prepared.commit.clone();
    let source_kind = prepared.kind;
    let sha256 = prepared.plan.sha256.clone();
    let name = prepared.plan.name.clone();
    let spec = prepared.plan.source_spec.clone();
    let from = prepared.quarantine.path.join(&prepared.selected.rel_dir);
    let to = skills_dir.join(&name);
    let quarantine_path = prepared.quarantine.path.clone();

    let created = !skills_dir.symlink_metadata().is_ok();
    fs::create_dir_all(skills_dir).map_err(|e| {
        Refusal(format!(
            "{} could not be created: {e}",
            skills_dir.display()
        ))
    })?;
    if created {
        set_mode_0700(skills_dir);
    }
    check_name_free(skills_dir, &name, false)?;

    // The rename happens inside the lock closure, after the name is
    // re-checked there; the closure returns an error to roll it back.
    // `renamed` is set only after this install's own rename lands, so a
    // later failure rolls back only what this install put in `skills/`.
    let from_for_closure = from.clone();
    let to_for_closure = to.clone();
    let name_for_closure = name.clone();
    let renamed = std::sync::atomic::AtomicBool::new(false);
    let result = lock_update(skills_dir, |file: &mut LockFile| -> Result<(), LockError> {
        if file.skills.contains_key(&name_for_closure) {
            return Err(LockError(format!(
                "the lock already records a skill named {name_for_closure:?}"
            )));
        }
        if to_for_closure.symlink_metadata().is_ok() {
            return Err(LockError(format!(
                "a skill directory named {name_for_closure:?} already exists"
            )));
        }
        std::fs::rename(&from_for_closure, &to_for_closure)
            .map_err(|e| LockError(format!("the install rename failed: {e}")))?;
        renamed.store(true, std::sync::atomic::Ordering::SeqCst);
        let content_hash = content_hash(&to_for_closure);
        let entry = LockEntry {
            source: Some(LockSource {
                kind: source_kind,
                spec,
            }),
            commit: commit.clone(),
            sha256: sha256.clone(),
            content_hash,
            installed_at: now_rfc3339(),
            origin: Origin::Installed,
            audit_warnings: Vec::new(),
        };
        file.skills.insert(name_for_closure.clone(), entry);
        Ok(())
    });

    match result {
        Ok(((), _diagnostics)) => {
            drop(prepared);
            Ok(())
        }
        Err(e) => {
            // Roll back only when this install's rename landed; a refusal
            // from the re-check fired before it, and `skills/<name>` is
            // then either absent or another install's directory.
            if renamed.load(std::sync::atomic::Ordering::SeqCst) && to.symlink_metadata().is_ok() {
                let rollback = quarantine_path.join(format!("rollback-{}", name));
                let _ = std::fs::rename(&to, &rollback);
            }
            drop(prepared);
            Err(Refusal(format!("the install was not committed: {e}")))
        }
    }
}

/// Now, RFC 3339 UTC.
pub(crate) fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Remove an installed skill: inside one `lock_update`, rename
/// `skills/<name>` into a fresh quarantine subdirectory, drop the lock
/// entry, then delete the moved directory. A lock entry whose directory is
/// missing is removed with a note; a name with neither is an error.
pub fn remove(skills_dir: &Path, quarantine_root: &Path, name: &str) -> Result<String, Refusal> {
    check_remove_name(name)?;
    let dir = skills_dir.join(name);
    let (lock, _) = crate::skills::lock::read_lock(skills_dir);
    let tracked = lock.skills.contains_key(name);
    let present = dir.symlink_metadata().is_ok();
    if !tracked && !present {
        return Err(Refusal(format!(
            "no skill named {name:?}: no directory in {} and no lock entry",
            skills_dir.display()
        )));
    }

    let quarantine = QuarantineDir::take(quarantine_root).map_err(|e| {
        Refusal(format!(
            "the quarantine could not be created under {}: {e}",
            quarantine_root.display()
        ))
    })?;
    let note = if present {
        let moved = quarantine.path.join(name);
        let result = lock_update(skills_dir, |file: &mut LockFile| -> Result<(), LockError> {
            std::fs::rename(&dir, &moved)
                .map_err(|e| LockError(format!("the remove rename failed: {e}")))?;
            file.skills.remove(name);
            Ok(())
        });
        match result {
            Ok(((), _)) => None,
            Err(e) => {
                if moved.symlink_metadata().is_ok() {
                    let _ = std::fs::rename(&moved, &dir);
                }
                drop(quarantine);
                return Err(Refusal(format!("the skill was not removed: {e}")));
            }
        }
    } else {
        let result = lock_update(skills_dir, |file: &mut LockFile| -> Result<(), LockError> {
            file.skills.remove(name);
            Ok(())
        });
        match result {
            Ok(((), _)) => Some(format!(
                "note: the lock entry for {name:?} was removed but its directory was already gone"
            )),
            Err(e) => {
                drop(quarantine);
                return Err(Refusal(format!("the skill was not removed: {e}")));
            }
        }
    };
    drop(quarantine);
    match note {
        Some(n) => Ok(n),
        None => Ok(String::new()),
    }
}

/// The remove name must be a single path component: no `..`, no `/`, and
/// no dot-names.
fn check_remove_name(name: &str) -> Outcome<()> {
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

/// Diagnostics helper used by tests and callers that want the raw scan.
pub fn scan_lock(skills_dir: &Path) -> (LockFile, Vec<Diagnostic>) {
    crate::skills::lock::read_lock(skills_dir)
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
