# Phase 06a — mcp-call: the daemon runs an MCP tool call, gated and bounded

**Milestone:** M44 — MCP client
**Status:** done (hard_fail on a read-only stall at turn 60, finished by architect takeover, 2026-12-02)
**Drafted:** 2026-12-02
**Depends on:** phase 05b (done)
**Estimated diff:** about +550 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Phase 05a's route stub refuses every `CallKind::Mcp`. This phase runs
the call:
1. resolve the mangled name through the catalog;
2. find the server's live connection;
3. gate it:
   - in chat: an approval prompt, unless the entry's `auto_approve`
     names the tool;
   - in a ghost: the agent's `ToolPolicy` must allow the exact mangled
     name;
4. call it, with the entry's timeout and the turn's keepalive;
5. turn the result into text, masked and capped;
6. log one `mcp_call` event.

A ghost also starts seeing the MCP tools it is allowed.

The chat **client's** rendering of the new prompt is phase 06b. Until
then, a chat prompt goes unanswered and times out as a denial. That is
the fail-closed direction. Every test here drives the daemon side
through an in-memory client.

## Facts (pre-verified 2026-12-02 — do not re-derive)

1. **IPC** (`src/ipc.rs`). Adding variants does not bump
   `PROTOCOL_VERSION`.
   - Add `Response::McpCallPrompt { id: String, server: String, tool: String, arguments: String, read_only_hint: Option<bool>, destructive_hint: Option<bool> }`.
     - `arguments` is the call's arguments as pretty JSON, **masked**
       with `crate::ai::mask_sensitive`, then cut with
       `crate::util::truncate_chars(.., 8192)`.
     - The hints are the server's own, display-only, and never trusted.
   - Add `Request::McpCallResponse { id: String, approved: bool, #[serde(default)] user_message: Option<String> }`.
   - Add the response's name arm in `Response::kind()`
     (`src/ipc_types.rs`), and the prompt's arms in
     `src/cli/program_status_emit.rs` `frame_state` / `frame_kind`
     (the compiler names them), with the same values as `GhostSpawnPrompt`.
   - **Client rendering is out of scope (06b).** `stream_ask.rs`'s
     `_ => Ok(false)` already ignores the frame, so the daemon times out
     and denies.
2. **The arm, in `src/daemon/executor/dispatch_mcp.rs` (new).**
   - Declare it beside the other `dispatch_*` modules in
     `src/daemon/executor/mod.rs`.
   - `route.rs` replaces the 05a stub arm with a call to it. Delete
     `mcp_not_enabled` and its test, then write down the removal in the
     Update Log. Its replacement is test 1 below.
   - **The steps**, each failure being a plain `ToolCallOutcome::Result`
     text:
     1. `ctx.mcp.catalog().resolve(name)` gives `(server, tool)`. On
        `None`: `unknown MCP tool <name>: load its group with load_tools, or check daemoneye mcp list`.
     2. `arguments` must be a JSON object, else
        `MCP tool <name> takes a JSON object of arguments`. `Null`
        counts as `{}`.
     3. The entry is `crate::config::current().mcp.servers.get(server)`.
        `ctx.mcp.connection(server)` gives the connection. On `None`:
        `MCP server <server> is not connected — see daemoneye mcp list`.
     4. **The gate.**
        - **Ghost** (`snap.ghost_policy.is_some()`): never prompt.
          - It runs only when `snap.tool_policy` is `Some` and
            `explicitly_allows(name)`, where `name` is the mangled name.
          - Otherwise it gets the refusal:
            `a Ghost Shell may call MCP tool <name> only when its agent's tool policy allows it by name`.
        - **Chat:** when the entry's `auto_approve` holds `tool` (the
          server's own tool name) or `"*"`, run it without a prompt.
          Otherwise, prompt:
          - send `McpCallPrompt`;
          - wait with `tokio::time::timeout(USER_PROMPT_TIMEOUT, client.read_reply(..))`,
            the same shape as `ask_chat_approval` in `dispatch_meta.rs`;
          - parse an `McpCallResponse` with the matching `id`;
          - `approved` runs it;
          - `user_message: Some(t)` returns
            `ToolCallOutcome::UserMessage(t)`;
          - a denial, a timeout, EOF or a reply with a different id
            returns `the user declined MCP tool <name>`.
     5. **The call** is `conn.call(tool, map, Duration::from_secs(entry.timeout_secs.max(1)), std::future::pending())`.
        - Run it under the client keepalive, like `watch_shell`. See
          `with_keepalive_client` in `src/daemon/executor/client.rs`,
          and its use in `dispatch_shells.rs`.
        - Cancellation is out of scope; the cancel future is
          `pending()` until phase 06c plumbs the turn's
          `RunCancelSignal`.
     6. **The text**, from `McpCallOutcome`:
        - **`Done(r)`:** each `McpBlock::Text(t)` is `t`, and each
          `Other { kind, note }` is `[<kind>: <note>]`. Join them with
          `\n`.
          - If no block is `Text` and `r.structured` is `Some`, append
            the structured JSON.
          - If `r.is_error`, prefix
            `MCP tool <name> reported an error:\n`.
        - **`TimedOut`:** `MCP tool <name> timed out after <n>s`.
        - **`Cancelled`:** `MCP tool <name> was cancelled`.
        - **`Failed(e)`:** `MCP tool <name> failed: <e>`.
        - Then apply `mask_sensitive`, then cut to 256 KiB with
          `truncate_chars`. History applies its own
          `limits.tool_result_chars` cap later.
     7. **The event:**
        `crate::daemon::utils::log_event("mcp_call", json!({"session", "server", "tool", "outcome", "elapsed_ms"}))`.
        - `outcome` is one of `ok`, `tool_error`, `timeout`,
          `cancelled`, `failed`, `declined`, `refused`, `unknown` or
          `not_connected`.
        - **Never log the arguments or the result**: they may hold
          secrets.
   - **No `ToolResult` frame from this arm.** `Mcp` is on the feedback
     list, so `ToolStarted` / `ToolFinished` carry it. A test enforces
     that rule for feedback tools; follow it.
