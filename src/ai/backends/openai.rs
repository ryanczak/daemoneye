use anyhow::Result;
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::ai::tools::{ToolSelection, get_openai_tool_definition};
use crate::ai::types::{AiEvent, Message, TokenBreakdown};
use crate::ai::{AiClient, ReasoningEffort, http};

use super::{SseFrameHandler, TransientProviderError, drive_sse_stream, emit_tool_call_raw_json};

/// The Responses-API module shares this directory rather than an `openai/`
/// child directory, so its path is declared explicitly.
#[path = "openai_responses.rs"]
pub(crate) mod openai_responses;

/// Parse the `usage` object from an OpenAI SSE event into a `TokenBreakdown`.
/// Reads `prompt_tokens`, `completion_tokens`, and `prompt_tokens_details.cached_tokens`;
/// subtracts cached_tokens from the total prompt to yield uncached `input_tokens`.
pub(crate) fn parse_openai_usage(u: &serde_json::Map<String, Value>) -> TokenBreakdown {
    let total_prompt = u.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let output_tokens = u
        .get("completion_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let cache_read = u
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    TokenBreakdown {
        input_tokens: total_prompt.saturating_sub(cache_read),
        output_tokens,
        cache_read_tokens: cache_read,
        cache_write_tokens: 0,
    }
}

/// Accumulator for one streamed tool call. OpenAI streams tool calls as a
/// sequence of fragments keyed by `index`: `id` and `name` arrive on the
/// first fragment, `arguments` concatenate across fragments, and fragments
/// for different calls may interleave when the model calls tools in parallel.
#[derive(Default)]
pub(crate) struct ToolCallAcc {
    pub id: String,
    pub name: String,
    pub args: String,
}

/// Whether a delta carries a real token (non-empty content, reasoning, or tool calls).
fn delta_carries_token(delta: &serde_json::Map<String, Value>) -> bool {
    let has_content = delta
        .get("content")
        .and_then(|c| c.as_str())
        .is_some_and(|c| !c.is_empty());
    let has_reasoning = delta
        .get("reasoning")
        .or_else(|| delta.get("reasoning_content"))
        .and_then(|r| r.as_str())
        .is_some_and(|r| !r.is_empty());
    let has_tool_calls = delta
        .get("tool_calls")
        .and_then(|t| t.as_array())
        .is_some_and(|t| !t.is_empty());
    has_content || has_reasoning || has_tool_calls
}

/// Apply one `delta.tool_calls[i]` fragment to the accumulated calls.
/// Keyed by the fragment's `index` field; nonconforming servers that omit
/// `index` start a new call when a fresh `id` appears and otherwise extend
/// the most recent call.
pub(crate) fn apply_tool_call_delta(calls: &mut Vec<ToolCallAcc>, tc: &Value) {
    let frag_id = tc
        .get("id")
        .and_then(|i| i.as_str())
        .filter(|s| !s.is_empty());
    let idx = match tc.get("index").and_then(|i| i.as_u64()) {
        Some(i) => i as usize,
        None => match (frag_id, calls.last()) {
            (Some(id), Some(last)) if last.id == id => calls.len() - 1,
            (Some(_), _) => calls.len(),
            (None, Some(_)) => calls.len() - 1,
            (None, None) => 0,
        },
    };
    while calls.len() <= idx {
        calls.push(ToolCallAcc::default());
    }
    let acc = &mut calls[idx];
    if let Some(id) = frag_id {
        acc.id = id.to_string();
    }
    if let Some(f) = tc.get("function") {
        if let Some(n) = f.get("name").and_then(|n| n.as_str())
            && !n.is_empty()
        {
            acc.name.push_str(n);
        }
        if let Some(a) = f.get("arguments").and_then(|a| a.as_str()) {
            acc.args.push_str(a);
        }
    }
}

struct OpenAiFrameHandler<'a> {
    model: &'a str,
    calls: Vec<ToolCallAcc>,
}

impl<'a> OpenAiFrameHandler<'a> {
    fn new(model: &'a str) -> Self {
        Self {
            model,
            calls: Vec::new(),
        }
    }
}

