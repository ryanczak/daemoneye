# Bug 1 on phase-05a: test 2 compares the new path with itself, and the catalog drops loaded tools

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-02)
**Filed:** 2026-12-02

## What's wrong

The production wiring is right. Every `AiClient::chat` site changed only
its type. The provider shapes, the dispatch arm, `CallKind::Mcp`, the
wire name and the route stub all match the Facts. The review re-ran all
four gates on `6b36927d` and each passed. The defects are one fake test,
one catalog behaviour that departs from Fact 3, and one untested arm.

### 1. Test 2 can never fail (major)

The spec says to compare against `select_tools(L)` through the existing
per-provider renderer. `an_empty_selection_renders_exactly_the_static_tools`
(`src/ai/tools/dispatch_tests.rs:1632`) instead builds two equal
`ToolSelection`s, `sel` and `static_sel`, and passes both through the
**same** new entry point:

```rust
        assert_eq!(
            get_tool_definition(&sel),
            get_tool_definition(&static_sel),
```

(`dispatch_tests.rs:1650-1652`; the OpenAI and Gemini asserts have the
same shape). Both sides take the same code path, so the assertion is
`x == x`.

The review checked this with a mutation. At the top of `append_dynamic`
(`src/ai/tools/dynamic.rs:69`), before the `sel.dynamic.is_empty()`
return, it appended `\n  - MUTANT` to the `load_tools` description of
every render. `cargo test --lib an_empty_selection_renders_exactly_the_static_tools`
stayed green:

```
test ai::tools::dispatch::tests::an_empty_selection_renders_exactly_the_static_tools ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3342 filtered out; finished in 0.01s
```

So nothing pins the phase's main promise: with an empty dynamic list,
the model sees the same tools as before.

### 2. The `load_tools` catalog drops a group's loaded tools (minor)

Fact 3 says that when a dynamic group's tools are not `always`, the
`load_tools` description gets one line per such group,
`\n  - mcp:<server>: a, b, c`, in the same shape as the static lines.
The static catalog (`deferred_catalog_text`,
`src/ai/tools/schema.rs:230`) lists every member of every group,
loaded or not.

`append_group_catalog` (`src/ai/tools/dynamic.rs:114`) skips loaded
tools as well as `always` ones:

```rust
        if tool.always || sel.loaded.contains(&tool.name) {
            continue;
        }
```

A review probe set `loaded = ["mcp__srv__echo"]` with two non-always
tools in `mcp:srv`. The Anthropic description's last line was:

```
  - mcp:srv: mcp__srv__ping
```

`mcp__srv__echo` is missing. When the whole group is loaded, the line
disappears entirely. The static groups never do that.

### 3. Test 1 and test 4 check less than they claim (minor)

Test 1 says each of the three entry points includes the loaded tool,
leaves out the other, and renders an `always` tool without loading.
`dynamic_tools_render_for_each_provider` (`dispatch_tests.rs:1579`)
checks all three only for Anthropic:
- OpenAI never checks the `always` tool.
- Gemini checks neither the not-loaded tool nor the `always` tool.

In `the_catalog_lists_dynamic_groups`, the not-rendered assert at
`dispatch_tests.rs:1726` reads only `e["name"]`. On the OpenAI render
the name sits at `function.name`, so for OpenAI that assert is vacuous.

### 4. The `CallKind::Mcp` summary arm has no test (minor)

`src/ai/types/pending_summary.rs:74-77` is new and no test calls
`summary()` on an `Mcp` call. It uses `crate::util::truncate_chars`,
which cuts on a char boundary, so it does not panic on multibyte
arguments. The review probed this with 200 `é`s and it did not panic.
Its limit is 120 **bytes**, not the 120 characters Fact 5 names. That is
the crate's existing helper, and it is acceptable, but nothing pins the
arm.

## What should happen

- Test 2 renders the static side through the per-provider renderer on
  `select_tools(L)`, independently of `append_dynamic`, for all three
  providers. A change to what an empty selection renders then goes red.
- The dynamic catalog line for a group lists every non-`always` tool in
  it, loaded or not, as the static lines do.
- Test 1 makes its three claims for each provider, and test 4's
  not-rendered check reads the name where each provider puts it.
- A test covers the `Mcp` summary arm, including multibyte arguments
  longer than the cut.

## Root cause

1. The test was written as "empty selection versus empty selection" on
   the new entry points instead of "new entry point versus static
   renderer". `render_openai` is private to `schema.rs`
   (`src/ai/tools/schema.rs:170`), so the test module cannot reach it
   without a visibility change. `render_anthropic` is `pub(super)` and
   `render_gemini` is `pub`.
2. `append_group_catalog` reuses the render predicate, "always or
   loaded", as its exclusion test. Fact 3 excludes only `always`.

## Definition of done

- [ ] With the review's mutation in place (an unconditional line
      appended to the `load_tools` description at the top of
      `append_dynamic`), `cargo test --lib an_empty_selection_renders_exactly_the_static_tools`
      **fails**. Today it passes.
- [ ] A test pins that, with `loaded = ["mcp__srv__echo"]` and two
      non-`always` tools `mcp__srv__echo` and `mcp__srv__ping` in
      `mcp:srv`, the `load_tools` description of each of the three
      providers contains `\n  - mcp:srv: mcp__srv__echo, mcp__srv__ping`.
      Today it contains only `mcp__srv__ping`.
- [ ] Test 1 asserts the loaded tool present, the not-loaded tool absent
      and the `always` tool present for each of the three providers.
- [ ] A test calls `summary()` on a `CallKind::Mcp` call whose arguments
      are longer than 120 bytes and multibyte. The result names the tool
      and the cut lands on a char boundary.
- [ ] All four gates pass. Lib rises only by the tests added; integration
      45, isolation 14, layering 13, mcp_client 25 and doc_truth 19 are
      unchanged.

## Note for the architect (out of scope for this bug)

Both turn loops push a `ToolResult` whose `tool_name` is
`call.tool_name()`:
- the chat turn, `src/daemon/stream/conversation_helpers.rs:472/533`;
- the ghost turn, `src/daemon/ghost/turn_helpers.rs:485`.

For an MCP call that is `"mcp_call"`. Gemini's `functionResponse`
replays `tr.tool_name` (`src/ai/backends/gemini.rs:320-322`). So a
Gemini history would pair a `functionCall` named `mcp__srv__echo` with a
`functionResponse` named `mcp_call`. In 05a nothing offers an MCP tool,
so only a hallucinated `mcp__` name can reach this. Phase 05b or 06
should use `wire_name()` there.
