# Phase 05 — lock-scope-rest: no disk I/O under the session, dedup or shell locks

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 04 (done)
**Estimated diff:** about +150 lines (≈60 production)
**Tags:** language=rust, kind=concurrency, size=s

## Goal

Ledger row P4, the rest after phase 04's bus half. Three global locks are
held across disk I/O today, and every IPC handler that touches the same
map waits behind them:

1. **`attach_brief_for`** (`src/daemon/server/chat_presence.rs`) holds
   the `SessionStore` (`with_sessions`) while `build_catchup_brief`
   (`src/daemon/server/catchup.rs`) scans the notice journal on disk.
2. **`is_duplicate`** (`src/webhook/process.rs`) holds the webhook dedup
   map's lock while it calls `log_event("webhook_discarded", …)`, a
   file append.
3. **`reap_exited`** (`src/shell/registry.rs`) holds the `ShellRegistry`
   (`with_shells`) while it probes every record's host with
   `host_is_alive`, an `open` plus `flock` on each lock file.

After this phase, each lock is held only to read or change its map, and
the I/O runs after the guard is released.

**`spend::LEDGER` is rejected for this phase (architect, 2026-11-29).**
The milestone README's phase row lists it, but:
- `record_under_lock` holds the ledger across the `ai_cost` line write
  **by design**. The seed, the write and the add must be atomic with
  respect to a `spent_today()` gate read, or a cost is counted twice
  (bug-05-1) or lost (bug-06-1).
- The lock is private to `spend.rs`, and no other lock is taken under
  it.
- The only I/O under it is one appended line per model call, plus a scan
  of today's dated event-log segments once per local day.

No change is made. The ledger row records the rejection at the close.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`attach_brief_for`.** Inside one `with_sessions` closure it reads
  `last_detach` / `detach_time_utc`, calls `build_catchup_brief` and
  clears `last_detach`, `detach_time_utc` and `messages_at_detach`. Its
  doc comment says the state is cleared whether or not a brief was
  produced, and that a session with no entry yields no brief. Keep both.
  It is the only production caller of `build_catchup_brief`.
- **`sessions_lock_held()`** (`src/daemon/session.rs`, added in phase 04)
  is true while this thread is inside `with_sessions`.
