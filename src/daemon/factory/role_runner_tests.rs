//! The role runner's tests: a real repository and worktree, a scripted model
//! and an agent from a closure. Nothing reads the real home or a provider.

use std::sync::Mutex;

use serde_json::json;
use tokio::sync::mpsc::UnboundedSender;

use super::*;
use crate::ai::types::TokenBreakdown;
use crate::ai::{AiEvent, CallKind, FileCall, Message, PendingCall, ToolSelection};
use crate::factory::facts::{FindingKind, Found, StepFacts};
use crate::factory::ledger::ParkGate;
use crate::factory::roles::Severity;
use crate::factory::state::RunFacts;
use crate::factory::workspace::create_run_worktree;

const RUN: &str = "r20260102-030405-ab12";
const BRANCH: &str = "factory/r20260102-030405-ab12";
const MILESTONE: &str = "docs/dev/milestones/M1";
const DOC: &str = "docs/dev/milestones/M1/phase-01.md";

#[path = "role_runner/escalate_tests.rs"]
mod escalation;
#[path = "role_runner/execute_tests.rs"]
mod executing;
#[path = "role_runner/dispatch_tests.rs"]
mod executor;
#[path = "role_runner/gates_tests.rs"]
mod gates;
#[path = "role_runner/go_on_tests.rs"]
mod going_on;
#[path = "role_runner/probe_tests.rs"]
mod keys;

/// What the model was sent: the brief and the tools it could call.
type Seen = (String, Vec<String>);

/// A model double: each call sends the next scripted reply.
#[derive(Default)]
struct Script {
    replies: Mutex<Vec<Vec<AiEvent>>>,
    seen: Mutex<Vec<Seen>>,
    /// The system prompt of each call.
    systems: Mutex<Vec<String>>,
    /// Every message of each call.
    sent: Mutex<Vec<Vec<Message>>>,
    /// A call without a reply left never ends, as that of a daemon which is
    /// about to go down.
    hangs: std::sync::atomic::AtomicBool,
}

struct ScriptedClient(Arc<Script>);

#[async_trait]
impl AiClient for ScriptedClient {
    async fn chat(
        &self,
        system_prompt: &str,
        messages: Vec<Message>,
        tx: UnboundedSender<AiEvent>,
        _use_tools: bool,
        tools: ToolSelection,
    ) -> anyhow::Result<()> {
        let system = system_prompt.to_string();
        self.0.systems.lock().expect("systems").push(system);
        let mut names = tools.only.unwrap_or_default();
        names.extend(tools.dynamic.into_iter().map(|t| t.name));
        let brief = messages[0].content.clone();
        self.0.seen.lock().expect("seen").push((brief, names));
        self.0.sent.lock().expect("sent").push(messages);
        let hangs = self.0.hangs.load(std::sync::atomic::Ordering::SeqCst);
        if hangs && self.0.replies.lock().expect("replies").is_empty() {
            std::future::pending::<()>().await;
        }
        for event in self.0.replies.lock().expect("replies").remove(0) {
            tx.send(event).expect("the loop listens");
        }
        // One dollar a call, at the price of `fixture`'s model.
        let usage = TokenBreakdown {
            input_tokens: 1_000_000,
            ..TokenBreakdown::default()
        };
        tx.send(AiEvent::Done(usage)).expect("the loop listens");
        Ok(())
    }
}

struct Fixture {
    runner: RoleRunner,
    script: Arc<Script>,
    executor: Arc<executor::FakeExecutor>,
    repo: PathBuf,
    worktree: PathBuf,
    /// The commit the run branch starts at.
    base: String,
    state: RunState,
    dir: tempfile::TempDir,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn put(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, text).expect("write");
}

fn an_agent() -> AgentConfig {
    toml::from_str("name = \"factory-architect\"\nprompt = \"You draft.\"\nmodel = \"opus\"\n")
        .expect("the agent")
}

fn fixture(replies: Vec<Vec<AiEvent>>) -> Fixture {
    fixture_with(replies, Ok(an_agent()), "api_key = \"k\"")
}

fn fixture_with(
    replies: Vec<Vec<AiEvent>>,
    agent: Result<AgentConfig, String>,
    key: &str,
) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("a person");
    let repo = home.join("app");
    put(
        &repo,
        &format!("{MILESTONE}/README.md"),
        "# The first one\n",
    );
    put(&repo, "docs/dev/STANDARDS.md", "Be good.\n");
    put(
        &repo,
        ".daemoneye/factory.toml",
        "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\n\
         lint = \"true\"\ntest = \"true\"\n",
    );
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "t"]);
    git(&repo, &["config", "user.email", "t@example.invalid"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);

    let mut config: Config = toml::from_str(&format!(
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"other\"\napi_key = \"k\"\n\
         [models.opus]\nprovider = \"anthropic\"\nmodel = \"m\"\n{key}\n\
         input_cost_per_mtok = 1.0\noutput_cost_per_mtok = 1.0\n\
         [models.glm]\nprovider = {{ openai = {{ base_url = \"http://localhost:1/v1\" }} }}\n\
         model = \"glm\"\napi_key = \"glm-key\"\ninput_cost_per_mtok = 1.0\n\
         [factory.roles]\nexecutor_model = \"glm\"\n"
    ))
    .expect("the config");
    config.factory.workspace_root = "~/runs".into();
    config.factory.cost_cap_usd = 0.0;
    config.factory.executor.allow_host = true;
    let worktree = run_worktree_path(&home.join("runs"), &repo, RUN);
    create_run_worktree(&repo, &worktree, BRANCH, &base).expect("the worktree");

    let script = Arc::new(Script {
        replies: Mutex::new(replies),
        ..Script::default()
    });
    let client = Arc::clone(&script);
    let executor = Arc::new(executor::FakeExecutor::default());
    let connected = Arc::clone(&executor);
    let bin = executor::a_program(dir.path());
    let runner = RoleRunner {
        stops: Arc::default(),
        waits: &[],
        root: dir.path().join("factory"),
        config: Arc::new(ConfigHandle::new(config)),
        spend: Arc::new(SpendLedger::new()),
        home: home.clone(),
        base_env: vec![
            (
                "PATH".into(),
                format!("{}:{}", bin.display(), std::env::var("PATH").expect("PATH")),
            ),
            ("HOME".into(), home.to_string_lossy().into_owned()),
        ],
        load_agent: Arc::new(move |name| {
            assert!(["architect", "reviewer", "executor"].contains(&&name["factory-".len()..]));
            agent.clone()
        }),
        make_client: Arc::new(move |entry| {
            assert_eq!(entry.model, "m", "the agent's own model");
            Box::new(ScriptedClient(Arc::clone(&client)))
        }),
        connect_executor: Arc::new(move |entry| connected.connect(entry)),
        checks: Arc::default(),
    };
    let state = RunState {
        facts: Some(RunFacts {
            run: RUN.into(),
            repo: repo.to_string_lossy().into_owned(),
            milestone: MILESTONE.into(),
            branch: BRANCH.into(),
            base_sha: base.clone(),
            goal: None,
        }),
        ..RunState::default()
    };
    Fixture {
        runner,
        script,
        executor,
        repo,
        worktree,
        base,
        state,
        dir,
    }
}

