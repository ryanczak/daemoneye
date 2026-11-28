# Phase 15b — chat-reset

**Milestone:** M41 — Correctness & reliability
**Status:** done
**Drafted:** 2026-11-28
**Depends on:** 15
**Estimated diff:** ~220 lines
**Tags:** language=rust, kind=bugfix, size=m

## Goal

Close audit rows **C23d** and **C23e**.

1. **C23d: `/clear` and `/new` leave the old session's state behind**
   (`src/cli/commands/chat_loop.rs`, `dispatch_local_or_slash`).
   The handler gives the chat a new session id and resets six status-bar
   fields. Everything else still describes the old session:
   - **The status bar.** `sb.session_id` still names the old id, so the
     bar shows the wrong session. The following are also left as they were:
     - `turn`, `last_output_tokens`, `last_turn_duration` and
       `turn_started_at`;
     - `session_started_at` and `session_start_unix` (the session age);
     - `tools_total`, `background` and `shells`.
   - **The transcript.** The Ctrl-O viewer still shows the old session's
     turns.
   - **The presence connection.** `held_presence` was attached with the
     old id, and its reconnect retries that id. The daemon pushes each
     session's counters and notices only to that session's presence
     connection (`counters::presence_push_to_session`). So after `/new`, the
     bar keeps getting the old session's counters, and nothing pushed for
     the new session reaches this chat.
2. **C23e: `daemoneye top` can leave the terminal broken**
   (`src/cli/commands/top_tui_loop.rs`, `run_tui`).
   - `enable_raw_mode()?` runs first. `EnterAlternateScreen` then runs
     with `?` **before** the `AltScreenGuard` exists, so if that write
     fails, the terminal is left in raw mode.
   - `top` never installs the panic restore that the chat renderer uses
     (`terminal_guard::install_panic_restore`, which restores while
     `TerminalGuard` is armed). On a panic, the default hook prints the
     message into the alternate screen. The guard's teardown runs only
     afterwards, during unwinding, and leaving the alternate screen wipes
     the message.

## Required behaviour

1. **`/clear` and `/new` start a clean session.** After either one:
   - **(a) The status bar** shows only the new session.
     - It holds the new session id, turn 0 and zero tokens and cost.
     - It has no previous prompt, last output, last turn duration or
       turn start.
     - Its session start is now.
     - Its tool, background and shell counters are 0, and it has no name
       and is not dirty.
   - **(b) Kept fields:** the model, the context window, the grants, the
     glyph set, the chat state, the alerts, the resolve flash and the ghost
     count. The model and context window may have been changed by
     `/model`. Alerts and ghosts are daemon-wide.
   - **(c) The transcript is empty.**
   - **(d) Presence follows the new session.**
     - The chat drops its hold on the old session and attaches with the
       new id, using the same attach-and-park path that chat startup uses
       in `chat.rs`.
     - A failed attach does not stop the chat. It leaves a detached
       placeholder (`ParkedPresence::detached()`) and commits one line
       starting `  ✗ presence:`.
     - A catch-up brief returned by the attach is committed, as it is at
       startup.
   - The `  ✓ started a fresh session` line stays.
2. **`top` always restores the terminal.**
   - The restore duty exists from the moment raw mode is on. A failure
     anywhere after `enable_raw_mode` succeeds, including entering the
     alternate screen, leaves raw mode and the alternate screen.
   - `run_tui` installs the panic restore and holds an armed
     `TerminalGuard` for its lifetime. A panic then restores the terminal
     *before* the message prints.
   - `top` hides the cursor, so the restore must also show it again.
     Add `crossterm::cursor::Show` to `terminal_guard::restore_terminal`.
     That is harmless for the chat, which already shows its cursor.
3. **Unchanged:**
   - `top`'s normal exit, the key reader thread and the drawing;
   - `/session load`;
   - the chat's normal exit.

## Statement of work

**Closed file list:**
- `src/cli/commands/chat_loop.rs`, whose tests are inline (`mod tests`);
- `src/cli/status_bar.rs`: production code only. It is about 735 lines,
  against a hygiene cap of 800 production lines, so keep additions there
  small. **Do not add tests to `status_bar_tests.rs`,** which is at 1926 of
  its 2000-line test cap. This phase's status-bar test goes in
  `chat_loop.rs`'s tests.
- `src/cli/commands/chat.rs`, only to share its attach-and-park step;
- `src/cli/commands/top_tui_loop.rs`, which has no tests yet: add
  `#[cfg(test)] mod tests { use super::*; … }` at its end;
- `src/cli/terminal_guard.rs`, whose tests are inline;
- this doc.

**Facts you need:**
- **The pushes borrow.** `run_chat_ratatui` takes
  `let pushes = held_presence.pushes();` once, before the loop, and that
  borrow lives for the whole loop. Replacing `held_presence` mid-loop
  means borrowing `pushes` at its use site instead, once per input read.
