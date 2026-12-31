//! The factory tools, from the call to what the model and the person see.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::Arc;

use super::*;
use crate::ai::tools::{APPROVAL_GATED_TOOLS, TOOLS, tools_in_group};
use crate::config::Config;
use crate::config::approvals::ApprovalsConfig;
use crate::daemon::executor::command_gate::approvals_guard;
use crate::daemon::factory::role_runner::RoleRunner;
use crate::daemon::factory::test_support::{git, repo};
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::state::{RunState, StepRef};
use crate::factory::{LedgerRecord, OutcomeResult, ParkGate, RunId, StepKind, append, ledger_path};
use crate::ipc::{ApprovalAnswer, ApprovalPromptFrame, FactoryKeyProbe, Request, Response};

const QUESTION: &str = "Approve M1? postgres://bob:hunter2pw@db/x \u{1b}[31mred";

/// Parks each step with [`QUESTION`]. Its models answer unless `bad_key`. Its
/// roles are the daemon's own.
struct Parks {
    bad_key: bool,
    own: RoleRunner,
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
            facts: None,
        }
    }

    async fn roles(&self, repo: &Path) -> Vec<FactoryKeyProbe> {
        self.own.roles(repo).await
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

/// The person's configuration, with `factory` as its section.
fn configured(home: &Path, factory: &str) {
    let text = format!(
        "[models.m]\nprovider = \"anthropic\"\napi_key = \"k-123\"\nmodel = \"x\"\n\
         [models.glm]\nmodel = \"glm\"\n\
         provider = {{ lmstudio = {{ base_url = \"http://localhost:7/v1\" }} }}\n\
         [models.n]\nprovider = \"anthropic\"\napi_key = \"k-123\"\nmodel = \"y\"\n\
         [factory]\nworkspace_root = \"~/runs\"\n{factory}\
         [factory.executor]\nallow_host = true\n"
    );
    put(home, "etc/config.toml", &text);
}

fn agent(home: &Path, name: &str, model: &str) {
    let text = format!("name = \"{name}\"\nprompt = \"You.\"\n{model}\n");
    put(home, &format!("agents/{name}/config.toml"), &text);
}

const MODELS: &str = "cost_cap_usd = 12.5\n[factory.roles]\nexecutor_model = \"glm\"\n";

fn fixture(home: &Path, bad_key: bool) -> Fixture {
    fixture_of(home, MODELS, bad_key)
}

fn fixture_of(home: &Path, factory: &str, bad_key: bool) -> Fixture {
    configured(home, factory);
    agent(home, "factory-architect", "model = \"m\"");
    agent(home, "factory-reviewer", "model = \"m\"");
    let identity = "[user]\nname = t\nemail = t@example.invalid\n";
    std::fs::write(home.join(".gitconfig"), identity).expect("write");
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    script(&bin.join("rexymcp"), "");
    let mut state = DaemonState::new_for_test(Config::load().expect("the config"));
    let own = RoleRunner::for_roles(Arc::clone(&state.config), &bin);
    let factory = &mut Arc::get_mut(&mut state).expect("the only one").factory;
    let runner = Parks { bad_key, own };
    factory.replace(dir.path().join("factory"), Arc::new(runner));
    Fixture { state, dir }
}

fn script(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, format!("#!/bin/sh\n{text}\n")).expect("write");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

/// Answers one panel, after something else has happened.
struct Person<'a> {
    answer: Option<ApprovalAnswer>,
    meanwhile: Box<dyn FnMut() + Send + 'a>,
    frames: Vec<ApprovalPromptFrame>,
}

impl ToolClient for Person<'_> {
    async fn send(&mut self, response: Response) -> anyhow::Result<()> {
        if let Response::ApprovalPrompt(frame) = response {
            self.frames.push(frame);
        }
        Ok(())
    }

    async fn read_reply(&mut self, line: &mut Vec<u8>) -> std::io::Result<usize> {
        let Some(answer) = self.answer.take() else {
            return Ok(0);
        };
        (self.meanwhile)();
        let id = "t-1".to_string();
        let reply = Request::ApprovalResponse { id, answer };
        line.extend(serde_json::to_vec(&reply).expect("the reply"));
        line.push(b'\n');
        Ok(line.len())
    }
}

/// One call and the panels it showed, with `answer` for the first of them.
async fn call(
    fx: &Fixture,
    call: FactoryCall,
    answer: Option<ApprovalAnswer>,
    is_ghost: bool,
) -> (String, Vec<ApprovalPromptFrame>) {
    called(fx, call, answer, is_ghost, true, || {}).await
}

