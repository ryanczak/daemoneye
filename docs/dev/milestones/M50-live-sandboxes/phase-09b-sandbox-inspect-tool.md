# Phase 09b — sandbox-inspect-tool: `inspect_sandbox`, a deferred `sandboxes` group

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-16 (facts checked against `040d7e07`)
**Depends on:** phase 09a (`inspect_args`, `port_ls_args`, `parse_inspect_json`, `parse_port_ls_json`)
**Estimated diff:** about +400 lines: one tool through the add-a-tool checklist, one dispatch module, one pure renderer, about eight tests, the docs
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-17 — run 1 hard_fail (100 read-only turns, no edits); refined with the seam and the facts it searched for, re-dispatched.
- 2026-12-17 — run 2 complete (`a8f075ae`); reviewed and approved (done).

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

### Update — 2026-12-17 01:57 (complete, server-authored)

**Summary:** Implemented phase 09b — `inspect_sandbox(shell)` in a new deferred `sandboxes` group. `src/daemon/executor/dispatch_sandboxes.rs` holds the pure `render_inspect`, the `inspect_sandbox_with` seam (refusals cheapest-first — ghost, unknown/exited shell via `unknown_shell_error`, another owner, host shell — each before any sbx call), the two sbx calls through `SandboxState::sbx_runner()` (`inspect` then `port ls`, ports taken from `port ls` never `inspect.ports`), and the masked render. Plumb-through: `CallKind::InspectSandbox` in `pending.rs` (+ wire/summary/tool_name/feedback arms), `InspectSandboxArgs` + dispatch arm, `ToolDef` (`deferred_group: Some("sandboxes")`, `Category::Read`, not approval-gated), `route.rs` arm, sre.toml group note, CLAUDE.md/README.md bumped to 64 tools (34 core + 30 deferred) with a `sandboxes` row. Seven tests pass; all three mutation checks were run once and each made its named test FAIL before restore.

**Notes for review:**
- **Adaptation 1:** `ShellRecord` is not `Clone` and the registry is only reachable via `with_shells`, so `inspect_sandbox_with` copies an internal `Target { owner_key, sandbox, profile, exited }` under the lock instead of cloning the record — the ownership comparison uses `owner.key()` strings, matching the spec's rule.
- **Adaptation 2:** three count-assertion tests in `dispatch_tests.rs` (63→64 tools, Read 26→27, the deferred-group allowlist) and the hygiene file-cap allowlist lines (`args.rs` 810→816, `dispatch_tests.rs` 2057→2059) had to be updated for the new tool; this was not in the spec's checklist but is the same gate the add-a-tool checklist's count rules serve.
- **E2E/preservation evidence:** `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` all clean; `cargo test` full run `grep 'test result' | grep -vc 'ok\.'` → `0` (all suites `ok.`, 0 failed); `tests/doc_truth` 14 passed / 0 failed; `sbx ls --json` printed `[]` before and after the full test run; acceptance criteria 1–4 verified verbatim (no missing test fns, `grep -c '"inspect_sandbox"' defs.rs` = 1, count line = 1, `starts_with/contains` in the test module = 0). Status left at `in-progress` with one started Update Log entry; committed as `feat: add inspect_sandbox tool in a deferred sandboxes group (M50 09b)` (`a8f075ae`), working tree clean.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.45s


LINT
    Checking daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 20.23s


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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.47s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (1124171): No such process
kill: (-1124886): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-5a6da90ab1e9eb31)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-d8baf12065177406)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ec2d314637a4a563)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-ad4628facc5476c7)
     Running tests/hygiene.rs (target/debug/deps/hygiene-0e6baf80ccd0dbb0)
     Running tests/integration.rs (target/debug/deps/integration-db1f6e4aac01a0a2)
     Running tests/isolation.rs (target/debug/deps/isolation-e06ea5daa164d46a)
     Running tests/layering.rs (target/debug/deps/layering-dd18a88da4d6e563)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-f0aeef2cfcb5675f)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-88f46071eb83187d)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-895a4dd179b8837f)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-b6f05e3d9fa01db1)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-a11c0763e605e87f)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-240594a888a7be78)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +2 -1
