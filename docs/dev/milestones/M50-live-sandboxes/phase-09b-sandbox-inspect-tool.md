# Phase 09b — sandbox-inspect-tool: `inspect_sandbox`, a deferred `sandboxes` group

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16 (facts checked against `040d7e07`)
**Depends on:** phase 09a (`inspect_args`, `port_ls_args`, `parse_inspect_json`, `parse_port_ls_json`)
**Estimated diff:** about +400 lines: one tool through the add-a-tool checklist, one dispatch module, one pure renderer, about eight tests, the docs
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-17 — run 1 hard_fail (100 read-only turns, no edits); refined with the seam and the facts it searched for, re-dispatched.

## Goal

A new AI tool, `inspect_sandbox(shell)`, in a new **deferred** group `sandboxes`. It reports what a live sandbox the session holds looks like from sbx's side: state, agent, size, kits, working directory, sessions and published ports. It is a **read** tool and asks for no approval. Phase 09c adds `publish_port` and `unpublish_port` to the same group.

1. **Target.** `shell` is a shell id (`s3`) whose record has a sandbox (`ShellRecord.sandbox = Some(name)`). It must be the caller's own shell, by the same ownership rule as `list_shells`' `"mine"` scope: owned by this chat session, or `Owner::User`.
2. **Two sbx calls**, through the daemon's sbx runner (`SandboxState::sbx_runner()`, reached as `dispatch_open_shell.rs` reaches it): `inspect_args(name)`, then `port_ls_args(name)`.
3. **Output**: a pure renderer, `render_inspect(shell_id, profile: Option<&str>, &SandboxInspect, &[PublishedPort]) -> String`, passed through `mask_sensitive`. The exact format, with no trailing newline:
   ```
   sandbox <name> (profile <p>), shell <id>
   state: <state>, up <uptime>
   agent: <agent>
   cpus: <cpus>, memory: <memory>
   workdir: <effective_working_dir>
   sessions: <sessions>
   kits: <kit>, <kit>
   ports:
     <host_ip>:<host_port> -> <sandbox_port>/<protocol>
   ```
   - `<cpus>` is the `f64`'s `Display` (`1` for `1.0`).
   - The ports come from `port ls`, in its order, one per line, indented two spaces. No ports renders as the single line `ports: none`.
   - No profile renders as `(no profile)` in place of `(profile <p>)`.
4. **Refusals.** Each is a plain result starting `Error: `, with no sbx call. Check them in this order:
   1. A ghost: `Error: inspect_sandbox is not available to a Ghost Shell.`
   2. An id the registry does not hold, or a record with `exited_unix.is_some()`: `knowledge::unknown_shell_error(reg, id)`, verbatim. It is `pub(crate)` in `src/daemon/executor/knowledge/shell_watch.rs` and re-exported at `src/daemon/executor/knowledge/mod.rs:61`.
   3. Another owner, meaning `record.owner.key() != caller.key()` and the owner is not `Owner::User`: `Error: shell <id> is not yours (it belongs to <owner key>); inspect_sandbox reads only this session's sandboxes.`
   4. A record with `sandbox: None`: `Error: shell <id> is not a sandbox shell.`
5. **A failed sbx call** (a non-zero exit, or output that does not parse) gives `Error: sbx inspect failed: <first non-empty line of its output>`, or `Error: sbx port ls failed: …` for the second call.

## You have 1200 turns (max_turns). Use them efficiently.

Run 1 spent 100 turns reading and made no edit. Everything it was looking for is now in the facts below, so **do not search for it again**.

**Edit order:**
1. Turn 1: create `src/daemon/executor/dispatch_sandboxes.rs`, and add `mod dispatch_sandboxes;` after `mod dispatch_open_shell;` in `src/daemon/executor/mod.rs` (line 15).
2. `render_inspect` and tests 1–2, then `cargo test --lib dispatch_sandboxes`.
3. The seam `inspect_sandbox_with` and tests 3–7.
4. The thin `dispatch`.
5. The plumbing (fact 1), then the docs.

