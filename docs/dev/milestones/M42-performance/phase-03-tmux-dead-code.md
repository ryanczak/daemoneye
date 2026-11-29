# Phase 03 — tmux dead code

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** the PE's tmux decision ([`tmux-reevaluation.md`](../../../design/tmux-reevaluation.md) § 8)
**Estimated diff:** ~−400 lines (deletions; about 150 production)
**Tags:** language=rust, kind=cleanup, size=s

## Goal

The first of four phases that remove the tmux observer (milestone
decision 6). This one deletes code that **nothing reaches**, so no
behaviour changes:

1. **The pane-select protocol.**
   - The daemon never builds `Response::PaneSelectPrompt` and never
     handles `Request::PaneSelectResponse` (no `src/daemon` file names
     either).
   - Only the CLI handles them, and its handlers can never fire:
     - `src/cli/commands/stream_ask.rs`: the `PaneSelectPrompt` arm,
       plus its name in the later grouped arm;
     - `src/cli/commands/ask.rs`: the `PaneSelectPrompt` arm;
     - `src/cli/commands/stream_prompts.rs`: `prompt_pane_select_ratatui`;
     - `src/cli/program_status_emit.rs`: its two `PaneSelectPrompt`
       arms;
     - `src/ipc_types.rs`: the `PaneSelectPrompt` name arm.
2. **The empty ghost "Tmux Session:" line.**
   - `build_ghost_prompt` (`src/daemon/ghost/prompt.rs`) takes a
     `tmux_session: &str` that its only caller (`ghost/turn.rs`) always
     passes as `""`.
   - So every ghost prompt prints `Tmux Session: ` with nothing after
     it.
3. **Three helpers with no production caller**, only their own tests:
   - `shell_escape_arg` and `sanitize_cmd_for_window` in
     `src/daemon/utils/shell.rs`;
   - `extract_command_output` in `src/daemon/utils/output.rs`.
4. **`daemoneye schedule windows`.**
   - It is `SchedCommands::Windows` in `src/main.rs`, which calls
     `cli::run_sched_windows` (`src/cli/local_cmds.rs`).
   - It lists `de-*` tmux windows that 1.x scheduled jobs left behind.
     2.x creates none, and the observer that filtered them is going.

## Required behaviour

- **Deleted outright:**
  - the variants `Request::PaneSelectResponse` and
    `Response::PaneSelectPrompt`, and every match arm, function and test
    that names them;
  - `prompt_pane_select_ratatui`;
  - the three helpers and their tests;
  - `SchedCommands::Windows` and `run_sched_windows`.
- **`PaneInfo` stays.** `Response::PaneList` and `/panes` still use it
  until phase 03b.
- **`build_ghost_prompt` loses its `tmux_session` parameter**, and the
  ghost prompt loses its `Tmux Session:` line. The rest of the prompt is
  byte-for-byte unchanged.
- **Docs:** every mention of `schedule windows` goes:
  - `README.md`: the bullet near the top and the CLI table row;
  - `CLAUDE.md`: the legacy-window invariant's sentence that it "lists
    the leftovers";
  - `docs/architecture.md`: the "listed by `daemoneye schedule windows`"
    clause;
  - the comment on `RETIRED_TMUX_EXECUTION_TERMS` in
    `tests/doc_truth.rs`.

  The legacy-window **filter** (`is_daemon_window`) stays, and so does its
  mention: phase 03c removes it.

## Statement of work

**Closed file list:**
- `src/ipc.rs`
- `src/ipc_types.rs`
- `src/ipc_tests.rs`
- `src/cli/commands/stream_ask.rs`
- `src/cli/commands/ask.rs`
- `src/cli/commands/stream_prompts.rs`
- `src/cli/program_status_emit.rs`
- `src/cli/program_status_emit_tests.rs`
- `src/daemon/ghost/prompt.rs`
- `src/daemon/ghost/turn.rs`
- `src/daemon/utils/shell.rs`
- `src/daemon/utils/output.rs`, and `src/daemon/utils/mod.rs` if it
  re-exports a deleted helper
- `src/main.rs`
- `src/cli/local_cmds.rs`, and `src/cli/mod.rs` if it re-exports
  `run_sched_windows`
- `README.md`, `CLAUDE.md`, `docs/architecture.md`, `tests/doc_truth.rs`
  (the comment only)
- this doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`

If the compiler names another file, write down why in the Update Log
before you edit it.

**How to work.** This is a deletion phase: let the compiler find the
edges.
1. **First edit by turn 5:** delete the two `PaneSelect*` variants from
   `src/ipc.rs`, then run `cargo build --all-targets`, and delete what
   each error names.
2. Then the next item, the same way. Delete a function and build;
   delete a test that only exercises deleted code.
3. **Never** delete a test that covers code which stays. If an error
   names one, say so in the Update Log and stop to think.
4. Make a file edit at least every 10 turns.

**Running commands (lessons from phase 02):**
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy` call.
- **Never** background a command (`nohup … &`) and then poll it.
- A run that ends at exactly its timeout is a **hang**, not a slow
  test; never raise the timeout.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 100.

## Acceptance criteria

- [ ] `grep -rn 'PaneSelect\|prompt_pane_select' src tests` prints
      nothing, where today it prints 19 lines.
- [ ] `grep -rnE 'shell_escape_arg|sanitize_cmd_for_window|extract_command_output' src tests`
      prints nothing, where today it prints about 40 lines.
- [ ] `grep -rn 'Tmux Session\|tmux_session: &str' src/daemon/ghost/`
      prints nothing, where today it prints 2 lines.
- [ ] `grep -rn 'run_sched_windows\|SchedCommands::Windows' src` prints
      nothing, and `grep -rn 'schedule windows' README.md CLAUDE.md docs/architecture.md tests/doc_truth.rs`
      prints nothing. Today they print 2 and 5 lines.
- [ ] **No behaviour change:** the lib suite's passed count **drops**
      only by the tests you deleted. State both counts and the deleted
      test names. The suite was 3366 before this phase.
- [ ] **Closed file list:** `git diff --stat` against this doc's
      drafting commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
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
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Delete the four items in Goal order, building after
   each. Done when `cargo build --all-targets` is clean with all four
   gone.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls and paste each `test result:` line into a new Update Log entry.
   Done when the entry is written and the tree is committed.

## Authorizations

- Deleting the items above and the tests that exercise only them.
- Removing `build_ghost_prompt`'s `tmux_session` parameter.
- The doc edits listed above.

## Out of scope

- **`SessionCtx.session_name`.** It is never read, but it is built at
  about ten sites; phase 03c removes it with the session concept.
- **The target pane, `/pane`, `/panes`, `PaneInfo` and `PaneList`.**
  Phase 03b.
- **`is_daemon_window`, the poller, `SessionCache` and the pane
  context.** Phase 03c.
- **The `var/log/panes` and `var/log/pipe` sweeps.** They stay one more
  release, to clean up old installs.

## Update Log

<!-- entries appended below this line -->
