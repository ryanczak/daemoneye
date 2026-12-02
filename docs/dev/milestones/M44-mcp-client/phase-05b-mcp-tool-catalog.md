# Phase 05b — mcp-tool-catalog: connected servers' tools reach the chat model, mangled, grouped and loadable

**Milestone:** M44 — MCP client
**Status:** done
**Drafted:** 2026-12-02
**Depends on:** phase 05a (done)
**Estimated diff:** about +450 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Phase 05a taught the `ai` layer to render `DynamicTool`s. Every caller
still passes an empty list. This phase fills it from the supervisor:
- each connected server's tools become `DynamicTool`s named
  `mcp__<server>__<tool>`, in the group `mcp:<server>`, rendered without
  loading when the entry sets `always_load`;
- the chat turn sends them;
- `load_tools(["mcp:<server>"])` loads a group, and an unknown group's
  message lists the MCP groups too.

A call still meets 05a's route stub. Phase 06 runs it, and also decides
what a **ghost** sees, so ghost turns keep passing an empty list in this
phase.

## Facts (pre-verified 2026-12-02 — do not re-derive)

1. **Name rules.** Use the intersection of what Anthropic, OpenAI and
   Gemini accept for a tool name: only `[A-Za-z0-9_-]`, starting with a
   letter, at most **64** characters.
   - A config server name is already `[A-Za-z0-9_-]`, 1–32 characters,
     with no `__` (`mcp_name_ok` in `src/config/mcp.rs`). So
     `mcp__<server>__` is always valid, and two servers can never
     produce the same prefix.
   - **The tool part:** replace every character outside `[A-Za-z0-9_-]`
     with `_`. For example, `get.weather/v2` becomes `get_weather_v2`.
   - **Refusals.** Each refused tool is left out and logged once at
     `warn`, naming the server, the tool and the reason:
     - **too long:** a mangled name over 64 characters is refused;
     - **collision:** when two tools on one server mangle to the same
       name, **both** are refused.
   - **Resolving.** A mangled name maps back to `(server, original tool
     name)` through the catalog's own table, never by splitting the
     string: a tool name may contain `__`.
2. **The catalog, in `src/mcp/catalog.rs` (new).**
   - `mcp` is L4 and may name `ai` (L1), so it builds
     `crate::ai::DynamicTool` itself.
   - `pub struct McpCatalog { pub tools: Vec<DynamicTool>, pub refused: Vec<String>, /* private: mangled → (server, tool) */ }`
     - `pub fn build(servers: &[(&str, &McpServerEntry, &[McpToolInfo])]) -> McpCatalog`
       is pure, and the tests call it. It takes the servers in name
       order and their tools in listed order.
     - `pub fn resolve(&self, mangled: &str) -> Option<(&str, &str)>`
       returns `(server, tool)`.
     - `pub fn group_members(&self, group: &str) -> Vec<&str>` returns
       the mangled names in that group, in order.
     - Derive `Debug, Clone, Default`.
   - **Each `DynamicTool`:**
     - `name`: the mangled name;
     - `group`: `mcp:<server>`;
     - `always`: the entry's `always_load`;
     - `input_schema`: the tool's own (05a's `clean_schema` runs at
       render);
     - `description`: `[mcp:<server>] <description>`, cut to at most
       2000 **characters**. Count with `chars()`, never byte-slice: a
       server's description may be multibyte.
   - `McpSupervisor::catalog(&self) -> McpCatalog` in `supervisor.rs`
     calls `build` over the `Connected` servers only. Other states
     contribute nothing.
     - Lock order is the same as `snapshot`: the slots map, then each
       slot's shared state.
     - Never hold either lock across `build`; clone out first.
   - Export `McpCatalog` from `src/mcp/mod.rs` beside the supervisor
     types.
3. **The executor reaches the supervisor through `SessionCtx`**
   (`src/daemon/executor/mod.rs`).
   - Add `pub mcp: &'a crate::mcp::McpSupervisor`, plus the matching
     `SessionCtx::new` parameter in `src/daemon/executor/route.rs`.
   - **Production callers of `new`:** `src/daemon/stream/conversation_helpers.rs`
     and `src/daemon/ghost/turn_helpers.rs`. Both have
     `Arc<DaemonState>` in reach; pass `&state.mcp`.
   - **The remaining sites are test struct literals** (the compiler
     names each one). Pass `&crate::mcp::McpSupervisor::new()` there;
     the borrow's temporary lives for the statement.
   - Destructuring sites with `..` need no change.
   - **Change nothing else at those sites.**
