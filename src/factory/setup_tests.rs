use super::*;

/// A temporary home whose git knows who commits, with room for repositories.
struct Place {
    home: tempfile::TempDir,
    _guard: crate::TestHomeGuard,
}

impl Place {
    fn new() -> Place {
        let (guard, home) = crate::test_home();
        let identity = "[user]\nname = t\nemail = t@example.invalid\n";
        std::fs::write(home.path().join(".gitconfig"), identity).expect("write");
        Place {
            home,
            _guard: guard,
        }
    }

    fn real(&self) -> PathBuf {
        self.home.path().canonicalize().expect("real")
    }

    fn root(&self) -> PathBuf {
        self.real().join("factory")
    }

    /// A Rust repository with one commit.
    fn repo(&self, name: &str) -> PathBuf {
        let repo = self.real().join(name);
        std::fs::create_dir(&repo).expect("mkdir");
        git(&repo, &["init", "-q"]);
        std::fs::write(repo.join("Cargo.toml"), "").expect("write");
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "first"]);
        repo
    }

    fn add(&self, repo: &Path) -> Result<Project, String> {
        let plan = plan_add(&self.root(), repo, Choice::default())?;
        carry_out(&self.root(), &plan)
    }
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = run(base_git(repo).args(args), args).expect("git");
    String::from_utf8(out).expect("UTF-8")
}

fn in_commit(repo: &Path) -> Vec<String> {
    let names = git(repo, &["show", "--name-only", "--format=", "HEAD"]);
    names.lines().map(str::to_string).collect()
}

const ALL: [&str; 5] = [
    ".daemoneye/factory.toml",
    "docs/dev/NEXT.md",
    "docs/dev/STANDARDS.md",
    "docs/dev/WORKFLOW.md",
    "docs/dev/milestones/.gitkeep",
];

#[test]
fn a_new_project_is_a_repository_with_one_commit() {
    let place = Place::new();
    let shop = place.real().join("shop");
    let plan = plan_new(&place.root(), &shop, Choice::default()).expect("a plan");
    let shown = plan.render();
    assert!(shown.starts_with("new repository: "), "{shown}");
    for said in [
        "project: shop",
        "preset = \"rust\"",
        "commits: .daemoneye/factory.toml, ",
    ] {
        assert!(shown.contains(said), "{said}: {shown}");
    }
    assert!(!shop.exists() && !place.root().exists(), "nothing yet");

    let project = carry_out(&place.root(), &plan).expect("set up");
    assert_eq!(project.name, "shop");
    let mut all = ALL.to_vec();
    all.insert(1, ".gitignore");
    assert_eq!(in_commit(&shop), all);
    assert_eq!(git(&shop, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(git(&shop, &["status", "--porcelain"]), "");
    let config = load_factory_repo(&shop).expect("loads");
    assert_eq!(config.preset, RepoPreset::Rust);
    assert!(config.project_id.is_some());
    let known = projects::load(&place.root()).expect("loads");
    assert_eq!(known, [project]);
}

#[test]
fn a_new_project_needs_an_empty_place_and_a_toolchain() {
    let place = Place::new();
    let (root, real) = (place.root(), place.real());
    let empty = real.join("empty");
    std::fs::create_dir(&empty).expect("mkdir");
    let go = Choice {
        preset: Some("go"),
        name: Some("tool"),
    };
    let plan = plan_new(&root, &empty, go).expect("an empty directory does");
    let refused = |directory: &str, choice| {
        plan_new(&root, &real.join(directory), choice).expect_err(directory)
    };
    std::fs::write(empty.join("mine"), "mine").expect("write");
    assert!(refused("empty", go).contains("not empty"));
    let late = carry_out(&root, &plan).expect_err("filled since the plan");
    assert!(late.contains("not empty"), "{late}");
    assert!(refused("no/such/parent", go).contains("no/such"));
    let named = |preset, name| Choice {
        preset: Some(preset),
        name,
    };
    assert!(refused("a", named("java", None)).contains("one of rust"));
    assert!(refused("a", named("custom", None)).contains("custom"));
    assert!(refused("a", named("go", Some("status"))).contains("status"));
    assert_eq!(std::fs::read_dir(&empty).expect("read").count(), 1);
    assert!(!real.join("a").exists() && !root.exists());
}

#[test]
fn an_existing_repository_gets_only_what_it_lacks() {
    let place = Place::new();
    let repo = place.repo("app");
    let docs = repo.join("docs/dev");
    std::fs::create_dir_all(docs.join("milestones/M1-a")).expect("mkdir");
    std::fs::write(docs.join("STANDARDS.md"), "ours\n").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "ours"]);
    // There, and in no commit yet.
    std::fs::write(docs.join("NEXT.md"), "ours too\n").expect("write");
    // The person's own work in hand: staged, and changed.
    std::fs::write(repo.join("staged"), "").expect("write");
    git(&repo, &["add", "staged"]);
    std::fs::write(docs.join("STANDARDS.md"), "ours, changed\n").expect("write");

    place.add(&repo).expect("set up");
    let wrote = [
        ".daemoneye/factory.toml",
        "docs/dev/NEXT.md",
        "docs/dev/WORKFLOW.md",
    ];
    assert_eq!(in_commit(&repo), wrote);
    let read = |name| std::fs::read_to_string(docs.join(name)).expect("read");
    assert_eq!(read("STANDARDS.md"), "ours, changed\n");
    assert_eq!(read("NEXT.md"), "ours too\n");
    assert!(!repo.join(".gitignore").exists());
    let left = git(&repo, &["status", "--porcelain"]);
    assert_eq!(left, " M docs/dev/STANDARDS.md\nA  staged\n");

    let again = plan_add(&place.root(), &repo, Choice::default()).expect("a plan");
    assert!(again.is_complete(), "{again:?}");
    let commits = git(&repo, &["rev-list", "--count", "HEAD"]);
    place.add(&repo).expect("nothing to do");
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]), commits);
}

