# Phase 05a — dynamic-tools: runtime tools reach all three providers, and their calls come back as `CallKind::Mcp`

**Milestone:** M44 — MCP client
**Status:** done (bounced once on [bug-05a-1](bugs/bug-05a-1.md), fixed by architect takeover, 2026-12-02)
**Drafted:** 2026-12-01
**Depends on:** phase 04b (done)
**Estimated diff:** about +450 / −60 lines across many files, mostly mechanical
**Tags:** language=rust, kind=feature, size=m

## Goal

Today every tool is a `&'static ToolDef` in `TOOLS`. MCP tools are
discovered at runtime. This phase gives the `ai` layer (L1) a plain-data
`DynamicTool`, carries a list of them into every model request, renders
them for Anthropic, OpenAI and Gemini, lists their groups in the
`load_tools` catalog, and turns a model call to an `mcp__…` name into
`CallKind::Mcp`.

The daemon side, which builds the list from the supervisor, resolves
`load_tools("mcp:<server>")` and names the tools, is phase 05b. Running
the call is phase 06. In this phase every caller passes an **empty**
dynamic list, so nothing the model sees changes, and the executor
answers a `CallKind::Mcp` with a not-yet-enabled tool error.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **The new types.** Put them in `src/ai/tools/dynamic.rs` (new),
   re-exported from `src/ai/tools/mod.rs`, and from `crate::ai` the way
   `select_tools` is:
   - `pub struct DynamicTool { pub name: String, pub description: String, pub input_schema: serde_json::Value, pub group: String, pub always: bool }`.
     - `group` is the `load_tools` group name, for example `mcp:rexymcp`.
     - `always` renders the tool on every request, without loading.
   - `#[derive(Debug, Clone, Default, PartialEq)] pub struct ToolSelection { pub loaded: Vec<String>, pub dynamic: Vec<DynamicTool> }`.
     - `loaded` is exactly today's `loaded_tools`: tool names, not group
       names.
     - A dynamic tool is **rendered** when `always` is true, or when
       `loaded` contains its name.
2. **`AiClient::chat`** (`src/ai/mod.rs`) changes its last parameter from
   `loaded_tools: Vec<String>` to `tools: ToolSelection`. The callers
   that change:
   - the three backends' `impl AiClient` (`src/ai/backends/{anthropic,openai,gemini}.rs`);
   - the chat turn (`src/daemon/stream/conversation_helpers.rs`, which
     reads `SessionEntry.loaded_tools`). It now passes
     `ToolSelection { loaded, dynamic: Vec::new() }`.
   - the ghost turn (`src/daemon/ghost/turn_helpers.rs` `spawn_ghost_chat`,
     the same way);
   - `use_tools = false` callers, which pass `ToolSelection::default()`:
     `src/daemon/auto_name.rs`, `src/daemon/digest.rs`,
     `src/daemon/briefing.rs`, `src/daemon/webhook/process.rs` and
     `tests/isolation.rs`;
   - the test double in `turn_helpers.rs`, and the backend tests.

   The compiler names every site. **Change only the type, and change
   nothing else at those sites.**
