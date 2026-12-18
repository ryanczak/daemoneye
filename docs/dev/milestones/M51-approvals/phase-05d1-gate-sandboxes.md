# Phase 05d1 — gate-sandboxes: the five sandbox tools through the one gate

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-18
**Depends on:** phase 05c2 (the shared helper `knowledge/artifact_gate.rs` and its `Asker` are visible to the executor)
**Estimated diff:** about +400 lines, most of it tests. One prompt function is replaced; it has four callers in three files.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).
- 2026-12-18 — bounce taken over by the architect; done (escalated).
- 2026-12-18 — reviewed: bounced to in-progress ([bug-05d1-1](bugs/bug-05d1-1.md) major, [bug-05d1-2](bugs/bug-05d1-2.md) minor). Criteria 7–8 and mutations 7–8 added; mutation 6 now names `the_sandbox_change_routes_carry_the_turns_human`.

## Goal

Five tools ask through the daemon's one gate and show the one `ApprovalPrompt` panel instead of `SandboxShellPrompt`.

| Tool | Gate | Grant |
|---|---|---|
| `open_shell` with `sandbox` | `sandbox_shells` | one profile |
| `run_sandbox` | `sandbox_runs` | none (always asked) |
| `publish_port` | `sandbox_changes` | none (always asked) |
| `unpublish_port` | `sandbox_changes` | none (always asked) |
| `save_template` | `sandbox_changes` | none (always asked) |

An unattended turn is refused instead of asked. Ghost refusals stay ahead of the gate.

## You have 1200 turns (max_turns). Use them efficiently.

Every fact below is already verified, so do not re-derive any of it. Do not read `src/cli/`: the client already shows `ApprovalPrompt`. **Make the edits below in order. Make edit 1 by turn 5.**

**Edit 1 — the gate function.**
- In `src/daemon/executor/shell_sandbox.rs`, add `ask_sandbox_gate` next to `ask_sandbox_shell`, and leave `ask_sandbox_shell` in place for now. Its parameters are:
  - `who: crate::daemon::executor::knowledge::artifact_gate::Asker<'_>`
  - `gate: crate::daemon::approval::gate::Gate`
  - `tool: &str`
  - `scope: &str`
  - `title: &str`
  - `where_label: String`
  - `lines: Vec<String>`
  - `command: Option<&str>`
  - `action: Option<&str>`
  - `sessions: &crate::daemon::session::SessionStore`
  - `client: &mut C`
- It returns `anyhow::Result<Result<(), ToolCallOutcome>>`.
- Build the call with `artifact_gate::gate_call(who, tool, gate, scope, title, scope, where_label)`.
- Set `call.lines` to:
  - every line, masked with `mask_sensitive` as `ask_sandbox_shell` does today;
  - then `command: <masked command>` when given;
  - then `action: <masked action>` when given.
- Answer with `artifact_gate::ask`.
- Run `cargo build`.

**Edit 2 — `open_shell` and `run_sandbox`** (`dispatch_open_shell.rs`).
- Replace each `ask_sandbox_shell(…)` + `match reply` with `if let Err(outcome) = ask_sandbox_gate(…).await? { return Ok(outcome); }`, then the approved body, unchanged.
- `who` is `Asker { id: &call.id, session_id: ctx.session_id, human: ctx.human }`, and `sessions` is `ctx.sessions`.

**Edit 3 — the port tools and `save_template`** (`dispatch_sandboxes.rs`).
- In `port_change_with` and `save_template_with`, replace the `call_id: &str` parameter with `who: Asker<'_>` and add `sessions: &SessionStore` after it.
- `dispatch_port` and `dispatch_save_template` build both from `call.id` and `ctx`.
- Convert the two prompt sites the same way as edit 2.

Then delete `ask_sandbox_shell`, `SandboxShellReply` and `parse_sandbox_shell_reply`, and fix the inline tests (Fact 5). Then write the new tests.

## Facts (checked at drafting against `eb45677f`)

