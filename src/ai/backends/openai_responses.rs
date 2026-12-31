//! The OpenAI Responses API (`POST /v1/responses`): request body, history
//! conversion, tool conversion and the SSE frame handler. Used only for
//! `api.openai.com`; every other base URL keeps Chat Completions.

use anyhow::Result;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::ai::ReasoningEffort;
use crate::ai::backends::{SseFrameHandler, TransientProviderError, emit_tool_call_raw_json};
use crate::ai::types::{AiEvent, Message, TokenBreakdown};

/// Whether requests to this base URL use the Responses API: only OpenAI's own
/// host; OpenAI-compatible servers (Ollama, LM Studio, vLLM, proxies) speak
/// Chat Completions only.
pub(crate) fn uses_responses_api(base_url: &str) -> bool {
    base_url.starts_with("https://api.openai.com")
}

/// Lift Chat Completions' nested `{type: "function", function: {...}}` tool
/// entries into the Responses API's flat shape, pinning `"strict": false` —
/// strict mode would make every property required, so the model would send
/// nulls for our optional arguments.
pub(crate) fn convert_tools(chat_tools: &Value) -> Value {
    let mut flat = Vec::new();
    if let Some(entries) = chat_tools.as_array() {
        for entry in entries {
            let Some(function) = entry.get("function") else {
                continue;
            };
            flat.push(json!({
                "type": "function",
                "name": function["name"],
                "description": function["description"],
                "parameters": function["parameters"],
                "strict": false,
            }));
        }
    }
    Value::Array(flat)
}

/// A `thought_signature` carrying OpenAI reasoning items to replay: the value
/// is `{"openai_reasoning": [<response.output_item.done reasoning items>]}`.
pub(crate) fn openai_reasoning_items(signature: &str) -> Option<Vec<Value>> {
    let parsed: Value = serde_json::from_str(signature).ok()?;
    let items = parsed.get("openai_reasoning")?.as_array()?.clone();
    Some(items)
}

/// Convert the internal `Message` history into Responses `input` items, in
/// history order. Reasoning items stored on a tool call's `thought_signature`
/// are replayed verbatim ahead of the assistant text and the `function_call`
/// items; a signature from another provider (Anthropic's thinking block,
/// Gemini's thoughtSignature) is not an object with an `openai_reasoning`
/// array and is ignored.
pub(crate) fn convert_input(messages: Vec<Message>) -> Vec<Value> {
    let mut input = Vec::new();
    for m in messages {
        if let Some(trs) = m.tool_results {
            for tr in trs {
                input.push(json!({
                    "type": "function_call_output",
                    "call_id": tr.tool_call_id,
                    "output": tr.content,
                }));
            }
        } else if let Some(tcs) = m.tool_calls {
            for tc in &tcs {
                if let Some(ts) = &tc.thought_signature
                    && let Some(items) = openai_reasoning_items(ts)
                {
                    input.extend(items);
                }
            }
            if !m.content.is_empty() {
                input.push(json!({"role": "assistant", "content": m.content}));
            }
            for tc in tcs {
                input.push(json!({
                    "type": "function_call",
                    "call_id": tc.id,
                    "name": tc.name,
                    "arguments": tc.arguments,
                }));
            }
        } else {
            input.push(json!({"role": m.role, "content": m.content}));
        }
    }
    input
}

/// Build the Responses request body. Stateless: `store: false`, the whole
/// history replayed in `input`. `tools` and `include` are sent only when the
/// request carries tools; a set `effort` goes out as `reasoning.effort`, an
/// unset one leaves the model's default.
pub(crate) fn request_body(
    model: &str,
    system: &str,
    messages: Vec<Message>,
    max_tokens: u32,
    chat_tools: Option<&Value>,
    effort: Option<ReasoningEffort>,
) -> Value {
    let mut body = json!({
        "model": model,
        "stream": true,
        "store": false,
        "instructions": system,
        "input": convert_input(messages),
        "max_output_tokens": max_tokens,
    });
    if let Some(effort) = effort {
        body["reasoning"] = json!({"effort": effort.as_str()});
    }
    if let Some(chat_tools) = chat_tools {
        body["include"] = json!(["reasoning.encrypted_content"]);
        body["tools"] = convert_tools(chat_tools);
    }
    body
}

/// One streamed tool call, keyed by `output_index`.
#[derive(Default)]
struct PendingToolCall {
    call_id: String,
    name: String,
    arguments: String,
}

/// SSE frame handler for the Responses stream. Every `data:` payload names its
/// own `type`; `event:` lines and unhandled types are ignored.
pub(crate) struct ResponsesFrameHandler {
    calls: Vec<(usize, PendingToolCall)>,
    reasoning_items: Vec<Value>,
}

impl ResponsesFrameHandler {
    pub(crate) fn new(_model: &str) -> Self {
        Self {
            calls: Vec::new(),
            reasoning_items: Vec::new(),
        }
    }

    fn call_for(&mut self, output_index: usize) -> &mut PendingToolCall {
        if let Some(pos) = self.calls.iter().position(|(i, _)| *i == output_index) {
            return &mut self.calls[pos].1;
        }
        self.calls.push((output_index, PendingToolCall::default()));
        let last = self.calls.len() - 1;
        &mut self.calls[last].1
    }
}

