# Phase 13 — ghost-capacity

**Milestone:** M41 — Correctness & reliability
**Status:** review
**Drafted:** 2026-11-27
**Depends on:** 12b
**Estimated diff:** ~180 lines
**Tags:** language=rust, kind=bugfix, size=m

## Goal

Close audit row **A4a**: `max_concurrent_ghosts` is check-then-act across
every spawn site.

- **How the check works today.** `check_ghost_capacity(config)`, in
  `src/daemon/ghost.rs`, only reads
  `stats::get_ghosts_active() < max`. The slot is claimed later, by
  `inc_ghosts_launched()` inside
  `GhostManager::start_session_with_config`, after runbook loads, session
  writes and other awaits.
- **The race.** Two webhooks, two scheduled jobs, or a webhook and a
  `spawn_ghost_shell`, arriving together, can all pass the check before
  any of them increments. The cap is then exceeded.
- **The four check sites:**
  - `spawn_webhook_ghost` (`src/webhook/process.rs`). This one checks
    synchronously, then starts the ghost in a `tokio::spawn`.
  - the scheduled ghost job (`src/daemon/scheduled.rs`);
  - the resume handler (`src/daemon/server/handlers.rs`);
  - `spawn_ghost`, the `spawn_ghost_shell` tool
    (`src/daemon/executor/knowledge/ghost.rs`), which then calls
    `start_spawn_session`.

## Required behaviour

1. **Reserving is atomic.** Add `GhostSlot::try_claim(metrics:
   Arc<DaemonMetrics>, max: usize) -> Option<GhostSlot>` in
   `src/daemon/stats.rs`.
   - It increments `active` (and `launched`) only if `active < max`, in
     one atomic step: a `compare_exchange` / `fetch_update` loop on the
     `active` counter, not a load followed by an add.
   - `max == 0` means no cap: it always claims.
   - The free function
     `crate::daemon::ghost::reserve_ghost_slot(config) -> Option<GhostSlot>`
     calls it on the process-wide metrics. It **replaces**
     `check_ghost_capacity`, which is removed.
2. **Starting a ghost requires a reserved slot.**
   `start_session_with_config` takes a new last parameter,
   `slot: GhostSlot`, so the compiler forces every caller to reserve
   first.
   - It no longer calls `inc_ghosts_launched()`.
   - **On success**, it hands the slot to the run with a new
     `GhostSlot::commit(self)`. `commit` releases nothing: the run's
     existing `GhostSlot::held()` in `trigger_ghost_turn` takes the slot
     over and releases it, exactly as today.
   - **On error**, the slot is dropped. `GhostSlot`'s existing `Drop`
     releases it as `Failed`.
   - `GhostManager::start_session`, the wrapper, takes and forwards the
     slot too.
3. **Every site reserves where it checks today**, and skips with
   today's message, event and `mark_done` when the reservation is
   `None`.
   - The webhook moves its slot into the spawned task.
   - `spawn_ghost` threads its slot through `start_spawn_session`.
   - Early returns between the reservation and the start drop the slot,
     which releases it. Examples: a runbook that fails to load, or a
     refused spawn policy.
4. **Unchanged:**
   - the skip messages and `publish_ghost_event(Skipped)`;
   - `trigger_ghost_turn` and its `held()`;
   - `max_concurrent_ghosts = 0` meaning unlimited;
   - the default cap of 3.

   One stats consequence: a start that fails after its slot was reserved
   now counts as one launched plus one failed. Today it counts as
   nothing. This is accepted.

## Statement of work

**Closed file list:**
- `src/daemon/stats.rs`;
- `src/daemon/ghost.rs`;
- `src/webhook/process.rs`;
- `src/daemon/scheduled.rs`;
- `src/daemon/server/handlers.rs`;
- `src/daemon/executor/knowledge/ghost.rs`;
- `CLAUDE.md`, only the "Concurrency cap" bullet under Ghost Shell
  conventions, which names `check_ghost_capacity`;
- this doc.

Any test in those files that calls `start_session_with_config` or
`start_session` is adapted in place. Pass it
`GhostSlot::try_claim(Arc::new(DaemonMetrics::new()), 0).unwrap()`, or
use the existing `GhostSlot::claim` on a local metrics. If the compiler
names a caller outside the list, that file is authorized for that call
only. Say so in the Update Log.

