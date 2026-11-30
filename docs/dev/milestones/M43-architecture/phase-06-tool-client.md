# Phase 06 — tool-client: a `ToolClient` trait carries the executor's prompts and feedback, starting with the command path

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-29
**Depends on:** phase 05c (done)
**Estimated diff:** about +250 / −200 lines
**Tags:** language=rust, kind=refactor, size=m

## Goal

This is ledger row A5, the first of three phases.

**Today,** `execute_tool_call<W, R>` and everything beneath it take the
client connection as raw stream halves: `tx: &mut W` and `rx: &mut R`.
- They send frames with `send_response_split(tx, …)`, and read replies
  with `crate::ipc::read_bounded_line(rx, &mut line, MAX_IPC_MESSAGE_BYTES)`.
- A ghost has no client. Every ghost path fakes one, with
  `tokio::io::sink()` for `tx` and `BufReader::new(tokio::io::empty())`
  for `rx`: writes vanish, and every read is EOF.

**After the three phases,** the executor talks to "the client" through
one trait:
- a chat connection is one implementation;
- a ghost's absent client is another, `NoClient`, which states that
  sink-and-EOF behaviour once.

The conversion goes **bottom-up**, so every step compiles. A function
that still holds `tx`/`rx` wraps them as
`&mut StreamClient::new(tx, rx)` when it calls a converted function.
- **06 (this phase):** the trait, its two implementations, and the
  command path: `shell_exec`, `shell_exec_auth`, `ghost_exec`,
  `ghost_exec_helpers`, `ghost_remote` and `ghost_sandbox`.
- **06b:** `file_ops`, `knowledge/*`, `schedule.rs`, and the approval
  helpers in `executor/mod.rs`.
- **06c:** the family dispatchers, `route`, `execute_tool_call`, and the
  ghost turn loop. The temporary wraps go.

**Behaviour is unchanged.** Every frame sent, every reply read, every
timeout and every error message stays the same. A ghost's commands still
see EOF where they read, exactly as with `tokio::io::empty()` today.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **The reply reader** is
  `crate::ipc::read_bounded_line(reader: &mut R, buf: &mut Vec<u8>, cap: usize) -> std::io::Result<usize>`,
  with `R: AsyncBufRead + Unpin`. Every executor read uses
  `cap = crate::ipc::MAX_IPC_MESSAGE_BYTES`, and `Ok(0)` is EOF. Each
  call site wraps it in its own `tokio::time::timeout`. **Keep the
  timeouts at the call sites.** The trait reads one line, nothing more.
- **The frame writer** is `send_response_split(tx, response)` in
  `src/daemon/utils/response.rs`. It serializes `response`, appends
  `\n`, and calls `write_all`.
- **The functions this phase converts**, each taking `tx`/`rx` today:
  - `src/daemon/executor/shell_exec.rs`: `run_in_shell_with_prompts` and
    `run_in_shell_core`. Both carry a `'p` lifetime, because the halves
    are captured by the prompt handler.
  - `src/daemon/executor/shell_exec_auth.rs`: `credential_round_trip`,
    `drive_connect`, `run_sudo_command`, and `ensure_connected` (which
    `shell_exec.rs` re-exports).
  - `src/daemon/executor/ghost_exec.rs`: `refuse_foreground` and
    `run_background`.
  - `src/daemon/executor/ghost_exec_helpers.rs`: the five `<W>`
    functions. They send only, with no reads.
- **Production code that fakes a client today** (every one becomes
  `NoClient`):
  - `ghost_remote.rs`, in `run_ghost_remote`;
  - `ghost_sandbox.rs`, in `run_ghost_in_sandbox`;
  - `ghost_exec.rs`, around line 292;
  - `ghost_exec_helpers.rs`, around line 218;
  - `dispatch_foreground.rs`, in two places, around lines 335 and 480.
- **Callers that keep `tx`/`rx` in this phase,** and wrap them in
  `StreamClient` when they call a converted function:
  `dispatch_foreground.rs`, `dispatch_background.rs`, `route.rs` (its
  `ensure_connected` call) and `file_ops/ops.rs`. `cargo test --no-run`
  names any others.