- **The attach tests** (`chat_presence.rs`'s test module) call
  `attach_brief_for` with a backdated detach and assert on the brief.
  Among them are `attach_brief_includes_an_alert_injected_while_away`,
  `catchup_brief_reaches_a_session_that_is_not_resident` and
  `catchup_brief_names_an_alert_posted_after_the_chat_left`. Nothing in
  `catchup.rs`'s own tests calls it inside `with_sessions`.
- **`is_duplicate`** takes `dedup: &Mutex<HashMap<String, (AlertStatus, u64)>>`.
  Its duplicate branch logs at debug, calls `log_event` and returns
  `true`, all with the guard alive. Its tests are
  `a_resolve_inside_the_window_is_not_a_duplicate`,
  `a_refire_after_a_resolve_is_not_a_duplicate` and
  `a_repeated_status_inside_the_window_is_a_duplicate`.
- **`reap_exited(reg, retention_secs, now_unix)`.** Inside one
  `with_shells` closure, for each record it:
  - probes `host_is_alive(&launch::lock_path(key))`;
  - clears `exited_unix` on a live host, stamps it on a newly dead host,
    and collects a reap when the stamp is `retention_secs` old;
  - removes the reaped ids.

  Its tests are in `src/shell/registry_tests.rs` (`registry_reap_*`).
  `with_shells` is the only `ShellRegistry` lock site, and the test
  module is a child module, so it can reach `reg.0`.

## Required behaviour

1. **The catch-up brief builds outside the `SessionStore`.**
   - `build_catchup_brief` starts with
     `debug_assert!(!crate::daemon::session::sessions_lock_held(), "…")`.
     The message must contain "build_catchup_brief under the
     SessionStore".
   - `attach_brief_for` takes `last_detach` and `detach_time_utc` and
     clears all three fields inside the closure. It returns what it took,
     then calls `build_catchup_brief` after the closure.
   - Behaviour is otherwise unchanged:
     - the same brief text;
     - state cleared whether or not a brief came out;
     - no entry means no brief.
2. **The dedup lock is released before `log_event`.**
   - The locked part of `is_duplicate` only reads and updates the map. It
     decides "duplicate" or "not duplicate" and drops the guard.
   - The `log::debug!` and the `webhook_discarded` `log_event` then run
     with no guard held.
   - The function's signature and its return values do not change.
3. **`reap_exited` probes outside the `ShellRegistry`.**
   - Add `pub(crate) fn reap_exited_with(reg, retention_secs, now_unix,
     probe: impl Fn(&Path) -> bool) -> Vec<ShellId>`.
   - `reap_exited` becomes `reap_exited_with(…, host_is_alive)`.
   - In `reap_exited_with`:
     1. one `with_shells` collects each record's key;
     2. the probes run with no lock held;
     3. a second `with_shells` applies the outcomes: clear, stamp, reap
        and remove. It skips any key that is no longer in the map.
   - The outcomes, the sort and the `log::info!` line are unchanged.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/daemon/server/chat_presence.rs`: `attach_brief_for`, plus its
  test module if a test needs an edit. Log it if so.
- `src/daemon/server/catchup.rs`: the `debug_assert!` only.
- `src/webhook/process.rs`: `is_duplicate` only.
- `src/shell/registry.rs` and `src/shell/registry_tests.rs`.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests:**
- `src/shell/registry_tests.rs`:
  `registry_reap_probes_with_the_registry_unlocked`.
  1. Insert two records.
  2. Call `reap_exited_with` with a probe that records
     `reg.0.try_lock().is_ok()` into a `Vec<bool>` and returns `false`.
  3. Assert that the `Vec` is `[true, true]`.

  On the shape where the probes run inside `with_shells`, it gets
  `[false, false]`.
- **The attach tests are the measurement for rule 1.** With the
  `debug_assert!` added and `attach_brief_for` unchanged, they panic with
  the rule-1 message. No new attach test is needed.

**How to work:**
1. **First edit by turn 5:** add the `debug_assert!` to
   `build_catchup_brief`. Run
   `cargo test --lib daemon::server::chat_presence` once, and record in
   the Update Log which attach tests panic with the rule-1 message. Then
   change `attach_brief_for` (rule 1) and re-run until it passes.
2. Add `reap_exited_with`, keeping the probes inside the closure for now.
   Add the new registry test, run `cargo test --lib shell::registry`
   once, and record the `[false, false]` failure. Then move the probes
   out (rule 3) and re-run until it passes.
3. Change `is_duplicate` (rule 2). Run `cargo test --lib webhook::`.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02 and 04):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** A red result
  must show the message this doc names. Anything else is a test bug: fix
  the test before you change production code. Do not re-run it unchanged.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 150.

## Acceptance criteria

- [ ] The Update Log records both red results from "How to work", each
      with the failure message this doc names.
- [ ] `registry_reap_probes_with_the_registry_unlocked` passes, and so do
      every `registry_reap_*` test and every attach test.
- [ ] `grep -n 'build_catchup_brief' src/daemon/server/chat_presence.rs`
      prints no line that sits inside a `with_sessions(` closure. Paste
      the `attach_brief_for` body.
- [ ] In `is_duplicate`, the line that calls `log_event` comes after the
      dedup guard's scope ends. Paste the function.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 1. The
      baseline is 3268, after phase 04. Paste it.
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
2. **Implement.** Work in the "How to work" order, recording both red
   results. Done when the three named `cargo test --lib` filters pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Restructuring the three functions, and adding `reap_exited_with`.

## Out of scope

- `spend::LEDGER` (rejected above).
- `shell_for_owner` and the sandbox picker (`src/shell/session.rs`). They
  probe the owner's own shells under `with_shells`, which is a few
  `flock`s per command. Change them only if a later measurement shows
  contention.
- Any change to what the brief, the dedup or the reaper decides.

## Update Log

<!-- entries appended below this line -->
