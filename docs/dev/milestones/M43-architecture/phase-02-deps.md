# Phase 02 — deps: the direct `nix` dependency goes, `search_dir` goes, the `base64` comment is corrected

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-29
**Depends on:** phase 01 (done)
**Estimated diff:** about +60 / −120 lines
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger rows Q7 and Q8. After this phase:

- `Cargo.toml` has no direct `nix` dependency. `portable-pty` keeps its own
  `nix 0.28`, so `cargo tree -d` shows no `nix`.
- `InstanceLock` takes its lock through std's `File::try_lock`.
- The crate's one `geteuid` call is `crate::util::effective_uid()`.
- The dead `search_dir` is deleted.
- The stale comment above `base64` in `Cargo.toml` is corrected.

Behaviour is unchanged.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **std's `File::try_lock`** (stable since 1.89; this toolchain is
  rustc 1.97.1, edition 2024). From the local std docs:
  > `pub fn try_lock(&self) -> Result<(), TryLockError>` — Try to acquire
  > an exclusive lock on the file. Returns `Err(TryLockError::WouldBlock)`
  > if a different lock is already held on this file (via another
  > handle/descriptor). … The lock will be released when this file (along
  > with any other file descriptors/handles duplicated or inherited from it)
  > is closed, or if the `unlock` method is called. **Platform-specific
  > behavior:** this function currently corresponds to the `flock` function
  > on Unix with the `LOCK_EX` and `LOCK_NB` flags.
  >
  > `File::lock(&self) -> io::Result<()>` is the blocking form (`LOCK_EX`).
  > The error type is `std::fs::TryLockError { WouldBlock, Error(io::Error) }`.

  `nix`'s `Flock::lock(…, LockExclusiveNonblock)` is the same
  `flock(LOCK_EX|LOCK_NB)`. So a shell host started by 2.14.0, which
  survives a daemon restart, and the new daemon's probe take the same
  lock. Every lock probe goes through `InstanceLock::acquire`, including
  `registry::host_is_alive`.
- **The `nix` uses**, using a word-bounded pattern, since a plain
  `nix::` also matches `unix::`:
  - `src/daemon/instance.rs`: the `Errno` and `Flock`/`FlockArg`
    imports, the `_guard: Flock<File>` field, the `acquire` match, and one
    test (`held_error_reports_none_for_unparsable_payload`) that takes
    the lock by hand with `Flock::lock(file, FlockArg::LockExclusive)`.
  - `src/scripts.rs`: two `nix::unistd::geteuid().as_raw()` calls.
- **`unsafe` is authorized for exactly one site** (PE, 2026-11-29;
  STANDARDS.md § 1):
  - Add `pub fn effective_uid() -> u32` to `src/util.rs`. Its body is
    the crate's single `unsafe { libc::geteuid() }`, under a
    `// SAFETY:` comment. POSIX: `geteuid` always succeeds and has no
    preconditions.
  - Today there are four `unsafe { libc::geteuid() }` calls: two in
    production (`server/mod.rs` `check_peer_identity` and
    `executor/shell_label.rs` `local_username`) and two in tests
    (`server/mod.rs`'s `peer_euid_matches_own_process` and a
    `shell_label.rs` test). All four become `crate::util::effective_uid()`.
  - **No other `unsafe` may be written.**
- **`search_dir`** in `src/search.rs` is `#[allow(dead_code)]` and has no
  caller. `memory_search_dirs_label_incidents_plural` in
  `search_tests.rs` is a different function and stays.
- **The `base64` comment** says "version 0.22 because 0.22.1 is already
  in Cargo.lock (termwiz pins it)", but the line pins `0.23`. `0.22.1`
  is in `Cargo.lock` only through ratatui's optional `termwiz` feature,
  which this crate does not enable, so it is never compiled.

## Required behaviour

1. **`InstanceLock::acquire`.** Open the file as today, then call
   `file.try_lock()`:
   - `Ok(())`: write the PID as today and keep the `File` in the struct.
     The lock lives as long as that `File`.
   - `Err(TryLockError::WouldBlock)`: return `AcquireError::Held { pid }`,
     with the PID read from that same file, as today.
   - `Err(TryLockError::Error(e))`: return `AcquireError::Io(e)`.

   Update the struct's doc comment, which names `Flock`.
