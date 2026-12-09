//! Tests for [`super::dispatch_skills`] (M47 phase 03a), against a temp
//! `HOME` from `crate::test_home()` with skills written under its
//! `skills_dir()`.

use super::*;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::session::{SessionEntry, SessionStore};
use std::io::Cursor;

/// A fresh sandbox state standing in for the daemon's: the dispatch tests
/// only cover what returns before any `sbx` call, so the state is never
/// touched.
fn default_sandboxes() -> crate::daemon::executor::ghost_sandbox::SandboxState {
    crate::daemon::executor::ghost_sandbox::SandboxState::default()
}

/// A temp `HOME` with one skill installed: `SKILL.md`, `scripts/run.sh` and a
/// `.hidden` file. Returns the guard, the temp dir and the skill's path.
fn home_with_skill() -> (crate::TestHomeGuard, tempfile::TempDir, std::path::PathBuf) {
    let (guard, dir) = crate::test_home();
    let skill = crate::config::skills_dir().join("probe");
    std::fs::create_dir_all(skill.join("scripts")).expect("skill dir");
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: probe\ndescription: A test skill.\n---\n\nSay $ARGUMENTS loudly.\n",
    )
    .expect("SKILL.md");
    std::fs::write(skill.join("scripts/run.sh"), "#!/bin/sh\necho hi\n").expect("script");
    std::fs::write(skill.join(".hidden"), "secret\n").expect("hidden");
    (guard, dir, skill)
}

/// A session store holding one interactive session under `sid`.
fn store_with(sid: &str) -> SessionStore {
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert(sid.to_string(), SessionEntry::new_interactive());
    });
    sessions
}

/// Run one `activate_skill` call; the result text and every frame sent.
async fn run(
    name: &str,
    arguments: Option<&str>,
    sid: Option<&str>,
    sessions: &SessionStore,
    is_ghost: bool,
) -> (String, Vec<Response>) {
    let mut out = Vec::new();
    let mut reader = tokio::io::BufReader::new(Cursor::new(Vec::new()));
    let mut client = StreamClient::new(&mut out, &mut reader);
    let sandboxes = default_sandboxes();
    let outcome = dispatch(
        name,
        arguments,
        "c1",
        &mut client,
        sid,
        is_ghost,
        &sandboxes,
        sessions,
    )
    .await
    .expect("dispatch returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    let frames: Vec<Response> = String::from_utf8_lossy(&out)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("a Response frame"))
        .collect();
    (text, frames)
}

#[tokio::test]
async fn activate_skill_returns_the_body_directory_readiness_and_resources() {
    let (_guard, _dir, skill) = home_with_skill();
    let sessions = store_with("s1");
    let (text, frames) = run("probe", Some("hello"), Some("s1"), &sessions, false).await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(text.contains("<skill_content name=\"probe\">"), "{text}");
    assert!(text.contains("Say hello loudly."), "{text}");
    assert!(
        text.contains(&format!("Skill directory: {}", skill.display())),
        "{text}"
    );
    assert!(text.contains("Ready."), "{text}");
    assert!(text.contains("scripts/run.sh"), "{text}");
    assert!(!text.contains(".hidden"), "{text}");
    assert!(!text.contains("echo hi"), "{text}");
    assert!(!text.contains("secret"), "{text}");
}

#[tokio::test]
async fn activate_skill_twice_says_already_active() {
    let (_guard, _dir, _skill) = home_with_skill();
    let sessions = store_with("s1");
    let (first, _) = run("probe", None, Some("s1"), &sessions, false).await;
    assert!(first.contains("<skill_content"), "{first}");
    let (second, _) = run("probe", None, Some("s1"), &sessions, false).await;
    assert!(second.contains("already active"), "{second}");
    assert!(!second.contains("<skill_content"), "{second}");
}

#[tokio::test]
async fn activate_skill_refuses_a_ghost() {
    let (_guard, _dir, _skill) = home_with_skill();
    let sessions = store_with("g1");
    let (text, _) = run("probe", None, Some("g1"), &sessions, true).await;
    assert!(text.starts_with("Error:"), "{text}");
    assert!(!text.contains("<skill_content"), "{text}");
}

#[tokio::test]
async fn activate_skill_refuses_when_disabled() {
    let (_guard, _dir, _skill) = home_with_skill();
    let path = crate::config::etc_dir().join("config.toml");
    std::fs::write(&path, "[skills]\nenabled = false\n").expect("write config.toml");
    let sessions = store_with("s1");
    let (text, _) = run("probe", None, Some("s1"), &sessions, false).await;
    assert!(text.contains("enabled = false"), "{text}");
}

#[tokio::test]
async fn activate_skill_on_an_unknown_name_lists_the_installed_ones() {
    let (_guard, _dir, _skill) = home_with_skill();
    let sessions = store_with("s1");
    let (text, _) = run("nosuch", None, Some("s1"), &sessions, false).await;
    assert!(text.contains("no skill named \"nosuch\""), "{text}");
    assert!(text.contains("probe"), "{text}");
}

#[tokio::test]
async fn activate_skill_on_an_unknown_name_says_none_are_installed() {
    let (_guard, _dir) = crate::test_home();
    let sessions = store_with("s1");
    let (text, _) = run("nosuch", None, Some("s1"), &sessions, false).await;
    assert!(text.contains("no skills are installed"), "{text}");
}

#[tokio::test]
async fn activate_skill_refuses_an_invalid_skill() {
    let (_guard, _dir) = crate::test_home();
    let skill = crate::config::skills_dir().join("broken");
    std::fs::create_dir_all(&skill).expect("skill dir");
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: broken\n---\n\nno description\n",
    )
    .expect("SKILL.md");
    let sessions = store_with("s1");
    let (text, _) = run("broken", None, Some("s1"), &sessions, false).await;
    assert!(text.starts_with("Error:"), "{text}");
    assert!(text.contains("description"), "{text}");
}

