# Phase 10 — presence-queue: a chat client's push queue is bounded, and a full one drops

**Milestone:** M42 — Performance & concurrency
**Status:** in-progress
**Drafted:** 2026-11-29
**Depends on:** phase 09c (done)
**Estimated diff:** about +70 lines (≈20 production)
**Tags:** language=rust, kind=performance, size=xs

## Goal

This phase covers part of ledger row P11: the unbounded presence mpsc.

Each live chat client's presence connection holds
`PresenceConnection { push: UnboundedSender<String> }`
(`src/daemon/session/presence.rs:18`). The attach handler
(`src/daemon/server/chat_presence.rs:72`) creates it with
`unbounded_channel()` and drains it in its hold loop (`:166`).

If a client stops reading (a suspended terminal, or a stuck pipe), every
broadcast frame queues there with no limit. The struct's doc comment
already promises otherwise: "a full or closed per-connection queue drops
that push for that client".

After this phase:
- the queue is a bounded `mpsc::channel(PRESENCE_QUEUE)`;
- the two send sites use `try_send`;
- a full queue drops the push, logs it, and leaves the other clients
  unaffected.

**Also recorded here (no code change):** P11's "dead bus subscribers
never pruned" already holds on the current tree. `Bus::publish`
(`src/bus/mod.rs:~299`) removes a queued subscriber whose receiver is
closed, and the tests `bus_closed_subscriber_is_removed` and
`bus_removing_a_closed_subscriber_keeps_inline_order` cover it.

**P11's three shell-host items are rejected, not scheduled** (architect,
2026-11-29, for the PE to confirm at the close). None of them is a
production leak:
- **The `Arc<PtyBackend>` pump cycle** (`shell/backend.rs:~145`).
  Production builds a `PtyBackend` only inside the detached `shell-host`
  process (`shell/launch.rs:94`), one per process. That process exits
  with its shell, which frees the cycle. Every other
  `PtyBackend::spawn` call is in a test module.
- **"A permanent reaper thread per shell"** (`launch.rs:247`). It is
  one blocking `child.wait()` per live shell-host child, and it ends
  when that child exits. The per-owner shell caps bound the count.
- **The sleep under the shell mutex** (`shell/pty.rs:~441`). It is a
  settle loop of at most 3 × 20 ms. It runs only when a pause finds no
  tracked job, and only inside that one shell's host process.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **The two send sites** both read
  `if conn.push.send(line.clone()).is_ok() { pushed += 1; } else { log::debug!("chat presence push dropped: connection closed"); }`:
  - `presence_broadcast_frame_in(map, frame) -> usize`
    (`presence.rs:~158`), which every broadcast goes through;
  - the per-session push in `src/daemon/counters.rs:~104`.
- **`presence_unregister` (`presence.rs:64`)** matches connections with
  `c.push.same_channel(&conn.push)`. `tokio::sync::mpsc::Sender` has
  `same_channel` too.
- **The hold loop's `push_rx.recv()`** has the same signature on a
  bounded `Receiver`.
- **Test-only construction sites** pass an `unbounded_channel()` sender
  into `PresenceConnection { push: … }`:
  - `presence.rs:25` (`test_conn`);
  - `chat_presence.rs`'s tests at about 512–518, 853, 947, 998, 1092,
    1151, 1187 and 1235;
  - `counters.rs:308–313`;
  - `src/webhook/process.rs:900`;
  - `src/daemon/executor/knowledge/shell_lifecycle_tests.rs:1112`.

  Each becomes `tokio::sync::mpsc::channel(PRESENCE_QUEUE)`. That is the
  **only** edit allowed in an existing test. Where a test calls
  `.send(x)` on such a sender itself, use `.try_send(x)`.
- **`presence.rs` has no test module**, only a `#[cfg(test)] impl` at
  line 22. Add `#[cfg(test)] mod tests` at the end of the file. It is
  199 lines long, well under the caps.

## Required behaviour

1. **The constant.** Add `pub const PRESENCE_QUEUE: usize = 256;` to
   `presence.rs`, with a one-line doc comment: frames queued per client
   before pushes drop.
