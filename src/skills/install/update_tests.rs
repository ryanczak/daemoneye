//! Tests for `skill update`'s pipeline: the refusals with no fetch, the
//! re-fetch from the lock's source, the up-to-date short circuit, the
//! commit's two renames and its rollback. Every test builds its fixture
//! repos and directories in temp trees it holds to the end.

use std::fs;
use std::path::{Path, PathBuf};

use super::super::Refusal;
use super::{UpdateOutcome, commit_update, prepare_update_with_transport, render_update_plan};
use crate::skills::lock::{
    LockEntry, LockFile, LockSource, LockSourceKind, Origin, lock_update, read_lock,
};
use crate::skills::store::content_hash;

/// A temp tree, removed when dropped (even after a panic).
struct Tree(PathBuf, #[allow(dead_code)] tempfile::TempDir);

impl Tree {
    fn new(tag: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(&format!("de_update_test_{tag}_"))
            .tempdir()
            .expect("temp dir");
        Tree(dir.path().to_path_buf(), dir)
    }

    fn git(&self, dir: &Path, args: &[&str]) {
        crate::skills::install::git::git_for_tests(dir, args);
    }

    /// A fixture git repo at `<tree>/<name>` with one commit holding
    /// `skills/probe/SKILL.md` whose body is `body`.
    fn repo(&self, name: &str, body: &str) -> PathBuf {
        let repo = self.0.join(name);
        let skills = repo.join("skills").join("probe");
        fs::create_dir_all(&skills).expect("skill dir");
        fs::write(
            skills.join("SKILL.md"),
            format!("---\nname: probe\ndescription: A git test skill.\n---\n{body}\n"),
        )
        .expect("SKILL.md");
        self.git(&repo, &["init", "-q", "-b", "main"]);
        self.git(&repo, &["add", "-A"]);
        self.git(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-m",
                "one",
            ],
        );
        repo
    }

    fn head(&self, repo: &Path) -> String {
        let out = crate::skills::install::git::git_for_tests(repo, &["rev-parse", "HEAD"]);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Commit `body` as the new content of the fixture's SKILL.md.
    fn commit_change(&self, repo: &Path, body: &str) -> String {
        fs::write(
            repo.join("skills").join("probe").join("SKILL.md"),
            format!("---\nname: probe\ndescription: A git test skill.\n---\n{body}\n"),
        )
        .expect("SKILL.md");
        self.git(repo, &["add", "-A"]);
        self.git(
            repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-m",
                "two",
            ],
        );
        self.head(repo)
    }
}

/// The skills dir and the quarantine root, inside a held temp tree.
struct Roots {
    skills: PathBuf,
    quarantine: PathBuf,
}

fn roots(tree: &Tree) -> Roots {
    let skills = tree.0.join("skills");
    let quarantine = tree.0.join("var").join("skills-quarantine");
    fs::create_dir_all(&skills).expect("skills");
    fs::create_dir_all(&quarantine).expect("quarantine");
    Roots { skills, quarantine }
}

fn write_skill(root: &Path, name: &str, body: &str) {
    let dir = root.join(name);
    fs::create_dir_all(&dir).expect("skill dir");
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: A git test skill.\n---\n{body}\n"),
    )
    .expect("SKILL.md");
}

/// A lock entry for `name` with a git source at `spec`, hash `hash`.
fn git_entry(spec: &str, hash: &str, commit: &str) -> LockEntry {
    LockEntry {
        source: Some(LockSource {
            kind: LockSourceKind::Git,
            spec: spec.to_string(),
        }),
        commit: Some(commit.to_string()),
        sha256: None,
        content_hash: hash.to_string(),
        installed_at: "2026-12-08T00:00:00Z".to_string(),
        origin: Origin::Installed,
        audit_warnings: Vec::new(),
    }
}

fn seed_entry(skills: &Path, name: &str, entry: LockEntry) {
    let (_, _) = lock_update(skills, |file: &mut LockFile| {
        file.skills.insert(name.to_string(), entry);
        Ok::<(), crate::skills::LockError>(())
    })
    .expect("seed lock");
}

/// The test options: the only file-allowing transport and the only
/// loopback-allowing URL policy, and both live under `#[cfg(test)]`.
fn test_options() -> crate::skills::install::SourceOptions {
    crate::skills::install::SourceOptions::test()
}