impl Fixture {
    /// The change of `step`, which started at the base, is rejected.
    fn reject(&mut self, step: &str) {
        self.state.undo_to = Some(self.base.clone());
        self.state.outcomes.insert(
            step.into(),
            OutcomeResult::Proposed {
                gate: ParkGate::ContractDoc,
                detail: "src".into(),
                start: self.base.clone(),
                outcome: Box::new(the_draft()),
            },
        );
    }

    /// A commit someone makes in the worktree.
    fn commit(&self, name: &str, text: &str) -> String {
        put(&self.worktree, name, text);
        git(&self.worktree, &["add", "."]);
        git(&self.worktree, &["commit", "-q", "-m", name]);
        self.head()
    }

    fn brief(&self, step: &str) -> String {
        std::fs::read_to_string(self.step_dir(step).join("brief.md")).expect("the brief")
    }

    async fn draft(&self, step: &str) -> StepReport {
        self.runner
            .run(&self.state, &a_step(step, StepKind::Draft), None)
            .await
    }

    fn step_dir(&self, step: &str) -> PathBuf {
        self.dir
            .path()
            .join("factory")
            .join(RUN)
            .join("steps")
            .join(step)
    }

    fn head(&self) -> String {
        git(&self.repo, &["rev-parse", BRANCH])
    }

    /// The files the branch's newest commit changed, and its parent.
    fn last_commit(&self) -> (Vec<String>, String) {
        let names = git(
            &self.repo,
            &["show", "--name-only", "--no-renames", "--format=", BRANCH],
        );
        (
            names.lines().map(str::to_string).collect(),
            git(&self.repo, &["rev-parse", &format!("{BRANCH}^")]),
        )
    }

    fn assert_untouched(&self) {
        assert_eq!(self.head(), self.base, "the branch is where it was");
        assert_eq!(git(&self.worktree, &["status", "--porcelain"]), "");
        assert_eq!(git(&self.worktree, &["rev-parse", "HEAD"]), self.base);
    }

    fn calls(&self) -> usize {
        self.script.seen.lock().expect("seen").len()
    }
}

fn a_step(step: &str, kind: StepKind) -> StepRef {
    StepRef {
        step: step.into(),
        phase: 1,
        kind,
    }
}

fn write_doc(path: &str) -> AiEvent {
    AiEvent::Tool(PendingCall {
        id: format!("write-{path}"),
        thought_signature: None,
        kind: CallKind::File(FileCall::EditFile {
            path: path.into(),
            operation: "create".into(),
            old_string: None,
            new_string: None,
            content: Some(
                "# Phase 1\n\n## Acceptance criteria\n\n- [ ] It is so. Check: gates\n".into(),
            ),
            dest_path: None,
            host: None,
            sudo: None,
        }),
    })
}

fn command(cmd: &str) -> AiEvent {
    AiEvent::ToolCall {
        id: "command".into(),
        cmd: cmd.into(),
        wait: None,
        interactive: false,
        thought_signature: None,
        shell: None,
        host: None,
        timeout_secs: None,
    }
}

fn submit(arguments: serde_json::Value) -> AiEvent {
    AiEvent::Tool(PendingCall {
        id: "submit".into(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: "submit_phase_doc".into(),
            arguments,
        },
    })
}

fn submit_doc() -> AiEvent {
    submit(json!({"outcome": "drafted", "path": DOC, "phase_id": "01"}))
}

fn the_draft() -> OutcomeResult {
    OutcomeResult::Drafted {
        phase_id: "01".into(),
        doc: DOC.into(),
    }
}

fn blocker_of(report: &StepReport) -> &str {
    match &report.result {
        OutcomeResult::Park {
            gate: ParkGate::Blocker,
            detail,
        } => detail,
        other => panic!("expected a blocker, got {other:?}"),
    }
}

#[tokio::test]
async fn a_draft_is_committed_and_reported() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(vec![vec![write_doc(DOC)], vec![submit_doc()]]);
    let step = a_step("p01-draft-1", StepKind::Draft);
    let report = fx.runner.run(&fx.state, &step, Some("split it")).await;
    assert_eq!(report.result, the_draft());
    assert!((report.cost_usd - 2.0).abs() < 1e-9, "{}", report.cost_usd);
    assert_eq!(fx.last_commit(), (vec![DOC.to_string()], fx.base.clone()));
    assert_eq!(git(&fx.worktree, &["rev-parse", "HEAD"]), fx.head());
    assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
    let subject = git(&fx.repo, &["log", "-1", "--format=%s", BRANCH]);
    assert_eq!(subject, "docs: draft phase 01");

    let dir = fx.step_dir("p01-draft-1");
    let brief = std::fs::read_to_string(dir.join("brief.md")).expect("the brief");
    assert!(brief.contains("# The first one") && brief.contains("split it"));
    let left: Vec<_> = std::fs::read_dir(&dir)
        .expect("the step's directory")
        .map(|e| e.expect("entry").file_name().into_string().expect("utf-8"))
        .filter(|name| name.starts_with("home"))
        .collect();
    assert_eq!(left, Vec::<String>::new(), "the home is gone");

    let kept = fx.runner.reconcile(&fx.state, &step).await.expect("kept");
    assert_eq!(kept.result, report.result);
    assert_eq!(kept.cost_usd, report.cost_usd);

    let seen = fx.script.seen.lock().expect("seen");
    assert_eq!(seen[0].0, brief);
    assert_eq!(
        seen[0].1,
        [
            "read_file",
            "edit_file",
            "run_terminal_command",
            "submit_phase_doc"
        ]
    );
}

#[tokio::test]
async fn a_draft_that_leaves_the_docs_is_proposed() {
    let (_guard, _home) = crate::test_home();
    for (cmd, file) in [
        ("mkdir src && echo x > src/x.rs", "src/x.rs"),
        (
            "echo more >> docs/dev/STANDARDS.md",
            "docs/dev/STANDARDS.md",
        ),
    ] {
        let fx = fixture(vec![vec![write_doc(DOC), command(cmd)], vec![submit_doc()]]);
        let report = fx.draft("p01-draft-1").await;
        let OutcomeResult::Proposed {
            gate,
            detail,
            start,
            outcome,
        } = report.result
        else {
            panic!("expected a proposed change, got {:?}", report.result);
        };
        assert_eq!(gate, ParkGate::ContractDoc);
        assert!(detail.contains(file), "{detail}");
        assert_eq!(start, fx.base);
        assert_eq!(*outcome, the_draft());
        let (files, parent) = fx.last_commit();
        assert!(files.contains(&file.to_string()), "{files:?}");
        assert_eq!(parent, fx.base);
    }
}

#[tokio::test]
async fn a_finished_milestone_can_change_its_docs() {
    let (_guard, _home) = crate::test_home();
    let done = || submit(json!({"outcome": "milestone_complete"}));
    let fx = fixture(vec![vec![done()]]);
    let report = fx.draft("p01-draft-1").await;
    assert_eq!(report.result, OutcomeResult::MilestoneComplete);
    fx.assert_untouched();

    let readme = format!("{MILESTONE}/README.md");
    let close = command(&format!("echo done >> {readme}"));
    let fx = fixture(vec![vec![close], vec![done()]]);
    let report = fx.draft("p01-draft-1").await;
    assert_eq!(report.result, OutcomeResult::MilestoneComplete);
    assert_eq!(fx.last_commit(), (vec![readme], fx.base.clone()));
}

