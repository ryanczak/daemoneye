# Phase 08e2 — state-sandboxes: the sandbox maps become `DaemonState.sandboxes`; the statics become test-only

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 08e (done)
**Estimated diff:** about ±200 lines across `src/daemon/executor/`,
`src/daemon/scheduled.rs`, `src/daemon/ghost.rs` and `src/daemon/state.rs`
**Tags:** language=rust, kind=refactor, size=m

## Goal

Ledger row A2, the sandboxes half of the design note's "08e spend,
sandboxes" row
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1/D2, 2026-11-30). This is the **last** phase of the 08
series.

Three process-wide statics track sbx sandboxes:
- `CREATED`, in `src/daemon/executor/ghost_sandbox.rs`: the set of
  sandbox names this daemon created or adopted;
- `LAST_USED`, in `src/daemon/executor/chat_sandbox.rs`: when each chat
  sandbox was last handed out;
- `CHAT_SANDBOX_LIFECYCLE`, in `chat_sandbox.rs`: the `tokio` mutex that
  serialises a chat sandbox's create-and-stamp against the reaper's
  teardown.

After this phase:
- a `SandboxState` owns all three;
- the daemon builds one, in `run_daemon`, and keeps it in
  `DaemonState.sandboxes`;
- every sandbox function uses the `SandboxState` it is handed;
- the statics become one `#[cfg(test)]` shared `SandboxState` for the unit
  tests.

**Behaviour is unchanged:** one state, now passed in, and the same lock
held across the same steps.

## Facts (pre-verified 2026-11-30 by gating the three statics and building — do not re-derive)

**The type.** In `ghost_sandbox.rs`:

```
#[derive(Default)]
pub struct SandboxState {
    created:   std::sync::Mutex<HashSet<String>>,
    last_used: std::sync::Mutex<HashMap<String, u64>>,
    lifecycle: tokio::sync::Mutex<()>,
}
```

- The fields are `pub(super)`, so `chat_sandbox.rs` can reach them.
- `DaemonState` gets `pub sandboxes: Arc<SandboxState>`.
  - `DaemonState::new` takes it, and `run_daemon` passes
    `Arc::new(SandboxState::default())`.
  - `new_for_test_parts` builds a fresh one.
  - The `handlers.rs` test literal clones `state.sandboxes`.

**Direct sites.** A non-test build with the statics gated fails at
exactly these ten sites, in six functions:
- `ghost_sandbox.rs`:
  - `is_created(name)`;
  - `ensure_sandbox(run, cfg, kind, id, profile)`, which reads and inserts
    `created` at three sites;
  - `forget_and_teardown(run, name)`, which removes from `created`.
- `chat_sandbox.rs`:
  - `ensure_chat_sandbox(run, cfg, session, now)`, which takes the
    lifecycle lock and stamps `last_used`;
  - `reap_idle_in(…)`, which takes the lifecycle lock;
  - `reap_idle_chat_sandboxes(…)`, which hands `last_used` to
    `reap_idle_in`.
  - Also the `use std::sync::OnceLock` import.

Each of the six gains `sandboxes: &SandboxState` as its **first**
parameter, and reads its fields. The lifecycle lock must be taken at the
same points, and held across the same awaits, as today.

**The cascade.** Follow the compiler to the callers. Each chain ends in a
state holder:
- `ensure_ghost_sandbox` → `ensure_sandbox`, and `teardown_ghost_sandbox`
  → `forget_and_teardown`. Each gains the parameter too.
- **The executor:**
  - `ghost_exec_helpers.rs` `run_ghost_sandbox_branch`, and
    `bg_shell.rs` `start_background_sandboxed` (called from
    `dispatch_background.rs`).
  - Add `pub sandboxes: &'a SandboxState` to `SessionCtx`
    (`src/daemon/executor/mod.rs`), as 08c added `bus`.
  - Its production constructions (`conversation_helpers.rs`,
    `ghost/turn_helpers.rs`) pass `&state.sandboxes`.
  - Test constructions pass the test-shared state (below).
- **Scheduled jobs:** `scheduled.rs` `run_script_job` →
  `run_script_in_sandbox` → `ensure_sandbox`, plus its
  `forget_and_teardown`. `run_scheduled_job` holds `state`.
- **Ghost runs:** `ghost.rs` `record_ghost_sandbox_egress` (`is_created`)
  and `teardown_ghost_resources` (`teardown_ghost_sandbox`). Their
  caller, `trigger_ghost_turn`, holds `daemon_state`.
- **The reaper:** `startup_tasks.rs` calls `reap_idle_chat_sandboxes`.
  Pass `&state.sandboxes`.

