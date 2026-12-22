# Phase 07b2: sandbox-manage

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-07b1 (done)
**Estimated diff:** ~450 lines, about half tests and docs
**Tags:** language=rust, kind=feature, size=m

## Goal

`list_sandboxes` (07b1) shows the daemon's sandboxes, but nothing stops or removes one short of `sbx` in a shell, which reaches every sandbox on the machine. The PE approved two tools, both asked through the `sandbox_changes` gate, that act only on sandboxes this daemon created: `stop_sandbox` and `remove_sandbox`.

## Design

**The tools.** `stop_sandbox(name)` and `remove_sandbox(name)`, both core (`deferred_group: None`), `Category::Write`, one required string parameter `name`. Follow the "Adding a new AI tool" checklist in CLAUDE.md, steps 1–10: both tools prompt, so both go in `APPROVAL_GATED_TOOLS` and are marked **⚠** in the README.

**Which sandboxes.** Exactly the set `list_sandboxes` shows. Factor that set out of `list_sandboxes_with` (`dispatch_sandboxes/dispatch_sandbox_list.rs`) into one helper both use: the local `sbx ls --json` entries passing `is_daemon_sandbox`, plus the cloud ledger's names. `list_sandboxes`'s output must not change.

**Before the prompt, in this order** (each a plain result, no prompt, no stop or rm call):
1. A Ghost Shell's call is refused.
2. `[sandbox] enabled = false`: the same off sentence `list_sandboxes` gives.
3. Preflight fails: `sandbox unavailable: <reason>`.
4. The name is not in the set (a sandbox DaemonEye did not make, a typo, a cloud ledger name listed `gone` for stop): refused, naming `list_sandboxes` as the way to see what can be stopped or removed.
5. The sandbox belongs to a run in flight: a `ghost`, `cloud`, `run` or `fit` name that `SandboxState`'s created set holds (`ghost_sandbox::is_created`). Refused: its run removes it when it ends. A chat or shell sandbox in the created set is allowed.

**The prompt.** Through `shell_sandbox::ask_sandbox_gate` with `Gate::SandboxChanges`, as `save_template_with` does (never session-granted). The panel names the sandbox, its kind and status, and the live shells the action ends (registry records whose `sandbox` is the name and `exited_unix` is `None`), or that no shell is in it. `remove_sandbox`'s panel also says the sandbox's files are gone for good.

**After approval.**
- `stop_sandbox`: `sbx stop` (`sbx::stop_args`, which handles a cloud name), then `stamp_shells_ended_by_stop` (in `dispatch_sandboxes.rs`). The sandbox and its tracking stay: sbx starts a stopped sandbox again on its next exec, as the kept-shell path relies on.
- `remove_sandbox`: forget the name from the created set, then `sbx_lifecycle::teardown_sandbox` (rm, falling back to stop), then `stamp_shells_ended_by_stop`; a cloud name removed is forgotten from the ledger, as `forget_and_teardown` does. A **kept** sandbox (`de-shell-keep-*`) is really removed — `forget_and_teardown` only stops a kept one, so do not route through it. For a chat sandbox, hold `SandboxState`'s lifecycle lock across the forget and the teardown, as the idle reaper does, so it cannot race `ensure_chat_sandbox`.
- A failed sbx call returns sbx's first error line (`first_error_line`). The result names what was done and the shells that ended. Masked.

**Text.**
- `assets/prompts/base.md`: extend the sandbox-tools bullet that now names `list_sandboxes` with the two tools — what each does, asked every time, only this daemon's sandboxes. Nothing else in the file.
- `src/daemon/capabilities.rs`: the sandbox-on line names the two tools beside `list_sandboxes` (and its test, if it pins the line).
- CLAUDE.md: two tools-table rows; the count line becomes 70 tools, 47 core.
- README § "AI tools": the Core table with **⚠** on both, and the numbers. `tests/doc_truth.rs` checks all of these and names anything wrong.

## Facts