#[tokio::test]
async fn a_step_with_no_result_leaves_no_change() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(vec![
        vec![command(
            "echo x > new.txt && git add new.txt && git commit -q -m mine && echo y > left.txt",
        )],
        vec![submit(
            json!({"outcome": "blocked", "blocker": "the plan is wrong"}),
        )],
    ]);
    let report = fx.draft("p01-draft-1").await;
    assert_eq!(blocker_of(&report), "the plan is wrong");
    assert!(report.cost_usd > 1.9, "a park costs what it cost");
    fx.assert_untouched();
    let patch = fx.step_dir("p01-draft-1").join("dropped-1.patch");
    let patch = std::fs::read_to_string(patch).expect("the patch");
    assert!(patch.contains("new.txt") && patch.contains("left.txt"));
}

#[tokio::test]
async fn a_submitted_doc_must_be_in_the_commit() {
    let (_guard, _home) = crate::test_home();
    let ignored = "echo '*.md' > docs/.gitignore";
    let a_link = format!("ln -s ../../other.md {DOC}");
    for first in [
        vec![command(ignored), write_doc(DOC)],
        vec![write_doc("docs/dev/other.md"), command(&a_link)],
    ] {
        let fx = fixture(vec![first, vec![submit_doc()]]);
        let report = fx.draft("p01-draft-1").await;
        assert!(blocker_of(&report).contains(DOC), "{report:?}");
        fx.assert_untouched();
    }
}

/// The architect is told what its doc lacks, and goes on.
#[tokio::test]
async fn a_draft_that_cannot_be_checked_goes_back_to_the_architect() {
    let (_guard, _home) = crate::test_home();
    let bare = format!("printf '## Acceptance criteria\\n\\n- [ ] It works.\\n' > {DOC}");
    let named = format!("printf -- '- [ ] It is. Check: gates\\n' >> {DOC}; sed -i /works/d {DOC}");
    let fx = fixture(vec![
        vec![submit_doc()],
        vec![command(&bare), submit_doc()],
        vec![command(&named), submit_doc()],
    ]);
    let report = fx.draft("p01-draft-1").await;
    assert_eq!(report.result, the_draft());
    let sent = fx.script.sent.lock().expect("sent").clone();
    for (reply, part) in [(1, DOC), (2, "how they are checked:\n- It works.")] {
        let results = sent[reply].last().and_then(|m| m.tool_results.clone());
        let results = results.expect("results");
        let said = &results.last().expect("the refusal").content;
        assert!(said.starts_with("Error: ") && said.contains(part), "{said}");
    }
}

#[tokio::test]
async fn work_that_cannot_be_committed_is_undone() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(vec![
        vec![write_doc(DOC), command("git checkout -q -b mine")],
        vec![submit_doc()],
    ]);
    let report = fx.draft("p01-draft-1").await;
    let why = blocker_of(&report);
    assert!(why.contains("cannot be kept"), "{why}");
    fx.assert_untouched();
    assert!(fx.step_dir("p01-draft-1").join("dropped-1.patch").is_file());

    // A repository in the worktree can be neither committed nor put away.
    let fx = fixture(vec![
        vec![write_doc(DOC), command("git init -q docs/inner")],
        vec![submit_doc()],
    ]);
    let report = fx.draft("p01-draft-1").await;
    let why = blocker_of(&report);
    assert!(
        why.contains("could not be put back") && why.contains("cannot be kept"),
        "{why}"
    );
    assert_eq!(fx.head(), fx.base);
}

#[tokio::test]
async fn a_rejected_change_is_undone_first() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture(vec![vec![write_doc(DOC)], vec![submit_doc()]]);
    put(&fx.worktree, "src/rejected.rs", "fn no() {}\n");
    git(&fx.worktree, &["add", "."]);
    git(&fx.worktree, &["commit", "-q", "-m", "rejected"]);
    fx.reject("p01-draft-1");

    let report = fx.draft("p01-draft-2").await;
    assert_eq!(report.result, the_draft());
    assert_eq!(fx.last_commit(), (vec![DOC.to_string()], fx.base.clone()));
    assert!(!fx.worktree.join("src/rejected.rs").exists());
    let patch = fx.step_dir("p01-draft-2").join("dropped-1.patch");
    let patch = std::fs::read_to_string(patch).expect("the patch");
    assert!(patch.contains("fn no() {}"));
}

#[tokio::test]
async fn a_step_that_cannot_start_parks_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let without_model = AgentConfig {
        model: None,
        ..an_agent()
    };
    let unknown_model = AgentConfig {
        model: Some("sonnet".into()),
        ..an_agent()
    };
    let key = "api_key = \"k\"";
    let no_key = "api_key = { env = \"DAEMONEYE_TEST_NO_SUCH_KEY\" }";
    for (agent, key, says) in [
        (Err("no such agent".to_string()), key, "no such agent"),
        (Ok(without_model), key, "names no model"),
        (Ok(unknown_model), key, "[models.sonnet]"),
        (Ok(an_agent()), no_key, "no API key"),
    ] {
        let fx = fixture_with(vec![], agent, key);
        let report = fx.draft("p01-draft-1").await;
        assert!(blocker_of(&report).contains(says), "{report:?}");
        assert_eq!(fx.calls(), 0);
        fx.assert_untouched();
    }

    let mut fx = fixture(vec![]);
    if let Some(facts) = &mut fx.state.facts {
        facts.milestone = "docs/dev/milestones/M2".into();
    }
    let report = fx.draft("p01-draft-1").await;
    assert!(blocker_of(&report).contains("M2/README.md"), "{report:?}");

    let fx = fixture(vec![]);
    put(&fx.worktree, "notes.txt", "a person's\n");
    let report = fx.draft("p01-draft-1").await;
    assert!(blocker_of(&report).contains("notes.txt"), "{report:?}");
    assert!(fx.worktree.join("notes.txt").is_file(), "it is left alone");

    let fx = fixture(vec![]);
    std::fs::remove_file(fx.repo.join(".daemoneye/factory.toml")).expect("remove");
    let report = fx.draft("p01-draft-1").await;
    assert!(blocker_of(&report).contains("factory.toml"), "{report:?}");

    let mut fx = fixture(vec![]);
    fx.state.facts = None;
    assert!(blocker_of(&fx.draft("p01-draft-1").await).contains("which repository"));
    assert_eq!(fx.calls(), 0);
}

#[tokio::test]
async fn a_finished_step_is_not_run_again() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(vec![vec![write_doc(DOC)], vec![submit_doc()]]);
    let step = a_step("p01-draft-1", StepKind::Draft);
    assert!(fx.runner.reconcile(&fx.state, &step).await.is_none());

    // A crash in the middle: the start is kept, files and a home are left.
    let dir = fx.step_dir("p01-draft-1");
    put(&dir, "start.json", &format!("\"{}\"", fx.base));
    put(&dir, "home-1/secret", "x");
    put(&fx.worktree, "half.txt", "half\n");
    assert!(fx.runner.reconcile(&fx.state, &step).await.is_none());
    let report = fx.runner.run(&fx.state, &step, None).await;
    assert_eq!(report.result, the_draft());
    assert_eq!(fx.last_commit(), (vec![DOC.to_string()], fx.base.clone()));
    assert!(!dir.join("home-1").exists());

    let kept = fx.runner.reconcile(&fx.state, &step).await.expect("kept");
    assert_eq!(kept.result, the_draft());
    put(&dir, "result.json", "{");
    assert!(fx.runner.reconcile(&fx.state, &step).await.is_none());
}