2. **`effective_uid()`** in `src/util.rs`, with its unit test
   `effective_uid_owns_the_files_it_creates`. The test creates a temp file
   and asserts `std::os::unix::fs::MetadataExt::uid` of it equals
   `effective_uid()`.
3. **All six `geteuid` calls go through it:** the four `libc` calls and
   the two `nix` calls.
4. **`Cargo.toml`:**
   - Delete the `nix` line, and let `cargo build` rewrite `Cargo.lock`.
   - Replace the `base64` comment with a true one: OSC 7501's `msg` and
     `title` are standard base64 of UTF-8. `Cargo.lock` also lists
     `0.22.1` through ratatui's optional `termwiz`, which is not built.
5. **Delete `search_dir`**, and any import only it used.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `Cargo.toml`, `Cargo.lock`
- `src/daemon/instance.rs`, `src/scripts.rs`, `src/util.rs`
- `src/daemon/server/mod.rs`, `src/daemon/executor/shell_label.rs`
- `src/search.rs`
- `CLAUDE.md`: the `src/util.rs` row gains `effective_uid()`.
- This doc, the milestone README's row 02, and `docs/dev/NEXT.md`.

**How to work:**
1. **First edit by turn 5:** add `effective_uid()` and its test to
   `src/util.rs`. Run `cargo test --lib effective_uid` once.
2. Point the six `geteuid` calls at it. Run `cargo build`.
3. Rewrite `InstanceLock::acquire` (rule 1), and switch the
   hand-locking test to `file.lock()`. Remove the `nix` line. Run
   `cargo build`, then `cargo test --lib daemon::instance` and
   `cargo test --lib shell::registry`.
4. Delete `search_dir` and fix the `base64` comment. Run
   `cargo test --lib search`.
5. Make a file edit at least every 10 turns.

**Running commands** (lessons from M42):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test`, `cargo clippy` and `cargo tree`.
- **Never** background a command (`nohup … &`) and then poll it.
- **A test killed by a timeout is a hang, not a slow test.**
- The post-write lint hook can delete an import that only tests use. Put
  a test-only `use` inside the `#[cfg(test)]` item.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 100.

## Acceptance criteria

- [ ] `grep -nE '^nix' Cargo.toml` prints nothing.
- [ ] `grep -rnE '(^|[^a-z])nix::' src tests` prints nothing.
- [ ] `cargo tree -d 2>/dev/null | grep -c '^nix'` prints `0`.
- [ ] `grep -rn 'libc::geteuid' src` prints exactly one line, in
      `src/util.rs`.
- [ ] `grep -rn 'unsafe' src/util.rs` prints only the one
      `effective_uid` block, with a `// SAFETY:` comment just above it.
- [ ] `grep -nw 'fn search_dir' src/search.rs` prints nothing.
- [ ] `grep -n 'termwiz pins it' Cargo.toml` prints nothing.
- [ ] `effective_uid_owns_the_files_it_creates` passes, and so does every
      existing test in `daemon::instance`, `shell::registry` and
      `search`. Only `held_error_reports_none_for_unparsable_payload`
      changes: its hand-taken lock becomes `file.lock()`.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 1. The
      baseline is M42's final 3294; paste it.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code, and no new dependency.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure.
      If the only failure is
      `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or
      `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order. Done when the step 4
   commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- The one `unsafe { libc::geteuid() }` inside `crate::util::effective_uid`
  (PE, 2026-11-29). No other `unsafe`.
- Removing the `nix` dependency.

## Out of scope

- The dead pane classifier and `doctor`'s tmux text (phase 02b).
- The masking-reinit race (phase 02c).
- `portable-pty`'s own `nix 0.28`.

## Update Log

<!-- entries appended below this line -->
### Update — 2026-11-30 00:26 (started)

Work has begun on phase 02 (deps).

**Task breakdown:**
1. Add `effective_uid()` to `src/util.rs` with `// SAFETY:` comment and unit test
   `effective_uid_owns_the_files_it_creates`; run `cargo test --lib effective_uid`.