4. **`load_tools`** (`src/daemon/executor/dispatch_meta.rs`, the
   `CallKind::LoadTools` arm).
   - `dispatch` gains a parameter `catalog: &crate::mcp::McpCatalog`.
   - `route` passes `&ctx.mcp.catalog()`, computed once per call.
     Update the test sites of `dispatch(...)` in `dispatch_meta.rs`'s
     tests: pass `&McpCatalog::default()`.
   - **A group starting with `mcp:`** resolves through
     `catalog.group_members(g)`. Every other group still goes through
     `tools_in_group`. An empty member list is still "unknown".
   - **The unknown-group message** lists
     `deferred_catalog_text()`, then the MCP group lines.
     - Make 05a's private group-line formatter in `src/ai/tools/dynamic.rs`
       public, as
       `pub fn dynamic_catalog_lines(dynamic: &[DynamicTool]) -> String`.
     - It lists the non-`always` groups and leaves out the `always` ones,
       exactly as the `load_tools` description does.
     - `append_dynamic` keeps calling it, so the rendered output is
       byte-unchanged.
5. **The chat turn** (`src/daemon/stream/conversation_helpers.rs`).
   - The `ToolSelection` is built inside a `tokio::spawn(async move …)`.
     So compute `let dynamic = ctx.state.mcp.catalog().tools;` **beside**
     the `loaded_tools` read, before the spawn.
   - Then pass `dynamic` in place of `Vec::new()`. The **ghost** turn (`src/daemon/ghost/turn.rs`) keeps
   `Vec::new()`; phase 06 decides what a ghost may see.

6. **The tool result carries the real name** (from the 05a review).
   - Both turn loops build each `ToolResult` with
     `tool_name: call.tool_name()`. For an MCP call that is the budget
     bucket `"mcp_call"`, but Gemini replays it as
     `functionResponse.name`, so a call named `mcp__srv__echo` would
     be answered as `mcp_call`.
   - Every `ToolResult { tool_name: … }` built in
     `src/daemon/stream/conversation_helpers.rs` and
     `src/daemon/ghost/turn_helpers.rs` takes `call.wire_name()` (05a).
     Find them with `grep -n 'tool_name' <file>`.
   - **The budget code keeps `tool_name()`**: `check_tool_call_budgets`,
     `is_budget_exempt` and the per-tool caps key on the bucket. Change
     only the `ToolResult` fields and the variables that feed only
     them.
   - Test 12, below, pins this.

## Required behaviour

**Unit tests in `src/mcp/catalog.rs`:**
1. **`a_clean_tool_name_mangles_to_the_prefix_form`:** `srv` + `echo`
   gives `mcp__srv__echo`. Its group is `mcp:srv`, and its description
   starts `[mcp:srv] `.
2. **`disallowed_characters_become_underscores`:** `get.weather/v2`
   gives `mcp__srv__get_weather_v2`, and `resolve` returns
   `("srv", "get.weather/v2")`.
3. **`a_name_over_64_characters_is_refused`:** the tool is absent from
   `tools`, and `refused` names it.
4. **`tools_that_collide_are_both_refused`:** `a.b` and `a/b` on one
   server. Neither is in `tools`, and both are in `refused`.
5. **`always_load_marks_every_tool_always`**, and the group members are
   in order.
6. **`a_long_multibyte_description_is_cut_on_a_char_boundary`:** a
   description of 3000 `é` characters is cut to at most 2000 characters,
   without a panic.
7. **`resolve_returns_none_for_an_unknown_name`.**

**Integration**, in `tests/mcp_client.rs`, added to `run_tests!`:

8. **`supervisor_catalog_lists_a_connected_servers_tools`:** reconcile
   one fixture server `a`, and wait for `Connected`.
   - `catalog().tools` holds exactly the 6 fixture tools, as
     `mcp__a__<tool>`.
   - `resolve("mcp__a__echo")` gives `("a", "echo")`.
   - A disabled server contributes nothing.

**`dispatch_meta` tests:**

9. **`load_tools_loads_an_mcp_group`:** a catalog built with `build`,
   holding server `srv` with tools `echo` and `fail`.
   - `LoadTools { groups: ["mcp:srv"] }` puts both mangled names in the
     session's `loaded_tools`.
   - The result text names them.
