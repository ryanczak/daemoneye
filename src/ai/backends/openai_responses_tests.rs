use super::*;
use crate::ai::ReasoningEffort;
use crate::ai::types::ToolCall;

/// Feed every `data: ` payload of a fixture `.sse` file, parsed, to
/// `on_frame`, then call `on_stream_end`, and return the events plus the
/// usage the handler accumulated.
fn run_fixture(path: &str) -> (Vec<AiEvent>, TokenBreakdown) {
    let raw = std::fs::read_to_string(path).expect("fixture readable");
    let mut handler = ResponsesFrameHandler::new("gpt-6.3-astra");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut first_token_seen = false;
    let mut usage = TokenBreakdown::default();
    for line in raw.lines() {
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let v: Value = serde_json::from_str(data).expect("fixture payload parses");
        handler
            .on_frame(&v, &tx, &mut first_token_seen, &mut usage)
            .expect("fixture frames are handled");
    }
    handler.on_stream_end(&tx);
    drop(tx);
    let events: Vec<AiEvent> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    (events, usage)
}

fn tool_events(events: &[AiEvent]) -> Vec<&AiEvent> {
    events
        .iter()
        .filter(|e| matches!(e, AiEvent::Tool(_) | AiEvent::ToolCall { .. }))
        .collect()
}

#[test]
fn the_responses_stream_emits_the_tool_call_and_its_reasoning() {
    let (events, usage) = run_fixture("tests/fixtures/openai/responses/reasoning-tool-call.sse");
    let tools = tool_events(&events);
    assert_eq!(tools.len(), 1, "exactly one tool call, got {events:?}");
    let AiEvent::Tool(call) = tools[0] else {
        unreachable!("filtered above")
    };
    assert_eq!(call.id(), "call_f0d9645c2048491eab0887dc8ca2a7eb");
    assert_eq!(call.wire_name(), "list_shells");
    let sig = call
        .thought_signature()
        .expect("the reasoning items are attached as the signature");
    let sig: Value = serde_json::from_str(sig).expect("signature parses");
    let items = sig["openai_reasoning"].as_array().expect("reasoning array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["type"], "reasoning");
    assert_eq!(
        items[0]["id"],
        "rs_06f19fc6c51fc3cf016b30686c8f2087d0a096e1b7f22d4eab"
    );
    assert_eq!(items[0]["encrypted_content"], "gAAAAA-fixture-placeholder");

    assert_eq!(usage.input_tokens, 84, "input 84");
    assert_eq!(usage.cache_read_tokens, 0, "cache read 0");
    assert_eq!(usage.output_tokens, 78, "output 78");

    assert!(
        !events.iter().any(|e| matches!(e, AiEvent::Token(_))),
        "a reasoning + tool-call stream has no visible text"
    );
}

#[test]
fn the_responses_stream_streams_the_answer_text() {
    let (events, usage) = run_fixture("tests/fixtures/openai/responses/text-answer.sse");
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            AiEvent::Token(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "397 done", "tokens join to the answer text");
    assert!(tool_events(&events).is_empty(), "no tool call");
    assert_eq!(usage.input_tokens, 179, "input 179");
    assert_eq!(usage.output_tokens, 6, "output 6");
}

#[test]
fn a_tool_call_without_reasoning_has_no_signature() {
    let (events, _usage) = run_fixture("tests/fixtures/openai/responses/tool-call.sse");
    let tools = tool_events(&events);
    assert_eq!(tools.len(), 1);
    let AiEvent::Tool(call) = tools[0] else {
        unreachable!("filtered above")
    };
    assert_eq!(call.wire_name(), "list_shells");
    assert_eq!(
        call.thought_signature(),
        None,
        "no reasoning item streamed, so no signature"
    );
}

#[test]
fn the_history_round_trips_into_responses_input() {
    let (events, _) = run_fixture("tests/fixtures/openai/responses/reasoning-tool-call.sse");
    let tools = tool_events(&events);
    let AiEvent::Tool(call) = tools[0] else {
        unreachable!("filtered above")
    };
    let sig = call
        .thought_signature()
        .expect("signature present")
        .to_string();
    let history = vec![
        Message {
            role: "user".to_string(),
            content: "First work out, step by step, which of 391, 397 and 403 is prime. Then call list_shells once. Then reply with the prime and the word done.".to_string(),
            tool_calls: None,
            tool_results: None,
            turn: None,
        },
        Message {
            role: "assistant".to_string(),
            content: String::new(),
            tool_calls: Some(vec![ToolCall {
                id: call.id().to_string(),
                name: call.wire_name().to_string(),
                arguments: "{}".to_string(),
                thought_signature: Some(sig),
            }]),
            tool_results: None,
            turn: None,
        },
        Message {
            role: "user".to_string(),
            content: String::new(),
            tool_calls: None,
            tool_results: Some(vec![crate::ai::ToolResult {
                tool_call_id: call.id().to_string(),
                tool_name: call.wire_name().to_string(),
                content: "s0 (idle)".to_string(),
            }]),
            turn: None,
        },
    ];
    let input = convert_input(history);

    let expected: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string("tests/fixtures/openai/responses/round-trip-input.json")
            .expect("fixture readable"),
    )
    .expect("fixture parses");
    // The fixture's function_call item carries `id` and `status`, which the
    // API gave back but the replay does not send; both sides are compared
    // with those two fields removed.
    let strip = |item: &Value| -> Value {
        let mut v = item.clone();
        if v["type"] == "function_call" {
            v.as_object_mut()
                .expect("object")
                .retain(|k, _| k != "id" && k != "status");
        }
        v
    };
    for (got, want) in input.iter().zip(expected.iter()) {
        assert_eq!(
            strip(got),
            strip(want),
            "item mismatch:\ngot {got}\nwant {want}"
        );
    }
    assert_eq!(input.len(), expected.len(), "item count");
}