2. **The field.** It becomes
   `pub push: tokio::sync::mpsc::Sender<String>`. The attach handler
   creates it with `tokio::sync::mpsc::channel::<String>(PRESENCE_QUEUE)`.
3. **The two send sites** use `conn.push.try_send(line.clone())`:
   - `Ok` counts the push;
   - `Err(TrySendError::Full(_))` logs at `warn`, naming the queue size:
     `"chat presence push dropped: connection queue full ({PRESENCE_QUEUE} frames)"`;
   - `Err(TrySendError::Closed(_))` keeps today's `debug` line.

   A full or closed queue never blocks and never affects the other
   connections.
4. **Everything else is unchanged:** the return counts, the registry,
   and the hold loop's write path.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/daemon/session/presence.rs`: the constant, the field, the send
  site, `test_conn` and the new test module.
- `src/daemon/server/chat_presence.rs`: the attach handler's channel and
  the tests' constructors.
- `src/daemon/counters.rs`: the send site and the tests' constructors.
- `src/webhook/process.rs` and
  `src/daemon/executor/knowledge/shell_lifecycle_tests.rs`: the tests'
  constructors only.
- `src/daemon/session.rs` or `src/daemon/session/mod.rs`, only if
  `PRESENCE_QUEUE` needs a re-export.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New test** in `presence.rs`'s new test module:
`a_full_presence_queue_drops_instead_of_growing`. This is the red test.
1. Build a `Mutex<HashMap<String, Vec<PresenceConnection>>>` holding one
   connection, with its receiver kept and never read.
2. Call `presence_broadcast_frame_in(&map, &Response::Ok)`
   `PRESENCE_QUEUE + 5` times, and sum the returned counts.
3. Assert that the sum equals `PRESENCE_QUEUE`.

On the unbounded channel the sum is `PRESENCE_QUEUE + 5`.

**How to work:**
1. **First edit by turn 5.** Add `PRESENCE_QUEUE` and the test module.
   Keep the test's connection on `unbounded_channel()` for now, because
   the field type has not changed yet.
2. Run `cargo test --lib a_full_presence_queue` once. Record in the
   Update Log the sum assertion's `left: 261` / `right: 256`. Any other
   failure is a test bug: fix it first.
3. Change the field type, the attach handler and the two send sites
   (rules 2–3). Switch the test and every listed test constructor to
   `channel(PRESENCE_QUEUE)`. Run `cargo build`, then
   `cargo test --lib presence`, `cargo test --lib counters` and
   `cargo test --lib webhook`.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–09c):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** Never re-run
  an unchanged test hoping for a different result.
- **Paste a red result only from a run you made**, at the step that
  makes it.
- The post-write lint hook can delete an import that only tests use. Put
  a test-only `use` inside the `#[cfg(test)]` item.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 100.

## Acceptance criteria

- [ ] The Update Log records the red result (`left: 261` /
      `right: 256`) from the step 2 run.
- [ ] `a_full_presence_queue_drops_instead_of_growing` passes, and so
      does every existing test. Existing tests change only their channel
      constructor (and `send` → `try_send` on such a sender).
- [ ] `grep -rn 'UnboundedSender<String>' src/daemon/session/presence.rs`
      prints nothing.
- [ ] `grep -n 'unbounded_channel' src/daemon/server/chat_presence.rs`
      prints nothing.
- [ ] `grep -c 'try_send' src/daemon/session/presence.rs src/daemon/counters.rs`
      prints at least `1` for each file.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 1. The
      baseline is phase 09c's final lib count, as recorded in its doc.
      Paste it.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure. If
      the only failure is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order, recording the red
   result at step 2. Done when the step 3 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- `PRESENCE_QUEUE`, the bounded channel, `try_send`, and the mechanical
  constructor edits in the listed tests.

## Out of scope

- The client-side presence channel (`src/cli/commands/chat_presence.rs`).
- The other unbounded channels: the AI event streams, `cli/attach.rs`
  and `top`.
