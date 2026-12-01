# Phase 09b3 — ipc-vocabulary: `ToolPolicy` and the run vocabulary move into `ipc`

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-30
**Depends on:** phase 09b2 (done)
**Estimated diff:** about ±1100 lines, nearly all moved. Two files move
whole and one is split.
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1, the last slice of the design note's "09b leaf inversions"
row ([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)
§ 3: "`ToolPolicy`, a data type with `permits()`, moves to `ipc_types`" and
"`RunResult` moves down, to `agents::mailbox` or `ipc_types`").

Two type sets move into child modules of `ipc` (layer 2):
- **`ToolPolicy`** moves because `ipc_types::GhostConfig` carries one.
- **The run vocabulary** (`RunId`, `RunResult` and friends) moves because
  `agents::mailbox` stores a `RunResult`.

Every old path keeps working through a re-export. No behaviour changes.
When this phase is done, the gate `tests/layering.rs` no longer needs
these two lines of `tests/layering_allowlist.txt`:

```
edge agents daemon
edge ipc agents
```

## Facts (pre-verified 2026-11-30 — do not re-derive)

**Child modules of `ipc`.** `src/ipc.rs` is a file module, so a child
declared in it as `pub mod tool_policy;` lives at `src/ipc/tool_policy.rs`.
The directory `src/ipc/` does not exist yet. The gate maps every
`src/ipc/…` file to `ipc`, so `tests/layering.rs` needs **no** change.
Do not add a new top-level module: the gate's layer table does not know
one.

1. **`ipc ↔ agents`.**
   - `src/ipc_types.rs` `GhostConfig.tool_policy` names
     `crate::agents::ToolPolicy`.
   - `src/agents/policy.rs` (`ToolPolicy`, `format_tool_restriction_block`
     and its tests) depends only on `anyhow` and `serde`. Move it whole:
     `git mv src/agents/policy.rs src/ipc/tool_policy.rs`.
   - `src/ipc.rs` gets `pub mod tool_policy;`.
   - `ipc_types.rs` names `crate::ipc::tool_policy::ToolPolicy`.
   - In `src/agents/mod.rs`, `pub mod policy;` becomes
     `pub use crate::ipc::tool_policy as policy;`. Its
     `pub use policy::ToolPolicy;` stays. So every
     `crate::agents::policy::…` and `crate::agents::ToolPolicy` path keeps
     working, including `tests/integration.rs`'s
     `daemoneye::agents::policy::…`.
2. **`agents → daemon`.**
   - The only production reference is `src/agents/mailbox.rs`'s
     `pub run: Option<crate::daemon::run::RunResult>`. The other
     `crate::daemon::run` uses in `mailbox.rs` are in its tests, which
     the gate skips.
   - The run vocabulary depends only on `anyhow`, `serde` and `uuid`. It
     is:
     - `src/daemon/run/mod.rs` from the top through the end of its
       `#[cfg(test)] mod tests` block, just before `mod active;`. That
       covers `RunId`, `RUN_ID_LEN`, `RunKind`, `Briefing`,
       `MAX_BRIEFING_FILES`, `MAX_BRIEFING_ATTEMPT_CHARS`,
       `BudgetDimension`, `Budget`, `BUDGET_DIMENSION_ORDER`, `RunState`
       and their tests;
     - all of `src/daemon/run/result.rs`: `RunStatus`, `CancelReason`,
       `Cancellation`, `RunResult`, `impl Briefing` and its tests.
   - No sibling under `src/daemon/run/` touches a private item of these
     types (the `Budget` `*_spent` fields, `RUN_ID_LEN`, `RunId`'s tuple
     field).
   - The move:
     - **Create `src/ipc/run.rs`** holding that leading part of
       `daemon/run/mod.rs`, byte for byte, including its `//!` header and
       its tests, then `mod result;` and
       `pub use result::{CancelReason, Cancellation, RunResult, RunStatus};`.
     - `git mv src/daemon/run/result.rs src/ipc/run/result.rs`. Its
       `use super::{…}` still resolves. Its test-module
       `use crate::daemon::run::BudgetDimension;` resolves through the
       re-export below, so leave it.
     - `src/ipc.rs` gets `pub mod run;`.
     - `src/daemon/run/mod.rs` keeps only:
       - a one-line `//!` header naming the move;
       - its `mod …;` declarations, minus `mod result;`;
       - its `pub use` lines, with the `result::` line replaced by
         `pub use crate::ipc::run::{Briefing, Budget, BudgetDimension, BUDGET_DIMENSION_ORDER, CancelReason, Cancellation, MAX_BRIEFING_ATTEMPT_CHARS, MAX_BRIEFING_FILES, RunId, RunKind, RunResult, RunState, RunStatus};`.

       Siblings' `super::RunId` etc. and every
       `crate::daemon::run::…` path keep working.
     - `mailbox.rs` names `crate::ipc::run::RunResult`.