#[test]
fn responses_usage_splits_cached_and_written_input() {
    let usage: Value = serde_json::json!({
        "input_tokens": 1000,
        "input_tokens_details": {"cached_tokens": 600, "cache_write_tokens": 100},
        "output_tokens": 50
    });
    let breakdown = parse_responses_usage(usage.as_object().expect("object"));
    assert_eq!(breakdown.input_tokens, 300);
    assert_eq!(breakdown.cache_read_tokens, 600);
    assert_eq!(breakdown.cache_write_tokens, 100);
    assert_eq!(breakdown.output_tokens, 50);
    assert_eq!(
        breakdown.input_tokens + breakdown.cache_read_tokens + breakdown.cache_write_tokens,
        1000,
        "the three input buckets sum to input_tokens"
    );
}

#[test]
fn an_incomplete_response_says_why() {
    let frame = serde_json::json!({
        "type": "response.incomplete",
        "response": {
            "incomplete_details": {"reason": "max_output_tokens"},
            "usage": {"input_tokens": 4000, "output_tokens": 8192}
        }
    });
    let mut handler = ResponsesFrameHandler::new("gpt-6.3-astra");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut first_token_seen = false;
    let mut usage = TokenBreakdown::default();
    handler
        .on_frame(&frame, &tx, &mut first_token_seen, &mut usage)
        .expect("handled");
    drop(tx);
    let events: Vec<AiEvent> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert_eq!(usage.input_tokens, 4000, "the usage is taken");
    assert_eq!(usage.output_tokens, 8192);
    assert_eq!(events.len(), 1, "exactly one event: {events:?}");
    assert!(
        matches!(events[0], AiEvent::Truncated),
        "exactly one Truncated, no Notice: {events:?}"
    );
}