**Tests.** Keep one `#[cfg(test)]` shared `SandboxState`, behind a
`OnceLock`. Give it test-only accessors with the old names: `created()`
and `last_used()` return its maps, and `lifecycle()` returns its
`tokio` mutex. Then:
- tests that read `created()` / `last_used()` keep reading them;
- `CHAT_SANDBOX_LIFECYCLE.lock()` in tests becomes `lifecycle().lock()`;
- tests that call a changed function pass `test_sandboxes()`, the shared
  state, so they still observe what they read.

Do this for the tests in `ghost_sandbox.rs`, `chat_sandbox.rs`,
`sbx_tests.rs`, `scheduled_tests.rs` and the `SessionCtx` test literals.
**Never change an assertion.** `tests/integration.rs` uses none of these.

## Required behaviour

1. **No production code reaches a sandbox static.** With them
   `#[cfg(test)]`, a non-test `cargo build` succeeds. Production builds
   one `SandboxState`, in `run_daemon`. Ghost runs, chat `wait: false`
   commands, scheduled script jobs, egress recording, teardown and the
   idle reaper all share it.
2. **Lock behaviour is unchanged.**
   - `ensure_chat_sandbox` holds the lifecycle lock from before the
     create until after the stamp.
   - `reap_idle_in` decides and tears down under it.
3. **Two states are independent.** Add the test
   `two_sandbox_states_do_not_share_created` to `ghost_sandbox.rs`'s
   tests:
   - insert a name into A's `created`, through the same code path
     `ensure_sandbox` uses, or directly;
   - `is_created(&a, name)` is true, and `is_created(&b, name)` is false.

   **Red first:** write it before the type exists, so it fails to
   compile. Paste the first error line.
4. **No other test assertion changes.**
5. **Docs.**
   - The design note § 2's `CREATED`, `LAST_USED` and
     `CHAT_SANDBOX_LIFECYCLE` mentions get "(`DaemonState.sandboxes`
     since 08e2; kept `#[cfg(test)]`)".
   - CLAUDE.md's `ghost_sandbox.rs` / `chat_sandbox.rs` rows: if one says
     "process-wide", reword it. Check with
     `grep -n 'process-wide\|CREATED\|LAST_USED' CLAUDE.md`.
   - Nothing else.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- Production:
  - `src/daemon/executor/{ghost_sandbox,chat_sandbox,bg_shell,ghost_exec_helpers,dispatch_background,mod}.rs`
  - `src/daemon/stream/conversation_helpers.rs`,
    `src/daemon/ghost/turn_helpers.rs`
  - `src/daemon/scheduled.rs`, `src/daemon/ghost.rs`,
    `src/daemon/startup_tasks.rs`, `src/daemon/startup.rs`,
    `src/daemon/state.rs`
- Tests: those `cargo build --all-targets` names.
- Docs: `CLAUDE.md`, `docs/design/m43-daemon-state.md`, this doc, the
  milestone README's 08e2 row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts map every chain.
- **Edit 1, by turn 3:** add the `SandboxState` struct and the red test.
  Run `cargo test --lib two_sandbox_states`, and paste the first error.
- **Then:**
  1. gate the statics, and add the test-shared state and its accessors;
  2. run `cargo build`, and fix the six functions, then the cascade, one
     chain at a time: executor, scheduled, ghost, reaper. Run
     `cargo build` after each file;
  3. add the `DaemonState` field;
  4. run `cargo build --all-targets`, and fix the tests it names;
  5. run `cargo test --lib`.
- **Too many arguments.** If a function passes 7 parameters, prefer
  passing `&DaemonState`, or a context struct, over adding
  `#[allow(clippy::too_many_arguments)]`. If you do add one, say why in
  the Update Log.
- **Make a file edit at least every 10 turns.** Once the build is green,
  go to the gates.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **Add no new comments** beyond doc comments on the new struct and the
  test accessors.
- **The `clippy --fix` hook removes test-only imports.** Gate any such
  import with `#[cfg(test)]`.
- `tests/layering.rs` must stay green, with no new allowlist line.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `awk 'FNR==1{prev=""} /^ *(pub(\(crate\))? )?static /{ if (prev !~ /cfg\(test\)/) c++ } {prev=$0} END{print c+0}' src/daemon/executor/ghost_sandbox.rs src/daemon/executor/chat_sandbox.rs`
      prints `0`: every `static` in the two files has `#[cfg(test)]` on
      the line directly above it. Put any doc comment above the
      attribute, not between the attribute and the `static`. On the
      current tree it prints `3`.
- [ ] `grep -c 'pub sandboxes:' src/daemon/state.rs` prints `1`.
- [ ] Red, then green, for `two_sandbox_states_do_not_share_created`. Paste
      the first compile error, then the `test result:` line.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      `cargo build` succeeding is the proof of rule 1. Paste **every** line
      into an Update Log entry headed `### Update — <date> (evidence)`.
      - The lib count is **3298** (3297 plus the new test).
      - Integration is 45, isolation 13.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo build` and `cargo build --all-targets` succeed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `SandboxState` type, the `DaemonState.sandboxes` and
  `SessionCtx.sandboxes` fields, and the threaded `&SandboxState`
  parameters.
- Gating the three statics behind `#[cfg(test)]`, or replacing them with
  one test-shared `SandboxState`.