#[test]
fn a_configuration_that_is_there_is_kept_and_must_load() {
    let place = Place::new();
    let repo = place.repo("app");
    std::fs::create_dir(repo.join(".daemoneye")).expect("mkdir");
    let config = repo.join(CONFIG);
    let ours = "preset = \"go\"\n\n[docs]\nroot = \"plans\"\n";
    std::fs::write(&config, ours).expect("write");
    let choice = Choice {
        preset: Some("rust"),
        name: None,
    };
    let refused = plan_add(&place.root(), &repo, choice).expect_err("a preset");
    assert!(refused.contains("is kept"), "{refused}");
    let plan = plan_add(&place.root(), &repo, Choice::default()).expect("a plan");
    let shown = plan.render();
    let kept = "is there and is kept:\n  | preset = \"go\"\n";
    assert!(shown.contains(kept), "it is committed too: {shown}");
    place.add(&repo).expect("set up");
    assert_eq!(std::fs::read_to_string(&config).expect("read"), ours);
    assert!(repo.join("plans/WORKFLOW.md").is_file());
    assert!(!repo.join("docs").exists());

    std::fs::write(&config, "preset = \"cobol\"\n").expect("write");
    let refused = place.add(&repo).expect_err("it does not load");
    assert!(refused.contains("cobol"), "{refused}");
}

