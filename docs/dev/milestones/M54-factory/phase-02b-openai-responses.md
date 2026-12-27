# Phase 02b: openai-responses

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 01 (spike)
**Estimated diff:** ~450 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

The OpenAI backend speaks the **Responses API** (`POST /v1/responses`) to `api.openai.com`, so the reviewer model `gpt-6.3-astra` can call tools. The spike measured that this model refuses every tool call on `/chat/completions` ("function tools conflict with … reasoning_effort in Chat Completions") and calls tools on `/v1/responses`. OpenAI's own guide says the GPT-6 models need the Responses API for tool calling.

**Which API a request uses.** Requests to `api.openai.com` use the Responses API: the provider is `openai` and the resolved base URL starts with `https://api.openai.com`. Every other base URL (Ollama, LM Studio, vLLM, a proxy) keeps `/chat/completions`, unchanged. This is the same host rule the backend already uses to pick `max_completion_tokens`. There is no config key.

**Where things go.** A new child module, `src/ai/backends/openai_responses.rs`, declared from `openai.rs`. It holds:
- the request body;
- the conversion of the history into `input` items;
- the tool conversion;
- a `SseFrameHandler` for the Responses stream.

`OpenAiClient::chat` branches on the host rule and posts to `{base_url}/responses` through the same `drive_sse_stream`. The chat-completions path stays as it is.

## The API, as measured (2026-12-27)

The fixtures are in `tests/fixtures/openai/responses/`, and their README says how each was captured. Treat them as the contract: build the frame handler's tests on them, not on shapes written by hand.

**Request body:**
```json
{
  "model": "gpt-6.3-astra",
  "stream": true,
  "store": false,
  "include": ["reasoning.encrypted_content"],
  "instructions": "<system prompt>",
  "input": [ ...items... ],
  "max_output_tokens": 8192,
  "tools": [ {"type": "function", "name": "list_shells", "description": "…", "parameters": {…}, "strict": false} ]
}
```
- `store: false` keeps the call stateless (no `previous_response_id`). The history is replayed in full on every request.
- `max_output_tokens` is the entry's effective max tokens. It counts reasoning tokens too.
- `tools` and `include` are sent only when `use_tools` is true. Without tools, both are left out.
- No `reasoning` field is sent, so the model's default effort applies.
- **Tools are flat.** The Responses shape is `{type, name, description, parameters, strict}`. Chat Completions nests the same fields under `function`. Convert the output of `get_openai_tool_definition` by lifting each entry's `function` fields to the top level; this covers the static tools, the MCP tools and the group catalog alike.
- **Send `"strict": false` explicitly.** If `strict` is omitted, Responses tries to normalise the schema into strict mode. Strict mode makes every property required, so the model would send nulls for our optional arguments.

**Input items, in history order:**
- A user turn: `{"role": "user", "content": "<text>"}`.
- A plain assistant turn: `{"role": "assistant", "content": "<text>"}`.
- An assistant turn with tool calls, in this order:
  1. its stored reasoning items, verbatim (see below);
  2. a `{"role": "assistant", "content": "<text>"}` item, only when the text is non-empty;
  3. one `{"type": "function_call", "call_id": "<tool call id>", "name": "<name>", "arguments": "<the JSON string>"}` per call.
- Tool results: one `{"type": "function_call_output", "call_id": "<tool_call_id>", "output": "<content>"}` per result.

`round-trip-input.json` is a real input the API accepted in this shape: a reasoning item and its `function_call`, followed by the `function_call_output`.

**Stream frames.** Every `data:` payload names its own `type`; ignore the `event:` lines and any type you do not handle.
- `response.output_text.delta` → `AiEvent::Token(delta)`.
- `response.output_item.added` with `item.type == "function_call"` starts a call (`item.call_id`, `item.name`, keyed by `output_index`).
- `response.function_call_arguments.delta` appends `delta` to that call. Its `.done` frame carries the whole `arguments`.
- `response.output_item.done` carries the finished item, and is authoritative:
  - a `function_call` item takes its `call_id`, `name` and `arguments` from here;
  - a `reasoning` item is kept whole as JSON. Only this frame's `encrypted_content` is complete; the `.added` one may not be.
- `response.completed` carries `response.usage`:
  `{"input_tokens": 84, "input_tokens_details": {"cached_tokens": 0, "cache_write_tokens": 0, …}, "output_tokens": 78, "output_tokens_details": {"reasoning_tokens": 61}, …}`.
  Map it to `TokenBreakdown` so the three input buckets sum to `input_tokens`:
  - `cache_read_tokens` = `cached_tokens`;
  - `cache_write_tokens` = `cache_write_tokens`;
  - `input_tokens` = the rest (saturating);
  - `output_tokens` = `output_tokens` (reasoning tokens are billed as output and are already inside it).