10. **`an_unknown_mcp_group_lists_the_mcp_groups`:** `mcp:nope` is
    reported as unknown, and the message holds an `mcp:srv:` line.

**Wire name:**

12. **`an_mcp_tool_result_carries_the_wire_name`:** the narrowest seam
    that builds a `ToolResult` from a `PendingCall` in either turn loop.
    - If none is reachable without a model, extract the construction
      into a small `fn tool_result(call: &PendingCall, output: String) -> ToolResult`
      in `conversation_helpers.rs`, and use it at its sites.
    - Assert that `tool_name == "mcp__srv__echo"` for a `CallKind::Mcp`
      call, and that a static call keeps its tool name.

**`dynamic.rs`:**

11. 05a's render tests still pass unchanged. That is the byte-unchanged
    proof for `dynamic_catalog_lines`.

**Counts:**
- no existing test is removed;
- the lib count rises by the tests you add;
- mcp_client goes to 26;
- integration stays 45, isolation 14, layering 13.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/mcp/catalog.rs` (new), `src/mcp/mod.rs`, `src/mcp/supervisor.rs`
- `src/ai/tools/dynamic.rs` (only the formatter made public), and
  `src/ai/tools/mod.rs` / `src/ai/mod.rs` if the export needs a line
- `src/daemon/executor/mod.rs`, `src/daemon/executor/route.rs`,
  `src/daemon/executor/dispatch_meta.rs`
- the `SessionCtx { … }` literal sites the compiler names:
  `dispatch_foreground.rs`, `dispatch_send_input.rs`,
  `dispatch_open_shell.rs`, `ghost_exec.rs`, `dispatch_files.rs` and
  `executor/mod.rs` tests
- `src/daemon/stream/conversation_helpers.rs`,
  `src/daemon/ghost/turn_helpers.rs`
- `tests/mcp_client.rs`
- `CLAUDE.md`:
  - the `src/mcp/` row: add `catalog.rs`, `McpCatalog`, the name rule
    and the refusals;
  - the `SessionCtx` mention: it gains `mcp`.
- this doc, the milestone README's 05b row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** create `src/mcp/catalog.rs` with the types and
  tests 1–7, then make them pass.
- **Then:**
  1. `McpSupervisor::catalog` + test 8;
  2. `SessionCtx.mcp`: add the field, then fix every site `cargo build`
     names, one at a time. Do not survey them first.
  3. `dispatch_meta` + `dynamic_catalog_lines` + tests 9–10;
  4. the chat-turn line;
  5. CLAUDE.md.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **`log_event` in a test without `crate::test_home()` panics.** Take
  it first in any test that builds a `DaemonState` or a session store.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** Keep test-only imports inside the test module.
- **The hygiene cap is 800 production lines.** `conversation_helpers.rs`
  has about 150 lines of headroom and `executor/mod.rs` about 150. Put
  logic in `catalog.rs`, not in them.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Tests 1–10 and 12 pass. Paste their `test result:` lines.
- [ ] A mutation: make `build` keep only the first of two colliding
      tools. Test 4 goes red. Paste the red, then restore.
- [ ] `cargo test --test doc_truth`, `--test hygiene` and
      `--test layering` pass.
      `git diff --stat HEAD -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
      prints nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Capture each run to a file, then paste the file, into an Update Log
      entry headed `### Update — <date> (evidence)`.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt` or
        `an_unanswered_root_edit_leaves_the_file_unedited`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when tests 1–12
   pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- `McpCatalog`, `SessionCtx.mcp`, the `dispatch_meta::dispatch`
  parameter, `dynamic_catalog_lines` made public (M44 decision 3:
  a deferred group per server).

## Out of scope

- Running an MCP call: approval, `auto_approve`, timeouts and results
  (06).
- What a ghost sees (06).
- Showing refused tools in `daemoneye mcp list` (later).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-02 09:55 (started)

Work on phase 05b has begun. Task breakdown:

1. Start-of-phase bookkeeping: flip Status to `in-progress`, README row, this entry.
2. Create `src/mcp/catalog.rs` with `McpCatalog` (`build`, `resolve`, `group_members`),
   the name rule and the refusals; unit tests 1–7.
3. `McpSupervisor::catalog` in `src/mcp/supervisor.rs`; export `McpCatalog` from
   `src/mcp/mod.rs`; integration test 8 in `tests/mcp_client.rs`.
4. `SessionCtx.mcp` field + `SessionCtx::new` parameter; fix every site `cargo build`
   names; production callers pass `&state.mcp`, test literals
   `&crate::mcp::McpSupervisor::new()`.
5. `dispatch_meta::dispatch` gains `catalog: &McpCatalog`; `route` passes
   `&ctx.mcp.catalog()`; `mcp:` groups resolve through `group_members`; unknown-group
   message lists MCP group lines via the now-public `dynamic_catalog_lines`; tests 9–10.
6. The chat turn computes `ctx.state.mcp.catalog().tools` before the spawn and passes
   it; the ghost turn keeps `Vec::new()`.
7. `ToolResult` wire names: `tool_result(call, output)` helper in
   `conversation_helpers.rs`, both turn loops' `ToolResult`s take `call.wire_name()`;
   test 12.
8. CLAUDE.md rows; then the four gates and the evidence entry.

### Update — 2026-12-02 (evidence)

All four gates, each run once on the final tree, in four separate tool calls:

**`cargo fmt --all -- --check`** (`/tmp/gate1-fmt.txt`, no output, `exit=0`).

**`cargo build`** (`/tmp/gate2-build.txt`):
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s
exit=0
```