#[test]
fn a_rexymcp_toml_is_imported() {
    let place = Place::new();
    let repo = place.repo("app");
    let text = "[project]\nid = \"11111111-1111-1111-1111-111111111111\"\n\n[commands]\n\
                format = \"f\"\nbuild = \"b\"\nlint = \"l\"\ntest = \"t\"\n";
    std::fs::write(repo.join("rexymcp.toml"), text).expect("write");
    place.add(&repo).expect("set up");
    let config = load_factory_repo(&repo).expect("loads");
    let gates = [&config.format, &config.build, &config.lint, &config.test];
    assert_eq!(gates, ["f", "b", "l", "t"]);
    let id = config.project_id.expect("an id");
    assert_eq!(id, "11111111-1111-1111-1111-111111111111");

    let broken = place.repo("broken");
    std::fs::write(broken.join("rexymcp.toml"), "[commands\n").expect("write");
    place.add(&broken).expect_err("it does not parse");
    assert!(!broken.join(".daemoneye").exists());
}

#[test]
fn a_repository_that_cannot_be_set_up_is_left_alone() {
    let place = Place::new();
    let bare = place.real().join("bare");
    std::fs::create_dir(&bare).expect("mkdir");
    let refused = place.add(&bare).expect_err("no repository");
    assert!(refused.contains("not a git repository"), "{refused}");
    git(&bare, &["init", "-q"]);
    let refused = place.add(&bare).expect_err("no toolchain");
    assert!(refused.contains("--preset"), "{refused}");

    let ignores = place.repo("ignores");
    std::fs::write(ignores.join(".gitignore"), "docs/\n").expect("write");
    let refused = place.add(&ignores).expect_err("ignored");
    assert!(refused.contains("git ignores docs/dev/"), "{refused}");

    let linked = place.repo("linked");
    let outside = place.real().join("outside");
    std::fs::create_dir(&outside).expect("mkdir");
    std::os::unix::fs::symlink(&outside, linked.join("docs")).expect("link");
    let refused = place.add(&linked).expect_err("a link on the way");
    assert!(refused.contains("not a plain directory"), "{refused}");
    assert_eq!(std::fs::read_dir(&outside).expect("read").count(), 0);
    for repo in [&bare, &ignores, &linked] {
        assert!(!repo.join(".daemoneye").exists(), "{}", repo.display());
    }
    assert!(!place.root().exists(), "nothing registered");
}

#[test]
fn a_setup_that_broke_off_is_finished_by_add() {
    let place = Place::new();
    let shop = place.real().join("shop");
    // Nobody to commit as.
    let nobody = "[user]\nuseConfigOnly = true\n";
    std::fs::write(place.real().join(".gitconfig"), nobody).expect("write");
    let choice = Choice {
        name: Some("store"),
        preset: None,
    };
    let plan = plan_new(&place.root(), &shop, choice).expect("a plan");
    let failed = carry_out(&place.root(), &plan).expect_err("no identity");
    assert!(failed.contains("factory add"), "{failed}");
    git(&shop, &["config", "user.name", "t"]);
    git(&shop, &["config", "user.email", "t@example.invalid"]);
    let project = place.add(&shop).expect("the rest");
    assert_eq!(project.name, "store");
    let mut all = ALL.to_vec();
    all.insert(1, ".gitignore");
    assert_eq!(in_commit(&shop), all);
    assert_eq!(git(&shop, &["status", "--porcelain"]), "");
}

#[test]
fn a_hook_of_the_repository_does_not_run() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let repo = place.repo("app");
    let hook = repo.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().expect("a parent")).expect("mkdir");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").expect("write");
    std::fs::set_permissions(&hook, PermissionsExt::from_mode(0o755)).expect("chmod");
    place.add(&repo).expect("set up");
    assert_eq!(in_commit(&repo), ALL);
}

/// The executor makes its task list from the `## Spec` items of a phase doc.
#[test]
fn the_workflows_phase_doc_has_the_layout_the_executor_reads() {
    let spec = WORKFLOW.split("\n## Spec\n").nth(1).expect("a `## Spec`");
    assert!(spec.trim_start().starts_with("1. **<task>** — "), "{spec}");
    for text in [STANDARDS, WORKFLOW] {
        assert!(text.contains(CONFIG), "the gates' place");
        assert!(!text.contains("cargo"), "any toolchain");
    }
}

