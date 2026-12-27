//! The `factory init` tests: the plan (steps 1–7), the commit (step 9) and
//! the prompt refusals, all against a temp repo — never the real repo or
//! `~/.daemoneye`.

use tempfile::tempdir;

use super::{InitPlan, commit_init, plan_init};

/// A temp repo with a `.git` directory and the given marker files.
fn temp_repo(markers: &[&str]) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempdir().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join(".git")).expect("create .git");
    for marker in markers {
        std::fs::write(repo.join(marker), "").expect("write marker");
    }
    (dir, repo)
}

/// The resolved preset of a plan's text.
fn plan_preset(plan: &InitPlan) -> crate::config::RepoPreset {
    crate::config::resolve_factory_repo(&plan.text)
        .expect("plan text resolves")
        .preset
}

#[test]
fn init_proposes_the_detected_preset() {
    let (_dir, repo) = temp_repo(&["Cargo.toml"]);
    let plan =
        plan_init(&repo, None, "00000000-0000-0000-0000-000000000001").expect("rust repo plans");
    assert_eq!(plan.path, repo.join(".daemoneye").join("factory.toml"));
    let resolved = crate::config::resolve_factory_repo(&plan.text).expect("resolves");
    assert_eq!(resolved.preset, crate::config::RepoPreset::Rust);
    assert_eq!(resolved.format, "cargo fmt --all -- --check");
    assert_eq!(resolved.build, "cargo build");
    assert_eq!(resolved.lint, "cargo clippy --all-targets -- -D warnings");
    assert_eq!(resolved.test, "cargo test");
    assert_eq!(
        resolved.project_id.as_deref(),
        Some("00000000-0000-0000-0000-000000000001")
    );
}

#[test]
fn init_imports_an_existing_rexymcp_toml() {
    let (_dir, repo) = temp_repo(&["Cargo.toml"]);
    std::fs::write(
        repo.join("rexymcp.toml"),
        "[project]\nid = \"11111111-1111-1111-1111-111111111111\"\n\n[commands]\nformat = \"fmt-c\"\nbuild = \"build-c\"\nlint = \"lint-c\"\ntest = \"test-c\"\n",
    )
    .expect("write rexymcp.toml");
    let plan = plan_init(&repo, None, "00000000-0000-0000-0000-000000000002")
        .expect("plans with the import");
    let resolved = crate::config::resolve_factory_repo(&plan.text).expect("resolves");
    assert_eq!(resolved.format, "fmt-c");
    assert_eq!(resolved.build, "build-c");
    assert_eq!(resolved.lint, "lint-c");
    assert_eq!(resolved.test, "test-c");
    assert_eq!(
        resolved.project_id.as_deref(),
        Some("11111111-1111-1111-1111-111111111111")
    );
}

#[test]
fn init_refuses_an_existing_factory_toml() {
    let (_dir, repo) = temp_repo(&["Cargo.toml"]);
    let target = repo.join(".daemoneye").join("factory.toml");
    std::fs::create_dir_all(target.parent().expect("parent")).expect("create .daemoneye");
    std::fs::write(&target, "preset = \"go\"\n").expect("write existing");
    let refusal = plan_init(&repo, None, "00000000-0000-0000-0000-000000000003")
        .expect_err("existing file refuses");
    let joined = refusal.join("\n");
    assert!(joined.contains(&target.display().to_string()), "{joined}");
    assert_eq!(
        std::fs::read_to_string(&target).expect("existing content"),
        "preset = \"go\"\n",
        "the file is left unchanged"
    );
}

#[test]
fn init_refuses_a_repo_it_cannot_place() {
    let dir = tempdir().expect("tempdir");
    let bare = dir.path().join("bare");
    std::fs::create_dir_all(&bare).expect("create bare");
    let refusal = plan_init(&bare, None, "00000000-0000-0000-0000-000000000004")
        .expect_err("no .git refuses");
    let joined = refusal.join("\n");
    assert!(
        joined.contains("not a git repository"),
        "names the reason: {joined}"
    );
    assert!(joined.contains(&bare.display().to_string()), "{joined}");

    let (_empty_dir, empty) = temp_repo(&[]);
    let refusal = plan_init(&empty, None, "00000000-0000-0000-0000-000000000005")
        .expect_err("no marker refuses");
    let joined = refusal.join("\n");
    assert!(joined.contains("--preset"), "names the flag: {joined}");
}

#[test]
fn an_explicit_preset_wins_over_detection() {
    let (_dir, repo) = temp_repo(&["Cargo.toml"]);
    let plan = plan_init(&repo, Some("go"), "00000000-0000-0000-0000-000000000006")
        .expect("explicit preset plans");
    assert_eq!(plan_preset(&plan), crate::config::RepoPreset::Go);
    let resolved = crate::config::resolve_factory_repo(&plan.text).expect("resolves");
    assert_eq!(resolved.format, "test -z \"$(gofmt -l .)\"");
    assert_eq!(resolved.build, "go build ./...");
    assert_eq!(resolved.lint, "go vet ./...");
    assert_eq!(resolved.test, "go test ./...");
}

#[test]
fn an_unknown_preset_name_is_refused() {
    let (_dir, repo) = temp_repo(&["Cargo.toml"]);
    let refusal = plan_init(&repo, Some("java"), "00000000-0000-0000-0000-000000000007")
        .expect_err("java refuses");
    let joined = refusal.join("\n");
    for name in ["rust", "go", "python", "typescript", "custom"] {
        assert!(joined.contains(name), "lists {name}: {joined}");
    }
}

#[test]
fn init_names_the_missing_workflow_docs() {
    let (_dir, repo) = temp_repo(&[]);
    let plan =
        plan_init(&repo, Some("rust"), "00000000-0000-0000-0000-000000000008").expect("plans");
    let joined = plan.missing_docs.join("\n");
    for doc in [
        "docs/dev/STANDARDS.md",
        "docs/dev/WORKFLOW.md",
        "docs/dev/NEXT.md",
        "docs/dev/milestones",
    ] {
        assert!(
            joined.contains(&repo.join(doc).to_string_lossy().into_owned()),
            "names {doc}: {joined}"
        );
    }

    let docs = repo.join("docs/dev");
    std::fs::create_dir_all(docs.join("milestones")).expect("create milestones");
    for doc in ["STANDARDS.md", "WORKFLOW.md", "NEXT.md"] {
        std::fs::write(docs.join(doc), "").expect("write doc");
    }
    let plan =
        plan_init(&repo, Some("rust"), "00000000-0000-0000-0000-000000000008").expect("plans");
    assert!(
        plan.missing_docs.is_empty(),
        "no missing docs: {:?}",
        plan.missing_docs
    );
}

#[test]
fn committing_an_init_writes_the_file() {
    let (_dir, repo) = temp_repo(&["Cargo.toml"]);
    let plan = plan_init(&repo, None, "00000000-0000-0000-0000-000000000009").expect("plans");
    let expected_preset = plan_preset(&plan);
    commit_init(&plan).expect("commits");
    let target = repo.join(".daemoneye").join("factory.toml");
    assert!(target.is_file(), "{} written", target.display());
    let resolved = crate::config::load_factory_repo(&repo).expect("load_factory_repo loads it");
    assert_eq!(resolved.preset, expected_preset);
}
