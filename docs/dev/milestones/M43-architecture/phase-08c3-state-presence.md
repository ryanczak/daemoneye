# Phase 08c3 — state-presence: daemon code takes the presence registry it is given; `CHAT_PRESENCE` and the `presence_*` free functions become test-only

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 08c2 (done)
**Estimated diff:** about ±250 lines, mostly added arguments, across
`src/daemon/`, `src/webhook/process.rs` and `tests/integration.rs`
**Tags:** language=rust, kind=refactor, size=m

## Goal

Ledger row A2, the last third of the "08c bus, alerts, presence" row
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1/D2 2026-11-30).

The chat-presence registry is a process-wide static,
`CHAT_PRESENCE: OnceLock<PresenceRegistry>` in
`src/daemon/session/presence.rs`. It is reached through
`global_presence()` and eight free functions: `presence_register`,
`presence_unregister`, `presence_count`, `presence_session_ids`,
`presence_live`, `presence_broadcast` and `presence_broadcast_frame`.
`DaemonState.presence` is a clone of it.

After this phase:
- startup builds **one** `PresenceRegistry`;
- every daemon path takes that registry explicitly, or reads
  `state.presence`;
- `CHAT_PRESENCE`, `global_presence()` and the free functions become
  `#[cfg(test)]`, as `shell::registry()` did in 08b2. A non-test
  `cargo build` is the proof.

Behaviour in production is unchanged: one registry, now passed in.

## Facts (pre-verified 2026-11-30 by gating the free functions behind `#[cfg(test)]` and building — do not re-derive)

`PresenceRegistry` is an `Arc` newtype; a clone shares the map. It
already has methods for everything the free functions do: `register`,
`unregister`, `count`, `session_ids`, `total_connections`, `broadcast`
and `broadcast_frame`. Use them; add none. `presence_live(id)` is
`count(id) > 0`.

**Every production site.** Each one's caller already holds
`Arc<DaemonState>`. For each site, the first line says what it calls today
and what replaces it; anything after that is what to thread.

1. **`src/daemon/startup.rs`, `run_daemon`:**
   `DaemonState::new(…, global_presence().clone(), …)`.
   - Build `let presence = PresenceRegistry::new();` before
     `register_default_sinks`.
   - Pass a clone to the sinks, and move it into `DaemonState::new`.
2. **`src/daemon/notice_sinks.rs`, `register_default_sinks`:** gains a
   `presence: PresenceRegistry` parameter, after `alerts`. Its sinks
   capture clones:
   - **the history sink:** `deliver_history` takes `&PresenceRegistry`,
     and passes it to `inject_into_sessions`;
   - **the chat-notice sink:** moves a clone into its `off_runtime`
     closure for `notify_chats`;
   - **the alert sink:** `record_alert_registry` takes `&PresenceRegistry`,
     and calls `presence.broadcast_frame(&frame)` instead of
     `presence_broadcast_frame`.
3. **`src/webhook/process.rs`:**
   - `inject_into_sessions(sessions, msg)` becomes
     `inject_into_sessions(sessions, presence, msg)`, and uses
     `presence.session_ids()`;
   - `notify_chats(msg)` becomes `notify_chats(presence, msg)`, and uses
     `presence.broadcast(msg)`;
   - drop the two names from the `use` at the top of the file.
4. **`src/daemon/away_digest.rs`:**
   - `live_presence_connections()`, `take_away_digest_on_attach(now)` and
     `stamp_on_last_detach()` each gain a `presence: &PresenceRegistry`
     first parameter;
   - the bodies use `presence.total_connections()` and
     `presence.session_ids()`.
5. **`src/daemon/executor/knowledge/shell_life.rs`:**
   - `close_after_detach(reg, session_id, grace)` and
     `reap_idle_shells(reg, idle_secs, now)` gain
     `presence: &PresenceRegistry` after `reg`;
   - the bodies use `presence.count(..)`.
6. **`src/daemon/session.rs`, `cleanup_pass(sessions, now, idle_after)`:**
   gains `presence: &PresenceRegistry` after `sessions`. It uses
   `presence.count(k) == 0` where it called `presence_live`.
7. **`src/daemon/server/chat_presence.rs`:**
   - `presence_register`, `presence_unregister` and
     `record_attach_counters`'s `global_presence()` become
     `state.presence.…`;
   - the calls into items 4 and 5 pass `&state.presence`.
8. **`src/daemon/startup_tasks.rs`:** the `reap_idle_shells` and
   `cleanup_pass` calls pass `&state.presence`.

**Test-side helpers to add:**
- **`DaemonState::new_for_test_parts(config, sessions, schedules, bus,
  presence)`**, in `src/daemon/state.rs`. `new_for_test_with` delegates to
  it with `PresenceRegistry::new()`. **Keep `new_for_test` and
  `new_for_test_with` fresh:** `state.rs`'s
  `new_for_test_creates_isolated_state_instances` asserts that
  `presence.count("s1")` is 0, and a chat_presence test attaches `"s1"`.
