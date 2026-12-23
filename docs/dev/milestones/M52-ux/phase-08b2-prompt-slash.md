# Phase 08b2: prompt-slash

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-08b1 (done)
**Estimated diff:** ~400 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

`daemoneye prompts` now lists, shows, creates, edits, deletes and diffs roles (`src/cli/commands/prompts.rs`, on the shared rules in `src/config/roles.rs`). In the chat, `/prompt` (`cmd_prompt` in `src/cli/commands/slash.rs`) only lists the roles and switches to one. This phase gives `/prompt` the same verbs, through the same cores, plus Tab completion for them.

## Design

**What a `/prompt` line means.** A pure `prompt_action(rest) -> PromptAction` decides:
- `""` or `list`: **List**.
- `default` or `none`: **Default**, as today.
- `show <name>`, `create <name>`, `edit <name>`, `delete <name> [--yes]`, `diff [name]`: that verb.
- A verb that needs a name and has none (`show`, `create`, `edit`, `delete`): **Usage**, with a one-line usage note.
- Any other single word: **Switch** to that role, as today. 08b1 made the verbs reserved, so a role cannot be named `show`.

**What each action does.** Every result is drawn in the chat, never printed.
- **List:** a panel from `role_rows` (built-in or custom, shipped or modified, configured). Mark this chat's active role with `●`: `current_prompt`, or the configured role when it is `None`. Keep today's `switch with:` footer, and add `show · create · edit · delete · diff` to it.
- **Show:** a panel titled with the role's name, holding the role's text (`prompts_show`). An unknown name gets a `✗` note.
- **Diff:** `prompts_diff_report`. The diff goes in a panel. A match gets a note; a non-built-in name gets the core's refusal as a note.
- **Create / Edit:** `prompts_create(name, None, editor)` / `prompts_edit(name, editor)`, with the editor command from `$VISUAL` / `$EDITOR` / `vi` (make `editor_command` shareable). The chat hands the terminal to the editor:
  - raw mode off, and the chat's own drawing stopped;
  - the core runs and the editor owns the screen;
  - raw mode back on, then `renderer.reanchor()`, on every path, through a guard dropped at the end like `viewer.rs`'s `AltScreenGuard`.

  The core's text is then a note.
- **Delete:** `delete <name>` without `--yes` does nothing. It commits a note naming what would happen (from `delete_plan`) and the line to confirm with: `/prompt delete <name> --yes`. With `--yes`, it runs `prompts_delete(name, true, configured)`, and the core's text is a note. When the deleted custom role was this chat's `current_prompt`, `current_prompt` returns to `None`, and the note says the chat now uses the configured role.
- **Switch / Default:** unchanged.

**The table and completion** (`src/slash_commands.rs`, `src/cli/completion.rs`).
- `/prompt`'s row gets `args: "[name | action]"`, a `forms` entry for each verb (so `/help /prompt` lists them), and two completion positions.
- Position 1 completes the verbs and the role names.
- Position 2 completes role names only after `show`, `edit`, `delete` and `diff`, and nothing elsewhere. Add this the way `refine` handles `/session`.

## Facts

1. The chat reads keys from its own non-blocking `/dev/tty` description (`AsyncStdin`, `src/cli/input/tty.rs`). fd 0 stays blocking, so an editor run with the inherited stdin works, provided nothing awaits `AsyncStdin` while it runs. Check what else draws to the terminal while the chat sits at its prompt (the status bar, the OSC 7501 emitter), and make sure it is quiet while the editor owns the screen.
2. A terminal handoff cannot be unit tested. Keep `prompt_action`, the panel lines and the `current_prompt` update pure, and test those. The live check runs at milestone close.
3. Tests that touch role files take `crate::test_home()` once each. They never set an environment variable, and never write under the real `~/.daemoneye`.
4. `slash.rs` is 1001 lines. Put the new code in a new child module, `src/cli/commands/slash_prompt.rs`, with `cmd_prompt` moved into it, and its tests in `slash_prompt_tests.rs`.
5. Never run the `daemoneye` binary without `HOME` set to a temporary directory **on the same command line**.