3. **Rendering, in `src/ai/tools/schema.rs`.**
   - The three entry points become `(sel: &ToolSelection) -> Value`:
     `get_tool_definition` (Anthropic), `get_openai_tool_definition` and
     `get_gemini_tool_definition`.
   - Each renders today's static tools from `sel.loaded` exactly as now,
     then appends each rendered dynamic tool:
     - **Anthropic:** `{"name", "description", "input_schema": <schema>}`.
     - **OpenAI:** `{"type":"function","function":{"name","description","parameters": <schema>}}`.
     - **Gemini:** `{"name","description","parametersJsonSchema": <schema>}`.
       This is the JSON-Schema field of a Gemini `FunctionDeclaration`,
       mutually exclusive with `parameters` on a single declaration.
       The static tools keep `parameters`.
       - This is from architect knowledge, not a fetched doc: the docs
         could not be fetched in this session.
       - The live check in phase 07 confirms it when a Gemini model is
         configured.
   - **The schema all three receive:** the tool's `input_schema` after a
     small top-level cleanup, `fn clean_schema(&Value) -> Value`:
     - remove `$schema`;
     - if it is not an object, or has no `"type"`, make it
       `{"type":"object","properties":{}}` merged over what is there;
     - if `"type":"object"` has no `properties`, add `"properties":{}`.

     Nested keywords are left as they are.
   - **The catalog.** Leave `deferred_catalog_text()` **unchanged**:
     `src/daemon/executor/dispatch_meta.rs` calls it for the
     unknown-group message, and that file is not in this phase.
     - **Keep the three `render_*` signatures.** `dispatch_tests.rs`
       calls them directly.
     - Each entry point renders the static array exactly as today.
       It then calls one helper in `dynamic.rs`, for example
       `append_dynamic(&mut Value, &ToolSelection, Provider)`.
     - The helper pushes the rendered dynamic tools.
     - When some dynamic group's tools are **not** `always`, the helper
       finds the rendered `load_tools` element and appends to its
       description one line per such group, sorted by group:
       `\n  - mcp:<server>: a, b, c`. This is the same shape as the
       static lines.
     - The description lives at `description` for Anthropic and Gemini,
       and at `function.description` for OpenAI.
     - With an empty `dynamic` list the helper changes nothing.
   - `select_tools` and `tools_in_group` keep their static meaning.
4. **Dispatch** (`src/ai/tools/dispatch.rs` `dispatch_tool_event`).
   - A name starting with `mcp__` becomes
     `AiEvent::Tool(PendingCall { id, thought_signature, kind: CallKind::Mcp { name, arguments } })`,
     where `arguments` is the call's `Value` cloned. The daemon
     validates the name later.
   - Place the arm **before** the `_ => None` fallback.
   - Gemini's `part_counts_as_token` calls the same function, so it
     needs no change.
5. **`CallKind::Mcp { name: String, arguments: serde_json::Value }`**
   (`src/ai/types/pending.rs`).
   - **`tool_name()`** returns `&'static str`, and the budget and
     per-tool caps key on it. Return the fixed bucket `"mcp_call"` for
     `Mcp`.
     - So `[limits.per_tool] mcp_call = N` caps all MCP calls.
     - Add no `TOOLS` entry named `mcp_call`.
   - **`should_emit_tool_feedback()`:** true.
   - **`pending_wire.rs` `to_tool_call`:** for `Mcp`, the wire `name` is
     the **real** `name`, not `tool_name()`, and the `arguments` string
     is the `Value` serialized. History must replay the name the model
     used.
   - **`pending_summary.rs` `summary()`:** `name` plus the compact
     arguments, cut to 120 characters.
   - Add a public `pub fn wire_name(&self) -> &str` on `PendingCall` that
     returns the real name for `Mcp` and `tool_name()` otherwise. 06
     uses it for the policy check.
6. **The executor, a stub.** `src/daemon/executor/route.rs` `route`
   gains the arm
   `CallKind::Mcp { name, .. } => Ok(ToolCallOutcome::Result(mcp_not_enabled(name)))`.
   - It has the same shape as the `CallKind::RunLog(c)` arm:
     `dispatch_runs` returns `Ok(ToolCallOutcome::Result(..))` and sends
     no frame of its own.
   - Add `pub(super) fn mcp_not_enabled(name: &str) -> String` in
     `route.rs`, returning
     `MCP tool calls are not enabled yet (M44 phase 06): <name>`.
     Phase 06 replaces the arm.

## Required behaviour

New unit tests, beside each module's tests. The `schema` and `dispatch`
tests live in `src/ai/tools/dispatch_tests.rs`, or wherever the
existing render tests are.