- P11's shell-host items, which are rejected above.

## Update Log

<!-- entries appended below this line -->
### Update — 2026-11-29 (started)

Work has begun on phase 10 (presence-queue).

Task breakdown:
1. Add `PRESENCE_QUEUE = 256` and the new test module to `src/daemon/session/presence.rs`, with `a_full_presence_queue_drops_instead_of_growing` still on `unbounded_channel()` (red test).
2. Run `cargo test --lib a_full_presence_queue` once; record the `left: 261` / `right: 256` red result.
3. Change the field to `tokio::sync::mpsc::Sender<String>`, the attach handler to `channel::<String>(PRESENCE_QUEUE)`, and both send sites to `try_send` with `Full` → `warn` (naming the queue size) and `Closed` → today's `debug`.
4. Switch `test_conn` and every listed test constructor to `channel(PRESENCE_QUEUE)` (and `send` → `try_send` where a test sends on such a sender itself): `chat_presence.rs` (~512–518, 853, 947, 998, 1092, 1151, 1187, 1235), `counters.rs` (308–313), `src/webhook/process.rs:900`, `shell_lifecycle_tests.rs:1112`.
5. Run `cargo build`, then `cargo test --lib presence`, `--lib counters`, `--lib webhook`.
6. Verify the acceptance-criteria greps and the lib count against phase 09c's baseline; run the four gates on the final tree, each once with `timeout_secs: 600`.
7. Paste gate + verification evidence into a new Update Log entry, `cargo fmt --all`, commit.
### Update — 2026-11-29 (red result, spec step 2)

`cargo test --lib a_full_presence_queue` on the still-unbounded field:

```
thread 'daemon::session::presence::tests::a_full_presence_queue_drops_instead_of_growing' panicked at src/daemon/session/presence.rs:223:9:
assertion `left == right` failed: the unbounded queue accepts every frame; the bounded one drops past PRESENCE_QUEUE
  left: 261
 right: 256
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3298 filtered out
```

Exactly the predicted `left: 261` / `right: 256` — the unbounded queue accepted all `PRESENCE_QUEUE + 5` frames. Proceeding to the bounded field, the attach handler, and the two `try_send` sites.
### Update — 2026-11-29 (end-to-end verification)

All four gates run once each, in separate tool calls, on the final tree:

- `cargo fmt --all -- --check` — clean (no output, exit 0).
- `cargo build` — `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 0.17s`, exit 0.
- `cargo clippy --all-targets --all-features -- -D warnings` — `Finished \`dev\` profile ... in 15.54s`, exit 0, no warnings.
- `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3289 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 137.20s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.40s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.37s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Behaviour preserved:** lib count 3289 = phase 09c's final 3288 (recorded in `phase-09c-memory-tools.md`: `test result: ok. 3288 passed; ...`) plus 1 (`a_full_presence_queue_drops_instead_of_growing`).

**Acceptance greps:**
- `grep -rn 'UnboundedSender<String>' src/daemon/session/presence.rs` → no matches (exit 1).
- `grep -n 'unbounded_channel' src/daemon/server/chat_presence.rs` → no matches (exit 1).
- `grep -c 'try_send' src/daemon/session/presence.rs src/daemon/counters.rs` → `presence.rs:1`, `counters.rs:1` (at least 1 each).

**Closed file list:** `git diff --stat 1f75aa66 -- '*.rs'` names exactly `src/daemon/counters.rs`, `src/daemon/executor/knowledge/shell_lifecycle_tests.rs`, `src/daemon/server/chat_presence.rs`, `src/daemon/session/presence.rs`, `src/webhook/process.rs` (72 insertions, 29 deletions across the five) — all on the list. No `unwrap()`/`expect()`/`panic!`/`#[allow]` added to production code (the only `unwrap()` in `presence.rs` is the test's `map.lock().unwrap()`). No re-export was needed: `chat_presence.rs` and `counters.rs` import `PRESENCE_QUEUE` from `crate::daemon::session` directly, so `src/daemon/session.rs`/`mod.rs` is untouched.