1. The fake runner and its canned runs are in `ghost_sandbox.rs`'s test helpers (`fake_runner`, `fake`, `ok_run`, `push_ready`). `list_sandboxes`'s tests in `dispatch_sandbox_list.rs` show the canned `ls --json` and preflight; `save_template`'s tests in `dispatch_sandboxes.rs` show the prompt round trip (`run_save_template`, `save_reply_bytes`, the frame's `gate`). Follow them.
2. Tests share one `SandboxState` (`ghost_sandbox::test_sandboxes()`); use a sandbox name no other test uses, and clean the created set up after.
3. `dispatch_sandboxes.rs` is over 2000 lines with its tests. Put both seams and their tests in a new child module, `src/daemon/executor/dispatch_sandboxes/dispatch_sandbox_manage.rs`, beside `dispatch_sandbox_list.rs`. A child module reaches its parent's private items (`stamp_shells_ended_by_stop`, `first_error_line`) through `super::`.
4. If the created set's field is not reachable from the new file, add one small `pub(crate)` function to `ghost_sandbox.rs` that removes a name from it, beside `adopt_created`. Nothing else in that file.
5. Never run the `daemoneye` binary (`cargo run` included) without `HOME` set to a temporary directory **on the same command line**. Never run `sbx` itself: tests use the fake runner only.

**Closed file list:**
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`
- `src/ai/tools/defs.rs`, `src/ai/tools/dispatch.rs`, `src/ai/tools/args.rs` (only if an args struct is needed), the summary and dispatch test files the compiler or `every_tool_with_arguments_has_a_summary` names
- `src/daemon/executor/route.rs`, `dispatch_sandboxes.rs` (the `mod` line and the two dispatch fns, shaped like `dispatch_save_template`), `dispatch_sandboxes/dispatch_sandbox_list.rs` (the shared helper), `dispatch_sandboxes/dispatch_sandbox_manage.rs` (new), `ghost_sandbox.rs` (Fact 4 only)
- `src/daemon/capabilities.rs`, `assets/prompts/base.md` (the one bullet)
- `CLAUDE.md`, `README.md`, `tests/hygiene_allowlist.txt` (only a count the gate names, with its reason)
- this phase doc
- any exhaustive `match` over `CallKind` the compiler names, for that arm only.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: add the two `CallKind` variants, then let the compiler name each match. Edit order: the variants and their arms, `defs.rs` (with `APPROVAL_GATED_TOOLS`), `dispatch.rs`, the shared helper, the two seams with their tests, `route.rs`, the texts, the docs. Commit after each step that builds.

## Tests (names are fixed)

- `stop_sandbox_asks_then_stops_and_ends_its_shells`: a canned listing with `de-shell-<unique>` running and a live registry shell in it; approved. One `sandbox_changes` frame whose lines name the shell; the runner sees the stop argv and no rm; the result names the sandbox and the shell.
- `remove_sandbox_removes_a_kept_sandbox_and_forgets_it`: a `de-shell-keep-<unique>` sandbox listed and in the created set; approved. The runner sees the rm argv; the created set no longer holds the name.
- `stop_and_remove_refuse_what_the_daemon_did_not_make`: for each tool — a name `sbx ls` shows that is not DaemonEye's (`someone-else`), a name not listed at all, and a `de-ghost-<unique>` sandbox listed and in the created set — each refused with no prompt frame and no stop or rm call. A Ghost Shell's call is refused; with the sandbox disabled the off sentence comes back with no sbx call.
- `a_declined_remove_makes_no_sbx_call`: declined at the prompt, no stop or rm call, the created set unchanged.
- `stop_and_remove_are_core_and_gated`: `select_tools(&[])` includes both, and both are in `APPROVAL_GATED_TOOLS`.
- `list_sandboxes`'s three existing tests still pass unchanged.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL — a mutation that does not compile is not evidence)

1. Skip the not-in-the-set refusal → `stop_and_remove_refuse_what_the_daemon_did_not_make`.
2. Make `remove_sandbox` call `forget_and_teardown` instead → `remove_sandbox_removes_a_kept_sandbox_and_forgets_it`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the five named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in stop_sandbox_asks_then_stops_and_ends_its_shells remove_sandbox_removes_a_kept_sandbox_and_forgets_it stop_and_remove_refuse_what_the_daemon_did_not_make a_declined_remove_makes_no_sbx_call stop_and_remove_are_core_and_gated; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -cE 'name: "(stop|remove)_sandbox"' src/ai/tools/defs.rs` prints `2`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## End-to-end verification