**Closed file list:** `src/cli/commands/slash.rs` (moving `cmd_prompt` out), `src/cli/commands/slash_prompt.rs` and `slash_prompt_tests.rs` (new), `src/cli/commands/chat_loop.rs` (only if the dispatch arm or the terminal handoff needs it), `src/cli/commands/prompts.rs` (visibility only), `src/slash_commands.rs`, `src/cli/completion.rs` and its tests, `src/cli/viewer.rs` (only to share the guard), `README.md` (the chat's `/prompt` usage), this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: create `slash_prompt.rs` with `prompt_action` and its test. Edit order: `prompt_action`, then list/show/diff, delete, create/edit with the handoff, the table row, completion, then docs. Commit after each step that builds.

## Tests (names are fixed)

- `prompt_action_reads_each_verb`: `list`, `show sre`, `create ops`, `edit ops`, `delete ops`, `delete ops --yes`, `diff` and `diff sre` each give their action, with the name and the flag.
- `prompt_action_switches_on_a_role_name`: `sre` → Switch, `default` and `none` → Default, `""` → List.
- `prompt_action_needs_a_name_where_one_is_required`: `show`, `create`, `edit` and `delete` with no name → Usage.
- `the_prompt_list_marks_the_active_role`: the list panel's lines, with `current_prompt` set to a custom role, mark only that one with `●`. With `None`, the configured role is marked.
- `deleting_the_active_role_returns_the_chat_to_the_configured_role`: the `current_prompt` update after a successful delete of the active custom role is `None`. After a delete of another role it is unchanged, and after a refused delete it is unchanged.
- `prompt_completion_offers_verbs_then_role_names`: `/prompt ` offers the verbs and the role names; `/prompt edit ` offers role names; `/prompt sre ` offers nothing.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore it from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. In `prompt_action`, treat `delete <name>` as if `--yes` were given → `prompt_action_reads_each_verb`.
2. Leave `current_prompt` unchanged after deleting the active role → `deleting_the_active_role_returns_the_chat_to_the_configured_role`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the six named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–3 fail today; run each from `bash -c '…'`, once)

1. `for t in prompt_action_reads_each_verb prompt_action_switches_on_a_role_name prompt_action_needs_a_name_where_one_is_required the_prompt_list_marks_the_active_role deleting_the_active_role_returns_the_chat_to_the_configured_role prompt_completion_offers_verbs_then_role_names; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -c "fn cmd_prompt" src/cli/commands/slash.rs src/cli/commands/slash_prompt.rs` prints `src/cli/commands/slash.rs:0` and `src/cli/commands/slash_prompt.rs:1`.
3. `grep -c "/prompt delete <name>" src/slash_commands.rs` prints `1` or more.
4. The four gates exit 0.

## Out of scope

- Any change to `daemoneye prompts`, `list_roles`, `write_role` or `delete_role` behaviour.
- The live check of the editor handoff (phase 11).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 23:40 (started)

Work has begun on phase 08b2 (prompt-slash).

**Task list:**
1. `prompt_action` in new `src/cli/commands/slash_prompt.rs`, with its three named tests.
2. List panel, Show panel, Diff panel.
3. Delete (confirm flow, `--yes`, active-role reset).
4. Create/Edit via editor handoff (raw-mode guard, `$VISUAL`/`$EDITOR`/`vi`).
5. `/prompt` table row (args, forms) in `src/slash_commands.rs`.
6. Tab completion (verbs at position 1, role names at positions 1–2) in `src/cli/completion.rs`.
7. README chat `/prompt` usage.
8. DoD gates + the two mutation checks; end-to-end evidence entry.

### Update — 2026-12-22 23:58 (end-to-end verification)

All gates ran locally against the working tree; each acceptance criterion
was run once, from `bash -c '…'`, and the output below is pasted from
those runs.