impl SseFrameHandler for OpenAiFrameHandler<'_> {
    fn provider_name(&self) -> &'static str {
        "OpenAI"
    }

    fn on_frame(
        &mut self,
        v: &Value,
        tx: &UnboundedSender<AiEvent>,
        first_token_seen: &mut bool,
        usage: &mut TokenBreakdown,
    ) -> Result<()> {
        // `"error": null` is what a proxy that always sends the key produces;
        // treat it exactly like an absent key (C24). A transient error frame
        // is wrapped in the stall marker so the drain loop retries with its
        // stall budget; anything else stays fatal.
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            let msg = err
                .get("message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| err.to_string());
            let e = anyhow::Error::new(crate::ai::retry_class::ProviderFailure::new(
                crate::ai::retry_class::classify(None, Some(err)),
                None,
                format!("AI stream returned an error: {msg}"),
            ));
            if crate::ai::retry_class::is_transient(None, Some(err), None) {
                return Err(anyhow::Error::new(TransientProviderError(e)));
            }
            return Err(e);
        }
        if let Some(delta) = v["choices"].get(0).and_then(|c| c["delta"].as_object()) {
            if !*first_token_seen && delta_carries_token(delta) {
                *first_token_seen = true;
            }
            if let Some(content) = delta.get("content").and_then(|c| c.as_str())
                && !content.is_empty()
            {
                let _ = tx.send(AiEvent::Token(content.to_string()));
            }
            if let Some(tool_calls) = delta.get("tool_calls").and_then(|t| t.as_array()) {
                for tc in tool_calls {
                    apply_tool_call_delta(&mut self.calls, tc);
                }
            }
        }
        if let Some(reason) = v["choices"]
            .get(0)
            .and_then(|c| c["finish_reason"].as_str())
        {
            match reason {
                "length" => {
                    log::warn!(
                        "OpenAI response truncated: finish_reason=length (max_tokens reached) for model {}",
                        self.model
                    );
                    let _ = tx.send(AiEvent::Truncated);
                }
                "content_filter" => {
                    log::warn!(
                        "OpenAI response stopped by content filter for model {}",
                        self.model
                    );
                    let _ = tx.send(AiEvent::Notice(
                        "the provider stopped this response (content_filter)".to_string(),
                    ));
                }
                _ => {}
            }
        }
        if let Some(u) = v.get("usage").and_then(|u| u.as_object()) {
            *usage = parse_openai_usage(u);
        }
        Ok(())
    }

    fn on_stream_end(&mut self, tx: &UnboundedSender<AiEvent>) {
        for acc in std::mem::take(&mut self.calls) {
            if acc.name.is_empty() {
                continue;
            }
            let id = if acc.id.is_empty() {
                // Compat servers may omit ids; results still need one to correlate.
                crate::ai::next_tool_id()
            } else {
                acc.id
            };
            emit_tool_call_raw_json(tx, &id, &acc.name, &acc.args, None);
        }
    }
}

/// OpenAI-compatible API backend (GPT family, or any OpenAI-compatible endpoint).
/// Supports Ollama, LM Studio, vLLM, and any other OpenAI-API-compatible server
/// by passing the appropriate `base_url` (e.g. `http://localhost:11434/v1`).
pub struct OpenAiClient {
    api_key: String,
    model: String,
    base_url: String,
    max_tokens: u32,
    effort: Option<ReasoningEffort>,
}

impl OpenAiClient {
    /// Send this `reasoning_effort` with each request.
    pub fn with_effort(mut self, effort: Option<ReasoningEffort>) -> Self {
        self.effort = effort;
        self
    }

    /// Create a new OpenAI-compatible client.
    /// `base_url` should be the full base URL including `/v1`, e.g.
    /// `https://api.openai.com/v1` or `http://localhost:11434/v1`.
    pub fn new(api_key: String, model: String, base_url: String, max_tokens: u32) -> Self {
        let resolved_url = if base_url.is_empty() {
            "https://api.openai.com/v1".to_string()
        } else {
            base_url
        };
        OpenAiClient {
            api_key,
            model,
            base_url: resolved_url,
            max_tokens,
            effort: None,
        }
    }