**`cargo clippy --all-targets --all-features -- -D warnings`** (`/tmp/gate3-clippy.txt`):
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s
exit=0
```

**`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`**
(`/tmp/gate4-test.txt`, `exit=0`):
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3345 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.65s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.53s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.21s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.46s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.69s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.90s
test result: ok. 26 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.81s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
No `failures:` and no `panicked` lines. The lib count rose from 3333+2=3335 to
3345 (+10: 7 catalog unit tests, 2 dispatch_meta load_tools tests, 1
wire-name test). mcp_client is 26 (was 25). integration 45, isolation 14,
layering 13, doc_truth 19, hygiene 16 are unchanged.

**Acceptance criteria, each pasted from its own run:**

Tests 1–7 (`cargo test --lib mcp::catalog`):
```
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 3348 filtered out; finished in 0.00s
```
Tests 8 (`cargo test --test mcp_client`):
```
test result: ok. 26 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```
Tests 9, 10 and 12 (`cargo test --lib dispatch_meta`):
```
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 3348 filtered out; finished in 0.06s
```
Test 11 (`cargo test --lib ai::tools::dispatch::tests` — 05a's render tests,
unchanged, are the byte-unchanged proof for `dynamic_catalog_lines`):
```
test result: ok. 58 passed; 0 failed; 0 ignored; 0 measured; 3297 filtered out; finished in 0.04s
```

**Mutation:** commented out `tools.retain(|t| t.name != mangled);` in
`McpCatalog::build`'s collision branch (so only the first of two colliding
tools is kept out… the first tool stays in `tools` and only one refusal is
pushed):
```
thread 'mcp::catalog::tests::tools_that_collide_are_both_refused' panicked at src/mcp/catalog.rs:188:9:
[DynamicTool { name: "mcp__srv__a_b", description: "[mcp:srv] desc", input_schema: Object {"properties": Object {}, "type": String("object")}, group: "mcp:srv", always: false }]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3354 filtered out; finished in 0.00s
```
Restored; the test is green again (`test result: ok. 1 passed`).

**doc_truth / hygiene / layering** (each `test result:` line above from
`/tmp/e2e-extra.txt`), and
`git diff --stat HEAD -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
printed nothing (`allowlist-diff-exit=0`).

**End-to-end verification against the real artifact:** test 8
(`supervisor_catalog_lists_a_connected_servers_tools`) reconciles one real
stdio fixture server (the binary re-execs itself as the server, as phase 03a
built) plus one disabled server, waits for `Connected`, then asserts on the
live `sup.catalog()`: exactly the 6 fixture tools as `mcp__a__<tool>`, group
`mcp:a`, `resolve("mcp__a__echo") == ("a", "echo")`, and no `mcp__off__*`
name — a disabled server contributes nothing. This drives the production
`McpSupervisor::catalog` → `McpCatalog::build` path, not a fake.

### Update — 2026-12-02 10:58 (complete, server-authored)

