# Phase 07b — approvals-client: `/approvals` and `chat --yolo` over IPC; `SessionApproval` retired

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** phase 07a (`Request::Approvals` / `Response::Approvals`)
**Estimated diff:** about −1100 / +200 lines. One file deleted, about nine edited.
**Tags:** language=rust, kind=refactor, size=m

## Status history

- 2026-12-19 — drafted (todo).

## Goal

The client's `SessionApproval` (`src/cli/commands/approval.rs`) is dead state. The daemon's gate decides every call, and phase 07a gave the daemon `/approvals`. After this phase:

1. **`/approvals [args]`** sends `Request::Approvals { session_id, args }` through `request_once`. It shows the reply's `lines` as the `approvals` panel. An `Error` reply, another variant, or a failed request becomes one note line.
2. **`daemoneye chat --yolo`** turns YOLO on for the chat's session. After the presence attach, the chat sends `Request::Approvals { session_id, args: "yolo on" }` and shows the reply's lines, which carry the daemon's YOLO warning, as a panel before the first prompt. A failure becomes one note line, and the chat goes on with YOLO off.
3. **`SessionApproval` is gone.** That covers the file `src/cli/commands/approval.rs` and its `mod approval;`, every `approval` parameter and field threaded through the chat and ask code, the `approval_for_tests` / `TestApprovalForTests` seam with its re-export, and the `sb.grants = approval.summary()` assignments.
   - Until phase 07c, the status bar's grants segment stays at its default, which is hidden.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 5.** Edit order:
1. Delete `approval.rs` and `mod approval;`.
2. Run `cargo build` and follow the compiler's errors, file by file.
3. Add the two new behaviours.
4. Add the tests.

The compiler is the map for step 2: every error names a site to fix. **Do not read the files ahead of the errors.**

## Facts (checked at drafting against `192a8793`)

1. **The `SessionApproval` files.** It is used in `chat.rs`, `chat_loop.rs`, `chat_turn.rs`, `slash.rs` (`SlashCtx.approval` and `cmd_approvals`), `stream_ask.rs`, `ask.rs` and `stream.rs` (the test seam), all under `src/cli/commands/`.
   - `src/cli/commands/mod.rs` re-exports `approval_for_tests`.
   - `src/cli/status_grants.rs`'s doc comment names `SessionApproval::summary()`.
2. **`dispatch_send_input.rs`'s tests** call `crate::cli::commands::approval_for_tests()` through a local `auto_approves` helper. They assert "a sudo `send_input` is asked, not auto-approved".
   - The prompt frame each test already reads (`prompt_of(&frames)`) shows that the daemon asked.
   - So delete the helper and its `!auto_approves(…)` assertions, and keep every other assertion.
3. **IPC from a slash command.**
   - `super::ipc_client::request_once(Request) -> Result<Response>` is already imported in `slash.rs`.
   - `note(renderer, msg)` prints one line.
   - `ctx.renderer.commit_panel("approvals", &lines, false)` prints a panel.
   - `SlashCtx.session_id` is the session.
   - `Response::Error(String)` is the daemon's refusal.
4. **The chat start.**
   - `main.rs`'s `Commands::Chat { resume }` calls `cli::run_chat(resume)`, which is `src/cli/commands/mod.rs`'s `run_chat`, then `chat.rs`'s `run_chat_inner`.
   - The presence attach is `attach_and_park(&session_id)` in `run_chat_inner`. The daemon creates the session entry at that attach, so send the YOLO request after it.
   - `main.rs`'s tests use `Cli::try_parse_from`.
5. **Lint fix.** The hook deletes imports that only tests use. Import test-only items inside the test module.
6. **Caps.**
   - `chat_loop.rs` (981 lines) and `slash.rs` (1030) hold inline tests. Their production lines are under 800, and this phase only shrinks them.
   - `main.rs` is 818 lines, with tests.
   - Put a new helper's tests in the file's existing test module.
7. **Timing.** `cargo build` takes about 40 s; the full suite takes about 4 minutes.

## Closed file list

- `src/cli/commands/approval.rs` (deleted)
- `src/cli/commands/{mod,chat,chat_loop,chat_turn,slash,stream,stream_ask,ask}.rs`
- `src/cli/status_grants.rs` (doc comment only)
- `src/daemon/executor/dispatch_send_input.rs` (tests only)
- `src/main.rs`
- `tests/hygiene_allowlist.txt`, only if an entry for a deleted file must go
- This phase doc, and the M51 README row

## Tests (named; none exists today)

- `approvals_reply_lines_render_the_daemons_answer`. This is a pure helper in `slash.rs`, `approvals_reply_lines(Result<Response>) -> Vec<String>`, that `cmd_approvals` uses:
  - a `Response::Approvals` gives its `lines` unchanged;
  - `Response::Error("x")` gives one line containing `x`;
  - any other variant gives one line naming it, without a `Debug` dump;
  - an `Err` gives one line naming the failure.
- `the_yolo_request_turns_yolo_on`. This is a pure `yolo_request(session_id: &str) -> Request` in `chat.rs`. It returns `Request::Approvals` with that session id and `args` `"yolo on"`.
- `chat_takes_a_yolo_flag` (`main.rs`):
  - `["daemoneye", "chat", "--yolo"]` parses with `yolo` true;
  - `["daemoneye", "chat"]` parses with `yolo` false;
  - `--yolo` combines with `--resume <id>`.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `approvals_reply_lines` returns an empty vector for `Response::Approvals` → `approvals_reply_lines_render_the_daemons_answer` fails.
