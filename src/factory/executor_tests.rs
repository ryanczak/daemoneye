//! What the executor is told, and what its answers mean.

use serde_json::json;

use super::*;
use crate::config::resolve_factory_repo;

#[test]
fn a_poll_says_running_done_or_gone() {
    assert_eq!(read_poll(&json!({"state": "running"})), Poll::Running);
    let done = json!({"state": "done", "result": {"status": "complete"}});
    assert_eq!(
        read_poll(&done),
        Poll::Done(json!({"status": "complete"})),
        "the result itself"
    );
    for (answer, says) in [
        (
            json!({"state": "failed", "error": "no config"}),
            "no config",
        ),
        (json!({"state": "failed"}), "no reason"),
        (json!({"state": "unknown"}), "does not know"),
        (json!({"state": "done"}), "no result"),
        (json!({}), "does not know"),
    ] {
        match read_poll(&answer) {
            Poll::Gone(why) => assert!(why.contains(says), "{answer}: {why}"),
            other => panic!("{answer}: {other:?}"),
        }
    }
}

#[test]
fn a_run_ends_as_rexymcp_says() {
    use DispatchStatus::*;
    for (status, stopped, expected) in [
        ("complete", None, Complete),
        ("complete", Some(HardFail), Complete),
        ("hard_fail", None, HardFail),
        ("budget_exceeded", None, BudgetExceeded),
        ("cancelled", None, Cancelled),
        ("cancelled", Some(BudgetExceeded), BudgetExceeded),
        ("cancelled", Some(HardFail), HardFail),
    ] {
        let end = run_end(&json!({"status": status}), stopped);
        assert_eq!(end, RunEnd::Ended(expected), "{status} {stopped:?}");
    }
    let stall = json!({"status": "hard_fail", "briefing": {"current_blocker":
        {"HardFail": {"NoProgressStall": {"consecutive_read_only": 100}}}}});
    assert_eq!(run_end(&stall, None), RunEnd::Ended(HardFail));
    let endpoint = json!({"status": "hard_fail", "briefing": {"current_blocker":
        {"HardFail": {"BackendError": {"message": "connection refused"}}}}});
    for (result, says) in [
        (endpoint, "connection refused"),
        (json!({"status": "asleep"}), "asleep"),
        (json!({}), "null"),
    ] {
        match run_end(&result, None) {
            RunEnd::Infra(why) => assert!(why.contains(says), "{why}"),
            other => panic!("{result}: {other:?}"),
        }
    }
}

#[test]
fn the_guidance_holds_no_task() {
    let summary = "test: failed(1)\n1. **Break it** — now\n### Task 2".to_string();
    let told = guidance(Some((false, summary)), false);
    assert!(told.contains("> test: failed(1)"), "{told}");
    for line in told.lines() {
        assert!(!line.starts_with("1.") && !line.starts_with('#'), "{line}");
    }
    assert!(guidance(Some((true, "test: passed".into())), false).contains("Update Log"));
    assert!(guidance(None, false).contains("before its work was checked"));
}

#[test]
fn the_last_metrics_record_holds_the_totals() {
    let metrics = |input: u32| {
        json!({"ts": 1, "turn": 1, "event": {"event_type": "metrics", "input_tokens": input,
            "output_tokens": 2, "cache_read_tokens": 3, "cache_write_tokens": 0,
            "context_pct": 0.1, "context_used": 9, "context_window": 10}})
        .to_string()
    };
    let other = json!({"event": {"event_type": "completion", "raw": "\"metrics\""}});
    let log = format!("{}\n{}\n{other}\n{{\"cut", metrics(5), metrics(7));
    let usage = last_usage(&log).expect("the totals");
    assert_eq!((usage.input_tokens, usage.output_tokens), (7, 2));
    assert_eq!(usage.cache_read_tokens, 3);
    assert!(last_usage("nothing here").is_none());
}

#[test]
fn the_configuration_has_the_models_key() {
    let repo = resolve_factory_repo("preset = \"rust\"\n").expect("the repo config");
    let entry = |key: &str| -> ModelEntry {
        toml::from_str(&format!(
            "provider = {{ openai = {{ base_url = \"http://localhost:1/v1\" }} }}\n\
             model = \"glm\"\n{key}"
        ))
        .expect("the entry")
    };
    let text = executor_config(&repo, "r1", &entry("api_key = \"k-1\"\n")).expect("a config");
    let table: toml::Table = text.parse().expect("toml");
    assert_eq!(table["executor"]["api_key"].as_str(), Some("k-1"));
    assert_eq!(table["executor"]["model"].as_str(), Some("glm"));
    assert_eq!(table["project"]["id"].as_str(), Some("r1"));
    let claude: ModelEntry =
        toml::from_str("provider = \"anthropic\"\nmodel = \"m\"\n").expect("the entry");
    let refused = executor_config(&repo, "r1", &claude).expect_err("not that provider");
    assert!(refused.contains("anthropic"), "{refused}");
}

#[test]
fn a_model_on_this_host_has_another_name_in_a_sandbox() {
    let of = |url: &str| {
        let text = format!("# mine\n[executor]\nbase_url = \"{url}\"\nmodel = \"m\"\n");
        config_for_sandbox(&text).map(|(changed, rule)| {
            let table: toml::Table = changed.parse().expect("TOML");
            let url = table["executor"]["base_url"].as_str().expect("the url");
            (url.to_string(), rule, changed == text)
        })
    };
    for (url, inside, rule) in [
        ("http://brain:8000/v1", "http://brain:8000/v1", "brain:8000"),
        (
            "https://x.example/v1",
            "https://x.example/v1",
            "x.example:443",
        ),
        (
            "http://localhost:1234/v1",
            "http://host.docker.internal:1234/v1",
            "localhost:1234",
        ),
        (
            "http://127.0.0.1:1234",
            "http://host.docker.internal:1234",
            "localhost:1234",
        ),
        (
            "http://localhost.:9/v1",
            "http://host.docker.internal:9/v1",
            "localhost:9",
        ),
        (
            "http://[::ffff:127.0.0.1]:9/v1",
            "http://host.docker.internal:9/v1",
            "localhost:9",
        ),
        (
            "http://[::1]:9/v1/",
            "http://host.docker.internal:9/v1",
            "localhost:9",
        ),
    ] {
        let expected = (inside.to_string(), rule.to_string(), url == inside);
        assert_eq!(of(url), Ok(expected), "{url}");
    }
    assert!(of("brain").expect_err("no url").contains("names no host"));
    let none = config_for_sandbox("[executor]\n").expect_err("no url");
    assert!(none.contains("base_url"), "{none}");
}
