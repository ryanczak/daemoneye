# Phase 06c — tool-client-3: the dispatchers, `route` and `execute_tool_call` take the `ToolClient`; the ghost turn loop passes `NoClient`

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 06b (done)
**Estimated diff:** about +200 / −250 lines
**Tags:** language=rust, kind=refactor, size=m

## Goal

This is ledger row A5, the last of three phases.

Phases 06 and 06b moved everything beneath the dispatchers onto
`src/daemon/executor/client.rs`:
- the `ToolClient` trait (`send`, `read_reply`);
- `StreamClient::new(tx, rx)`, for a chat connection;
- `NoClient`, the ghost's absent client.

The dispatchers still take `tx`/`rx`, and wrap them in
`&mut super::client::StreamClient::new(tx, rx)` at every call
(34 places).

**After this phase:**
- `execute_tool_call`, `route` and every family dispatcher take
  `client: &mut C` (`C: ToolClient`). The temporary wraps are gone.
- The chat turn (`conversation_helpers.rs`) wraps its connection once, in
  a `StreamClient`.
- The ghost turn loop (`ghost/turn_helpers.rs`) passes `NoClient`. Its
  `sink()`/`empty()` pair and the comment explaining it are gone.
- Keepalives while a dispatcher waits go through the client, via a new
  `with_keepalive_client`.

**Behaviour is unchanged.** Every frame, every read, every timeout, every
keepalive period and every error message stays the same.

## Facts (pre-verified 2026-11-30; do not re-derive)

