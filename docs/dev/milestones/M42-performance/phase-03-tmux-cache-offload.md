# Phase 03 — The tmux poller leaves the runtime

**Milestone:** M42 — Performance & concurrency
**Status:** superseded (PE 2026-11-29: the tmux observer is removed, not optimized; see `docs/design/tmux-reevaluation.md`)
**Drafted:** 2026-11-28
**Depends on:** phase 02
**Estimated diff:** ~300 lines (about 120 production, the rest tests)
**Tags:** language=rust, kind=perf, size=m

## Goal

Close the first half of ledger row **P1**. (Phase 03b is the other half:
`bounded_output`'s thread pair and its 10 ms sleep loop.)

1. **The poller runs tmux on a Tokio worker.** `spawn_cache_poller_task`
   (`src/daemon/startup_tasks.rs`) calls `SessionCache::refresh()`
   (`src/tmux/cache.rs`) directly inside its async loop every 2 s.
   `refresh` makes 4 + N blocking tmux calls (`get_active_pane`,
   `list_panes_detailed`, one `capture_pane` per home pane,
   `session_environment`, `list_windows`), each through
   `crate::process::bounded_output`, so a worker is held for the whole
   cycle.
2. **Every home pane is captured on every cycle**, idle or not.
3. **`get_pane_remote_host`** (`src/daemon/utils/host.rs`) runs
   `tmux display-message` with plain `.output()`, with no timeout, from
   prompt assembly (`src/daemon/prompt.rs`). It needs only the pane's
   `pane_current_command`, which the cache already holds.

**Probed at drafting (tmux 3.6, a private server):**
- `#{window_activity}` advances on output, in whole seconds, per
  **window**.
- **`#{pane_activity}` prints nothing.** `list_panes_detailed` parses it
  into `RichPaneInfo.last_activity`, which is therefore always `0`
  ("unknown" in `shell::status::classify`). That bug is **out of scope**
  here (see below), but it means `last_activity` cannot be the skip
  signal.

## Required behaviour

- **Off the workers.** The poller's cycle runs `refresh` through
  `tokio::task::spawn_blocking`, or through the existing
  `crate::process::off_runtime` helper, and awaits it. It is still
  supervised, and it still logs `cache_refresh_error` on `Err`.
- **Skip idle panes.**
  - `list_panes_detailed` also reads `#{window_activity}`: append it as
    the **last** format field, and raise `splitn` by one.
  - The cache records the wall-clock second of each pane's last capture
    in its own map on `SessionCache` (for example
    `captured_at: RwLock<HashMap<String, u64>>`, evicted with the pane).
    **Not** a `PaneState` field: 36 struct literals build `PaneState`.
  - A home pane is captured when any of these holds:
    - it is new to the cache;
    - its window's activity is **at or after** the second of its last
      capture (`>=`, not `>`: activity resolves to whole seconds, so
      output in the same second as a capture must still recapture);
    - its last capture is 30 s or more old (a safety net for changes
      that touch no activity, such as a resize).
  - Otherwise its cached buffer is kept and no `capture-pane` runs.
  - The decision is a **pure function** that tests can call without
    tmux.
- **The remote host comes from the cache.**
  - `get_pane_remote_host` keeps its name and moves to taking the cache:
    `get_pane_remote_host(cache: &SessionCache, pane_id: &str)`.
  - It reads the cached `current_cmd` and runs no subprocess. The result
    is the same mapping as today: `ssh`, `mosh-client` or `mosh` give
    `Some("remote (via <cmd>)")`, and anything else gives `None`.
  - An uncached pane gives `None`.
  - `prompt.rs` passes `ctx.cache`.
  - Keep the name: `get_pane_remote_host_still_has_its_callers` in
    `src/daemon/executor/file_ops/ops_tests.rs` greps for it.
- **A counted seam** (decision 1's measurement):
  - `bounded_output_with` (`src/process.rs`) records each call: whether
    it ran on a Tokio **worker**, and its argv.
  - "On a worker" means two things: `tokio::runtime::Handle::try_current().is_ok()`,
    **and** the thread is not inside a marked offload.
  - A blocking-pool thread also has a current handle, so the offload has
    to mark itself. Use a `thread_local!` `Cell<bool>`, set for the
    duration of the closure that `off_runtime` / the poller's
    `spawn_blocking` runs.
  - The record list is `#[cfg(test)]`, and the thread-local flag may be
    always-on (it is one TLS write).

## Statement of work

**Closed file list:**
- `src/daemon/startup_tasks.rs`: the poller's cycle;
- `src/tmux/cache.rs`: the capture-second map, the skip decision, and
  `refresh` using it;
- `src/tmux/pane.rs`: `RichPaneInfo` and `list_panes_detailed` gain
  `window_activity`;
- `src/process.rs`: the offload marker and the test-only record;
- `src/daemon/utils/host.rs`: and `src/daemon/prompt.rs`, the cached
  remote host;
- tests: `src/tmux/cache_tests.rs`, plus a new test next to the poller
  (in `startup_tasks.rs`'s test module, or a new
  `src/daemon/startup_tasks_tests.rs`);
- the `RichPaneInfo` struct literals the compiler names for the new
  field (there are two; list them in the Update Log);
- `CLAUDE.md`: the `src/tmux/cache.rs, cache_format.rs` row, one clause
  on the skip rule;
- this doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

If you find you need another file, write down why in the Update Log
before you edit it.

**Facts (verified at drafting; don't re-derive them):**
- `get_active_pane(session)` (`src/tmux/session.rs`) runs
  `tmux display-message -t <session> -p #{pane_id}` through
  `bounded_output`, so the session name is in its argv. With no tmux
  server, it fails fast and `refresh` returns `Err` at once. **That is
  enough for the seam test**, which needs no tmux server: set a unique
  session name (for example `de-p03-probe-<pid>`) with
  `SessionCache::set_session` or the existing setter, run one poller
  cycle, and look for that name in the recorded argv.
- `supervise(name, shutdown, factory)` (`src/daemon/mod.rs`) restarts
  the future on panic. Keep the poller under it.
- `crate::test_home()` returns `(TestHomeGuard, tempfile::TempDir)`;
  bind both. `log_event` asserts that a test holds it, and the poller
  logs `cache_refresh_error`.
- `cache_tests.rs`'s `test_pane(session)` builds a `PaneState`; reuse it.
  `SessionCache::new(session)` and `set_session(name)` exist.

**Edit order:**
1. **First edit by turn 5:** the `window_activity` field on
   `RichPaneInfo` plus the parse in `pane.rs`. Then build, and fix the
   two struct literals the compiler names.
2. **Tests first**, no production behaviour change yet. Suggested names
   (you may rename them; list the final names in the Update Log):
   - `idle_panes_are_not_recaptured`: four home panes captured at second
     `t`, with window activity before `t` and `now = t + 5`. The
     decision captures **none**.
   - `same_second_activity_recaptures`: activity equal to the capture
     second captures that pane.
   - `new_and_stale_panes_are_captured`: a pane missing from the cache,
     and one whose capture is 30 s old, are both captured.
   - `the_cache_poller_runs_no_tmux_on_a_worker`: a
     `#[tokio::test(flavor = "multi_thread")]`. One poller cycle with
     the probe session name. At least one recorded call carries the
     name (the positive control), and none of those calls is marked
     on-worker.
   - `remote_host_reads_the_cached_command`: an `ssh` pane gives
     `Some("remote (via ssh)")`, a `bash` pane gives `None`, and an
     unknown pane gives `None`.

   The skip tests call your pure decision function; give it a stub
   returning "capture all" for now, so they compile and fail.
3. **Red run, once, before the production change:**
   `cargo test --lib -- tmux::cache daemon::startup_tasks remote_host 2>&1 | grep -E '^test |^test result:|panicked'`
   (adjust the filters to your test paths, and say so). Expect these to
   fail: `idle_panes_are_not_recaptured`, `same_second…` (if your stub
   already passes it, say so), `the_cache_poller_runs_no_tmux_on_a_worker`
   and `remote_host…`. Paste the output **as it came out**.
4. **The production change.**
5. **Green run:** the same command, once. Paste it.
6. **Mutation run, once.** Call `c.refresh()` directly in the poller
   loop again (the old shape). Run the poller test alone by its full
   path, paste the output, restore the call, and show
   `git diff src/daemon/startup_tasks.rs`.
7. `CLAUDE.md`, then the gates.

**Running commands (lessons from phase 02):**
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo test` and
  `cargo clippy` call.
- **Never** background a command (`nohup … &`) and then poll it.
- A run that ends at **exactly** its timeout is a **hang**, not a slow
  test. Look for a `join`, `recv`, lock or `.await` that cannot return.
  Never raise the timeout.
- Make a file edit at least every 10 turns.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 150. Don't re-read a file you already have.

## Acceptance criteria

- [ ] **Off the worker:**
      `grep -cE 'spawn_blocking|off_runtime' src/daemon/startup_tasks.rs`
      prints at least `1`, where today it prints `0`.
- [ ] **No subprocess in the remote-host helper:**
      `grep -c 'Command::new' src/daemon/utils/host.rs` prints `0`, where
      today it prints `1`.
- [ ] **The activity field:**
      `grep -c 'window_activity' src/tmux/pane.rs` prints at least `2`,
      where today it prints `0`.
- [ ] **Red run pasted** (step 3), made before the production change, in
      the session's turn order.
- [ ] **Green run pasted** (step 5).
- [ ] **Mutation run pasted** (step 6): the poller test fails with the
      direct call, and the line is restored.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log, and its caption must say what the
      run was (`WORKFLOW.md` § "Red and mutation runs: three checks at
      review").
- [ ] **Counts:** the lib suite reports exactly **3366 + N passed**, where
      N is the number of tests you added (state N). No `#[test]` line is
      deleted.
- [ ] **Preserved:** every existing `cache_tests.rs` test and
      `get_pane_remote_host_still_has_its_callers` pass.
- [ ] **Closed file list:** `git diff --stat` against this doc's drafting
      commit names only the files listed above, and the struct-literal
      fix-ups are listed in the Update Log.
- [ ] **No new `unwrap()` / `expect()` / `panic!` in production code**, no
      `#[allow]`, and no `TODO`, `dbg!` or `println!` added to production
      code.
- [ ] **All four gates pass,** each run once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`;
      - `cargo build`;
      - `cargo clippy --all-targets --all-features -- -D warnings`;
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`.

      Paste **every** line that last command prints. If the only failure
      is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`,
      paste it, re-run that one test once by its exact name and paste
      that, then run `cargo test --bins --tests` once and paste that.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Edit-order steps 1–6. Done when the red, green and
   mutation runs are pasted and the mutation is restored.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls and paste each `test result:` line into a new Update Log entry.
   Done when the entry is written and the tree is committed.

## Authorizations

- The new `window_activity` field and its parse, and the capture-second
  map on `SessionCache`.
- The offload marker in `process.rs` and its test-only record.
- `get_pane_remote_host`'s new signature.
- The temporary, reverted mutation.

## Out of scope

- **`bounded_output`'s thread pair and sleep loop.** That is phase 03b.
- **`#{pane_activity}` being empty**, and so `last_activity` always
  `0`. Do not switch `last_activity` to the window's activity: that
  changes `classify`'s idle reporting, which is a separate decision.
- The other tmux calls made from handlers (prompt assembly's
  `other_sessions_context`, `client_dimensions` and so on). Phase 09
  moves prompt assembly off the workers.
- `docs/architecture.md`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-29 (held by PE decision)

The PE asked for a re-evaluation of how DaemonEye integrates with tmux. In
1.x tmux was the dataplane; in 2.x the PTY is. Code for tmux features that
will not be used should not be carried. Optimizing the poller first could
be wasted work, so the architect stopped the run at turn 115, on the PE's
instruction. Its partial diff is kept in `git stash` as "M42 phase-03
partial (stopped 2026-11-29 for tmux re-evaluation)". The stash holds:
- the offload marker and test-only record in `process.rs`;
- `window_activity` in `pane.rs`;
- the capture-second map and a stubbed `should_capture_pane` in
  `cache.rs`.

It has no tests and no gates. Phases 03 and 03b are held until the PE
decides the tmux scope.