- `response.incomplete` (`response.incomplete_details.reason`) takes the usage the same way, and sends one `AiEvent::Notice`:
  - `max_output_tokens`: the chat path's `length` truncation notice;
  - `content_filter`: its content-filter notice;
  - any other reason: a notice naming it.
- `response.failed` (`response.error.message`) and a frame with `type == "error"` (`message` at the top level or under `error`) end the stream with an error. Classify both through `retry_class::is_transient(None, Some(<the error object>), None)` exactly as the chat path does: a transient error is wrapped in `TransientProviderError`.
- Any `response.output_item.added` or `*.delta` frame sets `first_token_seen`. Reasoning streams no visible text, so waiting for text alone would trip the first-token timeout.

**At stream end** (`on_stream_end`), emit the tool calls in `output_index` order through `emit_tool_call_raw_json`, with the id set to the item's `call_id`. When the response had reasoning items, the **first** tool call's `thought_signature` is `{"openai_reasoning": [<each reasoning item, verbatim, in order>]}` serialised to a string, and the others carry `None`. When converting the history back, replay a `thought_signature` only when it parses as an object with an `openai_reasoning` array; ignore any other value (Anthropic's and Gemini's signatures share the field). Reasoning on a turn with no tool call is not kept.

**Gotcha: the other backends read `thought_signature` too**, and a session can switch models (`/model`). Today `anthropic.rs` pushes a `thinking` block for any signature that parses as JSON, and `gemini.rs` sends any signature as `thoughtSignature`. Both would send a malformed request after an OpenAI turn. Guard both:
- Anthropic echoes a thinking block only when the parsed value has `thinking` and `signature` strings.
- Gemini skips a signature that parses as a JSON object.

## Scope

**Scoping hints.** The closed file list is:
- `src/ai/backends/openai_responses.rs` (new). Keep its tests in a sibling `openai_responses_tests.rs` if the file passes about 600 lines; the cap is 800 production lines and 2000 test lines.
- `src/ai/backends/openai.rs`: the host rule, the branch, the module declaration. It has 323 production lines.
- `src/ai/backends/anthropic.rs` and `src/ai/backends/gemini.rs`: the guard and its test only. Each has about 400 production lines.
- `docs/architecture.md`, line 154 only. Add a clause: the OpenAI backend uses the Responses API on `api.openai.com` and Chat Completions elsewhere.
- this phase doc.

The fixtures are already in the tree; do not edit them. You have 1200 turns. Make your first edit by turn 15: write `the_responses_stream_emits_the_tool_call_and_its_reasoning` against a stub handler, and watch it fail.

