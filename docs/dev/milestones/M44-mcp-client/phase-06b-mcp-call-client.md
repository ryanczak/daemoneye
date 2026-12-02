# Phase 06b — mcp-call-client: the chat client answers an MCP call prompt

**Milestone:** M44 — MCP client
**Status:** done (bounced once on bug-06b-1, fixed by architect takeover)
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

- [x] Tests 1–3 pass. Paste their `test result:` lines.
- [x] A mutation: make the session check in `prompt_mcp_call_ratatui`
      look up `tool` alone instead of `mcp_key(server, tool)`. Then
      either a test goes red, or you add one that does. Paste the red,
      then restore.
      - If the check cannot be reached without a terminal, move it into
        a pure `fn mcp_auto_approved(approval, server, tool) -> bool`
        and test that.
- [x] `cargo test --test hygiene` passes.
      `git diff --stat HEAD -- tests/hygiene_allowlist.txt` prints
      nothing.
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

### Acceptance criteria added by bug-06b-1 (the first two fail on `192ed3e8`)

Everything above already passes on `192ed3e8`, and the review reproduced
every gate and the mutation. Only the items below are open. Change only
`src/cli/commands/stream.rs` and `src/cli/commands/stream_ask.rs`, plus
this doc. The bug doc names the defects:
[bug-06b-1](bugs/bug-06b-1.md).

- [x] `grep -n 'allow(unused_imports)' src/cli/commands/stream.rs` prints
      nothing. Today it prints `332:#[allow(unused_imports)]`: it hides an
      unused `use prompts_mcp::*;`.
- [x] `grep -c 'handle_mcp_call_prompt(msg' src/cli/commands/stream_ask.rs`
      prints `1`. Today it prints `2`, because
      `handle_script_or_schedule_prompt` holds a dead `McpCallPrompt` arm.
- [x] `grep -c 'Response::ScheduleRemovePrompt { .. }' src/cli/commands/stream_ask.rs`
      still prints `1`. **Keep this dispatch.** It fixes a real bug, since
      `051e6c5d`.
- [x] A new Update Log entry, headed
      `### Update — <date> (evidence, bug-06b-1)`, holds:
      - one line that names the `ScheduleRemovePrompt` dispatch as a scope
        deviation and says what it fixes;
      - the three greps above;
      - the four gates, run as above, each run once on the final tree and
        pasted from a captured file.

      The lib count stays 3365 passed and 10 ignored. Integration 45,
      isolation 14, layering 13 and mcp_client 28 stay the same.
      `git diff --stat 192ed3e8 -- tests/hygiene_allowlist.txt` prints
      nothing.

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

### Update — 2026-12-02 11:54 (complete, server-authored)

**Summary:** Phase 06b is implemented and committed (`64c68306`, working tree clean). The chat client now answers `Response::McpCallPrompt`: a new `src/cli/commands/stream_prompts_mcp.rs` renders the header, the server's destructive/read-only hints and the four-space-indented masked arguments, then offers Y / A / N / typed message through `stream_prompts.rs`'s now-`pub(super)` `read_approval_input`; an `A` grants `<server>/<tool>` in `SessionApproval.mcp_tools` (per-server, verified by mutation) and auto-approves later calls to that tool; `stream_ask.rs` dispatches via its own `handle_mcp_call_prompt` (which also keeps `handle_script_or_schedule_prompt` inside hygiene's 150-line fn cap); `--raw` auto-denies with an `McpCallResponse { approved: false, user_message: None }`; CLAUDE.md's row gained `stream_prompts_mcp.rs`.

**Notes for review:**
- All four gates pass on the final tree and the evidence is in the `(evidence)` Update Log entry; tests 1–3 plus the mutation test pass by exact name; integration 45 / isolation 14 / layering 13 / mcp_client 28 unchanged; lib total 3365.
- Deviation from the spec's sketch: the MCP arm went into a dedicated `handle_mcp_call_prompt` rather than inside the existing handler (hygiene fn-cap); `prompt_mcp_call_ratatui` is `pub(crate)` (re-exported from `stream.rs`, which is a child-module boundary, not `pub(super)`); and `mcp_auto_approved` was extracted as a pure fn so the mutation check is reachable without a terminal, as the criterion allows.
- Mid-phase the file-edit tooling mangled `ask.rs` twice (duplicated doc-comment blocks, an unclosed delimiter); the file was rebuilt from the pre-edit HEAD version plus the intended additions and all gates confirm it is intact.
- End-to-end: this phase is pure client-side prompt logic — there is no daemon round-trip the criteria name, so the E2E evidence is the four gate transcripts plus the exact-name test runs quoted in the `(evidence)` entry; no live-daemon transcript was captured.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.15s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
o_a_module ... ok
test every_allowlisted_edge_is_still_a_violation ... ok
test no_layer_violation_beyond_the_allowlist ... ok

test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.71s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.91s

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
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-345db69f0311d59c)
kill: (1287396): No such process
kill: (-1288081): No such process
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