#[tokio::test]
async fn a_step_stops_at_what_the_cap_leaves() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture(vec![vec![command("true")], vec![command("true")]]);
    let mut config = (*fx.runner.config.current()).clone();
    config.factory.cost_cap_usd = 5.0;
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    fx.state.total_cost = 4.5;
    let report = fx.draft("p01-draft-1").await;
    let OutcomeResult::Park { gate, .. } = &report.result else {
        panic!("expected a park, got {report:?}");
    };
    assert_eq!(*gate, ParkGate::Budget);
    assert_eq!(fx.calls(), 1, "half a dollar is left and a call costs one");
}

#[test]
fn the_cost_left_is_what_the_cap_allows() {
    assert_eq!(cost_left(None, 0, 4.0), None);
    assert_eq!(cost_left(Some(10.0), 0, 4.0), Some(6.0));
    assert_eq!(cost_left(Some(10.0), 1, 4.0), Some(16.0));
    assert_eq!(cost_left(Some(10.0), 0, 12.0), Some(0.0));
}

#[test]
fn an_agent_can_only_lower_the_turns() {
    let mut config = Config::default();
    config.factory.max_step_turns = 50;
    for (own, turns) in [(None, 50), (Some(0), 50), (Some(9), 9), (Some(90), 50)] {
        let agent = AgentConfig {
            max_turns: own,
            ..an_agent()
        };
        assert_eq!(max_turns(&config, Task::Draft, &agent), turns, "{own:?}");
    }
}

#[tokio::test]
async fn a_persons_commit_after_the_undo_stays() {
    let (_guard, _home) = crate::test_home();
    let blocked = submit(json!({"outcome": "blocked", "blocker": "STANDARDS.md needs a line"}));
    let mut fx = fixture(vec![
        vec![blocked],
        vec![write_doc(DOC)],
        vec![submit_doc()],
        vec![write_doc(DOC)],
        vec![submit_doc()],
    ]);
    fx.commit("src/rejected.rs", "fn no() {}\n");
    fx.reject("p01-draft-1");
    let report = fx.draft("p01-draft-2").await;
    assert_eq!(blocker_of(&report), "STANDARDS.md needs a line");
    fx.assert_untouched();

    // The record of the step that did the undo, as the fold keeps it.
    fx.state
        .outcomes
        .insert("p01-draft-2".into(), report.result);

    let theirs = fx.commit("docs/dev/STANDARDS.md", "Be better.\n");
    let report = fx.draft("p01-draft-3").await;
    assert_eq!(report.result, the_draft());
    assert_eq!(fx.last_commit(), (vec![DOC.to_string()], theirs));

    // A second rejected change that started at the same commit is undone too.
    fx.reject("p01-draft-3");
    let report = fx.draft("p01-draft-4").await;
    assert_eq!(report.result, the_draft());
    assert_eq!(fx.last_commit(), (vec![DOC.to_string()], fx.base.clone()));
}

#[tokio::test]
async fn an_undo_that_failed_is_tried_again() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture(vec![vec![write_doc(DOC)], vec![submit_doc()]]);
    fx.commit("src/rejected.rs", "fn no() {}\n");
    fx.reject("p01-draft-1");
    let nested = fx.worktree.join("nested");
    git(&fx.worktree, &["init", "-q", "nested"]);
    let report = fx.draft("p01-draft-2").await;
    assert!(
        blocker_of(&report).contains("could not be undone"),
        "{report:?}"
    );
    std::fs::remove_dir_all(nested).expect("remove");
    let report = fx.draft("p01-draft-3").await;
    assert_eq!(report.result, the_draft());
    assert_eq!(fx.last_commit(), (vec![DOC.to_string()], fx.base.clone()));
}

#[tokio::test]
async fn a_milestone_can_be_given_with_a_dot() {
    let (_guard, _home) = crate::test_home();
    let dotted = format!("./{DOC}");
    for path in [DOC, dotted.as_str()] {
        let done = submit(json!({"outcome": "drafted", "path": path, "phase_id": "01"}));
        let mut fx = fixture(vec![vec![write_doc(path)], vec![done]]);
        if let Some(facts) = &mut fx.state.facts {
            facts.milestone = format!("./{MILESTONE}/");
        }
        let report = fx.draft("p01-draft-1").await;
        assert_eq!(report.result, the_draft(), "{path}");
    }
}

#[tokio::test]
async fn a_readme_outside_the_worktree_is_not_read() {
    let (_guard, _home) = crate::test_home();
    for whole_dir in [false, true] {
        let fx = fixture(vec![]);
        let outside = fx.dir.path().join("outside");
        put(&outside, "README.md", "a private text");
        let milestone = fx.worktree.join(MILESTONE);
        let (link, target) = if whole_dir {
            std::fs::remove_dir_all(&milestone).expect("remove");
            (milestone, outside)
        } else {
            std::fs::remove_file(milestone.join("README.md")).expect("remove");
            (milestone.join("README.md"), outside.join("README.md"))
        };
        std::os::unix::fs::symlink(target, link).expect("link");
        git(&fx.worktree, &["add", "."]);
        git(&fx.worktree, &["commit", "-q", "-m", "link"]);
        let report = fx.draft("p01-draft-1").await;
        let why = blocker_of(&report);
        assert!(
            why.contains("README.md") && why.contains("outside the checkout"),
            "{why}"
        );
        assert_eq!(fx.calls(), 0);
        assert!(!fx.step_dir("p01-draft-1").join("brief.md").exists());
    }
}

#[tokio::test]
async fn a_brief_holds_no_secret() {
    let (_guard, _home) = crate::test_home();
    let key = format!("sk-ant-api03-{}", "a1B2".repeat(20));
    let done = submit(json!({"outcome": "milestone_complete"}));
    let mut fx = fixture(vec![vec![done]]);
    fx.state.approval_notes = vec![format!("the rule is in, {key}")];
    fx.state.approval_is_newer = true;
    fx.commit(
        &format!("{MILESTONE}/README.md"),
        &format!("# M1\nkey {key}\n"),
    );
    let step = a_step("p01-draft-1", StepKind::Draft);
    let note = format!("use {key} here");
    let report = fx.runner.run(&fx.state, &step, Some(&note)).await;
    assert_eq!(report.result, OutcomeResult::MilestoneComplete);
    let brief = fx.brief("p01-draft-1");
    assert!(brief.contains("# M1") && brief.contains("use "), "{brief}");
    assert!(brief.contains("the rule is in, "), "{brief}");
    assert!(brief.contains("newer than the rejection below"), "{brief}");
    assert!(!brief.contains(&key), "{brief}");
    assert_eq!(fx.script.seen.lock().expect("seen")[0].0, brief);
}

