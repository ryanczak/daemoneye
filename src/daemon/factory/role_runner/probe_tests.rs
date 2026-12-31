//! The keys' tests: a model double for each role's call; no provider is called.

use super::*;
use crate::daemon::factory::role_runner::probe::roles_present;

/// What a model does with its one call.
#[derive(Clone, Copy, Debug)]
enum Does {
    Answers,
    Refuses(&'static str),
    BreaksOff,
    EndsInError,
    Hangs,
}

struct KeyClient(Does, Arc<Script>);

#[async_trait]
impl AiClient for KeyClient {
    async fn chat(
        &self,
        system: &str,
        messages: Vec<Message>,
        tx: UnboundedSender<AiEvent>,
        use_tools: bool,
        tools: ToolSelection,
    ) -> anyhow::Result<()> {
        assert!(use_tools, "a role's calls have tools");
        match self.0 {
            Does::Answers => {
                self.1.replies.lock().expect("replies").push(vec![]);
                let same = ScriptedClient(Arc::clone(&self.1));
                return same.chat(system, messages, tx, use_tools, tools).await;
            }
            Does::Refuses(why) => anyhow::bail!("{why}"),
            Does::BreaksOff => tx.send(AiEvent::Token("rea".into())).expect("heard"),
            Does::EndsInError => tx.send(AiEvent::Error("overloaded".into())).expect("heard"),
            Does::Hangs => std::future::pending().await,
        }
        Ok(())
    }
}

/// A fixture whose agents' model does `agents`, and the executor's `glm`.
fn keys_fixture(agents: Does, glm: Does) -> Fixture {
    let mut fx = fixture(vec![]);
    let script = Arc::clone(&fx.script);
    fx.runner.make_client = Arc::new(move |entry| {
        let does = if entry.model == "m" { agents } else { glm };
        Box::new(KeyClient(does, Arc::clone(&script)))
    });
    fx
}

fn reconfigure(fx: &mut Fixture, change: impl FnOnce(&mut Config)) {
    let mut config = (*fx.runner.config.current()).clone();
    change(&mut config);
    fx.runner.config = Arc::new(ConfigHandle::new(config));
}

/// Each role's error, in the order of the roles.
async fn errors(fx: &Fixture) -> Vec<Option<String>> {
    let probes = fx.runner.probe(Some(&fx.repo)).await;
    let roles: Vec<_> = probes.iter().map(|p| p.role.as_str()).collect();
    assert_eq!(roles, ["architect", "reviewer", "executor"]);
    probes.into_iter().map(|p| p.error).collect()
}

#[tokio::test]
async fn each_role_is_tried_once_with_a_tool_and_its_cost_counts() {
    let (_guard, _home) = crate::test_home();
    let fx = keys_fixture(Does::Answers, Does::Answers);
    assert_eq!(errors(&fx).await, [None, None, None]);
    let seen = fx.script.seen.lock().expect("seen").clone();
    assert_eq!(seen.len(), 3);
    for (_, tools) in seen {
        assert_eq!(tools, ["submit_phase_doc"]);
    }
    let spent = fx.runner.spend.spent_today();
    assert!((spent - 3.0).abs() < 1e-9, "one dollar a call: {spent}");
}

#[tokio::test(start_paused = true)]
async fn a_call_that_does_not_end_well_is_a_failure() {
    let (_guard, _home) = crate::test_home();
    for (does, why) in [
        (Does::Refuses("401 invalid x-api-key"), "401 invalid"),
        (Does::BreaksOff, "broke off"),
        (Does::EndsInError, "overloaded"),
        (Does::Hangs, "no answer in 120 s"),
    ] {
        let fx = keys_fixture(does, Does::Answers);
        let limit = std::time::Duration::from_secs(3600);
        let found = tokio::time::timeout(limit, errors(&fx)).await;
        let found = found.expect("a call has a limit");
        for error in &found[..2] {
            let error = error.as_deref().unwrap_or_default();
            assert!(error.contains(why), "{does:?}: {error}");
        }
        assert_eq!(found[2], None, "the executor's model is another");
    }
}

#[tokio::test]
async fn an_error_does_not_show_the_key() {
    let (_guard, _home) = crate::test_home();
    let one_like_a_key = format!("sk-ant-api03-{}", "aB3".repeat(31));
    let quoted = format!("bad key plain-word-key, and {one_like_a_key}");
    let quoted: &'static str = Box::leak(quoted.into_boxed_str());
    let mut fx = keys_fixture(Does::Refuses(quoted), Does::Answers);
    reconfigure(&mut fx, |config| {
        let entry = config.models.get_mut("opus").expect("the model");
        entry.api_key = Some(crate::config::Secret::literal("plain-word-key"));
    });
    let error = errors(&fx).await[0].clone().expect("refused");
    assert!(error.contains("bad key"), "{error}");
    assert!(!error.contains("plain-word-key"), "{error}");
    assert!(!error.contains(&one_like_a_key), "{error}");
}

#[tokio::test]
async fn what_a_role_lacks_needs_no_call() {
    let (_guard, _home) = crate::test_home();
    let mut fx = keys_fixture(Does::Answers, Does::Answers);
    reconfigure(&mut fx, |config| {
        config.models.remove("opus");
        config.factory.roles.executor_model = Some("gone".into());
    });
    let found = errors(&fx).await;
    let text = |i: usize| found[i].clone().unwrap_or_default();
    assert!(text(0).contains("there is no [models.opus]"), "{found:?}");
    assert!(text(2).contains("gone"), "{found:?}");
    fx.runner.base_env = vec![("PATH".into(), "/nowhere".into())];
    let found = errors(&fx).await;
    assert!(
        found[2].as_deref().is_some_and(|e| e.contains("PATH")),
        "{found:?}"
    );
    assert!(fx.script.seen.lock().expect("seen").is_empty());
}

#[tokio::test]
async fn past_the_spend_cap_no_model_is_called() {
    let (_guard, _home) = crate::test_home();
    let mut fx = keys_fixture(Does::Answers, Does::Answers);
    reconfigure(&mut fx, |config| config.budget.max_cost_per_day = 1.0);
    assert_eq!(errors(&fx).await, [None, None, None], "nothing spent yet");
    let found = errors(&fx).await;
    assert!(found.iter().all(Option::is_some), "{found:?}");
    assert_eq!(fx.script.seen.lock().expect("seen").len(), 3);
}

#[tokio::test]
async fn the_repositorys_own_executor_is_tried_and_gets_no_other_key() {
    let (_guard, _home) = crate::test_home();
    let mut fx = keys_fixture(Does::Answers, Does::Answers);
    reconfigure(&mut fx, |config| config.factory.roles.executor_model = None);
    let found = errors(&fx).await;
    assert!(
        found[2]
            .as_deref()
            .is_some_and(|e| e.contains("rexymcp.toml")),
        "{found:?}"
    );
    let tried = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&tried);
    let script = Arc::clone(&fx.script);
    fx.runner.make_client = Arc::new(move |entry| {
        if entry.model == "own" {
            let at = (entry.effective_base_url(), entry.resolve_api_key());
            sink.lock().expect("tried").push(at);
        }
        Box::new(KeyClient(Does::Answers, Arc::clone(&script)))
    });
    let own = "[executor]\nprovider = \"openai\"\nmodel = \"own\"\n\
         base_url = \"http://localhost:7/v1\"\n";
    put(&fx.repo, "rexymcp.toml", own);
    assert_eq!(errors(&fx).await[2], None);
    put(
        &fx.repo,
        "rexymcp.toml",
        &format!("{own}api_key = \"theirs\"\n"),
    );
    assert_eq!(errors(&fx).await[2], None);
    let at = "http://localhost:7/v1".to_string();
    assert_eq!(
        *tried.lock().expect("tried"),
        [
            (at.clone(), "local".to_string()),
            (at, "theirs".to_string())
        ],
        "a missing key is never the person's OpenAI key"
    );
}

