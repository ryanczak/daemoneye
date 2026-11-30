# Phase 07b — ghost-lifecycle: every spawn path publishes Skipped / Started / Completed / Failed, and a resume whose reply fails still runs its turn

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 07 (done)
**Estimated diff:** about +200 / −40 lines
**Tags:** language=rust, kind=behaviour, size=s

## Goal

This is ledger row A4b, second half. **PE decision 2026-11-30:** phase
07 was the pure refactor; this phase changes behaviour on purpose. M43
decision 4 ("a refactor keeps behaviour") does not apply to it.

Phase 07 put every ghost spawn path behind `src/daemon/ghost/spawn.rs`.
Each path's notices live in its own `SpawnNotices` impl in that file.
**Some paths still publish fewer notices than others:**
- **Resume** (`handle_resume_run`, `ResumeNotices`) publishes none. Its
  `failed` only logs.
- **The `spawn_ghost_shell` tool** (`ToolNotices`) publishes no Skipped
  when the concurrency cap is reached. It returns only its tool-result
  text.
- **A ghost spawning a ghost** (`NestedSpawnNotices`) publishes no
  Completed or Failed. Its `failed` only logs. The tool's result text
  ("…inject [Ghost Shell Completed] or [Ghost Shell Failed] events when
  done") is therefore false on that path.

**And resume leaks a slot.** `handle_resume_run` starts the session, which
commits the concurrency slot to it. It then sends two replies with
`.await?`, and only then spawns the turn. If either send fails (the
client went away), it returns before the turn is spawned. The turn is
what releases the slot, so the slot is never released.

**After this phase:**
- Every path publishes all four moments (Skipped, Started, Completed,
  Failed) on `crate::bus::global()`.
- A resume whose reply fails still runs its turn.
- Every notice a path publishes today keeps its exact text, kind, name
  and bus. This phase only adds notices.

## Facts (pre-verified 2026-11-30; do not re-derive)

- All six notice impls, `SilentNotices` and the test
  `each_paths_notices_keep_their_kind_name_and_text` are in
  `src/daemon/ghost/spawn.rs`. `publish_ghost_event(&Bus, GhostEvent,
  name, content)` is in `src/webhook/process.rs`.
- **`ResumeNotices` is a unit struct.** `handle_resume_run`
  (`src/daemon/server/handlers.rs`) builds it for `spawn::reserve`,
  `spawn::start`, and the spawned `spawn::run_turn`.
  - The run id is `id` (a `RunId`, displayed as `{id}`), and the runbook
    name is `plan.runbook`. Both are known before the reservation.
  - The function's doc comment explains why the replies go out
    **before** the turn is spawned: the client waits for its `Ok`, and the
    turn runs a whole AI loop. Spawning the turn does not block, so
    "replies first" is about not waiting on the turn, not about ordering.
- **`ToolNotices`** has `bus`, `runbook_name` and `job_id`. At the
  reservation, `spawn_ghost` (`src/daemon/executor/knowledge/ghost.rs`)
  builds one with an empty `job_id`. Only its `started` publishes today.
- **`NestedSpawnNotices`** has `session_id` (the parent's) and `turn`. It
  is used in `execute_ghost_tool_batch` (`src/daemon/ghost/turn_helpers.rs`).
  Its `failed` writes a `log::error!` and a `log_event("ghost_error", …)`.
  **Both stay.**
- **`ChatSpawnNotices`'s `completed`/`failed` titles** are:
  - `"[Ghost Shell Completed] AI-requested ghost shell finished for runbook: {rb} — session log: {log}"`
  - `"[Ghost Shell Failed] AI-requested ghost shell error for runbook: {rb} — {e} — session log: {log}"`

  The nested path uses these same two titles. It is the same tool, with a
  different consumer.
- In the test, `last(&seen, n, what)` asserts the capture vector holds
  exactly `n` notices and returns the last one.

## Required behaviour

1. **`ResumeNotices`** gains `bus`, `run_id` and `runbook_name` fields.
   Each notice is named after the runbook and published on its bus,
   which is `crate::bus::global()` in production:
   - `skipped`: `GhostEvent::Skipped`,
     `"[Ghost Shell Skipped] Resumed run {run_id} skipped — concurrency limit reached"`
   - `started`: `GhostEvent::Started`,
     `"[Ghost Shell Started] Resumed run {run_id} as ghost session {session_id} — session log: {session_log}"`
   - `completed`: `GhostEvent::Completed`,
     `"[Ghost Shell Completed] Resumed run {run_id} finished — session log: {session_log}"`
   - `failed`: keeps its `log::error!`, and adds `GhostEvent::Failed`,
     `"[Ghost Shell Failed] Resumed run {run_id} error: {error} — session log: {session_log}"`

   `handle_resume_run`'s `Response::Error` replies stay as they are.
2. **`ToolNotices::skipped`** publishes `GhostEvent::Skipped`, named
   after the runbook:
   `"[Ghost Shell Skipped] AI-requested ghost shell skipped for runbook: {runbook_name} — concurrency limit reached"`.
   Its tool-result text stays.
3. **`NestedSpawnNotices`** gains `bus` and `runbook_name`. Its
   `completed` and `failed` publish exactly `ChatSpawnNotices`'s two
   titles. `failed` keeps its log line and `ghost_error` event as well.
   Share the publishing with `ChatSpawnNotices` (delegate to it, or use a
   common helper) rather than copying the format strings.
4. **A resume whose reply fails still runs its turn.**
   - Once the session has started, `handle_resume_run` spawns the turn
     whether or not the `SystemMsg` and `Ok` sends succeed. It then
     returns the first send error, if any.
   - Put the "send the replies, spawn the turn regardless, return the
     send result" step in one small function. Its test should not need a
     resumable run on disk. For example: `reply_then_run(tx, replies,
     turn: impl Future + Send + 'static) -> Result<()>`. Name and shape
     are your choice.
   - Update the doc comment so it states the new rule.
5. **Tests.**
   - **`each_paths_notices_keep_their_kind_name_and_text`** becomes
     `each_paths_notices_name_kind_and_text`. Its silence assertions for
     resume, the tool's skipped and the nested completed/failed become
     title and `kind` assertions:
     - resume: all four rule-1 titles;
     - tool: the rule-2 skipped title;
     - nested: the two rule-3 titles.

     Use the fixed arguments the test already uses, plus run id `r-1`.
     Write each expected title from the rule's text above, **not** from a
     test run's output. Hooks that still publish nothing keep their
     silence assertions:
     - the tool's `completed`/`failed`, because its consumers report them;
     - `ChatSpawnNotices`'s `skipped`/`started`;
     - every `SilentNotices` hook;
     - `NestedSpawnNotices`'s `skipped`/`started`.
   - **New test, `a_resume_whose_reply_fails_still_runs_its_turn`.** Rule
     4's function, given a writer whose every write fails, still runs the
     turn future it was given, and returns `Err`.
     - The turn future signals a `tokio::sync::oneshot`, or sets a flag.
     - The test awaits that signal under a timeout of at most 5 s.
     - **Red first.** Write the test against a copy of today's behaviour
       (send, `?`, then spawn) inside the new function. Run it, and paste
       the failure. Then fix the function.
   - **`tool_path_publishes_one_started_notice`** (in
     `knowledge/ghost.rs`) still passes, unchanged.
6. **Docs.**
   - In CLAUDE.md's "Ghost Shell conventions", the **Lifecycle events**
     bullet says every spawn path publishes all four, including resume
     and a ghost spawning a ghost.
   - In `src/daemon/executor/mod.rs`, the `ToolCallOutcome::SpawnGhostSession`
     doc says the caller "must `tokio::spawn`". The nested consumer
     awaits instead, so reword it to say the chat consumer spawns the turn
     and a ghost caller awaits it. Change that doc comment only.

## Statement of work

**Closed file list.** If the compiler names another file, write down why
in the Update Log before you edit it.
- `src/daemon/ghost/spawn.rs`
- `src/daemon/server/handlers.rs`
- `src/daemon/executor/knowledge/ghost.rs` (rule 2's construction only,
  if needed)
- `src/daemon/ghost/turn_helpers.rs` (rule 3's construction)
- `src/daemon/executor/mod.rs` (rule 6's doc comment)
- `CLAUDE.md` (the one bullet)
- This doc, the milestone README's row 07b, and `docs/dev/NEXT.md`.

**How to work.**
- **First edit, by turn 10:** rule 4's function, holding today's behaviour
  (send, `?`, spawn), and its test. Run the test by exact name, and paste
  the red. Then make the fix, and paste the green.
- **Then the impls,** in rules 1–3 order. Update each construction site
  as the compiler names it.
- **Then rule 5's test changes.** Run that test by exact name, and paste
  the pass.
- **Then rule 6.**
- The verifier stops a run after 6 consecutive edits that leave one file
  with compile errors. Change a struct's fields and its construction sites
  together, or one right after the other.
- **Do not read:** `src/daemon/executor/*` other than the files named,
  `src/bus/*`, `src/shell/*`, `src/webhook/*` beyond
  `publish_ghost_event`, `src/daemon/scheduled.rs`.
- Make a file edit at least every 10 turns.

**Running commands:**
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it.
- **`cargo build` does not compile tests.** Use `cargo test --no-run`.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` and no `sed -i`, even to undo something. Use the edit
  tools.
- **Never run `git stash`, `git checkout` or `git reset`.** To undo a
  broken file, run `git show HEAD:<path>`, write that content back with
  the whole-file write tool, and redo your edits.
- **Before you finish,** check that
  `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
  **3299**. That is phase 07's 3298 plus 1.
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside a `#[cfg(test)]` item.
- **A test killed by a timeout is a hang, not a slow test.**
- **Run every acceptance command once, on the final tree.**
- **Write the evidence entry.** Spec step 4 requires an Update Log entry
  that pastes the gate output. Phase 07 was bounced partly for leaving it
  out.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 200.

## Acceptance criteria

- [ ] `grep -c 'Resumed run' src/daemon/ghost/spawn.rs` prints `4` or
      more. On the drafting commit it prints `0`.
- [ ] `grep -c 'ghost shell skipped for runbook' src/daemon/ghost/spawn.rs`
      prints `1` or more. On the drafting commit it prints `0`.
- [ ] `grep -c 'fn each_paths_notices_name_kind_and_text' src/daemon/ghost/spawn.rs`
      prints `1`.
- [ ] `a_resume_whose_reply_fails_still_runs_its_turn` passes. Paste its
      red run (step "First edit") and its green run.
- [ ] `each_paths_notices_name_kind_and_text` and
      `tool_path_publishes_one_started_notice` pass. Paste both.
- [ ] **Lib count is 3299.** Paste the number.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above, plus the files you wrote down.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`**
      in production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints into an Update Log entry
      headed `### Update — <date> (evidence)`. A `panicked` line that ends
      in `... ok` is a test name, not a failure. If the only failure is
      `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when rule 6 is
   written and the tree compiles with `cargo test --no-run`.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written and the tree is committed.

## Authorizations

- New lifecycle notices for resume, the tool's Skipped, and the nested
  Completed/Failed (ledger A4b; PE decision 2026-11-30, split 07 / 07b).
- The resume reply/turn ordering change, and the helper function plus its
  test.
- The rename of `each_paths_notices_keep_their_kind_name_and_text`.

## Out of scope

- Any notice on a runbook-load failure, or on a narrowing or host
  refusal.
- Changing a notice that is already published: its text, kind, name or
  bus. That covers the webhook's Skipped being named after the alert.
- `GhostSlot`'s drop counting an unused slot as `Failed` in the stats.
- The scheduler and webhook paths, which already publish all four.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 15:20 (started)

Work has begun on phase 07b. Status flipped to `in-progress` (this doc and the
milestone README's row 07b). Task breakdown for Spec step 1:

1. **Rule 4 first (red then green).** Add the reply/turn helper to
   `src/daemon/server/handlers.rs` holding today's behaviour (send, `?`, spawn)
   plus its test `a_resume_whose_reply_fails_still_runs_its_turn` with a
   failing writer and a oneshot turn signal. Run it by exact name, paste the
   red. Then fix the ordering (spawn the turn regardless, return the first
   send error) and paste the green.
2. **Rule 1:** give `ResumeNotices` `bus`, `run_id`, `runbook_name`; publish
   all four moments on its bus with the rule-1 texts; `failed` keeps its
   `log::error!`.
3. **Rule 2:** `ToolNotices::skipped` publishes `GhostEvent::Skipped` with the
   rule-2 title; the tool-result text stays.
4. **Rule 3:** `NestedSpawnNotices` gains `bus` and `runbook_name`; its
   `completed`/`failed` publish `ChatSpawnNotices`'s two titles (shared via a
   helper or delegation, not copied strings); `failed` keeps its log pair.
5. **Rule 5:** rename the notice test to
   `each_paths_notices_name_kind_and_text`, convert the silence assertions for
   resume / tool skipped / nested completed+failed into title+kind
   assertions using the fixed arguments plus run id `r-1`; keep the remaining
   silence assertions; keep `tool_path_publishes_one_started_notice` passing.
6. **Rule 6:** the CLAUDE.md Lifecycle events bullet and the
   `ToolCallOutcome::SpawnGhostSession` doc comment.
7. **Acceptance criteria** on the final tree, then the four gates and the
   `(evidence)` Update Log entry.

Working file list is the spec's closed list; nothing else is expected.

### Update — 2026-11-30 15:45 (evidence)

All work done on the final tree. Gate runs (each command run once, in its own
tool call, `timeout_secs: 600`):

**`cargo fmt --all -- --check`** — exit 0, no output (FMT_OK).

**`cargo build`** (tail):
```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 9.34s
```

**`cargo clippy --all-targets --all-features -- -D warnings`** (tail):
```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 16.81s
```

**`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`** —
every line the command prints:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3289 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.33s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.42s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Lib count:**
```
$ cargo test --lib -- --list 2>/dev/null | grep -c ': test$'
3299
```

**Rule 4 red run** (helper held today's behaviour: send, `?`, spawn — the turn
never ran):
```
$ cargo test --lib -- --exact daemon::server::handlers::tests::a_resume_whose_reply_fails_still_runs_its_turn
running 1 test
test daemon::server::handlers::tests::a_resume_whose_reply_fails_still_runs_its_turn ... FAILED

failures:

---- daemon::server::handlers::tests::a_resume_whose_reply_fails_still_runs_its_turn stdout ----

thread 'daemon::server::handlers::tests::a_resume_whose_reply_fails_still_runs_its_turn' (2571718) panicked at src/daemon/server/handlers.rs:539:14:
the turn's signal fires: RecvError(())
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
failures:
    daemon::server::handlers::tests::a_resume_whose_reply_fails_still_runs_its_turn
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3298 filtered out; finished in 0.00s
```

**Rule 4 green run:**
```
running 1 test
test daemon::server::handlers::tests::a_resume_whose_reply_fails_still_runs_its_turn ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3298 filtered out; finished in 0.00s
```

**Rule 5 runs:**
```
running 1 test
test daemon::ghost::spawn::tests::each_paths_notices_name_kind_and_text ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3298 filtered out; finished in 0.12s

running 1 test
test daemon::executor::knowledge::ghost::ghost_host_tests::tool_path_publishes_one_started_notice ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3298 filtered out; finished in 0.05s
```

**Acceptance-criteria greps:**
```
$ grep -c 'Resumed run' src/daemon/ghost/spawn.rs
8
$ grep -c 'ghost shell skipped for runbook' src/daemon/ghost/spawn.rs
2
$ grep -c 'fn each_paths_notices_name_kind_and_text' src/daemon/ghost/spawn.rs
1
```

**Closed file list:** `git diff --stat d93dddd4` names only `CLAUDE.md`,
`src/daemon/executor/mod.rs`, `src/daemon/ghost/spawn.rs`,
`src/daemon/ghost/turn_helpers.rs`, `src/daemon/server/handlers.rs`, this doc,
the milestone README (the spec's closed list; nothing added).

**Notes:** `Response` does not implement `Clone`, so `reply_then_run` takes
`Vec<Response>` by value rather than a slice of clones — the caller builds the
two replies anyway. The nested consumer delegates to `ChatSpawnNotices` for the
two shared titles (no copied format strings), per rule 3.