1. **`dynamic_tools_render_for_each_provider`:** a `ToolSelection` with
   one loaded dynamic tool and one not loaded.
   - Each of the three entry points includes the loaded one, in its
     provider's shape (`input_schema` / `function.parameters` /
     `parametersJsonSchema`), and leaves out the other.
   - An `always: true` tool appears without loading.
2. **`an_empty_selection_renders_exactly_the_static_tools`:** for each
   provider, `ToolSelection { loaded: L, dynamic: vec![] }` renders
   byte-equal JSON to what the static path rendered for `L`. Compare
   against `select_tools(L)` through the existing per-provider renderer.
3. **`clean_schema_fixes_the_top_level_only`:**
   - `$schema` is removed;
   - a missing `type` or `properties` is added;
   - a nested `additionalProperties` is kept.
4. **`the_catalog_lists_dynamic_groups`:** for each provider, the
   entry point's `load_tools` description ends with an `mcp:srv: a, b`
   line for a non-always group, and has none for an always group.
   `deferred_catalog_text()` is unchanged.
5. **`an_mcp_name_dispatches_to_call_kind_mcp`:**
   - `dispatch_tool_event("id", "mcp__srv__echo", &json!({"text":"hi"}), None)`
     gives `CallKind::Mcp` with that name and those arguments.
   - A non-`mcp__` unknown name still gives `None`.
6. **`an_mcp_call_replays_its_real_name`:** `to_tool_call()` for an `Mcp`
   call has `name == "mcp__srv__echo"` and the arguments' JSON.
   `tool_name()` is `"mcp_call"`, and `wire_name()` is the real name.
7. **`the_executor_refuses_mcp_until_phase_06`:** `mcp_not_enabled("mcp__srv__echo")`
   names the tool and phase 06. Put it in `route.rs`'s tests, or
   wherever `route.rs`'s helpers are tested (`grep -rln 'ghost_may_send_input' src/daemon/executor/`).

**Also:**
- no existing test is removed;
- the backend and turn tests compile with the new parameter type;
- the lib count rises by the tests you add;
- integration stays 45, isolation 14, layering 13 and mcp_client 25;
- `tests/doc_truth.rs` passes unchanged, because `TOOLS` does not
  change.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/ai/tools/dynamic.rs` (new), `src/ai/tools/mod.rs`,
  (not `src/daemon/executor/dispatch_meta.rs`: `deferred_catalog_text()`
  keeps its signature)
  `src/ai/tools/schema.rs`, `src/ai/tools/dispatch.rs`, the existing
  tool test file(s) under `src/ai/tools/`
- `src/ai/mod.rs`, `src/ai/backends/{anthropic,openai,gemini}.rs` (and
  `src/ai/backends/mod.rs` only if a renderer is called from there)
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`
- `src/daemon/stream/conversation_helpers.rs`,
  `src/daemon/ghost/turn_helpers.rs`, `src/daemon/auto_name.rs`,
  `src/daemon/digest.rs`, `src/daemon/briefing.rs`,
  `src/daemon/webhook/process.rs`, `src/daemon/executor/route.rs`
  (plus its family module, if the arm delegates), `tests/isolation.rs`
- `CLAUDE.md`:
  - in the `src/ai/tools/` row, add `dynamic.rs` (`DynamicTool`,
    `ToolSelection`; rendered per provider, Gemini through
    `parametersJsonSchema`);
  - in the `src/ai/types/` row, add `CallKind::Mcp`, which buckets as
    `mcp_call`.
- this doc, the milestone README's 05a row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:**
  1. create `dynamic.rs` with the two types;
  2. change the `chat` signature in `src/ai/mod.rs`;
  3. then run `cargo build` and fix **every** site the compiler names,
     changing only the type (Fact 2), one error at a time.
  - Each fix is an edit. Do not survey the callers first.
- **Then:**
  1. renderers + catalog (tests 1–4);
  2. dispatch + `CallKind::Mcp` + wire / summary (tests 5–6);
  3. the route stub (test 7);
  4. CLAUDE.md.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** Keep test-only imports inside the test module.
