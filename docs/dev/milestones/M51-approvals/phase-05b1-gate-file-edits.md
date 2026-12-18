# Phase 05b1 — gate-file-edits: edit_file through the one gate

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-18
**Depends on:** phase 05a2 (`SessionCtx.human`, the command gate as the pattern)
**Estimated diff:** about +450 lines: one new helper file with its tests, eight call sites, plumbing for `human` and the session store, and two test helpers rewired.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).

## Goal

Every `edit_file` operation (edit, create, delete, copy; local or `host`; with or without `sudo`) asks through the daemon's one gate, exactly as `run_terminal_command` does since phase 05a1. The tool shows the one `ApprovalPrompt` panel instead of `EditFilePrompt`. `[approvals] file_edits` and `sudo_file_edits` decide it, a session grant covers one path, and an unattended turn is refused instead of asked.

## You have 1200 turns (max_turns). Use them efficiently.

Read only the files the Facts name; widen only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 10.** Edit 1 is the new file `src/daemon/executor/file_ops/file_gate.rs`, declared in `file_ops/mod.rs`.

## Facts (checked at drafting against `81e1180c`)

1. **The eight prompt sites.** Each one sends `Response::EditFilePrompt`, then calls `await_edit_file_response(id, client)`. Four are in `file_ops/ops.rs` (edit and create, local and remote), two in `ops_delete.rs` and two in `ops_copy.rs`.
   - Replace each pair with one call to a new helper in `file_gate.rs`. It returns the same `Result<_, ToolCallOutcome>` shape the pair gives today, so each site keeps its flow.
   - **Keep `await_edit_file_response`.** The config, skill and kit writers (`dispatch_config.rs`, `dispatch_skills_write.rs`, `knowledge/kit_writes.rs`) still use it until phases 05d–05e.
2. **The pattern** is `ask_command_gate` in `src/daemon/executor/command_gate.rs`. It builds a `GateCall` (`src/daemon/approval/ask.rs`), calls `run_gate(&approvals_config(), sessions, &call, client)`, and maps `GateOutcome`.
   - Use `command_gate::approvals_config()`, and `approvals_guard` in tests. Widen their visibility as needed.
   - The engine decides the mode, the floor and the `[A]` offer (`session_offer`). Never compute them in the helper.
3. **The request.**
   - With `sudo`: `Gate::SudoFileEdits` with `scope: None`. This gate offers no grant.
   - Otherwise: `Gate::FileEdits`. The scope is the path the call writes. For a copy that is `dest_path`, not `path`.
   - On a named host the scope is `"<host>:<path>"`, so a grant on one host never covers another.
4. **The panel.**
   - `title` by operation: `"Edit file"`, `"Create file"`, `"Delete file"`, `"Copy file"`.
   - `where_label`: the path, or `"<host>:<path>"` on a named host.
   - `lines`: a copy adds `"<path> → <dest_path>"`; a sudo call adds a line containing `as root via sudo`.
   - `diff`:
     - an edit gives the unified diff of `old_string` → `new_string`;
     - a create gives the unified diff of the empty text → `content`;
     - delete and copy give `None`.
     - Build the diff with `similar::TextDiff`, as `render_diff` in `src/config/edit.rs` does, with headers naming the path.
   - `subject`: the path.
   - Colouring and clipping the panel's diff is phase 07's work, not this phase's.
5. **Outcomes and counters.** Mirror `await_edit_file_response`'s counters, `crate::daemon::stats::inc_file_edits_approved()` and `inc_file_edits_denied()`:
   - `Approved`: approved +1.
   - `Refused(text)`: denied +1, then `ToolCallOutcome::Result(text)`.
   - `Redirect(text)`: denied +1, then `ToolCallOutcome::UserMessage(text)`.
   - Phase 05a1 bounced for dropping counters. Test them.
6. **`human` and the store.** `file_ops::run_edit_file` takes neither today. Thread the `SessionCtx`'s `&SessionStore` and its `human` (phase 05a2) from `route.rs` through `dispatch_files::dispatch` into `run_edit_file` and down to each site.
   - A ghost's `edit_file` is refused before any prompt today (`GhostCtx`). Keep that; the gate never sees a ghost.
   - The `~/.daemoneye/` refusal (`validate_edit_file_request`) stays ahead of the gate.
