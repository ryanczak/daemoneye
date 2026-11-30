# Phase 04 — ipc-protocol: the dead and one-sided IPC variants go, `Ask.model` goes, and a refused resume is an error

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 03 (done)
**Estimated diff:** about +90 / −200 lines
**Tags:** language=rust, kind=refactor, size=m

## Goal

This is ledger row A7, minus the protocol version, which phase 04b takes
once its mechanism is decided. The architect surveyed every `Request` and
`Response` variant on 2026-11-29, counting the client-side uses
(`src/cli`, `src/main.rs`) and the daemon-side uses of each. Six variants
or fields have a use on only one side, or none:

| Item | Today | This phase |
|---|---|---|
| `Response::ScheduleRemoveResponse` | Never built and never matched. It is a stray copy of `Request::ScheduleRemoveResponse`. | removed |
| `Response::ScheduleList` / `ScriptList` / `RunbookList` | The daemon sends them during `list_schedules`, `list_scripts` and `list_runbooks`. No client matches them, and the chat loop's `_ => {}` drops them. | removed, with their sends |
| `Request::ResetSessionToolCount` | It has a handler (`handle_reset_tool_count`) and an ingress arm, but no sender. | removed, with its handler |
| `Request::Ask.model` | Both senders pass `None`, and the dispatcher drops it with `..`. | removed |

One more change: `handle_resume_run` reports each refusal as a
`Response::SystemMsg` followed by `Response::Ok`. So
`daemoneye run resume <bad id>` prints the reason and **exits 0**. After
this phase a refusal is one `Response::Error`, and the command exits
non-zero.

The model-facing text of `list_schedules`, `list_scripts` and
`list_runbooks` does not change (M43 decision 4).

## Facts (pre-verified 2026-11-29; do not re-derive)

- **Wire compatibility.**
  - No IPC type uses `deny_unknown_fields`. A 2.14 client's `Ask` with
    `"model": null` or `"model": "opus"` still parses once the field is
    gone, because serde ignores unknown fields.
  - A 2.14 daemon never sent the removed `Response` frames in reply to
    anything a client waited on, so no client is left waiting.
  - `Request::Ping` is sent from `daemon_liveness` in `src/daemon/mod.rs`,
    which the CLI calls. It is **not** one-sided. Leave it.
- **The item structs.** `ScheduleListItem`, `ScriptListItem` and
  `RunbookListItem` (in `src/ipc_types.rs`) are built in
  `executor/schedule.rs` and `executor/knowledge/artifacts.rs`. Today
  those vectors exist mainly to be sent. After the sends go:
  - if a tool's result text still reads the vector, keep the struct;
  - if nothing outside `ipc_types.rs` and `ipc_tests.rs` uses the struct,
    remove it.

  Either way, the result text must come out the same.
- **Tests that go with the removed variants:**
  - `response_schedule_list_roundtrip` and
    `response_script_list_roundtrip`, both in `src/ipc_tests.rs`;
  - the `model` field in `request_ask_roundtrip`'s fixture, and its
    assertion. The test stays, minus that field.

  Every other `Ask { …, model: None }` fixture loses its `model` line:
  - `src/ipc_tests.rs` (`request_ask_optional_fields_none`);
  - `src/daemon/server/ingress.rs` (the `ask` test helper);
  - `src/cli/commands/ask.rs` and `src/cli/commands/stream_ask.rs`, the
    two real senders.

  (Other `model: None` hits in the tree belong to other structs, such as
  agents, runs and `active_model`. Leave them alone.)
- **Dispatch.** `src/daemon/server/mod.rs` matches `Request::Ask {
  query, session_id, prompt, chat_width, .. }`. The `..` is there only to
  drop `model`. After the change, list every field and remove the `..`,
  so a future field cannot be ignored silently.
  `src/daemon/server/ingress.rs` matches `Ask { session_id, prompt, .. }`.
  That one stays as it is, since it only checks names.
- **`handle_resume_run`** (`src/daemon/server/handlers.rs`) has five
  refusal paths, each `SystemMsg(reason)` then `Ok`: a bad run id, a
  `resume_plan` error, the ghost concurrency limit, a missing runbook, and
  `start_session_with_config` failing.
  - The success path, `SystemMsg("Resumed run …")` then `Ok`, is unchanged.
  - The client is `src/cli/commands/run_resume.rs`. It prints `SystemMsg`,
    returns on `Ok`, and bails on anything else.
  - `handlers.rs` has no test module today.
  - Test constructors: `SessionStore::new()`, `ScheduleStore::new_empty()`
    and `Config::default()`. tokio implements `AsyncWrite` for `Vec<u8>`,
    so a `Vec<u8>` can be the `tx`.
  - The bad-run-id path returns before it touches any store.
- **`docs/design-reference.md`** lists `ScheduleList`, `ScriptList` and
  `RunbookList` among the response frames, in three bullet lines. Those
  lines go.

## Required behaviour

1. **Remove the four `Response` variants**, their `name()`-style arms in
   `src/ipc_types.rs`, the three sends, and any item struct left with no
   user, per the Facts. The result text of each list tool is unchanged.
2. **Remove `Request::ResetSessionToolCount`**, its dispatch arm, its
   ingress arm and `handle_reset_tool_count`.
3. **Remove `Ask.model`**, and every `model:` line in an `Ask` fixture or
   sender. The dispatch arm in `server/mod.rs` names every remaining field
   and has no `..`.
4. **`handle_resume_run`.** Each of the five refusal paths sends exactly
   one `Response::Error(reason)`, with the reason text as today, and no
   `Ok`. In `run_resume.rs`, a `Response::Error(e)` arm returns
   `Err(anyhow!(e))`, so the command prints it and exits non-zero. The
   success path is unchanged.