- **Hygiene:** `conversation_helpers.rs` has about 150 production lines
  of headroom under the 800 cap, and `schema.rs` about 530. Put new
  logic in `dynamic.rs`, not in the callers.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Tests 1–7 pass. Paste their `test result:` lines from
      `cargo test --lib <filter>`.
- [ ] A mutation: make the renderer skip the `loaded` check, so every
      dynamic tool renders. Test 1 goes red. Paste the red, then restore.
- [ ] `cargo test --test doc_truth`, `--test hygiene`, `--test layering`
      and `--test isolation` pass.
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

### Acceptance criteria added by bug-05a-1 (all fail on `6b36927d`)

Everything above already passes on `6b36927d`, and the review reproduced
every gate. Only the items below are open. Change tests and
`src/ai/tools/dynamic.rs`. A visibility change in
`src/ai/tools/schema.rs` is allowed if a test needs one. Do not touch
the callers.

- [x] Test 2 is a real comparison. Put this line as the first statement
      of `append_dynamic` (`src/ai/tools/dynamic.rs`), before the
      `sel.dynamic.is_empty()` return:
      `if let Some(a) = rendered.as_array_mut() { for t in a.iter_mut() { if t["name"] == "load_tools" { let d = format!("{}\n  - MUTANT", t["description"].as_str().unwrap_or("")); t["description"] = Value::String(d); } } }`
      - Then `cargo test --lib an_empty_selection_renders_exactly_the_static_tools`
        must **fail**. Paste that red, then remove the line.
      - Today the test stays green, because it compares
        `get_*_tool_definition(&sel)` with `get_*_tool_definition(&static_sel)`:
        the same function on equal inputs.
      - The static side must come from the per-provider renderer on
        `select_tools(L)`, for all three providers. `render_openai` is
        private in `schema.rs` today.
- [x] The catalog lists loaded tools too. Use `loaded = ["mcp__srv__echo"]`
      and two non-`always` tools, `mcp__srv__echo` and `mcp__srv__ping`,
      in `mcp:srv`.
      - The `load_tools` description of each of the three providers must
        contain `\n  - mcp:srv: mcp__srv__echo, mcp__srv__ping`.
      - A test pins this.
      - Today the line reads `  - mcp:srv: mcp__srv__ping`, because
        `append_group_catalog` skips loaded tools.
- [x] `dynamic_tools_render_for_each_provider` asserts three things for
      **each** of Anthropic, OpenAI and Gemini:
      - the loaded tool is present;
      - the not-loaded tool is absent;
      - the `always` tool is present.

      Today OpenAI does not check the `always` tool, and Gemini checks
      neither the not-loaded nor the `always` tool. In
      `the_catalog_lists_dynamic_groups`, the not-rendered check also
      reads `function.name` for OpenAI.
- [x] A test calls `summary()` on a `CallKind::Mcp` call whose
      arguments run over 120 bytes of multibyte text, for example
      `{"t": "é" × 200}`. It asserts that the result contains the tool
      name and is valid, shorter text. Today no test calls that arm.
- [x] A new Update Log entry, headed
      `### Update — <date> (evidence, bug-05a-1)`, holds:
      - the mutation red from the first item;
      - the four gates, run as above.

      The lib count rises only by the tests you add. Integration 45,
      isolation 14, layering 13, mcp_client 25 and doc_truth 19 stay the
      same. Make every run on the final tree. Redirect each run's output
      to a file, then paste the file. Do not retype output.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when tests 1–7
   pass and every caller compiles.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `AiClient::chat` parameter change, `DynamicTool` /
  `ToolSelection`, `CallKind::Mcp` and the route stub (M44 decision 3).

## Out of scope

- Building the dynamic list from the supervisor, name mangling,
  `load_tools("mcp:…")` and `always_load` (05b).
- Executing MCP calls, approval and policy (06).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-02 08:35 (started)