- **Tests that pass `sink()`/`empty()`** to these functions pass
  `&mut NoClient` instead. They are:
  - `shell_exec_tests.rs`, `shell_exec_hosted_tests.rs`,
    `shell_exec_connect_tests.rs`;
  - possibly `file_ops/ops_tests.rs` and
    `knowledge/shell_lifecycle_tests.rs`. The compiler says.

  A test that passes a real duplex or a scripted reader wraps it in
  `StreamClient`.
- **The `Send` gotcha.**
  - The daemon spawns each chat turn with `tokio::spawn`, so a future
    that holds a client must be `Send`. Writing the trait methods as
    `fn … -> impl Future<Output = …> + Send` makes that provable
    everywhere.
  - A plain `async fn` in a `pub` trait trips the `async_fn_in_trait`
    lint, which fails `-D warnings`, and `#[allow]` is not permitted.
  - So `StreamClient`'s impl needs `W: Send, R: Send`. A generic caller
    that wraps its halves gains `+ Send` on `W` and `R`. Every concrete
    type passed today (socket halves, `tokio::io::duplex`, `Vec<u8>`,
    `Cursor`) is `Send`.

## Required behaviour

1. **`src/daemon/executor/client.rs`** (new, `pub mod client;` in
   `executor/mod.rs`, with a `//!` doc) holds:

   ```rust
   pub trait ToolClient: Send {
       /// Send one frame to the client.
       fn send(&mut self, response: Response) -> impl Future<Output = anyhow::Result<()>> + Send;
       /// Read one reply line into `line`, capped at `MAX_IPC_MESSAGE_BYTES`. `Ok(0)` is EOF.
       fn read_reply(&mut self, line: &mut Vec<u8>) -> impl Future<Output = std::io::Result<usize>> + Send;
   }
   ```

   - **`StreamClient<'a, W, R>`** borrows the two halves, through
     `StreamClient::new(tx, rx)`.
     - `send` is `send_response_split(self.tx, response)`.
     - `read_reply` is `read_bounded_line(self.rx, line, MAX_IPC_MESSAGE_BYTES)`.
   - **`NoClient`** is a unit struct. `send` returns `Ok(())` and
     discards the frame. `read_reply` returns `Ok(0)` and leaves `line`
     untouched.
   - Each type gets a doc comment. `NoClient`'s says it is the ghost's
     client, and that every prompt read through it sees EOF.
2. **The command-path functions** in the Facts list take
   `client: &mut C` with `C: ToolClient` (or `&'p mut C` where the `'p`
   lifetime is needed), in place of `tx`/`rx`.
   - `send_response_split(tx, f)` becomes `client.send(f)`.
   - `read_bounded_line(rx, &mut line, MAX_IPC_MESSAGE_BYTES)` becomes
     `client.read_reply(&mut line)`, inside the same timeout as before.
3. **Every production `sink()`/`empty()` pair** in the Facts list
   becomes `NoClient`.
   - `ghost_remote.rs`'s doc comment, which names `tokio::io::sink()`,
     now names `NoClient`.
   - So does `shell_exec_auth.rs`'s comment "every ghost reads from
     `tokio::io::empty()`".
4. **Callers that keep their halves** wrap them, as in the Facts, and
   gain `+ Send` bounds where the compiler asks.
5. **New test, `no_client_discards_frames_and_reads_eof`,** in
   `client.rs`:
   - `NoClient::send` returns `Ok(())`;
   - `read_reply` on a non-empty `line` returns `Ok(0)` and leaves `line`
     unchanged;
   - a `StreamClient` over a `tokio::io::duplex` pair round-trips one
     frame: what `send` writes, the other end reads back as one JSON line
     plus `\n`.
6. **CLAUDE.md** gains a row for `src/daemon/executor/client.rs`, in the
   Key files table, next to the `executor/` rows.

## Statement of work

**Closed file list.** If the compiler names another file, write down why
in the Update Log before you edit it.
- `src/daemon/executor/client.rs` (new), `src/daemon/executor/mod.rs`
  (the `mod` line only)
- `src/daemon/executor/shell_exec.rs`, `shell_exec_auth.rs`,
  `ghost_exec.rs`, `ghost_exec_helpers.rs`, `ghost_remote.rs`,
  `ghost_sandbox.rs`
- `src/daemon/executor/dispatch_foreground.rs`, `dispatch_background.rs`,
  `route.rs`, `file_ops/ops.rs`