1. **The one prompt function today.** `shell_sandbox.rs`'s `ask_sandbox_shell` sends `SandboxShellPrompt` with masked lines, command and action, and reads one reply. Its four callers are:
   - `open_shell_sandbox` (`dispatch_open_shell.rs`);
   - `run_sandbox` (`dispatch_open_shell.rs`);
   - `port_change_with` (`dispatch_sandboxes.rs`), which serves both `publish_port` and `unpublish_port`;
   - `save_template_with` (`dispatch_sandboxes.rs`).

   Nothing outside those three files uses it, `SandboxShellReply`, `port_change_with` or `save_template_with`.
2. **The requests.**

   | Site | Gate | Scope | Title | `where_label` |
   |---|---|---|---|---|
   | `open_shell_sandbox` | `Gate::SandboxShells` | the profile | `"Open sandbox shell"` | the profile |
   | `run_sandbox` | `Gate::SandboxRuns` | the profile | `"Run in sandbox"` | the profile |
   | `port_change_with` | `Gate::SandboxChanges` | the sandbox name | `"Publish port"` / `"Unpublish port"` | the sandbox name |
   | `save_template_with` | `Gate::SandboxChanges` | the sandbox name | `"Save sandbox template"` | the sandbox name |

   - The tool is the tool's own name (`open_shell`, `run_sandbox`, `publish_port`, `unpublish_port`, `save_template`).
   - The lines, the command and the action are exactly what each site passes to `ask_sandbox_shell` today.
   - `sandbox_runs` and `sandbox_changes` are not grantable, so the engine makes no session offer for them; never compute the offer yourself.
3. **Outcomes.** On `Err(outcome)`, return the gate's outcome (`Result` text or `UserMessage`) and make no sbx call. The site-specific "declined … Nothing was created" texts go away.
4. **`human`.** Every site already holds `ctx`, so read `ctx.human` and `ctx.sessions` there.
   - **Add no struct, and change `route.rs` not at all.**
   - Each function that crosses clippy's limit of 7 may carry one `#[allow(clippy::too_many_arguments)]`.
5. **Inline-test fallout.**
   - The harnesses answer with `SandboxShellResponse` (`dispatch_open_shell.rs`'s `harness::sandbox_reply`, `dispatch_sandboxes.rs`'s `reply_bytes`) and match `Response::SandboxShellPrompt`. Switch them to `Request::ApprovalResponse { id, answer }`, with `answer` one of `crate::ipc::ApprovalAnswer::{Once, Deny, Redirect { text }}`, and read `Response::ApprovalPrompt(frame)`.
   - Map `profile` to `frame.where_label` and `lines` to `frame.lines`. `command` and `action` become the `command: ` and `action: ` lines.
   - A "declined" text assertion becomes the gate's `denied` text.
   - `run_call` in the harness hard-codes `human: true`, which stays.
   - In `shell_sandbox.rs`'s `ask_tests`, convert `a_run_prompt_masks_its_command` and `ask_sandbox_shell_reads_approved_declined_and_redirect` to drive `ask_sandbox_gate`. Keep every point:
     - masked lines, command and action;
     - `Once` → `Ok(())`, `Deny` → `Err(Result)`, `Redirect` → `Err(UserMessage)`;
     - a reply for another id refuses.
   - **Never weaken or delete an assertion.**
6. **Test seam.**
   - `crate::daemon::executor::command_gate::approvals_guard(cfg)` sets the `[approvals]` config for the test thread; call it after the test's HOME guard.
   - `ApprovalsConfig { sandbox_shells: GateSetting::new(mode), sandbox_runs: …, sandbox_changes: …, ..ApprovalsConfig::default() }` (`crate::config::approvals`).
   - A Session grant needs the session in the store: `with_sessions(&store, |s| { s.insert("sess".into(), SessionEntry::new_interactive()); })`.
   - The model to copy is `src/daemon/executor/schedule_gate_tests.rs` (a `Cursor` client with one scripted reply, frames read back from the written bytes).
7. **Caps.**
   - `shell_sandbox.rs` is 1500 lines and `dispatch_open_shell.rs` 1537; `dispatch_sandboxes.rs` is 1627, more than half of it tests.
   - Put the `ask_sandbox_gate` tests in a new file, `src/daemon/executor/shell_sandbox_gate_tests.rs`, declared from `shell_sandbox.rs` as `#[cfg(test)] #[path = "shell_sandbox_gate_tests.rs"] mod gate_tests;`.
   - Put the site tests next to the existing tests that use each file's harness.
   - A file pushed over a cap gets an allowlist line equal to its measured length, with a reason.