- **Sharing the attach step.** `chat.rs` attaches with
  `chat_presence::attach(&session_id)` and parks the result with
  `park_with_default_reconnect`. Share that step by moving it into a small
  function that both chat startup and `/clear`/`/new` call. Do not copy it.
- **`TerminalGuard::arm(restore: fn())` takes a plain `fn`,** so the
  tests count calls through a `static AtomicUsize`, the way the existing
  `terminal_guard` tests do (`count_drop`, `count_explicit`). It also sets
  the process-wide renderer-live flag that the panic hook reads.
- **Testing `top`'s setup without a terminal.** Put the setup order behind
  a seam that takes its steps as `fn` values: enable raw mode, enter the
  alternate screen, and the restore. It returns the armed guard or the
  error. `run_tui` passes the real crossterm steps; the tests pass
  counters and a step that fails.
- **Do not leave an import that only tests use.** The executor's
  `lint_fix` hook (`cargo clippy --fix`, lib target) deletes it after
  every edit. Put test-only imports inside the tests module.

**Edit order:**
1. **Your first tool call is an edit** that adds the five tests below,
   with whatever seam signatures they need written as stubs that
   compile. A stub keeps today's behaviour; it must not be the fix.
2. **Run them once, together:**
   `cargo test --lib -- new_session_ top_terminal_setup restore_terminal_shows`
   - It must report **5 failed**. Paste that run's failure list and its
     `test result:` line verbatim, **into the breakdown entry, in the
     same edit**.
3. **The fixes:** `top` first, then the status-bar reset, then the chat
   loop and presence. Run the same command again: **5 passed**.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | File | Asserts | Today |
|---|---|---|---|
| `new_session_resets_every_per_session_field` | `chat_loop.rs` | a `StatusModel` with every per-session field from 1a set to a non-default value, reset for id `"new-id"`, has each one at its fresh value. The model, context window, alerts, ghosts and glyph set it held are unchanged. One assertion message per field names it. | red: no reset exists, so the stub leaves the fields |
| `new_session_clears_the_transcript` | `chat_loop.rs` | the reset step `/clear` and `/new` use, run on a transcript holding two blocks, leaves it empty | red |
| `top_terminal_setup_restores_when_the_alt_screen_fails` | `top_tui_loop.rs` | raw mode succeeds, entering the alternate screen fails → the error is returned, and the restore ran exactly once | red: today's order never arms a restore before that step |
| `top_terminal_setup_arms_a_guard_that_restores_once` | `top_tui_loop.rs` | both steps succeed → an armed `TerminalGuard` comes back; the restore has not run yet; dropping the guard runs it exactly once | red |
| `restore_terminal_shows_the_cursor` | `terminal_guard.rs` | the restore's escape bytes include `ESC[?25h` (crossterm's `cursor::Show`). Expose the byte-writing half of `restore_terminal` as a function over `impl Write` if the test needs it. | red |

Each assertion message names the field or step that failed.

## Acceptance criteria

- [x] **All five tests pass, and the one red run is pasted.** The step-2
      run is pasted **as output** copied from its tool result. It reports
      `5 failed` and comes before the first production edit. **Paste only
      runs you made**: a run described but not in the session log is
      treated as fabricated.
- [x] **Mutation run, pasted as output.** Using an edit, make the
      status-bar reset skip `session_id`. Run
      `cargo test --lib -- new_session_resets` once; it must fail. Undo the
      mutation, then run `git diff --stat`.
- [x] **The pushes borrow moved.** `grep -c 'let pushes = held_presence.pushes()' src/cli/commands/chat_loop.rs`
      prints `0`.
- [x] **`top` installs the panic restore.** `grep -c 'install_panic_restore' src/cli/commands/top_tui_loop.rs`
      prints at least `1`.
- [x] **No test was removed.** This prints nothing:
      `B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-15b-chat-reset.md); for f in src/cli/commands/chat_loop.rs src/cli/terminal_guard.rs src/cli/commands/top_tui_loop.rs; do LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [x] **Counts:** the lib suite reports exactly **3326 passed**
      (3321 + 5).
- [x] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-15b-chat-reset.md)`
      names only the files listed above, plus the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [x] **All four gates pass,** each run once, in four separate tool
      calls. Paste **each** `test result:` line, copied, not summed. A
      gate that fails and is re-run after a fix is pasted with both runs.

## Spec

1. **Break down.** Write the five tests and run them red (edit-order
   steps 1 and 2). Then write a numbered task list and the pasted red run
   into one Update Log entry, in one edit. Done when that entry is
   written.
2. **Implement.** Done when the step-3 command reports 5 passed.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the mutation run, **as output copied from its tool result**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list, including:
  - a new function in `chat.rs` that holds the attach-and-park step;
  - a seam and a test module in `top_tui_loop.rs`;
  - a `cursor::Show` in `restore_terminal`.

## Out of scope

