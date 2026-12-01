# Phase 08d — run-registry: one `RunRegistry` owns the four run maps; the free functions delegate to it; `DaemonState.runs`

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 08c3 (done)
**Estimated diff:** about ±250 lines in `src/daemon/run/`, plus the
`DaemonState` field
**Tags:** language=rust, kind=refactor, size=m

## Goal

Ledger row A2, the design note's "08d runs" row
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1/D2, 2026-11-30). That row is split in two at drafting,
the way 08b/08b2 were:
- **08d** (this phase) builds the type and moves the code;
- **08d2** threads `state.runs` to the call sites, and makes the global
  test-only.

The run machinery keeps four process-wide statics:
- `ACTIVE` (session → run) and `DOORS` (run → cancel door), in
  `src/daemon/run/active.rs`;
- `REGISTRY` (run → cancel handle), in `src/daemon/run/cancel.rs`;
- `PAUSES` (run → pause/typed state), in `src/daemon/run/pause.rs`.

Seventeen free functions and two drop guards
(`ActiveRunGuard`, `RunCancelGuard`) reach them.

This phase:
- introduces one type, `RunRegistry`, that owns all four maps;
- turns the free functions' bodies into `RunRegistry` methods;
- has the guards hold the registry they were made from;
- replaces the four statics with **one** global `RunRegistry`, which the
  free functions delegate to;
- adds the `DaemonState.runs` field (in production, a clone of that
  global).

**Behaviour is unchanged.** No caller outside `src/daemon/run/` changes,
except the state construction.

## Facts (pre-verified 2026-11-30 — do not re-derive)

- **The free functions,** all re-exported from `src/daemon/run/mod.rs`:
  - `active.rs`: `mark_cancel_door`, `take_cancel_door`,
    `register_active`, `run_for_session`, `cancel_session`,
    `cancel_owner_run`. Private helpers: `owner_run` (`pub(super)`),
    `owner_session` and `cancel_through`.
  - `cancel.rs`: `register_run`, `cancel_run`, and `watch_stop_sentinel`,
    which reads `registry()` directly to see whether the run is still
    registered.
  - `pause.rs`: `pause_run`, `resume_run`, `is_paused`,
    `take_pause_notice`, `note_typed`, `take_typed_notice`,
    `note_owner_typed`, `pause_owner_run`, `resume_owner_run`, and
    `clear_pause` (`pub(super)`).
- **The drop guards:**
  - `ActiveRunGuard::drop` removes the session from `ACTIVE`, then the
    run's `DOORS` entry, then calls `clear_pause`;
  - `RunCancelGuard::drop` removes the run from `REGISTRY`.
- **The shape to build.** In a new file `src/daemon/run/registry.rs`:
  - `#[derive(Clone, Default)] pub struct RunRegistry(Arc<RunMaps>)`;
  - `RunMaps` holds four `Mutex<HashMap<…>>` fields: `active`, `doors`,
    `cancels` and `pauses`, with the same key and value types as today.
    `PauseEntry` and `RunCancelHandle` keep their files, so make whatever
    the fields name `pub(super)`.
  - `pub(crate) fn global() -> &'static RunRegistry`, over **one**
    `OnceLock<RunRegistry>`.
  - Each of `active.rs`, `cancel.rs` and `pause.rs` keeps its code in an
    `impl RunRegistry { … }` block in that same file. Each free function
    becomes a method with the same name, signature and doc comment, and
    takes `&self`.
  - The free function stays, with its doc comment, as a one-line
    delegation, `global().<method>(…)`.
  - The private helpers become private methods.
  - `ActiveRunGuard` and `RunCancelGuard` gain a `registry: RunRegistry`
    field, and `drop` uses it.
- **`watch_stop_sentinel(id, poll)`** becomes a method too, and the free
  function delegates. Its "is the run still registered" check reads
  `self`'s cancels map.
- **`DaemonState`** (`src/daemon/state.rs`):
  - add `pub runs: crate::daemon::run::RunRegistry`;
  - `DaemonState::new` takes it as a parameter, after `alerts`;
  - `run_daemon` (`src/daemon/startup.rs`) passes
    `crate::daemon::run::global().clone()`, the same instance the free
    functions use;
  - `new_for_test_parts` builds `RunRegistry::default()`;
  - the struct-literal construction in `src/daemon/server/handlers.rs`'s
    tests gets `runs: state.runs.clone()`.

  `cargo build --all-targets` names any other construction.
- **`tests/layering.rs`:** `run` is inside `daemon`, so no edge changes.

## Required behaviour

1. **One global, not four.** `ACTIVE`, `DOORS`, `REGISTRY` and `PAUSES`
   are gone, replaced by one `OnceLock<RunRegistry>` in `registry.rs`.
   Every free function's behaviour is byte-for-byte what it was. Locks are
   taken in the same order, and the guards remove the same entries in the
   same order.
2. **Two registries are independent.** Add the test
   `two_run_registries_do_not_share_runs` to `registry.rs`:
   - `register_run` and `register_active` on registry A;
   - registry B's `run_for_session` is `None`, and `cancel_run` returns
     `false`;
   - A's `cancel_session` returns `true`;
   - dropping A's guards empties A.

   **Red first:** write it before the methods exist, so it fails to
   compile. Paste the first error line.
3. **`DaemonState.runs` exists,** and production fills it from `global()`.
   Nothing reads it yet; 08d2 threads it.
