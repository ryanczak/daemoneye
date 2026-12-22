# Phase 08a: role-tools

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-05d (done)
**Estimated diff:** ~500 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Roles are files in `~/.daemoneye/etc/prompts/<name>.md` (`src/config/roles.rs`), but the agent cannot see, write or remove them: `read_file` refuses the legacy `etc/prompts/sre.toml`, and no tool writes a role. This phase gives the agent a deferred `roles` tool group — `list_roles`, `write_role`, `delete_role` — behind a new approval gate, `[approvals] prompts` (milestone README, decision 4 and the architect proposals "Role writes get their own gate" and "`read_file` may read `etc/prompts/`"). `read_file` may read every file under `etc/prompts/`.

## Design

**The gate.** Add `Gate::Prompts`, config key `prompts`, to `src/daemon/approval/gate.rs` and `[approvals] prompts` to `src/config/approvals.rs` (`GATE_NAMES` grows by one). Default `ask`. Not a floor gate. Not grantable: add it to the `grantable` exclusions, so `[A]` is never offered and no session grant covers a role write. `allow`, `deny` and YOLO behave as for any other non-floor gate.

**`list_roles`** (group `roles`, `Category::Read`, no approval). One line per role `role_names()` returns, sorted by name: the name, `built-in` or `custom`, for a built-in whether its file is `shipped` or `modified` (`config::prompt_seed::seed_state` against the role's seed record), `(configured)` on the role `[ai] role` names, and the file's path. A last line says the text is read with `read_file` and that `set_config ai.role` or the user's `/prompt <name>` switches the role. Refused to ghosts.

**`write_role(name, content)`** (group `roles`, `Category::Write`). Creates or replaces `etc/prompts/<name>.md`. Checked before any prompt, each refusal with no prompt:
- the name: lowercase letters, digits, `-` and `_`, starting with a letter or digit, at most 64 characters. `../x`, `a/b`, `x.md`, `.hidden`, `Sre` and an empty name are refused;
- the content: not empty after trimming, at most 16 KiB;
- a content equal to the file's: "nothing changed", no prompt;
- a ghost.

Then the `prompts` gate through `artifact_gate::gate_call` / `ask`, scope = the role name, the panel showing the diff from the file's text (or nothing) to the new text, as `create_agent` and `write_kit` do. On approval, an atomic write (temp file + rename in the same directory). Writing a built-in role's file leaves its seed record alone, so the role reads as `modified` and the seed sync keeps it. One `role_write` event (session, role, `op`: `create` / `update`), never the text. The result names the file and says the role applies from the next turn of any chat using it.

**`delete_role(name)`** (group `roles`, `Category::Write`). Same name check and ghost refusal.
- A custom role: refused with no prompt when it is the configured `[ai] role`; otherwise the gate, the panel showing the file's text going, then the file is removed.
- A built-in role (`daemoneye`, `sre`): it is never removed. When its file is modified, `delete_role` restores the shipped text after the gate (the panel shows the diff to the shipped text) and renews its seed record, through a new `pub fn restore_builtin_role(name)` in `src/config/seeds.rs` that reuses the seeding path. When the file already holds the shipped text: "already the shipped text", no prompt.
- An unknown name: refused with no prompt, listing the roles.

**Wiring.** Three `ArtifactCall` variants (`ListRoles {}`, `WriteRole { name, content }`, `DeleteRole { name }`) and every step of CLAUDE.md's "Adding a new AI tool" checklist: `pending.rs`, `pending_wire.rs`, `pending_summary.rs`, `defs.rs` (`deferred_group: Some("roles")`), `dispatch.rs`, `dispatch_artifacts.rs`, `APPROVAL_GATED_TOOLS` for `write_role` and `delete_role`, a `GROUP_USE_WHEN` line for `roles` in `src/ai/tools/schema.rs` ("to see, write or reset the role prompts"). The three executor arms go in a new `src/daemon/executor/knowledge/roles.rs`, its tests in a new `roles_tests.rs` beside it.

**`read_file`.** Remove the `etc/prompts/sre.toml` refusal from `src/daemon/executor/file_ops/read.rs` and its mention in `file_ops/mod.rs`'s doc comment. The `etc/secrets/` refusal stays. `edit_file` stays blocked from all of `~/.daemoneye/`. The preservation test in `read_tests.rs` that pins the old refusal is replaced by `read_file_reads_a_role_file`.

**Docs.**
- `assets/prompts/base.md`: the `edit_file` bullet that says `etc/prompts/sre.toml` is blocked from both now says `read_file` reads `etc/prompts/` and the `roles` tools write it. Add no `### ` heading (`tests/doc_truth.rs` pins seven).
- `CLAUDE.md`: three rows in the Current AI tools table (`roles`), the count line, the `read_file` row (no `sre.toml` block), and "the 24 `Gate`s" in the approval-gate key-files row.
- `README.md`: the AI tools tables and numbers (`write_role`, `delete_role` marked ⚠), and the approvals section's gate list and table (`prompts` with the gates that never offer `[A]`).
- `tests/doc_truth.rs` names what is missing; follow it.

## Facts

1. Tests that touch role files need a temporary HOME: take `crate::test_home()` once per test (it is not re-entrant). Never write under the real `~/.daemoneye`.
2. Drive the executor arms in tests the way `kit_writes_tests.rs` and the `create_agent` tests drive theirs (a test client answering the approval frame).
3. `src/ai/types/pending.rs` is long; `tests/hygiene.rs` measures production lines. A file or function that goes over its cap gets an allowlist line with a reason (`tests/hygiene_allowlist.txt`); do not squeeze code to fit.
4. A config with `[approvals] prompts` must load and round-trip; if the generated config reference or schema tests report a new key, regenerate them the way their failure message says.
5. Never run the `daemoneye` binary (`cargo run` included) without `HOME` set to a temporary directory **on the same command line**.

**Closed file list:** `src/daemon/approval/gate.rs`, `src/daemon/approval/gate_tests.rs`, `src/config/approvals.rs`, `src/config/seeds.rs` (`restore_builtin_role`), `src/config/roles.rs` (a name check, if you put it there), the tool-wiring files named above, `src/daemon/executor/knowledge/{mod.rs,roles.rs,roles_tests.rs}`, `src/daemon/executor/file_ops/{read.rs,mod.rs,read_tests.rs}`, `assets/prompts/base.md`, `CLAUDE.md`, `README.md`, `tests/hygiene_allowlist.txt`, generated config docs a test asks you to regenerate, this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: `Gate::Prompts` and `[approvals] prompts`. Edit order: the gate with its test, `read_file` with its test, the tool wiring, `roles.rs` with its tests, the docs. Commit after each step that builds.

## Tests (names are fixed)

- `the_prompts_gate_defaults_to_ask_and_is_never_granted`: a default config's `prompts` mode is `ask`, the gate is not a floor gate, and `grantable()` is false.
- `read_file_reads_a_role_file`: `read_file` on `etc/prompts/sre.md` and on `etc/prompts/sre.toml` under a temp HOME returns the text, not a refusal.
- `list_roles_marks_built_in_custom_and_configured`: with a modified `sre.md`, a custom role and `[ai] role` naming the custom one, the result marks each as `built-in`/`custom`, `shipped`/`modified` and `(configured)` correctly.
- `write_role_creates_a_role_after_the_prompts_gate`: an approved call writes the file with the given text; a refused call writes nothing.
- `write_role_refuses_a_bad_name_with_no_prompt`: each of `../x`, `a/b`, `x.md`, `.hidden`, `Sre` and `""` is refused, no approval frame is sent, nothing is written.
- `write_role_is_refused_to_a_ghost`.
- `delete_role_removes_a_custom_role`: approved, the file is gone; a custom role the config names is refused with no prompt.
- `delete_role_restores_a_modified_built_in`: a modified `sre.md` holds the shipped text after an approved call, and a second call answers with no prompt.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. Remove `Gate::Prompts` from the `grantable` exclusions → `the_prompts_gate_defaults_to_ask_and_is_never_granted`.
2. Skip the role-name check in `write_role` → `write_role_refuses_a_bad_name_with_no_prompt`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the eight named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–3 fail today; run each from `bash -c '…'`, once)