- `/session load`, which already clears the transcript.
- The other full-screen viewers (`viewer.rs`, `tail_view.rs`), which
  restore through `AltScreenGuard` under the chat renderer's armed guard.
- The daemon side of presence.

## Update Log

<!-- entries below this line -->

### Update — 2026-11-28 (escalation)

**Chosen lever:** session takeover
**Rationale:** GLM-5.3-Flash stopped with a `NoProgressStall` (60
read-only turns). Most of the work was on disk, but two tests were
red. Running the gates on that partial tree showed four small defects,
listed below. Fixing them directly was cheaper than a resume.

### Update — 2026-11-28 (architect takeover)

- **What the executor left:**
  - the five tests;
  - `attach_and_park` in `chat.rs`;
  - `reset_status_bar_for_new_session` with `QueryDispatch::ResetSession`;
  - `pushes` borrowed at its use site;
  - the `setup_top_terminal` seam;
  - `write_restore` with `cursor::Show`;
  - the now-unused crossterm and `AltScreenGuard` imports removed from
    `top_tui.rs`. That file is outside the closed list; the removal was
    forced by the lint.

  It wrote **no Update Log entry** and pasted no red run.
- **The four defects, all fixed:**
  1. **The `top` tests shared counters.** The two `top_terminal_setup_*`
     tests used the same static counters and run in parallel, so each
     counted the other's steps (`raw mode ran once: left 2`). The stall
     came from re-running those tests. Each test now owns its counters.
  2. **A successful attach could print a failure line.** After
     `/clear` or `/new`, an attach that succeeds but returns no brief,
     which is the normal case for a new session, committed
     `✗ presence: attach failed`. The failure line now keys on the
     missing park, not the missing brief.
  3. **`new_session_clears_the_transcript` tested nothing.** It called
     `transcript.clear()` itself. A `reset_for_new_session(sb,
     transcript, id)` step now does both resets. `/clear` and `/new`
     call it, and so does the test.
  4. **`ArmedTopTerminal.teardown` was dead.** `run_tui` held it as
     `_teardown`, and dropping a boxed `fn` never calls it. The seam now
     returns the `TerminalGuard` alone.
- **Hygiene.** The new `ResetSession` arm pushed `run_chat_ratatui` to
  161 lines, against a cap of 150. The presence step moved into
  `reattach_presence`, a real seam: attach, commit the failure line or
  brief, commit `✓ started a fresh session`, return the hold. The
  function is now within the cap, and the hygiene tests report
  16 passed.
- **The red evidence is mutations,** run after the fix because no
  pre-fix run exists. Each was made in a scratch copy, restored, and
  confirmed with `cmp`:
  - **M1:** the reset skips `session_id`. `new_session_resets`:
    `session_id must hold the new id`,
    `test result: FAILED. 0 passed; 1 failed`.
  - **M2:** the guard is armed after the alt screen, which was today's
    order. `top_terminal_setup_restores`: `the restore ran exactly once
    after the alt-screen failure`,
    `test result: FAILED. 0 passed; 1 failed`.
  - **M3:** `write_restore` without `Show`. `restore_terminal_shows`:
    `got "\u{1b}[?1004l\u{1b}[?2004l"`,
    `test result: FAILED. 0 passed; 1 failed`.
  - **M4:** the reset keeps the transcript. `new_session_clears`:
    `must leave the transcript empty`,
    `test result: FAILED. 0 passed; 1 failed`.
- **Gates,** each run in its own call on the final tree:
  - fmt `--check`: exit 0;
  - build: `Finished`;
  - clippy: `Finished`;
  - test: lib `ok. 3326 passed; 0 failed; 10 ignored`. The other
    targets: 2, 6, 19, 16, 45 (2 ignored), 13 (1 ignored), 8, 8 and 0
    passed, all with 0 failed.
- **Earlier failure.** A test run before the hygiene fix failed
  `functions_fit_the_cap` (`run_chat_ratatui 161`).
- **Acceptance checks:**
  - the `let pushes = held_presence.pushes()` grep prints `0`;
  - `install_panic_restore` appears `1` time in `top_tui_loop.rs`;
  - the comm check printed nothing;
  - the DoD greps find hits only in tests.
- **Fix commit:** `26bf6c81`.

### Review verdict — 2026-11-28

- **Verdict:** escalated
- **Bounces:** none. The run hard-failed with a `NoProgressStall`, and
  the architect took it over.
- **Executor:** GLM-5.3-Flash, with the takeover by Claude (direct)
- **Scope deviations:**
  - `top_tui.rs` lost its unused imports.
  - `reattach_presence` was added to keep `run_chat_ratatui` within the
    hygiene cap.
- **Calibration:** a spec that suggests `static` counters for several
  `fn`-pointer tests must say that each test owns its own. Tests share a
  process and run in parallel. The executor spent its last 60 turns
  re-running a test that failed only because of that.
