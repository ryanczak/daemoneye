//! The factory tools, from the call to what the model and the person see.

use std::io::Cursor;
use std::sync::Arc;

use super::*;
use crate::ai::tools::{APPROVAL_GATED_TOOLS, TOOLS, tools_in_group};
use crate::config::Config;
use crate::config::approvals::ApprovalsConfig;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::executor::command_gate::approvals_guard;
use crate::daemon::factory::test_support::repo;
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::state::{RunState, StepRef};
use crate::factory::{OutcomeResult, ParkGate};
use crate::ipc::{ApprovalAnswer, ApprovalPromptFrame, FactoryKeyProbe, Request, Response};

const QUESTION: &str = "Approve M1? postgres://bob:hunter2pw@db/x \u{1b}[31mred";

/// Parks each step with [`QUESTION`]. Its models answer unless `bad_key`.
struct Parks {
    bad_key: bool,
}

#[async_trait::async_trait]
impl StepRunner for Parks {
    async fn run(&self, _: &RunState, _: &StepRef, _: Option<&str>) -> StepReport {
        StepReport {
            cost_usd: 1.5,
            result: OutcomeResult::Park {
                gate: ParkGate::Infra,
                detail: QUESTION.to_string(),
            },
        }
    }

    async fn probe(&self, _: Option<&Path>) -> Vec<FactoryKeyProbe> {
        vec![FactoryKeyProbe {
            role: "reviewer".into(),
            model: "m".into(),
            error: self.bad_key.then(|| "401 no such key".to_string()),
        }]
    }
}

struct Fixture {
    state: Arc<DaemonState>,
    dir: tempfile::TempDir,
}

fn put(home: &Path, path: &str, text: &str) {
    let path = home.join(".daemoneye").join(path);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, text).expect("write");
}

fn fixture(home: &Path, bad_key: bool) -> Fixture {
    put(
        home,
        "etc/config.toml",
        "[models.m]\nprovider = \"anthropic\"\napi_key = \"k-123\"\nmodel = \"x\"\n\
         [factory]\ncost_cap_usd = 12.5\n",
    );
    for name in ["factory-architect", "factory-reviewer"] {
        put(
            home,
            &format!("agents/{name}/config.toml"),
            &format!("name = \"{name}\"\nprompt = \"You.\"\nmodel = \"m\"\n"),
        );
    }
    let identity = "[user]\nname = t\nemail = t@example.invalid\n";
    std::fs::write(home.join(".gitconfig"), identity).expect("write");
    let dir = tempfile::tempdir().expect("tempdir");
    let mut config = Config::default();
    config.factory.workspace_root = dir.path().join("runs").to_string_lossy().into_owned();
    let mut state = DaemonState::new_for_test(config);
    let factory = &mut Arc::get_mut(&mut state).expect("the only one").factory;
    factory.replace(dir.path().join("factory"), Arc::new(Parks { bad_key }));
    Fixture { state, dir }
}

/// One call and the panels it showed, with `answer` for the first of them.
async fn call(
    fx: &Fixture,
    call: FactoryCall,
    answer: Option<ApprovalAnswer>,
    is_ghost: bool,
) -> (String, Vec<ApprovalPromptFrame>) {
    let state = &fx.state;
    let reply = answer.map_or_else(String::new, |answer| {
        let id = "t-1".to_string();
        let reply = Request::ApprovalResponse { id, answer };
        serde_json::to_string(&reply).expect("the reply") + "\n"
    });
    let mut tx = Cursor::new(Vec::new());
    let mut rx = tokio::io::BufReader::new(Cursor::new(reply.into_bytes()));
    let mut client = StreamClient::new(&mut tx, &mut rx);
    let ctx = SessionCtx::new(
        Some("sess"),
        &state.sessions,
        &state.shells,
        &state.bus,
        &state.sandboxes,
        &state.mcp,
        &state.runs,
        true,
    )
    .with_daemon(state);
    let outcome = run(&call, "t-1", &mut client, ctx, is_ghost)
        .await
        .expect("the call returns");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("not a result: {outcome:?}");
    };
    let frames = String::from_utf8_lossy(tx.get_ref())
        .lines()
        .filter_map(|line| match serde_json::from_str(line) {
            Ok(Response::ApprovalPrompt(frame)) => Some(frame),
            _ => None,
        })
        .collect();
    (text, frames)
}

