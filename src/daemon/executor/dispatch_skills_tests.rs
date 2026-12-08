//! Tests for [`super::dispatch_skills`] (M47 phase 03a), against a temp
//! `HOME` from `crate::test_home()` with skills written under its
//! `skills_dir()`.

use super::*;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::session::{SessionEntry, SessionStore};
use std::io::Cursor;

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
    let outcome = dispatch(name, arguments, "c1", &mut client, sid, is_ghost, sessions)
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