#[tokio::test]
async fn a_brief_says_where_the_run_is() {
    let (_guard, _home) = crate::test_home();
    let done = submit(json!({"outcome": "milestone_complete"}));
    let mut fx = fixture(vec![vec![done]]);
    fx.commit(&format!("{MILESTONE}/README.md"), "# As the run left it\n");
    fx.state.outcomes.insert("p01-draft-1".into(), the_draft());
    fx.state.outcomes.insert(
        "p01-review-1".into(),
        OutcomeResult::Reviewed {
            verdict: crate::factory::ledger::ReviewVerdict::Approved,
            commit: None,
        },
    );
    let step = StepRef {
        phase: 2,
        ..a_step("p02-draft-1", StepKind::Draft)
    };
    assert_eq!(fx.state.phase, 1, "folded before the step's intent");
    // What reviews found in two phases, of this repository and of another.
    let found = |repo: &Path, run: &str, kind| {
        let dir = fx.dir.path().join("factory").join(run);
        let facts = StepFacts {
            findings: vec![Found {
                kind,
                severity: Severity::Minor,
            }],
            ..StepFacts::default()
        };
        let text = |record: serde_json::Value| format!("{record}\n");
        let ts = "2026-12-01T00:00:00Z";
        let mut ledger = text(
            json!({"event": "run_started", "ts": ts, "run": run, "repo": repo,
            "milestone": "m", "branch": "b", "base_sha": "a"}),
        );
        for (step, kind, result) in [
            (
                "a",
                "gates",
                json!({"result": "gates", "passed": true, "summary": ""}),
            ),
            (
                "b",
                "review",
                json!({"result": "reviewed", "verdict": "bounced", "commit": null}),
            ),
        ] {
            ledger.push_str(&text(
                json!({"event": "step_intent", "ts": ts, "step": step,
                "phase": 1, "kind": kind}),
            ));
            ledger.push_str(&text(
                json!({"event": "step_outcome", "ts": ts, "step": step,
                "cost_usd": 0.0, "result": result, "facts": facts}),
            ));
        }
        put(&dir, "ledger.jsonl", &ledger);
    };
    for run in ["r20261201-000000-a", "r20261201-000000-b"] {
        found(&fx.repo, run, FindingKind::MissingTest);
    }
    for run in ["r20261201-000000-c", "r20261201-000000-d"] {
        found(Path::new("/elsewhere"), run, FindingKind::Bug);
    }
    fx.runner.run(&fx.state, &step, None).await;
    let brief = fx.brief("p02-draft-1");
    let hint = "- a missing test, in 2 phases: give each behaviour a criterion";
    assert!(brief.contains(hint), "{brief}");
    assert!(!brief.contains("a bug"), "{brief}");
    assert!(brief.contains("# As the run left it"), "{brief}");
    assert!(brief.contains("Write phase 2's doc"), "{brief}");
    assert!(
        brief.contains(&format!("- 01 ({DOC}) — approved")),
        "{brief}"
    );
}

#[tokio::test]
async fn a_step_keeps_to_its_agent_and_its_docs() {
    let (_guard, _home) = crate::test_home();
    let agent = AgentConfig {
        tools: Some(crate::ipc::tool_policy::ToolPolicy {
            deny: Some(vec!["run_terminal_command".into()]),
            ..Default::default()
        }),
        ..an_agent()
    };
    let protected = AiEvent::Tool(PendingCall {
        id: "protected".into(),
        thought_signature: None,
        kind: CallKind::File(FileCall::EditFile {
            path: "docs/dev/STANDARDS.md".into(),
            operation: "edit".into(),
            old_string: Some("good".into()),
            new_string: Some("bad".into()),
            content: None,
            dest_path: None,
            host: None,
            sudo: None,
        }),
    });
    let done = submit(json!({"outcome": "milestone_complete"}));
    let fx = fixture_with(
        vec![vec![protected], vec![done]],
        Ok(agent),
        "api_key = \"k\"",
    );
    let report = fx.draft("p01-draft-1").await;
    assert_eq!(report.result, OutcomeResult::MilestoneComplete);
    fx.assert_untouched();
    assert_eq!(
        fx.script.seen.lock().expect("seen")[0].1,
        ["read_file", "edit_file", "submit_phase_doc"]
    );

    let events = std::fs::read_to_string(crate::config::current_event_segment_path());
    let runs: Vec<serde_json::Value> = events
        .expect("the events")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("json"))
        .filter(|e| e["event"] == "ai_cost")
        .map(|e| e["run_id"].clone())
        .collect();
    assert_eq!(runs, [RUN, RUN], "one record a call, on the run");
}

#[tokio::test]
async fn a_torn_undo_record_parks_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture(vec![]);
    let rejected = fx.commit("src/rejected.rs", "fn no() {}\n");
    fx.reject("p01-draft-1");
    put(&fx.dir.path().join("factory").join(RUN), "undone.json", "[");
    let report = fx.draft("p01-draft-2").await;
    assert!(
        blocker_of(&report).contains("cannot tell which changes are undone"),
        "{report:?}"
    );
    assert_eq!(fx.head(), rejected, "nothing is reset on a guess");
}

/// A run whose phase 01 is drafted, dispatched twice and through its gates.
/// The second return is the commit under review.
fn reviewed_fixture(replies: Vec<Vec<AiEvent>>) -> (Fixture, String) {
    let mut fx = fixture(replies);
    let drafted = fx.commit(DOC, "# Phase 1\nThe plan.\n");
    for (n, name) in [(1, "src/one.rs"), (2, "src/two.rs")] {
        let start = serde_json::to_string(&fx.head()).expect("json");
        let step = format!("p01-dispatch-{n}");
        put(&fx.step_dir(&step), "start.json", &start);
        fx.commit(name, &format!("fn number_{n}() {{}}\n"));
    }
    assert_ne!(fx.head(), drafted);
    let gates = OutcomeResult::Gates {
        passed: true,
        summary: "build: passed\ntest: passed".into(),
    };
    fx.state.outcomes.insert("p01-draft-1".into(), the_draft());
    fx.state.outcomes.insert("p01-gates-1".into(), gates);
    fx.state.finished_steps.push("p01-gates-1".into());
    fx.state.intents.insert((1, StepKind::Dispatch), 2);
    let head = fx.head();
    (fx, head)
}

impl Fixture {
    async fn review(&self) -> StepReport {
        self.runner
            .run(&self.state, &a_step("p01-review-1", StepKind::Review), None)
            .await
    }

    /// The branch and the worktree are at `commit`, the phase doc has no
    /// review, and nothing of the reviewer's place is left.
    fn assert_no_review(&self, commit: &str) {
        assert_eq!(self.head(), commit);
        assert_eq!(git(&self.worktree, &["status", "--porcelain"]), "");
        assert_eq!(git(&self.worktree, &["rev-parse", "HEAD"]), commit);
        self.assert_no_checkout();
    }

    fn assert_no_checkout(&self) {
        assert!(!self.step_dir("p01-review-1").join("checkout").exists());
        let trees = git(&self.repo, &["worktree", "list"]);
        assert_eq!(trees.lines().count(), 2, "{trees}");
    }
}

fn verdict(verdict: &str) -> AiEvent {
    let severity = if verdict == "approved" {
        "minor"
    } else {
        "major"
    };
    AiEvent::Tool(PendingCall {
        id: "review".into(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: "submit_review".into(),
            arguments: json!({
                "verdict": verdict,
                "summary": "I read it all.",
                "findings": [
                    {"file": "src/one.rs", "line": 1, "summary": "a dull name", "severity": severity, "kind": "quality"}
                ],
                "checks_run": ["read the diff"],
            }),
        },
    })
}