#[test]
fn doctor_reads_what_is_there() {
    let (_guard, _home) = crate::test_home();
    let config: Config = toml::from_str("[factory.roles]\nexecutor_model = \"glm\"\n").expect("ok");
    let found = roles_present(&config, false);
    let names: Vec<_> = found.iter().map(|(role, _)| role.as_str()).collect();
    assert_eq!(names, ["architect", "reviewer", "executor"]);
    assert!(found.iter().all(|(_, model)| model.is_err()), "{found:?}");
    let own = roles_present(&Config::default(), true);
    assert!(own[2].1.as_ref().is_ok_and(|m| m.contains("rexymcp.toml")));
}

/// Gives the reviewer an agent and a model of its own.
fn with_own_reviewer(fx: &mut Fixture, does: Does) {
    fx.runner.load_agent = Arc::new(|name| {
        let model = if name == "factory-reviewer" {
            "rev"
        } else {
            "opus"
        };
        let agent = format!("name = \"{name}\"\nprompt = \"You.\"\nmodel = \"{model}\"\n");
        Ok(toml::from_str(&agent).expect("the agent"))
    });
    reconfigure(fx, |config| {
        let mut entry = config.models["opus"].clone();
        entry.model = "r".into();
        config.models.insert("rev".into(), entry);
    });
    let script = Arc::clone(&fx.script);
    fx.runner.make_client = Arc::new(move |entry| {
        let does = if entry.model == "r" {
            does
        } else {
            Does::Answers
        };
        Box::new(KeyClient(does, Arc::clone(&script)))
    });
}

