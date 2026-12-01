# Phase 08c — state-bus: the daemon publishes on `state.bus`; `bus::global()` / `bus::publish()` become test-only

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 08b2 (done)
**Estimated diff:** about ±150 lines across `src/daemon/` and `src/bus/mod.rs`
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A2: the bus third of the design note's "08c bus, alerts,
presence" row. That row is split three ways at drafting: 08c is the bus,
08c2 the alert registry, 08c3 presence. See
[`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1/D2 2026-11-30.

The daemon builds one notice bus and keeps it in `DaemonState.bus`. Twelve
production sites still reach the process-wide `crate::bus::global()`, or
the free `crate::bus::publish()` that wraps it. Startup also registers the
default sinks on the global bus and then clones it into the state.

This phase changes that in three steps:
- startup builds **one** `Arc<Bus>`, registers the sinks on it, and puts it
  in the state;
- every daemon site uses that bus;
- `global()` and `publish()` become `#[cfg(test)]`, as `shell::registry()`
  did in 08b2. A non-test `cargo build` is then the proof that nothing in
  production reads them.

The refactor **preserves behaviour**: in production the global bus and
`state.bus` are the same `Arc` today.

## Facts (pre-verified 2026-11-30, from a `cargo build` with the gate in place — do not re-derive)

Gating `global()` and `publish()` (`src/bus/mod.rs`) behind `#[cfg(test)]`
makes a non-test build fail at exactly these 12 sites, plus the now-unused
`OnceLock` import on `bus/mod.rs` line 21:

- **`src/daemon/startup.rs`, two sites, in `run_daemon`:**
  - `register_default_sinks(crate::bus::global(), …)`;
  - `DaemonState::new(…, crate::bus::global().clone(), …)`.

  Build `let bus = Arc::new(crate::bus::Bus::new());` once, before the
  sinks are registered. Pass `&bus` to `register_default_sinks` and `bus`
  to `DaemonState::new`.
- **`src/daemon/server/handlers.rs`, two sites:** `bus: crate::bus::global()`
  in the resume path's `ResumeNotices` / turn notices. The handler holds
  `state` (08a2), so use `&state.bus`.
- **`src/daemon/stream/conversation_helpers.rs`, one site:** the chat
  consumer's notices. Use `&ctx.state.bus`.
- **`src/daemon/ghost/turn_helpers.rs`, one site:** the nested consumer's
  notices. Use `&state.bus`, or a clone of it if the value moves into a
  spawned task.
- **`src/daemon/program_notices.rs`, one site:** `crate::bus::publish(notice)`
  in the 2 s tick loop. `spawn_program_notices_task` and
  `program_notices_loop` already take the shell registry (08b2). Add the
  bus the same way (`state.bus.clone()`), and pass it at the call in
  `startup_tasks.rs`.
- **The tool executor, five sites.** It has no bus today. Add
  `pub bus: &'a Arc<crate::bus::Bus>` to `SessionCtx`
  (`src/daemon/executor/mod.rs`), and give `SessionCtx::new` a matching
  parameter. Its two production callers (`conversation_helpers.rs`,
  `turn_helpers.rs`) pass `&state.bus`. Test constructions of
  `SessionCtx`, about 11 literals and `::new` calls inside `#[cfg(test)]`
  modules, pass `crate::bus::global()`, which they keep. The sites:
  - `dispatch_background.rs`, two: `crate::bus::global().clone()` in
    `start_approved`, moved into spawned completion tasks. Clone the
    context's bus.
  - `ghost_exec.rs`, one: `crate::bus::publish(notice)` (the sudo copy
    drift notice) in `run_background`, which holds the `SessionCtx`.
  - `knowledge/ghost.rs`, two: `bus: crate::bus::global()` in the
    `spawn_ghost_shell` tool's `ToolNotices` and its consumer. Thread the
    bus from the dispatcher's `SessionCtx`, which `route.rs` hands to the
    family dispatcher. The tool function itself takes `sessions` today,
    so give it the bus beside that.

## Required behaviour

1. **No production code calls `crate::bus::global()` or
   `crate::bus::publish(`.** In production, startup's bus is the only bus.
2. **`global()` and `publish()` are `#[cfg(test)]`.** Rewrite their doc
   comments to say what they are now: the bus the unit tests share; the
   daemon's lives in `DaemonState.bus`. Gate `OnceLock` the same way, or
   move its import into the function.
3. **No new test.** Rule 2's gate is the proof.
4. **Docs.**
   - CLAUDE.md's `src/bus/` row says "`global()` + the free `publish()`".
     Add "(test-only since M43 08c; the daemon's bus is
     `DaemonState.bus`)".
   - CLAUDE.md's `src/daemon/notice_sinks.rs` row says "called once from
     `run_daemon` on `crate::bus::global()`". Change that to "on the bus
     `run_daemon` builds".
   - CLAUDE.md's `src/daemon/program_notices.rs` row says it "publishes
     on `crate::bus::global()`". Change that to "on `DaemonState.bus`".
   - The design note § 2's `BUS` line gets the same "(production use
     removed in 08c; kept `#[cfg(test)]`)" note that 08b2 added for
     `shell::REGISTRY`.
   - Nothing else.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it. The 08b2 review flagged a completion