#[tokio::test]
async fn a_review_is_written_into_the_phase_doc() {
    let (_guard, _home) = crate::test_home();
    for word in ["approved", "bounced"] {
        let look = command("cat src/two.rs && mkdir target && echo x > target/x");
        let (fx, commit) = reviewed_fixture(vec![vec![look], vec![verdict(word)]]);
        let report = fx.review().await;
        let head = fx.head();
        let OutcomeResult::Reviewed {
            verdict,
            commit: kept,
        } = &report.result
        else {
            panic!("expected a review, got {report:?}");
        };
        assert_eq!(format!("{verdict:?}").to_lowercase(), word);
        assert_eq!(kept.as_ref(), Some(&head));
        assert!((report.cost_usd - 2.0).abs() < 1e-9, "{}", report.cost_usd);
        assert_eq!(fx.last_commit(), (vec![DOC.to_string()], commit.clone()));
        let subject = git(&fx.repo, &["log", "-1", "--format=%s", BRANCH]);
        assert_eq!(subject, format!("docs: review phase 01: {word}"));
        assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
        fx.assert_no_checkout();

        let doc = std::fs::read_to_string(fx.worktree.join(DOC)).expect("the doc");
        assert!(
            doc.starts_with("# Phase 1\nThe plan.\n\n### Review"),
            "{doc}"
        );
        for part in [
            "(factory reviewer, m)",
            &format!("- **Verdict:** {word}"),
            "`src/one.rs:1`: a dull name",
            "- read the diff",
        ] {
            assert!(doc.contains(part), "{part}: {doc}");
        }

        let step = a_step("p01-review-1", StepKind::Review);
        let again = fx.runner.reconcile(&fx.state, &step).await.expect("kept");
        assert_eq!(again.result, report.result);
        let facts = report.facts.as_deref().expect("facts");
        assert_eq!(again.facts.as_deref(), Some(facts), "kept over a crash");
        let size = facts.size.clone().expect("the phase's size");
        assert_eq!((size.files, size.added, size.removed), (2, 2, 0));
        let kinds: Vec<_> = facts.findings.iter().map(|f| f.kind).collect();
        assert_eq!(kinds, [FindingKind::Quality]);
        assert_eq!((facts.model.as_str(), facts.used.calls), ("m", 1));
        let seen = fx.script.seen.lock().expect("seen");
        let (brief, tools) = &seen[0];
        assert_eq!(*brief, fx.brief("p01-review-1"));
        for part in ["The plan.", &commit, "passed\nbuild: passed"] {
            assert!(brief.contains(part), "{part}: {brief}");
        }
        assert_eq!(
            tools,
            &["read_file", "run_terminal_command", "submit_review"]
        );
    }
}

#[tokio::test]
async fn a_review_sees_the_whole_diff_and_no_secret() {
    let (_guard, _home) = crate::test_home();
    let key = format!("sk-ant-api03-{}", "a1B2".repeat(20));
    let mut review = verdict("approved");
    if let AiEvent::Tool(PendingCall {
        kind: CallKind::Mcp { arguments, .. },
        ..
    }) = &mut review
    {
        arguments["summary"] = json!(format!("I saw {key} in it."));
    }
    let (mut fx, _) = reviewed_fixture(vec![vec![review]]);
    fx.state.approval_notes = vec![format!("the crate is fine, {key}")];
    fx.commit(DOC, &format!("# Phase 1\nThe plan.\nUse {key}.\n"));
    let raw = std::fs::read_to_string(fx.worktree.join(DOC)).expect("the doc");
    fx.commit(".gitattributes", "* -diff\n");
    fx.commit("src/key.rs", &format!("const KEY: &str = \"{key}\";\n"));
    let report = fx.review().await;
    assert!(
        matches!(report.result, OutcomeResult::Reviewed { .. }),
        "{report:?}"
    );
    let brief = fx.brief("p01-review-1");
    for part in [
        "+fn number_1() {}",
        "+fn number_2() {}",
        "+const KEY",
        "the crate is fine, ",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    assert!(!brief.contains("+# Phase 1"), "the draft is not in it");
    assert!(!brief.contains(&key), "{brief}");
    let doc = std::fs::read_to_string(fx.worktree.join(DOC)).expect("the doc");
    let entry = doc.strip_prefix(&raw).expect("the doc is only added to");
    assert!(entry.contains("I saw "), "{entry}");
    assert!(!entry.contains(&key), "{entry}");
}

#[tokio::test]
async fn a_reviewer_that_changes_a_file_is_parked() {
    let (_guard, _home) = crate::test_home();
    for change in [
        "echo x >> src/one.rs",
        "echo x > new.rs && git add new.rs && \
         git -c user.name=r -c user.email=r@example.invalid commit -q -m mine",
    ] {
        let (fx, commit) = reviewed_fixture(vec![vec![command(change)], vec![verdict("approved")]]);
        let report = fx.review().await;
        let why = blocker_of(&report);
        assert!(why.contains("the reviewer changed 1 file(s)"), "{why}");
        fx.assert_no_review(&commit);
    }

    let (fx, commit) = reviewed_fixture(vec![]);
    let change = format!("echo x > '{}/stray.rs'", fx.worktree.display());
    *fx.script.replies.lock().expect("replies") =
        vec![vec![command(&change)], vec![verdict("approved")]];
    let report = fx.review().await;
    let why = blocker_of(&report);
    assert!(
        why.contains("the run's worktree") && why.contains("dropped-1.patch"),
        "{why}"
    );
    fx.assert_no_review(&commit);
}

#[tokio::test]
async fn a_review_without_a_verdict_leaves_nothing() {
    let (_guard, _home) = crate::test_home();
    let blocked = AiEvent::Tool(PendingCall {
        id: "review".into(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: "submit_review".into(),
            arguments: json!({"verdict": "blocked", "blocker": "the tests need a network"}),
        },
    });
    let (fx, commit) = reviewed_fixture(vec![]);
    let change = format!(
        "rm -rf .git src; echo x > {}/stray.rs",
        fx.worktree.display()
    );
    *fx.script.replies.lock().expect("replies") = vec![vec![command(&change)], vec![blocked]];
    let report = fx.review().await;
    assert_eq!(blocker_of(&report), "the tests need a network");
    assert!(report.cost_usd > 1.9);
    fx.assert_no_review(&commit);
}

#[tokio::test]
async fn a_review_that_cannot_start_parks_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let (mut fx, commit) = reviewed_fixture(vec![]);
    let outcomes = fx.state.outcomes.clone();
    for (without, says) in [
        ("p01-draft-1", "no phase doc"),
        ("p01-gates-1", "no gate results"),
    ] {
        fx.state.outcomes.remove(without);
        let report = fx.review().await;
        assert!(blocker_of(&report).contains(says), "{report:?}");
        fx.state.outcomes = outcomes.clone();
    }
    let first = fx.step_dir("p01-dispatch-1").join("start.json");
    let kept = std::fs::read(&first).expect("the start");
    std::fs::write(&first, "\"").expect("tear");
    let report = fx.review().await;
    assert!(blocker_of(&report).contains("p01-dispatch-1"), "{report:?}");
    for n in 1..=2 {
        let start = fx.step_dir(&format!("p01-dispatch-{n}")).join("start.json");
        std::fs::remove_file(start).expect("remove");
    }
    let report = fx.review().await;
    assert!(
        blocker_of(&report).contains("no diff to review"),
        "{report:?}"
    );
    fx.assert_no_review(&commit);
    std::fs::write(&first, kept).expect("write");

    // A link in the doc's place is refused before anyone pays for a review.
    std::fs::remove_file(fx.worktree.join(DOC)).expect("remove");
    std::os::unix::fs::symlink("README.md", fx.worktree.join(DOC)).expect("link");
    git(&fx.worktree, &["commit", "-q", "-a", "-m", "link"]);
    let report = fx.review().await;
    assert!(
        blocker_of(&report).contains("not a plain file"),
        "{report:?}"
    );
    assert_eq!(fx.calls(), 0);
    fx.assert_no_checkout();
}