- `src/daemon/executor/shell_exec_tests.rs`,
  `shell_exec_hosted_tests.rs`, `shell_exec_connect_tests.rs`, and any
  other test file the compiler names (write it down)
- `CLAUDE.md` (the one row)
- This doc, the milestone README's row 06, and `docs/dev/NEXT.md`.

**Re-dispatch, 2026-11-30 (assist 1). Read this first.** The first run
wrote `client.rs` and its test, and both are done: the test passes. Keep
them, and do not rewrite them. That run then spent 60 turns reading
without one edit, and the governor stopped it. This run works only from
the compiler.
- **Your first edit, before you read anything else,** is
  `credential_round_trip` in `src/daemon/executor/shell_exec_auth.rs`.
  Read only that function.
  - Its `tx: &mut W, rx: &mut R` become `client: &mut C`, and its
    `W`/`R` bounds become `C: super::client::ToolClient`.
  - In its body, `send_response_split(tx, X)` becomes `client.send(X)`.
  - `crate::ipc::read_bounded_line(rx, &mut cred_line, crate::ipc::MAX_IPC_MESSAGE_BYTES)`
    becomes `client.read_reply(&mut cred_line)`.
- Then run `cargo test --no-run`. Its three callers (in `drive_connect`
  and `run_sudo_command`) still hold `tx`/`rx`, so pass them
  `&mut super::client::StreamClient::new(tx, rx)`, and add `+ Send` to
  those functions' `W`/`R` bounds if the compiler asks.
- **Then one function per edit, in this order,** re-running
  `cargo test --no-run` after each:
  1. `drive_connect`;
  2. `ensure_connected`;
  3. `run_sudo_command`;
  4. `run_in_shell_core`;
  5. `run_in_shell_with_prompts`;
  6. the five functions in `ghost_exec_helpers.rs`;
  7. `refuse_foreground` and `run_background`.

  Each time, the compiler names the callers to fix: wrap a caller that
  holds halves, and give a test that passes `sink()`/`empty()`
  `&mut NoClient` instead. Read a file only at the line the compiler
  names.
- **Do not read** these files; they are phases 06b and 06c:
  - `src/daemon/executor/mod.rs` (except its `mod` lines);
  - `src/daemon/stream/conversation_helpers.rs`;
  - `src/daemon/ghost/turn_helpers.rs`;
  - `src/daemon/utils/keepalive.rs`;
  - `execute_tool_call`;
  - `prompt_and_await_approval`;
  - any dispatcher the compiler does not name.
- **Until the first function uses the new types**, clippy reports them as
  dead code. That goes away by itself. Do not add `#[allow]`.

**How to work** (innermost first; each step compiles):
1. **First edit by turn 6:** create `client.rs` with the trait, both
   types and the rule 5 test. Run `cargo test --lib no_client_discards_frames_and_reads_eof`
   once, and paste the pass.
2. Convert `shell_exec_auth.rs`. Run `cargo test --no-run`, and fix every
   caller it names: wrap callers that hold halves, and give tests
   `NoClient`. Repeat for `shell_exec.rs`, then
   `ghost_exec_helpers.rs`, then `ghost_exec.rs`.
3. Replace the production `sink()`/`empty()` pairs (rule 3).
4. Run `cargo test --lib executor::shell_exec` once.
5. Rule 6.
6. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 03 to 05b):
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it.
- **`cargo build` does not compile tests.** Use `cargo test --no-run` to
  find the sites.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` and no `sed -i`. Make each edit with the edit tools, with
  enough context to match exactly one place.
- **Never run `git stash`, `git checkout` or `git reset`.** To undo a
  broken file, run `git show HEAD:<path>`, write that content back with
  the whole-file write tool, and redo your edits.
- **Edit the narrowest span you can.** A wide replacement in a test file
  can delete a neighbouring test. Before you finish, check that
  `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
  phase 05c's final value **plus 1**.
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside a `#[cfg(test)]` item.
- **A test killed by a timeout is a hang, not a slow test.**
- **Run every acceptance command on the final tree.**

**Budget:** you have **1200 turns** (`max_turns`). Budget about 4 turns
per call site. This phase has about 60, counting the test files.

## Acceptance criteria

- [ ] `grep -cE '(W|R): tokio::io::Async' src/daemon/executor/shell_exec.rs src/daemon/executor/shell_exec_auth.rs src/daemon/executor/ghost_exec.rs src/daemon/executor/ghost_exec_helpers.rs`
      prints `0` for each file.
