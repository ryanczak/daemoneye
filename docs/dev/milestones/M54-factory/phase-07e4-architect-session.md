# Phase 07e4: the architect's session

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 07e3c
**Estimated diff:** ~450 lines, more than half tests
**Tags:** language=rust, kind=feature, size=s

## Goal

The architect drafts every phase of a milestone. Today each draft starts with an empty memory. This phase lets a step of the architect go on from its earlier steps, also after a daemon restart, and lets a person read what every role step said.

**The skeleton is committed** (`771ad8fb`). The types, the signatures, the file reads and writes and the daemon's wiring are done and compile. What is missing is the content of a few functions, and the tests.

## Behaviour

Each role step keeps `transcript.json` in its step directory. The architect's next step starts with the transcripts of its earlier steps, in order, and then its own brief. Without any transcript it starts from the docs alone, as today.

### 1. The loop keeps the last reply (`src/factory/role_loop.rs`)

Today the reply that ends a step is not in the history. When a result tool call is accepted, the history gets:

- the reply as an assistant message, with its calls up to and including the result call. The calls after it were never run and are left out;
- when calls before it in the same reply were run, one message with their results.

The result call itself has no result yet: `Transcript::new` gives it one. Nothing else in the loop changes.

### 2. Closing a transcript (`Transcript::new` in `src/factory/session.rs`)

- `closed` is true when `end` is `StepEnd::Architect(_)` or `StepEnd::Review(_)` and the last assistant message ends with a call that has no result.
- A closed transcript gets that call's result (`tool_call_id` and `tool_name` of the call). It joins the results of the same reply when there are some, and is a new `user` message otherwise. So every call of a closed transcript has exactly one result.
- The result says what became of the work:

  | Outcome | Text |
  |---|---|
  | `Park { detail, .. }` | `This step was not kept: its file changes are undone. <detail>` |
  | `Proposed { detail, .. }` | `Committed. A person is asked to approve it: <detail>` |
  | `Park` whose changes could not be undone (the detail begins with `NOT_PUT_BACK`), or `Error` | `This step was not kept. <detail>` |
  | any other | `Accepted.` |

- A person can answer after the transcript is written. So when a later step starts, `Transcript::settle` writes this result again from the run's record (`state.outcomes`). An approved change reads `Accepted.`. A `Proposed` that is still there was rejected, and reads `A person rejected this change, and it is undone: <detail>`.

- Every text is masked with `crate::ai::filter::mask_sensitive`: the content of each message, each tool result, and each string value inside a tool call's `arguments`. The arguments stay valid JSON; arguments that do not parse become `{}`.

### 3. What a step starts with (`carried` in `src/factory/session.rs`)

- A transcript that is not `closed`, or that is of another model, is left out.
- A tool result over 2,000 bytes becomes `[elided: <n> bytes of earlier output; run the call again if you need it]`, the text `compact_history` uses. Share it instead of writing it twice. A result of a role's result tool (`RESULT_TOOL_NAMES`) is not cut, here or in `compact_history`: it says what became of a step.
- While what is left is over `cap` bytes (by `role_loop::message_bytes`), the oldest transcript is dropped, always a whole one. When the newest alone is over the cap, nothing is carried.
- `turn` is `None` on every carried message.

### 4. The brief says so (`architect_brief` in `src/factory/roles.rs`)

With `continues`, § Your task begins with: `The messages above are from your own earlier steps of this milestone. The checkout may have changed since then: read a file again before you rely on it.` Without it the brief is the same as before.

**Known limits.**
- A Gemini thought signature is not kept in a transcript (`ToolCall` skips it).
- A transcript that cannot be read is left out, with a warning in the log.

## Scope

You have 1200 turns. This phase needs far fewer. The run is stopped after 100 turns without an edit, so **make the first edit within your first 15 turns**. Read only the files below; widen only when it is absolutely necessary, and say why in the Update Log.

**Files, in the order to change them:**

1. `src/factory/session.rs` (90 lines): `Transcript::new` and `carried`. Start here.
2. `src/factory/session_tests.rs`: it has one working test and a `user(...)` helper to copy.
3. `src/factory/role_loop.rs` (490 lines): `run_calls`, `CallsOutcome` and `converse`; the elided text in `compact_history`. Then `role_loop_tests.rs`: `a_valid_result_ends_the_step` shows how a scripted step runs.
4. `src/factory/roles.rs`: `architect_brief` only. Then `roles_tests.rs`: `the_architect_brief_carries_the_note_and_the_phases` is the pattern.
5. `src/daemon/factory/role_runner_tests.rs`: `a_draft_is_committed_and_reported` is the pattern. The double's `sent` holds every message of each model call. A fixture's state does not change by itself: after the first draft, push its step id to `fx.state.architect_steps` and its outcome into `fx.state.outcomes`.

**Already done, do not change:** `src/daemon/factory/role_runner.rs`, `src/factory/state.rs`, `src/factory/step_dir.rs`.