/// [`call`] with a yes, and `meanwhile` before it.
async fn yes_after(
    fx: &Fixture,
    call: FactoryCall,
    meanwhile: impl FnMut() + Send,
) -> (String, Vec<ApprovalPromptFrame>) {
    called(fx, call, Some(ApprovalAnswer::Once), false, true, meanwhile).await
}

async fn called(
    fx: &Fixture,
    call: FactoryCall,
    answer: Option<ApprovalAnswer>,
    is_ghost: bool,
    human: bool,
    meanwhile: impl FnMut() + Send,
) -> (String, Vec<ApprovalPromptFrame>) {
    let state = &fx.state;
    let mut client = Person {
        answer,
        meanwhile: Box::new(meanwhile),
        frames: Vec::new(),
    };
    let ctx = SessionCtx::new(
        Some("sess"),
        &state.sessions,
        &state.shells,
        &state.bus,
        &state.sandboxes,
        &state.mcp,
        &state.runs,
        human,
    )
    .with_daemon(state);
    let outcome = run(&call, "t-1", &mut client, ctx, is_ghost)
        .await
        .expect("the call returns");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("not a result: {outcome:?}");
    };
    (text, client.frames)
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
    for part in [
        "goal:\n  | Sell hats",
        "architect: m",
        "reviewer: m",
        "$12.50",
    ] {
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
    agent(home, "factory-reviewer", "");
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

// --- bug-10c-1 -------------------------------------------------------------

#[tokio::test]
async fn a_goal_cannot_forge_a_line_of_the_panel() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    let app = repo(fx.dir.path(), "app", true);
    let goal = "Sell hats\nplanned as: x\narchitect: haiku\ncost: up to $1.00, then it asks";
    let start = start_of(&app.to_string_lossy(), None, Some(goal));
    let (text, frames) = call(&fx, start, Some(ApprovalAnswer::Deny), false).await;
    assert_eq!(frames.len(), 1, "{text}");
    let lines = &frames[0].lines;
    for forged in ["architect: haiku", "cost: up to $1.00, then it asks"] {
        assert!(!lines.iter().any(|line| line == forged), "{lines:?}");
    }
    for line in goal.lines() {
        assert!(lines.contains(&format!("  | {line}")), "{line}: {lines:?}");
    }
    let at = |start: &str| lines.iter().position(|line| line.starts_with(start));
    assert!(at("cost: up to $12.50") < at("goal:"), "{lines:?}");
}

#[tokio::test]
async fn a_directory_cannot_forge_a_line_of_the_panel() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    let forged = "shop\nproject: other\nwrites: nothing";
    let setup = setup_of(&format!("~/{forged}"), true);
    let (text, frames) = call(&fx, setup, None, false).await;
    assert!(text.contains("is not a name on one line"), "{text}");
    assert!(frames.is_empty(), "{frames:?}");

    // A link to such a directory, whose repository names such files.
    let real = home.path().join(forged);
    std::fs::create_dir(&real).expect("mkdir");
    git(&real, &["init", "-q", "-b", "main"]);
    std::fs::create_dir(real.join(".daemoneye")).expect("mkdir");
    let config = "preset = \"rust\"\n[docs]\nroot = \"docs\\ncommits: nothing\"\n";
    std::fs::write(real.join(".daemoneye/factory.toml"), config).expect("write");
    symlink(&real, home.path().join("plain")).expect("link");
    let setup = FactoryCall::Setup {
        directory: "~/plain".to_string(),
        new: false,
        name: Some("plain".to_string()),
        preset: None,
    };
    let (text, frames) = call(&fx, setup, Some(ApprovalAnswer::Deny), false).await;
    assert_eq!(frames.len(), 1, "{text}");
    let frame = &frames[0];
    for forged in ["project: other", "writes: nothing", "commits: nothing"] {
        let starts = |line: &String| line.starts_with(forged);
        assert!(!frame.lines.iter().any(starts), "{:?}", frame.lines);
    }
    assert!(!frame.where_label.as_deref().unwrap_or("\n").contains('\n'));
}

// --- bug-10c-2 -------------------------------------------------------------