#[tokio::test]
async fn activate_skill_refuses_a_model_disabled_skill() {
    let (_guard, _dir) = crate::test_home();
    let skill = crate::config::skills_dir().join("manual");
    std::fs::create_dir_all(&skill).expect("skill dir");
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: manual\ndescription: User only.\ndisable-model-invocation: true\n---\n\nBody.\n",
    )
    .expect("SKILL.md");
    let sessions = store_with("s1");
    let (text, _) = run("manual", None, Some("s1"), &sessions, false).await;
    assert!(text.contains("disable-model-invocation"), "{text}");
    assert!(!text.contains("<skill_content"), "{text}");
}

#[tokio::test]
async fn activate_skill_resolves_a_frontmatter_name() {
    let (_guard, _dir) = crate::test_home();
    let skill = crate::config::skills_dir().join("dir-name");
    std::fs::create_dir_all(&skill).expect("skill dir");
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: front-name\ndescription: Named differently.\n---\n\nBody $ARGUMENTS.\n",
    )
    .expect("SKILL.md");
    let sessions = store_with("s1");
    let (text, _) = run("front-name", Some("x"), Some("s1"), &sessions, false).await;
    assert!(text.contains("Body x."), "{text}");
}

#[tokio::test]
async fn activate_skill_by_frontmatter_name_records_the_directory_name() {
    let (_guard, _dir) = crate::test_home();
    let skill = crate::config::skills_dir().join("dir-name");
    std::fs::create_dir_all(&skill).expect("skill dir");
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: front-name\ndescription: Named differently.\n---\n\nBody $ARGUMENTS.\n",
    )
    .expect("SKILL.md");
    let sessions = store_with("s1");
    let (first, _) = run("front-name", Some("x"), Some("s1"), &sessions, false).await;
    assert!(first.contains("<skill_content"), "{first}");
    let recorded = with_sessions(&sessions, |store| {
        store
            .get("s1")
            .map(|s| s.active_skills.clone())
            .unwrap_or_default()
    });
    assert_eq!(
        recorded.into_iter().collect::<Vec<_>>(),
        vec!["dir-name".to_string()]
    );
    let (second, _) = run("dir-name", Some("x"), Some("s1"), &sessions, false).await;
    assert!(second.contains("already active"), "{second}");
    assert!(!second.contains("<skill_content"), "{second}");
}

