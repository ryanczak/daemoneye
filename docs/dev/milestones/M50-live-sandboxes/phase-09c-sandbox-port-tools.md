# Phase 09c — sandbox-port-tools: `publish_port` / `unpublish_port`, always asked

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-17 (facts checked against `8102e7f4`)
**Depends on:** phase 09a (`PortSpec`, `port_publish_args`, `port_unpublish_args`), phase 09b (`dispatch_sandboxes.rs`, the `sandboxes` group)
**Estimated diff:** about +450 lines: two tools through the add-a-tool checklist, one IPC field, one client panel branch, about twelve tests, the docs
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-17 — drafted (todo).

## Goal

Two new AI tools in the deferred `sandboxes` group, `publish_port(shell, spec)` and `unpublish_port(shell, spec)`, so the model can expose a port a program in a live sandbox listens on, and later take it away.

The user is asked **every time**. There is no session grant, as with `run_sandbox`.

1. **The shared target check.** Factor phase 09b's refusals out of `inspect_sandbox_with` into one helper, `sandbox_target(reg, shell, caller, is_ghost, tool: &str) -> Result<(String, Option<String>), String>`, returning the sandbox name and profile or the refusal text. All three tools use it.
   - `tool` replaces `inspect_sandbox` in the two refusals that name the tool, the ghost refusal and the another-owner refusal.
   - The ghost refusal becomes `Error: <tool> is not available to a Ghost Shell.`.
   - The another-owner refusal becomes `…; <tool> reads only this session's sandboxes.` for `inspect_sandbox`, and `…; <tool> changes only this session's sandboxes.` for the two port tools.
   - **`inspect_sandbox`'s strings do not change**, and its seven tests must pass untouched.
2. **The spec check, before any prompt.** Check `PortSpec::parse(spec, false)` (`crate::config::sandbox_ports`); chat sandbox shells are local. A refusal is `Error: <the parse error>`, with no prompt and no sbx call. The spec passed on to sbx is always `PortSpec::to_arg()`, never the raw argument.
3. **The prompt.** Reuse `SandboxShellPrompt` (`src/ipc.rs`) with a new field `#[serde(default)] action: Option<String>`, and do not bump the protocol (an added `serde(default)` field). `ask_sandbox_shell` (`src/daemon/executor/shell_sandbox.rs:31`) gets an `action: Option<&str>` parameter; its current callers pass `None`. For the port tools:
   - `profile` is the shell's profile, or `""`, and `command` is `None`.
   - `action` is `publish port <arg> from sandbox <name> (shell <id>)` or `unpublish port <arg> from sandbox <name> (shell <id>)`.
   - `lines` is `["reachable from this machine only (127.0.0.1)"]` for publish, and empty for unpublish.
4. **The answers**, as in `run_sandbox` (`dispatch_open_shell.rs`, the `SandboxShellReply` match after `ask_sandbox_shell`):
   - Declined: `The user declined to publish port <arg> from sandbox <name>. Nothing was changed.` (or `…to unpublish port…`).
   - Redirect: `ToolCallOutcome::UserMessage(text)`.
   - Approved: run `port_publish_args(&name, &[arg])` (or `port_unpublish_args`). A non-zero exit gives `Error: sbx port publish failed: <first error line>` (or `… port unpublish failed …`), using 09b's `first_error_line`.
   - After a successful change, run `port_ls_args(&name)`. The result is `published <arg> on sandbox <name> (shell <id>)` (or `unpublished <arg> from sandbox <name> (shell <id>)`), a newline, then the same `ports:` block `inspect_sandbox` renders. Factor it out of `render_inspect` as `render_ports(&[PublishedPort]) -> String`, so the `ports: none` and indented-line rules are shared.
   - A failed or unparseable `port ls` after a successful change renders `ports: unknown (sbx port ls failed: <first error line>)` in place of the block.
   - The whole result goes through `mask_sensitive`.
5. **The client panel** (`src/cli/commands/stream_prompts_sandbox.rs`). When `action` is `Some`:
   - The panel is `sandbox_action_prompt_lines(action, &lines)`: `"\n  ⧉ AI wants to <action>\n"`, then each line indented four spaces, `"    <line>\n"`.
   - The prompt text is `"  Allow it? [Y]es  [N]o  or type a message › "`.
   - The decision is ask-every-time. Pass `command.as_deref().or(action.as_deref())` as `decide_sandbox_shell`'s `command`, so the session grant is neither read nor written.
6. **The plumbing**, following `CLAUDE.md` § "Adding a new AI tool (checklist)" as phase 09b did for `inspect_sandbox`:
   - `CallKind::PublishPort { shell, spec }` and `CallKind::UnpublishPort { shell, spec }`, with every arm in `pending.rs`, `pending_wire.rs` and `pending_summary.rs` (the summary is `<shell> <spec>`).
   - The args structs in `args.rs`, and the arms in `dispatch.rs` and `route.rs`.
   - Two `ToolDef`s with `deferred_group: Some("sandboxes")` and `category: Category::Write`, both added to **`APPROVAL_GATED_TOOLS`**.
   - `sre.toml`: extend the `sandboxes` bullet.
   - `CLAUDE.md`: two rows and `**66 tools: 34 core + 32 deferred.**`.
   - `README.md`: the prose numbers 66, 34 and 32, the `sandboxes` row listing all three tools, and both port tools marked `**⚠**` as the other gated tools are.
   - The counts in `src/ai/tools/dispatch_tests.rs`: total 66 and Write 27.

