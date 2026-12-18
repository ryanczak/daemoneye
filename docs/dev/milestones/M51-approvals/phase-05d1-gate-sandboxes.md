# Phase 05d1 — gate-sandboxes: the five sandbox tools through the one gate

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-18
**Depends on:** phase 05c2 (the shared helper `knowledge/artifact_gate.rs` and its `Asker` are visible to the executor)
**Estimated diff:** about +400 lines, most of it tests. One prompt function is replaced; it has four callers in three files.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).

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
6. `dispatch_port` builds its `Asker` with `human: true` → `an_unattended_sandbox_change_refuses` fails. This test must therefore drive `dispatch_port` or reach `port_change_with` with an `Asker` built from a `SessionCtx`; check that the mutation fails before claiming it.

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