// list_skills (phase 07a) --------------------------------------------------

/// Run one `list_skills` call through the same harness as `activate_skill`.
/// `sid` is the calling session; a ghost session's policy narrows the
/// listing. `None` is a caller with no session. `sessions` overrides the
/// store a plain `sid` would build.
async fn run_list_with(
    is_ghost: bool,
    sid: Option<&str>,
    sessions: Option<SessionStore>,
) -> String {
    let sessions = sessions.unwrap_or_else(|| match sid {
        Some(sid) => store_with(sid),
        None => SessionStore::new(),
    });
    let mut out = Vec::new();
    let mut reader = tokio::io::BufReader::new(Cursor::new(Vec::new()));
    let mut client = StreamClient::new(&mut out, &mut reader);
    let outcome = dispatch_skill_call(
        &SkillCall::List {},
        "c1",
        &mut client,
        is_ghost,
        sid,
        &sessions,
    )
    .await
    .expect("dispatch returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    text
}

/// `list_skills` with no session: the chat listing or the no-policy refusal.
async fn run_list(is_ghost: bool) -> String {
    run_list_with(is_ghost, None, None).await
}

/// A temp `HOME` with the three skills the main listing test needs:
/// `tracked` (a lock entry with an `installed` origin and a hash matching
/// its content), `untracked-ignored` (no lock entry, an `allowed-tools`
/// field the readout ignores) and `notready` (a `bins` requirement no host
/// satisfies).
fn home_with_three_skills() -> (crate::TestHomeGuard, tempfile::TempDir) {
    let (guard, dir) = crate::test_home();
    let skills = crate::config::skills_dir();
    let tracked = skills.join("tracked");
    std::fs::create_dir_all(&tracked).expect("skill dir");
    std::fs::write(
        tracked.join("SKILL.md"),
        "---\nname: tracked\ndescription: A tracked skill.\n---\n\nBody.\n",
    )
    .expect("SKILL.md");
    let ((), _d) =
        crate::skills::lock::lock_update(&skills, |file: &mut crate::skills::lock::LockFile| {
            file.skills.insert(
                "tracked".to_string(),
                crate::skills::lock::LockEntry {
                    source: None,
                    commit: None,
                    sha256: None,
                    content_hash: crate::skills::store::content_hash(&tracked),
                    installed_at: "2026-12-09T00:00:00Z".to_string(),
                    origin: crate::skills::lock::Origin::Installed,
                    audit_warnings: Vec::new(),
                },
            );
            Ok::<(), crate::skills::lock::LockError>(())
        })
        .expect("seed lock");

    let untracked = skills.join("untracked-ignored");
    std::fs::create_dir_all(&untracked).expect("skill dir");
    std::fs::write(
        untracked.join("SKILL.md"),
        "---\nname: untracked-ignored\ndescription: Has ignored fields.\nallowed-tools: Bash\n---\n\nBody.\n",
    )
    .expect("SKILL.md");

    let notready = skills.join("notready");
    std::fs::create_dir_all(&notready).expect("skill dir");
    std::fs::write(
        notready.join("SKILL.md"),
        "---\nname: notready\ndescription: Needs a binary.\nmetadata:\n  openclaw:\n    requires:\n      bins: [definitely-not-on-path-xyz]\n---\n\nBody.\n",
    )
    .expect("SKILL.md");
    (guard, dir)
}

#[tokio::test]
async fn list_skills_lists_each_skill_with_status_origin_readiness_and_ignored_fields() {
    let (_guard, _dir) = home_with_three_skills();
    let text = run_list(false).await;
    // `tracked`: lock status, validity, readiness and origin.
    let line = text
        .lines()
        .find(|l| l.starts_with("tracked "))
        .expect("a tracked line");
    assert!(line.contains(" tracked "), "status: {line}");
    assert!(line.contains(" valid "), "validity: {line}");
    assert!(line.contains(" ready "), "readiness: {line}");
    assert!(line.contains(" installed"), "origin: {line}");
    assert!(
        text.contains("description: A tracked skill."),
        "description: {text}"
    );
    // `untracked-ignored`: no lock entry, and its ignored field.
    let line = text
        .lines()
        .find(|l| l.starts_with("untracked-ignored "))
        .expect("an untracked line");
    assert!(line.contains(" untracked "), "status: {line}");
    assert!(
        text.contains("ignored: allowed-tools"),
        "the ignored line: {text}"
    );
    // `notready`: its requirement is not met.
    let line = text
        .lines()
        .find(|l| l.starts_with("notready "))
        .expect("a notready line");
    assert!(
        line.contains("needs: bin: definitely-not-on-path-xyz"),
        "readiness: {line}"
    );
}

#[tokio::test]
async fn list_skills_on_an_empty_store_says_none_installed() {
    let (_guard, _dir) = crate::test_home();
    let text = run_list(false).await;
    assert!(text.contains("No skills are installed"), "{text}");
    assert!(
        text.contains(&crate::config::skills_dir().display().to_string()),
        "the message names the directory: {text}"
    );
}

#[tokio::test]
async fn list_skills_lists_a_missing_skill() {
    let (_guard, _dir) = crate::test_home();
    let skills = crate::config::skills_dir();
    let ((), _d) =
        crate::skills::lock::lock_update(&skills, |file: &mut crate::skills::lock::LockFile| {
            file.skills.insert(
                "gone".to_string(),
                crate::skills::lock::LockEntry {
                    source: None,
                    commit: None,
                    sha256: None,
                    content_hash: "sha256:x".to_string(),
                    installed_at: "2026-12-09T00:00:00Z".to_string(),
                    origin: crate::skills::lock::Origin::Installed,
                    audit_warnings: Vec::new(),
                },
            );
            Ok::<(), crate::skills::lock::LockError>(())
        })
        .expect("seed lock");
    let text = run_list(false).await;
    let line = text
        .lines()
        .find(|l| l.starts_with("gone "))
        .expect("the missing row is listed");
    assert!(line.contains("missing"), "{text}");
    assert!(line.contains("invalid"), "{text}");
}

#[tokio::test]
async fn list_skills_refuses_when_disabled() {
    let (_guard, _dir) = crate::test_home();
    let path = crate::config::etc_dir().join("config.toml");
    std::fs::write(&path, "[skills]\nenabled = false\n").expect("write config.toml");
    let text = run_list(false).await;
    assert!(text.contains("enabled = false"), "{text}");
    assert!(text.starts_with("Error:"), "{text}");
}

#[tokio::test]
async fn list_skills_refuses_a_ghost() {
    let (_guard, _dir, _skill) = home_with_skill();
    let text = run_list(true).await;
    assert!(text.starts_with("Error:"), "{text}");
    assert!(!text.contains("description:"), "{text}");
}

// Phase 10a: skills in a ghost session. ------------------------------------

/// A ghost session under `sid` naming `skills`.
fn ghost_store_with(sid: &str, skills: &[&str]) -> SessionStore {
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert(
            sid.to_string(),
            SessionEntry::new_ghost(
                "skills-rb",
                crate::ipc::GhostConfig {
                    skills: skills.iter().map(|s| s.to_string()).collect(),
                    ..Default::default()
                },
                crate::daemon::GhostTrigger::Interactive,
                Vec::new(),
            ),
        );
    });
    sessions
}