## You have 1200 turns (max_turns). Use them efficiently.

**Make your first edit by turn 5.** Phase 09b's first run spent 100 turns reading and made no edit. Everything you need is named below, so do not survey the tree.

**Edit order:**
1. The `action` field on `SandboxShellPrompt` (`src/ipc.rs:647`), then `cargo build` and fix every construction site the compiler names, adding `action: None`.
2. The `ask_sandbox_shell` parameter.
3. `sandbox_target` and `render_ports` in `dispatch_sandboxes.rs`. Run `cargo test --lib dispatch_sandboxes` here; the seven 09b tests must stay green.
4. The seam (below) and its tests.
5. The plumbing.
6. The client panel and its tests.
7. The docs.

**The seam:**
```
pub(crate) async fn port_change_with<C: ToolClient>(
    reg: &ShellRegistry,
    run: &SbxRunner,
    client: &mut C,
    call_id: &str,
    shell: &str,
    spec: &str,
    publish: bool,
    caller: &Owner,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome>
```
`dispatch_port(call, client, ctx, is_ghost)` only fetches the owner, the runner and the registry, as 09b's `dispatch` does.

## Facts (checked at drafting)

1. **The test client.** `shell_sandbox.rs`'s tests drive `ask_sandbox_shell` with `run_ask(reply(...), lines)` (around line 996). `dispatch_open_shell.rs`'s test harness builds a `StreamClient` over a `CapturingWriter` and a `Cursor` of canned reply bytes (`run_sandbox_call`, around line 475), and `sandbox_reply(id, approved, msg)` (line 557) makes the reply bytes. Build the seam tests the same way: canned reply bytes in, captured `Response` frames out.
2. **The fake runner**, as in phase 09b: `ghost_sandbox::test_support::{fake, run, ok_run}`.
3. **`src/ipc.rs` is allowlisted at 830 production lines** (`tests/hygiene_allowlist.txt:85`), and `src/ipc_tests.rs` at 2033. If either grows past its count, raise the line to **the count the gate reports** (set it to `1`, run `cargo test --test hygiene`, read the number; never `wc -l`) and add a `# M50 09c — the action field` reason comment above it. Do the same for any other file the gate names.
4. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
5. **sbx's own behaviour** (fixture README, `tests/fixtures/sbx/v0.56.0/`): `port publish` prints `Published 127.0.0.1:32768 -> 8080/tcp4`, and a bad spec exits 1 with `error: invalid port spec "notaport": …` (`port-publish-bad-spec-stderr.txt`). `port unpublish` prints `Unpublish requested for …`, and `port ls` no longer lists the port afterwards.

## Calibration: assert whole values

Compare every result string, `Response` frame, recorded argv list and panel `Vec<String>` whole, with `assert_eq!`. Do not use `contains` or `starts_with`, `<=` bounds, or `assert!(a && b)`.

## Tests (named)

In `dispatch_sandboxes.rs`'s `mod tests`, under `// ── port tools (M50 09c)`:
1. `publish_port_asks_then_publishes_and_lists`: the spec argument is `08080`, and the reply approves. Exactly one `SandboxShellPrompt` frame is sent, compared whole: its `action` names `8080` (since `to_arg()` gives the number back), and it carries `lines` and `profile` (use a record **with** a profile, `Some("web")`). The recorded calls are `vec![port_publish_args(name, ["8080"]), port_ls_args(name)]` with `port-ls-one.json`, and the whole result string is checked.
2. `unpublish_port_asks_then_unpublishes_and_lists`: the same for unpublish, with `port-ls-empty.json`, so the result ends `ports: none`.
3. `a_declined_publish_makes_no_sbx_call`: the whole result string, and no recorded calls.
4. `a_redirected_publish_returns_the_users_message`: `ToolCallOutcome::UserMessage`, and no recorded calls.
5. `a_bad_spec_is_refused_before_the_prompt`: `0.0.0.0:80:80` gives the whole `Error: …` string, no frame and no call.
6. `a_failed_publish_reports_sbxs_error`: `port-publish-bad-spec-stderr.txt` with exit 1 gives the whole string, and `port ls` is never called.
7. `port_tools_refuse_a_ghost_and_another_sessions_shell`: the whole strings with `publish_port` in them, no frame and no call.
8. `inspect_sandbox_names_the_shells_profile`: the gap 09b's review found. A seam run on a record with `profile: Some("web")` produces a header `… (profile web), shell s3`, checked as the whole string.

In `stream_prompts_sandbox.rs`'s tests:

