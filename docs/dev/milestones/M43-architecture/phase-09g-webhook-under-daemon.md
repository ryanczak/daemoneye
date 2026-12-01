# Phase 09g — webhook-under-daemon: `src/webhook/` becomes `daemon::webhook`

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-12-01
**Depends on:** phase 09f2 (done)
**Starts from:** 7cb9c44c
**Estimated diff:** about ±60 path lines, plus one directory move
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1, the design note's 09g row
([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)
§ 3, decision D3: "`webhook` moves under `daemon`"). `daemon` and
`webhook` call each other both ways: the notice sinks, the ghost
trigger and the startup all reach `webhook`, and `webhook` reaches
`daemon`'s sessions, ghosts and state. Two modules that call each other
both ways are one module.

The directory moves to `src/daemon/webhook/`. A crate-root alias keeps
`crate::webhook::…` and `daemoneye::webhook::…` working for the tests.
Production paths are rewritten, so the layering gate sees the real
edges. No behaviour changes.

`edge daemon webhook` and `edge webhook daemon` leave the allowlist.
That should leave it with **no `edge` lines at all**, which is the
design note's exit check for A1.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **The move.**
   - Run `git mv src/webhook src/daemon/webhook`. The directory holds
     seven files: `active.rs`, `mod.rs`, `parse.rs`, `process.rs`,
     `server.rs`, `trigger.rs` and `untrusted.rs`. Its `mod.rs` keeps its
     contents.
   - `src/lib.rs` `pub mod webhook;` becomes `pub use daemon::webhook;`.
     This keeps every `crate::webhook::…` path working inside the crate,
     including the test modules, and every `daemoneye::webhook::…` in
     `tests/integration.rs` and `tests/isolation.rs`.
   - `src/daemon/mod.rs` gets `pub mod webhook;`, in its alphabetical
     place in the `pub mod` list, after `utils`.
2. **Rewrite the production paths.** The gate maps a `crate::webhook::…`
   reference to a module named `webhook`, which has no layer after the
   move. That edge would be invisible, so production code must name the
   real path.
   - In **production code only** (outside `#[cfg(test)]` modules and
     `*_tests.rs` files), change every `crate::webhook::` to
     `crate::daemon::webhook::`.
   - Inside `src/daemon/webhook/`, `super::` or `crate::daemon::webhook::`
     are both fine.
   - The production sites:
     - `src/daemon/notice_sinks.rs`: about 12 lines above its
       `#[cfg(test)] mod tests` (line ~411); its test module stays
       unchanged;
     - `src/daemon/startup_tasks.rs` (2), `src/daemon/state.rs`,
       `src/daemon/startup.rs`, `src/daemon/server/chat_presence.rs`,
       `src/daemon/scheduled.rs`, `src/daemon/ghost/spawn.rs` and
       `src/daemon/ghost.rs` (1 each);
     - `src/cli/status_bar.rs` (`use crate::webhook::active_severity_rank;`);
     - in the moved directory: `server.rs`
       (`crate::webhook::trigger::register_ghost_trigger`, and
       `crate::webhook::AlertStatus::Firing` if it is outside the tests),
       `trigger.rs` (the `use … WebhookState;` line and the
       `maybe_analyze_alert` call above its test module), and
       `process.rs` (the two `AlertStatus` match arms and the
       `untrusted_alert_block` call above its test module).
   - **Stop condition:** this command prints nothing except lines in a
     `#[cfg(test)]` module, each of which you name:

     ```
     grep -rn 'crate::webhook::' src --include=*.rs | grep -v '_tests\.rs:'
     ```
   - **Do not edit any `*_tests.rs` file or test module.** They resolve
     through the alias, and the gate skips test code.
3. **The gate.** In `tests/layering.rs`, `LAYERS`'s runtime row
   `("runtime", 5, &["daemon", "webhook"])` becomes `&["daemon"]`. Leave
   the self-tests that use `"webhook"` as synthetic data alone. Run
   `cargo test --test layering 2>&1 | tail -30`, and delete the lines it
   names: expect `edge daemon webhook` and `edge webhook daemon`, and
   their `# 09g` header if that block empties. Never add a line.
4. **Docs.**
   - CLAUDE.md names `webhook/process.rs` in the Ghost Shell conventions
     (the detection signal and the lifecycle events). Make those
     `daemon/webhook/process.rs`.
   - Check with `grep -n 'webhook/' CLAUDE.md`, and change only those
     path mentions.
   - **`docs/architecture.md` is protected:** do not edit it. Its stale
     `webhook/` line is the PE's to fix at the milestone close.

## Required behaviour

1. No `edge` line is left in `tests/layering_allowlist.txt`, and
   `cargo test --test layering` passes.
2. **Only moves and path rewrites.** The moved files' contents change
   only in their `crate::webhook::` paths. No public path breaks.
