//! Tests for the git fetch and the `Source::Git` parse rules. Every test
//! clones a fixture repository built in a temp dir through the test-only
//! file transport; no test touches the network or the real `~/.daemoneye`.

use std::fs;
use std::path::{Path, PathBuf};

use super::super::Refusal;
use super::super::source::Source;
use super::FileTransport;
use crate::skills::install::Prepared;
use crate::skills::lock::LockSourceKind;

/// A temp tree, removed when dropped (even after a panic).
struct Tree(PathBuf, #[allow(dead_code)] tempfile::TempDir);

impl Tree {
    fn new(tag: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(&format!("de_git_test_{tag}_"))
            .tempdir()
            .expect("temp dir");
        Tree(dir.path().to_path_buf(), dir)
    }

    /// A fixture git repo at `<tree>/<name>` with one commit holding
    /// `skills/<skill_name>/SKILL.md` (and, when given, a second file).
    /// Identity comes from `-c`, never the user's git config.
    fn repo(&self, name: &str, skill_name: &str, body: &str) -> PathBuf {
        let repo = self.0.join(name);
        let skills = repo.join("skills").join(skill_name);
        fs::create_dir_all(&skills).expect("skill dir");
        fs::write(
            skills.join("SKILL.md"),
            format!("---\nname: {skill_name}\ndescription: A git test skill.\n---\n{body}\n"),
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

    /// Commit a second change to the fixture repo: `body` replaces the
    /// skill's body text. Returns the new HEAD.
    fn commit_change(&self, repo: &Path, skill_name: &str, body: &str) -> String {
        let skill = repo.join("skills").join(skill_name).join("SKILL.md");
        fs::write(
            &skill,
            format!("---\nname: {skill_name}\ndescription: A git test skill.\n---\n{body}\n"),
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

    fn head(&self, repo: &Path) -> String {
        let out = super::git_for_tests(repo, &["rev-parse", "HEAD"]);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn git(&self, dir: &Path, args: &[&str]) {
        super::git_for_tests(dir, args);
    }

    /// A second ref (branch or tag) at the current HEAD.
    fn make_ref(&self, repo: &Path, name: &str) {
        self.git(repo, &["branch", name]);
    }
}

const TEST_TRANSPORT: FileTransport = FileTransport::Allow;

// parse ---------------------------------------------------------------------

#[test]
fn git_shorthand_parses_owner_repo_path_and_ref() {
    let src = Source::parse("owner/repo").expect("plain shorthand");
    match &src {
        Source::Git {
            spec,
            url,
            subpath,
            r#ref,
        } => {
            assert_eq!(spec, "owner/repo");
            assert_eq!(url, "https://github.com/owner/repo.git");
            assert_eq!(subpath.as_deref(), None);
            assert_eq!(r#ref.as_deref(), None);
        }
        other => panic!("a git source: {other:?}"),
    }
    assert_eq!(src.kind(), LockSourceKind::Git);

    let src = Source::parse("owner/repo/skills/pdf@v1.2").expect("path and ref");
    match &src {
        Source::Git {
            spec,
            url,
            subpath,
            r#ref,
        } => {
            assert_eq!(spec, "owner/repo/skills/pdf@v1.2");
            assert_eq!(url, "https://github.com/owner/repo.git");
            assert_eq!(subpath.as_deref(), Some("skills/pdf"));
            assert_eq!(r#ref.as_deref(), Some("v1.2"));
        }
        other => panic!("a git source: {other:?}"),
    }

    let src = Source::parse("o._-w/r-1.x").expect("charset");
    match &src {
        Source::Git { url, .. } => assert_eq!(url, "https://github.com/o._-w/r-1.x.git"),
        other => panic!("a git source: {other:?}"),
    }
}

#[test]
fn git_urls_parse_with_an_optional_ref() {
    for url in [
        "https://example.com/o/r.git",
        "http://example.com/o/r.git",
        "ssh://git@example.com/o/r.git",
        "git://example.com/o/r.git",
        "git@github.com:o/r.git",
    ] {
        let src = Source::parse(url).expect(url);
        match &src {
            Source::Git { spec, r#ref, .. } => {
                assert_eq!(spec, url);
                assert_eq!(r#ref.as_deref(), None, "{url}: the scp user is not a ref");
            }
            other => panic!("a git source: {other:?}"),
        }
    }

    let src = Source::parse("https://example.com/o/r.git@v1").expect("url with ref");
    match &src {
        Source::Git { url, r#ref, .. } => {
            assert_eq!(url, "https://example.com/o/r.git");
            assert_eq!(r#ref.as_deref(), Some("v1"));
        }
        other => panic!("a git source: {other:?}"),
    }

    // A URL takes no subpath; --name selects instead.
    let src = Source::parse("https://example.com/o/r/skills/pdf").expect("url with path");
    match &src {
        Source::Git { subpath, .. } => assert_eq!(subpath.as_deref(), None),
        other => panic!("a git source: {other:?}"),
    }
}

#[test]
fn git_parse_must_not_cases() {
    let cases: &[(&str, &str)] = &[
        ("owner", "does not name a source"),
        ("owner/repo/../x", "does not name a source"),
        ("owner//repo", "does not name a source"),
        ("owner/repo/", "does not name a source"),
        ("owner/repo@-x", "starts with '-'"),
        ("owner/repo@a b", "git ref"),
        ("owner/repo@a..b", "git ref"),
        ("owner/repo@a~b", "git ref"),
        ("owner/repo@a^b", "git ref"),
        ("owner/repo@a:b", "git ref"),
        ("owner/repo@a?b", "git ref"),
        ("owner/repo@a*b", "git ref"),
        ("owner/repo@a[b", "git ref"),
        ("owner/repo@a\\b", "git ref"),
        ("-owner/repo", "starts with '-'"),
        ("file:///tmp/x", "use the local path"),
        ("ext::sh -c echo", "remote-helper"),
        ("foo::https://x", "remote-helper"),
        ("https://example.com/s.zip", "archive"),
        ("https://example.com/s.tar.gz", "archive"),
        ("https://example.com/s.tgz", "archive"),
        ("https://example.com/s.skill", "archive"),
        ("https://example.com/SKILL.md", "archive"),
        ("https://-x/y", "names a URL starting '-'"),
        ("ftp://example.com/o/r", "does not name a source"),
    ];
    for (spec, needle) in cases {
        let Refusal(message) = Source::parse(spec).expect_err(spec);
        assert!(
            message.contains(needle),
            "{spec:?} is refused with {needle:?}: {message}"
        );
    }
}

#[test]
fn local_specs_stay_local() {
    // `./owner/repo` is local, never git — even though it matches the
    // shorthand shape.
    let Refusal(message) = Source::parse("./owner/repo").expect_err("./owner/repo");
    assert!(
        message.contains("not an existing directory"),
        "a ./ spec is parsed local, not git: {message}"
    );

    // An existing directory `owner/repo` under the cwd is local. Built
    // under the cwd's `target/` with tempfile; no `set_current_dir`.
    let cwd = std::env::current_dir().expect("cwd");
    let base = tempfile::Builder::new()
        .prefix("de_local_dir_test_")
        .tempdir_in(cwd.join("target"))
        .expect("temp dir under the cwd");
    let dir = base.path().join("owner").join("repo");
    fs::create_dir_all(&dir).expect("dir");
    let rel = dir.strip_prefix(&cwd).expect("under the cwd");
    let src = Source::parse(&rel.to_string_lossy()).expect("existing dir wins");
    assert!(
        matches!(src, Source::Local { .. }),
        "an existing directory parses local, not git: {src:?}"
    );

    // An absolute path stays local.
    let src = Source::parse(&dir.to_string_lossy()).expect("absolute");
    assert!(matches!(src, Source::Local { .. }));
}

#[test]
fn a_lock_source_reparses_by_its_kind() {
    // A git lock entry reparses by the git rules — even when a directory
    // now exists at the spec's relative path.
    let cwd = std::env::current_dir().expect("cwd");
    let base = tempfile::Builder::new()
        .prefix("de_reparse_test_")
        .tempdir_in(cwd.join("target"))
        .expect("temp dir under the cwd");
    let dir = base.path().join("owner").join("repo");
    fs::create_dir_all(&dir).expect("a directory now sits at owner/repo");
    let rel = dir
        .strip_prefix(&cwd)
        .expect("under the cwd")
        .to_string_lossy()
        .into_owned();

    let src = Source::from_lock(LockSourceKind::Git, &rel).expect("git re-parse");
    assert!(
        matches!(src, Source::Git { .. }),
        "the recorded kind wins over the directory: {src:?}"
    );

    // A local lock entry reparses local with the spec as its path.
    let src = Source::from_lock(LockSourceKind::Local, "/tmp/some-skill").expect("local");
    match &src {
        Source::Local { spec, path } => {
            assert_eq!(spec, "/tmp/some-skill");
            assert_eq!(path, Path::new("/tmp/some-skill"));
        }
        other => panic!("a local source: {other:?}"),
    }

    // URLs arrive later, an archive spec must still name an archive file,
    // and authored has no source.
    for (kind, needle) in [
        (LockSourceKind::Archive, "suffix"),
        (LockSourceKind::Url, "not supported"),
        (LockSourceKind::Authored, "authored"),
    ] {
        let Refusal(message) = Source::from_lock(kind, "x").expect_err("unsupported");
        assert!(message.contains(needle), "{kind:?}: {message}");
    }
}

#[test]
fn rewriting_a_spec_replaces_or_appends_the_ref() {
    assert_eq!(
        super::super::source::rewrite_spec_ref("owner/repo", "v2"),
        "owner/repo@v2"
    );
    assert_eq!(
        super::super::source::rewrite_spec_ref("owner/repo@v1", "v2"),
        "owner/repo@v2"
    );
    assert_eq!(
        super::super::source::rewrite_spec_ref("owner/repo/skills/pdf", "v2"),
        "owner/repo/skills/pdf@v2"
    );
    assert_eq!(
        super::super::source::rewrite_spec_ref("https://example.com/o/r.git@v1", "v2"),
        "https://example.com/o/r.git@v2"
    );
    assert_eq!(
        super::super::source::rewrite_spec_ref("https://example.com/o/r.git", "v2"),
        "https://example.com/o/r.git@v2"
    );
}

// fetch ---------------------------------------------------------------------

#[test]
fn install_from_git_locks_the_commit() {
    let tree = Tree::new("inst");
    let repo = tree.repo("repo", "probe", "hello");
    let head = tree.head(&repo);
    let roots = roots(&tree);

    let source = git_source(&repo, None, None);
    let prepared = prepare(&roots, &source).expect("prepare");
    assert_eq!(prepared.plan.name, "probe");
    assert_eq!(prepared.plan.source_kind, "git");
    assert_eq!(prepared.commit.as_deref(), Some(head.as_str()));
    crate::skills::install::commit_install(prepared, &roots.skills).expect("commit");

    let (lock, diagnostics) = crate::skills::lock::read_lock(&roots.skills);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let entry = lock.skills.get("probe").expect("lock entry");
    match &entry.source {
        Some(crate::skills::lock::LockSource {
            kind: LockSourceKind::Git,
            spec,
        }) => assert_eq!(spec, source.spec()),
        other => panic!("a git lock source: {other:?}"),
    }
    assert_eq!(entry.commit.as_deref(), Some(head.as_str()));
    assert!(roots.skills.join("probe").join("SKILL.md").is_file());
    assert!(
        !roots.skills.join("probe").join(".git").exists(),
        "the clone's .git is not installed"
    );
    assert!(quarantine_empty(&roots), "the quarantine is swept");
}

#[test]
fn install_from_git_at_a_ref_checks_out_that_ref() {
    let tree = Tree::new("ref");
    let repo = tree.repo("repo", "probe", "first-text");
    tree.make_ref(&repo, "v1");
    let head_v1 = tree.head(&repo);
    let head_two = tree.commit_change(&repo, "probe", "second-text");
    assert_ne!(head_v1, head_two);

    let roots = roots(&tree);
    let prepared = prepare(&roots, &git_source(&repo, None, Some("v1"))).expect("prepare");
    assert_eq!(prepared.commit.as_deref(), Some(head_v1.as_str()));
    let skill_md = fs::read_to_string(
        prepared
            .quarantine_path()
            .join(&prepared.selected.rel_dir)
            .join("SKILL.md"),
    )
    .expect("SKILL.md");
    assert!(
        skill_md.contains("first-text") && !skill_md.contains("second-text"),
        "the ref's content was checked out: {skill_md}"
    );
}

#[test]
fn install_from_git_subpath_selects_the_directory() {
    let tree = Tree::new("sub");
    let repo = tree.repo("repo", "probe", "hello");
    // A second skill outside the subpath: without the subpath the source
    // holds two skills and no --name, which the pipeline refuses.
    let other = repo.join("other").join("other-skill");
    fs::create_dir_all(&other).expect("other skill");
    fs::write(
        other.join("SKILL.md"),
        "---\nname: other-skill\ndescription: Not in the subpath.\n---\nbody\n",
    )
    .expect("SKILL.md");
    tree.git(&repo, &["add", "-A"]);
    tree.git(&repo, &["commit", "-q", "-m", "other"]);

    let roots = roots(&tree);
    let Refusal(message) =
        prepare(&roots, &git_source(&repo, None, None)).expect_err("two skills, no subpath");
    assert!(message.contains("other-skill"), "{message}");

    let prepared =
        prepare(&roots, &git_source(&repo, Some("skills/probe"), None)).expect("subpath");
    assert_eq!(prepared.plan.name, "probe");
    assert_eq!(prepared.plan.files, vec!["SKILL.md".to_string()]);
    assert!(
        !prepared.quarantine_path().join("other").exists(),
        "only the subpath was copied"
    );
}

#[test]
fn a_subpath_escaping_the_clone_is_refused() {
    let tree = Tree::new("esc");
    let repo = tree.repo("repo", "probe", "hello");
    // A committed symlink whose target is a real directory outside the
    // clone, holding a skill: only the containment check stops it.
    let outside = tree.0.join("outside");
    write_skill_at(&outside.join("escaped"), "escaped");
    std::os::unix::fs::symlink(&outside, repo.join("link")).expect("symlink");
    tree.git(&repo, &["add", "-A"]);
    tree.git(&repo, &["commit", "-q", "-m", "link"]);
    let roots = roots(&tree);

    let Refusal(message) =
        prepare(&roots, &git_source(&repo, Some("link"), None)).expect_err("escaping subpath");
    assert!(
        message.contains("not inside the clone"),
        "an escaping subpath is refused: {message}"
    );

    // A `..` subpath and a missing one are refused too.
    let Refusal(message) =
        prepare(&roots, &git_source(&repo, Some("../outside"), None)).expect_err("..");
    assert!(
        message.contains("relative path inside the clone"),
        "{message}"
    );
    let Refusal(message) =
        prepare(&roots, &git_source(&repo, Some("nope"), None)).expect_err("missing");
    assert!(message.contains("not a directory"), "{message}");
    assert!(quarantine_empty(&roots), "the quarantine is swept");
}

#[test]
fn a_failed_git_fetch_is_a_refusal_and_leaves_no_quarantine() {
    let tree = Tree::new("fail");
    let repo = tree.repo("repo", "probe", "hello");
    let roots = roots(&tree);

    let Refusal(message) = prepare(&roots, &git_source(&repo, None, Some("no-such-ref")))
        .expect_err("a ref the fixture lacks");
    assert!(
        message.starts_with("git fetch failed: ") && message.len() > "git fetch failed: ".len(),
        "the refusal names the step and git's stderr: {message}"
    );
    assert!(
        quarantine_empty(&roots),
        "the quarantine root is empty after a failed fetch"
    );
    assert!(
        fs::read_dir(&roots.skills).expect("skills").count() == 0,
        "nothing was installed"
    );
}

#[test]
fn git_symlink_in_the_skill_is_refused() {
    let tree = Tree::new("sym");
    let repo = tree.repo("repo", "probe", "hello");
    std::os::unix::fs::symlink(
        "/etc/hostname",
        repo.join("skills").join("probe").join("link"),
    )
    .expect("symlink");
    tree.git(&repo, &["add", "-A"]);
    tree.git(&repo, &["commit", "-q", "-m", "sym"]);

    let roots = roots(&tree);
    let Refusal(message) =
        prepare(&roots, &git_source(&repo, None, None)).expect_err("symlink in the skill");
    assert!(
        message.contains("link"),
        "the refusal names the recorded file: {message}"
    );
    assert!(quarantine_empty(&roots), "the quarantine is swept");
    assert!(
        !roots.skills.join("probe").exists(),
        "nothing was installed"
    );
}

// shared test plumbing -------------------------------------------------------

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

fn quarantine_empty(roots: &Roots) -> bool {
    fs::read_dir(&roots.quarantine).expect("quarantine").count() == 0
}

fn write_skill_at(dir: &Path, name: &str) {
    fs::create_dir_all(dir).expect("skill dir");
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: A git test skill.\n---\nbody\n"),
    )
    .expect("SKILL.md");
}

/// A git source over a fixture repo's path. The CLI parses a path as
/// local; the fixture's git source is built directly, as the lock's
/// re-parse would.
fn git_source(repo: &Path, subpath: Option<&str>, r#ref: Option<&str>) -> Source {
    let url = repo.to_string_lossy().into_owned();
    Source::Git {
        spec: match r#ref {
            Some(r) => format!("{url}@{r}"),
            None => url.clone(),
        },
        url,
        subpath: subpath.map(str::to_string),
        r#ref: r#ref.map(str::to_string),
    }
}

/// The production pipeline over a git source, with the test-only file
/// transport.
fn prepare(roots: &Roots, source: &Source) -> crate::skills::install::Outcome<Prepared> {
    crate::skills::install::prepare_source(
        source,
        None,
        false,
        &roots.skills,
        &roots.quarantine,
        TEST_TRANSPORT,
    )
}
