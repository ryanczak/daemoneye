use anyhow::Result;
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::ai::tools::{ToolSelection, dispatch_tool_event, get_gemini_tool_definition};
use crate::ai::types::{AiEvent, Message, TokenBreakdown};
use crate::ai::{AiClient, ReasoningEffort, http, next_tool_id};

use super::{SseFrameHandler, TransientProviderError, drive_sse_stream, emit_tool_call_value};

/// Whether a Gemini SSE frame counts as real output (a non-empty text part or a
/// `functionCall` part) for first-token purposes. A frame carrying only
/// `finishReason`/`usageMetadata` — or a `functionCall` naming an unknown tool,
/// which is dropped — does not count.
fn part_counts_as_token(v: &serde_json::Value) -> bool {
    let Some(candidate) = v
        .get("candidates")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
    else {
        return false;
    };
    let Some(parts) = candidate["content"].get("parts").and_then(|p| p.as_array()) else {
        return false;
    };
    for part in parts {
        if let Some(t) = part.get("text").and_then(|text| text.as_str())
            && !t.is_empty()
        {
            return true;
        }
        if let Some(call) = part.get("functionCall") {
            let fn_name = call["name"].as_str().unwrap_or("");
            // Same `args` default as the drain loop below: Gemini omits `args`
            // entirely for calls that take no arguments, and serde rejects a
            // bare `null` for a struct even when every field is optional. Using
            // `&call["args"]` here would make this predicate answer `false` for
            // a no-argument call the drain loop goes on to emit.
            let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
            if dispatch_tool_event("", fn_name, &args, None).is_some() {
                return true;
            }
        }
    }
    false
}

/// Parse the `usageMetadata` object from a Gemini SSE event into a `TokenBreakdown`.
/// Reads `promptTokenCount`, `candidatesTokenCount`, and `cachedContentTokenCount`;
/// subtracts cached tokens from the total prompt to yield uncached `input_tokens`.
pub(crate) fn parse_gemini_usage(u: &serde_json::Map<String, Value>) -> TokenBreakdown {
    let total_prompt = u
        .get("promptTokenCount")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let output_tokens = u
        .get("candidatesTokenCount")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let cache_read = u
        .get("cachedContentTokenCount")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    TokenBreakdown {
        input_tokens: total_prompt.saturating_sub(cache_read),
        output_tokens,
        cache_read_tokens: cache_read,
        cache_write_tokens: 0,
    }
}

/// Returns `(command, background)` if parsing succeeds, `None` otherwise.
///
/// Gemini thinking models sometimes emit Python-style function call syntax instead of
/// the structured JSON the API expects, e.g.:
///   `print(default_api.run_terminal_command(background = false, command = "ls", target_pane = None))`
///
/// This parser handles any argument order, both quote styles, optional spaces around `=`,
/// and wrapper expressions like `print(default_api.run_terminal_command(...))`.
///
/// Regexes are applied only to the argument list extracted between the parentheses of
/// `run_terminal_command(...)`, preventing model commentary elsewhere in the message
/// from accidentally matching `command = '...'`.
fn parse_malformed_gemini_call(msg: &str) -> Option<(String, bool)> {
    use regex::Regex;
    use std::sync::OnceLock;

    // Find the start of the function call.
    let call_start = msg.find("run_terminal_command(")?;
    let after_open = &msg[call_start + "run_terminal_command(".len()..];

    // Extract only the content inside the outermost parentheses.
    let call_body = {
        let mut depth: usize = 1;
        let mut end = None;
        for (i, ch) in after_open.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        &after_open[..end?]
    };

    // Match: command = "value" or command = 'value', within the argument list only.
    static CMD_RE: OnceLock<Regex> = OnceLock::new();
    let cmd_re = CMD_RE.get_or_init(|| {
        // INVARIANT: literal is a valid regex
        Regex::new(r#"command\s*=\s*["']((?:[^"'\\]|\\.)*)["']"#).expect("valid regex")
    });
    let cmd = cmd_re.captures(call_body)?[1]
        .replace("\\'", "'")
        .replace("\\\"", "\"");

    // Match: background = true|false (optional; defaults to false).
    static BG_RE: OnceLock<Regex> = OnceLock::new();
    let bg_re = BG_RE.get_or_init(|| {
        // INVARIANT: literal is a valid regex
        Regex::new(r#"background\s*=\s*(true|false)"#).expect("valid regex")
    });
    let bg = bg_re
        .captures(call_body)
        .map(|c| &c[1] == "true")
        .unwrap_or(false);

    log::warn!(
        "Gemini MALFORMED_FUNCTION_CALL fallback invoked: cmd={:?} background={}",
        cmd,
        bg
    );
    Some((cmd, bg))
}

/// The stream endpoint URL for `model`, with no credential in it — the key
/// travels in the `x-goog-api-key` header so a transport error's URL can never
/// carry the key into a log (M36 phase-10, S4).
fn gemini_stream_url(model: &str) -> String {
    format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:streamGenerateContent?alt=sse"
    )
}

/// The POST that opens a Gemini stream: the key in the `x-goog-api-key`
/// header, the request body as JSON.
fn gemini_stream_request(
    client: &reqwest::Client,
    model: &str,
    api_key: &str,
    body: &Value,
) -> reqwest::RequestBuilder {
    client
        .post(gemini_stream_url(model))
        .header("x-goog-api-key", api_key)
        .json(body)
}

struct GeminiFrameHandler<'a> {
    model: &'a str,
}