**The seam.** Put all of the tool's logic in one pure-input function, so the tests need no `SessionCtx`:
```
pub(crate) async fn inspect_sandbox_with(
    reg: &ShellRegistry,
    run: &SbxRunner,
    shell: &str,
    caller: &Owner,
    is_ghost: bool,
) -> String
```
- It makes the refusals (goal 4), the two calls through `run(argv).await` (a `VmRun { code, stdout, stderr }`), the parse, and the masked render.
- The first non-empty line of a failed call comes from `stderr` and then `stdout`.
- `dispatch(call, ctx: SessionCtx<'_>, is_ghost)` only does three things: it gets the owner from `super::call_owner(is_ghost, ctx.session_id)` (`mod.rs:384`), the runner from `ctx.sandboxes.sbx_runner()`, and the registry from `ctx.shells`. Then it returns `Ok(ToolCallOutcome::Result(inspect_sandbox_with(…).await))`.
- In `route.rs`, the arm `CallKind::InspectSandbox { .. } => dispatch_sandboxes::dispatch(call, ctx, is_ghost).await,` sits beside the `OpenShell` arm.

## Facts (checked at drafting)

1. **The add-a-tool checklist** is in `CLAUDE.md` § "Adding a new AI tool (checklist)". Follow it step by step:
   - `CallKind::InspectSandbox { shell: String }` in `src/ai/types/pending.rs`, with its `tool_name` and feedback arms, its `pending_wire.rs` arm and its `pending_summary.rs` arm (the summary is the shell id).
   - The `ToolDef` in `src/ai/tools/defs.rs`, with `deferred_group: Some("sandboxes")` and `category: Category::Read`.
   - The `dispatch.rs` arm and the `route.rs` arm, which goes to `dispatch_sandboxes::dispatch`.
   - `assets/prompts/sre.toml`, read through `src/config/seeds.rs`. Document the group where the other deferred groups are named; `grep -n '"history"' assets/prompts/sre.toml` finds the style.
   - **CLAUDE.md**: a table row for `inspect_sandbox` with `Loaded` = `**sandboxes**`, and the count line `**64 tools: 34 core + 30 deferred.**`.
   - **README.md**: the tools prose reads "The model has **64 tools**. The 34 **core** … the 30 **deferred** …", plus a `sandboxes` row in the Deferred table.
   - `tests/doc_truth.rs` enforces all of this, so run `cargo test --test doc_truth` after the docs.
   - It is **not** approval-gated, so it stays out of `APPROVAL_GATED_TOOLS`.
2. **The phase 09a API** (`src/shell/sbx_inspect.rs`, re-exported from `crate::shell::sbx`): `inspect_args`, `port_ls_args`, `parse_inspect_json -> Option<SandboxInspect>`, `parse_port_ls_json -> Option<Vec<PublishedPort>>`. The fixtures are in `tests/fixtures/sbx/v0.56.0/`:
   - `inspect-with-ports.json`, `inspect.json`;
   - `port-ls-two.json`, `port-ls-empty.json`;
   - `inspect-missing-stderr.txt` (`error: sandbox 'm50-probe-nonexistent' not found`, then `  try: sbx ls`; exit 1).
3. **The fake sbx runner for tests:** `let (runner, calls, canned) = crate::daemon::executor::ghost_sandbox::test_support::fake();` (`ghost_sandbox.rs:637`).
   - Push answers with `canned.lock().unwrap().push(test_support::run(Some(0), stdout, ""))` (`run(code, stdout, stderr)` at `:644`). They are answered in order.
   - `calls.lock().unwrap().clone()` is every recorded argv.
   - Pass `&runner` to the seam.
4. **Shell records and registries.** Copy the test helpers `record(index, owner, dedicated, exited)`, `registry_with(records)` and `sandbox_record(index, owner, sandbox, exited)` from `src/daemon/counters.rs`'s tests (lines 225–262) into your `mod tests`, and add `profile` with `ShellRecord { profile: Some(…), ..sandbox_record(…) }`.
   - `ShellRecord.sandbox` and `.profile` are `Option<String>`; `exited_unix: Option<u64>`.
   - `Owner::key()` gives `chat:<id>`, `ghost:<id>`, `user` or `adopted`.
   - Get a record with `crate::shell::with_shells(reg, |store| store.get(id).cloned())`.
5. **Masking:** `crate::ai::filter::mask_sensitive`.
6. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
7. **Caps.** A new file starts empty. Keep `route.rs`, `pending.rs` and `defs.rs` (exempt) to one arm each. Any allowlist count is **the count the gate reports** (set the line to `1` and read it), never `wc -l`.

## Calibration: assert whole values

Every test compares whole values with `assert_eq!`:
- the whole rendered string;
- the whole recorded argv list (`vec![inspect_args(…), port_ls_args(…)]`);
- the whole refusal string.