4. **No other test changes.** The existing tests in `active.rs`,
   `cancel.rs` and `pause.rs` call the free functions, and pass unchanged.
5. **Docs.** The design note § 2's line naming `ACTIVE`, `DOORS`,
   `run::cancel::REGISTRY` and `PAUSES` gets "(one `RunRegistry` global
   since 08d; `DaemonState.runs`)". Nothing else.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/daemon/run/registry.rs` (new), `src/daemon/run/active.rs`,
  `src/daemon/run/cancel.rs`, `src/daemon/run/pause.rs`,
  `src/daemon/run/mod.rs`
- `src/daemon/state.rs`, `src/daemon/startup.rs`, and the test
  `DaemonState` literals that `cargo build --all-targets` names
- `docs/design/m43-daemon-state.md`, this doc, the milestone README's
  08d row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts list every symbol.
- **Edit 1, by turn 3:** create `registry.rs` with the struct, the
  `global()` and the red test. Add `mod registry;` and
  `pub use registry::RunRegistry;` to `run/mod.rs`. Run
  `cargo test --lib two_run_registries`, and paste the first error.
- **Then:**
  1. move `cancel.rs` into its `impl` block, and run `cargo build`;
  2. then `active.rs`, with `cargo build`;
  3. then `pause.rs`, with `cargo build`;
  4. then the `DaemonState` field;
  5. then `cargo build --all-targets`;
  6. then `cargo test --lib run::`.
- **Make a file edit at least every 10 turns.** Once the build is green,
  go to the gates; don't re-read finished files.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **Add no new comments,** beyond doc comments on the new struct and
  `global()`.
- **The `clippy --fix` hook removes test-only imports.** Gate any such
  import with `#[cfg(test)]`.
- `tests/hygiene.rs` caps a production file at 800 lines. `registry.rs`
  stays small, because the code stays in its three files.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -rn 'static ACTIVE\|static DOORS\|static REGISTRY\|static PAUSES' src/daemon/run/`
      prints nothing.
- [ ] `grep -c 'OnceLock<RunRegistry>' src/daemon/run/registry.rs` prints `1`.
- [ ] `grep -c 'pub runs:' src/daemon/state.rs` prints `1`.
- [ ] Red, then green, for `two_run_registries_do_not_share_runs`. Paste
      the first compile error, and then the `test result:` line.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count is **3295** (3294 plus the new test).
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
   `cargo build --all-targets` succeeds and `cargo test --lib run::`
   passes.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `RunRegistry` type, the `registry.rs` file, and the
  `DaemonState.runs` field (ledger A2; PE decisions D1/D2, 2026-11-30).

## Out of scope

- Changing any caller outside `src/daemon/run/`. That is 08d2.
- Gating the global behind `#[cfg(test)]`. That is 08d2.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-01 03:25 (started)

Work on phase 08d has begun: status flipped to `in-progress`, README row
updated. Task breakdown:

1. Create `src/daemon/run/registry.rs`: `RunRegistry(Arc<RunMaps>)` with
   `RunMaps { active, doors, cancels, pauses }`, `global()` over one
   `OnceLock<RunRegistry>`, and the red test
   `two_run_registries_do_not_share_runs`. Wire `mod registry;` +
   `pub use registry::RunRegistry;` into `run/mod.rs`. Run
   `cargo test --lib two_run_registries`, paste the first error.
2. Move `cancel.rs` free functions into `impl RunRegistry` (same file);
   free functions delegate to `global()`. `cargo build`.
3. Move `active.rs` the same way; `ActiveRunGuard` gains a
   `registry: RunRegistry` field. `cargo build`.
4. Move `pause.rs` the same way; `PauseEntry` becomes `pub(super)`.
   `cargo build`.
5. Add `DaemonState.runs`, parameter to `DaemonState::new` (after
   `alerts`), `run_daemon` passes `global().clone()`,
   `new_for_test_parts` builds `RunRegistry::default()`; fix any other
   construction sites `cargo build --all-targets` names.
6. Doc touch: design note § 2's 08d row gets "(one `RunRegistry` global
   since 08d; `DaemonState.runs`)"; milestone README 08d row and
   `docs/dev/NEXT.md` updated at completion.
7. Acceptance-criteria greps, four gates (four separate calls,
   `timeout_secs: 600`), `(evidence)` Update Log entry, `cargo fmt --all`,
   commit.

### Update — 2026-12-01 03:45 (evidence)

Red first: `cargo test --lib two_run_registries` before the methods
existed failed with

```
error[E0599]: no method named `register_run` found for struct `run::registry::RunRegistry` in the current scope
```

Green after the `impl RunRegistry` blocks landed:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3304 filtered out; finished in 0.00s
```

Acceptance-criteria greps (run once, on the final tree):

```
$ grep -rn 'static ACTIVE\|static DOORS\|static REGISTRY\|static PAUSES' src/daemon/run/
(no output, exit 1)
$ grep -c 'OnceLock<RunRegistry>' src/daemon/run/registry.rs
1
$ grep -c 'pub runs:' src/daemon/state.rs
1
```

Four gates, four separate calls, each `timeout_secs: 600`:

`cargo fmt --all -- --check` — no output, exit 0.

`cargo build`:

```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.18s
```

`cargo clippy --all-targets --all-features -- -D warnings`:

```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 26.15s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3295 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.35s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.42s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.36s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.66s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Lib count is 3295 (3294 + the new test) as the phase doc pins; integration
45, isolation 13. No failures anywhere.