impl<'a> GeminiFrameHandler<'a> {
    fn new(model: &'a str) -> Self {
        Self { model }
    }
}

impl SseFrameHandler for GeminiFrameHandler<'_> {
    fn provider_name(&self) -> &'static str {
        "Gemini"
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
        if let Some(candidates) = v.get("candidates").and_then(|c| c.as_array())
            && let Some(candidate) = candidates.first()
        {
            if !*first_token_seen && part_counts_as_token(v) {
                *first_token_seen = true;
            }
            match candidate.get("finishReason").and_then(|r| r.as_str()) {
                Some("MAX_TOKENS") => {
                    log::warn!(
                        "Gemini response truncated: finishReason=MAX_TOKENS for model {}",
                        self.model
                    );
                    let _ = tx.send(AiEvent::Truncated);
                }
                Some("SAFETY") => {
                    log::warn!(
                        "Gemini response stopped by safety filter for model {}",
                        self.model
                    );
                    let _ = tx.send(AiEvent::Notice(
                        "the provider stopped this response (SAFETY)".to_string(),
                    ));
                }
                Some("MALFORMED_FUNCTION_CALL") => {
                    if let Some(msg) = candidate.get("finishMessage").and_then(|m| m.as_str()) {
                        if let Some((cmd, bg)) = parse_malformed_gemini_call(msg) {
                            *first_token_seen = true;
                            let _ = tx.send(AiEvent::ToolCall {
                                id: next_tool_id(),
                                cmd,
                                wait: Some(!bg),
                                interactive: false,
                                thought_signature: None,
                                shell: None,
                                host: None,
                                timeout_secs: None,
                            });
                        } else {
                            // No AiEvent::Error here: the unrecoverable call
                            // fails the whole stream once, and the caller
                            // (conversation_helpers/ghost turn_helpers) turns
                            // that Err into the single user-visible error.
                            // Emitting here too sent the error three times
                            // (the bail used to be retried like a stall).
                            anyhow::bail!(
                                "malformed function call that could not be recovered; finishMessage: {msg}"
                            );
                        }
                    }
                    if let Some(u) = v.get("usageMetadata").and_then(|m| m.as_object()) {
                        *usage = parse_gemini_usage(u);
                    }
                    return Ok(());
                }
                _ => {}
            }

            if let Some(parts) = candidate["content"].get("parts").and_then(|p| p.as_array()) {
                for part in parts {
                    if let Some(t) = part.get("text").and_then(|text| text.as_str())
                        && !t.is_empty()
                    {
                        *first_token_seen = true;
                        let _ = tx.send(AiEvent::Token(t.to_string()));
                    }
                    if let Some(call) = part.get("functionCall") {
                        let fn_name = call["name"].as_str().unwrap_or("");
                        let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
                        let id = next_tool_id();
                        let thought_sig = part
                            .get("thoughtSignature")
                            .and_then(|v| v.as_str())
                            .map(String::from);
                        if emit_tool_call_value(tx, &id, fn_name, &args, thought_sig) {
                            *first_token_seen = true;
                        }
                    }
                }
            }
        }
        if let Some(u) = v.get("usageMetadata").and_then(|m| m.as_object()) {
            *usage = parse_gemini_usage(u);
        }
        Ok(())
    }
}

