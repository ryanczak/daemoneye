# Phase 10 — presence-queue: a chat client's push queue is bounded, and a full one drops

**Milestone:** M42 — Performance & concurrency
**Status:** done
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

- [x] The Update Log records the red result (`left: 261` /
      `right: 256`) from the step 2 run.
- [x] `a_full_presence_queue_drops_instead_of_growing` passes, and so
      does every existing test. Existing tests change only their channel
      constructor (and `send` → `try_send` on such a sender).
- [x] `grep -rn 'UnboundedSender<String>' src/daemon/session/presence.rs`
      prints nothing.
- [x] `grep -n 'unbounded_channel' src/daemon/server/chat_presence.rs`
      prints nothing.
- [x] `grep -c 'try_send' src/daemon/session/presence.rs src/daemon/counters.rs`
      prints at least `1` for each file.
- [x] **Behaviour preserved.** The lib count is the baseline plus 1. The
      baseline is phase 09c's final lib count, as recorded in its doc.
      Paste it.
- [x] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [x] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [x] **All four gates pass.** Run each once, in four separate tool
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
- [x] **Paste only runs you made.** Every pasted output must match a real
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

### Update — 2026-11-29 21:08 (complete, server-authored)

**Summary:** Phase 10 (presence-queue) is implemented and committed (`f5267f41`). `PresenceConnection.push` is now a bounded `tokio::sync::mpsc::Sender<String>` created with `mpsc::channel::<String>(PRESENCE_QUEUE)` (`pub const PRESENCE_QUEUE: usize = 256`, doc-commented, in `presence.rs`); both send sites (`presence_broadcast_frame_in` and the per-session push in `counters.rs`) use `try_send`, logging `Full` at `warn` with the queue size in the message and `Closed` at the existing `debug` line, so a stuck client drops only its own pushes. The red test `a_full_presence_queue_drops_instead_of_growing` was added in a new `#[cfg(test)] mod tests` in `presence.rs` and was run on the still-unbounded field first, failing with exactly the predicted `left: 261` / `right: 256` (recorded in the Update Log); it now passes, and every listed test constructor was mechanically switched to `channel(PRESENCE_QUEUE)`.

**Notes for review:**
- **End-to-end verification:** all four gates ran once each in separate tool calls on the final tree — `fmt --check` clean, `build` clean, `clippy -D warnings` clean, `cargo test` green everywhere: lib `test result: ok. 3289 passed; 0 failed; 10 ignored` = phase 09c's recorded 3288 baseline + 1. Evidence and all acceptance greps are pasted in the "(end-to-end verification)" Update Log entry.
- **Greps:** no `UnboundedSender<String>` remains in `presence.rs`, no `unbounded_channel` in `chat_presence.rs`, `try_send` present in both send-site files.
- **No re-export needed:** `chat_presence.rs` and `counters.rs` import `PRESENCE_QUEUE` from `crate::daemon::session` directly, so `session.rs`/`session/mod.rs` is untouched (the closed file list holds — `git diff --stat` vs the drafting commit names only the five listed `.rs` files plus docs).
- One mechanical note: `webhook/process.rs:404`'s `unbounded_channel::<AiEvent>()` is the AI event stream, out of scope, left as-is. No status was flipped to `review` and no `(complete)` entry was written, per the contract.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