/// Prepare an update that must succeed; panic with the refusal otherwise.
fn update_ok(roots: &Roots, name: &str, new_ref: Option<&str>, force: bool) -> UpdateOutcome {
    match prepare_update_with_transport(
        name,
        new_ref,
        force,
        &roots.skills,
        &roots.quarantine,
        &test_options(),
    ) {
        Ok(outcome) => outcome,
        Err(r) => panic!("update should succeed, refused: {r:?}"),
    }
}

fn update_refused(roots: &Roots, name: &str, new_ref: Option<&str>, force: bool) -> String {
    match prepare_update_with_transport(
        name,
        new_ref,
        force,
        &roots.skills,
        &roots.quarantine,
        &test_options(),
    ) {
        Ok(_) => panic!("update should have been refused"),
        Err(Refusal(m)) => m,
    }
}

/// The quarantine root must be empty: nothing left behind.
fn quarantine_empty(roots: &Roots) -> bool {
    fs::read_dir(&roots.quarantine).expect("quarantine").count() == 0
}

// refusals ------------------------------------------------------------------

#[test]
fn update_refuses_an_untracked_or_authored_skill() {
    let tree = Tree::new("untracked");
    let roots = roots(&tree);

    // No lock entry at all.
    write_skill(&roots.skills, "loose", "body");
    let message = update_refused(&roots, "loose", None, false);
    assert!(
        message.contains("installed from a source"),
        "the refusal names the ask: {message}"
    );

    // A lock entry with no source.
    seed_entry(
        &roots.skills,
        "nosource",
        LockEntry {
            source: None,
            commit: None,
            sha256: None,
            content_hash: "sha256:x".to_string(),
            installed_at: "2026-12-08T00:00:00Z".to_string(),
            origin: Origin::Installed,
            audit_warnings: Vec::new(),
        },
    );
    write_skill(&roots.skills, "nosource", "body");
    let message = update_refused(&roots, "nosource", None, false);
    assert!(
        message.contains("no recorded source"),
        "the refusal names the missing source: {message}"
    );

    // An authored skill.
    seed_entry(
        &roots.skills,
        "authored",
        LockEntry {
            source: Some(LockSource {
                kind: LockSourceKind::Local,
                spec: "/tmp/x".to_string(),
            }),
            commit: None,
            sha256: None,
            content_hash: "sha256:x".to_string(),
            installed_at: "2026-12-08T00:00:00Z".to_string(),
            origin: Origin::Authored,
            audit_warnings: Vec::new(),
        },
    );
    write_skill(&roots.skills, "authored", "body");
    let message = update_refused(&roots, "authored", None, false);
    assert!(
        message.contains("authored"),
        "the refusal names the origin: {message}"
    );
    assert!(quarantine_empty(&roots), "no fetch ran");
}

#[test]
fn update_refuses_a_missing_directory() {
    let tree = Tree::new("missing");
    let roots = roots(&tree);
    seed_entry(
        &roots.skills,
        "gone",
        git_entry("owner/repo", "sha256:x", &"a".repeat(40)),
    );
    let message = update_refused(&roots, "gone", None, false);
    assert!(
        message.contains("missing"),
        "the refusal names the missing directory: {message}"
    );
    assert!(quarantine_empty(&roots), "no fetch ran");
}

#[test]
fn update_refuses_a_modified_skill_without_force() {
    let tree = Tree::new("modified");
    let repo = tree.repo("repo", "one");
    let roots = roots(&tree);
    write_skill(&roots.skills, "probe", "one");
    let hash = content_hash(&roots.skills.join("probe"));
    seed_entry(
        &roots.skills,
        "probe",
        git_entry(&repo.to_string_lossy(), &hash, &tree.head(&repo)),
    );

    // Local modification: the hash no longer matches the lock.
    fs::write(roots.skills.join("probe").join("SKILL.md"), "changed\n").expect("edit");
    let message = update_refused(&roots, "probe", None, false);
    assert!(
        message.contains("--force"),
        "the refusal names --force: {message}"
    );
    assert!(
        quarantine_empty(&roots),
        "no fetch ran for a modified skill"
    );

    // With --force it prepares.
    match update_ok(&roots, "probe", None, true) {
        UpdateOutcome::Prepared(_) => {}
        UpdateOutcome::UpToDate(u) => panic!("expected a plan, got up to date: {u:?}"),
    }
}