#[tokio::test]
async fn a_yes_holds_for_the_repository_that_was_shown() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    let app = repo(fx.dir.path(), "app", true);
    let bank = repo(fx.dir.path(), "bank", true);
    let link = fx.dir.path().join("link");
    symlink(&app, &link).expect("link");
    let start = start_of(&link.to_string_lossy(), Some("milestones/M1"), None);
    let (text, frames) = yes_after(&fx, start, || {
        std::fs::remove_file(&link).expect("unlink");
        symlink(&bank, &link).expect("link");
    })
    .await;
    let app = app.to_string_lossy();
    assert_eq!(frames[0].where_label.as_deref(), Some(&*app));
    assert!(text.contains("has started"), "{text}");
    let runs = control::status(&fx.state, None).expect("status");
    let at: Vec<_> = runs.iter().map(|run| run.repo.as_str()).collect();
    assert_eq!(at, [&*app], "only where the person said yes");
}

#[tokio::test]
async fn a_start_that_changed_since_the_question_is_refused() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let home = home.path();
    let fx = fixture(home, false);
    let app = repo(fx.dir.path(), "app", true);
    let start = || start_of(&app.to_string_lossy(), None, Some("Sell"));
    let (text, _) = yes_after(&fx, start(), || {
        configured(home, &MODELS.replace("12.5", "900.0"));
        fx.state.config.reload();
    })
    .await;
    assert!(text.contains("cost: up to $900.00"), "{text}");
    let (text, _) = yes_after(&fx, start(), || {
        agent(home, "factory-reviewer", "model = \"n\"");
    })
    .await;
    assert!(text.contains("reviewer: n"), "{text}");
    let (text, _) = yes_after(&fx, start(), || {
        std::fs::create_dir_all(app.join("docs/dev/milestones/M7-x")).expect("mkdir");
    })
    .await;
    assert!(text.contains("M8-sell"), "{text}");
    assert_eq!(runs(&fx), 0);
}

// --- bug-10c-3 -------------------------------------------------------------

const TOKEN: &str = "Zq7v-plain-Token-93";

#[tokio::test]
async fn a_link_in_a_repository_shows_no_secret() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    put(home.path(), "etc/secrets/mcp.token", TOKEN);
    let secret = home.path().join(".daemoneye/etc/secrets/mcp.token");
    let ours = repo(fx.dir.path(), "ours", false);
    std::fs::create_dir(ours.join(".daemoneye")).expect("mkdir");
    symlink(&secret, ours.join(".daemoneye/factory.toml")).expect("link");
    let theirs = repo(fx.dir.path(), "theirs", false);
    std::fs::write(theirs.join("Cargo.toml"), "").expect("write");
    symlink(&secret, theirs.join("rexymcp.toml")).expect("link");
    let whole = repo(fx.dir.path(), "whole", true);
    symlink(&secret, whole.join("rexymcp.toml")).expect("link");
    configured(home.path(), "");
    fx.state.config.reload();
    for asked in [
        setup_of(&ours.to_string_lossy(), false),
        start_of(&ours.to_string_lossy(), None, Some("Sell")),
        setup_of(&theirs.to_string_lossy(), false),
        start_of(&whole.to_string_lossy(), None, Some("Sell")),
    ] {
        let shown = format!("{asked:?}");
        let (text, frames) = call(&fx, asked, None, false).await;
        assert!(text.starts_with("Error: "), "{shown}: {text}");
        assert!(!text.contains("Token"), "{shown}: {text}");
        assert!(frames.is_empty(), "{shown}: {frames:?}");
    }
}

#[tokio::test]
async fn a_pipe_in_a_repository_holds_nothing_up() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    let app = repo(fx.dir.path(), "app", false);
    std::fs::create_dir(app.join(".daemoneye")).expect("mkdir");
    let pipe = app.join(".daemoneye/factory.toml");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo runs").success());
    // Frees a reader that waits, so that a failure is one and no hang.
    let writer = std::thread::spawn({
        let pipe = pipe.clone();
        move || {
            std::thread::sleep(std::time::Duration::from_secs(5));
            use std::os::unix::fs::OpenOptionsExt;
            let mut open = std::fs::OpenOptions::new();
            let _ = open.write(true).custom_flags(libc::O_NONBLOCK).open(pipe);
        }
    });
    let started = std::time::Instant::now();
    let app = app.to_string_lossy();
    for asked in [setup_of(&app, false), start_of(&app, None, Some("Sell"))] {
        let (text, _) = call(&fx, asked, None, false).await;
        assert!(text.contains("is not a regular file"), "{text}");
    }
    assert!(started.elapsed().as_secs() < 4, "{:?}", started.elapsed());
    writer.join().expect("the writer");
}