7. **Test fallout.** `auto_approve_channel` and `approve_and_answer_channel` in `file_ops/ops_tests.rs` answer an `EditFilePrompt` with `EditFileResponse`, and they back most file-op tests.
   - Switch them to answer a `Response::ApprovalPrompt` with `Request::ApprovalResponse { id, answer: ApprovalAnswer::Once }`, and to record the frame.
   - Every assertion that read an `EditFilePrompt` maps to the frame:
     - the path → `where_label`;
     - the operation → `title`;
     - `sudo` → gate `sudo_file_edits`;
     - "exactly one prompt" → exactly one `ApprovalPrompt`.
   - **Never weaken or delete an assertion.**
   - With no guard, the default `file_edits = "ask"` still prompts, so tests that expect a prompt keep one.
8. **Caps.**
   - `ops.rs` is 663 lines, under the 800-line production cap. `ops_tests.rs` is 1706 lines, under the 2000-line test cap.
   - Put the new tests in `file_gate.rs`'s own tests file.
   - Functions stay at or under 150 lines.
   - A file pushed over a cap gets an allowlist line equal to its measured `wc -l`, with a reason.
9. **The lint-fix hook** deletes imports only tests use. Import test-only items inside the test module.
10. **Timing.** The full lib suite takes about 170 s; `cargo test --lib daemon::executor` takes about 95 s.

## Closed file list

