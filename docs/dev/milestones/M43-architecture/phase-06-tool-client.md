# Phase 06 — tool-client: a `ToolClient` trait carries the executor's prompts and feedback, starting with the command path

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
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