#[tokio::test]
async fn a_review_that_was_cut_off_runs_again() {
    let (_guard, _home) = crate::test_home();
    let (fx, commit) = reviewed_fixture(vec![vec![verdict("approved")]]);
    // Cut off after its commit: the checkout and the first entry are there.
    let dir = fx.step_dir("p01-review-1");
    let start = serde_json::to_string(&commit).expect("json");
    put(&dir, "start.json", &start);
    let checkout = dir.join("checkout");
    let place = checkout.to_string_lossy();
    git(
        &fx.repo,
        &["worktree", "add", "-q", "--detach", &place, &commit],
    );
    std::fs::remove_file(checkout.join(".git")).expect("remove");
    fx.commit(DOC, "# Phase 1\nThe plan.\n\n### Review: the first try\n");

    let step = a_step("p01-review-1", StepKind::Review);
    assert!(fx.runner.reconcile(&fx.state, &step).await.is_none());
    let report = fx.review().await;
    assert!(
        matches!(report.result, OutcomeResult::Reviewed { .. }),
        "{report:?}"
    );
    assert_eq!(fx.last_commit().1, commit);
    let doc = std::fs::read_to_string(fx.worktree.join(DOC)).expect("the doc");
    assert_eq!(doc.matches("### Review").count(), 1, "{doc}");
    fx.assert_no_checkout();
}

#[tokio::test]
async fn a_review_finds_the_first_dispatch_that_started() {
    let (_guard, _home) = crate::test_home();
    let (fx, _) = reviewed_fixture(vec![vec![verdict("approved")]]);
    std::fs::remove_file(fx.step_dir("p01-dispatch-1").join("start.json")).expect("remove");
    let report = fx.review().await;
    assert!(
        matches!(report.result, OutcomeResult::Reviewed { .. }),
        "{report:?}"
    );
    let brief = fx.brief("p01-review-1");
    assert!(brief.contains("+fn number_2() {}"), "{brief}");
    assert!(!brief.contains("+fn number_1() {}"), "{brief}");
}

#[tokio::test]
async fn a_reviewer_that_moves_a_commit_is_parked() {
    let (_guard, _home) = crate::test_home();
    let me = "-c user.name=r -c user.email=r@example.invalid";
    for (change, says) in [
        (
            format!("git {me} commit -q --allow-empty -m x"),
            "its checkout",
        ),
        (format!("git {me} commit -q --amend -m x"), "its checkout"),
        (
            format!("cd RUN && git {me} commit -q --allow-empty -m x"),
            "the run's branch",
        ),
        ("git checkout -q -b other".to_string(), "its checkout"),
        (
            "cd RUN && git checkout -q -b other".to_string(),
            "the run's branch",
        ),
        (
            format!("git update-ref -d refs/heads/{BRANCH}"),
            "the run's",
        ),
        (
            "cd RUN && echo x >> src/one.rs && git add . && git show HEAD:src/one.rs > src/one.rs"
                .to_string(),
            "the run's branch",
        ),
    ] {
        let (fx, commit) = reviewed_fixture(vec![]);
        let change = change.replace("RUN", &format!("'{}'", fx.worktree.display()));
        *fx.script.replies.lock().expect("replies") =
            vec![vec![command(&change)], vec![verdict("approved")]];
        let report = fx.review().await;
        let why = blocker_of(&report);
        assert!(why.contains(says), "{change}: {why}");
        fx.assert_no_review(&commit);
    }
}

const GOES_ON: &str = "The messages above are from your own earlier steps of this milestone.";

/// A fixture whose architect has made one draft, with the replies of a second.
async fn after_a_draft() -> Fixture {
    let more = format!("printf '\\nmore\\n' >> {DOC}");
    let mut fx = fixture(vec![
        vec![write_doc(DOC)],
        vec![submit_doc()],
        vec![command(&more)],
        vec![submit_doc()],
    ]);
    let first = fx.draft("p01-draft-1").await;
    assert_eq!(first.result, the_draft());
    fx.state.architect_steps.push("p01-draft-1".into());
    fx.state.outcomes.insert("p01-draft-1".into(), first.result);
    fx
}

#[tokio::test]
async fn the_architect_remembers_its_earlier_step() {
    let (_guard, _home) = crate::test_home();
    let fx = after_a_draft().await;
    let first = fx.brief("p01-draft-1");
    assert!(!first.contains(GOES_ON), "{first}");
    assert_eq!(fx.draft("p01-draft-2").await.result, the_draft());
    let second = fx.brief("p01-draft-2");
    assert!(second.contains(GOES_ON), "{second}");

    let sent = fx.script.sent.lock().expect("sent");
    let start = &sent[2];
    assert_eq!(start.first().expect("a message").content, first);
    assert_eq!(start.last().expect("a message").content, second);
    let closing = &start[start.len() - 2];
    let results = closing.tool_results.as_ref().expect("the first result");
    assert_eq!(results[0].tool_name, "submit_phase_doc");
    assert_eq!(results[0].content, "Accepted.");
}

#[tokio::test]
async fn a_lost_transcript_starts_from_the_docs() {
    let (_guard, _home) = crate::test_home();
    for broken in [None, Some("not JSON")] {
        let fx = after_a_draft().await;
        let kept = fx.step_dir("p01-draft-1").join("transcript.json");
        std::fs::remove_file(&kept).expect("it was kept");
        if let Some(text) = broken {
            std::fs::write(&kept, text).expect("write");
        }
        assert_eq!(fx.draft("p01-draft-2").await.result, the_draft());
        let brief = fx.brief("p01-draft-2");
        assert!(!brief.contains(GOES_ON), "{brief}");
        let sent = fx.script.sent.lock().expect("sent");
        assert_eq!(sent[2].len(), 1, "the brief alone");
        assert_eq!(sent[2][0].content, brief);
    }
}

/// What a message says became of the first draft.
fn first_outcome(messages: &[Message]) -> String {
    let mut results = messages
        .iter()
        .flat_map(|m| m.tool_results.iter().flatten());
    let first = results.find(|r| r.tool_name == "submit_phase_doc");
    first.expect("the first draft's result").content.clone()
}

#[tokio::test]
async fn a_rejected_change_is_not_called_committed() {
    let (_guard, _home) = crate::test_home();
    let more = format!("printf '\\nmore\\n' >> {DOC}");
    for approved in [false, true] {
        let mut fx = fixture(vec![
            vec![write_doc(DOC), command("mkdir src && echo x > src/x.rs")],
            vec![submit_doc()],
            vec![write_doc(DOC), command(&more)],
            vec![submit_doc()],
            vec![command(&more)],
            vec![submit_doc()],
        ]);
        let first = fx.draft("p01-draft-1").await.result;
        assert!(matches!(first, OutcomeResult::Proposed { .. }), "{first:?}");
        fx.state.architect_steps.push("p01-draft-1".into());
        if approved {
            let kept = the_draft();
            fx.state.outcomes.insert("p01-draft-1".into(), kept);
        } else {
            fx.state.outcomes.insert("p01-draft-1".into(), first);
            fx.state.undo_to = Some(fx.base.clone());
        }
        let second = fx.draft("p01-draft-2").await.result;
        assert_eq!(second, the_draft());
        assert_eq!(fx.worktree.join("src/x.rs").exists(), approved);
        fx.state.architect_steps.push("p01-draft-2".into());
        fx.state.outcomes.insert("p01-draft-2".into(), second);
        fx.state.undo_to = None;
        assert_eq!(fx.draft("p01-draft-3").await.result, the_draft());

        let sent = fx.script.sent.lock().expect("sent");
        for call in [2, 4] {
            let said = first_outcome(&sent[call]);
            if approved {
                assert_eq!(said, "Accepted.");
            } else {
                let begins = "A person rejected this change, and it is undone: ";
                assert!(said.starts_with(begins), "{said}");
                assert!(said.contains("src/x.rs"), "{said}");
            }
        }
    }
}