/// Google Gemini API backend.
pub struct GeminiClient {
    api_key: String,
    model: String,
    max_tokens: u32,
    effort: Option<ReasoningEffort>,
}

impl GeminiClient {
    /// Create a new Gemini client.
    pub fn new(api_key: String, model: String, max_tokens: u32) -> Self {
        GeminiClient {
            api_key,
            model,
            max_tokens,
            effort: None,
        }
    }

    /// Set the entry's `reasoning_effort`, sent as
    /// `generationConfig.thinkingConfig.thinkingLevel`. `none` and `max` are
    /// refused at config load — Gemini has no word for them.
    pub fn with_effort(mut self, effort: Option<ReasoningEffort>) -> Self {
        self.effort = effort;
        self
    }

    pub(crate) fn convert_messages(&self, messages: Vec<Message>) -> Vec<Value> {
        let mut result = Vec::new();
        for m in messages {
            if let Some(trs) = m.tool_results {
                // Gemini batches all function responses into one user turn.
                let parts: Vec<Value> = trs
                    .into_iter()
                    .map(|tr| {
                        json!({
                            "functionResponse": {
                                "name": tr.tool_name,
                                "response": {
                                    "name": tr.tool_name,
                                    "content": tr.content
                                }
                            }
                        })
                    })
                    .collect();
                result.push(json!({"role": "user", "parts": parts}));
            } else if let Some(tcs) = m.tool_calls {
                let mut parts = Vec::new();
                if !m.content.is_empty() {
                    parts.push(json!({"text": m.content}));
                }
                for tc in tcs {
                    let args: Value = serde_json::from_str(&tc.arguments).unwrap_or(json!({}));
                    let mut fc_part = json!({
                        "functionCall": {
                            "name": tc.name,
                            "args": args
                        }
                    });
                    // A session can switch models, so the signature may carry
                    // another provider's value (e.g. OpenAI's
                    // {"openai_reasoning": [...]}); Gemini rejects an unknown
                    // object, so only a plain string is sent.
                    if let Some(ts) = &tc.thought_signature
                        && serde_json::from_str::<Value>(ts)
                            .map(|v| !v.is_object())
                            .unwrap_or(true)
                    {
                        fc_part["thoughtSignature"] = json!(ts);
                    }
                    parts.push(fc_part);
                }
                result.push(json!({
                    "role": "model",
                    "parts": parts
                }));
            } else {
                result.push(json!({
                    "role": if m.role == "assistant" { "model" } else { "user" },
                    "parts": [{"text": m.content}]
                }));
            }
        }
        result
    }
}

#[async_trait]
impl AiClient for GeminiClient {
    async fn chat(
        &self,
        system: &str,
        messages: Vec<Message>,
        tx: UnboundedSender<AiEvent>,
        use_tools: bool,
        tools: ToolSelection,
    ) -> Result<()> {
        let body = self.chat_body(system, messages, use_tools, tools);

        drive_sse_stream(
            || gemini_stream_request(http(), &self.model, &self.api_key, &body),
            || GeminiFrameHandler::new(&self.model),
            tx,
        )
        .await
    }
}

