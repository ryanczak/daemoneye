# Phase 05b — mcp-tool-catalog: connected servers' tools reach the chat model, mangled, grouped and loadable

**Milestone:** M44 — MCP client
**Status:** todo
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