**Facts:**
- `Message`, `ToolCall { id, name, arguments: String, thought_signature }` and `ToolResult { tool_call_id, tool_name, content }` are in `src/ai/types/wire.rs`, exported from `crate::ai`.
- `src/factory` must not name `crate::daemon`.
- Production code has no `unwrap`, `expect` or `panic!`. All five files are far below the 800-line cap.
- The built-in masking rules always work in tests. A value that is masked: `format!("sk-ant-api03-{}", "a1B2".repeat(20))`.
- A hook removes imports that only tests use from a production file. Put such an import in the test file.

## Spec

1. **Transcripts** — `Transcript::new` and `carried`, with their tests.
2. **The loop's last reply** — with its tests.
3. **The brief** — with its test.
4. **The runner's tests.**
5. **Evidence** — the mutations, then the four gates.

The tests, by name:

- `session_tests.rs`
  - `a_finished_step_is_closed_with_its_outcome`: all three texts; with and without results of the same reply; exactly one result for each call
  - `a_step_without_a_result_is_not_carried`
  - `a_transcript_holds_no_secret`: in a content, a result and an argument; the arguments still parse
  - `old_output_is_cut_and_old_steps_are_dropped`
  - `another_models_steps_are_not_carried`
- `role_loop_tests.rs`
  - `a_step_goes_on_from_its_session`: the model is sent the session, then the brief; `report.messages` begins with the brief
  - `the_reply_that_ends_a_step_is_kept`: with a call before and a call after the result call
- `roles_tests.rs`
  - `a_brief_says_that_it_goes_on`
- `role_runner_tests.rs`
  - `the_architect_remembers_its_earlier_step`: the second draft is sent the first brief, the first result with `Accepted.`, then its own brief with the sentence of § 4
  - `a_lost_transcript_starts_from_the_docs`: with the file removed, and with a file that is not JSON; the draft works and its brief has no such sentence

## Acceptance criteria

- [x] The ten tests above exist and pass. This prints 10:
  `grep -rhoE 'fn (a_finished_step_is_closed_with_its_outcome|a_step_without_a_result_is_not_carried|a_transcript_holds_no_secret|old_output_is_cut_and_old_steps_are_dropped|another_models_steps_are_not_carried|a_step_goes_on_from_its_session|the_reply_that_ends_a_step_is_kept|a_brief_says_that_it_goes_on|the_architect_remembers_its_earlier_step|a_lost_transcript_starts_from_the_docs)\b' src | sort -u | wc -l`
- [x] `grep -rn 'bytes of earlier output' src/factory --include=*.rs | grep -v _tests.rs | wc -l` prints 1.
- [x] `git diff --stat 771ad8fb -- src/daemon/factory/role_runner.rs src/factory/state.rs src/factory/step_dir.rs tests Cargo.toml` prints nothing.
- [x] Each of these mutations makes a named test fail. Run `cargo test --lib factory::` once for each, restore the file by undoing the edit (not from a backup copy), and paste the `panicked at` line and the `test result:` line of that run:
  1. `carried` keeps transcripts that are not closed;
  2. `carried` keeps transcripts of another model;
  3. the calls after the result call are kept in the last reply;
  4. the arguments are not masked.
- [x] `grep -c '^### Update .*(end-to-end verification)' docs/dev/milestones/M54-factory/phase-07e4-architect-session.md` prints 1. That entry holds the mutations and the `test result:` line of the full `cargo test`.
- [x] The four gates pass: `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`. The full test run takes about 7 minutes: give it `timeout_secs` 1200 and run it once.
- [x] bug-07e4-1: `grep -rhoE 'fn (an_outcome_is_never_elided|a_compaction_keeps_earlier_outcomes)\b' src/factory | sort -u | wc -l` prints 2 (0 at the bounce), and both pass.
- [x] bug-07e4-2: `grep -cE 'fn a_rejected_change_is_not_called_committed\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e4-3: `grep -cE 'fn a_step_that_is_not_put_back_does_not_say_undone\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] All four gates pass again after the fixes. A fix may change `src/daemon/factory/role_runner.rs`, so the third criterion above no longer applies to that file.

## Out of scope

- The escalation step itself (08b). `architect_steps` already counts it.
- Summarising old steps with a model.
- Showing a transcript in the chat or in `top` (10d).

## Update Log

### Update — 2026-12-29 01:20 (started)

Working through the Spec in order: `Transcript::new` and `carried` first, then
the loop's last reply, the brief, and the runner's tests. The skeleton
(`771ad8fb`) compiles; the two session functions are stubs.

### Update — 2026-12-29 03:24 (takeover)

The executor's run was stopped by the PE after 211 turns (`user_stop`). One of its tests failed because `the_result_call` looked only at the last message, which holds the results when the reply had other calls. It then wrote over 100 `dbg_*` tests, one per turn, without changing the function. The governor does not see such a loop, because every turn edits a file.

The architect took the phase over (assist 1 of 3), commit `419d7e25`. Kept from the run: `outcome_text`, the masking and the shape of the module. Changed: the closing call is looked for in the last assistant message; a transcript is masked after it is closed, so the outcome's detail is masked too; long output is cut before the cap is applied, not after; no `expect`. The tests of `session.rs` are written again.