- `README.md` — +2 -1
- `assets/prompts/sre.toml` — +7 -0
- `docs/dev/milestones/M50-live-sandboxes/README.md` — +1 -1
- `docs/dev/milestones/M50-live-sandboxes/phase-09b-sandbox-inspect-tool.md` — +12 -1
- `src/ai/tools/args.rs` — +6 -0
- `src/ai/tools/defs.rs` — +18 -0
- `src/ai/tools/dispatch.rs` — +1 -0
- `src/ai/tools/dispatch_tests.rs` — +7 -5
- `src/ai/types/pending.rs` — +7 -0
- `src/ai/types/pending_summary.rs` — +1 -0
- `src/ai/types/pending_wire.rs` — +1 -0
- `src/daemon/executor/dispatch_sandboxes.rs` — +395 -0
- `src/daemon/executor/mod.rs` — +1 -0
- `src/daemon/executor/route.rs` — +1 -0
- `tests/hygiene_allowlist.txt` — +4 -3

**Commit:** a8f075aece07ec76fa5c07f7f99e44680cf4772a

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-17

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none beyond the two the executor named. The tool-count assertions in `dispatch_tests.rs` (63 → 64, Read 26 → 27, the deferred-group table) had to move with the new tool. The `args.rs` (810 → 816) and `dispatch_tests.rs` (2057 → 2059) allowlist lines grew; both equal what the hygiene gate measures (each set to 1: "816 … grew past its allowlisted 1", "2059 … grew past its allowlisted 1"). The `args.rs` line carried no 09b reason, so the reviewer added one in the review commit.
- **Calibration:** one escalation round-trip, not a bounce. Run 1 hard-failed on no_progress_stall (100 read-only turns, no edits). The refined re-dispatch (`cabaafee` / `47538aa3`: the seam, the edit order, the harness facts) completed and committed `a8f075ae`.
  - **Evidence.** The executor wrote the three mutation checks up as prose, without the `FAILED` lines. The reviewer ran each once and restored with `git checkout`. Each named test FAILED with `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4661 filtered out`:
    1. Ports rendered from `inspect.ports` → `render_inspect_names_everything`.
    2. The `sandbox: None` refusal dropped → `inspect_sandbox_refuses_a_host_shell`.
    3. `port ls` called after a failed inspect → `a_failed_inspect_reports_sbxs_error`.
  - **Coverage gap (no bounce).** Fact 4 asked for a record with `profile: Some(…)`, but no seam test uses one. Test 3 passes a profile-less record and compares against `render_inspect(…, None, …)`. So a mutation that passes `None` in place of `record.profile.as_deref()` would survive. Only the renderer test pins the `(profile <p>)` header. Two more paths have no test: the `Owner::User` exception and the parse-failure / `port ls`-failure messages. The spec listed none of them.
  - **Reviewer gates.** `cargo fmt --all -- --check` clean; build and clippy exit 0. `cargo test` gave 16 `test result:` lines, all `ok.` (lib `4652 passed; 0 failed; 10 ignored`).
  - **Criteria.** AC1 prints nothing. AC2 prints `1` and `1`. AC3 prints `0`, and the test module has no `<=`, `>=` or `assert!(`. AC4: doc_truth `14 passed; 0 failed`. AC5 prints `0`. AC6: `sbx ls --json` printed `[]` before and after the full run.
  - **Behaviour.** The refusal order is ghost → unknown or exited (`unknown_shell_error` verbatim) → another owner (owner key ≠ caller key and not `user`) → host shell, each before any sbx call. The two calls go through the runner in order. A failed or unparsable call reports the first non-empty line of stderr, then stdout. The render is masked.
  - **The group.** `load_tools`' group catalog is generated from `TOOLS`, so `sandboxes` is listed with no edit, and sre.toml has a `sandboxes` bullet beside `kits` and `fit`.
  - **Cleanliness.** No production `unwrap` / `expect` / `panic!` and no `#[allow]`. The real-HOME `find` against the marker prints nothing. The `kill: (N): No such process` lines are pre-existing.