**Acceptance criterion 1** — every named test exists:

```
$ for t in prompt_action_reads_each_verb prompt_action_switches_on_a_role_name \
    prompt_action_needs_a_name_where_one_is_required the_prompt_list_marks_the_active_role \
    deleting_the_active_role_returns_the_chat_to_the_configured_role \
    prompt_completion_offers_verbs_then_role_names; do \
    grep -rqE "fn $t\b" src tests || echo "missing: $t"; done; echo "criterion1 exit=$?"
criterion1 exit=0
```

(no `missing:` lines — all six tests are present in
`src/cli/commands/slash_prompt_tests.rs`)

**Acceptance criterion 2** — `cmd_prompt` moved out of `slash.rs`:

```
$ grep -c "fn cmd_prompt" src/cli/commands/slash.rs src/cli/commands/slash_prompt.rs
src/cli/commands/slash.rs:0
src/cli/commands/slash_prompt.rs:1
```

**Acceptance criterion 3** — the confirm line in the table's forms:

```
$ grep -c "/prompt delete <name>" src/slash_commands.rs
1
```

**Acceptance criterion 4** — the four gates:

```
$ cargo fmt --all -- --check; echo fmt=$?; cargo build >/dev/null 2>&1; echo build=$?; \
  cargo clippy --all-targets --all-features -- -D warnings >/dev/null 2>&1; echo clippy=$?; \
  cargo test >/dev/null 2>&1; echo test=$?
fmt=0
build=0
clippy=0
test=0
```

(`cargo test` full run: 4997 lib tests passed, plus every integration
suite `ok`; see the server's command-output capture for the tails.)

**Mutation check 1** — in `prompt_action`, `delete <name>` treated as if
`--yes` were given:

```
$ timeout 300 cargo test --lib prompt_action_reads_each_verb 2>&1 | tail -2
failures:
    cli::commands::slash::prompt_cmd::tests::prompt_action_reads_each_verb

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5006 filtered out; finished in 0.00s
```

(file restored from the copy, `cmp` clean, test green again)

**Mutation check 2** — `current_prompt` left unchanged after deleting the
active role:

```
$ timeout 300 cargo test --lib deleting_the_active_role_returns_the_chat_to_the_configured_role 2>&1 | tail -2
failures:
    cli::commands::slash::prompt_cmd::tests::deleting_the_active_role_returns_the_chat_to_the_configured_role

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5006 filtered out; finished in 0.00s
```

(file restored from the copy, `cmp` clean, test green again)

**Positive control note:** the two mutation runs are the positive
controls for the new tests — each named test fails when the production
line it pins is broken and passes with it restored, so a green run
measures the real code, not silence. The live editor handoff is the
milestone-close check (phase 11) per the phase doc's Facts.

### Update — 2026-12-23 00:45 (gate re-run: one flaky pre-existing test)

The verifier's `cargo test` run failed once on
`daemon::server::ask::helpers::off_runtime_tests::
assemble_off_runtime_matches_the_inline_assembly` — a pre-existing,
known-flaky test outside this phase's scope (same failure recorded in the
M47 phase-02 log, 2026-12-08): the inline and off-runtime assembly paths
each call `format_current_time_line()` (`Local::now()`, second
resolution), and a second boundary between the two calls produced a
one-second skew (`00:39:13` vs `00:39:12`). This phase touches no file
that test reads; its clock is not injected — an adjacent observation for
the phase that owns `ask_helpers.rs`, not fixed here.

Re-verification this session: the test alone passes repeatedly, and
three consecutive full `cargo test --lib` runs are green:

```
test result: ok. 4997 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 211.01s
test result: ok. 4997 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 210.63s
test result: ok. 4997 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 210.97s
```

### Update — 2026-12-23 00:56 (complete, server-authored)