impl GeminiClient {
    /// Build the JSON request body for a chat turn. A set effort goes out as
    /// `generationConfig.thinkingConfig.thinkingLevel`; an unset one leaves
    /// the model's default.
    pub(crate) fn chat_body(
        &self,
        system: &str,
        messages: Vec<Message>,
        use_tools: bool,
        tools: ToolSelection,
    ) -> Value {
        let converted = self.convert_messages(messages);
        let mut generation_config = json!({"maxOutputTokens": self.max_tokens});
        if let Some(effort) = self.effort {
            generation_config["thinkingConfig"] = json!({"thinkingLevel": effort.as_str()});
        }
        let mut body = json!({
            "system_instruction": {"parts": [{"text": system}]},
            "contents": converted,
            "generationConfig": generation_config,
        });
        if use_tools {
            body["tools"] = json!([{"function_declarations": get_gemini_tool_definition(&tools)}]);
        } else {
            // Explicitly disable function calling so the model is forced to
            // respond with plain text (e.g. watchdog analysis calls).
            body["toolConfig"] = json!({
                "functionCallingConfig": {"mode": "NONE"}
            });
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::ShellCall;
    use crate::ai::ToolResult;

    fn client_with(effort: Option<ReasoningEffort>) -> GeminiClient {
        GeminiClient::new("key".to_string(), "gemini-2.0-flash".to_string(), 4096)
            .with_effort(effort)
    }

    // ── chat_body: the entry's reasoning_effort ─────────────────────────

    #[test]
    fn a_set_effort_is_sent_as_the_thinking_level() {
        let body = client_with(Some(ReasoningEffort::Medium)).chat_body(
            "sys",
            vec![],
            true,
            ToolSelection::default(),
        );
        assert_eq!(
            body["generationConfig"],
            json!({
                "maxOutputTokens": 4096,
                "thinkingConfig": {"thinkingLevel": "medium"}
            }),
            "{body}"
        );
    }

    #[test]
    fn an_unset_effort_sends_no_thinking_config() {
        let body = client_with(None).chat_body("sys", vec![], true, ToolSelection::default());
        assert_eq!(
            body["generationConfig"],
            json!({"maxOutputTokens": 4096}),
            "{body}"
        );
    }

    /// Whether a Gemini SSE frame counts as real output (a non-empty text part or a
    /// `functionCall` part) for first-token purposes.
    #[test]
    fn finish_reason_only_frame_is_not_a_token() {
        assert!(!super::part_counts_as_token(&json!({
            "candidates": [{"finishReason": "STOP"}]
        })));
        assert!(super::part_counts_as_token(&json!({
            "candidates": [{"content": {"parts": [{"text": "hi"}]}}]
        })));
        assert!(!super::part_counts_as_token(&json!({
            "candidates": [{"content": {"parts": []}}]
        })));
        assert!(super::part_counts_as_token(&json!({
            "candidates": [{"content": {"parts": [{"functionCall": {"name": "list_shells"}}]}}]
        })));
        assert!(!super::part_counts_as_token(&json!({
            "candidates": [{"content": {"parts": [{"functionCall": {"name": "not_a_tool"}}]}}]
        })));
        // A known tool called with no `args` at all — the form Gemini actually
        // sends for zero-argument tools. This is the case that separates the
        // predicate's `args` handling from the drain loop's: passing the bare
        // `null` here answers `false` while the drain loop emits the call.
        assert!(super::part_counts_as_token(&json!({
            "candidates": [{"content": {"parts": [
                {"functionCall": {"name": "get_shell_context"}}
            ]}}]
        })));
    }

    /// Pins the reason the predicate defaults missing `args` to `{}`:
    /// `dispatch_tool_event` accepts the two forms differently for a tool whose
    /// arguments are all optional, so the predicate and the drain loop must
    /// agree on which form they pass.
    #[test]
    fn dispatch_treats_null_args_and_empty_object_differently() {
        use crate::ai::tools::dispatch_tool_event;

        // All-optional args (`dispatch::<GetShellContextArgs>`): serde
        // rejects `null` for the struct but accepts `{}`.
        assert!(dispatch_tool_event("id", "get_shell_context", &json!(null), None).is_none());
        assert!(dispatch_tool_event("id", "get_shell_context", &json!({}), None).is_some());

        // Unconditional-Some tools never deserialize args, so both forms agree
        // — which is why a sample drawn only from these cannot detect the above.
        assert!(dispatch_tool_event("id", "list_agents", &json!(null), None).is_some());
        assert!(dispatch_tool_event("id", "list_agents", &json!({}), None).is_some());
    }

    #[test]
    fn gemini_convert_tool_results_uses_correct_function_name() {
        use crate::ai::backends::gemini::GeminiClient;
        let tr = ToolResult {
            tool_call_id: "tc_1".to_string(),
            tool_name: "list_schedules".to_string(),
            content: "[]".to_string(),
        };
        let msg = Message {
            role: "user".to_string(),
            content: String::new(),
            tool_calls: None,
            tool_results: Some(vec![tr]),
            turn: None,
        };
        let gemini = GeminiClient::new("key".to_string(), "gemini-2.0-flash".to_string(), 4096);
        let out = gemini.convert_messages(vec![msg]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["role"], "user");
        let parts = out[0]["parts"].as_array().expect("parts array");
        assert_eq!(parts[0]["functionResponse"]["name"], "list_schedules");
        assert_eq!(
            parts[0]["functionResponse"]["response"]["name"],
            "list_schedules"
        );
        assert_eq!(parts[0]["functionResponse"]["response"]["content"], "[]");
    }

    #[test]
    fn an_openai_signature_is_not_sent_to_gemini() {
        use crate::ai::backends::gemini::GeminiClient;
        use crate::ai::types::ToolCall;
        let openai_sig = r#"{"openai_reasoning": [{"type": "reasoning", "id": "rs_1"}]}"#;
        let msg = Message {
            role: "assistant".to_string(),
            content: String::new(),
            tool_calls: Some(vec![ToolCall {
                id: "call_1".to_string(),
                name: "list_shells".to_string(),
                arguments: "{}".to_string(),
                thought_signature: Some(openai_sig.to_string()),
            }]),
            tool_results: None,
            turn: None,
        };
        let gemini = GeminiClient::new("key".to_string(), "gemini-2.0-flash".to_string(), 4096);
        let out = gemini.convert_messages(vec![msg]);
        let parts = out[0]["parts"].as_array().expect("parts array");
        let fc = &parts[0]["functionCall"];
        assert_eq!(fc["name"], "list_shells");
        assert!(
            parts[0].get("thoughtSignature").is_none(),
            "an OpenAI reasoning object is not sent as thoughtSignature: {parts:?}"
        );

        let plain = Message {
            role: "assistant".to_string(),
            content: String::new(),
            tool_calls: Some(vec![ToolCall {
                id: "call_2".to_string(),
                name: "list_shells".to_string(),
                arguments: "{}".to_string(),
                thought_signature: Some("sig-string".to_string()),
            }]),
            tool_results: None,
            turn: None,
        };
        let out = gemini.convert_messages(vec![plain]);
        let parts = out[0]["parts"].as_array().expect("parts array");
        assert_eq!(
            parts[0]["thoughtSignature"], "sig-string",
            "a plain string signature is still sent"
        );
    }

    // ── parse_malformed_gemini_call ───────────────────────────────────────────

    #[test]
    fn parse_malformed_gemini_call_basic() {
        let msg = "Malformed function call: print(default_api.run_terminal_command(command='cat README.md', background=false))";
        let result = parse_malformed_gemini_call(msg);
        assert_eq!(result, Some(("cat README.md".to_string(), false)));
    }

    #[test]
    fn parse_malformed_gemini_call_background_true() {
        let msg = "Malformed function call: print(default_api.run_terminal_command(command='df -h', background=true))";
        let result = parse_malformed_gemini_call(msg);
        assert_eq!(result, Some(("df -h".to_string(), true)));
    }

    #[test]
    fn parse_malformed_gemini_call_escaped_quote_in_command() {
        let msg = r"Malformed function call: print(default_api.run_terminal_command(command='echo \'hello\'', background=false))";
        let result = parse_malformed_gemini_call(msg);
        assert_eq!(result, Some(("echo 'hello'".to_string(), false)));
    }

    #[test]
    fn parse_malformed_gemini_call_unrecognised_format_returns_none() {
        let msg = "something completely different";
        assert!(parse_malformed_gemini_call(msg).is_none());
    }

    /// Commentary that mentions `command = 'rm -rf /'` but outside a real call must not match.
    #[test]
    fn parse_malformed_gemini_call_rejects_commentary_outside_call() {
        let msg = "the user might try: command = 'rm -rf /'";
        assert!(parse_malformed_gemini_call(msg).is_none());
    }

    /// `command = '...'` in commentary that accompanies a real (but different) call must
    /// not bleed into the extracted command value.
    #[test]
    fn parse_malformed_gemini_call_uses_only_call_body() {
        // The commentary "command = 'danger'" appears outside the parens.
        let msg =
            r#"Note: command = 'danger'. run_terminal_command(command = "ls", background = false)"#;
        let result = parse_malformed_gemini_call(msg);
        assert_eq!(result, Some(("ls".to_string(), false)));
    }

    /// Real failure: args in different order, double-quoted, extra `target_pane = None`.
    #[test]
    fn parse_malformed_gemini_call_double_quotes_reordered_args() {
        let msg = r#"Malformed function call: print(default_api.run_terminal_command(background = false, command = "cat ~/.daemoneye/config.toml", target_pane = None))"#;
        let result = parse_malformed_gemini_call(msg);
        assert_eq!(
            result,
            Some(("cat ~/.daemoneye/config.toml".to_string(), false))
        );
    }

    #[test]
    fn parse_malformed_gemini_call_double_quotes_background_true() {
        let msg = r#"run_terminal_command(command = "df -h", background = true)"#;
        let result = parse_malformed_gemini_call(msg);
        assert_eq!(result, Some(("df -h".to_string(), true)));
    }

    // ── TokenBreakdown parsing from Gemini usageMetadata ────────────────

    #[test]
    fn gemini_parses_cached_content_token_count() {
        let usage_obj = serde_json::json!({
            "promptTokenCount": 2000,
            "candidatesTokenCount": 500,
            "cachedContentTokenCount": 1200
        })
        .as_object()
        .cloned()
        .unwrap();

        let usage = parse_gemini_usage(&usage_obj);

        assert_eq!(usage.input_tokens, 800); // 2000 - 1200
        assert_eq!(usage.cache_read_tokens, 1200);
        assert_eq!(usage.cache_write_tokens, 0);
        assert_eq!(usage.output_tokens, 500);
        assert_eq!(usage.total(), 2500);
    }

    #[test]
    fn gemini_parses_zero_cache_when_field_absent() {
        let usage_obj = serde_json::json!({
            "promptTokenCount": 1000,
            "candidatesTokenCount": 300
        })
        .as_object()
        .cloned()
        .unwrap();

        let usage = parse_gemini_usage(&usage_obj);

        assert_eq!(usage.input_tokens, 1000);
        assert_eq!(usage.cache_read_tokens, 0);
        assert_eq!(usage.cache_write_tokens, 0);
    }

    // ── M36 phase-10 (S4) — the key travels in the header, not the URL ───────

    #[test]
    fn secrets_gemini_key_in_header() {
        let api_key = "AIzaSyEXAMPLEKEY0123456789";
        let request = gemini_stream_request(
            &reqwest::Client::new(),
            "gemini-2.5-flash",
            api_key,
            &json!({"contents": []}),
        )
        .build()
        .expect("a well-formed request always builds");
        let url = request.url().to_string();
        assert!(
            !url.contains("key="),
            "the URL must hold no key parameter: {url}"
        );
        assert!(
            !url.contains(api_key),
            "the URL must hold no part of the key: {url}"
        );
        let header = request
            .headers()
            .get("x-goog-api-key")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert_eq!(
            header, api_key,
            "the key must travel in the x-goog-api-key header"
        );
    }

    #[test]
    fn frame_handler_streams_tokens_dispatches_tools_and_propagates_error() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut handler = GeminiFrameHandler::new("gemini-2.5-flash");
        let mut first_token_seen = false;
        let mut usage = TokenBreakdown::default();

        handler
            .on_frame(
                &json!({
                    "candidates": [{
                        "content": {
                            "parts": [
                                {"text": "hello"},
                                {"functionCall": {"name": "list_shells"}}
                            ]
                        },
                        "finishReason": "MAX_TOKENS"
                    }],
                    "usageMetadata": {"promptTokenCount": 80, "candidatesTokenCount": 20}
                }),
                &tx,
                &mut first_token_seen,
                &mut usage,
            )
            .unwrap();
        assert!(first_token_seen);
        assert_eq!(usage.input_tokens, 80);
        assert_eq!(usage.output_tokens, 20);
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Truncated)));
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Token(t)) if t == "hello"));
        assert!(matches!(
            rx.try_recv(),
            Ok(AiEvent::Tool(crate::ai::PendingCall {
                kind: crate::ai::CallKind::Shell(ShellCall::ListShells { .. }),
                ..
            }))
        ));

        let err = handler
            .on_frame(
                &json!({"error": {"message": "internal error"}}),
                &tx,
                &mut first_token_seen,
                &mut usage,
            )
            .unwrap_err();
        assert!(err.to_string().contains("internal error"));
    }

    /// An unrecoverable `MALFORMED_FUNCTION_CALL` fails the call once — one
    /// request, and no `AiEvent::Error` on the channel (the caller turns the
    /// returned `Err` into the single user-visible error). The Err text
    /// carries "malformed function call" and the raw `finishMessage`.
    #[tokio::test]
    async fn gemini_malformed_call_is_reported_once() {
        use std::sync::atomic::Ordering;
        let (base, hits) = crate::ai::backends::test_support::serve_raw(
            crate::ai::backends::test_support::sse_response(&[r#"{"candidates":[{"finishReason":"MALFORMED_FUNCTION_CALL","finishMessage":"garbage"}]}"#]),
        )
        .await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let res = drive_sse_stream(
            || {
                crate::ai::http()
                    .post(format!("{base}/v1beta/models/m:streamGenerateContent"))
                    .json(&serde_json::json!({}))
            },
            || GeminiFrameHandler::new("gemini-2.5-flash"),
            tx,
        )
        .await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "a fatal error is not retried"
        );
        assert!(
            !matches!(rx.try_recv(), Ok(AiEvent::Error(_))),
            "an unrecoverable malformed call must not emit AiEvent::Error itself"
        );
        let err = res.expect_err("an unrecoverable malformed call fails the call");
        let text = err.to_string();
        assert!(
            text.contains("malformed function call") && text.contains("garbage"),
            "got: {text}"
        );
    }

    /// A classic-shape Gemini error frame (`code` is an integer HTTP status,
    /// `status` the symbolic name) with a transient status is retried with
    /// the stall budget (retry-normalization).
    #[tokio::test]
    async fn gemini_unavailable_frame_is_retried() {
        use std::sync::atomic::Ordering;
        let (base, hits) = crate::ai::backends::test_support::serve_raw(
            crate::ai::backends::test_support::sse_response(&[
                r#"{"error":{"code":503,"message":"UNAVAILABLE","status":"UNAVAILABLE"}}"#,
            ]),
        )
        .await;
        let res = drive_sse_stream(
            || {
                crate::ai::http()
                    .post(format!("{base}/v1beta/models/m:streamGenerateContent"))
                    .json(&serde_json::json!({}))
            },
            || GeminiFrameHandler::new("gemini-2.5-flash"),
            tokio::sync::mpsc::unbounded_channel().0,
        )
        .await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            3,
            "1 + 2 stall retries for a transient frame"
        );
        assert!(res.is_err(), "an exhausted stall budget fails the call");
    }

    /// `"error": null` — what a proxy that always sends the key produces —
    /// must be processed as if the key were absent (C24): the token streams
    /// and the call completes.
    #[tokio::test]
    async fn gemini_error_null_is_not_an_error() {
        let (base, _hits) = crate::ai::backends::test_support::serve_raw(
            crate::ai::backends::test_support::sse_response(&[
                r#"{"error":null,"candidates":[{"content":{"parts":[{"text":"hi"}]}}]}"#,
                "[DONE]",
            ]),
        )
        .await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let res = drive_sse_stream(
            || {
                crate::ai::http()
                    .post(format!("{base}/v1beta/models/m:streamGenerateContent"))
                    .json(&serde_json::json!({}))
            },
            || GeminiFrameHandler::new("gemini-2.5-flash"),
            tx,
        )
        .await;
        assert!(res.is_ok(), "a null error must not fail the call");
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Token(t)) if t == "hi"));
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Done(_))));
    }
}