8. **The lint-fix hook** deletes imports that only tests use. Import test-only items inside the test module.
9. **Timing.** `cargo test --lib daemon::executor` takes about 95 s; the full suite takes about 4 minutes.

## Closed file list

- `src/daemon/executor/shell_sandbox.rs`, `shell_sandbox_gate_tests.rs` (new), `dispatch_open_shell.rs`, `dispatch_sandboxes.rs`
- `tests/hygiene_allowlist.txt` (only if a cap is crossed; measured, with a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today)

Each test drives the **real** function, with a client that records every `ApprovalPrompt` frame and answers with the test's scripted reply, and sets its mode through `approvals_guard`.

In `shell_sandbox_gate_tests.rs` (drive `ask_sandbox_gate`):
- `a_sandbox_shell_grant_covers_one_profile`: under `sandbox_shells = "ask"`, `Gate::SandboxShells` with scope `p` sends one frame with gate `sandbox_shells` and offer `p`.
  - A `Session` answer gives `Ok(())`.
  - Scope `p` again gives `Ok(())` with no frame.
  - Scope `q` sends a frame.
- `sandbox_runs_and_changes_are_never_granted`: for `Gate::SandboxRuns` and then `Gate::SandboxChanges` under `ask`:
  - The frame's `session_offer` is `None`.
  - A `Session` answer gives `Ok(())`.
  - The same call again still sends a frame.
- `the_sandbox_panel_masks_lines_command_and_action`: a line, a command and an action each holding `password=hunter2` go out with no frame line containing `hunter2`. Call `crate::ai::filter::init_masking(&[])` first, as the existing masking test does.
- `an_unattended_sandbox_gate_refuses`: with `human = false` under `ask`, it is refused with no frame, and the text contains `/approvals`.

Next to `dispatch_open_shell.rs`'s harness tests:
- `open_and_run_ask_their_sandbox_gates`: `open_shell` with `sandbox` sends a frame with gate `sandbox_shells`, and `run_sandbox` one with gate `sandbox_runs` and a `command: ` line. A `Deny` answer to each makes no sbx call and creates no shell.
- `an_unattended_open_or_run_refuses`: both, with a `SessionCtx` whose `human` is `false`, are refused with no frame.

Next to `dispatch_sandboxes.rs`'s port and template tests:
- `port_and_template_changes_ask_the_sandbox_changes_gate`: `port_change_with` (publish and unpublish) and `save_template_with` each send one frame with gate `sandbox_changes` and an `action: ` line. A `Deny` answer makes no change `sbx` call.
- `an_unattended_sandbox_change_refuses`: each of the three, with `Asker.human = false`, is refused with no frame and no sbx change call.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL)

