# Phase 07b: provider seams for the role loop

**Milestone:** M54 — Factory foundations
**Status:** done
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

### Update — 2026-12-27 21:45 (complete, server-authored)

**Summary:** All three 07b seams are implemented and committed (`f6f0a3de`-range commit on top of `984ecc5d`), status left at `in-progress` with only the started Update Log entry written.

- **Narrow render:** `ToolSelection` gained `only: Option<Vec<String>>`; a single `selected_static` helper in `schema.rs` drives all three renders (`get_tool_definition`, `get_openai_tool_definition`, `get_gemini_tool_definition`), so the OpenAI Responses path (which reuses the chat render) follows too. `Some(names)` renders exactly those `TOOLS` entries in `TOOLS` order with no `load_tools`; `None` renders byte-identically to before (existing callers all pass `only: None`).
- **Result tools:** `RESULT_TOOL_NAMES` lives in `dynamic.rs`, re-exported through `tools::mod` and `crate::ai`; `dispatch_tool_event` maps both names to a `CallKind::Mcp` pending call next to the `mcp__` fallback arm; `frobnicate` still gives `None`.
- **Typed failure:** `FailureKind`, `classify` (rule order: permanent codes → rate-limit codes/429 → other transient codes/408/529/5xx → `Rejected`, with `RESOURCE_EXHAUSTED` in its own `RATE_LIMIT_CODES` list and `is_transient` untouched), `ProviderFailure` (its `Display` is the exact old text), and `provider_failure` attached at the HTTP bail in `send_with_retry_inner` and at all five in-stream error-frame sites (Anthropic, OpenAI chat, OpenAI Responses both frame kinds, Gemini). `TransientProviderError::source()` now returns `Some(self.0.as_ref())`, so `provider_failure` reaches through it while `classify_drain_error` still classes it `Stall`.

All six fixed-name tests exist (grep count = 6); all four gates pass clean (`fmt`, `build` zero warnings, `clippy -D warnings`, `test`: 5261 lib + all integration suites green). Acceptance greps: no `crate::factory` in `src/ai`; `layering_allowlist.txt` untouched; `hygiene_allowlist.txt` changed only by added lines with a reason (dispatch_tests.rs went 2152 → 2229 test lines; a *superseding duplicate line* rather than editing the old count in place, so the diff is additive only — noted for review in case the gate convention prefers the count edited in place, in which case it's a one-line change). Mutations were run and restored: checking 429 before the quota codes failed `provider_failures_are_classified_by_code_and_status` (`left: RateLimited, right: Quota`); `TransientProviderError::source` returning `None` failed `a_stream_error_frame_carries_its_kind` ("the frame's error carries a ProviderFailure"). Both were restored and pass.

**Notes for review**

- `tests/prompt_eval.rs` needed `only: None` on its one `ToolSelection` literal — outside the spec's closed file list but forced by the compiler; one field, no behaviour change.
- `classify`'s rule-2 check for a rate-limit code runs even when a transient code is present, matching the spec's "first matching rule wins" ordering; rule 3's status check is unchanged from `is_transient`'s list.
- One adaptation: the `insufficient_quota` body in the existing `a_quota_429_is_not_retried` test now surfaces as a `ProviderFailure` whose `Display` is the identical string, so that test needed no change — the typed error is text-compatible everywhere the old bail was.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
est http_sends_the_bearer_token_from_the_environment ... ok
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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.91s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (2232578): No such process
kill: (-2233409): No such process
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

- `docs/dev/milestones/M54-factory/phase-07b-provider-seams.md` — +9 -0
- `src/ai/backends/anthropic.rs` — +42 -1
- `src/ai/backends/gemini.rs` — +5 -1
- `src/ai/backends/mod.rs` — +5 -1
- `src/ai/backends/openai.rs` — +5 -1
- `src/ai/backends/openai_responses.rs` — +10 -2
- `src/ai/mod.rs` — +34 -2
- `src/ai/retry_class.rs` — +163 -0
- `src/ai/tools/dispatch.rs` — +9 -0
- `src/ai/tools/dispatch_tests.rs` — +91 -0
- `src/ai/tools/dynamic.rs` — +9 -0
- `src/ai/tools/mod.rs` — +3 -1
- `src/ai/tools/schema.rs` — +17 -3
- `src/daemon/ghost/turn.rs` — +1 -0
- `src/daemon/stream/conversation_helpers.rs` — +1 -0
- `src/factory/roles_tests.rs` — +19 -0
- `tests/hygiene_allowlist.txt` — +4 -0
- `tests/prompt_eval.rs` — +1 -0

**Commit:** 4cb9617ef8f183e1f377caa3dd053df8d9c93ea3

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-27

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (rexyMCP run 225dc4d9, 168 turns)
- **Scope deviations:** `tests/prompt_eval.rs` got one `only: None,` line outside the closed file list (compiler-forced; accepted).
- **Review (Opus subagent):** gates green (lib 5261 passed); no real-HOME leak; daemon, chat and top untouched. The Update Log carried mutation prose without pasted output, so the reviewer reproduced both: 429 before quota codes gives `test result: FAILED. 0 passed; 1 failed` (RateLimited vs Quota); `source` returning `None` gives `test result: FAILED. 0 passed; 1 failed`; both restored to `ok. 1 passed`. `only: None` renders byte-identically by construction.
- **Calibration:** the spec's "allowlist changes only by added lines" criterion forced a shadowed duplicate (`tests/hygiene.rs` reads the allowlist into a map, so the later line silently wins); the architect folded it into one in-place `2229` line at approval (spec_bug, mine). Carried to 07c: `classify` ignores a numeric `error.code` (a Gemini frame `{"code": 503}` with no status string reads `Rejected` while `is_transient` calls it transient) — 07c must handle that before parking runs by kind.