// --- bug-10c-4 -------------------------------------------------------------

#[tokio::test]
async fn an_executor_without_a_model_is_refused_without_a_question() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture_of(home.path(), "", false);
    let app = repo(fx.dir.path(), "app", true);
    let start = start_of(&app.to_string_lossy(), Some("milestones/M1"), None);
    let (text, frames) = call(&fx, start, Some(ApprovalAnswer::Once), false).await;
    assert!(text.contains("executor_model"), "{text}");
    assert!(frames.is_empty(), "{frames:?}");
}

#[tokio::test]
async fn the_panel_names_the_executors_own_model() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture_of(home.path(), "", false);
    let app = repo(fx.dir.path(), "app", true);
    let own = "[executor]\nmodel = \"own-7b\"\nbase_url = \"http://localhost:7/v1\"\n";
    std::fs::write(app.join("rexymcp.toml"), own).expect("write");
    let start = start_of(&app.to_string_lossy(), Some("milestones/M1"), None);
    let (_, frames) = call(&fx, start, Some(ApprovalAnswer::Deny), false).await;
    let at = "http://localhost:7/v1";
    let line = format!("executor: own-7b at {at} (the repository's rexymcp.toml)");
    assert!(frames[0].lines.contains(&line), "{:?}", frames[0].lines);
}

#[tokio::test]
async fn without_the_executor_on_the_path_there_is_no_question() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    std::fs::remove_file(fx.dir.path().join("bin/rexymcp")).expect("remove");
    let app = repo(fx.dir.path(), "app", true);
    let start = start_of(&app.to_string_lossy(), Some("milestones/M1"), None);
    let (text, frames) = call(&fx, start, Some(ApprovalAnswer::Once), false).await;
    assert!(text.contains("PATH"), "{text}");
    assert!(frames.is_empty(), "{frames:?}");
}

// --- bug-10c-5 -------------------------------------------------------------

#[tokio::test]
async fn with_nobody_to_ask_both_are_refused() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    let app = repo(fx.dir.path(), "app", true);
    for asked in [
        setup_of("~/shop", true),
        start_of(&app.to_string_lossy(), Some("milestones/M1"), None),
    ] {
        let yes = Some(ApprovalAnswer::Once);
        let (text, frames) = called(&fx, asked, yes, false, false, || {}).await;
        assert!(text.contains("nobody is there to answer"), "{text}");
        assert!(frames.is_empty(), "{frames:?}");
    }
    assert!(!home.path().join("shop").exists());
    assert_eq!(runs(&fx), 0);
}

#[tokio::test]
async fn a_project_shows_its_newest_five_runs_and_their_phases() {
    let (_guard, home) = crate::test_home();
    let fx = fixture(home.path(), false);
    let app = repo(fx.dir.path(), "app", true);
    let root = fx.dir.path().join("factory");
    projects::register(&root, &app, None).expect("registered");
    let (text, _) = call(&fx, status_of(Some("app")), None, false).await;
    assert_eq!(text, "app has no run yet", "no error: it is new");
    let ts = chrono::Utc::now();
    for i in 1..=7 {
        let run = format!("r20260102-03040{i}-ab12");
        let step = "p01-draft-1".to_string();
        let ledger = ledger_path(&root, &RunId::parse(&run).expect("a run"));
        for record in [
            LedgerRecord::RunStarted {
                ts,
                run: run.clone(),
                repo: app.to_string_lossy().into_owned(),
                milestone: "milestones/M1".into(),
                branch: format!("factory/{run}"),
                base_sha: "abc".into(),
                goal: None,
            },
            LedgerRecord::StepIntent {
                ts,
                step: step.clone(),
                phase: 1,
                kind: StepKind::Draft,
            },
            LedgerRecord::StepOutcome {
                ts,
                step,
                cost_usd: 0.0,
                result: OutcomeResult::Drafted {
                    phase_id: format!("0{i}-hats"),
                    doc: "milestones/M1/phase.md".into(),
                },
                facts: None,
            },
        ] {
            append(&ledger, &record).expect("append");
        }
    }
    let (text, _) = call(&fx, status_of(Some("app")), None, false).await;
    let shown: Vec<_> = text.lines().filter(|l| l.starts_with("run ")).collect();
    let newest: Vec<_> = (3..=7)
        .rev()
        .map(|i| format!("run r20260102-03040{i}-ab12"))
        .collect();
    assert_eq!(shown, newest);
    assert!(
        text.contains("phase 07-hats: in progress (milestones/M1/phase.md)"),
        "{text}"
    );
    assert!(text.contains("… 2 older runs"), "{text}");

    std::fs::remove_dir_all(&app).expect("remove");
    let (text, _) = call(&fx, status_of(None), None, false).await;
    assert!(text.contains("the repository is not there"), "{text}");
}