/// A temp HOME with two skills: `probe` and `other`.
fn home_with_two_skills() -> (crate::TestHomeGuard, tempfile::TempDir) {
    let (guard, dir) = crate::test_home();
    for name in ["probe", "other"] {
        let skill = crate::config::skills_dir().join(name);
        std::fs::create_dir_all(&skill).expect("skill dir");
        std::fs::write(
            skill.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: The {name} skill.\n---\n\nBody of {name}.\n"),
        )
        .expect("SKILL.md");
    }
    (guard, dir)
}

#[tokio::test]
async fn activate_skill_in_a_ghost_allows_a_named_skill() {
    let (_guard, _dir) = home_with_two_skills();
    let sessions = ghost_store_with("g1", &["probe"]);
    let (text, frames) = run("probe", None, Some("g1"), &sessions, true).await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(text.contains("<skill_content name=\"probe\">"), "{text}");
    assert!(text.contains("Body of probe."), "{text}");
    with_sessions(&sessions, |store| {
        let session = store.get("g1").expect("the ghost session");
        assert!(
            session.active_skills.contains("probe"),
            "the activation is recorded: {:?}",
            session.active_skills
        );
    });
}

#[tokio::test]
async fn activate_skill_in_a_ghost_refuses_an_unnamed_skill() {
    let (_guard, _dir) = home_with_two_skills();

    // A ghost whose list names another skill: the refusal names it.
    let sessions = ghost_store_with("g1", &["other"]);
    let (text, _frames) = run("probe", None, Some("g1"), &sessions, true).await;
    assert!(text.starts_with("Error:"), "{text}");
    assert!(text.contains("(other)"), "names the allowed set: {text}");
    assert!(text.contains("probe"), "names the refused skill: {text}");
    with_sessions(&sessions, |store| {
        let session = store.get("g1").expect("the ghost session");
        assert!(
            session.active_skills.is_empty(),
            "a refusal has no side effect: {:?}",
            session.active_skills
        );
    });

    // A ghost with an empty list: the refusal names `none`.
    let sessions = ghost_store_with("g2", &[]);
    let (text, _frames) = run("probe", None, Some("g2"), &sessions, true).await;
    assert!(text.starts_with("Error:"), "{text}");
    assert!(text.contains("none"), "an empty list is none: {text}");
    with_sessions(&sessions, |store| {
        let session = store.get("g2").expect("the ghost session");
        assert!(session.active_skills.is_empty(), "no side effect");
    });
}