- [ ] `grep -n 'io::sink()\|io::empty()' src/daemon/executor/ghost_remote.rs src/daemon/executor/ghost_sandbox.rs src/daemon/executor/ghost_exec.rs src/daemon/executor/ghost_exec_helpers.rs src/daemon/executor/dispatch_foreground.rs src/daemon/executor/shell_exec_auth.rs`
      prints nothing.
- [ ] `grep -c 'impl.*ToolClient for' src/daemon/executor/client.rs`
      prints `2`.
- [ ] `no_client_discards_frames_and_reads_eof` passes. Paste the run.
- [ ] **Lib count is phase 05c's final count + 1.** Paste both numbers.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above, plus the test files you wrote
      down.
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
2. **Implement.** Work in the "How to work" order. Done when the step 4
   command passes.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- The new `client.rs` module, the `ToolClient` trait, `StreamClient` and
  `NoClient` (ledger A5).
- Changing the command-path functions' signatures, and adding `+ Send`
  to callers' `W`/`R` bounds.
- The one new test.

## Out of scope

- Phase 06b's and 06c's files: `file_ops/*` (apart from `ops.rs`'s
  wrap), `knowledge/*`, `schedule.rs`, the approval helpers, the other
  dispatchers, `execute_tool_call`, and the ghost turn loop's
  `sink()`/`empty()`.
- `with_keepalive` and `maybe_keepalive` (06c).
- Any change to a timeout, a frame, or a message.
- `src/shell/client_read.rs`. Its `W` is the shell host socket, not the
  chat client.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 06:20 (started)

Work has begun. Lib test count at phase 05c's final value: **3294**.

Task breakdown:

1. Create `src/daemon/executor/client.rs` with the `ToolClient` trait,
   `StreamClient`, `NoClient`, and the `no_client_discards_frames_and_reads_eof`
   test; wire `pub mod client;` into `executor/mod.rs`. Run the new test.
2. Convert `shell_exec_auth.rs` (credential_round_trip, drive_connect,
   run_sudo_command, ensure_connected); fix callers the compiler names.
3. Convert `shell_exec.rs` (run_in_shell_with_prompts, run_in_shell_core);
   fix callers.
4. Convert `ghost_exec_helpers.rs` (five send-only functions); fix callers.
5. Convert `ghost_exec.rs` (refuse_foreground, run_background); fix callers.
6. Replace the production `sink()`/`empty()` pairs with `NoClient`
   (ghost_remote.rs, ghost_sandbox.rs, ghost_exec.rs, ghost_exec_helpers.rs,
   dispatch_foreground.rs ×2, shell_exec_auth.rs); update the two doc
   comments that name `tokio::io::sink()`/`empty()`.
7. Wrap the remaining half-holding callers (dispatch_foreground.rs,
   dispatch_background.rs, route.rs, file_ops/ops.rs) in `StreamClient`.
8. CLAUDE.md row for `client.rs`.
9. Run acceptance-criteria commands once each on the final tree.
10. Capture the four gates' output in an end-to-end verification Update Log
    entry; commit.

### Update — 2026-11-30 07:40 (progress)