### Update — 2026-12-29 03:24 (end-to-end verification)

Each mutation was made alone, run with `cargo test --lib factory::` and undone. The first four are those of the criteria.

```text
1 unclosed kept
thread 'factory::session::tests::a_step_without_a_result_is_not_carried' panicked at src/factory/session_tests.rs:149:9:
test result: FAILED. 257 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 47.20s

2 other model kept
thread 'factory::session::tests::another_models_steps_are_not_carried' panicked at src/factory/session_tests.rs:225:5:
test result: FAILED. 257 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 47.24s

3 later calls kept
thread 'factory::role_loop::tests::the_reply_that_ends_a_step_is_kept' panicked at src/factory/role_loop_tests.rs:752:5:
test result: FAILED. 257 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 47.23s

4 arguments unmasked
thread 'factory::session::tests::a_transcript_holds_no_secret' panicked at src/factory/session_tests.rs:168:5:
test result: FAILED. 257 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 47.17s

5 answered call counts
thread 'factory::session::tests::a_step_without_a_result_is_not_carried' panicked at src/factory/session_tests.rs:148:9:
test result: FAILED. 257 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 47.22s

6 not cut first
thread 'factory::session::tests::old_output_is_cut_and_old_steps_are_dropped' panicked at src/factory/session_tests.rs:187:5:
test result: FAILED. 257 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 47.20s

7 session sent, sentence missing
thread 'daemon::factory::role_runner::tests::the_architect_remembers_its_earlier_step' panicked at src/daemon/factory/role_runner_tests.rs:1191:5:
thread 'factory::roles::tests::a_brief_says_that_it_goes_on' panicked at src/factory/roles_tests.rs:379:5:
test result: FAILED. 256 passed; 2 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 46.94s
```

The gates: `cargo fmt --all -- --check`, `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings` exit 0. `cargo test` exits 0; the library's line:

```text
test result: ok. 5437 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 379.17s
```

### Update — 2026-12-29 03:59 (bug-07e4-1 to bug-07e4-3 fixed)

Commit `de0aef35` (assist 2 of 3, by the architect).

- Bug 1: `is_outcome` in `role_loop.rs` keeps the results of the result tools out of both cuts.
- Bug 2: `earlier_session` settles each transcript with `state.outcomes`. This also covers a transcript that a crash left beside another recorded outcome.
- Bug 3: a park that begins with `NOT_PUT_BACK` does not say that the changes are undone. An `Error` outcome does not read `Accepted.` either.

§ 2 and § 3 say so now. Each mutation alone, with `cargo test --lib factory::`:

```text
bug 1: outcomes cut when carried
thread 'factory::session::tests::an_outcome_is_never_elided' panicked at src/factory/session_tests.rs:269:9:
test result: FAILED. 262 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 52.11s

bug 1: outcomes elided in a compaction
thread 'factory::role_loop::tests::a_compaction_keeps_earlier_outcomes' panicked at src/factory/role_loop_tests.rs:794:5:
test result: FAILED. 262 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 52.16s

bug 2: the run's record is not asked
thread 'daemon::factory::role_runner::tests::a_rejected_change_is_not_called_committed' panicked at src/daemon/factory/role_runner_tests.rs:1269:17:
test result: FAILED. 262 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 50.75s

bug 3: every park says undone
thread 'daemon::factory::role_runner::tests::a_step_that_is_not_put_back_does_not_say_undone' panicked at src/daemon/factory/role_runner_tests.rs:1287:9:
test result: FAILED. 262 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 51.33s
```

The four gates pass again. `cargo test` exits 0; the library's line:

```text
test result: ok. 5442 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 379.42s
```

### Review verdict — 2026-12-28

- **Verdict:** escalated
- **Bounces:** 1 (bug-07e4-1 to bug-07e4-3, two of them major). The architect took the phase over from a stopped run and fixed the bugs in `de0aef35`. This second review filed none.
- **Executor:** GLM-5.3-Flash (stopped by the PE after 211 turns), then Claude Code (direct)
- **Verified at review:** the four gates, each run once (lib `5442 passed; 0 failed; 10 ignored`), every criterion above and every bug's definition of done. Each bug's test fails on a mutation that brings the bug back. Nine more mutations were caught over the two reviews. No test wrote to the real `~/.daemoneye`.
- **Scope deviations:** none
- **Notes, none blocking, from reading the code:**
  1. A crash between `transcript.json` and `result.json`, then a rerun that parks before `begin` (an API key that is gone, for instance): the first try's commit stays on the branch, but the settled text says that its changes are undone. It needs both failures in a row.
  2. Steps are matched by the model's id alone. Two `[models]` entries with one id at different providers share a session.
  3. Masking covers the string values of a call's arguments, as § 2 says. A secret used as an object key would be written.
  4. `transcript.json` on disk keeps the text of the step's end. A person who reads it after an answer still sees "A person is asked to approve it"; 10d should show the run's record beside it.
- **Calibration:** a text that says what became of a step has to be read against the record when it is used, not only when it is written. A spec that cuts "tool results" has to say which ones carry meaning of their own.
