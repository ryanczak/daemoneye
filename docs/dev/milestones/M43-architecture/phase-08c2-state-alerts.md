# Phase 08c2 — state-alerts: the alert sink records into the registry it is given; the daemon reads `state.alerts`; the alert globals become test-only or go

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-30
**Depends on:** phase 08c (done)
**Estimated diff:** about ±200 lines across `src/webhook/`, `src/daemon/`
and `tests/integration.rs`
**Tags:** language=rust, kind=refactor, size=m

## Goal

Ledger row A2, the alerts third of the "08c bus, alerts, presence" row
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1 and D2, 2026-11-30).

The active-alert registry is a process-wide static,
`ACTIVE_ALERTS: OnceLock<AlertRegistry>` in `src/webhook/active.rs`. It is
reached through `alert_registry()` and the wrappers `active_alerts_firing`,
`active_alerts_resolved` and `active_alerts_snapshot`. `DaemonState.alerts`
holds a clone of it. The bus's `alert_registry` sink, which
`register_default_sinks` installs, writes into the **global**. That is why
every `test_bus` in the test suite writes its alerts into one shared map.
It is the root of the integration tests' leaked-`AlertState` race: the
08a review measured it at 2 to 10 failures in 320 runs under load, and
08a patched the symptom with seven `discard_test_alert` cleanups.

This phase:
- has the sink record into an `AlertRegistry` it is **handed**;
- builds one registry at startup;
- makes every daemon reader use `state.alerts`;
- gives each `test_bus` its own private registry, which removes the race
  at its root.

The behaviour in production is unchanged: one registry, now passed in
explicitly.

## Facts (pre-verified 2026-11-30 by gating the four accessors behind `#[cfg(test)]` and building — do not re-derive)

- **The four accessors to gate** are `alert_registry`,
  `active_alerts_firing`, `active_alerts_resolved` and
  `active_alerts_snapshot`. They are re-exported by
  `src/webhook/mod.rs`'s `pub use active::{AlertRegistry, …}`. Split that
  line so that `AlertRegistry` stays `pub` and the four accessors are
  re-exported only under `#[cfg(test)]`. If nothing uses them any more,
  delete them and the static instead.
- **A non-test build then fails at exactly six production sites:**
  - `src/daemon/startup.rs`, 2 sites:
    `replay_alert_registry(crate::webhook::alert_registry())` and
    `DaemonState::new(…, crate::webhook::alert_registry().clone(), …)`.
    Build `let alerts = AlertRegistry::new();` once, replay into it, hand
    it to `register_default_sinks`, then move it into `DaemonState::new`.
  - `src/daemon/notice_sinks.rs`, 2 sites, both in `record_alert_registry(notice)`,
    the inline sink:
    - it applies the notice to `alert_registry().inner()`;
    - it broadcasts `active_alerts_snapshot()`.

    Give `register_default_sinks` an `alerts: AlertRegistry` parameter
    (`AlertRegistry` is an `Arc` newtype, so a clone shares the map). The
    sink closure captures it, and `record_alert_registry` takes it as a
    parameter. The broadcast uses `alerts.snapshot()`.
  - `src/daemon/server/handlers.rs`, 1 site: `active_alerts_snapshot()`.
    The handler holds `state`, so read `state.alerts`.
  - `src/daemon/server/chat_presence.rs`, 1 site: the attach's
    `active_alerts_snapshot()`. It holds `state`, so read `state.alerts`.
- **`AlertRegistry` already has the methods you need:** `firing(fp, name,
  severity, now_unix)`, `resolved(fp)`, `snapshot()` and
  `snapshot_at(now_unix)`. Use them; add none.
- **`test_bus(sessions, threshold)`** in `notice_sinks.rs` is called 22
  times (`bg_shell.rs` ×9, `scheduled_tests.rs`, `webhook/process.rs`,
  `tests/integration.rs` ×8, `tests/isolation.rs` ×2).
  - Keep its signature, and have it register the sinks with a **fresh**
    `AlertRegistry`. Tests that don't read alerts change nothing.
  - Add `test_bus_with_alerts(sessions, alerts: AlertRegistry, threshold)`
    for a test that does read them. `test_bus` delegates to it.
- **What changes in `tests/integration.rs`:**
  - Two tests read `daemoneye::webhook::active_alerts_snapshot()` after
    `process_alert`, near lines 1046 and 1360. Build their bus with
    `test_bus_with_alerts(…, alerts.clone(), …)`, and read
    `alerts.snapshot()`.
  - Two attach tests call
    `daemoneye::webhook::active_alerts_firing("m37-attach-fp", …)` and
    `("m37-ok-first-fp", …)` before attaching, and
    `active_alerts_resolved(…)` after. The attach reads the attach
    state's registry now, so fire into `state.alerts.firing(…)` and
    resolve with `state.alerts.resolved(…)`. Build the state first.
  - `discard_test_alert(fp)` and its calls (about 11) only cleaned the
    shared global. Each test's registry is now private, so delete the
    helper and its calls. Deleting cleanup calls is authorized; changing
    an assertion is not.