3. **The policy and display use the real name** (`src/daemon/executor/mod.rs`,
   `execute_tool_call`).
   - The `ToolPolicy` refusal check `policy.permits(call.tool_name())`
     takes `call.wire_name()`. A deny-list naming `mcp__srv__x` then
     refuses that tool, and an allow-list without it refuses it too.
   - `ToolStarted { tool: … }` takes `call.wire_name()`.
   - The budget code keeps `tool_name()` (bucket `mcp_call`).
   - MCP calls are **not** in `APPROVAL_GATED_TOOLS`. They stay
     budget-capped, including the auto-approved ones.
3b. **Leftovers from the 05b review.**
   - `src/daemon/stream/endings.rs` `complete_results_with_filler`
     builds a `ToolResult` with `tool_name: call.tool_name()`. It takes
     `call.wire_name()`, as every other `ToolResult` site does since 05b.
   - In `src/daemon/stream/conversation_helpers.rs`, **delete** the dead
     bindings `let _call_id = call.id().to_string();` (two sites) and
     `let _tool_name = call.tool_name();`. Delete them; do not rename
     them (STANDARDS §2.2).
   - In `src/daemon/executor/dispatch_meta.rs`,
     `if let Some(_server) = g.strip_prefix("mcp:")` becomes
     `if g.starts_with("mcp:")`.
4. **A ghost sees its allowed MCP tools.** `src/daemon/ghost/turn.rs`
   passes `dynamic:` the catalog's tools filtered to those whose mangled
   name the ghost's `ToolPolicy` `explicitly_allows`. With no policy, it
   passes none.
   - Read the policy the way `route.rs`'s `load_snapshot` does, from the
     ghost's session entry.
   - Compute it before the spawn, as 05b's chat line does.
5. **Masking: credentials in a URL's userinfo** (`src/ai/filter.rs`).
   - `builtin_defs()` is a list of `(regex, replacement)` pairs. Each
     match is replaced whole by the token, and `counter_for(token)`
     counts it. An unknown token falls to `REDACT_GENERIC`, reported as
     "Secret".
   - The DB-URL entry covers database schemes only.
   - Add one entry after it:
     `(r"(?i)https?://[^\s/@:]+:[^\s/@]+@", "<URL_CREDENTIALS>")`.
     - It counts as "Secret" through the `_` arm, so add **no** counter
       and leave `get_redaction_counts` unchanged.
     - `https://bob:hunter2@example.com/x` becomes
       `<URL_CREDENTIALS>example.com/x`.
   - **It must not match:**
     - `https://example.com/a@b`: no userinfo;
     - `https://host:8443/a@b`: a port, then a path `@`;
     - `mailto:a@b.c`;
     - `user@host`.

## Required behaviour

Tests in `src/daemon/executor/dispatch_mcp.rs`'s own test module. They
drive `dispatch` with an in-memory `StreamClient` over
`tokio::io::duplex`, the way `dispatch_meta.rs`'s `run_spawn` test does.
Each test takes `crate::test_home()` first.

**The real server for these tests:** `tests/mcp_client.rs`'s fixture
cannot be reached from a lib test. So these tests cover the steps that
need no live server (1–4, and the text building as a pure `fn`). The
live call is covered by the integration tests 9–10 in
`tests/mcp_client.rs`. Put the conversion in a pure
`pub(crate) fn outcome_text(name: &str, outcome: &McpCallOutcome, timeout_secs: u64) -> String`.

