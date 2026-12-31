//! The factory requests, through their handler.

use std::sync::Mutex;

use super::*;
use crate::config::Config;
use crate::daemon::factory::test_support::repo;
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::state::{RunState, StepRef};
use crate::ipc::FactoryKeyProbe;
use std::path::Path;

/// Its reviewer's model refuses. It keeps the repositories it was asked about.
#[derive(Default)]
struct BadKey(Mutex<Vec<Option<std::path::PathBuf>>>);

#[async_trait::async_trait]
impl StepRunner for BadKey {
    async fn run(&self, _: &RunState, _: &StepRef, _: Option<&str>) -> StepReport {
        std::future::pending().await
    }

    async fn probe(&self, repo: Option<&Path>) -> Vec<FactoryKeyProbe> {
        let asked = repo.map(Path::to_path_buf);
        self.0.lock().expect("asked").push(asked);
        vec![FactoryKeyProbe {
            role: "reviewer".into(),
            model: "openai".into(),
            error: Some("401 no such key".into()),
        }]
    }
}

struct Fixture {
    state: Arc<DaemonState>,
    runner: Arc<BadKey>,
    dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut config = Config::default();
    config.factory.executor.allow_host = true;
    config.factory.workspace_root = dir.path().join("runs").to_string_lossy().into_owned();
    let mut state = DaemonState::new_for_test(config);
    let runner = Arc::new(BadKey::default());
    let factory = &mut Arc::get_mut(&mut state).expect("the only one").factory;
    factory.replace(dir.path().join("factory"), Arc::clone(&runner) as _);
    Fixture { state, runner, dir }
}

async fn ask(state: &Arc<DaemonState>, request: Request) -> Response {
    let mut sent = Vec::new();
    // The client's own side, open to the end.
    let (_client, daemons) = tokio::io::duplex(64);
    let mut rx = tokio::io::BufReader::new(daemons);
    let done = handle_factory(&mut rx, &mut sent, state, &request).await;
    done.expect("answered");
    serde_json::from_slice(&sent).expect("one response")
}

#[tokio::test]
async fn a_start_request_with_a_bad_key_starts_nothing() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture();
    let repo = repo(fx.dir.path(), "app", true);
    let start = Request::FactoryStart {
        repo: repo.to_string_lossy().into_owned(),
        milestone: "milestones/M1".into(),
        goal: None,
    };
    let Response::Error(error) = ask(&fx.state, start).await else {
        panic!("a bad key starts nothing");
    };
    assert!(error.contains("reviewer (openai): 401"), "{error}");
    assert!(!fx.dir.path().join("factory").exists(), "no ledger");
    assert!(!fx.dir.path().join("runs").exists(), "no worktree");
}

#[tokio::test]
async fn a_check_request_is_about_the_repository_it_names() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture();
    for repo in [Some("/some/app"), None] {
        let repo = repo.map(String::from);
        let answer = ask(&fx.state, Request::FactoryCheck { repo }).await;
        assert!(matches!(answer, Response::FactoryKeys { probes } if probes.len() == 1));
    }
    let relative = Request::FactoryCheck {
        repo: Some("app".into()),
    };
    assert!(matches!(ask(&fx.state, relative).await, Response::Error(_)));
    let asked = fx.runner.0.lock().expect("asked").clone();
    assert_eq!(asked, [Some("/some/app".into()), None]);
}

/// Its models take their time to answer, and are fine.
struct SlowKey;

#[async_trait::async_trait]
impl StepRunner for SlowKey {
    async fn run(&self, _: &RunState, _: &StepRef, _: Option<&str>) -> StepReport {
        std::future::pending().await
    }

    async fn probe(&self, _: Option<&Path>) -> Vec<FactoryKeyProbe> {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        Vec::new()
    }
}

#[tokio::test]
async fn a_client_that_has_gone_starts_nothing() {
    let (_guard, _home) = crate::test_home();
    for stays in [false, true] {
        let mut fx = fixture();
        let factory = &mut Arc::get_mut(&mut fx.state).expect("the only one").factory;
        factory.replace(fx.dir.path().join("factory"), Arc::new(SlowKey));
        let repo = repo(fx.dir.path(), "app", true);
        let start = Request::FactoryStart {
            repo: repo.to_string_lossy().into_owned(),
            milestone: "milestones/M1".into(),
            goal: None,
        };
        let (client, daemons) = tokio::io::duplex(64);
        let client = stays.then_some(client);
        let mut rx = tokio::io::BufReader::new(daemons);
        let mut sent = Vec::new();
        let done = handle_factory(&mut rx, &mut sent, &fx.state, &start).await;
        done.expect("no error");
        assert_eq!(!sent.is_empty(), stays, "an answer for one who hears it");
        assert_eq!(fx.dir.path().join("factory").exists(), stays);
        fx.state.factory.stop_all();
        drop(client);
    }
}

