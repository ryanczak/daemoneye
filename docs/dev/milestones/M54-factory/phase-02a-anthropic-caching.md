# Phase 02a: anthropic-caching

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 01 (spike)
**Estimated diff:** ~150 lines, about two-thirds tests
**Tags:** language=rust, kind=feature, size=s

## Goal

Opus requests use prompt caching. The spike measured two Opus turns over a ~28k-token prompt with `cache_read_tokens: 0` and `cache_write_tokens: 0`, at $0.227. The architect role (M54 decision 3) will run many turns over the same system prompt, tools and growing history, so each request should read the prefix the previous one wrote. A cache read costs $0.20 per million tokens on `[models.opus]` against $4 uncached; a write costs $5.

**What changes.** Only the request body that `AnthropicClient::chat` builds in `src/ai/backends/anthropic.rs`. The response side is done already:
- `parse_anthropic_start_usage` reads `cache_read_input_tokens` and `cache_creation_input_tokens` into `TokenBreakdown`;
- `src/cost.rs` bills each bucket at its own rate, and the `ai_cost` event carries the cache tokens and costs;
- `last_prompt_tokens` and the `ai_turn` event's `prompt_tokens` already sum all three input buckets, so the context percentage and compaction keep working when most input is cached.

None of those files change.

**The body, for a request with tools** (`use_tools = true`: every chat turn and every ghost turn):
- **`system` becomes an array of one text block carrying the first breakpoint:**
  `[{"type": "text", "text": <system>, "cache_control": {"type": "ephemeral"}}]`.
  Tools render before system, so this one breakpoint caches the tools and the system prompt together. The system prompt is the role text plus `BASE_PROMPT` (`config::system_prompt`), the same bytes on every turn of a session. The per-turn context (host, shells, time) goes in the user message, not here.
- **A top-level `"cache_control": {"type": "ephemeral"}` on the body: automatic caching.** The API puts this second breakpoint on the last cacheable block and moves it forward each request, so each turn reads the whole earlier conversation and writes only what the last turn added. Two of the four breakpoint slots are used.
- **The TTL stays at the default 5 minutes.** No `ttl` field is sent.
- **An empty system prompt keeps today's `"system": ""`**, with no system block (an empty text block is refused). The top-level marker still applies.

**A request without tools is unchanged** (`use_tools = false`: the digest, auto-naming, the briefing and the webhook watchdog). It keeps the plain string `system` and no marker. These are one-shot calls whose prompts are not sent again, so a cache write would cost 1.25× with nothing reading it.

**Where things go.** Move the body out of `chat` into a pure method on `AnthropicClient`:
```rust
pub(crate) fn request_body(&self, system: &str, messages: Vec<Message>, tools: Option<Value>) -> Value
```
`tools` is `Some(get_tool_definition(&tools))` when `use_tools` is true, and `None` otherwise. `chat` calls it and sends what it returns. The headers stay the same, including `anthropic-version: 2023-06-01`.

**Scoping hints.** The closed file list is:
- `src/ai/backends/anthropic.rs`. Its production code is 369 lines, under the 800-line cap. Its tests are about 450 lines, under 2000.
- `docs/architecture.md`, line 154 only. After "per-provider SSE streaming (Anthropic / OpenAI / Gemini)", add one clause: the Anthropic backend marks the system prompt and the conversation cacheable on requests with tools.
- this phase doc.

You have 1200 turns. Make your first edit by turn 15: write `a_tool_request_caches_the_system_prompt_and_the_conversation` against a `request_body` stub, and watch it fail.

**Gotcha.** If a test fails that does not touch these files, run it alone with a fresh `HOME` (keep `CARGO_HOME` and `RUSTUP_HOME` pointing at `/home/matt`). Report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the work: the first red test, `request_body` and the `chat` call site, the remaining tests, the architecture line.
2. **Implement** it. Tests go in `anthropic.rs`'s `mod tests`, with these fixed names:
   - `a_tool_request_caches_the_system_prompt_and_the_conversation`: with `tools: Some(json!([{"name": "t", "description": "d", "input_schema": {"type": "object"}}]))` and a two-message history, the body has:
     - `body["system"]` equal to `json!([{"type": "text", "text": <system>, "cache_control": {"type": "ephemeral"}}])`;
     - `body["cache_control"]` equal to `json!({"type": "ephemeral"})`;
     - `body["tools"]` equal to the tools passed in;
     - `body["stream"]` equal to `true`.
   - `a_request_without_tools_carries_no_cache_marker`: with `tools: None`, `body["system"]` is the plain string, and `serde_json::to_string(&body)` does not contain `cache_control`.
   - `an_empty_system_prompt_gets_no_system_block`: with tools and `system = ""`, `body["system"]` is `json!("")` and `body["cache_control"]` is still `json!({"type": "ephemeral"})`.
   - `the_same_request_renders_byte_identical`, which checks two things:
     - `get_tool_definition(&ToolSelection { loaded: vec![], dynamic: vec![] })` rendered twice serialises to the same string. Two bodies built from the same input also serialise to the same string.
     - A body built from the same history plus one more user message has a `messages` array whose first elements equal the shorter body's `messages`, element for element.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the top-level marker left out, which fails `a_tool_request_caches_the_system_prompt_and_the_conversation`;
   - the markers added whatever `tools` is, which fails `a_request_without_tools_carries_no_cache_marker`.

   Restore each mutation and show its test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `grep -c 'fn request_body' src/ai/backends/anthropic.rs` prints 1.
- [ ] `grep -c 'fn a_tool_request_caches_the_system_prompt_and_the_conversation\|fn a_request_without_tools_carries_no_cache_marker\|fn an_empty_system_prompt_gets_no_system_block\|fn the_same_request_renders_byte_identical' src/ai/backends/anthropic.rs` prints 4.
- [ ] `git diff --stat e67e916c HEAD -- src/cost.rs src/ai/types/wire.rs src/daemon/stream/conversation_helpers.rs` prints nothing (the response side is untouched; `e67e916c` is the last commit before this phase).
- [ ] All four gates pass.
- [ ] **Live check, at review (Claude Code; billed, about $0.25).**
  - Set up a throwaway `HOME` whose `[models.default]` is `claude-opus-5-5`, with its key by `{ file = … }` reference.
  - Run one `daemoneye ask --raw` that makes the model call one read-only tool. This gives two model calls: the call, then the answer after the auto-denied result.
  - The run log's second call shows `cache_read_tokens` > 0, close to the first call's `cache_write_tokens`. Its `ai_cost` event shows a nonzero `cache_read_cost_usd`.
  - A second `ask` started within 5 minutes reads the tools and system prompt from cache on its first call.
  - The real `~/.daemoneye` is unchanged (a `find -newer` marker check).

## Out of scope

- The 1-hour TTL and keep-alive pings. Measure real factory gaps first.
- Cache diagnostics, `thinking` / `effort` settings, and moving per-turn context into mid-conversation system messages.
- A digest compaction rewrites the history once, so its next turn writes the cache again. This is expected.
- The OpenAI and Gemini backends, whose caching is implicit (02b covers OpenAI's Responses API).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 00:24 (started)

Work has begun on the caching markers in the Anthropic request body: the first
red test, then `request_body` + the `chat` call site, the remaining tests, and
the architecture line.