1. **`an_unknown_mcp_tool_is_named`:** an empty supervisor gives the
   unknown-tool text, and no prompt is sent.
2. **`non_object_arguments_are_refused`:** use a supervisor whose
   catalog resolves the name. If that cannot be built without a live
   server, test the argument check as a pure `fn`.
3. **`a_ghost_without_an_allowing_policy_is_refused`** and
   **`a_ghost_policy_must_name_the_tool_exactly`.** An allow-list of
   `["mcp_call"]` or `["mcp__srv__other"]` does not allow
   `mcp__srv__echo`.
4. **`a_declined_prompt_and_a_typed_message`:** a pure test of the
   reply parsing.
   - `approved: false` declines.
   - `user_message: Some` gives `UserMessage`.
   - A wrong `id` declines.
5. **`outcome_text_*`:**
   - `Done` with text and `Other` blocks;
   - `is_error` adds the prefix;
   - structured-only content gives the JSON;
   - `TimedOut`, `Failed`.
   - A `token=abc123SECRETxyz` in a text block comes out masked.
6. **`tool_policy_refusal_uses_the_wire_name`** (beside the existing
   `execute_tool_call` policy tests in `src/daemon/executor/mod.rs`):
   a deny-list `["mcp__srv__echo"]` refuses an `Mcp` call by that name.
7. **`the_userinfo_of_a_url_is_masked`** (`src/ai/filter.rs` tests,
   the same helper and lock the `db_url_*` tests use):
   - `https://bob:hunter2@example.com/x` loses `hunter2`;
   - each must-not-match example in Fact 5 comes back unchanged.
8. **`ipc_mcp_call_prompt_round_trips`** (in `src/ipc_tests.rs`): both
   variants round-trip. An `McpCallResponse` JSON without
   `user_message` parses.

**Integration**, in `tests/mcp_client.rs` (`run_tests!`). These need
a public entry that `tests/` can reach. If `dispatch_mcp` cannot be
driven from an integration test, cover 9–10 at the `McpConnection` +
`outcome_text` level instead, and say so in the Update Log.

9. **`an_auto_approved_call_runs_without_a_prompt`.**
10. **`a_call_past_its_timeout_reports_timed_out`:** the fixture's
    `slow` tool with `timeout_secs = 1`.

**Counts:**
- no existing test is removed, except `mcp_not_enabled`'s test,
  replaced by test 1;
- integration stays 45, isolation 14 and layering 13.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/ipc.rs`, `src/ipc_types.rs`, `src/ipc_tests.rs`,
  `src/cli/program_status_emit.rs` (the two match arms only)
- `src/daemon/executor/dispatch_mcp.rs` (new),
  `src/daemon/executor/mod.rs`, `src/daemon/executor/route.rs`
- `src/daemon/stream/endings.rs`, `src/daemon/stream/conversation_helpers.rs`,
  `src/daemon/executor/dispatch_meta.rs` (Fact 3b only)
- `src/daemon/ghost/turn.rs` (and `ghost/turn_helpers.rs` only if the
  policy read lives there)
- `src/ai/filter.rs`
- `tests/mcp_client.rs`
- `CLAUDE.md`:
  - a Key files row for `dispatch_mcp.rs`;
  - the `src/ipc.rs` row;
  - `filter.rs`'s userinfo pattern.
- `README.md`: one line on MCP approval (`auto_approve`, and a ghost's
  allow-list by name)
- this doc, the milestone README's 06a row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** create `dispatch_mcp.rs` with
  `outcome_text` and test 5, then make it pass.
- **Then, in this order:**
  1. IPC + test 8;
  2. the arm steps 1–4 + tests 1–4;
  3. `route.rs` wiring (remove the stub);
  4. `mod.rs` wire-name changes + test 6;
  5. the ghost filter;
  6. `filter.rs` + test 7;
  7. integration tests 9–10;
  8. docs.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **`McpSupervisor::reconcile` calls `tokio::spawn`.** Any test that
  reconciles needs a runtime.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** Keep test-only imports inside the test module.
- **The hygiene cap is 800 production lines.** `executor/mod.rs` has
  about 150 lines of headroom, so put the logic in `dispatch_mcp.rs`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [x] Tests 1–10 pass. Paste their `test result:` lines.
- [x] A mutation: make the ghost gate use `permits` instead of
      `explicitly_allows`. Test 3 goes red. Paste the red, then restore.
- [x] A mutation: drop `mask_sensitive` in `outcome_text`. Test 5 goes
      red. Paste the red, then restore.
- [x] `grep -n 'arguments' src/daemon/executor/dispatch_mcp.rs | grep log_event`
      prints nothing.
- [x] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Capture each run to a file, then paste the file, into an Update Log
      entry headed `### Update — <date> (evidence)`. The known flakes,
      re-run by exact name, are
      `a_root_edit_on_a_host_answers_the_password_prompt` and
      `an_unanswered_root_edit_leaves_the_file_unedited`.