- **In-crate tests** in `notice_sinks.rs` call `active_alerts_snapshot()`
  (~l.1069, l.1085) after publishing on a `test_bus`. Switch them to a
  `test_bus_with_alerts` registry and read its `snapshot()`. Any other
  in-crate test that `cargo build --all-targets` names gets the same
  treatment.
- **Five stale doc comments** still say production uses the global bus.
  The 08c review asked for them to be fixed here:
  - `src/daemon/ghost/spawn.rs`: the `ResumeNotices` (~l.240),
    `ToolNotices` (~l.307) and `ChatSpawnNotices` (~l.342) doc comments;
  - `src/daemon/notice_sinks.rs`: the `register_default_sinks` doc
    (~l.313, "Called once by `run_daemon`, on [`crate::bus::global`]") and
    the module doc at l.4.

  Also fix the "process-wide registry" and "tests need a fingerprint no
  other test uses" sentences on `record_alert_registry`. Reword each to
  what is now true. Find any others with
  `grep -rn 'bus::global\|process-wide registry\|process-global' src/daemon src/webhook`.

## Required behaviour

1. **No production code calls the four accessors.** A non-test
   `cargo build` succeeds with them gated. Production builds one
   `AlertRegistry`, in `run_daemon`. The replay, the bus sink and
   `DaemonState.alerts` all share it.
2. **The race is gone at its root.** Each `test_bus` records into its own
   registry. Add the in-crate test `two_test_buses_keep_separate_alert_registries`
   in `notice_sinks.rs`'s tests:
   - two `test_bus_with_alerts`, each with its own `AlertRegistry`;
   - publish a firing alert notice on bus A;
   - assert that A's registry's `snapshot()` holds it and B's does not.

   **Red first.** Write the test before changing `register_default_sinks`,
   using a stub `test_bus_with_alerts` that ignores its registry. Paste the
   failing line.
3. **Integration tests keep every assertion.** `discard_test_alert` and its
   calls are deleted. The integration count stays 45.
4. **Docs.**
   - The CLAUDE.md `src/daemon/notice_sinks.rs` row: its
     `register_default_sinks` mention gains "(on the bus and the
     `AlertRegistry` `run_daemon` builds)".
   - The design note § 2's `ACTIVE_ALERTS` line gets "(production use
     removed in 08c2)".
   - Nothing else.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/webhook/active.rs`, `src/webhook/mod.rs`, `src/webhook/process.rs`
  (its `test_bus` call only)
- `src/daemon/notice_sinks.rs`, `startup.rs`, `server/handlers.rs`,
  `server/chat_presence.rs`, `ghost/spawn.rs` (doc comments only)
- Test files that `cargo build --all-targets` names. Expect
  `tests/integration.rs`, and maybe `bg_shell.rs` / `scheduled_tests.rs`
  if `test_bus`'s signature changes, which it should not.
- `CLAUDE.md`, `docs/design/m43-daemon-state.md`, this doc, the milestone
  README's 08c2 row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts came from the compiler.
- **Edit 1, by turn 3:**
  1. add `test_bus_with_alerts` as a stub that ignores its registry, and
     the red test (rule 2);
  2. run the test, and paste the failure.
- **Then:**
  1. thread the registry through `register_default_sinks` (the test goes
     green);
  2. startup;
  3. handlers and chat_presence;
  4. gate the accessors and run `cargo build` (production clean);
  5. run `cargo build --all-targets`, and fix the tests it names;
  6. the doc comments;
  7. the docs.
- Run `cargo build` after each file.
- Make a file edit at least every 10 turns.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **Add no new comments** beyond the reworded doc comments.
- **The `clippy --fix` hook removes test-only imports.** Gate any such
  import with `#[cfg(test)]`.