#[test]
fn an_incomplete_response_for_another_reason_names_it() {
    let frame = serde_json::json!({
        "type": "response.incomplete",
        "response": {
            "incomplete_details": {"reason": "max_messages"},
            "usage": {"input_tokens": 2500, "output_tokens": 100}
        }
    });
    let mut handler = ResponsesFrameHandler::new("gpt-6.3-astra");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut first_token_seen = false;
    let mut usage = TokenBreakdown::default();
    handler
        .on_frame(&frame, &tx, &mut first_token_seen, &mut usage)
        .expect("handled");
    drop(tx);
    let events: Vec<AiEvent> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    let notices: Vec<&String> = events
        .iter()
        .filter_map(|e| match e {
            AiEvent::Notice(n) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(notices.len(), 1, "exactly one notice, got {events:?}");
    assert!(
        notices[0].contains("max_messages"),
        "the notice names the reason: {}",
        notices[0]
    );
    assert_eq!(usage.input_tokens, 2500, "the usage is taken");
    assert_eq!(usage.output_tokens, 100);
}

#[test]
fn a_failed_response_ends_with_its_error() {
    let failed = serde_json::json!({
        "type": "response.failed",
        "response": {"error": {"code": "invalid_request_error", "message": "the input is malformed"}}
    });
    let mut handler = ResponsesFrameHandler::new("gpt-6.3-astra");
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut first_token_seen = false;
    let mut usage = TokenBreakdown::default();
    let err = handler
        .on_frame(&failed, &tx, &mut first_token_seen, &mut usage)
        .expect_err("a failed response is an error");
    assert!(
        err.to_string().contains("the input is malformed"),
        "the error names the message: {err}"
    );
    assert!(
        err.downcast_ref::<TransientProviderError>().is_none(),
        "a non-transient code stays fatal"
    );

    let error_frame = serde_json::json!({
        "type": "error",
        "message": "overloaded",
        "code": "server_error"
    });
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let err = handler
        .on_frame(&error_frame, &tx, &mut first_token_seen, &mut usage)
        .expect_err("an error frame is an error");
    assert!(
        err.downcast_ref::<TransientProviderError>().is_some(),
        "server_error is transient and wrapped: {err}"
    );
}

#[test]
fn the_responses_body_is_stateless_and_flat() {
    let chat_tools = json!([
        {"type": "function", "function": {
            "name": "list_shells",
            "description": "List the open shells.",
            "parameters": {"type": "object", "properties": {}}
        }},
        {"type": "function", "function": {
            "name": "run_terminal_command",
            "description": "Run a command.",
            "parameters": {"type": "object", "properties": {"command": {"type": "string"}}}
        }}
    ]);
    let body = request_body(
        "gpt-6.3-astra",
        "You are a terse assistant.",
        vec![Message {
            role: "user".to_string(),
            content: "hi".to_string(),
            tool_calls: None,
            tool_results: None,
            turn: None,
        }],
        8192,
        Some(&chat_tools),
        None,
    );
    assert_eq!(body["store"], false);
    assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(body["instructions"], "You are a terse assistant.");
    assert_eq!(body["max_output_tokens"], 8192);
    assert!(
        body.get("reasoning").is_none(),
        "an unset effort sends no reasoning key: {body}"
    );
    let rendered = serde_json::to_string(&body).expect("serialises");
    for absent in [
        "messages",
        "stream_options",
        "max_tokens",
        "max_completion_tokens",
    ] {
        assert!(
            !rendered.contains(absent),
            "a Responses body carries no chat-completions key '{absent}': {rendered}"
        );
    }
    let tools = body["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 2);
    for tool in tools {
        assert_eq!(tool["type"], "function");
        assert!(tool["name"].is_string(), "name at the top level: {tool}");
        assert!(
            tool["parameters"].is_object(),
            "parameters at the top level"
        );
        assert_eq!(tool["strict"], false, "strict pinned false: {tool}");
        assert!(
            tool.get("function").is_none(),
            "no nested function key: {tool}"
        );
    }

    let bare = request_body("gpt-6.3-astra", "sys", vec![], 8192, None, None);
    assert!(bare.get("tools").is_none(), "no tools key without tools");
    assert!(bare.get("include").is_none(), "no include without tools");
}

#[test]
fn a_set_effort_is_sent_as_the_reasoning_object() {
    let body = request_body(
        "gpt-6.3-astra",
        "sys",
        vec![],
        8192,
        None,
        Some(ReasoningEffort::Medium),
    );
    assert_eq!(
        body["reasoning"],
        json!({"effort": "medium"}),
        "the effort goes out as reasoning.effort: {body}"
    );
    assert!(bare_keys_absent(&body, &["tools", "include"]));
}

#[test]
fn an_unset_effort_sends_no_reasoning_key() {
    let body = request_body("gpt-6.3-astra", "sys", vec![], 8192, None, None);
    assert!(
        body.get("reasoning").is_none(),
        "an unset effort leaves the model's default: {body}"
    );
}

fn bare_keys_absent(body: &Value, keys: &[&str]) -> bool {
    keys.iter().all(|k| body.get(*k).is_none())
}

#[test]
fn only_api_openai_com_uses_responses() {
    assert!(uses_responses_api("https://api.openai.com/v1"));
    assert!(!uses_responses_api("http://localhost:11434/v1"));
    assert!(!uses_responses_api("http://localhost:1234/v1"));
    assert!(!uses_responses_api("https://example.com/v1"));
}