#[tokio::test]
async fn activate_skill_in_a_sandboxed_ghost_is_not_refused_for_the_sandbox() {
    let (_guard, _dir) = home_with_two_skills();
    // sbx enabled + no ssh_target = a sandboxed ghost (ghost_sandbox_pty).
    // No `sbx` handle exists in unit tests, so put the activation in the
    // already-active state first: the note returns before any `sbx` call
    // and the test stays hermetic — the point is that the phase-10a
    // outright refusal is gone, not that staging ran.
    std::fs::write(
        crate::config::etc_dir().join("config.toml"),
        "[skills]\nenabled = true\n[sandbox]\nenabled = true\n",
    )
    .expect("write config.toml");
    let sessions = ghost_store_with("g1", &["probe"]);
    with_sessions(&sessions, |store| {
        let session = store.get_mut("g1").expect("the ghost session");
        session.active_skills.insert("probe".to_string());
    });

    let (text, _frames) = run("probe", None, Some("g1"), &sessions, true).await;
    assert!(
        text.contains("already active"),
        "the already-active note, not a refusal: {text}"
    );
    assert!(
        !text.contains("skills are not staged into sandboxes yet"),
        "the phase-10a refusal is gone: {text}"
    );
}

#[tokio::test]
async fn activate_skill_in_a_sandboxed_ghost_still_refuses_an_unnamed_skill() {
    let (_guard, _dir) = home_with_two_skills();
    std::fs::write(
        crate::config::etc_dir().join("config.toml"),
        "[skills]\nenabled = true\n[sandbox]\nenabled = true\n",
    )
    .expect("write config.toml");
    // The allow-list refusal runs before anything touches `sbx`.
    let sessions = ghost_store_with("g1", &["other"]);
    let (text, _frames) = run("probe", None, Some("g1"), &sessions, true).await;
    assert!(text.starts_with("Error:"), "{text}");
    assert!(
        !text.contains("sandbox"),
        "the refusal is the allow-list one, not the sandbox: {text}"
    );
    assert!(text.contains("(other)"), "names the allowed set: {text}");
    with_sessions(&sessions, |store| {
        let session = store.get("g1").expect("the ghost session");
        assert!(session.active_skills.is_empty(), "no side effect");
    });
}