1. `for t in the_prompts_gate_defaults_to_ask_and_is_never_granted read_file_reads_a_role_file list_roles_marks_built_in_custom_and_configured write_role_creates_a_role_after_the_prompts_gate write_role_refuses_a_bad_name_with_no_prompt write_role_is_refused_to_a_ghost delete_role_removes_a_custom_role delete_role_restores_a_modified_built_in; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `for n in list_roles write_role delete_role; do grep 'name: "' src/ai/tools/defs.rs | grep -qw "$n" || echo "missing: $n"; done` prints nothing.
3. `grep -c "sre.toml" src/daemon/executor/file_ops/read.rs` prints `0`.
4. The four gates exit 0.

## Out of scope

- `daemoneye prompts` and the chat's `/prompt` list, show, create, edit, delete and diff (08b).
- Editing the base prompt: it is compiled in and has no file.
- A role naming tools or a model: a role is text only.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 12:00 (started)

**Task list** (edit order):
1. `Gate::Prompts` + `[approvals] prompts` (gate.rs, gate_tests.rs, approvals.rs), test `the_prompts_gate_defaults_to_ask_and_is_never_granted`. Commit.
2. `read_file` unblocks `etc/prompts/` (read.rs, file_ops/mod.rs doc, read_tests.rs), test `read_file_reads_a_role_file`. Commit.
3. Tool wiring: `ArtifactCall::{ListRoles,WriteRole,DeleteRole}`, pending.rs/pending_wire.rs/pending_summary.rs, defs.rs (deferred group `roles`), dispatch.rs arm + dispatch_artifacts.rs, APPROVAL_GATED_TOOLS, GROUP_USE_WHEN. Commit.
4. `src/daemon/executor/knowledge/roles.rs` + `roles_tests.rs`: `list_roles`, `write_role`, `delete_role`; `config/seeds.rs` `restore_builtin_role`; name check in `config/roles.rs`. Tests: the six named executor tests. Commit.
5. Docs: base.md, CLAUDE.md, README.md, doc_truth follow-ups. Commit.
6. DoD: fmt, build, clippy, test; the two mutation checks; end-to-end evidence entry.

### Update — 2026-12-22 12:40 (end-to-end verification)

**Acceptance criteria, run once from `bash -c '…'` / `bash /tmp/e2e_roles.sh` (output captured to /tmp/e2e_roles.out, transcribed from that single run):**
1. The eight named tests: the `for t in …` loop over `grep -rqE "fn $t\b" src tests` printed nothing — no `missing:` lines.
2. `for n in list_roles write_role delete_role; do grep 'name: "' src/ai/tools/defs.rs | grep -qw "$n" …` printed nothing — all three defs exist.
3. `grep -c "sre.toml" src/daemon/executor/file_ops/read.rs` printed `0`.
4. The four gates: `cargo fmt --all -- --check` ok; `cargo build` finished clean; `cargo clippy --all-targets --all-features -- -D warnings` finished clean; `cargo test` — lib `4977 passed; 0 failed`, doc_truth `14 passed`, hygiene `16 passed` (after allowlisting the role tools' hygiene growth), remaining suites green.

**Mutation checks:**
1. Removed `Gate::Prompts` from the `grantable` exclusions → `daemon::approval::gate::tests::the_prompts_gate_defaults_to_ask_and_is_never_granted` FAILED: `test result: FAILED. 0 passed; 1 failed`. Restored from the copy, `cmp` confirmed byte-identical.
2. Skipped the role-name check in `write_role` → `daemon::executor::knowledge::roles::tests::write_role_refuses_a_bad_name_with_no_prompt` FAILED: `test result: FAILED. 0 passed; 1 failed`. Restored from the copy, `cmp` confirmed byte-identical.

**Positive control:** the lib suite went from 8 pre-fix failures (counts, dispatch, summary, mutation-events) to 0 — the acceptance greps above were run against a tree whose tests demonstrably observe the new tools.

**Literal grep:** `grep -c "sre.toml" src/daemon/executor/file_ops/read.rs` → `0` (criterion 3, above).

### Update — 2026-12-22 21:17 (complete, server-authored)

**Summary:** Phase 08a (role-tools) is implemented and committed. `Gate::Prompts` and `[approvals] prompts` exist as a non-floor, never-grantable gate defaulting to `ask` (config reference re-blessed, `GATE_NAMES` at 25); `read_file` no longer refuses `etc/prompts/` (the `etc/secrets/` refusal stays); the `roles` deferred group (`list_roles`, `write_role`, `delete_role`) is wired through every step of the checklist (pending, wire, summary, defs, dispatch, `APPROVAL_GATED_TOOLS`, `GROUP_USE_WHEN`, `mutation_events` table) with the executor in `knowledge/roles.rs` — name/content checks with no prompt, a diff-panel ask through the prompts gate, an atomic temp-file+rename write, one `role_write` event, `restore_builtin_role` in `config/seeds.rs` for a modified built-in, and a ghost/unknown/configured-role refusal set. Docs updated: `base.md` (still seven `### ` headings), CLAUDE.md (73 tools, three rows, 25 gates), README.md (tables, counts, `prompts` gate and the never-offers-`[A]` list), and the hygiene allowlist for the measured growth.