Do not use `contains` or `starts_with`, `<=` bounds, or `assert!(a && b)`.

## Tests (named; in `dispatch_sandboxes.rs`'s `mod tests` under `// ── inspect_sandbox (M50 09b)`)

1. `render_inspect_names_everything`: `inspect-with-ports.json` and `port-ls-two.json`, shell `s3`, profile `default`. The whole expected string is:
   ```
   sandbox m50-probe-ports (profile default), shell s3
   state: running, up 4s
   agent: shell
   cpus: 1, memory: 1g
   workdir: /home/agent/workspace
   sessions: 0
   kits: docker.io/sbx/shell@sha256:0644abf3258111ab8aa5e6378ba149bb987de2216f3649d70f31bd9f1d564acc
   ports:
     127.0.0.1:18081 -> 9090/tcp
     127.0.0.1:32768 -> 8080/tcp4
   ```
2. `render_inspect_with_no_ports_or_profile`: `inspect.json` and `port-ls-empty.json`, profile `None`. Header `… (no profile), shell s3`, `up 1s`, last line `ports: none`. Whole string.
3. `inspect_sandbox_runs_inspect_then_port_ls`: a session-owned sandbox shell and canned fixture outputs. The recorded calls equal `vec![inspect_args(name), port_ls_args(name)]`, and the result equals the rendered string.
4. `inspect_sandbox_refuses_a_host_shell`: no sbx call is recorded, and the whole refusal string.
5. `inspect_sandbox_refuses_another_sessions_shell`: whole string, no sbx call.
6. `inspect_sandbox_refuses_a_ghost`: whole string, no sbx call.
7. `a_failed_inspect_reports_sbxs_error`: `inspect-missing-stderr.txt` with exit 1 gives `Error: sbx inspect failed: error: sandbox 'm50-probe-nonexistent' not found`, and `port ls` is never called.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Render the ports from `inspect.ports` instead of `port ls` → `render_inspect_names_everything` fails.
2. Drop the host-shell check → `inspect_sandbox_refuses_a_host_shell` fails.
3. Call `port ls` even after a failed inspect → `a_failed_inspect_reports_sbxs_error` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goal 1–5 and fact 1's checklist.
2. **Implement.** The renderer, then the dispatch and its refusals, then the tool plumbing (fact 1), then the docs.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass, `tests/doc_truth.rs` included.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `test -f src/daemon/executor/dispatch_sandboxes.rs && for t in render_inspect_names_everything render_inspect_with_no_ports_or_profile inspect_sandbox_runs_inspect_then_port_ls inspect_sandbox_refuses_a_host_shell inspect_sandbox_refuses_another_sessions_shell inspect_sandbox_refuses_a_ghost a_failed_inspect_reports_sbxs_error; do grep -qE "fn $t\b" src/daemon/executor/dispatch_sandboxes.rs || echo "missing: $t"; done` prints nothing.
2. `grep -c '"inspect_sandbox"' src/ai/tools/defs.rs` prints `1` or more, and `grep -c '64 tools: 34 core + 30 deferred' CLAUDE.md` prints `1`.
3. `for f in src/daemon/executor/dispatch_sandboxes.rs; do sed -n '/inspect_sandbox (M50 09b)/,$p' $f | grep -cE 'starts_with\(|\.contains\('; done` prints `0`.
4. `cargo test --test doc_truth 2>&1 | grep 'test result'` shows `0 failed` (preservation).
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
6. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- `publish_port` and `unpublish_port` (phase 09c).
- Cloud sandboxes, since chat sandbox shells are local.
- Inspecting a sandbox by name rather than through a shell.

## Update Log
### Update — 2026-12-17 01:20 (started)

Work on phase 09b has begun: `src/daemon/executor/dispatch_sandboxes.rs` created
with `render_inspect`, `inspect_sandbox_with` (the refusals, the two sbx calls
through the daemon's sbx runner, the parse, the masked render) and `dispatch`;
`CallKind::InspectSandbox` plumbed through `pending.rs`, `pending_wire.rs`,
`pending_summary.rs`, `dispatch.rs`, `defs.rs` (deferred group `sandboxes`,
`Category::Read`, not approval-gated) and `route.rs`; the sre.toml `sandboxes`
group note and the CLAUDE.md / README.md tables bumped to 64 tools
(34 core + 30 deferred); the hygiene allowlist lines for `args.rs` and
`dispatch_tests.rs` updated for the new args struct and dispatch-test arms.