summary that claimed such entries when none existed.
- `src/bus/mod.rs`
- `src/daemon/startup.rs`, `startup_tasks.rs`, `program_notices.rs`
- `src/daemon/server/handlers.rs`
- `src/daemon/stream/conversation_helpers.rs`, `src/daemon/ghost/turn_helpers.rs`
- `src/daemon/executor/mod.rs`, `route.rs`, `dispatch_background.rs`,
  `ghost_exec.rs`, `knowledge/ghost.rs`, and the family dispatcher that
  calls `knowledge/ghost.rs`
- Test modules that construct a `SessionCtx`: whatever `cargo build
  --all-targets` names
- `CLAUDE.md`, `docs/design/m43-daemon-state.md`, this doc, the milestone
  README's 08c row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey.**
The Facts list came from the compiler.
- **Edit 1, by turn 3:** add `#[cfg(test)]` to `global()` and `publish()`
  in `src/bus/mod.rs`. Then run `cargo build`. Its errors are the sites
  in Facts. Fix them in the order listed:
  1. startup;
  2. the handlers, the turn helpers and program notices;
  3. the executor, starting with the `SessionCtx` field, then the five
     executor sites.
- After each file, run `cargo build` again. When it is clean, run
  `cargo build --all-targets`, and fix the test `SessionCtx` constructions
  it names.
- Then run `cargo clippy --all-targets --all-features -- -D warnings`.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** If a `use` vanishes after your edit, gate it with
  `#[cfg(test)]`.
- Make a file edit at least every 10 turns.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **Add no new comments,** apart from the rewritten doc comments.
- `tests/layering.rs` must stay green.
- **Test isolation gotcha.** A test that subscribes on
  `crate::bus::global()` and drives a production path will stop seeing
  that path's notices if the path now publishes on a different bus. If a
  test fails that way, give it the bus it subscribes on: the path's
  `SessionCtx` or state built with `crate::bus::global()`, or with
  `DaemonState::new_for_test_with(…, bus)`. **Never change its assertions.**

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -n -B2 'pub fn global()\|pub fn publish(' src/bus/mod.rs | grep -c 'cfg(test)'`
      prints `2`.
- [ ] `grep -n 'bus::global()\|bus::publish(' src/daemon/startup.rs src/daemon/program_notices.rs src/daemon/server/handlers.rs src/daemon/stream/conversation_helpers.rs`
      prints nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      `cargo build` succeeding is the proof of rule 1. Paste **every** line
      the last command prints into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count stays **3293**. Integration stays 45 and isolation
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

- Gating `bus::global()` / `bus::publish()` behind `#[cfg(test)]`, and
  adding the `SessionCtx.bus` field (ledger A2; PE decisions D1/D2,
  2026-11-30).

## Out of scope

- The alert registry (08c2) and the presence registry (08c3).
- Per-test buses in the unit tests.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 15:35 (started)

**Executor:** (stamped by server)

Flipped the phase and the milestone README's 08c row to `in-progress`.

Task breakdown for the Spec:
1. Edit 1, by turn 3: gate `bus::global()` / `bus::publish()` behind
   `#[cfg(test)]` in `src/bus/mod.rs` (gate `OnceLock` too), then
   `cargo build` to enumerate the production sites.
2. Fix startup (`startup.rs`): build one `Arc<Bus>` before the sinks are
   registered; register sinks on it; pass it to `DaemonState::new`.
3. Fix handlers (`server/handlers.rs`) to `&state.bus`.
4. Fix `stream/conversation_helpers.rs` and `ghost/turn_helpers.rs` to
   `&state.bus`.
5. Fix `program_notices.rs` (`spawn_program_notices_task`,
   `program_notices_loop` take the bus; publish on it) and its call in
   `startup_tasks.rs`.
6. Add `pub bus: &'a Arc<Bus>` to `SessionCtx` and a matching
   `SessionCtx::new` parameter; update the two production callers to
   pass `&state.bus`.
7. Fix the five executor sites: `dispatch_background.rs` (two),
   `ghost_exec.rs`, `knowledge/ghost.rs` (two), threading the bus through
   `route.rs` and the family dispatcher.
8. Fix the test `SessionCtx` constructions `cargo build --all-targets`
   names.
9. Docs: CLAUDE.md (`src/bus/`, `notice_sinks.rs`,
   `program_notices.rs` rows), design note § 2 `BUS` line, NEXT.md
   active-phase status.
10. Gates: `cargo fmt --all -- --check`, `cargo build`,
    `cargo clippy --all-targets --all-features -- -D warnings`,
    `cargo test`; acceptance-criteria greps; evidence entry.

### Update — 2026-11-30 16:06 (evidence)

Acceptance-criteria greps, run once on the final tree:

- `grep -n -B2 'pub fn global()\|pub fn publish(' src/bus/mod.rs | grep -c 'cfg(test)'`
  → `2`.
- `grep -n 'bus::global()\|bus::publish(' src/daemon/startup.rs
  src/daemon/program_notices.rs src/daemon/server/handlers.rs
  src/daemon/stream/conversation_helpers.rs` → no output (grep exit 1).

Four gates, four separate tool calls, exactly as specified:

`cargo fmt --all -- --check` — exit 0, no output.

`cargo build`:
```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 9.41s
```

`cargo clippy --all-targets --all-features -- -D warnings`:
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3293 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.59s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.42s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.28s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.64s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Lib stays 3293; integration stays 45; isolation stays 13. `tests/layering.rs`
green (10 passed). No `a_root_edit_on_a_host_answers_the_password_prompt`
failure to re-run.