#[tokio::test]
async fn each_role_is_tried_with_its_own_model() {
    let (_guard, _home) = crate::test_home();
    let mut fx = keys_fixture(Does::Answers, Does::Answers);
    with_own_reviewer(&mut fx, Does::Refuses("401 not this one"));
    let probes = fx.runner.probe(Some(&fx.repo)).await;
    let failed: Vec<_> = probes.iter().map(|p| p.error.is_some()).collect();
    assert_eq!(failed, [false, true, false], "{probes:?}");
    let models: Vec<_> = probes.iter().map(|p| p.model.as_str()).collect();
    assert_eq!(models, ["opus", "rev", "glm"]);
}

#[tokio::test]
async fn an_executor_without_a_key_is_named() {
    let (_guard, _home) = crate::test_home();
    let mut fx = keys_fixture(Does::Answers, Does::Answers);
    reconfigure(&mut fx, |config| {
        let entry = config.models.get_mut("glm").expect("the model");
        entry.api_key = Some(crate::config::Secret::literal(""));
    });
    let config = fx.runner.config.current();
    let present = roles_present(&config, true)[2].1.clone();
    let tried = errors(&fx).await[2].clone();
    for error in [present.err(), tried] {
        let error = error.expect("the key is missing");
        assert!(error.contains("[models.glm]"), "{error}");
        assert!(error.contains("no API key"), "{error}");
    }
    let calls = fx.script.seen.lock().expect("seen").len();
    assert_eq!(calls, 2, "the executor's model is not called");

    reconfigure(&mut fx, |config| {
        let entry = config.models.get_mut("glm").expect("the model");
        entry.provider = crate::config::ModelProvider::Lmstudio(Default::default());
        entry.api_key = None;
    });
    assert_eq!(errors(&fx).await[2], None, "a local model needs none");
}

/// The executor's probe with the `rexymcp.toml` that `make` puts in the
/// repository. A blocked read never comes back, so it has its own thread.
fn probe_of(make: impl FnOnce(&Path, &Path)) -> crate::ipc::FactoryKeyProbe {
    let mut fx = keys_fixture(Does::Refuses("no"), Does::Refuses("called"));
    reconfigure(&mut fx, |config| config.factory.roles.executor_model = None);
    make(&fx.repo.join("rexymcp.toml"), fx.dir.path());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let mut probes = runtime.block_on(fx.runner.probe(Some(&fx.repo)));
        let _ = tx.send(probes.pop().expect("the executor"));
    });
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .expect("the probe ends")
}

#[test]
fn a_rexymcp_toml_that_is_no_plain_file_is_refused() {
    let (_guard, _home) = crate::test_home();
    let link = probe_of(|file, dir| {
        put(
            dir,
            "elsewhere.toml",
            "[executor]\nmodel = \"own\"\nbase_url = \"http://localhost:7/v1\"\n",
        );
        std::os::unix::fs::symlink(dir.join("elsewhere.toml"), file).expect("link");
    });
    let huge = probe_of(|file, _| {
        let made = std::fs::File::create(file).expect("file");
        made.set_len(9 * 1024 * 1024).expect("sparse");
    });
    let pipe = probe_of(|file, _| {
        let made = std::process::Command::new("mkfifo").arg(file).status();
        assert!(made.expect("mkfifo").success());
    });
    for (probe, why) in [
        (link, "outside the checkout"),
        (huge, "over the 8 MiB"),
        (pipe, "not a regular file"),
    ] {
        let error = probe.error.expect("refused");
        assert!(error.contains("rexymcp.toml"), "{error}");
        assert!(error.contains(why), "{error}");
        assert!(!error.contains("run_terminal_command"), "{error}");
    }
}

#[tokio::test]
async fn daemoneyes_own_executor_is_proven_as_the_agent_it_is() {
    let (_guard, _home) = crate::test_home();
    let mut fx = keys_fixture(Does::Answers, Does::Refuses("called"));
    reconfigure(&mut fx, |config| config.factory.executor.native = true);
    // rexyMCP is not needed.
    fx.runner.base_env = vec![("PATH".into(), "/nowhere".into())];
    let probes = fx.runner.probe(None).await;
    let roles: Vec<_> = (probes.iter())
        .map(|p| (p.role.as_str(), p.model.as_str(), p.error.is_none()))
        .collect();
    let expected = ["architect", "reviewer", "executor"].map(|role| (role, "opus", true));
    assert_eq!(roles, expected);
    let config = fx.runner.config.current();
    let found = roles_present(&config, false);
    assert_eq!(found.len(), 3);
    assert_eq!(found[2].0, "executor");
}
