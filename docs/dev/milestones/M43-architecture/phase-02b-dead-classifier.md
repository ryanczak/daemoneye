# Phase 02b — dead-classifier: the tmux-era pane classifier is deleted; `doctor` stops promising pane context

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-29
**Depends on:** phase 02 (done)
**Estimated diff:** about +30 / −230 lines
**Tags:** language=rust, kind=refactor, size=s

## Goal

This phase is an M42 carry-forward. M42 removed the tmux observer, and that
left the pane classifier in `src/shell/status.rs` with no production caller.
It is `pub`, so clippy never flagged it. `doctor`'s tmux row still says
"read-only pane context available", which 2.14.0 no longer provides.

After this phase:
- `src/shell/status.rs` holds only `format_age`, plus a test of its own.
- `ShellScreen::summary` is gone.
- The docs that describe these items are corrected.
- `doctor`'s inside-tmux row describes what tmux is for now.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **The dead items in `src/shell/status.rs`:**
  - `ACTIVE_WINDOW_SECS`, `AWAITING_THRESHOLD_SECS`;
  - `pub enum PaneStatus` and its `Display` impl;
  - `is_shell_prompt`, `classify`, `summarize`.

  The only caller of `classify` and `summarize` is `ShellScreen::summary`
  (`src/shell/screen.rs`). `ShellScreen::summary` has no caller outside its
  own test, `screen_summary_uses_the_shared_classifier`.
- **`format_age` stays.** `src/cli/commands/slash.rs` calls it as
  `crate::shell::status::format_age` (three sites).
  - The other `format_age`s in `top_text.rs` and
    `executor/knowledge/shell.rs` are separate functions. Leave them alone.
  - Today `format_age`'s forms are tested only through `PaneStatus`'s
    `Display` (`idle(45s)`, `idle(3m)`, `idle(1h0m)`). That test is deleted,
    so `format_age` needs a test of its own.
- **`status.rs`'s test module has 16 `#[test]`s.** Every one tests a
  deleted item, so all 16 go.
- **Bare-name greps collide.** `classify` and `summarize` are also the
  names of unrelated functions elsewhere: `shell/foreground.rs`,
  `config/path_audit.rs`, `daemon/run/…`, `digest.rs`. Only paths
  qualified with `shell::status::` belong to this phase.
  `cli::status` (`src/cli/status.rs`, re-exported by
  `pub use status::*` in `cli/mod.rs`) is a different module.
- **`doctor`'s tmux row** is `tmux_check` in `src/cli/doctor.rs`: the
  `(true, true)` arm returns `Check::ok("tmux", "read-only pane context
  available")`. `doctor_never_fails_on_tmux` asserts the substring
  `"pane context"` for that arm.

## Required behaviour

1. **Delete the dead items** in `status.rs` and all 16 of its tests.
   Delete `ShellScreen::summary` and
   `screen_summary_uses_the_shared_classifier`.
2. **Add `format_age_exact_forms`** in `status.rs`. It asserts these
   input/output pairs: `0`→`0s`, `45`→`45s`, `59`→`59s`, `60`→`1m`,
   `180`→`3m`, `3599`→`59m`, `3600`→`1h0m`, `7500`→`2h5m`.
   `format_age`'s body does not change.
3. **`doctor`:** the `(true, true)` arm reads
   `"inside a session; the chat client uses it as its terminal"`. In
   `doctor_never_fails_on_tmux`, that arm's expected substring becomes
   `"its terminal"`. That is the only change to an existing test outside
   the deletions.