- [x] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when tests 1–10
   pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The two IPC variants (no protocol bump), `dispatch_mcp.rs`, the
  wire-name policy check, the ghost MCP filter, and the userinfo mask
  pattern.
- These follow M44 decision 4 (an MCP call is gated: an approval
  prompt, a per-server `auto_approve`, and a ghost allow-list by name).

## Out of scope

- The chat client's prompt and session-approve (06b).
- Cancelling a running MCP call on a turn cancel (06c: the exit criterion "a turn cancel cancels an in-flight MCP call").
- Resources, prompts and sampling: tools only.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-02 (evidence, architect takeover)

The executor hard-failed at turn 60 on read paralysis: 60 read-only turns and no edit. The architect took the phase over.

**Deviations from the Facts, each deliberate:**
- **Outcome text.** It lives on the outcome type as `McpCallOutcome::to_text(name, timeout_secs)` in `src/mcp/mod.rs`, with `event_outcome()` and `MAX_RESULT_BYTES`, rather than as `outcome_text` in `dispatch_mcp.rs`. That way `tests/mcp_client.rs` can reach it.
- **EOF on the prompt read ends the turn (`Err("EOF")`).** Fact 2 said it declines. The codebase's convention is the other way: `ask_chat_approval` and `approval_reply` both treat a vanished client as the end of the turn.
- **Tests 2 and 4 are pure functions:** `call_arguments` and `parse_mcp_reply`.
- **The ghost filter** is `McpCatalog::allowed_for_ghost(policy)`, pure and with its own test. The agent-policy check moved into `tool_policy_refusal` in `executor/mod.rs`, so test 6 can test it.
- **Tests 9–10 run at the supervisor level:** catalog resolve, then `connection`, then `call`, then `to_text`. The `dispatch_mcp` gate is private to the lib and is unit-tested there.
- **Removed:** `route::mcp_not_enabled` and its test (`mcp_stub_tests`). Test 1 replaces it.

**Tests added:**
- `mcp::tests::outcome_text_*` (×6) and `event_outcome_names_each_outcome`
- `dispatch_mcp::tests::{an_unknown_mcp_tool_is_named, non_object_arguments_are_refused, a_ghost_without_an_allowing_policy_is_refused, a_ghost_policy_must_name_the_tool_exactly, a_declined_prompt_and_a_typed_message, auto_approve_names_the_servers_own_tool_or_star}`
- `tool_policy_wire_name_tests::tool_policy_refusal_uses_the_wire_name`
- `catalog::tests::a_ghost_sees_only_the_tools_its_policy_allows_by_name`
- `ipc_mcp_call_prompt_round_trips`
- `filter::tests::the_userinfo_of_a_url_is_masked`
- In `mcp_client`: `an_mcp_call_through_the_catalog_gives_the_model_text` and `an_mcp_call_past_its_timeout_reports_timed_out`

Every run below is on the final (formatted) tree, its output redirected to a file and pasted from that file. Each mutation was restored afterwards; `cmp` matched.

**Red: the ghost gate uses `permits`** instead of `explicitly_allows`, then `cargo test --lib dispatch_mcp`:
```
thread 'daemon::executor::dispatch_mcp::tests::a_ghost_without_an_allowing_policy_is_refused' (1224184) panicked at src/daemon/executor/dispatch_mcp.rs:299:66:
not allowed by name: ()
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 3365 filtered out; finished in 0.04s
```
**Red: `mask_sensitive` dropped** from `to_text`, then `cargo test --lib outcome_text_masks_secrets`:
```
thread 'mcp::tests::outcome_text_masks_secrets' (1224509) panicked at src/mcp/mod.rs:332:9:
connect failed: token=abc123SECRETxyz
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3370 filtered out; finished in 0.00s
```
**`grep -n arguments src/daemon/executor/dispatch_mcp.rs | grep log_event`** prints nothing (exit 1).

**Gate 1** `cargo fmt --all -- --check`: exit 0, no output.

**Gate 2** `cargo build`: exit 0
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 11.11s
```
**Gate 3** `cargo clippy --all-targets --all-features -- -D warnings`: exit 0
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 25.79s
```
**Gate 4** `cargo test 2>&1 | grep -E …` (under `prlimit --as=24000000000`), exit 0:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3361 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.68s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.56s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.47s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.92s
test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.81s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
The lib count is 3361: 3345, plus 17 new, minus the 1 stub test removed. `mcp_client` is 28 (26 + 2). Integration 45, isolation 14 and layering 13 are unchanged.