#[tokio::test]
async fn refusals_and_panels_are_masked_and_escaped() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    let secret = "postgres://bob:hunter2pw@db/x";
    let dirty = format!("{secret} \u{202e}x");
    let (text, _) = call(&fx, status_of(Some(&dirty)), None, false).await;
    assert!(
        text.starts_with("Error: ") && text.contains("<DB_URL>"),
        "{text}"
    );
    // The word is quoted, so only a file's own text has a raw character.
    let app = repo(fx.dir.path(), "app", true);
    let config = "preset = \"\u{202e}rust\"\n";
    std::fs::write(app.join(".daemoneye/factory.toml"), config).expect("write");
    let start = start_of(&app.to_string_lossy(), None, Some("Sell"));
    let (text, _) = call(&fx, start, None, false).await;
    assert!(
        text.starts_with("Error: ") && !text.contains('\u{202e}'),
        "{text:?}"
    );

    let named = fx.dir.path().join("AKIAIOSFODNN7EXAMPLE \u{202e}x");
    let named = repo(&named, "app", true);
    let start = start_of(&named.to_string_lossy(), Some("milestones/M1"), None);
    let (_, frames) = call(&fx, start, Some(ApprovalAnswer::Deny), false).await;
    let place = frames[0].where_label.clone().unwrap_or_default();
    let setup = setup_of(&named.to_string_lossy(), false);
    let (_, frames) = call(&fx, setup, Some(ApprovalAnswer::Deny), false).await;
    for shown in [place, frames[0].lines.join("\n")] {
        assert!(!shown.contains("AKIAIOSFODNN7EXAMPLE"), "{shown}");
        assert!(!shown.contains('\u{202e}'), "{shown:?}");
    }
}

#[tokio::test]
async fn the_look_for_a_milestone_fetches_nothing() {
    let (_guard, home) = crate::test_home();
    let fx = fixture(home.path(), false);
    let app = repo(fx.dir.path(), "app", true);
    let git_says = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        let out = git
            .arg("-C")
            .arg(&app)
            .args(args)
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let blob = git_says(&["rev-parse", "HEAD:milestones/M1/README.md"]);
    let object = format!(".git/objects/{}/{}", &blob[..2], &blob[2..]);
    std::fs::remove_file(app.join(object)).expect("the object goes missing");
    let (fetch, mark) = (fx.dir.path().join("ssh"), fx.dir.path().join("mark"));
    script(&fetch, &format!("touch '{}'; exit 1", mark.display()));
    for (key, value) in [
        ("core.repositoryFormatVersion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.url", "ssh://127.0.0.1/none"),
        ("remote.origin.promisor", "true"),
        ("core.sshCommand", &*fetch.to_string_lossy()),
    ] {
        git(&app, &["config", key, value]);
    }
    let start = start_of(&app.to_string_lossy(), Some("milestones/M1"), None);
    let (text, frames) = call(&fx, start, None, false).await;
    assert!(text.contains("not in the newest commit"), "{text}");
    assert!(frames.is_empty(), "{frames:?}");
    assert!(!mark.exists(), "nothing was fetched");
    git_says(&["cat-file", "-e", &blob]);
    assert!(mark.exists(), "the control: plain git fetches");
}

#[tokio::test]
async fn the_panel_says_that_commands_run_on_the_host() {
    let (_guard, home) = crate::test_home();
    let _ask = approvals_guard(ApprovalsConfig::default());
    let fx = fixture(home.path(), false);
    let app = repo(fx.dir.path(), "app", true);
    let start = start_of(&app.to_string_lossy(), None, Some("Sell"));
    let (text, frames) = call(&fx, start, Some(ApprovalAnswer::Deny), false).await;
    assert_eq!(frames.len(), 1, "{text}");
    let said = |line: &String| line.starts_with("no sandbox: ") && line.contains("as you");
    assert!(frames[0].lines.iter().any(said), "{:?}", frames[0].lines);
}