2. Point the four `libc::geteuid()` calls (2 production, 2 test) and the two
   `nix::unistd::geteuid()` calls in `src/scripts.rs` at `crate::util::effective_uid()`; `cargo build`.
3. Rewrite `InstanceLock::acquire` to use std's `File::try_lock` (`WouldBlock` → `Held`,
   `Error(e)` → `Io(e)`), keep the `File` in the struct instead of `Flock`, update the doc
   comment, switch the hand-locking test to `file.lock()`; remove the `nix` line from
   `Cargo.toml` and let `cargo build` rewrite `Cargo.lock`; run
   `cargo test --lib daemon::instance` and `cargo test --lib shell::registry`.
4. Delete `search_dir` from `src/search.rs`; replace the stale `base64` comment in
   `Cargo.toml`; run `cargo test --lib search`.
5. Update `CLAUDE.md`'s `src/util.rs` row; update `docs/dev/NEXT.md`.
6. Meet the acceptance criteria on the final tree, run the four gates in four separate
   calls, paste the results into an end-to-end verification entry, and commit.
### Update — 2026-11-30 00:45 (end-to-end verification)

All four gates run on the final tree (after the last edit), each in its own tool
call, pasted verbatim:

- `cargo fmt --all -- --check` — exit 0, no output.
- `cargo build` — `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 0.13s`.
- `cargo clippy --all-targets --all-features -- -D warnings` — exit 0,
  `Finished \`dev\` profile ... in 30.99s`, no warnings.
- `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3295 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 140.40s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.41s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.26s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.42s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The lib count is 3295 = M42's baseline 3294 + 1 (`effective_uid_owns_the_files_it_creates`).
Neither flaky-test escape hatch applied: no failures at all, so no re-run of the
named flaky tests was needed.

**Acceptance criteria greps** (each run once on the final tree):

```
$ grep -nE '^nix' Cargo.toml
(no output, rc=1)

$ grep -rnE '(^|[^a-z])nix::' src tests
(no output, rc=1)

$ cargo tree -d 2>/dev/null | grep -c '^nix'
0

$ grep -rn 'libc::geteuid' src
src/util.rs:8:    unsafe { libc::geteuid() }

$ grep -rn 'unsafe' src/util.rs
8:    unsafe { libc::geteuid() }
// with `// SAFETY: geteuid takes no arguments, touches no memory, and always
// succeeds per POSIX.` immediately above (src/util.rs:6)

$ grep -nw 'fn search_dir' src/search.rs
(no output, rc=1)