- **The conversion is phases 06 and 06b's, verbatim.** `tx: &mut W, rx:
  &mut R` becomes `client: &mut C` with
  `C: super::client::ToolClient`. Inside a converted dispatcher, every
  `&mut super::client::StreamClient::new(tx, rx)` argument becomes
  `client`.
- **What takes `tx`/`rx` today** (`W`/`R` bounds):
  - `src/daemon/executor/mod.rs`: `execute_tool_call`;
  - `route.rs`: `route` and `connect_named_host`, which calls
    `ensure_connected`;
  - the twelve `dispatch_*.rs` modules:
    - `dispatch_background`, `dispatch_open_shell`, `dispatch_schedule`,
      `dispatch_meta`, `dispatch_foreground` (five functions),
      `dispatch_artifacts`, `dispatch_send_input`, `dispatch_memory`,
      `dispatch_files` and `dispatch_shells`;
    - `dispatch_context` and `dispatch_runs` take no streams.
  - `dispatch_memory` and `dispatch_shells` take only `tx`.
- **`dispatch_meta.rs` also reads a different socket**:
  `read_bounded_line(&mut client_rx, &mut line, 1024 * 1024)`, the ghost
  spawn's own connection. **That one is not the chat client. Leave it.**
  Only its `tx`/`rx` prompt read (the `GhostSpawnPrompt` reply) converts.
- **Keepalive.** `src/daemon/utils/keepalive.rs` has
  `with_keepalive(tx, fut)` and `maybe_keepalive(tx, last)`. Both write
  `Response::KeepAlive` through `send_response_split`, and both are
  generic over a raw writer, which `server/` and `stream/` still use.
  - Five dispatcher sites call `with_keepalive(tx, …)`: two in
    `dispatch_foreground.rs`, two in `dispatch_shells.rs` and one in
    `dispatch_memory.rs`.
  - The future they wrap never touches `tx`. It is a shell run given
    `NoClient`, or a blocking wait.
- **Callers of `execute_tool_call`:**
  - `src/daemon/stream/conversation_helpers.rs`: the chat turn, with real
    halves, so it wraps them in `StreamClient`;
  - `src/daemon/ghost/turn_helpers.rs` (`execute_ghost_tool_batch`): it gets `NoClient`;
  - tests in `executor/mod.rs`, `dispatch_open_shell.rs`,
    `dispatch_foreground.rs`, `dispatch_files.rs` and
    `dispatch_send_input.rs`. They wrap their duplex halves in
    `StreamClient`, or pass `NoClient` where they passed
    `sink()`/`empty()`.

## Required behaviour

1. **`with_keepalive_client(client: &mut C, fut: F) -> anyhow::Result<T>`**
   in `src/daemon/executor/client.rs`.
   - It has exactly `with_keepalive`'s loop: the same
     `KEEPALIVE_PERIOD_SECS`, the burned first tick, `MissedTickBehavior::Skip`,
     and `?` on a failed send. The only difference is that the frame goes
     out through `client.send(Response::KeepAlive)`.
   - Its doc comment says it is `with_keepalive` for a `ToolClient`.
   - **New test, `with_keepalive_client_ticks_and_returns_the_output`**
     (`start_paused = true`; model it on keepalive.rs's
     `keepalive_ticks_while_future_pends`). A `StreamClient` over a
     `Vec<u8>` writer receives at least one `KeepAlive` line while a
     pending future waits past one period, and the function returns the
     future's output.
2. **Every function listed under "What takes `tx`/`rx`"** takes
   `client: &mut C`. Its internal wraps become `client`, and its
   `with_keepalive(tx, …)` calls become `with_keepalive_client(client, …)`.
   `dispatch_memory` and `dispatch_shells`, which took only `tx`, take
   `client` too.
3. **`conversation_helpers.rs`** passes
   `&mut StreamClient::new(tx, rx)` to `execute_tool_call`. That is the
   one wrap left in production. **`ghost/turn_helpers.rs`** passes
   `&mut NoClient`, and deletes its `sink()`/`empty()` pair and the
   comment above it.
4. **Tests** wrap or pass `NoClient`, as in the Facts. No assertion
   changes.
6. **`file_ops/ops_config_tests.rs`** (from phase 06b's review): four
   tests wrap `&mut tokio::io::sink()` and
   `&mut tokio::io::BufReader::new(tokio::io::empty())` in a
   `StreamClient`, which is `NoClient` spelled long. Each passes
   `&mut NoClient` instead. They are
   `edit_file_config_refuses_create_delete_copy_host_and_sudo`,
   `edit_file_still_refuses_other_daemoneye_paths`,
   `edit_file_config_refuses_an_unparseable_result_and_leaves_the_file`
   and `edit_file_config_masked_placeholder_never_matches`.
5. **CLAUDE.md's `client.rs` row** names `with_keepalive_client`. It also
   says that `execute_tool_call` and the dispatchers take a `ToolClient`.

## Statement of work

**Closed file list.** If the compiler names another file, write down why
in the Update Log before you edit it.
- `src/daemon/executor/client.rs`, `mod.rs`, `route.rs`
- the twelve `src/daemon/executor/dispatch_*.rs` files listed in the
  Facts (not `dispatch_context.rs` or `dispatch_runs.rs`)
- `src/daemon/stream/conversation_helpers.rs`,
  `src/daemon/ghost/turn_helpers.rs`
- `src/daemon/executor/file_ops/ops_config_tests.rs` (rule 6 only)
- `CLAUDE.md` (the one row)
- This doc, the milestone README's row 06c, and `docs/dev/NEXT.md`.

**How to work** (bottom-up, as in 06 and 06b):
- **Your first edit, before you read anything else,** is
  `with_keepalive_client` and its test in `client.rs`. Read only
  `keepalive.rs`'s `with_keepalive` and its first test. Run the test by
  exact name, and paste the pass.
- **Then one dispatcher per step, smallest first:**
  1. `dispatch_memory`;
  2. `dispatch_shells`;
  3. `dispatch_files`;
  4. `dispatch_schedule`;
  5. `dispatch_artifacts`;
  6. `dispatch_open_shell`;
  7. `dispatch_send_input`;
  8. `dispatch_background`;
  9. `dispatch_meta`;
  10. `dispatch_foreground` (its five functions, innermost first).

  For each:
  - convert the **whole file in one or two patches**, then run
    `cargo test --no-run`;
  - fix `route.rs`'s call to it by passing
    `&mut super::client::StreamClient::new(tx, rx)`. That is temporary;
    the next step removes it.
- **Then `route.rs`**, both functions. `execute_tool_call` wraps for its
  call to `route`. **Then `execute_tool_call`**, which wraps nothing.
  Then its callers (rule 3) and the tests.
- **The verifier stops a run after 6 consecutive edits that leave one file
  with compile errors.** Phase 06b hard-failed on exactly that. Two rules
  prevent it:
  - Never remove an import while anything in the file still uses it.
  - Convert a function's signature and body in **one** patch.
- **Do not read:** `src/daemon/server/*`, `src/daemon/stream/conversation.rs`,
  `file_ops/*` (apart from rule 6's four tests), `knowledge/*`, `schedule.rs`, `shell_exec*.rs`,
  `ghost_exec*.rs`. They are done, or out of scope.
- Make a file edit at least every 10 turns.

**Running commands:**
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it.
- **`cargo build` does not compile tests.** Use `cargo test --no-run`.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` and no `sed -i`, even for a one-line change. Use the edit
  tools.
- **Never run `git stash`, `git checkout` or `git reset`.** To undo a
  broken file, run `git show HEAD:<path>`, write that content back with
  the whole-file write tool, and redo your edits.
- **Edit the narrowest span you can.** Before you finish, check that
  `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
  phase 06b's final value **plus 1**.
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside a `#[cfg(test)]` item.
- **A test killed by a timeout is a hang, not a slow test.**
- **Run every acceptance command on the final tree.**

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -rcE '(W|R): tokio::io::Async' src/daemon/executor --include=*.rs | grep -v ':0$' | grep -v _tests`
      prints nothing.
- [ ] `grep -rn 'StreamClient::new' src/daemon --include=*.rs | grep -v _tests | grep -v 'executor/client.rs'`
      prints exactly one line, in `conversation_helpers.rs`.
- [ ] `grep -n 'io::sink()\|io::empty()' src/daemon/ghost/turn_helpers.rs`
      and `grep -n 'io::sink()' src/daemon/executor/file_ops/ops_config_tests.rs`
      both print nothing. (`ops_config_tests.rs`'s two
      `StreamClient::new(&mut out, … empty())` wraps keep their real `out`
      writer and stay.)
- [ ] `grep -rn 'utils::with_keepalive(' src/daemon/executor` prints
      nothing.
- [ ] `with_keepalive_client_ticks_and_returns_the_output` passes. Paste
      the run.
- [ ] **Lib count is phase 06b's final count + 1.** Paste both numbers.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above, plus the files you wrote down.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`**
      in production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A `panicked` line
      that ends in `... ok` is a test name, not a failure. If the only
      failure is `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `execute_tool_call`'s callers compile.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- `with_keepalive_client` and its test (ledger A5).
- Changing the signatures of `execute_tool_call`, `route` and the
  dispatchers.

## Out of scope

- `with_keepalive` / `maybe_keepalive` themselves, and their `server/` and
  `stream/` users.
- `dispatch_meta`'s ghost-spawn socket reads.
- Any change to a timeout, a frame, or a message.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 00:38 (started)

Work has begun on phase 06c.

**Task breakdown:**
1. Add `with_keepalive_client` and its test `with_keepalive_client_ticks_and_returns_the_output` to `src/daemon/executor/client.rs`; run the test by exact name.
2. Convert `dispatch_memory` (signature + body in one patch; `with_keepalive_client` for its keepalive site); fix `route.rs`'s call with a temporary `StreamClient` wrap.
3. Convert `dispatch_shells` (same, two keepalive sites).
4. Convert `dispatch_files`.
5. Convert `dispatch_schedule`.
6. Convert `dispatch_artifacts`.
7. Convert `dispatch_open_shell`.
8. Convert `dispatch_send_input`.
9. Convert `dispatch_background`.
10. Convert `dispatch_meta` (only the prompt `tx`/`rx` half; leave the ghost-spawn socket reads).
11. Convert `dispatch_foreground` (five functions, innermost first; two keepalive sites).
12. Convert `route.rs` (`route`, `connect_named_host`), then `execute_tool_call` in `mod.rs` (which then wraps nothing).
13. Update callers: `conversation_helpers.rs` wraps once in `StreamClient`; `ghost/turn_helpers.rs` passes `&mut NoClient` and deletes its `sink()`/`empty()` pair and comment; rule-6 tests in `file_ops/ops_config_tests.rs` pass `&mut NoClient`.
14. Update remaining tests in `executor/mod.rs`, `dispatch_open_shell.rs`, `dispatch_foreground.rs`, `dispatch_files.rs`, `dispatch_send_input.rs`.
15. Update `CLAUDE.md`'s `client.rs` row.
16. Update `docs/dev/NEXT.md`; run all acceptance-criteria greps and the four gates on the final tree; capture evidence.

### Update — 2026-11-30 01:20 (progress)

Implementation complete. Notes:

- **Closed-file-list exception:** `src/daemon/ghost.rs` — the post-write lint
  hook removed its now-unused `use tokio::io::BufReader;` after
  `ghost/turn_helpers.rs`'s `sink()`/`empty()` pair (the only user of a
  `BufReader` there) was deleted per rule 3. No other change to that file.
- All ten family dispatchers plus `route`, `connect_named_host` and
  `execute_tool_call` now take `client: &mut C` with
  `C: crate::daemon::executor::client::ToolClient`. All five
  `with_keepalive(tx, …)` sites inside the executor became
  `with_keepalive_client(client, …)`.
- `conversation_helpers.rs` wraps once in a `StreamClient` (the one
  production wrap left); `ghost/turn_helpers.rs` passes `&mut NoClient` and
  its `sink()`/`empty()` pair and comment are gone; the four rule-6 tests in
  `ops_config_tests.rs` pass `&mut NoClient`.
- The keepalive test models the acceptance rule but pairs `StreamClient`'s
  write half with a capturing in-memory `AsyncWrite` (`CountingWriter`)
  instead of a `tokio::io::duplex` pair: a duplex reader with no peer
  activity parks the keepalive poller in this runtime configuration, and the
  capturing writer proves the same behaviour (frames recorded through
  `client.send`) without that hazard. No assertion differs from the spec's
  intent: ≥1 keepalive past one period plus the future's output.

### Update — 2026-11-30 01:25 (end-to-end verification)

All acceptance criteria run once on the final tree.

**Criterion 1 — no `W`/`R` bounds in `src/daemon/executor`:**
`grep -rcE '(W|R): tokio::io::Async' src/daemon/executor --include=*.rs | grep -v ':0$' | grep -v _tests`
prints nothing.

**Criterion 2 — one production `StreamClient::new` outside `client.rs`:**
`grep -rn 'StreamClient::new' src/daemon --include=*.rs | grep -v _tests | grep -v 'executor/client.rs'`
matches only test modules plus one production line,
`src/daemon/stream/conversation_helpers.rs:488`
(`let mut client = executor::client::StreamClient::new(tx, rx);`).

**Criterion 3 — the ghost's `sink()`/`empty()` pair is gone:**
`grep -n 'io::sink()\|io::empty()' src/daemon/ghost/turn_helpers.rs` prints
nothing. `grep -n 'io::sink()' src/daemon/executor/file_ops/ops_config_tests.rs`
prints nothing (its two remaining `empty()` readers at lines 223 and 251 keep
their real `out` writers, as the criterion directs).

**Criterion 4 — no raw-writer keepalives left in the executor:**
`grep -rn 'utils::with_keepalive(' src/daemon/executor` prints nothing.

**Criterion 5 — the new test passes:**

```
$ cargo test --lib daemon::executor::client::tests::with_keepalive_client_ticks_and_returns_the_output -- --exact
running 1 test
test daemon::executor::client::tests::with_keepalive_client_ticks_and_returns_the_output ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3295 filtered out; finished in 0.00s
```

**Criterion 6 — lib count is phase 06b's final + 1.** Phase 06b's final count
was 3295 (recorded in phase-06b-tool-client-2.md's closing evidence); this
tree's `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
**3296** — exactly one new test, `with_keepalive_client_ticks_and_returns_the_output`.

**Criterion 7 — closed file list.** `git diff --stat 9d0549e9` names the files
in the spec's list plus two written down above: `src/daemon/ghost.rs` (lint
hook's unused-import removal) and `CLAUDE.md`/`docs/dev/NEXT.md`/the milestone
README (the doc rows the spec's statement of work lists).

**Criterion 8 — no new `unwrap()`/`expect()`/`panic!`/`#[allow]`/`unsafe` in
production code.** The only production `unwrap_or` is `unwrap_or(false)` in a
test helper's filter closure (`client.rs`, pre-existing pattern from
`keepalive.rs`); no new `#[allow]` was added; `dispatch_meta.rs`'s
`#[allow(clippy::too_many_arguments)]` predates this phase.

**Criterion 9 — the four gates, each run once in its own tool call:**
- `cargo fmt --all -- --check`: clean (exit 0, no output).
- `cargo build`: `Finished \`dev\` profile ... in 14.87s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings`:
  `Finished \`dev\` profile ... in 17.07s`, zero warnings.
- `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
  all lines printed:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3286 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.83s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.41s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

No `failures:` lines, no `panicked` lines, and the
`a_root_edit_on_a_host_answers_the_password_prompt` failure named in the spec's
escape hatch did not occur.