**The gate.** Delete the two allowlist lines above. `cargo test --test layering`
then passes. If a line is still needed, the gate prints the remaining
reference; fix that reference rather than keeping the line.

**Docs.** `CLAUDE.md` has a `src/agents/policy.rs` row. Change its path to
`src/ipc/tool_policy.rs`, and add "(re-exported as `agents::policy`)".
`git grep -n 'daemon/run/mod.rs\|run/result.rs' CLAUDE.md` shows whether
a run row names the moved files. If one does, add "(the vocabulary is
`src/ipc/run.rs` since M43 09b3)".

## Required behaviour

1. **The two allowlist lines are gone,** and `cargo test --test layering`
   passes.
2. **Only moves.** No moved item's body or doc comment changes. No
   public path breaks. **One exception:** a doc-comment intra-doc link
   that no longer resolves after the move may be re-pointed to its full
   `crate::…` path.
3. **No test changes.** Moved tests move byte for byte. The lib test
   count stays the same.
4. **Add no new comments,** beyond the one-line `//!` header in
   `daemon/run/mod.rs`. `tests/hygiene.rs` stays green, with its
   allowlist unchanged.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/ipc.rs`, `src/ipc_types.rs`, and the new `src/ipc/tool_policy.rs`,
  `src/ipc/run.rs` and `src/ipc/run/result.rs`
- `src/agents/mod.rs`, `src/agents/mailbox.rs`, `src/daemon/run/mod.rs`
- `tests/layering_allowlist.txt`, `CLAUDE.md`, this doc, the milestone
  README's 09b3 row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** delete the two allowlist lines. Run
  `cargo test --test layering 2>&1 | tail -20`, and keep its output as
  your checklist.
- **Then:**
  1. Do move 1 with `git mv`, plus the three small edits. Run
     `cargo build`.
  2. Do move 2. Write `src/ipc/run.rs` with the Write tool, as a copy of
     the leading part of `daemon/run/mod.rs`. Read that part in chunks of
     at most 200 lines.
  3. Then `git mv` the result file, and cut `daemon/run/mod.rs` down.
     Run `cargo build`.
  4. Run `cargo test --test layering 2>&1 | tail -5`.
- **Check the copy.** Before you cut `daemon/run/mod.rs`, run
  `git show HEAD:src/daemon/run/mod.rs | head -n <N> | diff - <(head -n <N> src/ipc/run.rs)`,
  where `<N>` is the line before `mod active;`. It must print nothing.
  Paste the command and its empty output.
- **Make a file edit at least every 10 turns.**
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. `git mv` is allowed for the two
  whole-file moves. Never run `git stash`, `git checkout` or `git reset`.
- **The `clippy --fix` hook removes imports that only tests use.** Gate
  any such import with `#[cfg(test)]`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -cE '^edge (agents daemon|ipc agents)$' tests/layering_allowlist.txt`
      prints `0`.
- [ ] `test -f src/ipc/tool_policy.rs && test -f src/ipc/run.rs && test -f src/ipc/run/result.rs && ! test -f src/agents/policy.rs && ! test -f src/daemon/run/result.rs && echo moved`
      prints `moved`.