    /// The `/chat/completions` request body.
    fn chat_body(&self, system: &str, messages: Vec<Message>, chat_tools: Option<Value>) -> Value {
        let converted = self.convert_messages(messages);
        let mut full_messages = vec![json!({"role": "system", "content": system})];
        full_messages.extend(converted);

        let mut body = json!({
            "model": self.model,
            "stream": true,
            "stream_options": { "include_usage": true },
            "messages": full_messages,
        });
        // api.openai.com rejects the legacy `max_tokens` on reasoning models
        // and expects `max_completion_tokens`; local OpenAI-compatible servers
        // (Ollama, LM Studio, vLLM) predate the new name, so pick by host.
        let max_tokens_key = if self.base_url.starts_with("https://api.openai.com") {
            "max_completion_tokens"
        } else {
            "max_tokens"
        };
        body[max_tokens_key] = json!(self.max_tokens);
        if let Some(chat_tools) = chat_tools {
            body["tools"] = chat_tools;
        }
        if let Some(effort) = self.effort {
            body["reasoning_effort"] = json!(effort.as_str());
        }
        // With no `tools` in the body the model cannot call any; sending
        // `tool_choice` without `tools` is a 400 on api.openai.com, so the
        // use_tools=false case simply omits both.
        body
    }

    pub(crate) fn convert_messages(&self, messages: Vec<Message>) -> Vec<Value> {
        let mut result = Vec::new();
        for m in messages {
            if let Some(trs) = m.tool_results {
                // OpenAI expects one role: "tool" message per result.
                for tr in trs {
                    result.push(json!({
                        "role": "tool",
                        "tool_call_id": tr.tool_call_id,
                        "content": tr.content
                    }));
                }
            } else if let Some(tcs) = m.tool_calls {
                let mut tool_calls = Vec::new();
                for tc in tcs {
                    tool_calls.push(json!({
                        "id": tc.id,
                        "type": "function",
                        "function": {
                            "name": tc.name,
                            "arguments": tc.arguments
                        }
                    }));
                }
                result.push(json!({
                    "role": "assistant",
                    "content": m.content,
                    "tool_calls": tool_calls
                }));
            } else {
                result.push(json!({
                    "role": m.role,
                    "content": m.content
                }));
            }
        }
        result
    }
}