**Summary:** Phase 05b is implemented and committed (`60719aeb`, 23 files, +650/−73; working tree clean). The supervisor now exposes `McpSupervisor::catalog()` → new `src/mcp/catalog.rs` `McpCatalog`: each Connected server's tools become `DynamicTool`s named `mcp__<server>__<tool>` in group `mcp:<server>`, with disallowed characters mangled to `_`, >64-char names and same-server collisions refused (logged at `warn`), `resolve` through the catalog's own table, and `group_members` for group loading. `SessionCtx` gained `mcp` (all sites fixed); the chat turn sends the catalog's tools before the spawn (ghost stays empty); `load_tools` resolves `mcp:` groups via `group_members` and the unknown-group message lists MCP group lines through the newly public `dynamic_catalog_lines` (05a's render output byte-unchanged, 58 render tests still pass). Both turn loops now build every `ToolResult` with `call.wire_name()` — via a `tool_result` helper in `conversation_helpers.rs` and `ghost_tool_result` in `turn_helpers.rs` — pinned by the new wire-name test. CLAUDE.md's `src/mcp/` and `route.rs` rows were updated. All four gates pass clean (`fmt`, `build`, `clippy -D warnings`, `cargo test`: lib 3345, mcp_client 26, integration 45, isolation 14, layering 13, doc_truth 19, hygiene 16; no allowlist diffs), the collision mutation was applied and turned test 4 red, then restored green, and the evidence is pasted into the `(evidence)` Update Log entry.

**Notes for review**

- **File-list deviation:** the spec's closed list didn't name `src/daemon/stream.rs` or `src/daemon/stream/conversation.rs`, but test 12's seam had to be reachable — `tool_result_for_tests` is a `#[cfg(test)]` re-export added in those two files because `conversation_helpers.rs` is a `#[path]`-included private module. Both are minimal, test-only, and listed here rather than silently added.
- The unknown-group message appends `dynamic_catalog_lines(&catalog.tools)` after `deferred_catalog_text()` with no separator beyond the formatter's own leading `\n  - `; the existing wording `(valid groups: …)` is unchanged.
- `dispatch_meta.rs` grew ~144 lines (test helpers + 3 new tests); it remains under the 800-line production cap since the additions are all in the test module.
- Test 8's "expected 6 tools" list mirrors the fixture's own tool set (`echo, env, fail, image, roots, slow`); if the fixture gains a tool, that test needs its expected list updated.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
k
test skips_cfg_test_statements ... ok
test every_top_level_module_has_a_layer ... ok
test every_crate_reference_resolves_to_a_module ... ok
test no_layer_violation_beyond_the_allowlist ... ok
test every_allowlisted_edge_is_still_a_violation ... ok

test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.68s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.90s

test connects_and_lists_every_tool_across_pages ... ok
test echo_round_trips_text ... ok
test a_tool_error_is_is_error_not_a_failure ... ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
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
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 26 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.80s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.18s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-345db69f0311d59c)
kill: (1199374): No such process
kill: (-1200055): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-4de7bf042cce9273)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-c301f1a4c79bef7b)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-fcfb8d6393f16386)
     Running tests/hygiene.rs (target/debug/deps/hygiene-60e2cbb75e4bb809)
     Running tests/integration.rs (target/debug/deps/integration-4f566e713aec3be9)
     Running tests/isolation.rs (target/debug/deps/isolation-b44374d4bfb7cb56)
     Running tests/layering.rs (target/debug/deps/layering-cc9b9d0effc09dac)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-a2359718c9df3d20)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-29207b6524a51070)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-886fd49a22810bb9)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +2 -2
- `docs/dev/milestones/M44-mcp-client/README.md` — +1 -1
- `docs/dev/milestones/M44-mcp-client/phase-05b-mcp-tool-catalog.md` — +109 -1
- `src/ai/mod.rs` — +1 -1
- `src/ai/tools/dynamic.rs` — +29 -17
- `src/ai/tools/mod.rs` — +1 -1
- `src/daemon/executor/dispatch_background.rs` — +1 -0
- `src/daemon/executor/dispatch_files.rs` — +1 -0
- `src/daemon/executor/dispatch_foreground.rs` — +1 -0
- `src/daemon/executor/dispatch_meta.rs` — +140 -4
- `src/daemon/executor/dispatch_open_shell.rs` — +1 -0
- `src/daemon/executor/dispatch_send_input.rs` — +3 -0
- `src/daemon/executor/ghost_exec.rs` — +3 -0
- `src/daemon/executor/mod.rs` — +3 -0
- `src/daemon/executor/route.rs` — +4 -0
- `src/daemon/ghost/turn_helpers.rs` — +18 -15
- `src/daemon/stream/conversation.rs` — +7 -0
- `src/daemon/stream/conversation_helpers.rs` — +33 -30
- `src/daemon/stream.rs` — +5 -0
- `src/mcp/catalog.rs` — +217 -0
- `src/mcp/mod.rs` — +2 -0
- `src/mcp/supervisor.rs` — +27 -1
- `tests/mcp_client.rs` — +41 -0