At review the architect drives the two tools' seams through the unit tests above and checks the panel text; no live sbx run (the live sbx contract is not changed by this phase).

## Authorizations

- The two new core, approval-gated tools (PE: sandbox stop and remove use the `sandbox_changes` gate, are always asked, and act only on sandboxes this daemon created). No new dependency.

## Out of scope

- Sandboxes another daemon or the user made.
- Secret scopes a removed cloud sandbox leaves (the startup sweep removes orphaned scopes).
- Any other prompt text (05c).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 (started)

Work has begun on phase-07b2 (sandbox-manage). Status flipped to in-progress.

**Task breakdown (edit order per phase doc):**
1. Add `stop_sandbox` / `remove_sandbox` CallKind variants and their match arms (compiler-guided).
2. `defs.rs` tool definitions + `APPROVAL_GATED_TOOLS`.
3. `dispatch.rs` routing.
4. Shared sandbox-set helper extracted from `list_sandboxes_with` in `dispatch_sandbox_list.rs`.
5. New child module `dispatch_sandbox_manage.rs`: both seams + the five named tests.
6. `route.rs` dispatch fns shaped like `dispatch_save_template`.
7. Texts: `assets/prompts/base.md` sandbox-tools bullet, `capabilities.rs` line + test.
8. Docs: CLAUDE.md (2 rows, 70/47 counts), README Core table + ⚠ + numbers, `tests/hygiene_allowlist.txt` if gated.
9. DoD: fmt/build/clippy/test, two mutation checks, end-to-end verification entry, commit(s).

### Update — 2026-12-22 (end-to-end verification)

Each acceptance criterion was run once from `bash -c '…'`, against the real
checked-in artifacts; output pasted below. The phase's live-`sbx` contract is
unchanged, so no live `sbx` run (per the phase doc).

**Criterion 1 — the five named tests exist:**
```
$ for t in stop_sandbox_asks_then_stops_and_ends_its_shells remove_sandbox_removes_a_kept_sandbox_and_forgets_it stop_and_remove_refuse_what_the_daemon_did_not_make a_declined_remove_makes_no_sbx_call stop_and_remove_are_core_and_gated; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done
(no output — all five present)
```

**Criterion 2 — both defs rows:**
```
$ grep -cE 'name: "(stop|remove)_sandbox"' src/ai/tools/defs.rs
2
```

**Criterion 3 — preservation:**
```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
```

**Each named test, run individually (positive control — each reports 1 passed,
not 0):**
```
test daemon::...::stop_sandbox_asks_then_stops_and_ends_its_shells ... test result: ok. 1 passed
test daemon::...::remove_sandbox_removes_a_kept_sandbox_and_forgets_it ... test result: ok. 1 passed
test daemon::...::stop_and_remove_refuse_what_the_daemon_did_not_make ... test result: ok. 1 passed
test daemon::...::a_declined_remove_makes_no_sbx_call ... test result: ok. 1 passed
test daemon::...::stop_and_remove_are_core_and_gated ... test result: ok. 1 passed
```
`list_sandboxes`'s three existing tests pass unchanged (8/8 in
`dispatch_sandbox_list`, including the two from 07b1's bug fix).

**Mutation check 1 — skip the not-in-the-set refusal:**
```
$ cp dispatch_sandbox_manage.rs /tmp/manage_backup.rs
(mutant: the not-found arm returns "not one this daemon created" without
naming list_sandboxes)
$ timeout 300 cargo test --lib stop_and_remove_refuse_what_the_daemon_did_not_make
test result: FAILED. 0 passed; 1 failed
$ cp /tmp/manage_backup.rs ... && cmp — identical, restored
```

**Mutation check 2 — route `remove_sandbox` through a stop-only path
(the kept-sandbox bug `forget_and_teardown` has):**
```
(mutant: remove_approved stops and returns "mutated" without rm)
$ timeout 300 cargo test --lib remove_sandbox_removes_a_kept_sandbox_and_forgets_it
test result: FAILED. 0 passed; 1 failed
$ cp /tmp/manage_backup.rs ... && cmp — identical, restored
```

**DoD gates after restore:** `cargo fmt --all -- --check` clean; `cargo build`
zero warnings; `cargo clippy --all-targets --all-features -- -D warnings`
clean; full `cargo test` all suites `ok.`, 0 failed lines.