#[test]
fn update_refuses_a_renamed_skill() {
    let tree = Tree::new("renamed");
    let repo = tree.repo("repo", "one");
    let roots = roots(&tree);
    write_skill(&roots.skills, "probe", "one");
    let hash = content_hash(&roots.skills.join("probe"));
    seed_entry(
        &roots.skills,
        "probe",
        git_entry(&repo.to_string_lossy(), &hash, &tree.head(&repo)),
    );

    // The repo's skill is renamed upstream; the fetched frontmatter name
    // no longer matches the installed name.
    let skill = repo.join("skills").join("probe");
    let renamed = repo.join("skills").join("renamed-probe");
    fs::rename(&skill, &renamed).expect("rename");
    fs::write(
        renamed.join("SKILL.md"),
        "---\nname: renamed-probe\ndescription: A git test skill.\n---\ntwo\n",
    )
    .expect("SKILL.md");
    tree.git(&repo, &["add", "-A"]);
    tree.git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "rename",
        ],
    );

    let message = update_refused(&roots, "probe", None, false);
    assert!(
        message.contains("renamed-probe") && message.contains("probe"),
        "the refusal names both names: {message}"
    );
    assert!(quarantine_empty(&roots), "the quarantine is swept");
}

// the update flow -----------------------------------------------------------

#[test]
fn update_brings_a_git_skill_to_the_new_commit() {
    let tree = Tree::new("bring");
    let repo = tree.repo("repo", "one");
    let old_head = tree.head(&repo);
    let roots = roots(&tree);

    // Install from the git source, through the same pipeline the update
    // re-runs: copy the fetched tree into skills/probe and lock it.
    let prepared = super::super::prepare_source(
        &crate::skills::install::Source::Git {
            spec: repo.to_string_lossy().into_owned(),
            url: repo.to_string_lossy().into_owned(),
            subpath: Some("skills/probe".to_string()),
            r#ref: None,
        },
        None,
        false,
        &roots.skills,
        &roots.quarantine,
        &test_options(),
    )
    .expect("prepare");
    assert_eq!(prepared.plan.name, "probe");
    assert_eq!(prepared.commit.as_deref(), Some(old_head.as_str()));
    super::super::commit_install(prepared, &roots.skills).expect("commit");
    assert!(roots.skills.join("probe").join("SKILL.md").is_file());
    assert!(
        fs::read_to_string(roots.skills.join("probe").join("SKILL.md"))
            .expect("SKILL.md")
            .contains("one")
    );

    // Upstream moves.
    let new_head = tree.commit_change(&repo, "two");
    assert_ne!(old_head, new_head);

    // Update: prepare, then commit through the update's two renames.
    let outcome = update_ok(&roots, "probe", None, false);
    let prepared_update = match outcome {
        UpdateOutcome::Prepared(p) => p,
        UpdateOutcome::UpToDate(u) => panic!("expected a plan, got up to date: {u:?}"),
    };
    assert_eq!(
        prepared_update.update.new_commit.as_deref(),
        Some(new_head.as_str())
    );
    assert_eq!(
        prepared_update.update.old_commit.as_deref(),
        Some(old_head.as_str())
    );
    commit_update(*prepared_update, &roots.skills).expect("commit update");

    // The lock holds the new commit and the file holds the new text.
    let (lock, diagnostics) = read_lock(&roots.skills);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let entry = lock.skills.get("probe").expect("entry");
    assert_eq!(entry.commit.as_deref(), Some(new_head.as_str()));
    let body = fs::read_to_string(roots.skills.join("probe").join("SKILL.md")).expect("SKILL.md");
    assert!(body.contains("two") && !body.contains("\none\n"), "{body}");
    assert!(quarantine_empty(&roots), "the quarantine is swept");
}

#[test]
fn update_reports_up_to_date() {
    let tree = Tree::new("uptodate");
    let repo = tree.repo("repo", "one");
    let head = tree.head(&repo);
    let roots = roots(&tree);
    write_skill(&roots.skills, "probe", "one");
    let hash = content_hash(&roots.skills.join("probe"));
    seed_entry(
        &roots.skills,
        "probe",
        git_entry(&repo.to_string_lossy(), &hash, &head),
    );

    match update_ok(&roots, "probe", None, false) {
        UpdateOutcome::UpToDate(u) => {
            assert_eq!(u.name, "probe");
            assert_eq!(u.current, head);
        }
        UpdateOutcome::Prepared(_) => panic!("expected up to date"),
    }
    // Nothing changed.
    assert_eq!(
        content_hash(&roots.skills.join("probe")),
        hash,
        "the skill is untouched"
    );
    assert!(quarantine_empty(&roots));
}

