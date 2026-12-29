//! The factory requests, through their handler.

use std::sync::Mutex;

use super::*;
use crate::config::Config;
use crate::daemon::factory::test_support::repo;
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::state::{RunState, StepRef};
use crate::ipc::FactoryKeyProbe;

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
    config.factory.workspace_root = dir.path().join("runs").to_string_lossy().into_owned();
    let mut state = DaemonState::new_for_test(config);
    let runner = Arc::new(BadKey::default());
    let factory = &mut Arc::get_mut(&mut state).expect("the only one").factory;
    factory.replace(dir.path().join("factory"), Arc::clone(&runner) as _);
    Fixture { state, runner, dir }
}

async fn ask(state: &Arc<DaemonState>, request: Request) -> Response {
    let mut sent = Vec::new();
    let done = handle_factory(&mut sent, state, &request).await;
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