**Gotcha.** If a test fails that does not touch these files, run it alone with a fresh `HOME` (keep `CARGO_HOME` and `RUSTUP_HOME` pointing at `/home/matt`). Report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the work: the first red test, the frame handler, the input and tool conversion, the body and the branch, the two guards, the remaining tests, the architecture line.
2. **Implement** it. Tests have fixed names and live beside the code they test. A fixture test feeds each `data: ` payload of the file, parsed, to `on_frame`, then calls `on_stream_end` and reads the events from the channel.
   - `the_responses_stream_emits_the_tool_call_and_its_reasoning` (`reasoning-tool-call.sse`) checks:
     - exactly one tool call: `list_shells`, with id `call_f0d9645c2048491eab0887dc8ca2a7eb`;
     - its `thought_signature` parses to `{"openai_reasoning": [<one item>]}`, whose `type` is `reasoning`, `id` is `rs_06f19fc6c51fc3cf016b30686c8f2087d0a096e1b7f22d4eab` and `encrypted_content` is `gAAAAA-fixture-placeholder`;
     - the usage reads input 84, cache read 0, output 78;
     - no `Token` event.
   - `the_responses_stream_streams_the_answer_text` (`text-answer.sse`): the `Token` events join to `397 done`, there is no tool call, and the usage reads input 179 and output 6.
   - `a_tool_call_without_reasoning_has_no_signature` (`tool-call.sse`): one `list_shells` call whose `thought_signature` is `None`.
   - `the_history_round_trips_into_responses_input`: a history of a user turn, then an assistant turn with the tool call and signature the first test produced, then its tool result `s0 (idle)`. Its converted `input` equals `round-trip-input.json` item for item, compared as `serde_json::Value`. Leave out the fields the fixture carries that the conversion does not send: the function call's `id` and `status`. Say in the test how the comparison treats them.
   - `responses_usage_splits_cached_and_written_input`: from `{"input_tokens": 1000, "input_tokens_details": {"cached_tokens": 600, "cache_write_tokens": 100}, "output_tokens": 50}`, the breakdown is input 300, cache read 600, cache write 100, output 50.
   - `an_incomplete_response_says_why`: a `response.incomplete` frame with reason `max_output_tokens` sends the truncation notice and takes the usage.
   - `a_failed_response_ends_with_its_error`: a `response.failed` frame whose error has a non-transient code returns an error naming its message. An `{"type": "error", "message": "…", "code": "server_error"}` frame returns a `TransientProviderError`.
   - `the_responses_body_is_stateless_and_flat` checks the body built with tools:
     - `store` is `false`, `include` is `["reasoning.encrypted_content"]`, `instructions` is the system prompt, and `max_output_tokens` is set;
     - there is no `messages`, `stream_options`, `max_tokens` or `max_completion_tokens`;
     - every tool has `type`, `name`, `parameters` and `"strict": false` at its top level, and no `function` key;
     - without tools, the body has neither `tools` nor `include`.
   - `only_api_openai_com_uses_responses`: the host rule is true for `https://api.openai.com/v1`, and false for `http://localhost:11434/v1`, `http://localhost:1234/v1` and `https://example.com/v1`.
   - `an_openai_signature_is_not_sent_as_thinking` (`anthropic.rs`): a tool call whose signature is `{"openai_reasoning": […]}` converts with no `thinking` block. A real `{"thinking": "t", "signature": "s"}` signature still yields one.
   - `an_openai_signature_is_not_sent_to_gemini` (`gemini.rs`): the same OpenAI signature gives a `functionCall` part with no `thoughtSignature`. A plain string signature is still sent.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give three production mutations with their failing output, pinning only the `test result:` lines:
   - the reasoning items not attached, which fails `the_responses_stream_emits_the_tool_call_and_its_reasoning`;
   - `strict` left out of the tools, which fails `the_responses_body_is_stateless_and_flat`;
   - the Anthropic guard removed, which fails `an_openai_signature_is_not_sent_as_thinking`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/ai/backends/openai_responses.rs` succeeds.
- [ ] `grep -rhoE 'fn (the_responses_stream_emits_the_tool_call_and_its_reasoning|the_responses_stream_streams_the_answer_text|a_tool_call_without_reasoning_has_no_signature|the_history_round_trips_into_responses_input|responses_usage_splits_cached_and_written_input|an_incomplete_response_says_why|a_failed_response_ends_with_its_error|the_responses_body_is_stateless_and_flat|only_api_openai_com_uses_responses|an_openai_signature_is_not_sent_as_thinking|an_openai_signature_is_not_sent_to_gemini)\b' src/ai/backends | sort -u | wc -l` prints 11.
- [ ] `git diff --stat b38575bb HEAD -- tests/fixtures/openai` prints nothing (the fixtures are unchanged since they were committed with this phase doc).
- [ ] All four gates pass.
- [ ] **Live check, at review (Claude Code; billed, about $1).** Use a throwaway `HOME` whose `[models.default]` is `[models.openai]`'s entry (`gpt-6.3-astra`, key by `{ file = … }` reference, its prices).
  - One `daemoneye ask --raw` that makes the model call one read-only tool completes, with two model calls and their `ai_cost` events. This failed with a 400 in the spike.
  - A request that makes the model reason before its tool call completes too. The run log shows the second call accepted the replayed reasoning item.
  - The real `~/.daemoneye` is unchanged (a `find -newer` marker check).

## Out of scope

- A per-model choice of API, a `reasoning` effort setting, and reasoning summaries shown in the chat.
- `previous_response_id` and stored responses (`store: true`).
- Built-in OpenAI tools (web search, code interpreter) and `parallel_tool_calls`.
- Keeping reasoning on a turn that ends without a tool call.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 01:40 (started)

Work begun on phase 02b: the Responses API in the OpenAI backend. Plan: the first
red fixture test, then the frame handler, the input/tool conversion, the body and
the host-rule branch in `openai.rs`, the two `thought_signature` guards
(Anthropic, Gemini), the remaining tests, and the architecture-doc clause.

### Update — 2026-12-27 02:30 (end-to-end verification)

Ran the acceptance criteria against the real artifacts:

```
$ test -f src/ai/backends/openai_responses.rs && echo present
present

$ grep -rhoE 'fn (the_responses_stream_emits_the_tool_call_and_its_reasoning|...|an_openai_signature_is_not_sent_to_gemini)\b' src/ai/backends | sort -u | wc -l
11

$ git diff --stat b38575bb HEAD -- tests/fixtures/openai
(no output — the fixtures are unchanged)
```

All 11 pinned tests pass against the real fixture files under
`tests/fixtures/openai/responses/` (parsed straight from the `.sse` payloads;
the round-trip test compares its converted `input` item for item against the
real `round-trip-input.json` the API accepted). Gate tails:

```
cargo fmt --all -- --check   -> clean
cargo build                  -> "Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.59s" (zero warnings)
cargo clippy --all-targets --all-features -- -D warnings -> "Finished `dev` profile ... in 23.11s"
cargo test                   -> lib: "test result: ok. 5144 passed; 0 failed; 10 ignored"; all targets: 5328 passed, 0 failed
```

Live check against `api.openai.com` is left to the reviewer (billed, per the
phase doc).