fn setup_of(directory: &str, new: bool) -> FactoryCall {
    FactoryCall::Setup {
        directory: directory.to_string(),
        new,
        name: None,
        preset: None,
    }
}

fn start_of(project: &str, milestone: Option<&str>, goal: Option<&str>) -> FactoryCall {
    FactoryCall::Start {
        project: project.to_string(),
        milestone: milestone.map(str::to_string),
        goal: goal.map(str::to_string),
    }
}

fn status_of(project: Option<&str>) -> FactoryCall {
    FactoryCall::Status {
        project: project.map(str::to_string),
    }
}

fn runs(fx: &Fixture) -> usize {
    control::status(&fx.state, None).expect("status").len()
}

#[tokio::test]
async fn a_chat_goes_from_a_request_to_a_parked_run() {
    let (_guard, home) = crate::test_home();
    let home = home.path();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home, false);
    let (text, _) = call(&fx, status_of(None), None, false).await;
    assert!(text.contains("no factory projects"), "{text}");

    let yes = || Some(ApprovalAnswer::Once);
    let (text, frames) = call(&fx, setup_of("~/shop", true), yes(), false).await;
    assert!(text.contains("The project shop is ready"), "{text}");
    let [frame] = frames.as_slice() else {
        panic!("one question: {frames:?}");
    };
    assert_eq!(
        (frame.gate.as_str(), &frame.session_offer),
        ("factory", &None)
    );
    let shown = frame.lines.join("\n");
    assert!(shown.contains("new repository: "), "{shown}");
    assert!(shown.contains("cargo test"), "the gates are shown: {shown}");
    assert!(home.join("shop/.daemoneye/factory.toml").is_file());

    // The second time there is nothing to ask about.
    let (text, frames) = call(&fx, setup_of("~/shop", false), None, false).await;
    assert!(text.contains("is set up already"), "{text}");
    assert!(frames.is_empty(), "{frames:?}");

    let start = start_of("shop", None, Some("Sell hats"));
    let (text, frames) = call(&fx, start, yes(), false).await;
    assert!(text.contains("has started"), "{text}");
    let [frame] = frames.as_slice() else {
        panic!("one question: {frames:?}");
    };
    assert_eq!(
        (frame.gate.as_str(), &frame.session_offer),
        ("factory", &None)
    );
    let shown = frame.lines.join("\n");
    for part in ["goal: Sell hats", "architect: m", "reviewer: m", "$12.50"] {
        assert!(shown.contains(part), "no {part:?}: {shown}");
    }

    for _ in 0..250 {
        if fx.state.factory.live_count() == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (text, frames) = call(&fx, status_of(Some("shop")), None, false).await;
    assert!(frames.is_empty(), "reading asks nothing");
    for part in ["Approve M1?", "waits at the gate infra", "$1.50"] {
        assert!(text.contains(part), "no {part:?}: {text}");
    }
    assert!(text.contains("/factory answer shop approve|reject|stop"));
    assert!(
        !text.contains("hunter2pw"),
        "the password is masked: {text}"
    );
    assert!(!text.contains('\u{1b}'), "no raw escape: {text:?}");
    let (text, _) = call(&fx, status_of(None), None, false).await;
    assert!(text.contains("shop — "), "{text}");
    assert!(text.contains("Only the user can answer"), "{text}");
}