- [ ] `grep -c 'pub struct RunId\|pub struct Budget\b\|pub struct RunResult' src/ipc/run.rs src/ipc/run/result.rs src/daemon/run/mod.rs`
      shows `src/daemon/run/mod.rs:0`.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count is unchanged from 09b2's evidence (3298 unless 09b2
        changed it).
      - Integration stays 45, isolation 13, and layering 10.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo test --test layering` passes with the two lines gone.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The two module moves into `ipc`, their re-exports, the
  `agents::policy` module alias, and deleting the two allowlist lines
  (ledger A1; PE decisions D1–D4, 2026-11-30).

## Out of scope

- Renaming any type or path.
- The rest of `daemon::run` (registry, turn log, records), which stays in
  `daemon`.

## Update Log

<!-- entries appended below this line -->
### Update — 2026-12-01 00:18 (started)

Status flipped to `in-progress`; milestone README row updated. Work has begun.

**Task breakdown:**
1. Edit 1: delete the two allowlist lines (`edge agents daemon`, `edge ipc agents`) from `tests/layering_allowlist.txt`; run `cargo test --test layering` to record the remaining references as a checklist.
2. Move 1: `git mv src/agents/policy.rs src/ipc/tool_policy.rs`; add `pub mod tool_policy;` to `src/ipc.rs`; repoint `ipc_types.rs` to `crate::ipc::tool_policy::ToolPolicy`; alias `pub mod policy;` → `pub use crate::ipc::tool_policy as policy;` in `src/agents/mod.rs`. `cargo build`.
3. Move 2: write `src/ipc/run.rs` as a byte-for-byte copy of the leading part of `src/daemon/run/mod.rs` (through the `#[cfg(test)] mod tests` block, with `mod result;` → re-export of `result::{…}`); read `daemon/run/mod.rs` in ≤200-line chunks for the copy.
4. `git mv src/daemon/run/result.rs src/ipc/run/result.rs`; cut `src/daemon/run/mod.rs` down to a one-line `//!` header, its `mod …;` declarations (minus `mod result;`), and its `pub use` lines with the `result::` line replaced by the re-export from `crate::ipc::run::{…}`. Verify the copy with `git show HEAD:src/daemon/run/mod.rs | head -n <N> | diff - <(head -n <N> src/ipc/run.rs)`. `cargo build`.
5. Point `src/agents/mailbox.rs` at `crate::ipc::run::RunResult`.
6. Docs: `CLAUDE.md` policy row path change + "(re-exported as `agents::policy`)"; check run rows via `git grep`; `docs/dev/NEXT.md`; phase doc + milestone README rows are server-owned beyond this entry's start flip.
7. Acceptance criteria on the final tree; four gate runs in four separate tool calls into an `(evidence)` entry.

### Update — 2026-12-01 00:32 (evidence)

**Acceptance criteria, run once on the final tree:**

- `grep -cE '^edge (agents daemon|ipc agents)$' tests/layering_allowlist.txt` → `0`
  (grep exits 1 on zero matches; the count printed is `0`).
- `test -f src/ipc/tool_policy.rs && test -f src/ipc/run.rs && test -f src/ipc/run/result.rs && ! test -f src/agents/policy.rs && ! test -f src/daemon/run/result.rs && echo moved` → `moved`
- `grep -c 'pub struct RunId\|pub struct Budget\b\|pub struct RunResult' src/ipc/run.rs src/ipc/run/result.rs src/daemon/run/mod.rs` →
  ```
  src/ipc/run.rs:2
  src/ipc/run/result.rs:1
  src/daemon/run/mod.rs:0
  ```

**Copy check** (before cutting `daemon/run/mod.rs`; N = 489, the line before `mod active;`):

`git show HEAD:src/daemon/run/mod.rs | head -n 489 | diff - <(head -n 489 src/ipc/run.rs)` → no output (`IDENTICAL`).

**Gates — four separate runs, final tree:**

`cargo fmt --all -- --check` → no output, exit 0.

`cargo build`:
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.13s
```
(zero warnings; earlier full build `21.66s`, also zero warnings)

`cargo clippy --all-targets --all-features -- -D warnings`:
```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 28.23s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3298 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.76s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.44s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.28s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.63s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.78s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Lib count 3298 — unchanged from 09b2. Integration 45, isolation 13,
layering 10, all passing. No failures, no panics.

### Update — 2026-12-01 08:34 (complete, server-authored)

**Summary:** **Summary + Notes for review**