- `src/daemon/executor/file_ops/`: `file_gate.rs` (new), its tests file (new), `mod.rs`, `ops.rs`, `ops_delete.rs`, `ops_copy.rs`, `write.rs`, and the test files there (`ops_tests.rs`, `ops_config_tests.rs`, …), for test fallout only
- `src/daemon/executor/dispatch_files.rs`, `route.rs`, `command_gate.rs` (visibility only)
- `tests/hygiene_allowlist.txt` (only if a cap is crossed, with the measured count and a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today; in `file_gate.rs`'s tests file)

Each test drives the helper with a channel client, the way `command_gate_tests.rs`'s `drive` does, and sets the mode it means through `approvals_guard`.

- `a_file_edit_goes_through_the_file_edits_gate`: a local edit under `file_edits = "ask"` sends one `ApprovalPrompt`.
  - The frame has gate `file_edits`, title `Edit file`, `where_label` the path, and `session_offer` the path.
  - Its diff contains a `-` line with the old text and a `+` line with the new text.
  - An `Once` answer is approved.
- `a_sudo_edit_goes_through_sudo_file_edits`: the same edit with `sudo` sends gate `sudo_file_edits`, `session_offer` `None`, and a line containing `as root via sudo`.
- `a_path_grant_covers_only_its_path`:
  - a `Session` answer for `/tmp/a` makes the next edit to `/tmp/a` approved with no frame;
  - an edit to `/tmp/b` prompts;
  - an edit to `/tmp/a` on host `web-1` prompts, offering `web-1:/tmp/a`.
- `a_copy_is_gated_on_its_destination`: a copy `/tmp/src → /tmp/dst` offers `/tmp/dst`, and its lines contain `/tmp/src → /tmp/dst`.
- `file_edits_allow_and_deny_skip_the_prompt`:
  - under `allow`: approved, no frame, and `get_file_edits_approved()` rises by at least 1;
  - under `deny`: refused, no frame, the text contains `file_edits`, and `get_file_edits_denied()` rises by at least 1.
  - The getters are `crate::daemon::stats::get_file_edits_approved()` and `get_file_edits_denied()` (generated by a macro in `src/metrics.rs`, so grep for the name finds no `fn`).
- `an_unattended_file_edit_refuses`: with `human = false` under `ask`, refused with no frame, and the text contains `/approvals file_edits on`.

## Mutation checks (run each once; copy the file first and restore from the copy; the named test must FAIL)

1. In the helper, always use `Gate::FileEdits` (ignore `sudo`) → `a_sudo_edit_goes_through_sudo_file_edits` fails.
2. Make the scope `None` for a non-sudo call → `a_path_grant_covers_only_its_path` fails.
3. Key a copy's scope on `path` instead of `dest_path` → `a_copy_is_gated_on_its_destination` fails.
4. Drop the approved-counter call → `file_edits_allow_and_deny_skip_the_prompt` fails.
5. Set `human: true` on the `GateCall`, ignoring the parameter → `an_unattended_file_edit_refuses` fails.

## Spec

1. **Break down.** Make edit 1 by turn 10, then seed your tasks from the Facts in order.
2. **Implement.**
   - The helper and its tests.
   - The eight sites.
   - The `human` and store plumbing.
   - The test-helper rewiring.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run each mutation check once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_file_edit_goes_through_the_file_edits_gate a_sudo_edit_goes_through_sudo_file_edits a_path_grant_covers_only_its_path a_copy_is_gated_on_its_destination file_edits_allow_and_deny_skip_the_prompt an_unattended_file_edit_refuses; do grep -rqE "fn $t\b" src || echo "missing: $t"; done ` prints nothing.
2. `grep -rn 'Response::EditFilePrompt' src/daemon/executor/file_ops --include=*.rs | grep -v '_tests.rs'` prints nothing.
3. `grep -rn 'await_edit_file_response(' src/daemon/executor/file_ops --include=*.rs | grep -v '^src/daemon/executor/file_ops/write.rs:'` prints nothing (`write.rs`'s own test of the old reader stays).
4. (Preservation) `grep -rl 'await_edit_file_response(' src/daemon/executor | sort` still lists `dispatch_config.rs`, `dispatch_skills_write.rs` and `knowledge/kit_writes.rs`.
5. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
6. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- None beyond the closed file list. No new dependency (`similar` is already one).

## Out of scope

- Scripts, runbooks, agents and deletes (phase 05b2).
- The config, skill and kit writers (05d–05e).
- Removing `EditFilePrompt` and the client's `SessionApproval` file state (phase 06).
- Colouring and clipping the panel's diff (phase 07).

## Update Log

### Update — 2026-12-18 03:39

Work has begun: status flipped to `in-progress`, README row updated. First edit is `src/daemon/executor/file_ops/file_gate.rs`.

### Update — 2026-12-18 06:01 (end-to-end verification)

All six acceptance criteria ran from `bash -c`, once each, in one session.

**AC1 — the six named tests exist** (the loop prints nothing on success):
```
$ for t in a_file_edit_goes_through_the_file_edits_gate a_sudo_edit_goes_through_sudo_file_edits a_path_grant_covers_only_its_path a_copy_is_gated_on_its_destination file_edits_allow_and_deny_skip_the_prompt an_unattended_file_edit_refuses; do grep -rqE "fn $t\b" src || echo "missing: $t"; done; echo "AC1: no missing"
AC1: no missing
```

**AC2 — no `EditFilePrompt` sender left in file_ops production code:**
```
$ grep -rn 'Response::EditFilePrompt' src/daemon/executor/file_ops --include=*.rs | grep -v '_tests.rs'
AC2: none
```

**AC3 — no `await_edit_file_response(` caller left in file_ops outside `write.rs`:**
```
$ grep -rn 'await_edit_file_response(' src/daemon/executor/file_ops --include=*.rs | grep -v '^src/daemon/executor/file_ops/write.rs:'
AC3: none
```

**AC4 — the config, skill and kit writers still use the old reader (preservation):**
```
$ grep -rl 'await_edit_file_response(' src/daemon/executor | sort
src/daemon/executor/dispatch_config.rs
src/daemon/executor/dispatch_skills_write.rs
src/daemon/executor/file_ops/write.rs
src/daemon/executor/knowledge/kit_writes.rs
```

**AC5 — protocol version untouched (preservation):**
```
$ grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs
1
```

**AC6 — every test suite passes (preservation):**
```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
```
Full tails: lib `test result: ok. 4814 passed; 0 failed; 10 ignored`; hygiene
`test result: ok. 16 passed; 0 failed`; every integration target `ok.`, zero
non-`ok.` lines.

**Mutation checks** — each applied once, the file restored from a copy, the
named test must FAIL:
1. `let gate = Gate::FileEdits;` (ignore sudo) →
   `a_sudo_edit_goes_through_sudo_file_edits ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
2. `let scope = sudo.then(...)` (no scope for a non-sudo call) →
   `a_path_grant_covers_only_its_path ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
3. The copy test's panel path keyed on the source →
   `a_copy_is_gated_on_its_destination ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
4. `inc_file_edits_approved()` dropped →
   `file_edits_allow_and_deny_skip_the_prompt ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
5. `human: true` hard-coded →
   `an_unattended_file_edit_refuses ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
After each, the helper was restored from the copy (`diff` clean) and the gate
suite re-passed (`test result: ok. 7 passed`).

**Gate command output tails:**
- `cargo build` → `Finished dev profile` in 20.34s, zero warnings.
- `cargo fmt --all -- --check` → clean (`FMT-OK`).
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished`, zero
  diagnostics.
- `cargo test` → all 16 suites `ok.`, 0 failed (tails above).
