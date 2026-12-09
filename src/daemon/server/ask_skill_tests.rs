//! Tests for the daemon's `/skill` path: `resolve_ask_skill` called directly,
//! with the fixture skill under the test HOME. No model is involved; a
//! refusal must leave the session's turn count and `active_skills` unchanged.

use super::*;
use crate::skills::readout::read_out;
use crate::skills::store::{LockStatus, Scan};

/// A temp `HOME` with one installed skill `probe`, its body substituting
/// `$ARGUMENTS`, plus a `manual` skill the model must not invoke and a
/// `model-only` skill the user cannot.
fn home_with_skills() -> (crate::TestHomeGuard, tempfile::TempDir) {
    let (guard, _home) = crate::test_home();
    let skills = crate::config::skills_dir();
    for (name, front, body) in [
        (
            "probe",
            "name: probe\ndescription: A test skill.\n",
            "\nSay $ARGUMENTS loudly.\n",
        ),
        (
            "manual",
            "name: manual\ndescription: User only.\ndisable-model-invocation: true\n",
            "\nBody.\n",
        ),
        (
            "model-only",
            "name: model-only\ndescription: Model only.\nuser-invocable: false\n",
            "\nBody.\n",
        ),
        ("broken", "name: broken\n", "\nno description\n"),
    ] {
        let skill_dir = skills.join(name);
        std::fs::create_dir_all(&skill_dir).expect("skill dir");
        std::fs::write(skill_dir.join("SKILL.md"), format!("---\n{front}---{body}"))
            .expect("SKILL.md");
    }
    let _ = skills;
    (guard, _home)
}

fn store_with(sid: &str) -> SessionStore {
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert(sid.to_string(), SessionEntry::new_interactive());
    });
    sessions
}

fn invocation(name: &str, arguments: &str) -> crate::ipc::SkillInvocation {
    crate::ipc::SkillInvocation {
        name: name.to_string(),
        arguments: arguments.to_string(),
    }
}

/// The session snapshot a refusal test compares against: turn count and
/// active skills.
fn snapshot(sessions: &SessionStore, sid: &str) -> (usize, Vec<String>) {
    with_sessions(sessions, |store| match store.get(sid) {
        Some(entry) => (
            entry.history.turn_count,
            entry.active_skills.iter().cloned().collect(),
        ),
        None => (usize::MAX, Vec::new()),
    })
}

fn refusal(name: &str, sessions: &SessionStore, sid: &str) {
    let before = snapshot(sessions, sid);
    let outcome = resolve_ask_skill(&invocation(name, ""), "/skill {name}", Some(sid), sessions);
    let AskSkillOutcome::Refusal(reason) = outcome else {
        panic!("expected a refusal for {name}");
    };
    assert!(!reason.is_empty(), "the refusal names its reason");
    assert_eq!(
        snapshot(sessions, sid),
        before,
        "a refusal leaves the session unchanged"
    );
}

#[test]
fn ask_with_skill_refuses_a_model_only_skill() {
    let (_guard, _home) = home_with_skills();
    let sessions = store_with("s1");
    refusal("model-only", &sessions, "s1");
}

#[test]
fn ask_with_skill_refuses_an_unknown_name() {
    let (_guard, _home) = home_with_skills();
    let sessions = store_with("s1");
    let outcome = resolve_ask_skill(
        &invocation("nosuch", ""),
        "/skill nosuch",
        Some("s1"),
        &sessions,
    );
    let AskSkillOutcome::Refusal(reason) = outcome else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("no skill named \"nosuch\""), "{reason}");
    assert!(
        reason.contains("probe"),
        "lists the installed ones: {reason}"
    );
}

#[test]
fn ask_with_skill_refuses_an_invalid_skill() {
    let (_guard, _home) = home_with_skills();
    let sessions = store_with("s1");
    let outcome = resolve_ask_skill(
        &invocation("broken", ""),
        "/skill broken",
        Some("s1"),
        &sessions,
    );
    let AskSkillOutcome::Refusal(reason) = outcome else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("invalid"), "{reason}");
    assert!(reason.contains("description"), "{reason}");
}

#[test]
fn ask_with_skill_refuses_when_disabled() {
    let (_guard, _home) = home_with_skills();
    crate::config::Config::ensure_dirs().ok();
    let path = crate::config::etc_dir().join("config.toml");
    std::fs::write(&path, "[skills]\nenabled = false\n").expect("write config.toml");
    let sessions = store_with("s1");
    let outcome = resolve_ask_skill(
        &invocation("probe", ""),
        "/skill probe",
        Some("s1"),
        &sessions,
    );
    let AskSkillOutcome::Refusal(reason) = outcome else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("enabled = false"), "{reason}");
}