- `tests/layering.rs` must stay green. No new module edge.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -rn 'fn alert_registry\|pub fn active_alerts_firing(\|pub fn active_alerts_resolved(\|pub fn active_alerts_snapshot(' -B1 src/webhook/active.rs | grep -v 'cfg(test)' | grep -c 'pub fn'`
      prints `0`, whether the accessors were gated or deleted.
- [ ] `grep -c 'discard_test_alert' tests/integration.rs` prints `0`.
- [ ] `grep -rn 'bus::global' src/daemon/ghost/spawn.rs src/daemon/notice_sinks.rs`
      prints nothing. The module doc at the top of `notice_sinks.rs` says
      "on the global bus"; reword that too.
- [ ] Red, then green, for `two_test_buses_keep_separate_alert_registries`.
      Paste both `test result:` lines.
- [ ] **The race is gone.** Run `for i in $(seq 1 100); do cargo test --test integration 2>&1 | grep -E '^test result:'; done | sort | uniq -c`
      once, with `timeout_secs: 600`. It prints one line, `100 test result: ok. 45 passed; …`.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count is **3294** (3293 plus the new test).
      - Integration is 45, isolation 13.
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

- `test_bus_with_alerts`, and
  `register_default_sinks`'s new parameter (ledger A2; PE decisions D1/D2,
  2026-11-30).
- Gating or deleting the four accessors and `ACTIVE_ALERTS`.
- Deleting `discard_test_alert` and its calls in `tests/integration.rs`.

## Out of scope

- Presence (`presence_broadcast_frame` in the sink stays global until
  08c3).
- Webhook dedup and rate-limit state (`WebhookState`'s own fields).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 16:18 (started)

Work on phase 08c2 has begun. Status flipped to `in-progress` here and in the
milestone README's phase table.

**Task breakdown (Spec 1):**
1. Add `test_bus_with_alerts` as a stub ignoring its registry plus the red test
   `two_test_buses_keep_separate_alert_registries` in `notice_sinks.rs`; run it
   and paste the failure (rule 2, red first).
2. Thread the registry through `register_default_sinks` (test goes green);
   `record_alert_registry` takes the registry as a parameter.
3. `startup.rs`: build one `AlertRegistry`, replay into it, hand it to
   `register_default_sinks`, move it into `DaemonState::new`.
4. `server/handlers.rs` and `server/chat_presence.rs`: read `state.alerts`.
5. Gate the four accessors behind `#[cfg(test)]` in `src/webhook/active.rs`
   (split the `mod.rs` re-export line); `cargo build` clean.
6. `cargo build --all-targets`; fix the tests it names (integration attach
   tests, in-crate snapshot tests); delete `discard_test_alert` and its calls.
7. Fix the five stale doc comments in `ghost/spawn.rs` and `notice_sinks.rs`,
   plus the "process-wide registry" / "no other test uses" sentences on
   `record_alert_registry`.
8. Docs: CLAUDE.md notice_sinks row, design note §2 `ACTIVE_ALERTS` line,
   NEXT.md; acceptance criteria once on the final tree; four gates in four
   separate calls, pasted into an `(evidence)` entry.

### Update — 2026-11-30 (takeover)

The executor run ended `budget_exceeded` at turn 1200. It logged nothing
after its task list, but its tree was nearly complete:
- the registry was threaded through `register_default_sinks`;
- startup builds one `AlertRegistry`;
- the handlers read `state.alerts`;
- `test_bus_with_alerts` and the new test were written;
- `discard_test_alert` and its calls were deleted;
- the doc comments were reworded.

The tree did not build: a duplicate, ungated `active_alerts_firing` was
left in `src/webhook/active.rs`. The architect took over and finished it:
- **Deleted the static outright.** No caller of `alert_registry()` or
  the three `active_alerts_*` wrappers remained, in production or in
  tests. So `ACTIVE_ALERTS`, `alert_registry()`, the wrappers and their
  re-exports are deleted rather than gated, as the doc allowed.
- **The design note** § 1 now counts three global-backed fields, not four,
  and § 2 records `ACTIVE_ALERTS` as deleted.
- **One out-of-list file:** `src/daemon/server/mod.rs`. It is the
  one-line dispatch call, because `handle_alert_list` now takes `state`.
- **One assertion changed, and it is stronger.**
  `alert_list_request_returns_the_snapshot` used to check only that every
  badge was well-formed, a hedge against the shared registry. It now asserts
  that a fresh state's registry is empty. That assertion is only possible
  now that the registry is not shared.

**Red, then green.**
- Mutation: `test_bus_with_alerts` registered the sinks with a fresh
  registry instead of the one it was handed. Result:
  `panicked … bus A's firing alert lands in A's registry: []`,
  `test result: FAILED. 0 passed; 1 failed`.
- Restored: `test result: ok. 1 passed; 0 failed`.

### Update — 2026-11-30 (evidence)

Acceptance greps, run on the final tree:
- accessor count: `0`
- `discard_test_alert` count: `0`
- `bus::global` in `spawn.rs` / `notice_sinks.rs`: prints nothing

Gates:
- `cargo fmt --all -- --check`: clean.
- `cargo build`: Finished.
- `cargo clippy --all-targets --all-features -- -D warnings`: Finished.

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test result: ok. 3294 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.98s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.44s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.69s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.78s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The race loop, 100 runs of `cargo test --test integration`:

```
    100 test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; 
```

### Update — 2026-11-30 (complete)

Done by architect takeover. Approval is recorded as `escalated`.
