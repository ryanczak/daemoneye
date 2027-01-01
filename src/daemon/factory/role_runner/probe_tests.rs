//! The keys' tests: a model double for each role's call; no provider is called.

use super::*;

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

/// The agents, each with its model.
fn agents_with(models: [(&'static str, &'static str); 3]) -> Arc<LoadAgent> {
    Arc::new(move |name| {
        let (_, model) = (models.iter())
            .find(|(role, _)| name.ends_with(role))
            .ok_or("no such agent")?;
        let agent = format!("name = \"{name}\"\nprompt = \"You.\"\nmodel = \"{model}\"\n");
        Ok(toml::from_str(&agent).expect("the agent"))
    })
}

/// A fixture whose architect's and reviewer's model does `agents`, and the
/// executor's `glm`.
fn keys_fixture(agents: Does, glm: Does) -> Fixture {
    let mut fx = fixture(vec![]);
    let roles = [
        ("architect", "opus"),
        ("reviewer", "opus"),
        ("executor", "glm"),
    ];
    fx.runner.load_agent = agents_with(roles);
    fx.set(|config| {
        let mut entry = config.models["opus"].clone();
        entry.model = "glm".into();
        config.models.insert("glm".into(), entry);
    });
    let script = Arc::clone(&fx.script);
    fx.runner.make_client = Arc::new(move |entry| {
        let does = if entry.model == "m" { agents } else { glm };
        Box::new(KeyClient(does, Arc::clone(&script)))
    });
    fx
}

/// Each role's error, in the order of the roles.
async fn errors(fx: &Fixture) -> Vec<Option<String>> {
    let probes = fx.runner.probe().await;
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
    fx.set(|config| {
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
    fx.set(|config| {
        config.models.remove("opus");
        config.models.remove("glm");
    });
    let found = errors(&fx).await;
    let text = |i: usize| found[i].clone().unwrap_or_default();
    assert!(text(0).contains("there is no [models.opus]"), "{found:?}");
    assert!(text(2).contains("there is no [models.glm]"), "{found:?}");
    assert!(fx.script.seen.lock().expect("seen").is_empty());
}

#[tokio::test]
async fn past_the_spend_cap_no_model_is_called() {
    let (_guard, _home) = crate::test_home();
    let mut fx = keys_fixture(Does::Answers, Does::Answers);
    fx.set(|config| config.budget.max_cost_per_day = 1.0);
    assert_eq!(errors(&fx).await, [None, None, None], "nothing spent yet");
    let found = errors(&fx).await;
    assert!(found.iter().all(Option::is_some), "{found:?}");
    assert_eq!(fx.script.seen.lock().expect("seen").len(), 3);
}

/// Gives the reviewer an agent and a model of its own.
fn with_own_reviewer(fx: &mut Fixture, does: Does) {
    let roles = [
        ("architect", "opus"),
        ("reviewer", "rev"),
        ("executor", "glm"),
    ];
    fx.runner.load_agent = agents_with(roles);
    fx.set(|config| {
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
    let probes = fx.runner.probe().await;
    let failed: Vec<_> = probes.iter().map(|p| p.error.is_some()).collect();
    assert_eq!(failed, [false, true, false], "{probes:?}");
    let models: Vec<_> = probes.iter().map(|p| p.model.as_str()).collect();
    assert_eq!(models, ["opus", "rev", "glm"]);
}

#[tokio::test]
async fn an_executor_without_a_key_is_named() {
    let (_guard, _home) = crate::test_home();
    let mut fx = keys_fixture(Does::Answers, Does::Answers);
    fx.set(|config| {
        let entry = config.models.get_mut("glm").expect("the model");
        entry.api_key = Some(crate::config::Secret::literal(""));
    });
    let present = fx.runner.roles().await[2].error.clone();
    let tried = errors(&fx).await[2].clone();
    for error in [present, tried] {
        let error = error.expect("the key is missing");
        assert!(error.contains("[models.glm]"), "{error}");
        assert!(error.contains("no API key"), "{error}");
    }
    let calls = fx.script.seen.lock().expect("seen").len();
    assert_eq!(calls, 2, "the executor's model is not called");

    fx.set(|config| {
        let entry = config.models.get_mut("glm").expect("the model");
        entry.provider = crate::config::ModelProvider::Lmstudio(Default::default());
        entry.api_key = None;
    });
    assert_eq!(errors(&fx).await[2], None, "a local model needs none");
}

#[test]
fn doctor_sees_every_role() {
    let (_guard, _home) = crate::test_home();
    let found = super::probe::roles_present(&Config::default());
    let names: Vec<_> = found.iter().map(|(role, _)| role.as_str()).collect();
    assert_eq!(names, ["architect", "reviewer", "executor"]);
    assert!(found.iter().all(|(_, model)| model.is_err()), "{found:?}");
}
