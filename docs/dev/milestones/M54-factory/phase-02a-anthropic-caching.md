# Phase 02a: anthropic-caching

**Milestone:** M54 — Factory foundations
**Status:** done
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

- [x] `grep -c 'fn request_body' src/ai/backends/anthropic.rs` prints 1.
- [x] `grep -c 'fn a_tool_request_caches_the_system_prompt_and_the_conversation\|fn a_request_without_tools_carries_no_cache_marker\|fn an_empty_system_prompt_gets_no_system_block\|fn the_same_request_renders_byte_identical' src/ai/backends/anthropic.rs` prints 4.
- [x] `git diff --stat e67e916c HEAD -- src/cost.rs src/ai/types/wire.rs src/daemon/stream/conversation_helpers.rs` prints nothing (the response side is untouched; `e67e916c` is the last commit before this phase).
- [x] All four gates pass.
- [x] **Live check, at review (Claude Code; billed, about $0.25).**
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

### Update — 2026-12-27 01:01 (complete, server-authored)

**Summary:** Built Anthropic prompt caching per the phase spec. The request body moved out of `chat` into a pure `pub(crate) fn request_body(&self, system, messages, tools) -> Value` on `AnthropicClient` (grep count 1); with tools the system prompt becomes one text block carrying `{"type":"ephemeral"}` `cache_control` (caching tools+system together) and a top-level `"cache_control": {"type": "ephemeral"}` lets the API advance the second breakpoint over the conversation, with no TTL field; an empty system keeps `"system": ""` but still gets the top-level marker; requests without tools keep the plain string system and no marker. `chat` calls `request_body` with `use_tools.then(|| get_tool_definition(&tools))`; headers (incl. `anthropic-version: 2023-06-01`) untouched, as are `src/cost.rs`, `src/ai/types/wire.rs`, and `conversation_helpers.rs` (`git diff --stat e67e916c HEAD` on those prints nothing). All four fixed-name tests added to the module's `mod tests` (grep count 4); the architecture line 154 got the one added clause; the README row and Status were left `in-progress` for the server to finalize.

**Notes for review:** Mutation evidence — (1) top-level marker removed: `a_tool_request_caches_the_system_prompt_and_the_conversation` FAILED ("the top-level marker lets the API move the second breakpoint forward", `test result: FAILED. 0 passed; 1 failed`), then restored, `test result: ok. 1 passed`; (2) marker added to the no-tools branch too: `a_request_without_tools_carries_no_cache_marker` FAILED ("a one-shot request must not pay for a cache write: {…\"cache_control\":{\"type\":\"ephemeral\"}…}", `test result: FAILED. 0 passed; 1 failed`), then restored, `test result: ok. 1 passed`. Gate tails: `cargo fmt --all` clean; `cargo build` — "Finished `dev` profile … in 7.18s", zero warnings; `cargo clippy --all-targets --all-features -- -D warnings` — "Finished … in 23.43s"; `cargo test` — "test result: ok. 5133 passed; 0 failed; 10 ignored" plus all integration suites ok (16 result lines, 0 failures). The live billed check (~$0.25) is deferred to review per the spec's "Live check, at review" criterion. One clippy pass flagged a leftover unused test helper (`tool_selection`, left from the red-test stub) which I deleted; no lint suppressions added. Committed as `4d976124 feat: mark the anthropic request cacheable on tool requests`; `git status --short` is clean.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST

test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 6 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.84s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (277634): No such process
kill: (-278333): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96637e594ee9d315)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-3f33b4506b7845b3)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ea372f20b9643f55)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-301651d38a447d98)
     Running tests/hygiene.rs (target/debug/deps/hygiene-ad3ee0504063145c)
     Running tests/integration.rs (target/debug/deps/integration-99b3ee85a71f1520)
     Running tests/isolation.rs (target/debug/deps/isolation-e93bb47c15da6cfb)
     Running tests/layering.rs (target/debug/deps/layering-fb7d8700321308b0)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-5642605bfd90a871)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-669249bc0b95c15e)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-2c37c0e540853b66)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b748ce201a49960b)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-922b5ab611791dd9)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1b5c93861339116c)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-018cf2534ef21825)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/architecture.md` — +3 -1
- `docs/dev/milestones/M54-factory/phase-02a-anthropic-caching.md` — +6 -0
- `src/ai/backends/anthropic.rs` — +135 -12

**Commit:** 4d97612421dcab7d70421c12434e1efefa6a4137

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-27 (live check, at review — Claude Code)

A throwaway `HOME` whose only model is `[models.default]` = `claude-opus-5-5` (key by `{ file = … }` reference, `[models.opus]`'s prices), `[webhook] enabled = false`, the debug build of `4d976124`. Two runs of `daemoneye ask --raw "Call the list_shells tool exactly once, then reply with the single word done."` about one second apart; both answered `done`. From the `ai_cost` events:

| Run | Call | Uncached input | Cache write | Cache read | Output | Cost |
|---|---|---|---|---|---|---|
| 1 | 1 | 4 | 28,252 | 0 | 27 | $0.1418 |
| 1 | 2 | 2 | 70 | 28,252 | 3 | $0.0061 |
| 2 | 1 | 4 | 3,203 | 25,047 | 27 | $0.0216 |
| 2 | 2 | 2 | 70 | 28,250 | 3 | $0.0061 |

- Run 1's second call read exactly what its first call wrote (28,252 tokens), with a nonzero `cache_read_cost_usd` ($0.00565).
- Run 2's first call read the tools and system prompt from cache (25,047 tokens), and wrote only its user turn, which carries the per-turn context.
- A full run cost $0.148 cold and $0.028 warm, against the spike's $0.227 for the same probe with no caching.
- The probe daemon was stopped with `daemoneye stop`, no process is left under the throwaway `HOME`, and `find ~/.daemoneye -newer <marker> -not -path '*/var/*'` lists nothing.

### Review verdict — 2026-12-27

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none
- **Calibration:** none. The reviewer's independent gate run: fmt clean, build and clippy clean, `cargo test` lib `test result: ok. 5133 passed; 0 failed; 10 ignored`, every other suite ok. The mutation evidence is quoted in the completion entry with its `test result:` lines.