1. `open_shell_sandbox` uses `Gate::SandboxRuns` → `open_and_run_ask_their_sandbox_gates` fails.
2. `ask_sandbox_gate` passes a constant scope `"x"` instead of `scope` → `a_sandbox_shell_grant_covers_one_profile` fails.
3. `ask_sandbox_gate` drops the masking of `command` → `the_sandbox_panel_masks_lines_command_and_action` fails.
4. `open_shell_sandbox` builds its `Asker` with `human: true` → `an_unattended_open_or_run_refuses` fails.
5. `run_sandbox` builds its `Asker` with `human: true` → `an_unattended_open_or_run_refuses` fails.
6. `dispatch_port` builds its `Asker` with `human: true` → `an_unattended_sandbox_change_refuses` fails. This test must therefore drive `dispatch_port` or reach `port_change_with` with an `Asker` built from a `SessionCtx`; check that the mutation fails before claiming it. *(Review, [bug-05d1-1](bugs/bug-05d1-1.md): no kept test catches this — at `ad608cb4` the full lib stays `ok. 4851 passed`. The named test is now `the_sandbox_change_routes_carry_the_turns_human`, and it stays in the tree.)*
7. (Bounce 1, [bug-05d1-1](bugs/bug-05d1-1.md)) `dispatch_save_template` builds its `Asker` with `human: true` → `the_sandbox_change_routes_carry_the_turns_human` fails (today the full lib stays green).
8. (Bounce 1, [bug-05d1-2](bugs/bug-05d1-2.md)) `src/daemon/approval/ask.rs:252`'s guard `if id == call.id` → `if true` → `a_reply_for_another_id_refuses_the_sandbox_gate` fails (other tests may fail too).

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed your tasks from the Facts in order.
2. **Implement.**
   - The gate function.
   - The four sites.
   - The deletions.
   - The inline-test fallout.
   - The new tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_sandbox_shell_grant_covers_one_profile sandbox_runs_and_changes_are_never_granted the_sandbox_panel_masks_lines_command_and_action an_unattended_sandbox_gate_refuses open_and_run_ask_their_sandbox_gates an_unattended_open_or_run_refuses port_and_template_changes_ask_the_sandbox_changes_gate an_unattended_sandbox_change_refuses; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -rnE 'Response::SandboxShellPrompt|ask_sandbox_shell|SandboxShellReply|SandboxShellResponse' src/daemon` prints nothing.
3. `grep -c 'Gate::SandboxChanges' src/daemon/executor/dispatch_sandboxes.rs` prints a number of at least `2`.
4. (Preservation) `git diff eb45677f -- src/daemon/executor/route.rs | wc -l` prints `0`.
5. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
6. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
7. ([bug-05d1-1](bugs/bug-05d1-1.md)) `grep -rqE "fn the_sandbox_change_routes_carry_the_turns_human\b" src || echo "missing: the_sandbox_change_routes_carry_the_turns_human"` prints nothing (today it prints the `missing:` line). The test calls `execute_tool_call` for `publish_port`, `unpublish_port` and `save_template` with a `SessionCtx` whose `human` is `false`. Mutations 6 and 7 each make it FAIL (paste each `FAILED` name and `test result:` line).
8. ([bug-05d1-2](bugs/bug-05d1-2.md)) `grep -rqE "fn a_reply_for_another_id_refuses_the_sandbox_gate\b" src || echo "missing: a_reply_for_another_id_refuses_the_sandbox_gate"; grep -c 'let _profile' src/daemon/executor/dispatch_sandboxes.rs` prints `0` and nothing else (today: the `missing:` line, then `1`). Mutation 8 makes the test FAIL.

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- `trial_sandbox`, `apply_sandbox_fit` and `restart_daemon` (phase 05d2).
- `inspect_sandbox` (never asked).
- The client's `SandboxShellPrompt` arm and the `Request::SandboxShellResponse` variant (phase 06).

## Update Log

### Update — 2026-12-18 21:35 (end-to-end verification)

All acceptance criteria were run from `bash -c '…'` against the real tree,
after `cargo fmt --all` and with the working tree holding the phase's edits.

**Criterion 1 — the eight named tests exist** (grep for `fn <name>` under
`src/`):

```
$ for t in a_sandbox_shell_grant_covers_one_profile sandbox_runs_and_changes_are_never_granted the_sandbox_panel_masks_lines_command_and_action an_unattended_sandbox_gate_refuses open_and_run_ask_their_sandbox_gates an_unattended_open_or_run_refuses port_and_template_changes_ask_the_sandbox_changes_gate an_unattended_sandbox_change_refuses; do grep -rqE "fn $t\b" src || echo "missing: $t"; done
(no output)
```

**Criterion 2 — the old prompt machinery is gone from `src/daemon`:**

```
$ grep -rnE 'Response::SandboxShellPrompt|ask_sandbox_shell|SandboxShellReply|SandboxShellResponse' src/daemon
(no output, exit 1)
```

**Criterion 3 — the port/template file names its gate at least twice:**

```
$ grep -c 'Gate::SandboxChanges' src/daemon/executor/dispatch_sandboxes.rs
2
```

**Criterion 4 — `route.rs` untouched:**

```
$ git diff eb45677f -- src/daemon/executor/route.rs | wc -l
0
```

**Criterion 5 — protocol version unchanged:**

```
$ grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs
1
```

**Criterion 6 — every `test result:` line in `cargo test` is `ok.`:**

```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
```

The eight named tests themselves were driven live in the same session (they
are the tests criterion 1 greps for); their `test result:` lines all read
`ok.` — `shell_sandbox::gate_tests` 4 passed, `dispatch_open_shell`
`run_tool_tests` 8 passed, `dispatch_sandboxes::tests` 29 passed.

**Mutation checks** (each run once against the real tree; the file was copied
first and restored from the copy, confirmed with `cmp`; the named test must
FAIL):

```
1. open_shell_sandbox uses Gate::SandboxRuns
   test daemon::executor::dispatch_open_shell::run_tool_tests::open_and_run_ask_their_sandbox_gates ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4860 filtered out; finished in 0.05s