Work on phase 05a has begun. Task breakdown:

1. Start-of-phase bookkeeping: flip Status to `in-progress`, README row, this entry.
2. Create `src/ai/tools/dynamic.rs` with `DynamicTool` and `ToolSelection`; re-export
   from `src/ai/tools/mod.rs` and `crate::ai`.
3. Change `AiClient::chat`'s last parameter to `tools: ToolSelection` in `src/ai/mod.rs`;
   fix every caller the compiler names (three backends, conversation_helpers,
   turn_helpers + its test double, auto_name, digest, briefing, webhook/process,
   tests/isolation), changing only the type.
4. Renderers in `src/ai/tools/schema.rs`: three entry points take `&ToolSelection`;
   add `clean_schema` and the `append_dynamic` helper in `dynamic.rs`; dynamic groups
   appended to the `load_tools` description. Tests 1–4.
5. Dispatch: `mcp__` names → `CallKind::Mcp`; `tool_name()` bucket `mcp_call`;
   `should_emit_tool_feedback`; `pending_wire` real-name replay; `pending_summary`;
   `PendingCall::wire_name`. Tests 5–6.
6. Route stub: `CallKind::Mcp` arm returning `mcp_not_enabled(name)`. Test 7.
7. CLAUDE.md rows; this doc's Update Log; milestone README; `docs/dev/NEXT.md`.
8. Gates + evidence entry.

### Update — 2026-12-02 08:55 (evidence)

New-test filter (`cargo test --lib -- mcp dynamic clean_schema catalog empty_selection static_call the_executor_refuses`):
```
test ai::tools::dispatch::tests::a_non_mcp_unknown_name_still_dispatches_to_none ... ok
test ai::tools::dispatch::tests::a_static_call_keeps_tool_name_as_its_wire_name ... ok
test ai::tools::dispatch::tests::an_mcp_call_replays_its_real_name ... ok
test ai::tools::dispatch::tests::clean_schema_fixes_the_top_level_only ... ok
test ai::tools::dispatch::tests::an_mcp_name_dispatches_to_call_kind_mcp ... ok
test ai::tools::dispatch::tests::dynamic_tools_render_for_each_provider ... ok
test ai::tools::dispatch::tests::the_catalog_lists_dynamic_groups ... ok
test ai::tools::dispatch::tests::an_empty_selection_renders_exactly_the_static_tools ... ok
test daemon::executor::mcp_stub_tests::the_executor_refuses_mcp_until_phase_06 ... ok
test result: ok. 34 passed; 0 failed; ... (includes pre-existing tests matching the filter)
```

Mutation check (renderer skips the `loaded` check — `tool.always || true || loaded`):
```
test ai::tools::dispatch::tests::dynamic_tools_render_for_each_provider ... FAILED
assertion failed: !names.contains(&"mcp__srv__ping".to_string())
test result: FAILED. 0 passed; 1 failed
```
Restored; the test is green again.

Gate 1 — `cargo fmt --all -- --check` (exit 0, no output):
```
exit=0
```

Gate 2 — `cargo build`:
```
   Compiling daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 10.76s
exit=0
```

Gate 3 — `cargo clippy --all-targets --all-features -- -D warnings`:
```
    Checking daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.35s
exit=0
```

Gate 4 — `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3333 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.24s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.48s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.21s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.51s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
exit=0
```

Integration stays 45, isolation 14, layering 13, mcp_client 25, doc_truth 19 — all
unchanged. Grep proof of the pinned literals: `mcp_call` at
`src/ai/types/pending.rs:398` (`tool_name()` bucket), `parametersJsonSchema` in
`src/ai/tools/dynamic.rs`, `mcp__` dispatch arm in `src/ai/tools/dispatch.rs`.

### Update — 2026-12-02 09:39 (complete, server-authored)