- **`test_bus_parts(sessions, alerts, presence, threshold)`**, in
  `notice_sinks.rs`. `test_bus_with_alerts` delegates to it with
  `PresenceRegistry::new()`.

**Test migration.** Today, `handle_chat_attach` registers on the global
whatever state the test hands it. A unit test that drives an attach, or
publishes through a sink, and then reads presence through a free function
(`presence_count`, `presence_broadcast`, …) will stop seeing it. Fix such
a test by building its state with `new_for_test_parts(…,
crate::daemon::session::global_presence().clone())`, and its bus with
`test_bus_parts(…, global_presence().clone(), …)`. The test then shares
the registry it reads, as it does today. The main case is the `drive`
helper in `chat_presence.rs`'s tests, plus that file's other
`new_for_test_with` attach states.

Callers of items 3 to 6 in test code pass `&global_presence()`.
`tests/integration.rs` links the non-test library, so it cannot call
`global_presence()`:
- its two `presence_session_ids()` asserts, near lines 2026 and 2113,
  read the attached state's `state.presence.session_ids()`. Keep a clone
  of the `Arc` that `spawn_attach` takes;
- if its `inject_into_sessions` call is real code, not a comment, pass a
  fresh `&PresenceRegistry::new()`.

**Never change an assertion.**

**Hang gotcha.** Several attach tests await a frame with no timeout
(`read_until_text`, `read_responses`). If such a test runs past 60 s, it
**is not slow**: the frame went to a different registry from the one
the client is attached to. Fix the test's state or bus, as in "Test
migration". Never add timeouts, sleeps or retries.

## Required behaviour

1. **No production code reaches the global.** With the free functions and
   `global_presence()` under `#[cfg(test)]`, a non-test `cargo build`
   succeeds. Production builds one `PresenceRegistry`, in `run_daemon`,
   and the sinks, the attach path, the away digest, the shell reaper and
   session cleanup all share it.
2. **The gates are `#[cfg(test)]`:** `CHAT_PRESENCE`, `global_presence()`,
   `presence_register`, `presence_unregister`, `presence_count`,
   `presence_session_ids`, `presence_live`, `presence_broadcast` and
   `presence_broadcast_frame`. Rewrite their doc comments to say they are
   the unit tests' shared registry; the daemon's is
   `DaemonState.presence`. The `_in` seams
   (`presence_broadcast_in`, `presence_broadcast_frame_in`) stay as they
   are.
3. **No new test, and no assertion changed.** The test count stays as it
   is.
4. **Docs.**
   - The design note § 1: "Three of those fields are still clones…"
     becomes "Two…". Take `session::global_presence()` out of its list,
     and add it to the "dropped out" parenthesis with 08c3.
   - The design note § 2's `CHAT_PRESENCE` mention gets "(production use
     removed in 08c3; kept `#[cfg(test)]`)".
   - Nothing else.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- Production:
  - `src/daemon/session/presence.rs`, `src/daemon/state.rs`,
    `src/daemon/startup.rs`, `src/daemon/startup_tasks.rs`,
    `src/daemon/notice_sinks.rs`
  - `src/webhook/process.rs`, `src/daemon/away_digest.rs`,
    `src/daemon/executor/knowledge/shell_life.rs`,
    `src/daemon/session.rs`, `src/daemon/server/chat_presence.rs`
  - the re-exports in `src/daemon/session.rs`, `src/webhook/mod.rs` and
    `src/daemon/executor/knowledge/mod.rs` that `cargo build` names
- Tests: whatever `cargo build --all-targets` and the failing tests name.
  Expect `session_tests.rs`, `scheduled_tests.rs`,
  `knowledge/shell_lifecycle_tests.rs`, `chat_presence.rs`'s tests,
  `away_digest.rs`'s tests and `tests/integration.rs`.
- Docs: `docs/design/m43-daemon-state.md`, this doc, the milestone
  README's 08c3 row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts came from the compiler.
- **Edit 1, by turn 3:** add `#[cfg(test)]` to the nine items in rule 2.
  Run `cargo build`. Its errors are the sites in Facts.
- **Then fix the sites in Facts order (1 → 8),** running `cargo build`
  after each file.
- **When production is clean:**
  1. add the two test helpers;
  2. run `cargo build --all-targets`, and fix the test call sites it
     names;
  3. run `cargo test`;
  4. fix the failing tests, as in "Test migration".
- **Make a file edit at least every 10 turns.** You stalled at 1200 turns
  on 08c2 after writing nearly all the code. When the build is green,
  move on to the gates; don't re-read finished files.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **Add no new comments** beyond the rewritten doc comments.
- **The `clippy --fix` hook removes test-only imports.** Gate any such
  import with `#[cfg(test)]`.