5. **New tests:**
   - **`a_resume_with_a_bad_run_id_replies_one_error`**, in a new
     `#[cfg(test)] mod tests` in `src/daemon/server/handlers.rs`.
     1. Call `handle_resume_run` with a `Vec<u8>` writer and the run id
        `"not-a-run"`.
     2. Split the bytes on `\n`, and parse each non-empty line as a
        `Response`.
     3. Assert there is exactly one line, that it is a `Response::Error`,
        and that its text contains `not a run id`.

     **Red first:** today the test sees a `SystemMsg` and an `Ok`. Run it
     before the fix, and paste the failure.
   - **`ask_from_a_2_14_client_still_parses`**, in `src/ipc_tests.rs`.
     Parse two JSON strings as `Request`: an `Ask` with `"model": null`
     and one with `"model": "opus"`, each also carrying `query`,
     `session_id`, `prompt` and `chat_width`. Assert both parse as
     `Request::Ask` with the right `query`. It is a preservation test:
     write it first, and it passes before and after.
6. **Docs:** remove the three `docs/design-reference.md` bullet lines.

## Statement of work

**Closed file list.** If the compiler names another file, write down why
in the Update Log before you edit it.
- `src/ipc.rs`, `src/ipc_types.rs`, `src/ipc_tests.rs`
- `src/daemon/server/mod.rs`, `src/daemon/server/ingress.rs`,
  `src/daemon/server/handlers.rs`
- `src/daemon/executor/schedule.rs`,
  `src/daemon/executor/knowledge/artifacts.rs`
- `src/cli/commands/ask.rs`, `src/cli/commands/stream_ask.rs`,
  `src/cli/commands/run_resume.rs`
- `docs/design-reference.md`
- This doc, the milestone README's row 04, and `docs/dev/NEXT.md`.

**How to work:**
1. **First edit by turn 6:** add `ask_from_a_2_14_client_still_parses`
   and `a_resume_with_a_bad_run_id_replies_one_error`. Run each once by
   exact name: the first passes and the second fails. Paste both results.
2. Rule 4: fix `handle_resume_run` and `run_resume.rs`. Re-run the resume
   test, and paste the pass.
3. Rules 1–3, one at a time. After each, run `cargo test --no-run`, not
   `cargo build`: `cargo build` does not compile the test files, and
   several sites are in tests.
4. Rule 6.
5. Make a file edit at least every 10 turns.

**Running commands:**
- Pass `timeout_secs: 600` for every `cargo` call. The bash tool kills a
  command after 30 s otherwise.
- Never background a command and then poll it.
- **A test killed by a timeout is a hang, not a slow test.**
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside the `#[cfg(test)]` item.
- **Do not use `sed -i`.** Make edits with the edit tools.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` passes: in phase 03 one blew a file up to 6.5 MB. Make each
  edit with the edit tools, with enough context to match exactly one place.
- **Never run `git stash`, `git checkout` or `git reset`** in this tree.
- **To undo a broken file,** run `git show HEAD:<path>` and write that
  content back with the whole-file write tool. Then redo your edits.
- **Edit the narrowest span you can.** A wide replacement in a test file
  can delete a neighbouring test. Before you finish, check that
  `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
  `3290`. That is the 3280 tests that run plus the 10 ignored ones, and it
  printed 3290 before this phase, which deletes 2 tests and adds 2.
- **Run every acceptance command on the final tree.**

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 150.

## Acceptance criteria

- [ ] `grep -rnE 'ResetSessionToolCount|handle_reset_tool_count|Response::(ScheduleRemoveResponse|ScheduleList|ScriptList|RunbookList)\b' src tests docs/design-reference.md`
      prints nothing.
- [ ] `grep -nE '^\s+(ScheduleList|ScriptList|RunbookList) \{' src/ipc.rs`
      prints nothing, and `grep -c 'ScheduleRemoveResponse' src/ipc.rs`
      prints `2`. (Those two are `Request::ScheduleRemoveResponse` and the
      doc comment that names it, and both stay.)
- [ ] `grep -nE '(ScheduleList|ScriptList|RunbookList) \{' docs/design-reference.md`
      prints nothing.
- [ ] `grep -rn 'model: None' src/cli/commands/ask.rs src/cli/commands/stream_ask.rs src/daemon/server/ingress.rs`
      prints nothing.
- [ ] `grep -n 'chat_width,$' -A1 src/daemon/server/mod.rs` shows no `..`
      on the line after the `Ask` arm's `chat_width,`. Paste the arm.
- [ ] `a_resume_with_a_bad_run_id_replies_one_error` fails before rule 4
      and passes after it. Paste both runs.
      `ask_from_a_2_14_client_still_parses` passes before and after.
- [ ] **The model-facing text is unchanged.** Paste the `git diff` hunks of
      `schedule.rs` and `artifacts.rs`. They remove only the frame sends,
      and any lines only those sends used. No `format!` string changes.
- [ ] **Lib count equals phase 03's final count.** That is 3280 if phase 03
      ended where it was specified: this phase deletes 2 tests and adds 2.
      Paste the count.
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
      failure is `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when step 3's last
   `cargo test --no-run` succeeds.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Removing the six items in the Goal table, and their tests.
- Changing `handle_resume_run`'s refusal replies to `Response::Error`, and
  `daemoneye run resume`'s exit status on a refusal.

## Out of scope

- The protocol version (phase 04b).
- `Request::Ping`, and any other variant not in the Goal table.
- Boxing or restructuring any other variant.

## Update Log

<!-- entries appended below this line -->
