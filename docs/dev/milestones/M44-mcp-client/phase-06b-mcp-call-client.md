# Phase 06b — mcp-call-client: the chat client answers an MCP call prompt

**Milestone:** M44 — MCP client
**Status:** in-progress
**Drafted:** 2026-12-02
**Depends on:** phase 06a (done)
**Estimated diff:** about +300 lines
**Tags:** language=rust, kind=feature, size=s

## Goal

Since phase 06a the daemon sends `Response::McpCallPrompt` and waits for
`Request::McpCallResponse`. The chat client ignores the frame today
(`stream_ask.rs`'s `_ => Ok(false)`), so every chat MCP call times out
as a decline. This phase makes the chat client answer it. The prompt:
- shows the server, the tool, the server's hints and the masked
  arguments;
- offers `[Y]es / [A]pprove for this tool / [N]o / or type a message`.

`A` approves that server's tool for the rest of the chat session.
`daemoneye ask --raw` auto-denies the prompt, as it does every other
prompt.

## Facts (pre-verified 2026-12-02 — do not re-derive)

1. **The wire.** From 06a, in `src/ipc.rs`:
   - `Response::McpCallPrompt { id, server, tool, arguments: String, read_only_hint: Option<bool>, destructive_hint: Option<bool> }`.
     `arguments` is already pretty JSON, masked and cut.
   - `Request::McpCallResponse { id, approved, user_message: Option<String> }`.
2. **The session grant** (`src/cli/commands/approval.rs`, `SessionApproval`).
   - Add `pub(super) mcp_tools: HashSet<String>`, keyed `"<server>/<tool>"`,
     starting empty.
   - `SessionApproval`'s `Default` is a hand-written `impl Default`,
     not a derive, so add `mcp_tools: HashSet::new()` to it.
   - Add `pub(super) fn mcp_key(server: &str, tool: &str) -> String`.
   - The status-bar `GrantSummary` stays unchanged: showing MCP grants
     there is out of scope.
3. **The prompt goes in a new file,** `src/cli/commands/stream_prompts_mcp.rs`.
   - `stream_prompts.rs` is at about 774 of its 800 production lines,
     so do **not** add the prompt to it.
   - Declare the new file in `src/cli/commands/stream.rs` beside the
     existing `#[path = "stream_prompts.rs"] mod prompts;`, the same
     way: `#[path = "stream_prompts_mcp.rs"] mod prompts_mcp;`.
   - **The prompt reads input through `stream_prompts.rs`'s private**
     `read_approval_input(renderer, stdin, prompt_text, status, deadline)`.
     Make that one fn `pub(super)`, and change nothing else in that file.
   - **It also uses** `build_approval_prompt("this tool", true)` and
     `parse_approval_response`, which are already `pub(super)`, plus
     `CLIENT_APPROVAL_TIMEOUT` (`crate::ipc`).
   - **The prompt function:**
     `pub(super) async fn prompt_mcp_call_ratatui(renderer, stdin, status, approval: &mut SessionApproval, server, tool, arguments, read_only_hint, destructive_hint) -> (bool, Option<String>)`.
     It works through these steps:
     1. Commit `mcp_prompt_lines(..)`, each line through
        `renderer.commit`.
     2. If `approval.mcp_tools` holds `mcp_key(server, tool)`, commit
        `  ✓ auto-approved (session)` and return `(true, None)`.
     3. Read one answer against a deadline of
        `CLIENT_APPROVAL_TIMEOUT` from now:
        - on `None` (the deadline passed), commit
          `  ⏱ approval timed out — the tool was not called` and return
          `(false, None)`;
        - otherwise, parse it with `parse_approval_response`.
     4. An `A` answer inserts the key, then commits
        `  ✓ approved — <server>/<tool> auto-approved for this session`.
        A plain `Y` commits `  ✓ approved`.
     5. A typed message returns `(false, Some(msg))`.
   - **The pure `pub(super) fn mcp_prompt_lines(server, tool, arguments, read_only_hint, destructive_hint) -> Vec<String>`**
     returns the header and the body, which the tests pin:
     - the header `\n  🔌 AI wants to call MCP tool <tool> on server <server>\n`;
     - when `destructive_hint == Some(true)`:
       `  ⚠ the server marks this tool destructive\n`;
     - when `read_only_hint == Some(true)`:
       `  the server marks this tool read-only (a hint, not a guarantee)\n`;
     - then each line of `arguments`, indented by four spaces, and a
       trailing `\n`.
4. **Dispatch** (`src/cli/commands/stream_ask.rs`). Add an arm
   `Response::McpCallPrompt { .. }` beside the `GhostSpawnPrompt` group,
   calling a new `handle_mcp_call_prompt(msg, tx, renderer, stdin, sb, approval, status)`.
   - Model it on `handle_tool_or_cred_prompt`:
     1. `status.blocked(Kind::Permission)`, `sb.grants = approval.summary()`
        and `sb.prompt_opened()`;
     2. the prompt;
     3. `send_request(tx, Request::McpCallResponse { id, approved, user_message })`;
     4. `status.reply()` and `sb.prompt_answered()`.
5. **Raw mode** (`src/cli/commands/ask.rs`, `auto_deny_raw_prompt`).
   `Response::McpCallPrompt { id, .. }` answers
   `Some(Request::McpCallResponse { id, approved: false, user_message: None })`,
   beside the `GhostSpawnPrompt` arm.

## Required behaviour

1. **`mcp_prompt_lines_name_the_tool_server_and_hints`** (in
   `stream_prompts_mcp.rs`'s tests):
   - the header names the tool and the server;
   - a destructive hint adds its line, and a read-only hint adds its
     line;
   - no hint adds neither;
   - each argument line is indented by four spaces.
2. **`an_mcp_session_grant_is_per_server_and_tool`** (in `approval.rs`'s
   tests):
   - `mcp_key("srv", "echo")` is `"srv/echo"`;
   - a default `SessionApproval` holds no MCP grant;
   - inserting `srv/echo` does not cover `srv/fail` or `other/echo`.
3. **`raw_mode_denies_an_mcp_call_prompt`**, beside the existing raw
   auto-deny tests. Find them with `grep -rn 'auto_deny_raw_prompt' src/`.
   - If there are none, put the test in `ask.rs` under a
     `#[cfg(test)] mod tests`.
   - It checks the reply is `McpCallResponse` with the prompt's `id`,
     `approved == false` and no `user_message`.

**Counts:**
- no existing test is removed;
- the lib count rises by the tests you add;
- integration 45, isolation 14, layering 13 and mcp_client 28 stay the
  same.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/cli/commands/stream_prompts_mcp.rs` (new),
  `src/cli/commands/stream.rs` (the `mod` line only),
  `src/cli/commands/stream_prompts.rs` (the one `pub(super)` only)
- `src/cli/commands/stream_ask.rs`, `src/cli/commands/approval.rs`,
  `src/cli/commands/ask.rs`
- `CLAUDE.md`: in the `stream_ask.rs`, `stream_prompts.rs` row, add
  `stream_prompts_mcp.rs` (the MCP call prompt)
- this doc, the milestone README's 06b row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** create `stream_prompts_mcp.rs` with
  `mcp_prompt_lines` and test 1, plus its `mod` line in `stream.rs`.
  Make test 1 pass.
- **Then, in this order:**
  1. `approval.rs` + test 2;
  2. `read_approval_input` → `pub(super)`, then `prompt_mcp_call_ratatui`;
  3. the `stream_ask.rs` arm + handler;
  4. the `ask.rs` arm + test 3;
  5. CLAUDE.md.
- **Make a file edit at least every 8 turns.** Do not survey the client
  code first: every symbol you need is named above. If you have read for
  6 turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** Keep test-only imports inside the test module.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Tests 1–3 pass. Paste their `test result:` lines.
- [ ] A mutation: make the session check in `prompt_mcp_call_ratatui`
      look up `tool` alone instead of `mcp_key(server, tool)`. Then
      either a test goes red, or you add one that does. Paste the red,
      then restore.
      - If the check cannot be reached without a terminal, move it into
        a pure `fn mcp_auto_approved(approval, server, tool) -> bool`
        and test that.
- [ ] `cargo test --test hygiene` passes.
      `git diff --stat HEAD -- tests/hygiene_allowlist.txt` prints
      nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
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
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when tests 1–3
   pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- `stream_prompts_mcp.rs`, `SessionApproval.mcp_tools`, the one
  visibility change in `stream_prompts.rs`.
- These follow M44 decision 4 (an MCP call is approval-gated in chat).

## Out of scope

- Showing MCP grants in the status bar.
- Cancelling an in-flight call (06c).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-02 11:26 (started)

Work has begun on phase 06b.

**Task breakdown (Spec task 1):**
1. Create `src/cli/commands/stream_prompts_mcp.rs` with the pure
   `mcp_prompt_lines` + test 1 (`mcp_prompt_lines_name_the_tool_server_and_hints`),
   and declare `#[path = "stream_prompts_mcp.rs"] mod prompts_mcp;` in
   `stream.rs`. Make test 1 pass.
2. `approval.rs`: add `mcp_tools: HashSet<String>`, `mcp_key`,
   and test 2 (`an_mcp_session_grant_is_per_server_and_tool`).
3. `stream_prompts.rs`: make `read_approval_input` `pub(super)` (nothing
   else), then write `prompt_mcp_call_ratatui` in `stream_prompts_mcp.rs`.
4. `stream_ask.rs`: add the `Response::McpCallPrompt` arm +
   `handle_mcp_call_prompt`.
5. `ask.rs`: add the `auto_deny_raw_prompt` arm + test 3
   (`raw_mode_denies_an_mcp_call_prompt`).
6. `CLAUDE.md`: add `stream_prompts_mcp.rs` to the stream_ask/stream_prompts row.
7. Mutation check on the session grant lookup; the four gates; evidence entry.

### Update — 2026-12-02 (evidence)

**Tests 1–3** (each run by exact name):

```
test cli::commands::stream::prompts_mcp::tests::mcp_prompt_lines_name_the_tool_server_and_hints ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3374 filtered out; finished in 0.00s
test cli::commands::approval::tests::an_mcp_session_grant_is_per_server_and_tool ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3374 filtered out; finished in 0.00s
test cli::commands::ask::tests::raw_mode_denies_an_mcp_call_prompt ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3374 filtered out; finished in 0.00s
```

**Mutation.** `mcp_auto_approved` was changed to look up `tool` alone
(`let _ = server; approval.mcp_tools.contains(tool)`). The added test
`the_session_grant_check_uses_the_server_and_tool_key` went red:

```
thread 'cli::commands::stream::prompts_mcp::tests::the_session_grant_check_uses_the_server_and_tool_key' panicked at src/cli/commands/stream_prompts_mcp.rs:154:9:
the granted server/tool key approves
```

Restored to `mcp_key(server, tool)`; the test is green again (`test result:
ok. 1 passed; ... 3374 filtered out`). The check is a pure fn
(`mcp_auto_approved(approval, server, tool) -> bool`), reachable without a
terminal, per the criterion's fallback.

**`cargo test --test hygiene`**:

```
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.48s
```

`git diff --stat HEAD -- tests/hygiene_allowlist.txt` prints nothing
(allowlist untouched). The phase's new MCP arm went into its own
`handle_mcp_call_prompt` so `handle_script_or_schedule_prompt` stays within
the 150-line fn cap.

**Gate 1 — `cargo fmt --all -- --check`** (exit 0, no output).

**Gate 2 — `cargo build`**:

```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.14s
exit:0
```

**Gate 3 — `cargo clippy --all-targets --all-features -- -D warnings`**:

```
    Checking daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.22s
exit:0
```

**Gate 4 — `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`**:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3365 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.19s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.51s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.53s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.71s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.90s
test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
exit:0
```

No flakes surfaced (the two known root-edit flakes did not appear; nothing was
re-run). Integration 45, isolation 14, layering 13, mcp_client 28 — all
unchanged, per the Counts. The lib total is 3365 passed (grew by the three
spec tests plus the mutation test).

**Literal check.** `grep -c McpCallPrompt` finds the wire variant and both
client handlers: `src/ipc.rs` 1, `src/cli/commands/ask.rs` 3,
`src/cli/commands/stream_ask.rs` 3; `McpCallResponse` is sent with the
prompt's `id`, `approved` and `user_message` in both.