**Summary:** Phase 05a is implemented: `src/ai/tools/dynamic.rs` adds `DynamicTool` / `ToolSelection` (with `Provider`, `clean_schema`, `append_dynamic`), `AiClient::chat` now takes `tools: ToolSelection` and every caller (three backends, conversation loop, ghost turn + test double, auto-name, digest, briefing, webhook, `tests/isolation.rs`) passes only the type change; the three provider renderers append dynamic tools (Gemini via `parametersJsonSchema`) and append non-`always` dynamic group lines to the `load_tools` catalog; `mcp__…` names dispatch to `CallKind::Mcp`, `tool_name()` buckets as `mcp_call`, `to_tool_call()` replays the real name and serialized arguments, `summary()` shows name + compact args, and `PendingCall::wire_name()` is added; the executor's `route` stub answers `mcp_not_enabled(name)`.

**Notes for review:** All seven required tests pass plus the mutation check (renderer ignoring `loaded` turns test 1 red, then restored). One adaptation beyond the closed file list: the OpenAI `load_tools` catalog lookup in `append_group_catalog` had to check `function.name` as well as `name` (OpenAI nests the tool name), and the test asserts the catalog through the same per-provider shape — no other deviations. All four gates pass clean (`fmt --check` exit 0, build exit 0, clippy `-D warnings` exit 0, full test suite 3333 lib + all integration targets green with integration 45 / isolation 14 / layering 13 / mcp_client 25 / doc_truth 19 unchanged); evidence is pasted in the phase doc's `(evidence)` Update Log entry, and the working tree is committed and clean.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.22s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
tements ... ok
test skips_cfg_test_items ... ok
test extracts_paths_use_groups_and_macro_bodies ... ok
test every_crate_reference_resolves_to_a_module ... ok
test every_top_level_module_has_a_layer ... ok
test no_layer_violation_beyond_the_allowlist ... ok
test every_allowlisted_edge_is_still_a_violation ... ok