impl SseFrameHandler for ResponsesFrameHandler {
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
        let frame_type = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match frame_type {
            "response.output_text.delta" => {
                *first_token_seen = true;
                if let Some(delta) = v.get("delta").and_then(|d| d.as_str()) {
                    let _ = tx.send(AiEvent::Token(delta.to_string()));
                }
            }
            "response.output_item.added"
            | "response.function_call_arguments.delta"
            | "response.reasoning_summary_text.delta" => {
                *first_token_seen = true;
                if frame_type == "response.function_call_arguments.delta"
                    && let Some(delta) = v.get("delta").and_then(|d| d.as_str())
                {
                    let idx = v.get("output_index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
                    self.call_for(idx).arguments.push_str(delta);
                }
                if frame_type == "response.output_item.added"
                    && v["item"]["type"] == "function_call"
                {
                    let idx = v.get("output_index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
                    let call = self.call_for(idx);
                    if let Some(id) = v["item"]["call_id"].as_str() {
                        call.call_id = id.to_string();
                    }
                    if let Some(name) = v["item"]["name"].as_str() {
                        call.name = name.to_string();
                    }
                }
            }
            "response.output_item.done" => {
                let item = &v["item"];
                let idx = v.get("output_index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
                match item["type"].as_str() {
                    // The `.done` item is authoritative: only here is
                    // `encrypted_content` complete, so reasoning is taken
                    // whole from this frame, never from `.added`.
                    Some("reasoning") => self.reasoning_items.push(item.clone()),
                    Some("function_call") => {
                        let call = self.call_for(idx);
                        if let Some(id) = item["call_id"].as_str() {
                            call.call_id = id.to_string();
                        }
                        if let Some(name) = item["name"].as_str() {
                            call.name = name.to_string();
                        }
                        if let Some(args) = item["arguments"].as_str() {
                            call.arguments = args.to_string();
                        }
                    }
                    _ => {}
                }
            }
            "response.completed" | "response.incomplete" => {
                if let Some(u) = v["response"]["usage"].as_object() {
                    *usage = parse_responses_usage(u);
                }
                if frame_type == "response.incomplete" {
                    let reason = v["response"]["incomplete_details"]["reason"]
                        .as_str()
                        .unwrap_or("unknown");
                    log::warn!("OpenAI response incomplete: {reason}");
                    match reason {
                        "max_output_tokens" => {
                            let _ = tx.send(AiEvent::Truncated);
                        }
                        "content_filter" => {
                            let _ = tx.send(AiEvent::Notice(
                                "the provider stopped this response (content_filter)".to_string(),
                            ));
                        }
                        other => {
                            let _ = tx.send(AiEvent::Notice(format!(
                                "the provider stopped this response early ({other})"
                            )));
                        }
                    }
                }
            }
            "response.failed" => {
                let err = &v["response"]["error"];
                let msg = err["message"].as_str().unwrap_or("response failed");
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
            "error" => {
                let err = if v.get("error").is_some_and(|e| e.is_object()) {
                    v["error"].clone()
                } else {
                    v.clone()
                };
                let msg = err["message"].as_str().unwrap_or("stream error");
                let e = anyhow::Error::new(crate::ai::retry_class::ProviderFailure::new(
                    crate::ai::retry_class::classify(None, Some(&err)),
                    None,
                    format!("AI stream returned an error: {msg}"),
                ));
                if crate::ai::retry_class::is_transient(None, Some(&err), None) {
                    return Err(anyhow::Error::new(TransientProviderError(e)));
                }
                return Err(e);
            }
            _ => {}
        }
        Ok(())
    }

    fn on_stream_end(&mut self, tx: &UnboundedSender<AiEvent>) {
        self.calls.sort_by_key(|(i, _)| *i);
        let calls = std::mem::take(&mut self.calls);
        let reasoning = std::mem::take(&mut self.reasoning_items);
        for (n, (_, call)) in calls.into_iter().enumerate() {
            if call.name.is_empty() {
                continue;
            }
            let signature = if n == 0 && !reasoning.is_empty() {
                Some(json!({ "openai_reasoning": reasoning }).to_string())
            } else {
                None
            };
            emit_tool_call_raw_json(tx, &call.call_id, &call.name, &call.arguments, signature);
        }
    }
}

/// Map a Responses `usage` object onto `TokenBreakdown` so the three input
/// buckets sum to `input_tokens`: cached and cache-written tokens are carved
/// out of the total, and reasoning tokens stay inside `output_tokens` (they
/// are billed as output and reported there).
pub(crate) fn parse_responses_usage(u: &serde_json::Map<String, Value>) -> TokenBreakdown {
    let total_input = u.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let output_tokens = u.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let details = u.get("input_tokens_details");
    let cache_read = details
        .and_then(|d| d.get("cached_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let cache_write = details
        .and_then(|d| d.get("cache_write_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    TokenBreakdown {
        input_tokens: total_input
            .saturating_sub(cache_read)
            .saturating_sub(cache_write),
        output_tokens,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
    }
}

#[cfg(test)]
#[path = "openai_responses_tests.rs"]
mod tests;