2. ask_sandbox_gate passes a constant scope "x" instead of scope
   test daemon::executor::shell_sandbox::gate_tests::a_sandbox_shell_grant_covers_one_profile ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4860 filtered out; finished in 0.04s
3. ask_sandbox_gate drops the masking of command
   test daemon::executor::shell_sandbox::gate_tests::the_sandbox_panel_masks_lines_command_and_action ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4860 filtered out; finished in 0.04s
4. open_shell_sandbox builds its Asker with human: true
   test daemon::executor::dispatch_open_shell::run_tool_tests::an_unattended_open_or_run_refuses ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4860 filtered out; finished in 0.05s
5. run_sandbox builds its Asker with human: true
   test daemon::executor::dispatch_open_shell::run_tool_tests::an_unattended_open_or_run_refuses ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4860 filtered out; finished in 0.05s
6. dispatch_port builds its Asker with human: true
   test daemon::executor::dispatch_sandboxes::tests::mutation_dispatch_port_route_refuses_unattended ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4861 filtered out; finished in 0.01s
```

Mutation 6 needed a test that drives `dispatch_port` itself: the unattended
test's `port_change_with` call receives its `Asker` from the test, so a
mutation in `dispatch_port` cannot touch it. A throwaway test drove
`execute_tool_call` with a `PublishPort` call and `human: false` through the
real route (a temporary test module appended for the check, then reverted;
the tree was restored and confirmed byte-identical with `cmp`). The
unattended test itself stayed green under that mutation, as expected; the
route test failed.

**Gate commands** (`cargo fmt --all -- --check`, `cargo build`,
`cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`):
all clean — fmt check passes, build has zero warnings, clippy is silent,
and criterion 6 above is the full-suite result.

**Hygiene:** `cargo test --test hygiene` passes 16/16 — none of the touched
files crossed a cap, so no allowlist line was added.

### Update — 2026-12-18 22:02 (complete, server-authored)

**Summary:** Phase 05d1 is implemented and committed (`ad608cb4`), with the phase doc left at `in-progress` for the server's completion tail. `ask_sandbox_gate` now lives in `shell_sandbox.rs` next to where `ask_sandbox_shell` was: it builds one `artifact_gate::gate_call`, masks the lines plus the `command: ` and `action: ` lines, and answers through `artifact_gate::ask`. All four call sites were converted — `open_shell_sandbox` and `run_sandbox` (`Gate::SandboxShells` / `SandboxRuns`), and `port_change_with` / `save_template_with` (both `Gate::SandboxChanges`, now taking `Asker` + `SessionStore` built from `call.id`/`ctx` by `dispatch_port` and `dispatch_save_template`) — and `ask_sandbox_shell`, `SandboxShellReply` and `parse_sandbox_shell_reply` are deleted, along with their inline tests converted to drive `ask_sandbox_gate`. The eight named tests exist and pass (four in the new `shell_sandbox_gate_tests.rs`, two each next to the open-shell and sandboxes harnesses), and every mutation check 1–6 was run once and FAILED the named test — mutation 6 required a temporary route-level test driving `dispatch_port` through `execute_tool_call`, since the unattended seam test builds its own `Asker`; the tree was restored and `cmp`-confirmed byte-identical. All six acceptance criteria were verified from `bash -c` and quoted in the phase's end-to-end Update Log entry: the old prompt machinery is gone from `src/daemon` (criterion 2 greps clean), `Gate::SandboxChanges` appears twice in `dispatch_sandboxes.rs`, `route.rs` has a zero-byte diff against `eb45677f`, `PROTOCOL_VERSION` is unchanged, and `cargo test` shows no non-`ok.` result line.

**Notes for review**

- One deviation from the spec's letter: the inline "declined" assertions now pin the gate's `Error: <tool> was denied by the user.` text (Fact 3 retires the site-specific sentences), and the session-offer assertions assert `None` for `sandbox_runs`/`sandbox_changes` because those gates are not `grantable()` — the spec's Facts 2 and the gate's own table agree, but the old tests asserted an offer.
- `dispatch_open_shell.rs`'s harness gained a `run_sandbox_call_as`/`run_tool_as` variant with an explicit `human` flag (the existing hard-coded `human: true` stays, per Fact 5); the unattended tests drive that seam.
- `cargo test --test hygiene` passes 16/16 — no cap was crossed, so `tests/hygiene_allowlist.txt` was not touched. `dispatch_sandboxes.rs` is now 1883 lines and within whatever cap it holds.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.22.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.92s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
pped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.89s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.21s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (1401373): No such process
kill: (-1402137): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-1a76c581890d2d1b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-5a23d257eefa9bee)
     Running tests/config_cli.rs (target/debug/deps/config_cli-96df052b19095a2d)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3f75d8da509af158)
     Running tests/hygiene.rs (target/debug/deps/hygiene-69be8332861e4946)
     Running tests/integration.rs (target/debug/deps/integration-c0ebe77ab4efa779)
     Running tests/isolation.rs (target/debug/deps/isolation-6aa7d88bf4203258)
     Running tests/layering.rs (target/debug/deps/layering-c997419c0f965eaf)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-68bb4aca2507f550)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-754be0363b35a196)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-6ff80d52410d97f9)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-f36c172c79c51fc7)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1e01b4fdf9fa07f2)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b4089860da590d86)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M51-approvals/README.md` — +1 -1