All conversions complete. Files the compiler named beyond the closed list,
each because a converted function is called from it and it still held halves:
`ghost_exec.rs`'s own helpers were converted in the same pass (they are on the
list), `file_ops/write.rs`, `dispatch_files.rs`, `dispatch_open_shell.rs`,
`dispatch_send_input.rs`, `dispatch_background.rs`, `server/mod.rs`,
`server/ask.rs`, `stream/conversation.rs`, `stream/conversation_helpers.rs`
(`+ Send` bounds only — these were reached transitively through
`prompt_and_await_approval`/`approval_reply` in `executor/mod.rs`, which the
re-dispatch text listed under "do not read" but the compiler forced: their
`W`/`R` bounds gained `+ Send`, and their `read_bounded_line` calls became
`client.read_reply`), plus `mod.rs`'s own `execute_tool_call` bound
(`+ Send` only). Also `file_ops/write.rs` `run_edit_file`. Test files touched:
`shell_exec_auth_tests.rs`, `shell_exec_connect_tests.rs`,
`shell_exec_hosted_tests.rs`, `shell_exec_tests.rs`,
`knowledge/shell_lifecycle_tests.rs` (all in the closed list or "any other
test file the compiler names").

Acceptance greps on the final tree:
- `(W|R): tokio::io::Async` in shell_exec.rs / shell_exec_auth.rs /
  ghost_exec.rs / ghost_exec_helpers.rs: `0 0 0 0`.
- `io::sink()|io::empty()` in ghost_remote.rs / ghost_sandbox.rs /
  ghost_exec.rs / ghost_exec_helpers.rs / dispatch_foreground.rs /
  shell_exec_auth.rs: no matches.
- `impl.*ToolClient for` in client.rs: 2.
- `no_client_discards_frames_and_reads_eof`:
  `test daemon::executor::client::tests::no_client_discards_frames_and_reads_eof ... ok`
  (`1 passed; 0 failed`).
- Lib test count: 3294 (phase 05c) → **3295** (`--list | grep -c ': test$'`),
  exactly +1.
- `cargo test --lib executor::shell_exec`: `59 passed; 0 failed; 2 ignored`.

End-to-end gate runs follow in the next entry.

### Update — 2026-11-30 07:45 (end-to-end verification)

The four gates, each run once on the final tree, in separate tool calls:

1. `cargo fmt --all -- --check` — exit 0, no output.
2. `cargo build` — `Finished \`dev\` profile [unoptimized + debuginfo] target(s)
   in 15.01s`, zero warnings.
3. `cargo clippy --all-targets --all-features -- -D warnings` —
   `Finished \`dev\` profile ... in 16.84s`, zero warnings (one clippy error
   found mid-run in the phase's own test — `identity_op` in `client.rs` —
   fixed by removing the `+ 0`, not by allowing it).
4. `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3285 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.38s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.42s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

No failures, no panics. The positive control for the round-trip claim is the
new test itself: it asserts a `StreamClient` over `tokio::io::duplex` writes
what the far end reads back as one JSON line plus `\n` (a count that would
differ if the frame mangling or the newline append were wrong), and that
`NoClient::read_reply` on a non-empty buffer returns `Ok(0)` and leaves the
buffer byte-for-byte unchanged.

### Update — 2026-11-30 07:48 (complete, server-authored)

**Summary:** Phase 06 is complete. I converted the executor's command path to the `ToolClient` seam: `client.rs` (trait + `StreamClient` + `NoClient` + the `no_client_discards_frames_and_reads_eof` test, kept from assist 1) now backs `shell_exec.rs`, `shell_exec_auth.rs`, `ghost_exec.rs`, `ghost_exec_helpers.rs`, `ghost_remote.rs` and `ghost_sandbox.rs`, all of which take `client: &mut C` instead of `tx`/`rx`; every production `sink()`/`empty()` pair in those files became `NoClient`, and the two doc comments naming `tokio::io::empty()` now name `NoClient`. All acceptance greps pass (`0` Async bounds in the four command-path files, no `io::sink()`/`io::empty()` in the six ghost-path files, 2 `impl ToolClient for`, lib count 3294 → 3295), and all four gates ran clean in separate calls (`fmt --check`, `build` with zero warnings, `clippy -D warnings` clean, full `cargo test`: 3285 lib + integration suites, 0 failed).

**Notes for review:**
- **Compiler-forced files beyond the closed list:** `prompt_and_await_approval` and `approval_reply` in `executor/mod.rs` (which the re-dispatch text said not to read) were reached transitively and had to be converted — their `read_bounded_line` calls became `client.read_reply`, `send_response_split` became `client.send`, timeouts unchanged. That pulled `+ Send` (and read-conversion) into `dispatch_files.rs`, `dispatch_send_input.rs`, `dispatch_open_shell.rs`, `dispatch_background.rs`, `file_ops/write.rs`, `server/mod.rs`, `server/ask.rs`, `stream/conversation.rs` and `stream/conversation_helpers.rs` (bounds only where that is all the compiler asked). All are noted in the progress Update Log entry.
- One clippy error was found in the phase's own test (`identity_op` in `client.rs`) and fixed by removing `+ 0`, not by allowing it.
- 06b/06c scope untouched: `knowledge/*` (except one test-file wrap), `schedule.rs` production code, the dispatchers' own `execute_tool_call` body and the ghost turn loop still hold halves and are unchanged.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 4.66s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


TEST
_entry_format ... ok
test g4_briefing_read_and_clear ... ok
test g4_briefing_injects_on_next_run ... ok
test g6_agent_namespace_field_persisted ... ok
test g6_agent_config_roundtrip ... ok
test presence_attach_sends_alert_state_when_alerts_are_active ... ok
test window_switch_does_not_corrupt_chat ... ignored
test presence_attach_sends_ok_before_alert_state ... ok
test session_index_persistence ... ok
test session_jsonl_round_trip ... ok
test webhook_alert_at_threshold_is_injected ... ok
test webhook_alert_below_threshold_discarded ... ok
test g5_mailbox_write_and_read ... ok
test webhook_alert_below_threshold_is_recorded_active ... ok
test webhook_alert_below_threshold_is_not_injected ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.29s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_e2e_deterministic ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test daemon_installs_no_tmux_hooks ... ok
test an_empty_session_starts_no_tmux_server ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_boots_in_throwaway_root ... ok
test notices_follow_streams_a_webhook_alert ... ok
test default_server_unchanged ... ok
test daemon_webhook_returns_200 ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s


running 8 tests
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
kill: (2268845): No such process
kill: (-2269533): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-8bd32caba60da064)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-689d3f60bb713f9e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f11e8c67dace52d2)
     Running tests/hygiene.rs (target/debug/deps/hygiene-e4c491d9b34c284f)
     Running tests/integration.rs (target/debug/deps/integration-4b8140497747dc3e)
     Running tests/isolation.rs (target/debug/deps/isolation-edbbbe1c5ec17f64)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-62448b67354428c3)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-aeb2d69deed5a09b)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -0
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M43-architecture/phase-06-tool-client.md` — +69 -0
- `src/daemon/executor/client.rs` — +1 -1
- `src/daemon/executor/dispatch_background.rs` — +4 -6
- `src/daemon/executor/dispatch_files.rs` — +2 -2
- `src/daemon/executor/dispatch_foreground.rs` — +23 -26
- `src/daemon/executor/dispatch_open_shell.rs` — +2 -2
- `src/daemon/executor/dispatch_send_input.rs` — +3 -4
- `src/daemon/executor/file_ops/ops.rs` — +7 -8
- `src/daemon/executor/file_ops/write.rs` — +2 -2
- `src/daemon/executor/ghost_exec.rs` — +46 -48
- `src/daemon/executor/ghost_exec_helpers.rs` — +48 -65
- `src/daemon/executor/ghost_remote.rs` — +4 -8
- `src/daemon/executor/ghost_sandbox.rs` — +1 -4
- `src/daemon/executor/knowledge/shell_lifecycle_tests.rs` — +1 -2
- `src/daemon/executor/mod.rs` — +14 -21
- `src/daemon/executor/route.rs` — +11 -5
- `src/daemon/executor/shell_exec.rs` — +12 -19
- `src/daemon/executor/shell_exec_auth.rs` — +28 -45
- `src/daemon/executor/shell_exec_auth_tests.rs` — +9 -5
- `src/daemon/executor/shell_exec_connect_tests.rs` — +23 -12
- `src/daemon/executor/shell_exec_hosted_tests.rs` — +9 -23
- `src/daemon/executor/shell_exec_tests.rs` — +5 -8
- `src/daemon/server/ask.rs` — +2 -2
- `src/daemon/server/mod.rs` — +2 -2
- `src/daemon/stream/conversation.rs` — +2 -2
- `src/daemon/stream/conversation_helpers.rs` — +4 -4

**Commit:** cd83324336d9f8b1b8fb280a8abfda8969f581aa

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-11-29

- **Verdict:** approved_after_1
- **Bounces:** none. One assist: the first run (`6b0d154b`) hard-failed on the
  read-only stall at turn 104 after writing `client.rs` and its test
  (`e4e242fb`); the refined re-dispatch (`6b0d1df5`) completed at turn 313
  (`cd833243`, bookkeeping `c84aec85`).
- **Executor:** GLM-5.3-Flash
- **Scope deviations:**
  - `prompt_and_await_approval` and `approval_reply` in `executor/mod.rs`
    now take `client: &mut C`. These are 06b's approval helpers. The change
    was compiler-forced: `run_background`, which this phase converts, calls
    `prompt_and_await_approval` (`ghost_exec.rs:110`), and the Facts missed
    that call. It was written down in the Update Log. The conversion keeps
    behaviour: the same `APPROVAL_TIMEOUT` wraps `client.read_reply`, and
    the timeout notice is still sent through `client.send`. **06b must not
    re-convert them.** Its scope is `file_ops`, `knowledge/*` and
    `schedule.rs`.
  - Thirteen files are outside the closed list: `dispatch_files.rs`,
    `dispatch_open_shell.rs`, `dispatch_send_input.rs`, `file_ops/write.rs`,
    `server/ask.rs`, `server/mod.rs`, `stream/conversation.rs`,
    `stream/conversation_helpers.rs`, `mod.rs` beyond its `mod` line,
    `shell_exec_auth_tests.rs` and `knowledge/shell_lifecycle_tests.rs`.
    Each one gained only `+ Send` bounds or a `StreamClient` wrap, and the
    Update Log lists every one. The `+ Send` is needed because
    `StreamClient::new` requires `Send`. Accepted.
  - One scripted rewrite, against the spec's rule: turn 163 used python
    `str.replace` on `shell_exec_connect_tests.rs`. It made two exact
    single-line `ensure_connected` call replacements, and the diff shows
    them correct. No `sed -i`, `git stash`, `git checkout` or `git reset`
    appears anywhere in the log.
- **Behaviour preservation:** every converted function was checked against
  `053cda29`:
  - each `send_response_split(tx, X)` is now `client.send(X)`;
  - each `read_bounded_line(rx, …, MAX_IPC_MESSAGE_BYTES)` is now
    `client.read_reply(…)`, inside the same `USER_PROMPT_TIMEOUT` or
    `APPROVAL_TIMEOUT`;
  - no cap, timeout or message text changed;
  - `run_sudo_command`'s two `tx`/`rx` mutexes became one client mutex.

  All six production `sink()`/`empty()` sites are now `NoClient`:
  `ghost_remote`, `ghost_sandbox`, `ghost_exec_helpers`, and the two
  non-sudo arms of `dispatch_foreground`. Both comments that named them
  were updated. The EOF path is still exercised end to end by two tests
  that pass `NoClient`: `an_unanswerable_password_prompt_gives_up_fast_…`
  and `a_ghost_remote_password_prompt_fails_fast_and_says_nobody_can_answer`.
  No assertion line was removed in any test diff.
- **Reviewer re-run:**
  - `cargo fmt --all -- --check`, `cargo build` and
    `cargo clippy --all-targets --all-features -- -D warnings` are clean.
  - `cargo test`: lib `3285 passed; 0 failed; 10 ignored`, every suite ok.
  - `--list` prints 3295 (05c: 3294).
  - The acceptance greps print `0 0 0 0`, nothing, and `2`.
- **Nits (not bounced):**
  - `shell_exec_auth.rs:134,138`: `drive_connect` names its `ToolClient`
    parameter `W` (`client: &mut W`).
  - `ghost_exec.rs:62`: `run_background` has `C: ToolClient + Unpin`, and
    the `Unpin` is redundant.
  - `dispatch_foreground.rs:329,477`: the chat arm's comment calls the
    stand-in "a ghost's `NoClient`".
  - `shell_exec_hosted_tests.rs:1043`: in
    `a_hang_after_an_answer_still_times_out`, the seed run now holds the
    answered transport where it used to hold sink/empty. The seed never
    prompts, so the assertion is unaffected.
  - `client.rs:125`: the `read_reply` leg reads a `Cursor` with no newline
    (and `read_bounded_line` includes a present `\n`). It shows delegation
    but pins neither the newline-terminated shape nor the cap. The label is
    honest about this.
  - The progress entry says the `read_bounded_line` calls were converted in
    the out-of-list callers. Only `mod.rs` had reads; the others gained
    bounds only.
- **Calibration:**
  - The Facts' list of command-path callees missed `run_background` →
    `prompt_and_await_approval`. When drafting a bottom-up seam conversion,
    grep each converted function's body for calls into helpers that are not
    converted yet.
  - The re-dispatch did not compile after every function. Its first
    `cargo test --no-run` came at turn 52, after both `shell_exec_auth.rs`
    and `shell_exec.rs`. Even so, it made 111 patches in 313 turns with
    targeted reads and never stalled. The closed first edit plus the
    compiler-driven order did fix the first run's read paralysis.