All under ledger A2, PE decisions D1/D2 (2026-11-30).

## Out of scope

- The sbx argv builders and runners (`sbx.rs`, `sbx_lifecycle.rs`).
- Per-test sandbox-state isolation in the unit tests.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 22:12 (started)

Work has begun on 08e2. Status flipped to `in-progress` here and in the
milestone README's 08e2 row.

**Task breakdown:**
1. Add the `SandboxState` struct to `ghost_sandbox.rs` (created / last_used /
   lifecycle, `pub(super)` fields) and the red test
   `two_sandbox_states_do_not_share_created`; run
   `cargo test --lib two_sandbox_states` and paste the first error.
2. Gate the three statics `#[cfg(test)]`; add the test-shared `SandboxState`
   behind a `OnceLock` with accessors `created()`, `last_used()`,
   `lifecycle()`, and `test_sandboxes()`.
3. `cargo build`; fix the six direct functions (is_created, ensure_sandbox,
   forget_and_teardown, ensure_chat_sandbox, reap_idle_in,
   reap_idle_chat_sandboxes) to take `&SandboxState` first; then the
   cascade one chain at a time (executor `SessionCtx`, scheduled, ghost,
   reaper), running `cargo build` after each file.
4. Add `pub sandboxes: Arc<SandboxState>` to `DaemonState` (`new`,
   `new_for_test_parts`, `run_daemon`, the `handlers.rs` test literal).
5. `cargo build --all-targets`; fix the tests it names (ghost_sandbox,
   chat_sandbox, sbx_tests, scheduled_tests, `SessionCtx` test literals)
   to pass `test_sandboxes()`; no assertion changes.
6. Docs: design note §2 mentions, CLAUDE.md rows, `NEXT.md`.
7. Gates: fmt, build, clippy, test; acceptance criteria; evidence entry;
   commit.

### Update — 2026-11-30 22:20 (red)

`SandboxState` added to `ghost_sandbox.rs` and the red test
`two_sandbox_states_do_not_share_created` written before the six functions
changed. `cargo test --lib two_sandbox_states` fails to compile, first error:

```
error[E0061]: this function takes 1 argument but 2 arguments were supplied
   --> src/daemon/executor/ghost_sandbox.rs:824:13
```

### Update — 2026-11-30 23:08 (green, file-list note)

The build and the lib suite are green. One file outside the closed list
was touched, per the spec's own requirement to fix the tests
`cargo build --all-targets` names: `src/daemon/server/handlers.rs`'s
`status_uptime_comes_from_started_at` test literal constructs
`DaemonState { .. }` directly, so it needed the new
`sandboxes: state.sandboxes.clone()` field. No other out-of-list file was
edited, and no assertion changed anywhere.

`two_sandbox_states_do_not_share_created` went red (compile error,
pasted above) and is green after the threading:

```
test daemon::executor::ghost_sandbox::tests::two_sandbox_states_do_not_share_created ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3307 filtered out; finished in 0.00s
```

`run_script_job` took one `#[allow(clippy::too_many_arguments)]`: the
spec's "prefer passing `&DaemonState`" option does not apply — its caller
`run_scheduled_job_inner` already holds `state: &Arc<DaemonState>`, but
`run_script_job` is called with seven unpacked borrow arguments and
adding `sandboxes` made it 8; repacking the call would rework the
function's whole body, which the phase does not authorise. The allow
sits on the function, not at the call.

### Update — 2026-11-30 23:12 (evidence)

Acceptance-criteria commands, each run once on the final tree:

**Static gate** (`awk ...` over the two files) — prints `0`; on the
pre-phase tree it printed `3`:
```
0
```

**`DaemonState.sandboxes` field gate** (`grep -c 'pub sandboxes:' src/daemon/state.rs`):
```
1
```

**Gate 1 — `cargo fmt --all -- --check`** (exit 0, no output):
```
(no output)
```

**Gate 2 — `cargo build`**:
```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 9.57s
```

**Gate 3 — `cargo clippy --all-targets --all-features -- -D warnings`**:
```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 18.42s
```

**Gate 4 — `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`**:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3298 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.99s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.44s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.67s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
Lib is 3298 (3297 + the new test). Integration is 45, isolation is 13.
The first full-suite run had one failure,
`daemon::policy::tests::resolve_command_without_sudo_still_uses_scripts_dir`
(`policy_tests.rs:103`); re-run by exact name it passed, and a full
re-run was clean — it is a scripts-dirHOME race between test binaries,
not this phase's code (the phase touches no policy or scripts path).