#[test]
fn update_with_force_replaces_a_modified_skill() {
    let tree = Tree::new("force");
    let repo = tree.repo("repo", "one");
    let head = tree.head(&repo);
    let roots = roots(&tree);
    write_skill(&roots.skills, "probe", "one");
    let hash = content_hash(&roots.skills.join("probe"));
    seed_entry(
        &roots.skills,
        "probe",
        git_entry(&repo.to_string_lossy(), &hash, &head),
    );

    fs::write(roots.skills.join("probe").join("SKILL.md"), "local edit\n").expect("edit");
    let outcome = update_ok(&roots, "probe", None, true);
    let prepared_update = match outcome {
        UpdateOutcome::Prepared(p) => p,
        UpdateOutcome::UpToDate(u) => panic!("expected a plan, got up to date: {u:?}"),
    };
    commit_update(*prepared_update, &roots.skills).expect("commit update");
    let body = fs::read_to_string(roots.skills.join("probe").join("SKILL.md")).expect("SKILL.md");
    assert!(
        !body.contains("local edit"),
        "the local change is replaced: {body}"
    );
    let (lock, _) = read_lock(&roots.skills);
    let entry = lock.skills.get("probe").expect("entry");
    assert_eq!(
        entry.content_hash,
        content_hash(&roots.skills.join("probe")),
        "the lock matches the replaced skill"
    );
    assert!(quarantine_empty(&roots));
}

#[test]
fn a_failed_update_lock_write_restores_the_old_skill() {
    let tree = Tree::new("rollback");
    let repo = tree.repo("repo", "upstream-text");
    let head = tree.head(&repo);
    let roots = roots(&tree);
    // The installed skill differs from what the fetch brings, so the
    // restored directory is told apart from the new tree.
    write_skill(&roots.skills, "probe", "installed-text");
    let hash = content_hash(&roots.skills.join("probe"));
    seed_entry(
        &roots.skills,
        "probe",
        git_entry(&repo.to_string_lossy(), &hash, &head),
    );

    // Pre-create `.lock.json.tmp` as a non-empty directory: the lock read
    // succeeds and the change runs, but the final rename fails — after
    // both of the update's renames have already landed.
    fs::create_dir_all(roots.skills.join(".lock.json.tmp")).expect("tmp as dir");
    fs::write(roots.skills.join(".lock.json.tmp").join("blocker"), "x").expect("non-empty");

    let outcome = update_ok(&roots, "probe", None, false);
    let prepared_update = match outcome {
        UpdateOutcome::Prepared(p) => p,
        UpdateOutcome::UpToDate(u) => panic!("expected a plan, got up to date: {u:?}"),
    };
    let result = commit_update(*prepared_update, &roots.skills);
    let message = result.expect_err("the commit fails on the lock write").0;
    assert!(
        message.contains("not committed"),
        "the refusal names the failed commit: {message}"
    );

    // skills/probe holds the OLD content, its hash matches the unchanged
    // lock entry, and the quarantine root is empty.
    let body = fs::read_to_string(roots.skills.join("probe").join("SKILL.md")).expect("SKILL.md");
    assert!(
        body.contains("installed-text") && !body.contains("upstream-text"),
        "the old skill was restored: {body}"
    );
    let (lock, _) = read_lock(&roots.skills);
    let entry = lock.skills.get("probe").expect("entry");
    assert_eq!(entry.content_hash, hash, "the lock entry is unchanged");
    assert_eq!(entry.commit.as_deref(), Some(head.as_str()));
    assert_eq!(
        content_hash(&roots.skills.join("probe")),
        hash,
        "the restored directory matches the lock"
    );
    assert!(quarantine_empty(&roots), "the quarantine was swept");
    let _ = fs::remove_dir_all(roots.skills.join(".lock.json.tmp"));
}