#[tokio::test]
async fn a_step_that_is_not_put_back_does_not_say_undone() {
    let (_guard, _home) = crate::test_home();
    for (cmd, put_back) in [
        ("git init -q docs/inner", false),
        ("git checkout -q -b mine", true),
    ] {
        let fx = fixture(vec![vec![write_doc(DOC), command(cmd)], vec![submit_doc()]]);
        blocker_of(&fx.draft("p01-draft-1").await);
        let kept = fx.step_dir("p01-draft-1").join("transcript.json");
        let kept = std::fs::read_to_string(kept).expect("the transcript");
        assert_eq!(kept.contains("its file changes are undone"), put_back);
        assert_eq!(kept.contains("could not be put back"), !put_back);
    }
}

#[tokio::test]
async fn a_cut_off_draft_that_cannot_start_is_put_back() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture_with(vec![], Err("no such agent".into()), "api_key = \"k\"");
    let start = serde_json::to_string(&fx.base).expect("json");
    put(&fx.step_dir("p01-draft-1"), "start.json", &start);
    fx.commit("src/x.rs", "fn x() {}\n");
    let report = fx.draft("p01-draft-1").await;
    assert!(blocker_of(&report).contains("no such agent"), "{report:?}");
    fx.assert_untouched();
    assert!(fx.step_dir("p01-draft-1").join("dropped-1.patch").is_file());
}

const PLAN: &str = "docs/dev/milestones/M2-a-login-page";

/// `fixture` for a run from a goal, whose milestone is not there yet.
fn goal_fixture(replies: Vec<Vec<AiEvent>>) -> Fixture {
    let mut fx = fixture(replies);
    let facts = fx.state.facts.as_mut().expect("facts");
    facts.goal = Some("a login page".into());
    facts.milestone = PLAN.into();
    fx
}

fn submit_plan() -> AiEvent {
    AiEvent::Tool(PendingCall {
        id: "submit".into(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: "submit_milestone".into(),
            arguments: json!({"outcome": "written"}),
        },
    })
}

#[tokio::test]
async fn a_goal_becomes_a_milestone_that_a_person_approves() {
    let (_guard, _home) = crate::test_home();
    let readme = format!("{PLAN}/README.md");
    let mut fx = goal_fixture(vec![
        vec![write_doc(&readme)],
        vec![submit_plan()],
        vec![write_doc(&readme), command("echo x > src.rs")],
        vec![submit_plan()],
    ]);
    let step = a_step("p01-scope-1", StepKind::Scope);
    let report = fx.runner.run(&fx.state, &step, None).await;
    let OutcomeResult::Proposed {
        gate,
        detail,
        start,
        outcome,
    } = &report.result
    else {
        panic!("expected a proposal, got {:?}", report.result);
    };
    assert_eq!((*gate, start), (ParkGate::Boundary, &fx.base));
    assert_eq!(**outcome, OutcomeResult::Scoped);
    let read = format!("git -C '{}' show {BRANCH}:{readme}", fx.repo.display());
    assert!(detail.ends_with(&read), "{detail}");
    assert_eq!(fx.last_commit(), (vec![readme.clone()], fx.base.clone()));
    assert!(fx.brief("p01-scope-1").contains("a login page"));
    {
        let seen = fx.script.seen.lock().expect("seen");
        assert_eq!(
            seen[0].1.last().map(String::as_str),
            Some("submit_milestone")
        );
        let systems = fx.script.systems.lock().expect("systems");
        assert!(systems[0].contains("goal into a milestone"));
    }

    // Rejected: the plan is undone, and the next one knows of it.
    fx.state
        .outcomes
        .insert(step.step.clone(), report.result.clone());
    fx.state.architect_steps.push(step.step);
    fx.state.undo_to = Some(fx.base.clone());
    let again = a_step("p01-scope-2", StepKind::Scope);
    let report = fx.runner.run(&fx.state, &again, Some("smaller")).await;
    let OutcomeResult::Proposed { gate, detail, .. } = &report.result else {
        panic!("expected a proposal, got {:?}", report.result);
    };
    assert_eq!(*gate, ParkGate::Boundary);
    assert!(detail.contains("also changed src.rs"), "{detail}");
    assert!(detail.contains("left the docs"), "{detail}");
    assert_eq!(fx.last_commit().1, fx.base, "the first plan is undone");
    let sent = fx.script.sent.lock().expect("sent");
    let last = sent.last().expect("a call");
    let told = |text: &str| last.iter().any(|m| m.content.contains(text));
    assert!(told("undone: smaller") && told("messages above"));
}

#[tokio::test]
async fn a_plan_that_is_not_written_is_no_plan() {
    let (_guard, _home) = crate::test_home();
    let empty = format!("mkdir -p {PLAN} && touch {PLAN}/README.md");
    for first in ["true", empty.as_str()] {
        let fx = goal_fixture(vec![vec![command(first)], vec![submit_plan()]]);
        let step = a_step("p01-scope-1", StepKind::Scope);
        let report = fx.runner.run(&fx.state, &step, None).await;
        assert!(blocker_of(&report).contains(PLAN), "{report:?}");
        fx.assert_untouched();
    }
}

#[tokio::test]
async fn the_command_to_read_the_scope_works_in_a_directory_with_a_space() {
    let (_guard, _home) = crate::test_home();
    let readme = format!("{PLAN}/README.md");
    let fx = goal_fixture(vec![vec![write_doc(&readme)], vec![submit_plan()]]);
    assert!(fx.repo.to_string_lossy().contains(' '));
    let step = a_step("p01-scope-1", StepKind::Scope);
    let report = fx.runner.run(&fx.state, &step, None).await;
    let OutcomeResult::Proposed { detail, .. } = &report.result else {
        panic!("expected a proposal, got {:?}", report.result);
    };
    let (_, read) = detail.split_once("read it: ").expect("the command");
    let shown = std::process::Command::new("sh").args(["-c", read]).output();
    let shown = shown.expect("sh runs");
    let written = std::fs::read(fx.worktree.join(&readme)).expect("the plan");
    assert!(shown.status.success(), "{shown:?}");
    assert_eq!(shown.stdout, written);
}

#[tokio::test]
async fn a_plan_edits_only_the_docs() {
    let (_guard, _home) = crate::test_home();
    let readme = format!("{PLAN}/README.md");
    let fx = goal_fixture(vec![
        vec![write_doc(&readme), write_doc("src.rs")],
        vec![submit_plan()],
    ]);
    let step = a_step("p01-scope-1", StepKind::Scope);
    let report = fx.runner.run(&fx.state, &step, None).await;
    assert!(
        matches!(report.result, OutcomeResult::Proposed { .. }),
        "{report:?}"
    );
    assert_eq!(fx.last_commit(), (vec![readme], fx.base.clone()));
}