**Facts you need:**
- **`GhostSlot`'s existing tests** in `stats.rs` (the
  `ghost_slot_finish_*` tests) each build their own
  `Arc::new(DaemonMetrics::new())`, so they never touch the process-wide
  counters. Write the new tests the same way. Never assert on
  `stats::get_ghosts_active()`: other tests start ghosts in parallel.
- **`GhostCounters`' counters are `AtomicUsize`,** and `dec_active`
  already uses `fetch_update`. Use the same tool for the capped
  increment.
- **The two old tests,** `capacity_zero_disables_cap` and
  `capacity_allows_when_under_limit` in `ghost.rs`, test
  `check_ghost_capacity`. Delete them. Their replacements are the new
  `try_claim` tests below; the no-test-removed check names these two as
  the only expected removals.

**Edit order:**
1. **Your first tool call is an edit** that adds `try_claim`, `commit`
   and the four `stats.rs` tests below. Then run
   `cargo test --lib ghost_slot_` once: every test passes.
2. Change `start_session_with_config`'s signature, then follow the
   compiler's errors site by site. Then replace `check_ghost_capacity`
   and update the CLAUDE.md bullet.
3. Run the four gates.

**Budget:** you have **1200 turns**; use them efficiently. The compiler
names every call site, so the change has a natural end point: zero
errors.

## Tests

| Test | File | Asserts |
|---|---|---|
| `ghost_slot_try_claim_refuses_past_the_cap` | `stats.rs` | on a local metrics with `max = 2`: two claims are `Some` and a third is `None`, with `active() == 2`; after one slot is dropped, a claim is `Some` again |
| `ghost_slot_try_claim_zero_max_is_unlimited` | `stats.rs` | `max = 0`: five claims are all `Some`, and `active() == 5` |
| `ghost_slot_try_claim_is_atomic_under_contention` | `stats.rs` | 16 threads start together on a `std::sync::Barrier`, and each calls `try_claim(m, 3)` once and keeps what it gets. Exactly 3 are `Some`, and `active() == 3`. Repeat 200 rounds, each on a fresh metrics |
| `ghost_slot_commit_hands_the_slot_to_the_run` | `stats.rs` | `try_claim` then `commit`: `active()` stays 1. A `GhostSlot::for_metrics(m)` then takes it over, and `finish(Completed)` brings `active()` to 0 with `completed() == 1` |

## Acceptance criteria

- [ ] **All four tests pass.**
- [ ] **Mutation A, pasted as output.** Using an edit, make `try_claim`
      ignore `max`. Run `cargo test --lib ghost_slot_try_claim_refuses_past_the_cap`
      once; it must fail. Undo the mutation with an edit.
- [ ] **Mutation B, pasted as output.** Using an edit, make `commit`
      release the slot, by calling `finish(GhostEnd::Completed)`. Run
      `cargo test --lib ghost_slot_commit_hands_the_slot_to_the_run`
      once; it must fail. Undo the mutation, then run `git diff --stat`.

      **Paste only runs you made**: a run described but not in the
      session log is treated as fabricated.
- [ ] **No check-then-act is left.** Both of these print **0**:
      `grep -rn 'check_ghost_capacity' src CLAUDE.md | wc -l`
      `grep -rn 'inc_ghosts_launched()' src/daemon/ghost.rs | wc -l`
- [ ] **Only the two expected tests were removed.** This prints exactly
      `fn capacity_allows_when_under_limit` and
      `fn capacity_zero_disables_cap`, and nothing else:
      `B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-13-ghost-capacity.md); for f in src/daemon/stats.rs src/daemon/ghost.rs src/webhook/process.rs src/daemon/scheduled.rs src/daemon/server/handlers.rs src/daemon/executor/knowledge/ghost.rs; do LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3307 passed**
      (3305 + 4 − 2).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-13-ghost-capacity.md)`
      names only the files listed above, plus the milestone README,
      `docs/dev/NEXT.md` status mirrors, and any compiler-named caller
      that the Update Log declares.
- [ ] **All four gates pass,** each run once, in four separate tool calls.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Done when the edit-order steps 1 and 2 are complete and
   `cargo build` reports zero errors.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - **each** `test result:` line, copied, not summed;
   - both mutation runs, **as output copied from their tool results**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list:
  - the new `GhostSlot` methods;
  - the new parameter on `start_session_with_config` and
    `start_session`;
  - the removal of `check_ghost_capacity` and its two tests.