#[test]
fn update_with_a_new_ref_rewrites_the_spec() {
    let tree = Tree::new("newref");
    let repo = tree.repo("repo", "one");
    tree.git(&repo, &["branch", "v2"]);
    let head = tree.head(&repo);
    let roots = roots(&tree);
    write_skill(&roots.skills, "probe", "one");
    let hash = content_hash(&roots.skills.join("probe"));
    seed_entry(
        &roots.skills,
        "probe",
        git_entry(&repo.to_string_lossy(), &hash, &head),
    );

    let outcome = update_ok(&roots, "probe", Some("v2"), false);
    match outcome {
        UpdateOutcome::Prepared(p) => {
            assert!(
                p.update.plan.source_spec.ends_with("@v2"),
                "the spec carries the new ref: {}",
                p.update.plan.source_spec
            );
        }
        UpdateOutcome::UpToDate(u) => panic!("expected a plan, got up to date: {u:?}"),
    }

    // A --ref on a non-git source is refused.
    let tree2 = Tree::new("newref-local");
    let roots2 = crate::skills::install::update::tests::roots(&tree2);
    write_skill(&roots2.skills, "probe", "one");
    let hash2 = content_hash(&roots2.skills.join("probe"));
    seed_entry(
        &roots2.skills,
        "probe",
        LockEntry {
            source: Some(LockSource {
                kind: LockSourceKind::Local,
                spec: "/tmp/somewhere".to_string(),
            }),
            commit: None,
            sha256: None,
            content_hash: hash2,
            installed_at: "2026-12-08T00:00:00Z".to_string(),
            origin: Origin::Installed,
            audit_warnings: Vec::new(),
        },
    );
    let message = update_refused(&roots2, "probe", Some("v2"), false);
    assert!(
        message.contains("--ref"),
        "the refusal names --ref's scope: {message}"
    );
}

// rendering -----------------------------------------------------------------

#[test]
fn render_update_plan_shows_old_and_new() {
    let update = super::UpdatePlan {
        plan: super::super::Plan {
            name: "probe".to_string(),
            source_kind: "git",
            source_spec: "owner/repo".to_string(),
            content_hash: "sha256:new".to_string(),
            sha256: None,
            files: vec!["SKILL.md".to_string()],
            total_bytes: 12,
            ignored: vec![],
            audit: Vec::new(),
            readiness: "Ready.".to_string(),
            replaces: true,
        },
        old_hash: "sha256:old".to_string(),
        old_commit: Some("a".repeat(40)),
        new_commit: Some("b".repeat(40)),
    };
    let text = render_update_plan(&update);
    for needle in [
        "update probe",
        "source: git owner/repo",
        &format!("old: {}", "a".repeat(40)),
        &format!("new: {}", "b".repeat(40)),
        "SKILL.md",
        "readiness: Ready.",
        "replaces: yes",
    ] {
        assert!(text.contains(needle), "the plan shows {needle}:\n{text}");
    }
    // A local update shows hashes in place of commits.
    let local = super::UpdatePlan {
        old_commit: None,
        new_commit: None,
        ..update
    };
    let text = render_update_plan(&local);
    assert!(text.contains("old: sha256:old"), "{text}");
    assert!(text.contains("new: sha256:new"), "{text}");
}

// ── Phase 11 (M47): the update re-indexes ─────────────────────────────────

#[test]
fn update_commit_reindexes_the_skill() {
    let (_guard, _home) = crate::test_home();
    let tree = Tree::new("reindex");
    let repo = tree.repo("repo", "one");
    // The index mirrors the configured skills directory only.
    let roots = Roots {
        skills: crate::config::skills_dir(),
        quarantine: crate::config::skills_quarantine_dir(),
    };
    fs::create_dir_all(&roots.skills).expect("skills");
    fs::create_dir_all(&roots.quarantine).expect("quarantine");

    let prepared = super::super::prepare_source(
        &crate::skills::install::Source::Git {
            spec: repo.to_string_lossy().into_owned(),
            url: repo.to_string_lossy().into_owned(),
            subpath: Some("skills/probe".to_string()),
            r#ref: None,
        },
        None,
        false,
        &roots.skills,
        &roots.quarantine,
        &test_options(),
    )
    .expect("prepare");
    super::super::commit_install(prepared, &roots.skills).expect("commit");

    tree.commit_change(&repo, "two");
    let outcome = update_ok(&roots, "probe", None, false);
    let prepared_update = match outcome {
        UpdateOutcome::Prepared(p) => p,
        UpdateOutcome::UpToDate(u) => panic!("expected a plan, got up to date: {u:?}"),
    };
    commit_update(*prepared_update, &roots.skills).expect("commit update");

    let conn = crate::memory::index::open_index().expect("index");
    let body: String = conn
        .query_row(
            "SELECT body FROM artifacts WHERE kind = 'skill' AND name = 'probe'",
            [],
            |r| r.get(0),
        )
        .expect("skill row");
    assert!(
        body.contains("two"),
        "the row must carry the updated SKILL.md: {body}"
    );
}