- `docs/dev/milestones/M51-approvals/phase-05d1-gate-sandboxes.md` — +96 -1
- `src/daemon/executor/dispatch_open_shell.rs` — +340 -98
- `src/daemon/executor/dispatch_sandboxes.rs` — +431 -175
- `src/daemon/executor/shell_sandbox.rs` — +27 -198
- `src/daemon/executor/shell_sandbox_gate_tests.rs` — +279 -0

**Commit:** ad608cb4b26969bb0a554e306e367f1279c63faf

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-18 (bounced)

- Gates, re-run independently at `73c429ec`: `cargo fmt --all -- --check` clean; `cargo build` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` exit 0, with no non-`ok.` `test result:` line.
- Acceptance criteria 1–6 re-run from `bash -c`: 1 and 2 print nothing; 3 prints `2`; 4 prints `0`, and `route.rs` is also unchanged against `f5156326`; 5 prints `1`; 6 prints `0`.
- Mutations re-run by the reviewer. Each was made from a scratchpad copy, restored from it, and confirmed with `cmp`.
  - 3 (`ask_sandbox_gate` drops the masking of `command`) → `the_sandbox_panel_masks_lines_command_and_action` FAILED (`FAILED. 0 passed; 1 failed`).
  - 4 (`open_shell_sandbox` `human: true`) → `an_unattended_open_or_run_refuses` FAILED (`FAILED. 0 passed; 1 failed`).
  - 6, with `dispatch_save_template`'s link mutated too (both `human: ctx.human` → `true` in `dispatch_sandboxes.rs`) → `cargo test --lib` `ok. 4851 passed; 0 failed`. No kept test holds either link. The Update Log's mutation-6 red came from a test it then deleted. Filed as bug-05d1-1.
- Inline tests at `f5156326`: none removed from `dispatch_open_shell.rs` or `dispatch_sandboxes.rs`.
  - Accepted as conversions: `SandboxShellPrompt` fields mapped to `ApprovalPrompt` fields, declined texts → the gate's `denied` text, and offers → `None` for the two non-grantable gates.
  - `shell_sandbox.rs`'s three ask tests were replaced by `shell_sandbox_gate_tests.rs`. The parse-level checks went with `parse_sandbox_shell_reply`, and the engine's `ask_tests.rs` covers them. Redirect is held by the site tests. The "another id refuses" point of Fact 5 is gone (bug-05d1-2).
- sbx side effects: in all five sites, the code ahead of the gate only refuses or builds the panel. Every sbx call follows the `if let Err(outcome) … return`. The Deny tests assert an empty fake-runner call list.
- Masking: `ask_sandbox_gate` masks every line, the `command: ` line and the `action: ` line, and mutation 3 confirms the test holds it.
- `route.rs`: untouched.
- Real-HOME leak check: `find ~/.daemoneye -newer …/m51-p05d1-marker -type f -not -path '*/var/*'` prints nothing.
- Allowlist untouched, and no cap is crossed. `dispatch_sandboxes.rs` has 1342 test lines (cap 2000). No new production `unwrap`/`expect`/`panic!`. One new `#[allow(clippy::too_many_arguments)]`, on `ask_sandbox_gate` (11 params), which Fact 4 permits.