**Summary:** Phase 08b2 (prompt-slash) is implemented and verified. The chat's `/prompt` now runs the same verbs as `daemoneye prompts` through the same cores: a pure `prompt_action` parse (`List`/`Default`/`Show`/`Create`/`Edit`/`Delete{--yes}`/`Diff`/`Usage`/`Switch`) lives in the new `src/cli/commands/slash_prompt.rs` (with `cmd_prompt` moved out of `slash.rs` and its tests in `slash_prompt_tests.rs`); the list panel marks the active role with `●` and adds the `show · create · edit · delete · diff` footer; delete without `--yes` shows the `delete_plan` outcome plus the confirm line, and a deleted active custom role returns the chat to the configured role; create/edit hand the terminal to `$VISUAL`/`$EDITOR`/`vi` under an `AltScreenGuard` that restores raw mode and re-pins the viewport on every exit path; the table row carries `args: "[name | action]"`, all eight forms, and completion (verbs + role names at position 1, role names only after `show`/`edit`/`delete`/`diff` via `refine`, mirroring `/session`); README's `/prompt` row is updated.

**Notes for review:**
- The gate re-run failed once on the pre-existing flaky test `assemble_off_runtime_matches_the_inline_assembly` (one-second `Local::now()` skew between the inline and off-runtime paths — the same known failure recorded in the M47 phase-02 log); this phase touches nothing that test reads. Three consecutive full `cargo test --lib` runs since are green (4997 passed each), and the flakiness is logged as an adjacent observation in the phase Update Log — not fixed, per scope.
- The `/prompt` summary in the table reads "list, show, edit, delete or diff the roles" (create dropped) purely to keep the 78-column `/help` width test green; the forms list all verbs including create.
- The editor handoff itself is untested here per the phase doc's Facts (Facts 2) — it is the milestone-close live check (phase 11). One incidental adaptation: `delete_role` derives "deleted" from `delete_plan` being a `Remove` plus a zero exit, since `prompts_delete`'s text is prose; a refused/`Nothing` delete leaves `current_prompt` untouched.
- End-to-end evidence (all four criteria, both mutation checks with failed-test output, four gates at exit 0) is in the phase doc's `(end-to-end verification)` Update Log entry; phase status left at `in-progress` for the server's completion tail, working tree clean at `ab2f404e`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
or ... ok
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
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.66s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (608684): No such process
kill: (-609471): No such process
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

- `README.md` — +1 -1
- `docs/dev/milestones/M52-ux/README.md` — +1 -1
- `docs/dev/milestones/M52-ux/phase-08b2-prompt-slash.md` — +119 -1
- `src/cli/commands/chat_loop.rs` — +1 -1
- `src/cli/commands/prompts.rs` — +3 -3
- `src/cli/commands/slash.rs` — +4 -45
- `src/cli/commands/slash_prompt.rs` — +260 -0
- `src/cli/commands/slash_prompt_tests.rs` — +160 -0
- `src/cli/completion.rs` — +30 -0
- `src/slash_commands.rs` — +22 -4

**Commit:** 30041ffea37ac791f944f9c6e1342aa4b51fa497

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-22

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (178 turns)
- **Scope deviations:** none. The `/prompt` summary drops "create" to fit the 78-column `/help` test; the forms still list it (logged by the executor).
- **Architect follow-up (review finding, spec gap):** the editor guard now turns bracketed paste and focus reporting back on before `reanchor()`. vim turns both off when it exits, and the spec named only raw mode and the re-pin. `CLAUDE.md` gained the `slash_prompt.rs` row and the `/prompt` completion refinement.
- **Left as nits:** position-2 completion also offers `default`; `diff` on a built-in with no seeded copy draws a panel rather than a note; the show refusal names `daemoneye prompts list`.
- **Phase 11 live check:** the editor handoff (create, edit, paste after the editor exits) and deleting the active custom role. The call site that resets `current_prompt` has no unit test; the pure decision has one.
- **Calibration:** a spec that hands the terminal to another program names every terminal mode the chat set at start (raw mode, bracketed paste, focus reporting), not only raw mode.