## Out of scope

- A slot stranded between a successful start and `trigger_ghost_turn`.
  Every caller triggers right after starting, as today.
- Changing the skip messages or the default cap.
- The per-agent or per-runbook caps.

## Update Log

<!-- entries below this line -->

### Update — 2026-11-28 06:50 (started)

Work on phase 13 has begun: `Status:` flipped to `in-progress` and the
milestone README row updated to match.

**Task breakdown:**

1. **stats.rs — atomic slot reservation.** Add `GhostSlot::try_claim(metrics,
   max) -> Option<GhostSlot>` using a `fetch_update` loop on the `active`
   counter (capped increment; `max == 0` always claims), `GhostSlot::commit`
   (hands the slot to the run, releasing nothing), and `reserve_ghost_slot`
   in `ghost.rs` (on process-wide metrics, replacing `check_ghost_capacity`).
   Write the four `ghost_slot_*` tests (`refuses_past_the_cap`,
   `zero_max_is_unlimited`, `is_atomic_under_contention`,
   `commit_hands_the_slot_to_the_run`) on local metrics. Run
   `cargo test --lib ghost_slot_` — all pass.
2. **Signature change + compiler-guided call-site sweep.** Add the
   `slot: GhostSlot` last parameter to `start_session_with_config` (removing
   its `inc_ghosts_launched()` call; slot is moved into the run on success —
   `commit` — and dropped on error) and to the `start_session` wrapper.
   Follow compiler errors to each call site: `spawn_webhook_ghost` (move the
   slot into the spawned task), `run_scheduled_ghost_job`, the resume
   handler, and `spawn_ghost` → `start_spawn_session`. Each site reserves
   where it checks today and keeps the skip message / event / `mark_done`
   on `None`. Delete `check_ghost_capacity` and its two tests
   (`capacity_zero_disables_cap`, `capacity_allows_when_under_limit`).
   Update the CLAUDE.md "Concurrency cap" bullet.
3. **Acceptance criteria.** Mutation A (`try_claim` ignores `max`) and
   Mutation B (`commit` releases) each run once, pasted as output; both
   greps print 0; comm test-removal check prints only the two expected
   removals.
4. **Gates + evidence.** `cargo fmt --all`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings`,
   `cargo test`, each run once in a separate tool call; paste per-suite
   `test result:` lines into a new Update Log entry; commit.

### Update — 2026-11-28 07:10 (end-to-end verification)

**All four tests pass:**

```
test daemon::stats::tests::ghost_slot_commit_hands_the_slot_to_the_run ... ok
test daemon::stats::tests::ghost_slot_drop_unfinished_releases_as_failed ... ok
test daemon::stats::tests::ghost_slot_finish_failed_releases_once ... ok
test daemon::stats::tests::ghost_slot_try_claim_refuses_past_the_cap ... ok
test daemon::stats::tests::ghost_slot_finish_completed_releases_once ... ok
test daemon::stats::tests::ghost_slot_try_claim_zero_max_is_unlimited ... ok
test daemon::stats::tests::ghost_slot_try_claim_is_atomic_under_contention ... ok
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 3310 filtered out; finished in 0.07s
```

**Mutation A** — `try_claim` made to ignore `max` (`let max = 0;` injected
after the signature; the `max` parameter renamed `_max`):

```
thread 'daemon::stats::tests::ghost_slot_try_claim_refuses_past_the_cap' (2031536) panicked at src/daemon/stats.rs:837:9:
a third claim is refused at the cap
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
failures:
    daemon::stats::tests::ghost_slot_try_claim_refuses_past_the_cap

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3316 filtered out; finished in 0.00s

error: test failed, to rerun pass `--lib`
```

(Undoing it broke the build with the mutation's leftover rename still in
place, which the compiler flagged as `cannot find value max`; fixed by
restoring the original signature. Mutation undone — final code has the
capped `fetch_update`.)

**Mutation B** — `commit` made to release the slot
(`self.finish(GhostEnd::Completed)` instead of `mem::forget`):

```
assertion `left == right` failed: commit releases nothing — the run holds the slot
  left: 0
 right: 1
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
failures:
    daemon::stats::tests::ghost_slot_commit_hands_the_slot_to_the_run

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3316 filtered out; finished in 0.00s