- `tests/layering.rs` must stay green. No new module edge;
  `webhook → daemon` is already allowlisted.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -n -B1 'pub fn global_presence\|pub fn presence_register\|pub fn presence_unregister\|pub fn presence_count\|pub fn presence_session_ids\|pub fn presence_live\|pub fn presence_broadcast(\|pub fn presence_broadcast_frame(' src/daemon/session/presence.rs | grep -c 'cfg(test)'`
      prints `8`.
- [ ] `grep -nE 'global_presence|presence_(register|unregister|count|session_ids|live|broadcast)\b' src/daemon/startup.rs src/daemon/startup_tasks.rs`
      prints nothing. Neither file has a test module. Everywhere else, the
      non-test `cargo build` with rule 2's gates in place is the proof.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      `cargo build` succeeding is the proof of rule 1. Paste **every** line
      the last command prints into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count stays **3294**. Integration stays 45 and isolation
        13.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when `cargo build`
   and `cargo build --all-targets` succeed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- Gating the presence globals behind `#[cfg(test)]`.
- The added `&PresenceRegistry` parameters.
- `new_for_test_parts` and `test_bus_parts`.

All under ledger A2, PE decisions D1/D2 (2026-11-30).

## Out of scope

- Per-test presence isolation for the unit tests, which keep sharing the
  `#[cfg(test)]` global where they read it.
- `stats::global()` and `config::install`: the metrics facade is 09d, and
  the config handle stays (D3).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 (started)

Phase 08c3 begun. Task breakdown:

1. Gate the nine items (`CHAT_PRESENCE`, `global_presence`, `presence_register`,
   `presence_unregister`, `presence_count`, `presence_session_ids`,
   `presence_live`, `presence_broadcast`, `presence_broadcast_frame`) behind
   `#[cfg(test)]`, rewriting their doc comments; run `cargo build` and collect
   the production sites.
2. Site 1: `startup.rs::run_daemon` builds one `PresenceRegistry`, passes it to
   `register_default_sinks` and moves it into `DaemonState::new`.
3. Site 2: `notice_sinks.rs` — `register_default_sinks` gains a
   `presence: PresenceRegistry` parameter after `alerts`; its sinks capture
   clones; `deliver_history` and `record_alert_registry` take the registry.
4. Site 3: `webhook/process.rs` — `inject_into_sessions(sessions, presence, msg)`
   and `notify_chats(presence, msg)`; drop the gated names from the `use`.
5. Site 4: `away_digest.rs` — `live_presence_connections`,
   `take_away_digest_on_attach`, `stamp_on_last_detach` gain `&PresenceRegistry`.
6. Site 5: `knowledge/shell_life.rs` — `close_after_detach` and
   `reap_idle_shells` gain `presence: &PresenceRegistry` after `reg`.
7. Site 6: `session.rs::cleanup_pass` gains `presence: &PresenceRegistry`.
8. Site 7: `server/chat_presence.rs` — production paths use `state.presence`.
9. Site 8: `startup_tasks.rs` — `reap_idle_shells` / `cleanup_pass` calls pass
   `&state.presence`.
10. Add `DaemonState::new_for_test_parts` and `test_bus_parts` test helpers;
    delegate the existing helpers to them.
11. Fix test call sites (`cargo build --all-targets`, then `cargo test`),
    migrating tests per the Test-migration rules; no assertion changes.
12. Docs: design note § 1 ("Two of those fields…") and § 2's `CHAT_PRESENCE`
    annotation.
13. Run the four gates in four separate calls, capture the evidence, run
    `cargo fmt --all`, commit.

### Update — 2026-12-01 (evidence)

Acceptance-criterion 1's grep (the `#[cfg(test)]` gates, one line before each
of the eight free functions in `src/daemon/session/presence.rs`):

```
$ grep -n -B1 'pub fn global_presence\|pub fn presence_register\|pub fn presence_unregister\|pub fn presence_count\|pub fn presence_session_ids\|pub fn presence_live\|pub fn presence_broadcast(\|pub fn presence_broadcast_frame(' src/daemon/session/presence.rs | grep -c 'cfg(test)'
8
```

Acceptance-criterion 2's grep (no gated name survives in the two
no-test-module files):

```
$ grep -nE 'global_presence|presence_(register|unregister|count|session_ids|live|broadcast)\b' src/daemon/startup.rs src/daemon/startup_tasks.rs
(no output — exit 1)
```

The four gates, each run once on the final tree, in four separate calls:

```
$ cargo fmt --all -- --check
(no output — pass)

$ cargo build
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.22s
(earlier run; the final run was "Finished ... in 0.14s" — cached, zero warnings)

$ cargo clippy --all-targets --all-features -- -D warnings
   Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.10s

$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3294 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.51s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.45s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.64s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The lib count stays **3294**; integration **45** (0 failures, 2 ignored as
before); isolation **13** (1 ignored as before). No failures anywhere.

`tests/layering.rs` stayed green (10 passed).