4. **Docs:**
   - **CLAUDE.md's `src/shell/screen.rs` row** drops `summary()`.
   - **CLAUDE.md's `src/shell/status.rs` row** becomes:
     `format_age()` — the `45s` / `3m` / `2h5m` ages the chat's slash
     commands show.
   - **`docs/architecture.md`'s shell-engine "Screen and log" bullet**
     says the grid is what "`ansi.rs` annotation reads". Drop
     "and `status.rs` classification".

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/shell/status.rs`, `src/shell/screen.rs`, `src/cli/doctor.rs`
- `CLAUDE.md` (the two rows), `docs/architecture.md` (the one bullet)
- This doc, the milestone README's row 02b, and `docs/dev/NEXT.md`.

**How to work:**
1. **First edit by turn 5:** add `format_age_exact_forms`. Run
   `cargo test --lib format_age_exact_forms` once. It passes on today's
   code: it is a preservation test.
2. Delete the dead items and tests (rule 1). Run `cargo build`.
3. Apply rule 3. Run `cargo test --lib doctor`.
4. Apply rule 4.
5. Make a file edit at least every 10 turns.

**Running commands:**
- Pass `timeout_secs: 600` for every `cargo` call. The bash tool kills a
  command after 30 s otherwise.
- Never background a command and then poll it.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 80.

## Acceptance criteria

- [ ] `grep -rnE 'shell::status::(classify|summarize|is_shell_prompt|PaneStatus)' src`
      prints nothing.
- [ ] `grep -nE 'fn (classify|summarize|is_shell_prompt)|enum PaneStatus|_SECS' src/shell/status.rs`
      prints nothing.
- [ ] `grep -n 'fn summary' src/shell/screen.rs` prints nothing.
- [ ] `grep -n 'pane context' src/cli/doctor.rs` prints nothing. (Only
      `doctor.rs`: a test message in `src/daemon/executor/mod.rs` says "pane
      context" about the prompt block, and it stays.)
- [ ] `grep -n 'is_shell_prompt\|summarize()\|PaneStatus' CLAUDE.md` prints
      nothing.
- [ ] `grep -n 'status.rs. classification' docs/architecture.md` prints
      nothing.
- [ ] `format_age_exact_forms` and `doctor_never_fails_on_tmux` pass.
- [ ] **Lib count is 3279.** Phase 02 ended at 3295. This phase deletes 17
      tests and adds 1. Paste the count, and list the 17 deleted test
      names in the Update Log.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`**
      in production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A `panicked` line
      that ends in `... ok` is a test name, not a failure. If the only
      failure is `masking_reinit_applies_a_new_extra_pattern` or
      `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the step 3
   command passes.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Deleting the dead classifier and `ShellScreen::summary`, with their
  tests.
- The `doctor` text and its one test substring.

## Out of scope

- The two other `format_age` functions.
- Renaming or moving `status.rs`.

## Update Log

<!-- entries appended below this line -->
### Update — 2026-11-30 00:52 (started)

Work has begun. Status flipped to `in-progress` in this doc and in the milestone README's row 02b.

**Task breakdown:**

1. Add `format_age_exact_forms` preservation test in `src/shell/status.rs`; run `cargo test --lib format_age_exact_forms`.
2. Delete the dead items (`ACTIVE_WINDOW_SECS`, `AWAITING_THRESHOLD_SECS`, `PaneStatus`, `is_shell_prompt`, `classify`, `summarize`, `PaneStatus`'s `Display`) and all 16 existing tests in `status.rs`; run `cargo build`.
3. Delete `ShellScreen::summary` in `src/shell/screen.rs` and its test `screen_summary_uses_the_shared_classifier`.
4. `doctor`: change the `(true, true)` arm to "inside a session; the chat client uses it as its terminal"; update `doctor_never_fails_on_tmux`'s expected substring to `its terminal`; run `cargo test --lib doctor`.
5. Docs: CLAUDE.md `screen.rs` row drops `summary()`; CLAUDE.md `status.rs` row becomes the `format_age()` wording; `docs/architecture.md` shell-engine "Screen and log" bullet drops "and `status.rs` classification".
6. Run all acceptance-criteria greps once on the final tree.
7. Run the four gates in four separate tool calls, paste results into an end-to-end verification Update Log entry.
8. `cargo fmt --all`, commit.

<!-- entries appended below this line -->

### Update — 2026-11-30 01:05 (end-to-end verification)

**Task 2 wrap-up.** The compiler named no files outside the closed list. The
`ShellScreen::summary` deletion removed its caller of `classify`/`summarize`;
`format_age` keeps its three `crate::shell::status::format_age` callers in
`src/cli/commands/slash.rs`. `format_age_exact_forms` passed on the pre-deletion
tree (preservation check), and `cargo test --lib doctor` passed after the doctor
text change (15 passed).

**Lib count.** Phase 02 ended at 3295. This phase deletes 17 tests and adds 1:
3279. `cargo test --lib` on the final tree:
`test result: ok. 3279 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out`

**17 deleted test names** (16 from `status.rs`, 1 from `screen.rs`):
`is_shell_prompt_recognises_common_shells`,
`is_shell_prompt_rejects_commands`, `is_shell_prompt_trims_whitespace`,
`classify_dead_wins_over_bell_and_command`,
`classify_bell_beats_running_command`,
`classify_running_for_nonshell_with_recent_output`,
`classify_awaiting_input_for_nonshell_stale_output`,
`classify_idle_shell_never_awaiting_input`,
`classify_active_shell_with_recent_output`,
`classify_unknown_activity_shell_is_idle_zero`,
`classify_unknown_activity_nonshell_is_running`, `classify_boundary_ages`,
`status_display_exact_forms`, `summarize_empty_buffer_is_status_alone`,
`summarize_appends_last_meaningful_line`, `summarize_truncates_line_to_50_chars`,
`screen_summary_uses_the_shared_classifier`.

**Acceptance-criteria greps** (each run once on the final tree; every one
prints nothing, i.e. exits 1 from grep's no-match):
- `grep -rnE 'shell::status::(classify|summarize|is_shell_prompt|PaneStatus)' src` → no output.
- `grep -nE 'fn (classify|summarize|is_shell_prompt)|enum PaneStatus|_SECS' src/shell/status.rs` → no output.
- `grep -n 'fn summary' src/shell/screen.rs` → no output.
- `grep -n 'pane context' src/cli/doctor.rs` → no output.
- `grep -n 'is_shell_prompt\|summarize()\|PaneStatus' CLAUDE.md` → no output.
- `grep -n 'status.rs. classification' docs/architecture.md` → no output.

`format_age_exact_forms`: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3288 filtered out`.
`doctor_never_fails_on_tmux`: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3288 filtered out`.

**Closed file list.** `git diff --stat a02260fd` (the drafting commit) names
only: `CLAUDE.md`, `docs/architecture.md`, the milestone README's row 02b, this
phase doc, `src/cli/doctor.rs`, `src/shell/screen.rs`, `src/shell/status.rs`.

**No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`** in
production code: the new test module is the only added code in `status.rs`;
`doctor.rs` and `screen.rs` changes are deletions plus one string literal each.

**Four gates** (each once, four separate tool calls, `timeout_secs: 600`):

1. `cargo fmt --all -- --check` → exit 0, no output.

2. `cargo build` tail:
```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.76s
```

3. `cargo clippy --all-targets --all-features -- -D warnings` tail:
```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 25.55s
```

4. `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'` — every line printed:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3279 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.07s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.40s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.26s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.72s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.82s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
No `failures:` and no failing `panicked` line. The one `panicked` line is the
passing test `run_once_does_not_restart_a_panicked_task`, whose name contains
the word.