#[async_trait]
impl AiClient for OpenAiClient {
    async fn chat(
        &self,
        system: &str,
        messages: Vec<Message>,
        tx: UnboundedSender<AiEvent>,
        use_tools: bool,
        tools: ToolSelection,
    ) -> Result<()> {
        let chat_tools = if use_tools {
            Some(get_openai_tool_definition(&tools))
        } else {
            None
        };
        if openai_responses::uses_responses_api(&self.base_url) {
            let body = openai_responses::request_body(
                &self.model,
                system,
                messages,
                self.max_tokens,
                chat_tools.as_ref(),
                self.effort,
            );
            return drive_sse_stream(
                || {
                    http()
                        .post(format!("{}/responses", self.base_url))
                        .bearer_auth(&self.api_key)
                        .json(&body)
                },
                || openai_responses::ResponsesFrameHandler::new(&self.model),
                tx,
            )
            .await;
        }
        let body = self.chat_body(system, messages, chat_tools);
        drive_sse_stream(
            || {
                http()
                    .post(format!("{}/chat/completions", self.base_url))
                    .bearer_auth(&self.api_key)
                    .json(&body)
            },
            || OpenAiFrameHandler::new(&self.model),
            tx,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::ShellCall;
    use crate::ai::types::{AiEvent, TokenBreakdown};
    use serde_json::json;

    fn apply_all(fragments: &[serde_json::Value]) -> Vec<ToolCallAcc> {
        let mut calls = Vec::new();
        for f in fragments {
            apply_tool_call_delta(&mut calls, f);
        }
        calls
    }

    /// A provider error frame (`{"error":{"message":…}}`) cannot be fixed by a
    /// retry, so the call must fail after exactly one request (C12).
    #[tokio::test]
    async fn a_provider_error_frame_is_not_retried() {
        let (base, hits) = crate::ai::backends::test_support::serve_raw(
            crate::ai::backends::test_support::sse_response(&[
                r#"{"error":{"message":"quota exceeded"}}"#,
            ]),
        )
        .await;
        let client = OpenAiClient::new("k".to_string(), "gpt-5".to_string(), base, 16);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let res = client
            .chat(
                "sys",
                vec![],
                tx,
                false,
                crate::ai::ToolSelection::default(),
            )
            .await;
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        let err = res.expect_err("provider error frame must fail the call");
        assert!(err.to_string().contains("quota exceeded"), "got: {err}");
    }

    /// A `server_error` frame is transient: the classifier wraps it in the
    /// stall marker, so the drain loop retries with its stall budget of 2
    /// (retry-normalization).
    #[tokio::test]
    async fn openai_server_error_frame_is_retried() {
        let (base, hits) = crate::ai::backends::test_support::serve_raw(
            crate::ai::backends::test_support::sse_response(&[
                r#"{"error":{"message":"internal","type":"server_error","param":null,"code":null}}"#,
            ]),
        )
        .await;
        let client = OpenAiClient::new("k".to_string(), "gpt-5".to_string(), base, 16);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let res = client
            .chat(
                "sys",
                vec![],
                tx,
                false,
                crate::ai::ToolSelection::default(),
            )
            .await;
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            3,
            "1 + 2 stall retries"
        );
        assert!(res.is_err(), "an exhausted stall budget fails the call");
    }

    /// A set effort is sent in the API's own word; an unset one is not sent.
    #[test]
    fn the_chat_body_carries_the_set_effort_only() {
        let client = |effort| {
            OpenAiClient::new("k".into(), "glm".into(), "http://brain:8000/v1".into(), 16)
                .with_effort(effort)
        };
        let body = client(Some(ReasoningEffort::Medium)).chat_body("sys", vec![], None);
        assert_eq!(body["reasoning_effort"], "medium");
        let body = client(None).chat_body("sys", vec![], None);
        assert!(body.get("reasoning_effort").is_none(), "{body}");
    }

    #[test]
    fn accumulates_fragmented_arguments_for_one_call() {
        let calls = apply_all(&[
            json!({"index": 0, "id": "call_1",
                   "function": {"name": "read_file", "arguments": ""}}),
            json!({"index": 0, "function": {"arguments": "{\"path\":"}}),
            json!({"index": 0, "function": {"arguments": "\"/etc/hosts\"}"}}),
        ]);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_1");
        assert_eq!(calls[0].name, "read_file");
        assert_eq!(calls[0].args, "{\"path\":\"/etc/hosts\"}");
    }

    #[test]
    fn parallel_tool_calls_accumulate_independently_by_index() {
        let calls = apply_all(&[
            json!({"index": 0, "id": "call_a",
                   "function": {"name": "list_shells", "arguments": "{}"}}),
            json!({"index": 1, "id": "call_b",
                   "function": {"name": "read_shell", "arguments": "{\"shell"}}),
            json!({"index": 1, "function": {"arguments": "\":\"s3\"}"}}),
        ]);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].id, "call_a");
        assert_eq!(calls[0].name, "list_shells");
        assert_eq!(calls[1].id, "call_b");
        assert_eq!(calls[1].name, "read_shell");
        assert_eq!(calls[1].args, "{\"shell\":\"s3\"}");
    }

    #[test]
    fn two_entries_in_one_delta_array_both_land() {
        let mut calls = Vec::new();
        for tc in [
            json!({"index": 0, "id": "call_a",
                   "function": {"name": "list_shells", "arguments": "{}"}}),
            json!({"index": 1, "id": "call_b",
                   "function": {"name": "list_scripts", "arguments": "{}"}}),
        ] {
            apply_tool_call_delta(&mut calls, &tc);
        }
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].name, "list_scripts");
    }

    #[test]
    fn missing_index_falls_back_to_id_change_detection() {
        let calls = apply_all(&[
            json!({"id": "call_a", "function": {"name": "t1", "arguments": "{\"a\":"}}),
            json!({"function": {"arguments": "1}"}}),
            json!({"id": "call_b", "function": {"name": "t2", "arguments": "{}"}}),
        ]);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].args, "{\"a\":1}");
        assert_eq!(calls[1].name, "t2");
    }

    #[test]
    fn openai_parses_cached_tokens_from_details() {
        let usage_obj = serde_json::json!({
            "prompt_tokens": 2000,
            "completion_tokens": 500,
            "prompt_tokens_details": {
                "cached_tokens": 800
            }
        })
        .as_object()
        .cloned()
        .unwrap();

        let usage = parse_openai_usage(&usage_obj);

        assert_eq!(usage.input_tokens, 1200); // 2000 - 800
        assert_eq!(usage.cache_read_tokens, 800);
        assert_eq!(usage.cache_write_tokens, 0);
        assert_eq!(usage.output_tokens, 500);
        assert_eq!(usage.total(), 2500);
    }

    #[test]
    fn openai_parses_zero_cache_when_details_absent() {
        let usage_obj = serde_json::json!({
            "prompt_tokens": 1000,
            "completion_tokens": 300
        })
        .as_object()
        .cloned()
        .unwrap();

        let usage = parse_openai_usage(&usage_obj);

        assert_eq!(usage.input_tokens, 1000);
        assert_eq!(usage.cache_read_tokens, 0);
        assert_eq!(usage.cache_write_tokens, 0);
    }

    #[test]
    fn delta_carries_token_ignores_empty_keepalive() {
        assert!(!delta_carries_token(
            json!({"content": ""}).as_object().unwrap()
        ));
        assert!(!delta_carries_token(json!({}).as_object().unwrap()));
        assert!(delta_carries_token(
            json!({"content": "x"}).as_object().unwrap()
        ));
        assert!(delta_carries_token(
            json!({"reasoning_content": "r"}).as_object().unwrap()
        ));
        assert!(delta_carries_token(
            json!({"tool_calls": [{}]}).as_object().unwrap()
        ));
    }

    #[test]
    fn delta_carries_token_ignores_role_only_delta() {
        assert!(!delta_carries_token(
            json!({"role": "assistant"}).as_object().unwrap()
        ));
    }

    #[test]
    fn frame_handler_streams_tokens_flushes_tools_and_propagates_error() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut handler = OpenAiFrameHandler::new("gpt-5");
        let mut first_token_seen = false;
        let mut usage = TokenBreakdown::default();

        handler
            .on_frame(
                &json!({"choices": [{"delta": {"content": "hi"}}]}),
                &tx,
                &mut first_token_seen,
                &mut usage,
            )
            .unwrap();
        assert!(first_token_seen);
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Token(t)) if t == "hi"));

        handler
            .on_frame(
                &json!({
                    "choices": [{
                        "delta": {
                            "tool_calls": [{
                                "index": 0,
                                "id": "call_7",
                                "function": {"name": "list_shells", "arguments": "{}"}
                            }]
                        },
                        "finish_reason": "length"
                    }],
                    "usage": {"prompt_tokens": 50, "completion_tokens": 10}
                }),
                &tx,
                &mut first_token_seen,
                &mut usage,
            )
            .unwrap();
        assert_eq!(usage.input_tokens, 50);
        assert_eq!(usage.output_tokens, 10);
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Truncated)));

        handler.on_stream_end(&tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(AiEvent::Tool(crate::ai::PendingCall { id, kind: crate::ai::CallKind::Shell(ShellCall::ListShells { .. }), .. })) if id == "call_7"
        ));

        let err = handler
            .on_frame(
                &json!({"error": {"message": "quota exceeded"}}),
                &tx,
                &mut first_token_seen,
                &mut usage,
            )
            .unwrap_err();
        assert!(err.to_string().contains("quota exceeded"));
    }

    /// A transport error that exhausts its 3 retries must fail the call —
    /// exactly 4 requests — and never fall through into the stall budget
    /// (C12, class table row 1).
    #[tokio::test(start_paused = true)]
    async fn a_transport_error_is_retried_three_times_then_fails() {
        use std::sync::atomic::Ordering;
        let (base, hits) = crate::ai::backends::test_support::serve_raw(
            // Headers and a partial chunk, then the socket drops: a reqwest
            // body (transport) error before the first token.
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n"
                .to_string(),
        )
        .await;
        let client = OpenAiClient::new("k".to_string(), "gpt-5".to_string(), base, 16);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let res = client
            .chat(
                "sys",
                vec![],
                tx,
                false,
                crate::ai::ToolSelection::default(),
            )
            .await;
        assert_eq!(hits.load(Ordering::SeqCst), 4, "1 + 3 transport retries");
        assert!(res.is_err(), "an exhausted transport error fails the call");
    }

    /// `"error": null` — what a proxy that always sends the key produces —
    /// must be processed as if the key were absent (C24): the token streams
    /// and the call completes.
    #[tokio::test]
    async fn openai_error_null_is_not_an_error() {
        let (base, _hits) = crate::ai::backends::test_support::serve_raw(
            crate::ai::backends::test_support::sse_response(&[
                r#"{"error":null,"choices":[{"delta":{"content":"hi"}}]}"#,
                "[DONE]",
            ]),
        )
        .await;
        let client = OpenAiClient::new("k".to_string(), "gpt-5".to_string(), base, 16);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let res = client
            .chat(
                "sys",
                vec![],
                tx,
                false,
                crate::ai::ToolSelection::default(),
            )
            .await;
        assert!(res.is_ok(), "a null error must not fail the call");
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Token(t)) if t == "hi"));
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Done(_))));
    }
}