TEST
_entry_format ... ok
test g4_briefing_injects_on_next_run ... ok
test g4_briefing_read_and_clear ... ok
test g6_agent_namespace_field_persisted ... ok
test g6_agent_config_roundtrip ... ok
test presence_attach_sends_alert_state_when_alerts_are_active ... ok
test window_switch_does_not_corrupt_chat ... ignored
test presence_attach_sends_ok_before_alert_state ... ok
test session_index_persistence ... ok
test session_jsonl_round_trip ... ok
test g5_mailbox_write_and_read ... ok
test webhook_alert_at_threshold_is_injected ... ok
test webhook_alert_below_threshold_discarded ... ok
test webhook_alert_below_threshold_is_not_injected ... ok
test webhook_alert_below_threshold_is_recorded_active ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.26s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_e2e_deterministic ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test config_contains_webhook_and_stub_url ... ok
test an_empty_session_starts_no_tmux_server ... ok
test daemon_boots_in_throwaway_root ... ok
test default_server_unchanged ... ok
test daemon_installs_no_tmux_hooks ... ok
test notices_follow_streams_a_webhook_alert ... ok
test daemon_start_replays_active_alerts ... ok
test daemon_webhook_returns_200 ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.74s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.16s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-e787dc9e2bf6c450)
kill: (1239376): No such process
kill: (-1240054): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-c6617894852cdd28)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-2e46d34d692b7d7b)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3600ce00cb183bc1)
     Running tests/hygiene.rs (target/debug/deps/hygiene-8f2fcc77c1eabbd1)
     Running tests/integration.rs (target/debug/deps/integration-7d0ebdf350cd1dd2)
     Running tests/isolation.rs (target/debug/deps/isolation-dbcd5540580c17c8)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-fd40c8d9321d12d7)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-9caa89c71c33c88f)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M42-performance/README.md` — +1 -1
- `docs/dev/milestones/M42-performance/phase-10-presence-queue.md` — +57 -1
- `src/daemon/counters.rs` — +14 -7
- `src/daemon/executor/knowledge/shell_lifecycle_tests.rs` — +1 -1
- `src/daemon/server/chat_presence.rs` — +14 -14
- `src/daemon/session/presence.rs` — +41 -6
- `src/webhook/process.rs` — +2 -1

**Commit:** f5267f41a7939f63ab407996d13c7a0631196680

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-11-29

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (83 turns)
- **Scope deviations:** none. `git diff --stat 1f75aa66..HEAD` names only the
  five listed `.rs` files plus this doc, the milestone README and `NEXT.md`;
  no re-export was needed.
- **Calibration:** none.

Reviewer checks, all run on the final tree:
- Gates: `cargo fmt --all -- --check` exit 0; `cargo build` exit 0;
  `cargo clippy --all-targets --all-features -- -D warnings` exit 0;
  `cargo test`: lib `3289 passed; 0 failed; 10 ignored` (09c's 3288 + 1),
  others 2, 6, 19, 16, 45, 13, 8, 8, 0, all green.
- Red result: the turn-20 tool result in the session log shows `left: 261` /
  `right: 256`. Reproduced by splicing unbounded semantics: the four other files
  restored to their `1f75aa66` content, and in `presence.rs` the field put back
  to `UnboundedSender<String>`, the send site put back to `.send(`, and
  `test_conn` and the test's connection put back to `unbounded_channel()`.
  `cargo test --lib a_full_presence_queue` then failed with `left: 261` /
  `right: 256` (`3298 filtered out`). After the restore, `git diff` was empty.
- Behaviour: the field is `tokio::sync::mpsc::Sender<String>`. The attach
  handler uses `channel::<String>(PRESENCE_QUEUE)`, and `PRESENCE_QUEUE = 256`
  has a doc comment. Both send sites are `try_send`: Full goes to `warn` naming
  the size, and Closed keeps the `debug` line. The counts are unchanged.
  `presence_unregister`'s `same_channel` and the hold loop's
  `push_rx.recv()` are unchanged.
- Existing tests: every hunk only swaps `unbounded_channel()` for
  `channel(PRESENCE_QUEUE)`, or adds the import. No test needed
  `send` → `try_send`.
- Greps: `UnboundedSender<String>` in presence.rs and `unbounded_channel` in
  chat_presence.rs print nothing. `try_send` counts 1 in each of presence.rs
  and counters.rs. The only added `unwrap()` is in the new test. The
  hygiene gate gives 16 passed, and the allowlist is unchanged.
- Bus pruning holds: `Bus::publish`'s `TrySendError::Closed` arm pushes
  the index to `removed`, and `subs.remove(i)` runs in reverse.
  `bus_closed_subscriber_is_removed` and
  `bus_removing_a_closed_subscriber_keeps_inline_order` both pass.
- Nit, not bounced: the new test module repeats `use crate::ipc::Response;`,
  which `super::*` already brings in.