**Notes for review:** Two adaptations from the spec sketch: the configured-role check reads `[ai] role` through `config::current()` (the daemon-side handle) rather than a fresh `Config::load()`, and the test seam for it writes a config.toml into the test HOME — the same `current()` path production uses. Both mutation checks were run once and failed the named test (`test result: FAILED. 0 passed; 1 failed`), each restored and byte-compared. The acceptance criteria were each run once from `bash -c`/a captured script: all eight named tests exist, all three defs exist, `grep -c "sre.toml" src/daemon/executor/file_ops/read.rs` → `0`, and all four gates exit 0 (lib 4977 passed / 0 failed; doc_truth 14; hygiene 16). Phase doc status left at `in-progress` per the contract; no `(complete)` entry written.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Checking daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 22.00s


TEST
tp_sends_the_bearer_token_from_the_environment ... ok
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

running 5 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 4 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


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
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.98s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 36.52s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (224437): No such process
kill: (-225128): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-cff0f9e5260f922c)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-48c1a192096e7df7)
     Running tests/config_cli.rs (target/debug/deps/config_cli-095a92576ad26f65)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-03e20ff8c05bea01)
     Running tests/hygiene.rs (target/debug/deps/hygiene-a03404aa81ef5dc8)
     Running tests/integration.rs (target/debug/deps/integration-25fdf8b314e603b8)
     Running tests/isolation.rs (target/debug/deps/isolation-bdf61a054ebc6edb)
     Running tests/layering.rs (target/debug/deps/layering-bfceaff733606642)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-cb877fd054c8d19e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-8fc12a3552b72f82)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-ca3fac84c9778c79)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-d1cb637b23d6cd97)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-7380c873c13ca188)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-533b2745b95735d8)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-d250f94a95f2e5b2)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +6 -3