Phase 09b3 is complete. `src/agents/policy.rs` moved whole via `git mv` to `src/ipc/tool_policy.rs` (byte-identical, rename detected at 100%), and the run vocabulary moved: `src/ipc/run.rs` holds the leading part of `daemon/run/mod.rs` (lines 1–489, verified byte-for-byte with `git show HEAD:… | head -n 489 | diff` → `IDENTICAL` before the cut) plus `mod result;` and its re-export, and `src/daemon/run/result.rs` moved whole to `src/ipc/run/result.rs`. `daemon/run/mod.rs` was cut down to a one-line `//!` header naming the move, its remaining `mod` declarations, and its `pub use` lines with the moved types re-exported from `crate::ipc::run::{…}`; `agents/mod.rs` aliases `pub use crate::ipc::tool_policy as policy;` so every old path still resolves, and `mailbox.rs`'s production field now names `crate::ipc::run::RunResult`. The two allowlist lines (`edge agents daemon`, `edge ipc agents`) are deleted and `cargo test --test layering` passes (10 tests). Docs updated: `CLAUDE.md` policy row repointed with the re-export note (the `git grep` for run rows found none, so no addition was needed), and `NEXT.md`'s active-phase line. All four gates ran clean in separate calls on the final tree — fmt clean, build with zero warnings, clippy `-D warnings` clean, tests: lib 3298 (unchanged from 09b2), integration 45, isolation 13, layering 10, zero failures — and the evidence is pasted in the `(evidence)` Update Log entry. One deviation from the spec's sketch: nothing needed adapting; the `edge ipc agents` remaining-reference check after Edit 1 printed exactly the two predicted sites (`mailbox.rs:33`, `ipc_types.rs:157`). Committed as `c3cadfd6`; `git status` is clean.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


TEST
is_recorded_active ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.28s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test webhook_ghost_e2e_deterministic ... ok
test daemon_installs_no_tmux_hooks ... ok
test an_empty_session_starts_no_tmux_server ... ok
test daemon_boots_in_throwaway_root ... ok
test daemon_webhook_returns_200 ... ok
test config_contains_webhook_and_stub_url ... ok
test notices_follow_streams_a_webhook_alert ... ok
test default_server_unchanged ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s


running 10 tests
test a_cycle_inside_the_knowledge_unit_is_allowed ... ok
test a_downward_edge_is_fine ... ok
test a_cycle_in_one_layer_is_a_violation ... ok
test a_cycle_through_another_module_is_a_violation ... ok
test an_upward_edge_is_a_violation ... ok
test skips_cfg_test_items ... ok
test extracts_paths_use_groups_and_macro_bodies ... ok
test every_top_level_module_has_a_layer ... ok
test every_allowlisted_edge_is_still_a_violation ... ok
test no_layer_violation_beyond_the_allowlist ... ok

test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.66s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_chained_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
kill: (4075554): No such process
kill: (-4076252): No such process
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

- `CLAUDE.md` — +1 -1
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M43-architecture/README.md` — +1 -1
- `docs/dev/milestones/M43-architecture/phase-09b3-ipc-vocabulary.md` — +67 -1
- `src/agents/mailbox.rs` — +1 -1
- `src/agents/mod.rs` — +1 -1
- `src/agents/policy.rs` — +0 -420
- `src/daemon/run/mod.rs` — +8 -490
- `src/daemon/run/result.rs` — +0 -604
- `src/ipc/run/result.rs` — +604 -0
- `src/ipc/run.rs` — +491 -0
- `src/ipc/tool_policy.rs` — +420 -0
- `src/ipc.rs` — +3 -0
- `src/ipc_types.rs` — +1 -1
- `tests/layering_allowlist.txt` — +0 -2

**Commit:** c3cadfd688c83449a87722162ef7c991f5345ac2

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-01

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** the `daemon/run/mod.rs` `//!` header is one
  four-line sentence rather than one line — a single comment, no other
  comment added; accepted as a nit, not bounced. Otherwise none: 13 files
  changed, all on the closed list.
- **Calibration:** none. Independent re-runs: fmt clean, build clean,
  clippy `-D warnings` clean, `cargo test` lib 3298 (unchanged),
  integration 45, isolation 13, layering 10, zero failures.
  `git show a152d0ae:src/daemon/run/mod.rs | head -n 489` is identical to
  `head -n 489 src/ipc/run.rs` (no doc link needed re-pointing); both
  `git mv` files are R100. `#[test]` counts move 10/11/16 → 10/11/16. The
  `daemon::run` re-export covers all 13 public items of the moved code;
  `tests/integration.rs`'s `daemoneye::agents::policy::…` paths compile
  through the alias. Hygiene and its allowlist untouched.