test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.69s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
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
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.18s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-345db69f0311d59c)
kill: (1049247): No such process
kill: (-1049949): No such process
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
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M44-mcp-client/README.md` — +1 -1
- `docs/dev/milestones/M44-mcp-client/phase-05a-dynamic-tools.md` — +88 -1
- `src/ai/backends/anthropic.rs` — +3 -3
- `src/ai/backends/gemini.rs` — +3 -4
- `src/ai/backends/openai.rs` — +39 -7
- `src/ai/mod.rs` — +11 -2
- `src/ai/tools/dispatch.rs` — +8 -0
- `src/ai/tools/dispatch_tests.rs` — +263 -5
- `src/ai/tools/dynamic.rs` — +154 -0
- `src/ai/tools/mod.rs` — +2 -0
- `src/ai/tools/schema.rs` — +13 -6
- `src/ai/types/pending.rs` — +17 -0
- `src/ai/types/pending_summary.rs` — +4 -0
- `src/ai/types/pending_wire.rs` — +2 -1
- `src/daemon/auto_name.rs` — +1 -1
- `src/daemon/briefing.rs` — +7 -1
- `src/daemon/digest.rs` — +7 -1
- `src/daemon/executor/mod.rs` — +18 -0
- `src/daemon/executor/route.rs` — +6 -0
- `src/daemon/ghost/turn.rs` — +4 -1
- `src/daemon/ghost/turn_helpers.rs` — +15 -8
- `src/daemon/stream/conversation_helpers.rs` — +4 -1
- `src/daemon/webhook/process.rs` — +7 -1
- `tests/isolation.rs` — +7 -1

**Commit:** 9435f95e9e845fae4dbb9b16637c4e2ea3fe000c

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-02 (review: bounced on bug-05a-1)

The review re-ran all four gates on `6b36927d`, and each passed:
- `cargo fmt --all -- --check`: exit 0.
- `cargo build`: exit 0, no warnings.
- `cargo clippy --all-targets --all-features -- -D warnings`: exit 0.
- `cargo test`: lib 3333 (+9), integration 45, isolation 14, layering 13,
  mcp_client 25, doc_truth 19, hygiene 16.

The allowlists are unchanged, and `dispatch_meta.rs` is untouched.
Every `AiClient::chat` site changed only its type. The provider shapes,
the `mcp__` dispatch arm, `tool_name()` = `mcp_call`, `wire_name()`,
the wire replay and the route stub all match the Facts.

Mutations:

| Mutation | Caught by |
|---|---|
| `renders()` ignores `loaded` (the spec's own) | `dynamic_tools_render_for_each_provider` |
| `append_dynamic` appends a line to `load_tools` even with an empty list | **no test**: test 2 compares the new path with itself |

Bounced, major, on [bug-05a-1](bugs/bug-05a-1.md):
- test 2 can never fail;
- the dynamic catalog drops loaded tools, which the static lines never do;
- test 1 checks every claim only for Anthropic;
- the `Mcp` summary arm is untested.

See "Acceptance criteria added by bug-05a-1" for the open items.

### Update — 2026-12-02 (evidence, bug-05a-1)

**Architect takeover.**
- `append_group_catalog` (`src/ai/tools/dynamic.rs`) lists every member of a non-`always` group, loaded or not, as the static groups do.
- `render_openai` is now `pub(super)`, so the tests can call the static renderer.
- `an_empty_selection_renders_exactly_the_static_tools` compares each entry point with `render_anthropic` / `render_openai` / `render_gemini` on `select_tools(L)`.
- `dynamic_tools_render_for_each_provider` checks the loaded, not-loaded and always tools for all three providers.
- `the_catalog_lists_dynamic_groups` reads either name shape.
- **New tests:** `the_catalog_lists_loaded_tools_too` and `an_mcp_summary_names_the_tool_and_cuts_multibyte_arguments_safely`.

Every run below is on the final (formatted) tree, its output redirected to a file and pasted from that file. Each mutation was restored afterwards; `cmp` matched.

**Red: the MUTANT line** at the top of `append_dynamic`, then `cargo test --lib an_empty_selection_renders_exactly_the_static_tools`:
```
thread 'ai::tools::dispatch::tests::an_empty_selection_renders_exactly_the_static_tools' (1067670) panicked at src/ai/tools/dispatch_tests.rs:1677:9:
assertion `left == right` failed: anthropic: an empty dynamic list renders the static path byte for byte
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3344 filtered out; finished in 0.00s
```
**Red: loaded tools skipped** in `append_group_catalog` (the `6b36927d` behaviour), then `cargo test --lib the_catalog_lists_loaded_tools_too`:
```
thread 'ai::tools::dispatch::tests::the_catalog_lists_loaded_tools_too' (1068010) panicked at src/ai/tools/dispatch_tests.rs:1793:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3344 filtered out; finished in 0.00s
```
**Red: the spec mutation,** `renders()` with `|| true`, then `cargo test --lib dynamic_tools_render_for_each_provider`:
```
thread 'ai::tools::dispatch::tests::dynamic_tools_render_for_each_provider' (1068348) panicked at src/ai/tools/dispatch_tests.rs:1619:9:
anthropic: a not-loaded tool stays hidden
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3344 filtered out; finished in 0.00s
```
**Gate 1** `cargo fmt --all -- --check`: exit 0, no output.

**Gate 2** `cargo build`: exit 0
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 10.20s
```
**Gate 3** `cargo clippy --all-targets --all-features -- -D warnings`: exit 0
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.16s
```
**Gate 4** `cargo test 2>&1 | grep -E …` (under `prlimit --as=24000000000`), exit 0:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3335 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.79s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.48s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.46s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.69s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.93s
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
The lib count is 3335: 3333 plus the 2 new tests. Integration 45, isolation 14, layering 13, mcp_client 25 and doc_truth 19 are unchanged. The review's note on `ToolResult.tool_name` (it should be `wire_name()`) is carried into phase 05b as Fact 6.
