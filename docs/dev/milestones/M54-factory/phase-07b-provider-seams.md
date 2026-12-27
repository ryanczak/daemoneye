# Phase 07b: provider seams for the role loop

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 07a
**Estimated diff:** ~450 lines, about half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Phase 07c's role loop calls `AiClient::chat` itself for one architect or reviewer step. Three things it needs are missing from the `ai` layer today:

1. **A narrow tool set.** `select_tools` always renders every core tool (about fifty) plus `load_tools`. A role must see only its own few tools and its result tool.
2. **The result tools reaching the caller.** A call to `submit_phase_doc` or `submit_review` is dropped as an unknown tool, because `dispatch_tool_event` passes through only unknown names that start with `mcp__`.
3. **A typed provider failure.** Rule 14 parks a run on `quota` when a provider's rate or usage limit is hit, and on `infra` when the endpoint is down. The HTTP path fails today with an untyped `anyhow::bail!("API error {status}: {text}")`, and the in-stream error frames are plain errors too. The loop must tell quota from infra without reading message text.

This phase adds those three seams and nothing else. No behaviour of the chat, `ask` or a ghost changes.

## Behaviour

### A narrow tool set (`src/ai/tools/dynamic.rs`, `src/ai/tools/schema.rs`)

`ToolSelection` gains `only: Option<Vec<String>>`.
- **`None`** (every existing caller): rendering is exactly what it is today.
- **`Some(names)`:** the static part of the render is the `TOOLS` entries whose name is in `names`, in `TOOLS` order. `load_tools` is not added unless `names` lists it, and `loaded` is ignored. The dynamic tools still render by `ToolSelection::renders`, as today.

All three renders (`get_tool_definition`, `get_openai_tool_definition`, `get_gemini_tool_definition`) go through one selection helper. The OpenAI Responses path reuses the chat render, so it follows too. The compiler names every `ToolSelection { .. }` literal to update; each takes `only: None`.

### The result tools (`src/ai/tools/dynamic.rs`, `src/ai/tools/dispatch.rs`)

- `pub const RESULT_TOOL_NAMES: &[&str] = &["submit_phase_doc", "submit_review"];` in `dynamic.rs`, re-exported from `crate::ai` next to `DynamicTool`.
- `dispatch_tool_event` maps a call whose name is in `RESULT_TOOL_NAMES` to `AiEvent::Tool(PendingCall { kind: CallKind::Mcp { name, arguments }, .. })`, the same shape as an `mcp__` call. Its `wire_name()` is then the name itself, so the call replays in history unchanged.
- No other unknown name changes: `frobnicate` still gives `None`.

The chat and ghosts never render these tools, so no chat or ghost call reaches the new arm.

### A typed provider failure (`src/ai/retry_class.rs`, `src/ai/mod.rs`, `src/ai/backends/`)

**`pub enum FailureKind { Quota, RateLimited, Unavailable, Rejected }`.**

**`pub(crate) fn classify(status: Option<u16>, error: Option<&Value>) -> FailureKind`** lives beside `is_transient` and uses its code lists and code reader. The first matching rule wins:
1. any code in `PERMANENT_CODES` gives `Quota`, even on a 429;
2. a rate-limit code (`rate_limit_error`, `rate_limit_exceeded`, `rate_limit_reached`, `too_many_requests`, `RESOURCE_EXHAUSTED`, `slow_down`), or status 429, gives `RateLimited`;
3. any other code in `TRANSIENT_CODES`, or status 408, 529 or 5xx, gives `Unavailable`;
4. anything else gives `Rejected`, such as a 400, 401, 403 or 404, or no status and no known code.

Put a rate-limit code in its own list if `TRANSIENT_CODES` lacks it, such as `RESOURCE_EXHAUSTED`. `is_transient`'s answers must not change.

**`pub struct ProviderFailure { pub kind: FailureKind, pub status: Option<u16>, message: String }`** implements `std::error::Error`. Its `Display` is exactly the text the error carries today:
- `API error {status}: {text}` on the HTTP path;
- the frame's existing message on the stream path.

**`pub fn provider_failure(e: &anyhow::Error) -> Option<&ProviderFailure>`** walks `e.chain()` and downcasts each link.

Attach it at every site where a provider's error leaves today:
- the HTTP bail in `src/ai/mod.rs` (`send_with_retry_inner`);
- each backend's in-stream error-frame error: Anthropic, OpenAI chat, OpenAI Responses (both frame kinds), and Gemini. `grep -n 'is_transient' src/ai/backends/*.rs` finds them.

Where a frame is wrapped in `TransientProviderError`, the `ProviderFailure` goes inside it. `TransientProviderError` then implements `source()` as `Some(self.0.as_ref())`, so `provider_failure` reaches the inner error through the chain. `classify_drain_error` must still class that error as `Stall`; it downcasts the outer type, which does not change.

The circuit-open refusal and transport (`reqwest`) errors stay untyped. Phase 07c classes them as infra by their absence of a `ProviderFailure`.

## Scope

**Scoping hints.** The closed file list:
- `src/ai/tools/dynamic.rs`, `src/ai/tools/schema.rs`, `src/ai/tools/dispatch.rs` and their existing test files (`grep -ln 'mod tests' src/ai/tools/` and the `#[path]` lines show where the tests live);
- `src/ai/retry_class.rs` (its inline tests), `src/ai/mod.rs`, `src/ai/backends/mod.rs`, `anthropic.rs`, `openai.rs`, `openai_responses.rs`, `gemini.rs` and their existing test files;
- every `ToolSelection { .. }` literal the compiler names: one field each, `only: None`;
- `src/factory/roles_tests.rs`: one test;
- this phase doc.