#[tokio::test]
async fn list_skills_in_a_sandboxed_ghost_lists_its_skills() {
    let (_guard, _dir) = home_with_two_skills();
    // sbx enabled + no ssh_target = a sandboxed ghost. Listing stages
    // nothing, so it behaves exactly as for an unsandboxed ghost.
    std::fs::write(
        crate::config::etc_dir().join("config.toml"),
        "[skills]\nenabled = true\n[sandbox]\nenabled = true\n",
    )
    .expect("write config.toml");
    let sessions = ghost_store_with("g1", &["other"]);

    let text = run_list_with(true, Some("g1"), Some(sessions.clone())).await;
    assert!(text.contains("other"), "the named skill is listed: {text}");
    assert!(
        !text.contains("name: probe") && !text.contains("probe/"),
        "an unnamed skill is left out: {text}"
    );
    assert!(
        !text.contains("sandbox"),
        "listing is never refused for the sandbox: {text}"
    );
}

#[tokio::test]
async fn list_skills_in_a_ghost_lists_only_its_skills() {
    let (_guard, _dir) = home_with_two_skills();
    let sessions = ghost_store_with("g1", &["other"]);

    let text = run_list_with(true, Some("g1"), Some(sessions.clone())).await;
    assert!(text.contains("other"), "the named skill is listed: {text}");
    assert!(
        !text.contains("name: probe") && !text.contains("probe/"),
        "an unnamed skill is left out: {text}"
    );

    // No named skill: the ghost sees none.
    let sessions = ghost_store_with("g2", &[]);
    let text = run_list_with(true, Some("g2"), Some(sessions)).await;
    assert!(text.contains("may use no skills"), "{text}");
    assert!(!text.contains("probe"), "{text}");
}

/// A stage plan for the ghost run `sid` whose sandbox this daemon already
/// created (so `ensure_ghost_sandbox` returns at once, with no preflight),
/// with the fake `sbx` runner: every argv is recorded and `canned` feeds
/// the runs back. Never a real `sbx`.
fn staged_plan<'a>(
    sid: &str,
    sandboxes: &'a crate::daemon::executor::ghost_sandbox::SandboxState,
) -> (
    StagePlan<'a>,
    std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
    crate::daemon::executor::ghost_sandbox::test_support::CannedRuns,
) {
    let name = crate::daemon::executor::sbx::sandbox_name(
        crate::daemon::executor::sbx::SandboxKind::Ghost,
        sid,
    );
    sandboxes.created.lock().unwrap().insert(name);
    let (runner, argvs, canned) = crate::daemon::executor::ghost_sandbox::test_support::fake();
    let plan = StagePlan {
        session_id: sid.to_string(),
        ghost: None,
        runner,
        sandboxes,
        sandbox_cfg: crate::daemon::executor::ghost_sandbox::test_support::enabled_sbx(),
    };
    (plan, argvs, canned)
}