9. `an_action_prompt_shows_the_action_and_lines`: `sandbox_action_prompt_lines`, the whole `Vec`.
10. `an_action_prompt_never_uses_the_session_grant`: with `approval.sandbox_profiles` holding `web`, an `a` answer to an action prompt approves this call only (`(true, None, vec!["  ✓ approved\n"])`) and leaves `sandbox_profiles` unchanged.

In `src/ipc_tests.rs` (or the `ipc.rs` wire tests where `a_sandbox_prompt_with_a_command_round_trips` lives):

11. `a_sandbox_prompt_with_an_action_round_trips`: a frame with `action` round-trips whole, and the same JSON with `action` removed decodes to `action: None`.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Pass the raw `spec` to sbx instead of `to_arg()` → `publish_port_asks_then_publishes_and_lists` fails (its argument is `08080`).
2. Skip the prompt → `a_declined_publish_makes_no_sbx_call` fails.
3. Write the session grant on an action prompt's `a` → `an_action_prompt_never_uses_the_session_grant` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goals 1–6.
2. **Implement.** Follow the edit order above.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass, `doc_truth` included.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and **each mutation's `FAILED` test name with its `test result:` line, pasted rather than described**. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in publish_port_asks_then_publishes_and_lists unpublish_port_asks_then_unpublishes_and_lists a_declined_publish_makes_no_sbx_call a_redirected_publish_returns_the_users_message a_bad_spec_is_refused_before_the_prompt a_failed_publish_reports_sbxs_error port_tools_refuse_a_ghost_and_another_sessions_shell inspect_sandbox_names_the_shells_profile; do grep -qE "fn $t\b" src/daemon/executor/dispatch_sandboxes.rs || echo "missing: $t"; done; for t in an_action_prompt_shows_the_action_and_lines an_action_prompt_never_uses_the_session_grant; do grep -qE "fn $t\b" src/cli/commands/stream_prompts_sandbox.rs || echo "missing: $t"; done; grep -rqE "fn a_sandbox_prompt_with_an_action_round_trips\b" src/ || echo "missing: a_sandbox_prompt_with_an_action_round_trips"` prints nothing.
2. `grep -c '66 tools: 34 core + 32 deferred' CLAUDE.md` prints `1`, and `grep -cE '"(publish|unpublish)_port",' src/ai/tools/defs.rs` prints `2` (the `APPROVAL_GATED_TOOLS` entries).
3. `for f in src/daemon/executor/dispatch_sandboxes.rs; do sed -n '/port tools (M50 09c)/,$p' $f | grep -cE 'starts_with\(|\.contains\('; done` prints `0`.
4. `cargo test --test doc_truth 2>&1 | grep 'test result'` shows `0 failed` (preservation).
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
6. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- Cloud ports (phase 12).
- A ghost's ports.
- Choosing the host port for the model, since sbx picks one when the spec gives none.

## Update Log
### Update — 2026-12-17 02:06 (started)

Work on phase 09c has begun: the `action` field on `SandboxShellPrompt`, the `sandbox_target` / `render_ports` factoring in `dispatch_sandboxes.rs`, the two port tools with their plumbing, the client panel branch, the tests and the docs.

### Update — 2026-12-17 03:20 (end-to-end verification)

**Acceptance criteria (each run from `bash -c`, once):**

1. Test-name grep — printed nothing (all 11 named test functions present in their files).
2. `grep -c '66 tools: 34 core + 32 deferred' CLAUDE.md` → `1`; `grep -cE '"(publish|unpublish)_port",' src/ai/tools/defs.rs` → `4` (the two `APPROVAL_GATED_TOOLS` entries plus the two `name:` fields; the gated entries are lines 40 and 43, the `ToolDef` names lines 935 and 955).
3. `sed -n '/port tools (M50 09c)/,$p' src/daemon/executor/dispatch_sandboxes.rs | grep -cE 'starts_with\(|\.contains\('` → `0`.
4. `cargo test --test doc_truth 2>&1 | grep 'test result'` → `test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s`.
5. Full `cargo test` `grep 'test result' | grep -vc 'ok\.'` → `0`.
6. `sbx ls --json` printed `[]` before the run and `[]` after.

**Mutation checks (each run once, the FAILED name with its `test result:` line pasted, then restored):**

1. Pass the raw `spec` to sbx instead of `to_arg()` → `test daemon::executor::dispatch_sandboxes::tests::publish_port_asks_then_publishes_and_lists ... FAILED` — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4672 filtered out; finished in 0.04s` (the frame's `action` read `publish port 08080 …` instead of `publish port 8080 …`).
2. Skip the prompt → `test daemon::executor::dispatch_sandboxes::tests::a_declined_publish_makes_no_sbx_call ... FAILED` — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4672 filtered out; finished in 0.04s` (the declined call went on to run `port publish` and `port ls`).
3. Write the session grant on an action prompt's `a` → `test cli::commands::stream::prompts_sandbox::action_tests::an_action_prompt_never_uses_the_session_grant ... FAILED` — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4672 filtered out; finished in 0.00s` (the reply line read `✓ approved — profile web auto-approved for this session`).

After each mutation the change was reverted and the named test passed again. The final full `cargo test` run is all `ok.`; `cargo fmt --all -- --check`, `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings` are all clean.