#[tokio::test]
async fn a_no_changes_nothing() {
    let (_guard, home) = crate::test_home();
    let home = home.path();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home, false);
    let app = repo(fx.dir.path(), "app", true);
    let app = app.to_string_lossy();
    for asked in [
        setup_of("~/shop", true),
        start_of(&app, Some("milestones/M1"), None),
    ] {
        let (text, frames) = call(&fx, asked, Some(ApprovalAnswer::Deny), false).await;
        assert_eq!(frames.len(), 1, "{text}");
    }
    assert!(!home.join("shop").exists());
    assert_eq!(runs(&fx), 0);
    assert!(!fx.dir.path().join("factory").exists(), "no project either");
}

#[tokio::test]
async fn what_cannot_be_done_is_refused_without_a_question() {
    let (_guard, home) = crate::test_home();
    let home = home.path();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home, false);
    let app = repo(fx.dir.path(), "app", true);
    let app = app.to_string_lossy();
    for (asked, why) in [
        (setup_of("shop", true), "is relative"),
        (setup_of("~/.daemoneye/shop", true), "own directory"),
        (setup_of("~/nowhere", false), "cannot resolve"),
        (start_of(&app, None, None), "a milestone or a goal"),
        (start_of(&app, Some("M1"), Some("Sell")), "not both"),
        (start_of(&app, Some("M9"), None), "M9"),
        (
            start_of("shop", None, Some("Sell")),
            "neither a factory project",
        ),
        (status_of(Some("shop")), "no factory run or project"),
    ] {
        let shown = format!("{asked:?}");
        let (text, frames) = call(&fx, asked, Some(ApprovalAnswer::Once), false).await;
        assert!(
            text.starts_with("Error: ") && text.contains(why),
            "{shown}: {text}"
        );
        assert!(frames.is_empty(), "{shown}: {frames:?}");
    }
    // A role with no model is found before the person is asked, too.
    put(
        home,
        "agents/factory-reviewer/config.toml",
        "name = \"factory-reviewer\"\nprompt = \"You.\"\n",
    );
    let start = start_of(&app, Some("milestones/M1"), None);
    let (text, frames) = call(&fx, start, Some(ApprovalAnswer::Once), false).await;
    assert!(text.contains("the reviewer has no usable model"), "{text}");
    assert!(frames.is_empty(), "{frames:?}");
    assert_eq!(runs(&fx), 0);
}

#[tokio::test]
async fn a_key_that_fails_starts_nothing() {
    let (_guard, home) = crate::test_home();
    let home = home.path();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home, true);
    let app = repo(fx.dir.path(), "app", true);
    let start = start_of(&app.to_string_lossy(), Some("milestones/M1"), None);
    let (text, frames) = call(&fx, start, Some(ApprovalAnswer::Once), false).await;
    assert_eq!(frames.len(), 1);
    assert!(
        text.starts_with("Error: ") && text.contains("401"),
        "{text}"
    );
    assert_eq!(runs(&fx), 0);
}

#[tokio::test]
async fn a_ghost_reads_and_changes_nothing() {
    let (_guard, home) = crate::test_home();
    let home = home.path();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home, false);
    let app = repo(fx.dir.path(), "app", true);
    let app = app.to_string_lossy();
    for asked in [
        setup_of("~/shop", true),
        start_of(&app, Some("milestones/M1"), None),
    ] {
        let (text, frames) = call(&fx, asked, Some(ApprovalAnswer::Once), true).await;
        assert!(text.contains("not available to a Ghost Shell"), "{text}");
        assert!(frames.is_empty(), "{frames:?}");
    }
    assert!(!home.join("shop").exists());
    assert_eq!(runs(&fx), 0);
    let (text, _) = call(&fx, status_of(None), None, true).await;
    assert!(text.contains("no factory projects"), "{text}");
}

#[test]
fn no_tool_answers_for_the_person() {
    assert_eq!(
        tools_in_group("factory"),
        ["factory_status", "factory_setup", "factory_start"]
    );
    let named = TOOLS.iter().filter(|t| t.name.contains("factory"));
    assert_eq!(named.count(), 3, "none outside the group");
    for name in ["factory_setup", "factory_start"] {
        assert!(APPROVAL_GATED_TOOLS.contains(&name), "{name}");
    }
}