- `README.md` — +7 -5
- `assets/memory/knowledge/config-reference.md` — +1 -0
- `assets/prompts/base.md` — +1 -1
- `docs/dev/milestones/M52-ux/README.md` — +1 -1
- `docs/dev/milestones/M52-ux/phase-08a-role-tools.md` — +27 -1
- `src/ai/tools/args.rs` — +13 -0
- `src/ai/tools/defs.rs` — +56 -0
- `src/ai/tools/dispatch.rs` — +7 -0
- `src/ai/tools/dispatch_summary_tests.rs` — +3 -0
- `src/ai/tools/dispatch_tests.rs` — +12 -6
- `src/ai/tools/schema.rs` — +4 -0
- `src/ai/types/pending.rs` — +16 -0
- `src/ai/types/pending_summary.rs` — +11 -2
- `src/ai/types/pending_wire.rs` — +5 -2
- `src/config/approvals.rs` — +11 -2
- `src/config/seeds.rs` — +7 -0
- `src/daemon/approval/gate.rs` — +6 -1
- `src/daemon/approval/gate_tests.rs` — +46 -0
- `src/daemon/approval/view_tests.rs` — +1 -1
- `src/daemon/executor/dispatch_artifacts.rs` — +12 -1
- `src/daemon/executor/file_ops/mod.rs` — +2 -2
- `src/daemon/executor/file_ops/read.rs` — +0 -12
- `src/daemon/executor/file_ops/read_tests.rs` — +26 -16
- `src/daemon/executor/knowledge/mod.rs` — +1 -0
- `src/daemon/executor/knowledge/roles.rs` — +373 -0
- `src/daemon/executor/knowledge/roles_tests.rs` — +361 -0
- `src/daemon/executor/mutation_events_tests.rs` — +5 -0
- `tests/hygiene_allowlist.txt` — +8 -2

**Commit:** e4c7559a2e5c81f0b20af46fecb14a90ffb618cc

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-22 21:30 (architect takeover of the review findings)

The Opus review bounced on one Design item: `list_roles` was not refused to ghosts. Fixed directly (small, no re-dispatch):
- `list_roles(is_ghost)` refuses a ghost; `dispatch_artifacts.rs` passes `is_ghost`. New test `list_roles_is_refused_to_a_ghost`. Mutation (`if is_ghost && false`) → `test result: FAILED. 0 passed; 1 failed`; restored and confirmed with `cmp`.
- A custom role's line no longer prints a state (`mine — custom (configured): …`); `list_roles_marks_built_in_custom_and_configured` now also checks that a custom line has no state and that only the configured role is marked.
- `approvals_config_ai_role` renamed `configured_role`, returning the running config's `[ai] role`.
- `delete_role` on a built-in with no file says so instead of claiming the file holds the shipped text.
- README: the stray quote in the `read_file` row; the `prompts` gate row after `restart`, matching `GATE_NAMES`. The allowlist reason for `args.rs` sits above its entry.

Gates: fmt, build, clippy and test exit 0 (lib 4978 passed).

### Review verdict — 2026-12-22

- **Verdict:** escalated
- **Bounces:** 1 (Opus review: `list_roles` not refused to ghosts — taken over by the architect)
- **Executor:** GLM-5.3-Flash, review fixes by Claude Code (direct)
- **Scope deviations:** the configured-role check reads `config::current()`; three hygiene allowlist entries grew with reasons (`pending_wire::arguments_value`, `args.rs`, `dispatch_artifacts::dispatch`).
- **Calibration:** a "Refused to ghosts" line on a read-only tool needs its own named test; the executor implemented the refusals that had tests and missed the one that did not.