#[test]
fn ask_with_skill_refuses_a_ghost_session() {
    let (_guard, _home) = home_with_skills();
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert(
            "g1".to_string(),
            SessionEntry::new_ghost(
                "rb",
                crate::ipc::GhostConfig::default(),
                crate::daemon::session::GhostTrigger::Webhook,
                Vec::new(),
            ),
        );
    });
    let outcome = resolve_ask_skill(
        &invocation("probe", ""),
        "/skill probe",
        Some("g1"),
        &sessions,
    );
    let AskSkillOutcome::Refusal(reason) = outcome else {
        panic!("expected a refusal");
    };
    assert!(reason.contains("Ghost Shell"), "{reason}");
}

#[test]
fn ask_with_skill_injects_the_activation_text() {
    let (_guard, _home) = home_with_skills();
    let sessions = store_with("s1");
    let outcome = resolve_ask_skill(
        &invocation("probe", "hello"),
        "/skill probe hello",
        Some("s1"),
        &sessions,
    );
    let AskSkillOutcome::Injected(text) = outcome else {
        panic!("expected the activation text");
    };
    assert!(text.contains("<skill_content name=\"probe\">"), "{text}");
    assert!(text.contains("Say hello loudly."), "{text}");
    assert!(text.contains("The user ran /skill probe hello."), "{text}");
}

#[test]
fn ask_with_skill_runs_a_user_only_skill() {
    let (_guard, _home) = home_with_skills();
    let sessions = store_with("s1");
    let outcome = resolve_ask_skill(
        &invocation("manual", ""),
        "/skill manual",
        Some("s1"),
        &sessions,
    );
    let AskSkillOutcome::Injected(text) = outcome else {
        panic!("disable-model-invocation is not a refusal on the user path");
    };
    assert!(text.contains("<skill_content name=\"manual\">"), "{text}");
    assert!(
        !text.contains("already active"),
        "the already-active note is the model path's rule only: {text}"
    );
}

#[test]
fn ask_with_skill_records_the_active_skill() {
    let (_guard, _home) = home_with_skills();
    let sessions = store_with("s1");
    let before = snapshot(&sessions, "s1");
    let outcome = resolve_ask_skill(
        &invocation("probe", ""),
        "/skill probe",
        Some("s1"),
        &sessions,
    );
    assert!(matches!(outcome, AskSkillOutcome::Injected(_)));
    let (_, skills) = snapshot(&sessions, "s1");
    assert_eq!(
        skills,
        vec!["probe".to_string()],
        "recorded by directory name"
    );
    // The resolution itself adds no turn: the turn is the caller's.
    assert_eq!(snapshot(&sessions, "s1").0, before.0, "no turn counted");
}

#[test]
fn a_skill_already_active_is_injected_again() {
    let (_guard, _home) = home_with_skills();
    let sessions = store_with("s1");
    let first = resolve_ask_skill(
        &invocation("probe", ""),
        "/skill probe",
        Some("s1"),
        &sessions,
    );
    assert!(matches!(first, AskSkillOutcome::Injected(_)));
    let second = resolve_ask_skill(
        &invocation("probe", "more"),
        "/skill probe more",
        Some("s1"),
        &sessions,
    );
    let AskSkillOutcome::Injected(text) = second else {
        panic!("the user asked; the turn runs again");
    };
    assert!(text.contains("Say more loudly."), "{text}");
}

/// The builder over a hand-built scan, so the no-scan branches stay covered
/// without a `HOME`.
#[test]
fn resolve_over_an_empty_store_refuses_with_none_installed() {
    let scan = Scan {
        entries: Vec::new(),
        lock_diagnostics: Vec::new(),
        missing: Vec::new(),
    };
    let activation = crate::skills::activation::build(&scan, "x", "", None);
    assert!(matches!(
        activation,
        crate::skills::activation::Activation::UnknownName(_)
    ));
}

/// A readout sanity check the fixture relies on: `user-invocable: false`
/// reads back as `user_invocable == false`.
#[test]
fn the_fixture_readout_marks_model_only() {
    let skill = read_out(
        &serde_json::json!({"name": "m", "description": "d", "user-invocable": false})
            .as_object()
            .expect("object")
            .clone(),
        "Body.",
        "m",
    );
    assert!(!skill.user_invocable);
    assert_eq!(
        LockStatus::Untracked.render(),
        "untracked",
        "the scan status type is the one the fixture uses"
    );
}