2. `yolo_request` sends `"yolo off"` → `the_yolo_request_turns_yolo_on` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make the first edit by turn 5, then seed tasks per the edit order.
2. **Implement** the deletion, the two behaviours and the three tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.**
   - Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.
   - List each deleted test by name, with the item it pinned. Generate the list from `git diff`, not from memory.
   - Delete a test only when what it asserts is gone. A test that used `SessionApproval` only to set up state keeps its assertions.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `grep -rn 'SessionApproval\|approval_for_tests\|TestApprovalForTests' src` prints nothing, and `ls src/cli/commands/approval.rs 2>/dev/null` prints nothing.
2. `for t in approvals_reply_lines_render_the_daemons_answer the_yolo_request_turns_yolo_on chat_takes_a_yolo_flag; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
3. `grep -c 'Request::Approvals' src/cli/commands/slash.rs` prints at least `1`.
4. (Preservation) `grep -c 'prompt_of(&frames)' src/daemon/executor/dispatch_send_input.rs` prints at least `3`.
5. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- Deleting `src/cli/commands/approval.rs` and its tests (they test only `SessionApproval`).
- The `chat --yolo` flag.
- No new dependency.

## Out of scope

- The status bar's grants segment and the YOLO badge, the daemon's push, and the YOLO notice at attach (phase 07c).
- `--yolo` carrying over to `/new` or `/clear`: a new session starts with YOLO as the config sets it.
- The diff styling (07d).
- Docs (08).

## Update Log

### Update — 2026-12-19 07:56 (started)

Work has begun: deleting `src/cli/commands/approval.rs` and its seams, then
following the compiler through the chat/ask/slash files, then adding the
`/approvals` IPC behaviour and the `chat --yolo` flag with the three named
tests and the two mutation checks.

### Update — 2026-12-19 (progress)

Both behaviours are in: `cmd_approvals` now sends
`Request::Approvals { session_id, args }` through `request_once` and renders
the reply through a pure `approvals_reply_lines` helper; `chat --yolo` parses
in `main.rs`, flows through `run_chat(resume, yolo)` → `run_chat_inner`, and
after the presence attach sends a `yolo_request(session_id)` whose reply lines
commit as the `approvals` panel before the first prompt. The compiler drove
the `SessionApproval` removal through `ask.rs`, `chat.rs`, `chat_loop.rs`,
`chat_turn.rs`, `slash.rs`, `stream.rs`, `stream_ask.rs`, `mod.rs` (the
`approval_for_tests` re-export), `status_grants.rs` (doc comment) and
`dispatch_send_input.rs`'s tests (the `auto_approves` helper and its
`!auto_approves(...)` assertions are gone; every other assertion kept —
`prompt_of(&frames)` still appears 7 times).

### Update — 2026-12-19 (mutation checks)

Both mutations ran once each, with the file copied first and restored from the
copy (`cmp` confirmed identical restore):

1. `approvals_reply_lines` returns an empty vector for `Response::Approvals`
   → `test cli::commands::slash::approvals_reply_lines_render_the_daemons_answer ... FAILED`
   — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4794 filtered out`
2. `yolo_request` sends `"yolo off"` →
   `test cli::commands::chat::the_yolo_request_turns_yolo_on ... FAILED`
   — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4794 filtered out`

In both runs the failing test was the named, kept test.

### Update — 2026-12-19 (acceptance criteria)

Each command run once from `bash -c '…'`:

1. `grep -rn 'SessionApproval\|approval_for_tests\|TestApprovalForTests' src`
   → no output (exit 1); `ls src/cli/commands/approval.rs` → no output. **pass**
2. The three-name loop printed nothing (no `missing:` lines). **pass**
3. `grep -c 'Request::Approvals' src/cli/commands/slash.rs` → `1`. **pass**
4. `grep -c 'prompt_of(&frames)' src/daemon/executor/dispatch_send_input.rs`
   → `7` (needs ≥ 3). **pass**
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`. **pass**

### Update — 2026-12-19 (deleted tests, from `git diff`)

All from `src/cli/commands/approval.rs` (deleted whole), each pinning only
`SessionApproval` behaviour that is gone:

`from_config_auto_approves_only_allow`, `from_config_default_matches_commands_true_others_false`,
`from_config_all_true_sets_all_flags`, `from_config_all_false_clears_all_flags`,
`scripts_all_bypasses_per_name_check`, `runbooks_all_bypasses_per_name_check`,
`file_edits_all_bypasses_path_check`, `without_all_flag_per_name_is_required`,
`per_name_set_works_when_all_flag_is_false`, `revoke_scripts_clears_flag_and_set`,
`revoke_all_clears_every_scope`, `summary_default_is_auto_and_empty`,
`summary_shows_all_when_both_command_flags_true`, `summary_shows_scripts_all_when_flag_set`,
`approvals_cmd_lists_every_category_and_the_always_asked_kinds`,
`approvals_cmd_category_on_off_toggles_only_that_category`,
`approvals_cmd_all_on_spares_sudo_and_all_off_clears_everything`,
`approvals_cmd_revoke_category_and_legacy_on_off`,
`approvals_cmd_rejects_unknown_and_always_asked_names` — the client-side
`SessionApproval` state machine and its `/approvals` interpreter, replaced by
the daemon's.

Plus, in `src/cli/commands/stream.rs`: the `approval_for_tests` /
`TestApprovalForTests` seam (no test of its own; its consumers' assertions in
`dispatch_send_input.rs` — the four `!auto_approves(...)` client-decision
asserts — went with the seam, and `prompt_of(&frames)` assertions stay).