#[test]
fn a_file_that_came_after_the_plan_is_kept() {
    let place = Place::new();
    let repo = place.repo("app");
    let plan = plan_add(&place.root(), &repo, Choice::default()).expect("a plan");
    std::fs::create_dir_all(repo.join("docs/dev")).expect("mkdir");
    let doc = repo.join("docs/dev/WORKFLOW.md");
    std::fs::write(&doc, "ours\n").expect("write");
    let failed = carry_out(&place.root(), &plan).expect_err("it is there");
    assert!(failed.contains("WORKFLOW.md"), "{failed}");
    assert_eq!(std::fs::read_to_string(&doc).expect("read"), "ours\n");
    let left = git(&repo, &["status", "--porcelain", "-uall"]);
    assert_eq!(left, "?? docs/dev/WORKFLOW.md\n", "the rest is taken back");
    assert!(!repo.join(".daemoneye").exists());
    let known = projects::load(&place.root()).expect("loads");
    assert!(known.is_empty(), "{known:?}");
}

/// Gives the person an ignore file of their own. Tests that run beside this
/// one can see its home, so the file is one that stays, with a rule that is no
/// matter to them.
fn ignore_everywhere(place: &Place) {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/factory/persons-ignore"
    );
    git(
        &place.real(),
        &["config", "--global", "core.excludesFile", file],
    );
}

#[test]
fn a_new_project_that_git_ignores_is_refused_before_writing() {
    let place = Place::new();
    let shop = place.real().join("shop");
    let before = plan_new(&place.root(), &shop, Choice::default()).expect("a plan");
    ignore_everywhere(&place);
    let planned = plan_new(&place.root(), &shop, Choice::default()).map(|_| ());
    let late = carry_out(&place.root(), &before).map(|_| ());
    for refused in [planned, late] {
        let refused = refused.expect_err("ignored");
        assert!(
            refused.contains("git ignores docs/dev/WORKFLOW.md"),
            "{refused}"
        );
    }
    assert!(!shop.exists() && !place.root().exists(), "nothing written");
}

#[test]
fn a_repository_on_no_branch_or_in_a_merge_is_left_alone() {
    let place = Place::new();
    // Two branches that change one line, so that joining them stops.
    let forked = |name: &str| {
        let repo = place.repo(name);
        git(&repo, &["checkout", "-q", "-b", "side"]);
        std::fs::write(repo.join("Cargo.toml"), "# side\n").expect("write");
        git(&repo, &["commit", "-q", "-a", "-m", "side"]);
        git(&repo, &["checkout", "-q", "-b", "trunk", "HEAD~1"]);
        std::fs::write(repo.join("Cargo.toml"), "# trunk\n").expect("write");
        git(&repo, &["commit", "-q", "-a", "-m", "trunk"]);
        repo
    };
    let stops: [(&str, &[&str], &str); 7] = [
        ("detached", &["checkout", "-q", "--detach"], "no branch"),
        ("rebase", &["rebase", "side"], "no branch"),
        ("merge", &["merge", "side"], "a merge is open"),
        (
            "resolved",
            &["merge", "-q", "--no-commit", "-s", "ours", "side"],
            "a merge is open",
        ),
        ("squash", &["merge", "--squash", "side"], "conflicts"),
        ("pick", &["cherry-pick", "side"], "a cherry-pick is open"),
        (
            "revert",
            &["revert", "--no-edit", "HEAD~1"],
            "a revert is open",
        ),
    ];
    for (name, args, reason) in stops {
        let repo = forked(name);
        let on_branch = plan_add(&place.root(), &repo, Choice::default()).expect("a plan");
        let out = bounded(base_git(&repo).args(args)).expect("git runs");
        let goes_well = matches!(name, "detached" | "resolved");
        assert_eq!(out.status.success(), goes_well, "{name}");
        let state = || {
            let status = git(&repo, &["status", "--porcelain"]);
            (status, git(&repo, &["rev-parse", "HEAD"]))
        };
        let before = state();
        let planned = plan_add(&place.root(), &repo, Choice::default());
        // It may also begin while the person is asked.
        let late = carry_out(&place.root(), &on_branch).map(|_| on_branch);
        for refused in [planned, late] {
            let refused = refused.expect_err(name);
            assert!(refused.contains(reason), "{name}: {refused}");
        }
        assert_eq!(state(), before, "{name}");
        assert!(!place.root().exists(), "{name}: registered");
    }
}