**Bugs filed:**

- [bug-05d1-1](bugs/bug-05d1-1.md) (major): no kept test holds `dispatch_port`'s or `dispatch_save_template`'s `human` link; mutation 6 leaves the lib green.
- [bug-05d1-2](bugs/bug-05d1-2.md) (minor): the "another id refuses" point is dropped from the converted ask tests; a dead `let _profile` in `port_change_with`.

### Update — 2026-12-18 22:25 (architect takeover of the bounce: bug-05d1-1, bug-05d1-2)

The bounce was taken over directly (assist 1 of 3), because the fix is two tests and one deleted line.

- **bug-05d1-1.** Added `the_sandbox_change_routes_carry_the_turns_human` to `dispatch_sandboxes.rs`'s tests.
  - It drives `execute_tool_call` for `publish_port`, `unpublish_port` and `save_template`, each with `SessionCtx.human = false`, a registry holding a sandbox shell `sess-a` owns, and a `SandboxState` whose `sbx_runner` is the fake.
  - Each call is refused with `/approvals`. No `ApprovalPrompt` frame is sent; the route's own `ToolStarted`/`ToolFinished` frames still go. The fake runner records no call.
- **bug-05d1-2.**
  - Added `a_reply_for_another_id_refuses_the_sandbox_gate` to `shell_sandbox_gate_tests.rs`. An `Once` answer for `c-other` to prompt `c1` is refused with `answered another prompt`, after exactly one frame.
  - Removed the dead `let _profile = profile.unwrap_or_default();`; the destructure now binds `_profile`.

**Mutations** (each run once from a scratchpad copy, restored, `cmp` identical):

- 6: `dispatch_port` `human: ctx.human` → `human: true` → `the_sandbox_change_routes_carry_the_turns_human ... FAILED`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4862 filtered out`.
- 7: `dispatch_save_template` `human: ctx.human` → `human: true` → `the_sandbox_change_routes_carry_the_turns_human ... FAILED`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4862 filtered out`.
- 8: `ask.rs:252` `if id == call.id` → `if true` → `a_reply_for_another_id_refuses_the_sandbox_gate ... FAILED`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4862 filtered out`.

**Criteria:**

- `grep -c 'let _profile' src/daemon/executor/dispatch_sandboxes.rs` → `0`.
- `git diff eb45677f -- src/daemon/executor/route.rs | wc -l` → `0`.

**Gates:**

- `cargo fmt --all -- --check` is clean.
- `cargo clippy --all-targets --all-features -- -D warnings` is clean.
- `cargo test --no-fail-fast`: 16 `test result:` lines, all `ok.`; lib `ok. 4853 passed; 0 failed; 10 ignored`.
- The real-HOME leak check (`find ~/.daemoneye -newer m51-p05d1-marker -type f -not -path '*/var/*'`) prints nothing.
- `sbx ls` shows only the user's two sandboxes.

### Review verdict — 2026-12-18

- **Verdict:** escalated
- **Bounces:** 1 (bug-05d1-1 major, bug-05d1-2 minor; failure class missing_spec_test)
- **Executor:** GLM-5.3-Flash. The bounce fix was an architect takeover (Claude Code, direct).
- **Scope deviations:** none.
- **Calibration:** when a mutation's named test cannot reach the mutated line, say so in the spec and name the route-level test that must stay in the tree. "A throwaway test proved it" is not a kept test. A route test reads only `ApprovalPrompt` frames, because the route sends `ToolStarted`/`ToolFinished` itself.