error: test failed, to rerun pass `--lib`
```

Mutation undone; `git diff --stat` after the undo names only the closed
file list plus the milestone README and this doc.

**No check-then-act left:**

```
$ grep -rn 'check_ghost_capacity' src CLAUDE.md | wc -l
0
$ grep -rn 'inc_ghosts_launched()' src/daemon/ghost.rs | wc -l
0
```

**Only the two expected tests removed:**

```
fn capacity_allows_when_under_limit
fn capacity_zero_disables_cap
```

**Counts:** the lib suite reports exactly `3307 passed; 0 failed` (3305 + 4 − 2),
with the other suites at 2/6/19/16/45/13/8/8/0 passed — all green.

**Four gates** (each run once, separate tool calls): `cargo fmt --all` clean;
`cargo build` `Finished dev profile`; `cargo clippy --all-targets
--all-features -- -D warnings` `Finished dev profile`; `cargo test` all
suites `ok` (lib `3307 passed; 0 failed; 10 ignored`).

### Update — 2026-11-28 07:10 (complete, server-authored)

**Summary:** Phase 13 (ghost-capacity) is implemented: `GhostSlot::try_claim` now does a capped `fetch_update` on the active counter in one atomic step (`max == 0` uncapped), `GhostSlot::commit` hands the reserved slot to the run via `mem::forget` so the run's existing `held()` releases it, and `reserve_ghost_slot` replaces `check_ghost_capacity`. `start_session_with_config`/`start_session` take the slot as a last parameter, so the compiler forced every call site (webhook, scheduled, resume handler, `spawn_ghost` → `start_spawn_session`) to reserve first; skip messages, `GhostEvent::Skipped`, and `mark_done` behavior are unchanged, and the two old capacity tests were deleted and replaced by the four spec'd `ghost_slot_*` tests.

**Notes for review:**
- The comm test-removal check prints exactly `capacity_allows_when_under_limit` / `capacity_zero_disables_cap`; both grep checks print 0; the lib suite reports exactly **3307 passed** (3305 + 4 − 2); both mutations were run and pasted in the Update Log (each failed the pinned test as required), and `git diff --stat` names only the closed file list plus the milestone README and the phase doc.
- No compiler-named callers outside the closed list appeared; `start_session_with_config` and the private `start_spawn_session` needed `#[allow(clippy::too_many_arguments)]` (the slot parameter is load-bearing, so removing an argument was not an option — noted in a comment).
- All four gates ran clean in separate tool calls (`fmt`, `build`, `clippy -D warnings`, `test`); everything is committed (`3049e26d`) and the working tree is clean. Status is left at `in-progress` for the server's completion entry.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.12.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 8.69s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
_entry_format ... ok
test g4_briefing_injects_on_next_run ... ok
test g4_briefing_read_and_clear ... ok
test g6_agent_config_roundtrip ... ok
test g6_agent_namespace_field_persisted ... ok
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
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_e2e_deterministic ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test an_empty_session_starts_no_tmux_server ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_boots_in_throwaway_root ... ok
test daemon_installs_no_tmux_hooks ... ok
test daemon_webhook_returns_200 ... ok
test notices_follow_streams_a_webhook_alert ... ok
test default_server_unchanged ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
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

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-f34254dcb21e1c54)
kill: (2069153): No such process
kill: (-2069864): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-18632a18c48b6476)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-7023510f6c414ae4)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3a7d1850da7c457f)
     Running tests/hygiene.rs (target/debug/deps/hygiene-d00332980a1d6212)
     Running tests/integration.rs (target/debug/deps/integration-114787e2edef5d8c)
     Running tests/isolation.rs (target/debug/deps/isolation-2bb0078e3761e48e)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-179868563267a086)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b594b1ed5baf1904)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `docs/dev/milestones/M41-correctness/README.md` — +1 -1
- `docs/dev/milestones/M41-correctness/phase-13-ghost-capacity.md` — +117 -1
- `src/daemon/executor/knowledge/ghost.rs` — +7 -3
- `src/daemon/ghost.rs` — +25 -27
- `src/daemon/scheduled.rs` — +4 -3
- `src/daemon/server/handlers.rs` — +4 -3
- `src/daemon/stats.rs` — +101 -0
- `src/webhook/process.rs` — +3 -2

**Commit:** 3049e26db89a5a98dbb5d64795133ab803c304e8

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).