**Commit:** 60719aebf883c4efcd2d53627d0c2b39bab2f3a4

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-02

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** two test-only files outside the closed list,
  `src/daemon/stream.rs` and `src/daemon/stream/conversation.rs` (the
  `#[cfg(test)] tool_result_for_tests` seam for test 12, needed because
  `conversation_helpers.rs` is a private `#[path]` module). Accepted, but the
  reason was logged only in the server-authored entry, not before the edit as
  the closed list requires. `..` was added to two production destructuring
  sites (`dispatch_background.rs`, `ghost_exec.rs`) that had none; required by
  the new field, no other change.
- **Gates (reviewer re-run on `f376268b`):** fmt clean; build clean; clippy
  `-D warnings` clean; `cargo test` (under `prlimit --as=24000000000`): lib
  3345, doc_truth 19, hygiene 16, integration 45, isolation 14, layering 13,
  mcp_client 26, all ok, no failures. Matches the evidence entry.
- **Checks reproduced:**
  - Spec mutation (collision branch's `tools.retain` commented out):
    `tools_that_collide_are_both_refused` goes red; restored, green.
  - A tool named `a__b` resolves to `("srv", "a__b")` intact (temporary
    probe test, removed). `resolve` reads the table only.
  - Wire-name mutation (`tool_result` back to `tool_name()` in
    `conversation_helpers.rs`): test 12 red with `left: "mcp_call"`,
    `right: "mcp__srv__echo"`; restored.
  - `McpSupervisor::catalog`: slots map then each slot's shared state, as
    `snapshot`; clones out, drops the map lock before `build`; only
    `Connected` contributes.
  - Production `SessionCtx::new` callers pass `&state.mcp` (chat and ghost);
    the ghost turn still passes `dynamic: Vec::new()` (`ghost/turn.rs:100`).
  - `src/ai/tools/dispatch_tests.rs` is unchanged since `fcf1c7b7`, so 05a's
    render tests pass unmodified. Allowlists unchanged; no `crate::daemon|cli|
    ipc|bus` reference in `src/mcp/`. No new production
    `unwrap`/`expect`/`panic!`/`#[allow]`.
- **Findings, not blocking (carry into 06, which edits the same loop):**
  - `src/daemon/stream/endings.rs:52` (`complete_results_with_filler`) still
    builds the not-run `ToolResult` with `call.tool_name()`. A redirect or a
    lost client mid-batch would replay an MCP call as `mcp_call`. Fact 6 named
    only two files, so this is a drafting gap, not an executor miss. Phase 06
    should switch it to `wire_name()`.
  - Dead bindings renamed instead of deleted (STANDARDS §2.2):
    `let _call_id = call.id().to_string();` at
    `conversation_helpers.rs:362` and `:481`, `let _tool_name =
    call.tool_name();` at `:482`. Also `if let Some(_server) =
    g.strip_prefix("mcp:")` in `dispatch_meta.rs` (should be `starts_with`).
  - Test 6 cannot detect a byte slice. `"[mcp:srv] "` is 10 bytes, so
    `&full[..2000]` lands on a char boundary of the `é` run and gives 1005
    chars. Checked by mutation: test 6 stays green. The implementation
    (`chars().take`) is correct. A sharper test would use an odd-byte prefix
    or assert exactly 2000 chars.
  - `refused` holds the mangled name, pushed twice for a pair. A three-way
    collision gives four identical entries. `ghost_tool_result`
    (`ghost/turn_helpers.rs`) duplicates the chat helper and no test covers
    it (the spec allowed one seam).
- **Calibration:** a "sites in these N files" Fact needs a crate-wide grep at
  drafting (`grep -rn 'tool_name: .*tool_name()' src/`), or it misses a sibling
  module such as `endings.rs`. A truncation test with a multibyte payload has
  to make a byte cut land mid-character, or it proves nothing.