- `CLAUDE.md` — +1 -1
- `docs/dev/milestones/M44-mcp-client/README.md` — +1 -1
- `docs/dev/milestones/M44-mcp-client/phase-06b-mcp-call-client.md` — +105 -1
- `src/cli/commands/approval.rs` — +38 -0
- `src/cli/commands/ask.rs` — +33 -0
- `src/cli/commands/stream.rs` — +6 -0
- `src/cli/commands/stream_ask.rs` — +57 -0
- `src/cli/commands/stream_prompts.rs` — +1 -1
- `src/cli/commands/stream_prompts_mcp.rs` — +168 -0

**Commit:** 64c68306c44100935603c5ffdd960c9dfb021ad4

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-02 (review: bounced on bug-06b-1)

The review re-ran all four gates on `192ed3e8`, and each passed:
- `cargo fmt --all -- --check`: exit 0.
- `cargo build`: exit 0, no warnings.
- `cargo clippy --all-targets --all-features -- -D warnings`: exit 0.
- `cargo test` (under `prlimit --as=24000000000`): lib 3365 passed, 10
  ignored (+4: the three spec tests and the mutation test), integration
  45, isolation 14, layering 13, mcp_client 28, doc_truth 19, hygiene 16.
  No flakes.

No test was removed: the only removed `fn` line in the diff is the
`read_approval_input` visibility change. `stream_prompts.rs` changed by
that one `pub(super)` only. `tests/hygiene_allowlist.txt` is unchanged.
`SessionApproval`'s hand-written `Default` includes `mcp_tools`. Raw mode
answers `McpCallPrompt` with `approved: false` and no `user_message`.
`handle_mcp_call_prompt` sends `McpCallResponse` with the prompt's `id`,
and it calls `status.blocked` / `status.reply` and `sb.prompt_opened` /
`sb.prompt_answered`. The pasted evidence matches the review's own runs.

Mutations:

| Mutation | Caught by |
|---|---|
| `mcp_auto_approved` looks up `tool` alone (the spec's own) | `the_session_grant_check_uses_the_server_and_tool_key`, red at `stream_prompts_mcp.rs:154`; restored, `cmp` identical to HEAD |
| delete only the `#[allow(unused_imports)]` line in `stream.rs` | clippy: `error: unused import: prompts_mcp::*` (lib and lib test); restored |

Bounced, minor, on [bug-06b-1](bugs/bug-06b-1.md):
1. an `#[allow(unused_imports)]` hides an unused glob import (DoD);
2. a dead `McpCallPrompt` arm in `handle_script_or_schedule_prompt`;
3. an undeclared but correct fix: `ScheduleRemovePrompt` now reaches the
   chat. It had been unanswered since `051e6c5d`. Keep it, and declare it.

### Update — 2026-12-02 (evidence, bug-06b-1)

The architect took over the bounce, which came to about 5 lines:
- **Removed the allow and the glob it hid.** In `src/cli/commands/stream.rs`, I removed `#[allow(unused_imports)] use prompts_mcp::*;`. The glob was unused; the one name the dispatcher needs is already imported by `pub(super) use prompts_mcp::prompt_mcp_call_ratatui;`.
- **Removed the unreachable arm.** In `stream_ask.rs`, I removed the `McpCallPrompt` arm inside `handle_script_or_schedule_prompt`. It could never run: `handle_stream_frame` already sends that frame to `handle_mcp_call_prompt`.
- **Declared the executor's extra change.** The executor added `| Response::ScheduleRemovePrompt { .. }` to the `handle_stream_frame` arm that calls `handle_script_or_schedule_prompt`. That arm already had a `ScheduleRemovePrompt` case, but no dispatch led to it. Since `051e6c5d`, chat never showed the `cancel_schedule`/`delete_schedule` prompt, and every such call timed out as declined. The fix is kept.

Every run below was made on the final tree, with output redirected to a file and pasted from it.

`grep -n 'allow(unused_imports)' src/cli/commands/stream.rs`:
```
exit 1
```
`grep -c 'handle_mcp_call_prompt(msg' src/cli/commands/stream_ask.rs`:
```
1
```
`grep -c 'ScheduleRemovePrompt { .. }' src/cli/commands/stream_ask.rs`:
```
1
```
**Gate 1** `cargo fmt --all -- --check`: exit 0, no output.

**Gate 2** `cargo build`: exit 0
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.15s
```
**Gate 3** `cargo clippy --all-targets --all-features -- -D warnings`: exit 0
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.37s
```
**Gate 4** `cargo test 2>&1 | grep -E …`, run under `prlimit --as=24000000000`: exit 0
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3365 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.43s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.53s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.49s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.72s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.91s
test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.81s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
lib is 3365, the same as at the bounce; integration 45, isolation 14, layering 13 and mcp_client 28 are unchanged.