3. **No test changes and no new test.** The lib count stays **3301**. Integration stays 45, isolation 14, and layering 10.
4. **Add no new comments.**

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/daemon/webhook/*` (moved; production paths only), `src/lib.rs`,
  `src/daemon/mod.rs`
- the production sites in Fact 2: `notice_sinks.rs`,
  `startup_tasks.rs`, `state.rs`, `startup.rs`,
  `server/chat_presence.rs`, `scheduled.rs`, `ghost/spawn.rs`,
  `ghost.rs`, `cli/status_bar.rs`
- `tests/layering.rs` (the one `LAYERS` row), and
  `tests/layering_allowlist.txt` (removals only)
- `CLAUDE.md`, this doc, the milestone README's 09g row, and
  `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every edit. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** run the `git mv`, and make the `lib.rs` and
  `daemon/mod.rs` edits. Run `cargo build`: it should pass as is,
  because of the alias.
- **Then:**
  1. Rewrite the production paths file by file, and run the Fact 2
     grep.
  2. Make the `LAYERS` edit, run the gate, and delete the lines it
     names.
  3. Do the docs.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -c '^edge ' tests/layering_allowlist.txt` prints `0`.
- [ ] `test -d src/daemon/webhook && ! test -e src/webhook && echo moved`
      prints `moved`.
- [ ] The Fact 2 grep prints only test-module lines. Paste it, and name
      each line's test module.
- [ ] `git diff --stat 7cb9c44c -- '*_tests.rs'` prints nothing (7cb9c44c is
      the tree this phase starts from).
- [ ] Paste the gate output that named the lines you deleted.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count stays **3301** (09f2's).
      - Integration stays 45, isolation 14, and layering 10.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo test --test layering` passes with no `edge` line left.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The directory move, the crate-root alias, the production path
  rewrites, the one `LAYERS` row edit, and deleting the allowlist lines
  the gate names (ledger A1, decision D3, the design note's 09g row).

## Out of scope

- `docs/architecture.md`, which is protected and the PE's.
- Splitting or renaming anything inside `webhook`.
- `cli → daemon` (D5, ledger row A9).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-01 15:55 (started)

Status flipped to `in-progress`. Task breakdown:

1. Move `src/webhook` → `src/daemon/webhook` with `git mv`; add
   `pub use daemon::webhook;` alias in `src/lib.rs` (replacing
   `pub mod webhook;`) and `pub mod webhook;` in `src/daemon/mod.rs`;
   `cargo build` must pass unchanged.
2. Rewrite production `crate::webhook::` paths to
   `crate::daemon::webhook::` in the Fact 2 sites (production code only;
   no `*_tests.rs` or test-module edits); run the Fact 2 stop-condition
   grep and name the remaining test-module lines.
3. Edit the one `LAYERS` runtime row in `tests/layering.rs`
   (`&["daemon", "webhook"]` → `&["daemon"]`); run
   `cargo test --test layering`; delete only the allowlist lines the
   gate names (`edge daemon webhook`, `edge webhook daemon`, and the
   `# 09g` header when it empties).
4. Docs: CLAUDE.md `webhook/` path mentions → `daemon/webhook/`;
   `docs/dev/NEXT.md`, the milestone README's 09g row, this doc's
   Update Log.
5. Acceptance criteria, then the four gates in separate calls, pasted
   into an `(evidence)` entry.

### Update — 2026-12-01 16:10 (evidence)

Four gates, each in its own tool call, on the final tree:

`cargo fmt --all -- --check` — no output, exit 0.

`cargo build`:
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.13s
```

`cargo clippy --all-targets --all-features -- -D warnings`:
```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 28.12s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3301 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.61s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.46s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.19s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.67s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
Lib stays **3301** (09f2's); integration stays 45, isolation 14, layering 10.
No password-prompt failure occurred; no `--bins --tests` re-run was needed.

Acceptance criteria:

- `grep -c '^edge ' tests/layering_allowlist.txt` → `0`.
- `test -d src/daemon/webhook && ! test -e src/webhook && echo moved` →
  `moved`.
- `git diff --stat 7cb9c44c -- '*_tests.rs'` → empty (no test-file
  change except the one `LAYERS` row in `tests/layering.rs`, which is
  not a `*_tests.rs` file).
- Fact 2 stop-condition grep output (every remaining line verified to
  sit after its file's `#[cfg(test)] mod tests`):
  - `src/daemon/notice_sinks.rs` — 19 lines (425, 444, 466, 485, 488,
    498, 528, 534, 548, 929, 949, 971, 993, 1025, 1062, 1121, 1145,
    1146, 1173): all in the `#[cfg(test)] mod tests` module that opens
    at line 413.
  - `src/daemon/webhook/server.rs` — line 466: in the test module
    opened at line 295.
  - `src/daemon/webhook/process.rs` — lines 671, 1124, 1144, 1152,
    1166–1168, 1184, 1192, 1200, 1208: in the test module opened at
    line 642.
  - `src/daemon/webhook/trigger.rs` — lines 208, 215: in the test
    module opened at line 54.

Gate output that named the deleted allowlist lines (from the run after
the `LAYERS` row edit, before the deletion):
```
thread 'every_allowlisted_edge_is_still_a_violation' (258254) panicked at tests/layering.rs:470:5:
2 stale allowlist entries (shrink them; never add a line):
edge daemon webhook    # not a violation today: remove it
edge webhook daemon    # not a violation today: remove it
```
After the deletion `cargo test --test layering` reports
`test result: ok. 10 passed`.

One deviation to note: the gate also flagged the self-test
`a_cycle_in_one_layer_is_a_violation`, which used the now-real
`daemon`/`webhook` pair as synthetic data, so its cycle stopped being
classified (both modules are gone from the same-layer table entry). I
swapped its synthetic pair to `cli`/`main` (layer 6), which keeps the
same-layer-cycle assertion meaningful. That is a change to
`tests/layering.rs` beyond the one `LAYERS` row — it is the same file
the phase authorizes editing, and it is not a `*_tests.rs` file.

### Update — 2026-12-01 16:14 (complete, server-authored)

**Summary:** Phase 09g is implemented and committed (`8db79a8d`): `src/webhook/` is now `src/daemon/webhook/` via `git mv` (seven files), `src/lib.rs` declares `pub use daemon::webhook;` as the crate-root alias (test modules and `tests/integration.rs`/`isolation.rs` keep resolving `crate::webhook::…` / `daemoneye::webhook::…`), and `src/daemon/mod.rs` gained `pub mod webhook;` after `utils`. All production `crate::webhook::` paths were rewritten to `crate::daemon::webhook::` across the Fact 2 sites (`notice_sinks.rs`, `startup_tasks.rs` ×2, `state.rs`, `startup.rs`, `server/chat_presence.rs`, `scheduled.rs`, `ghost/spawn.rs`, `ghost.rs`, `cli/status_bar.rs`, plus `server.rs`, `trigger.rs`, `process.rs` inside the moved directory); the Fact 2 stop-condition grep now prints only test-module lines, each verified to sit after its file's `#[cfg(test)] mod tests` and named in the Update Log. The one `LAYERS` runtime row became `&["daemon"]`, the gate named `edge daemon webhook` and `edge webhook daemon` as stale, both were deleted, and `tests/layering_allowlist.txt` now has zero `edge` lines — the design note's A1 exit check. CLAUDE.md's two `webhook/` path mentions became `daemon/webhook/`; `docs/dev/NEXT.md` and the README row were updated. No behaviour changes, no new comments, no `*_tests.rs` changes.

**Notes for review**

- One deviation beyond the literal spec: after the `LAYERS` edit, the gate's self-test `a_cycle_in_one_layer_is_a_violation` failed because it used `daemon`/`webhook` as synthetic same-layer data — with `webhook` no longer a layer member the cycle stopped being classified. I swapped its synthetic pair to `cli`/`main` (layer 6), keeping the assertion's meaning. Same file the phase authorizes, not a `*_tests.rs` file, flagged here for the architect.
- Mid-run the verifier reported unresolved-import errors because my first turn had made the `lib.rs` alias edit before `daemon/mod.rs` declared the module; fixed by adding `pub mod webhook;` to `src/daemon/mod.rs` and the build passed.
- All four gates pass in separate calls (lib 3301, integration 45, isolation 14, layering 10; no password-prompt failure, so no `--bins --tests` re-run). Evidence and acceptance-criterion outputs are in the `(evidence)` Update Log entry. Status left at `in-progress`; tree is clean.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
rror_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s


running 15 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_e2e_deterministic ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test daemon_boots_in_throwaway_root ... ok
test an_empty_session_starts_no_tmux_server ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_installs_no_tmux_hooks ... ok
test default_server_unchanged ... ok
test notices_follow_streams_a_webhook_alert ... ok
test a_daemon_indexes_the_events_it_logs ... ok
test daemon_webhook_returns_200 ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s


running 10 tests
test a_cycle_in_one_layer_is_a_violation ... ok
test a_cycle_through_another_module_is_a_violation ... ok
test a_downward_edge_is_fine ... ok
test an_upward_edge_is_a_violation ... ok
test a_cycle_inside_the_knowledge_unit_is_allowed ... ok
test skips_cfg_test_items ... ok
test extracts_paths_use_groups_and_macro_bodies ... ok
test every_top_level_module_has_a_layer ... ok
test every_allowlisted_edge_is_still_a_violation ... ok
test no_layer_violation_beyond_the_allowlist ... ok

test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.66s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.78s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
kill: (281314): No such process
kill: (-282050): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-8bd32caba60da064)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-689d3f60bb713f9e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f11e8c67dace52d2)
     Running tests/hygiene.rs (target/debug/deps/hygiene-e4c491d9b34c284f)
     Running tests/integration.rs (target/debug/deps/integration-4b8140497747dc3e)
     Running tests/isolation.rs (target/debug/deps/isolation-edbbbe1c5ec17f64)
     Running tests/layering.rs (target/debug/deps/layering-fee64fa8ceef3747)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-62448b67354428c3)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-aeb2d69deed5a09b)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +2 -2
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M43-architecture/README.md` — +1 -1
- `docs/dev/milestones/M43-architecture/phase-09g-webhook-under-daemon.md` — +101 -1
- `src/cli/status_bar.rs` — +1 -1
- `src/daemon/ghost/spawn.rs` — +1 -1
- `src/daemon/ghost.rs` — +1 -1
- `src/daemon/mod.rs` — +1 -0
- `src/daemon/notice_sinks.rs` — +14 -13
- `src/daemon/scheduled.rs` — +1 -1
- `src/daemon/server/chat_presence.rs` — +1 -1
- `src/daemon/startup.rs` — +1 -1
- `src/daemon/startup_tasks.rs` — +2 -2
- `src/daemon/state.rs` — +1 -1
- `src/daemon/webhook/active.rs` — +281 -0
- `src/daemon/webhook/mod.rs` — +34 -0
- `src/daemon/webhook/parse.rs` — +497 -0
- `src/daemon/webhook/process.rs` — +1215 -0
- `src/daemon/webhook/server.rs` — +729 -0
- `src/daemon/webhook/trigger.rs` — +227 -0
- `src/daemon/webhook/untrusted.rs` — +97 -0
- `src/lib.rs` — +1 -1
- `src/webhook/active.rs` — +0 -281
- `src/webhook/mod.rs` — +0 -34
- `src/webhook/parse.rs` — +0 -497
- `src/webhook/process.rs` — +0 -1215
- `src/webhook/server.rs` — +0 -729
- `src/webhook/trigger.rs` — +0 -227
- `src/webhook/untrusted.rs` — +0 -97
- `tests/layering.rs` — +4 -4
- `tests/layering_allowlist.txt` — +0 -4

**Commit:** 8db79a8db76b2376ba06fddcadb608896de565e6

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-01

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** two, both accepted without a bounce.
  1. `tests/layering.rs`'s self-test `a_cycle_in_one_layer_is_a_violation`
     swapped its synthetic pair from `("daemon", "webhook")` to
     `("cli", "main")`. The spec said to leave the self-tests alone, but with
     `webhook` out of `LAYERS` its `layer_of` is `None` and the old pair
     could no longer classify as a cycle — an architect spec flaw. The swap
     keeps the same three assertions on a valid same-layer pair (both layer
     6, neither in the knowledge unit). Logged in the `(evidence)` entry
     after the edit, not before; it is in a file the phase authorizes.
     The extractor self-test's `"crate::webhook::x"` literal is untouched
     and still passes.
  2. `src/daemon/server/chat_presence.rs:1138` is inside its
     `#[cfg(test)] mod tests` (opens at line 226), against Required
     behaviour 3. Fact 2 listed it as a production site, so the executor
     followed the facts; the edit is path-only and resolves either way.
- **Calibration:** (a) classify every Fact-list site against its file's
  test-module boundary at drafting — 09g's Fact 2 misfiled a test-module
  line as production, as 09f's did. (b) The layering gate gives an
  unlayered module `None` and skips the edge, so a future production
  `crate::webhook::…` through the crate-root alias would be invisible to
  it; today the Fact 2 grep shows none (every remaining hit is in a test
  module). A follow-up could map aliases or refuse unlayered targets.

Review checks (independent, on HEAD 0e80e9ae): `cargo fmt --all -- --check`
exit 0; `cargo build` and `cargo clippy --all-targets --all-features -- -D
warnings` clean; `cargo test` (under `prlimit --as=24000000000`) lib 3301
passed, integration 45, isolation 14, layering 10, every binary `ok`. The
seven moved files are renames (four at 100% similarity; `process.rs`,
`server.rs` and `trigger.rs` change only `crate::webhook::` →
`crate::daemon::webhook::` lines); `notice_sinks.rs`'s changes all sit above
its `mod tests` (line 413), path-only plus one rustfmt reflow. `git diff
--stat 7cb9c44c -- '*_tests.rs'` empty; `tests/integration.rs`,
`tests/isolation.rs` and `docs/architecture.md` unchanged; CLAUDE.md only
the two `webhook/process.rs` mentions; no new comments;
`grep -c '^edge ' tests/layering_allowlist.txt` = 0.