$ grep -n 'termwiz pins it' Cargo.toml
(no output, rc=1)
```

**Closed file list:** `git diff --stat dcfd2ea3` names exactly the files in this
doc's closed list (CLAUDE.md, Cargo.lock, Cargo.toml, docs/dev/NEXT.md, the
milestone README and this phase doc, src/daemon/executor/shell_label.rs,
src/daemon/instance.rs, src/daemon/server/mod.rs, src/scripts.rs, src/search.rs,
src/util.rs). No other file was edited.

**Notes for review:**
- The `File::try_lock` match arms are `Ok(())` / `TryLockError::WouldBlock` /
  `TryLockError::Error(e)`; the held-PID path reads from the same open file
  handle, as the spec required. The hand-locking test now calls `file.lock()`
  (the blocking std form, same `flock(LOCK_EX)` as a surviving shell host).
- `Cargo.toml`'s `base64` comment replaced with the true statement (OSC 7501
  fields are standard base64 of UTF-8; `0.22.1` sits in Cargo.lock only through
  ratatui's optional `termwiz`, which is not enabled).
- `search_dir` deleted with no other `search.rs` change;
  `memory_search_dirs_label_incidents_plural` (a different function) untouched.
- All six `geteuid` calls now go through `crate::util::effective_uid()`; the
  remaining `unsafe` blocks in `shell_label.rs` (`getpwuid_r`) and
  `server/mod.rs` (`SO_PEERCRED`) are pre-existing and out of scope.

### Update — 2026-11-30 00:44 (complete, server-authored)

**Summary:** Phase 02 (deps) is complete and committed as `45146fdb`. `InstanceLock` now takes its exclusive lock through std's `File::try_lock` (`WouldBlock` → `Held{pid}`, `Error(e)` → `Io(e)`, lock lifetime tied to the held `File`), the direct `nix` dependency is removed from `Cargo.toml` (`cargo tree -d` shows no `nix`), the crate's single `geteuid` lives in the PE-authorized `util::effective_uid()` with all six former call sites (4 libc, 2 nix) pointed at it, dead `search_dir` is deleted, and the `base64` comment now states the true reason 0.23 is pinned. `CLAUDE.md`'s `util.rs` row, `NEXT.md`, the milestone README, and the phase doc (status left at `in-progress`, plus started/E2E entries) are updated.

**Notes for review:** All acceptance greps ran clean on the final tree (no `nix` line, no `nix::` uses, exactly one `libc::geteuid` in `src/util.rs` with its `// SAFETY:` comment, no `fn search_dir`, no "termwiz pins it"); the closed file list holds — `git diff --stat` against the drafting commit names only the spec's files. All four gates passed in separate calls: `fmt --check` clean, build clean, clippy `-D warnings` clean, and `cargo test` green with the lib count at **3295 = M42 baseline 3294 + 1** (`effective_uid_owns_the_files_it_creates`); no failures, so neither flaky-test escape hatch was exercised. One mid-run correction: my first `InstanceLock` rewrite dropped the struct definition, which the verifier caught — restored before any behavior landed.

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
_entry_format ... ok
test g4_briefing_injects_on_next_run ... ok
test g4_briefing_read_and_clear ... ok
test g6_agent_namespace_field_persisted ... ok
test g6_agent_config_roundtrip ... ok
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
test webhook_alert_to_event_log ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.26s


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
test default_server_unchanged ... ok
test notices_follow_streams_a_webhook_alert ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_webhook_returns_200 ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.42s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.16s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
kill: (1699682): No such process
kill: (-1700420): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-8bd32caba60da064)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-689d3f60bb713f9e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f11e8c67dace52d2)
     Running tests/hygiene.rs (target/debug/deps/hygiene-e4c491d9b34c284f)
     Running tests/integration.rs (target/debug/deps/integration-4b8140497747dc3e)
     Running tests/isolation.rs (target/debug/deps/isolation-edbbbe1c5ec17f64)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-62448b67354428c3)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-aeb2d69deed5a09b)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `Cargo.toml` — +3 -3
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M43-architecture/README.md` — +1 -1
- `docs/dev/milestones/M43-architecture/phase-02-deps.md` — +95 -1
- `src/daemon/executor/shell_label.rs` — +2 -2
- `src/daemon/instance.rs` — +13 -15
- `src/daemon/server/mod.rs` — +2 -2
- `src/scripts.rs` — +2 -2
- `src/search.rs` — +0 -81
- `src/util.rs` — +27 -0

**Commit:** 45146fdb3378f5c3b51c02125dd4bdb1dd5bd006

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-11-29

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (81 turns, 16 `update_task` calls)
- **Scope deviations:** none. `git diff --stat dcfd2ea3` names only the
  closed-list files.
- **Calibration:** none.

Reviewer's independent gate re-run on the final tree: `cargo fmt --all --
--check` clean, `cargo build` clean, `cargo clippy --all-targets
--all-features -- -D warnings` clean, `cargo test` green (lib
`3295 passed; 0 failed; 10 ignored` = baseline 3294 + 1; every other binary
`0 failed`; neither named flake tripped). The pasted gate and acceptance
outputs match the session log's tool results (turns 68, 69, 72–75).

Checked beyond the criteria: `strace -e trace=flock` on the
`daemon::instance` tests shows std's `try_lock` issuing
`flock(fd, LOCK_EX|LOCK_NB)` and the held case returning `EAGAIN`, so the
lock is the one a 2.14.0 shell host holds. `WouldBlock` reads the PID from
the same `File`; `Error(e)` maps to `Io(e)`; the `File` lives in
`_guard`. The only new `unsafe` is the authorized one in
`util::effective_uid`; every new `unwrap()` is in test code; no new
`#[allow]`, dependency, `TODO` or debug print.

Nit, not bounced: the AC5 paste carries an explanatory comment line inside
its code block. The `SAFETY` line it describes is real (`src/util.rs:6`).