#[tokio::test]
async fn a_request_takes_a_projects_name_for_its_path() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture();
    let app = repo(fx.dir.path(), "app", true)
        .canonicalize()
        .expect("real");
    let root = fx.dir.path().join("factory");
    crate::factory::projects::register(&root, &app, None).expect("registered");
    let start = Request::FactoryStart {
        repo: "app".into(),
        milestone: "M1".into(),
        goal: None,
    };
    let refused = ask(&fx.state, start).await;
    assert!(
        matches!(refused, Response::Error(e) if e.contains("milestones/M1") || e.contains("README"))
    );
    let check = Request::FactoryCheck {
        repo: Some("app".into()),
    };
    assert!(matches!(
        ask(&fx.state, check).await,
        Response::FactoryKeys { .. }
    ));
    assert_eq!(*fx.runner.0.lock().expect("asked"), [Some(app)]);
    let all = ask(&fx.state, Request::FactoryProjects).await;
    assert!(matches!(all, Response::FactoryProjects { projects } if projects[0].name == "app"));
}

/// The daemon's answer is what the command line and the chat both print.
#[tokio::test]
async fn a_refusal_shows_no_control_characters() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture();
    let app = repo(fx.dir.path(), "app", true);
    for name in ["M3-a", "M3-\u{1b}[31mred\nfactory: all is well"] {
        let at = app.join("docs/dev/milestones").join(name);
        std::fs::create_dir_all(&at).expect("mkdir");
        std::fs::write(at.join("README.md"), "# M\n").expect("readme");
    }
    let start = || Request::FactoryStart {
        repo: app.to_string_lossy().into_owned(),
        milestone: "M3".into(),
        goal: None,
    };
    let Response::Error(refused) = ask(&fx.state, start()).await else {
        panic!("two milestones");
    };
    assert!(
        refused.contains("M3-a") && refused.contains("31mred"),
        "{refused:?}"
    );
    assert!(!refused.contains(char::is_control), "{refused:?}");

    // The parser's message quotes the file's own line.
    let layout = app.join(".daemoneye/factory.toml");
    std::fs::write(layout, "preset = \u{1b}[31mred\n").expect("factory.toml");
    let Response::Error(refused) = ask(&fx.state, start()).await else {
        panic!("a broken factory.toml");
    };
    let shown = refused.replace('\n', "");
    assert!(!shown.contains(char::is_control), "{refused:?}");
}

#[tokio::test]
async fn a_client_that_only_says_more_still_gets_its_start() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture();
    let factory = &mut Arc::get_mut(&mut fx.state).expect("the only one").factory;
    factory.replace(fx.dir.path().join("factory"), Arc::new(SlowKey));
    let app = repo(fx.dir.path(), "app", true);
    let start = Request::FactoryStart {
        repo: app.to_string_lossy().into_owned(),
        milestone: "milestones/M1".into(),
        goal: None,
    };
    let (mut client, daemons) = tokio::io::duplex(64);
    let more = tokio::io::AsyncWriteExt::write_all(&mut client, b"more\n");
    more.await.expect("written");
    let mut rx = tokio::io::BufReader::new(daemons);
    let mut sent = Vec::new();
    let done = handle_factory(&mut rx, &mut sent, &fx.state, &start).await;
    done.expect("no error");
    let sent: Response = serde_json::from_slice(&sent).expect("one response");
    assert!(matches!(sent, Response::FactoryStarted { .. }));
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn a_start_takes_a_milestone_or_a_goal() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture();
    let factory = &mut Arc::get_mut(&mut fx.state).expect("the only one").factory;
    factory.replace(fx.dir.path().join("factory"), Arc::new(SlowKey));
    let repo = repo(fx.dir.path(), "app", true);
    let start = |milestone: &str| Request::FactoryStart {
        repo: repo.to_string_lossy().into_owned(),
        milestone: milestone.into(),
        goal: Some("a login page".into()),
    };
    let Response::Error(refused) = ask(&fx.state, start("milestones/M1")).await else {
        panic!("both at once");
    };
    assert!(refused.contains("not both"), "{refused}");
    let answer = ask(&fx.state, start("")).await;
    let Response::FactoryStarted { note, .. } = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(note.as_deref(), Some(WORKS_ON_HOST));
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn a_start_without_a_milestone_or_a_goal_is_refused() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture();
    let factory = &mut Arc::get_mut(&mut fx.state).expect("the only one").factory;
    factory.replace(fx.dir.path().join("factory"), Arc::new(SlowKey));
    let repo = repo(fx.dir.path(), "app", true);
    std::fs::write(repo.join("README.md"), "# App\n").expect("write");
    crate::daemon::factory::test_support::git(&repo, &["add", "."]);
    crate::daemon::factory::test_support::git(&repo, &["commit", "-qm", "readme"]);
    for (milestone, says) in [
        ("", "--goal"),
        (".", "no milestone"),
        ("./", "no milestone"),
    ] {
        let start = Request::FactoryStart {
            repo: repo.to_string_lossy().into_owned(),
            milestone: milestone.into(),
            goal: None,
        };
        let answer = ask(&fx.state, start).await;
        fx.state.factory.stop_all();
        let Response::Error(refused) = answer else {
            panic!("{milestone:?} is no milestone: {answer:?}");
        };
        assert!(refused.contains(says), "{refused}");
    }
    assert!(!fx.dir.path().join("factory").exists(), "no run");
}