#[test]
fn the_advice_after_a_broken_off_setup_works() {
    let place = Place::new();
    let shop = place.real().join("my shop");
    let go = |name| Choice {
        name: Some(name),
        preset: Some("go"),
    };
    let plan = plan_new(&place.root(), &shop, go("shop")).expect("a plan");
    let other = place.repo("other");
    projects::register(&place.root(), &other, Some("shop")).expect("taken meanwhile");
    let failed = carry_out(&place.root(), &plan).expect_err("the name is taken");
    assert!(failed.contains("Nothing is left"), "{failed}");
    assert!(!failed.contains("factory add"), "{failed}");
    assert!(!shop.exists(), "nothing is left");

    // When only the commit fails, the files stay.
    let nobody = "[user]\nuseConfigOnly = true\n";
    std::fs::write(place.real().join(".gitconfig"), nobody).expect("write");
    let plan = plan_new(&place.root(), &shop, go("store")).expect("another name");
    let failed = carry_out(&place.root(), &plan).expect_err("no identity");
    let advice = format!("`daemoneye factory add '{}'`", shop.display());
    assert!(failed.contains(&advice), "{failed}");
    git(&shop, &["config", "user.name", "t"]);
    git(&shop, &["config", "user.email", "t@example.invalid"]);
    assert_eq!(place.add(&shop).expect("the rest").name, "store");
    assert_eq!(in_commit(&shop).len(), 6);
    let config = load_factory_repo(&shop).expect("loads");
    assert_eq!(config.preset, RepoPreset::Go);
}

#[test]
fn a_link_in_a_files_place_is_kept() {
    let place = Place::new();
    let repo = place.repo("app");
    std::fs::create_dir_all(repo.join("docs/dev")).expect("mkdir");
    let link = repo.join("docs/dev/NEXT.md");
    std::os::unix::fs::symlink("nowhere", &link).expect("link");
    let plan = plan_add(&place.root(), &repo, Choice::default()).expect("a plan");
    assert!(
        plan.files
            .iter()
            .all(|(path, _)| path != "docs/dev/NEXT.md")
    );
    carry_out(&place.root(), &plan).expect("set up");
    let to = std::fs::read_link(&link).expect("still a link");
    assert_eq!(to, Path::new("nowhere"));
}

#[test]
fn a_preset_given_wins_over_the_toolchain_found() {
    let place = Place::new();
    let repo = place.repo("app");
    let choice = Choice {
        preset: Some("python"),
        name: None,
    };
    let plan = plan_add(&place.root(), &repo, choice).expect("a plan");
    carry_out(&place.root(), &plan).expect("set up");
    let config = load_factory_repo(&repo).expect("loads");
    assert_eq!(config.preset, RepoPreset::Python);
}

#[test]
fn a_new_project_ignores_its_build_output() {
    let place = Place::new();
    for (preset, output) in [
        ("rust", "target/debug/app"),
        ("go", "bin/app"),
        ("python", ".venv/bin/python"),
        ("typescript", "node_modules/a/index.js"),
    ] {
        let repo = place.real().join(preset);
        let choice = Choice {
            preset: Some(preset),
            name: None,
        };
        let plan = plan_new(&place.root(), &repo, choice).expect("a plan");
        carry_out(&place.root(), &plan).expect("set up");
        let found = ignored(&repo, &[output.to_string()]).expect("git runs");
        assert_eq!(found.as_deref(), Some(output));
    }
}