/// Drive the production `activate` body for `probe` in ghost session `g1`
/// with `plan` as its stage; returns the result text.
async fn activate_staged(sessions: &SessionStore, plan: StagePlan<'_>) -> String {
    let scan = crate::skills::store::scan(&crate::config::skills_dir());
    let mut out = Vec::new();
    let mut reader = tokio::io::BufReader::new(Cursor::new(Vec::new()));
    let mut client = StreamClient::new(&mut out, &mut reader);
    let outcome = activate(
        &scan,
        ActivationRequest {
            lookup_name: "probe",
            display_name: "probe",
            arguments: None,
            id: "c1",
            session_id: Some("g1"),
            stage: Some(plan),
        },
        &mut client,
        sessions,
    )
    .await
    .expect("activate returns Ok");
    match outcome {
        ToolCallOutcome::Result(text) => text,
        other => panic!("expected a result, got {other:?}"),
    }
}

#[tokio::test]
async fn activate_skill_in_a_sandboxed_ghost_names_the_staged_directory() {
    let (_guard, _dir, host_dir) = home_with_skill();
    std::fs::write(
        host_dir.join("SKILL.md"),
        "---\nname: probe\ndescription: A test skill.\n---\n\nRun ${CLAUDE_SKILL_DIR}/scripts/run.sh now.\n",
    )
    .expect("SKILL.md");
    let sessions = ghost_store_with("g1", &["probe"]);
    let sandboxes = default_sandboxes();
    let (plan, argvs, _canned) = staged_plan("g1", &sandboxes);

    let text = activate_staged(&sessions, plan).await;

    // The skill was staged into the run's sandbox …
    let argvs = argvs.lock().unwrap().clone();
    assert!(
        argvs.iter().any(|a| a.iter().any(|x| x == "cp")),
        "the skill's files are copied: {argvs:?}"
    );
    assert!(
        argvs
            .iter()
            .flatten()
            .any(|x| x.ends_with(":/de/skills/probe/scripts/run.sh")),
        "into /de/skills/probe: {argvs:?}"
    );
    // … and the text names the in-VM directory, never the host one.
    assert!(
        text.contains("Run /de/skills/probe/scripts/run.sh now."),
        "${{CLAUDE_SKILL_DIR}} is the in-VM path: {text}"
    );
    assert!(text.contains("Skill directory: /de/skills/probe"), "{text}");
    assert!(text.contains("Readiness not checked"), "{text}");
    let host = host_dir.to_string_lossy().into_owned();
    assert!(!text.contains(&host), "the host path leaks: {text}");
    assert!(
        !text.contains("daemon-host shells"),
        "the daemon-host note is replaced: {text}"
    );
    with_sessions(&sessions, |store| {
        let session = store.get("g1").expect("the ghost session");
        assert!(session.active_skills.contains("probe"), "recorded");
    });
}

#[tokio::test]
async fn activate_skill_in_a_sandboxed_ghost_staging_failure_leaves_no_active_skill() {
    let (_guard, _dir, _host_dir) = home_with_skill();
    let sessions = ghost_store_with("g1", &["probe"]);
    let sandboxes = default_sandboxes();
    let (plan, argvs, canned) = staged_plan("g1", &sandboxes);
    // The first sbx call (the `mkdir -p`) fails.
    canned.lock().unwrap().push(crate::shell::VmRun {
        code: Some(1),
        stdout: String::new(),
        stderr: "mkdir: permission denied".to_string(),
    });

    let text = activate_staged(&sessions, plan).await;

    assert!(
        text.starts_with("Error: skill staging failed for"),
        "{text}"
    );
    assert!(text.contains("permission denied"), "{text}");
    assert!(
        !text.contains("<skill_content"),
        "no activation text: {text}"
    );
    assert_eq!(
        argvs.lock().unwrap().len(),
        1,
        "nothing after the failed call"
    );
    with_sessions(&sessions, |store| {
        let session = store.get("g1").expect("the ghost session");
        assert!(
            session.active_skills.is_empty(),
            "a staging failure records nothing, so a later call retries: {:?}",
            session.active_skills
        );
    });
}