**File caps.** Several of these files are large. Check each one you grow against `tests/hygiene_allowlist.txt` and the 800-line production cap. If one goes over, add an allowlist line with the reason, as the file's header in that list shows.

Make your first edit by turn 10, then work in this order:
1. `only` and the selection helper;
2. `RESULT_TOOL_NAMES` and the dispatch arm;
3. `FailureKind`, `classify`, `ProviderFailure`, `provider_failure`;
4. the HTTP site;
5. the stream sites and `TransientProviderError::source`.

Run `cargo build` after each step. You have 1200 turns; use them efficiently.

**Facts, so you need not look them up.**
- `select_tools(loaded)` in `schema.rs` keeps every `deferred_group: None` tool plus the loaded deferred ones. `append_dynamic` (`dynamic.rs`) adds the dynamic tools.
- `dispatch_tool_event`'s fallback arm is `_ if name.starts_with("mcp__") => Some(AiEvent::Tool(PendingCall { .. CallKind::Mcp { name, arguments } }))`. Put the result-tool arm next to it.
- The backends return errors from `chat()` as `Err` and never send `AiEvent::Error` themselves. A caller that awaits `chat()` sees the typed error.
- `ai` is layer 1 and `factory` layer 4, so `src/ai` must not name `crate::factory`. The cross-check test lives in `src/factory/roles_tests.rs`.
- The backends' HTTP tests use `test_support::serve_raw` in `src/ai/backends/mod.rs`, a local TCP server that serves one canned response. Some existing test checks that a 429 `insufficient_quota` error's text contains `insufficient_quota` (`grep -rn insufficient_quota src/ai`). Keep it passing.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test modules.
- **The real daemon:** never stop, start or restart the real daemon. Nothing here needs one.

## Spec

1. **Break down** the work: the narrow render, the result-tool arm, the classifier and the typed error, the HTTP site, the stream sites, the tests.
2. **Implement** it. The tests have fixed names:
   - `only_renders_just_the_chosen_tools` (beside the existing render tests). With `only: Some(["read_file", "run_terminal_command"])` and one `always` dynamic tool, each of the three renders names exactly `read_file`, `run_terminal_command` and the dynamic tool, with no `load_tools`. With `only: None`, the render still holds `load_tools` and a core tool outside that list, such as `list_shells`.
   - `a_result_tool_call_reaches_the_caller` (beside the dispatch tests):
     - `submit_review` with arguments gives `AiEvent::Tool` whose kind is `CallKind::Mcp` with that name and those arguments;
     - `submit_phase_doc` does the same;
     - `frobnicate` gives `None`.
   - `result_tool_names_match_the_roles` in `src/factory/roles_tests.rs`: the names of `result_tools(Role::Architect)` and `result_tools(Role::Reviewer)`, as a sorted set, equal `RESULT_TOOL_NAMES` as a sorted set.
   - `provider_failures_are_classified_by_code_and_status` in `retry_class.rs`'s tests. `classify` gives:
     - `Quota` for 429 with `insufficient_quota`, and for no status with `credit_balance_exhausted`;
     - `RateLimited` for `rate_limit_error` and for a bare 429;
     - `Unavailable` for `overloaded_error`, a bare 503 and a bare 529;
     - `Rejected` for a 400 with `invalid_request_error`, a bare 401 and no status with no code.
   - `an_http_failure_carries_its_kind` (beside the existing HTTP error tests). A served 429 whose body is an `insufficient_quota` error gives a `chat()` error where:
     - `provider_failure` returns `Some` with `kind: Quota` and `status: Some(429)`;
     - the error's text still contains `insufficient_quota`.
   - `a_stream_error_frame_carries_its_kind` (beside the Anthropic handler tests). An Anthropic in-stream error frame with `overloaded_error` gives an error where:
     - `provider_failure` returns `Some` with `kind: Unavailable`;
     - `classify_drain_error` still returns `Stall`.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - `classify` checking the 429 status before the quota codes, which fails `provider_failures_are_classified_by_code_and_status`;
   - `TransientProviderError::source` returning `None`, which fails `a_stream_error_frame_carries_its_kind`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `grep -rhoE 'fn (only_renders_just_the_chosen_tools|a_result_tool_call_reaches_the_caller|result_tool_names_match_the_roles|provider_failures_are_classified_by_code_and_status|an_http_failure_carries_its_kind|a_stream_error_frame_carries_its_kind)\b' src | sort -u | wc -l` prints 6.
- [ ] `grep -c 'RESULT_TOOL_NAMES' src/ai/tools/dynamic.rs` prints at least 1.
- [ ] `grep -c 'pub struct ProviderFailure' src/ai/retry_class.rs` prints 1.
- [ ] `grep -rn 'crate::factory' src/ai` prints nothing. This is a preservation criterion.
- [ ] `git diff --stat` shows no change to `tests/layering_allowlist.txt`, and `tests/hygiene_allowlist.txt` changes only by added lines, each with a reason.
- [ ] All four gates pass.

## Out of scope

- The role loop, its tools and command placement (07c, 07d).
- Typing the circuit-open and transport errors.
- Any change to what the chat, `ask` or a ghost renders or retries.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 20:30 (started)

Work begun on 07b's three seams: `ToolSelection.only` + the selection helper,
the `RESULT_TOOL_NAMES` dispatch arm, and the typed `ProviderFailure`
(`FailureKind`/`classify`/`provider_failure`) attached at the HTTP bail and
the five in-stream error-frame sites. Order: render, dispatch arm, classifier,
HTTP site, stream sites; `cargo build` after each.

