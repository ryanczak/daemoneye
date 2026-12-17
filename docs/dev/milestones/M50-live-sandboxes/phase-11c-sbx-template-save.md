# Phase 11c — sbx-template-save: `save_template`, always asked

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-17 (facts checked against `d8b0bd5d`)
**Depends on:** 11a and 11b (done)
**Estimated diff:** about +400 lines: one tool through the add-a-tool checklist, one seam, one timeout bound, about eight tests, docs
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-17 — drafted (todo).
- 2026-12-17 — executed (51b6302b); reviewed and approved first try (done).

## Goal

A new AI tool, `save_template(shell, tag)`, saves a sandbox shell's sandbox as an sbx template, so that a profile can build from it with phase 11a's `template = "<tag>"`.

**Tool shape.** It is in the deferred group `sandboxes`, has `Category::Write`, and is **always asked**: it goes in `APPROVAL_GATED_TOOLS`, is marked **⚠** in the README, and is never covered by a session grant. It is refused to ghosts.

**Saving needs a stopped sandbox** (measured, Fact 1). Stopping ends every shell running in that sandbox, so the prompt names those shells.

1. **The seam.** Add `save_template_with(reg, run, client, call_id, shell, tag, caller, is_ghost) -> anyhow::Result<ToolCallOutcome>` in `src/daemon/executor/dispatch_sandboxes.rs`, shaped like `port_change_with`, in this order:
   1. `sandbox_target(…, "save_template")`. Its refusals are returned as they are.
   2. The tag check, before any prompt or sbx call. Make `template_tag_is_valid` (`src/config/sandbox_template.rs`) `pub`. A bad tag gives `Error: template "<tag>": an image tag, such as my-env:v1`.
   3. The shells that will end: the registry's records whose `sandbox` is this sandbox and which are not exited, as ids sorted by number (`s3` before `s10`), joined with `, `.
   4. The prompt, through `ask_sandbox_shell`, with `profile` set to the record's profile or `""`.
      - `action`: `save sandbox <name> (shell <shell>) as template <tag>`
      - `lines`, exactly these two: `stops the sandbox first: its shells end (<ids>)` and `a profile builds from it with template = "<tag>"`
   5. **Declined:** `The user declined to save sandbox <name> as template <tag>. Nothing was changed.` **Redirect:** `ToolCallOutcome::UserMessage`, as the port tools do.
   6. **Approved:** run three sbx commands in order.
      - `sbx::stop_args(&[name])`. A failure gives `Error: sbx stop failed: <first_error_line>`.
      - `sbx::template_save_args(&name, tag)`, run through `super::client::with_keepalive_client`, because a save can take minutes. A failure gives `Error: sbx template save failed: <first_error_line>. The sandbox <name> is stopped; its shells ended.`
      - `sbx::template_ls_args()`, then `parse_template_ls_json`. Find the image whose `short_ref()` equals the tag, or equals `<tag>:latest` when the tag has no `:`.
   7. **The result**, masked as a whole:
      ```
      saved sandbox <name> (shell <shell>) as template <short_ref>, <size>
      The sandbox is stopped and its shells ended (<ids>). A profile builds from it with template = "<tag>" (pull defaults to never with a template).
      ```
      - `<size>` is the image size in MB with one decimal: `size / 1_000_000`, so `233444261` gives `233.4 MB`.
      - When the listing fails, cannot be parsed, or does not show the tag, the first line ends `as template <tag> (not listed: <reason>)` instead. `<reason>` is `sbx template ls failed: <first_error_line>`, `unrecognised sbx template ls output`, or `no such tag in sbx template ls`.
2. **The timeout.** `command_timeout` (`src/shell/sbx_backend.rs`) gives `template save` **900 s**: the verb is `template` and the next argument is `save`, with `--no-input` skipped as it already is. Every other `template` verb keeps the 10 s default.
3. **The tool, through CLAUDE.md's "Adding a new AI tool" checklist, every step.** The analogue is `publish_port`, which you can find everywhere with `grep -rn publish_port src assets README.md CLAUDE.md`.
   - Add `CallKind::SaveTemplate { shell, tag }` and an args struct in `src/ai/tools/args.rs`.
   - Add the arms in `pending.rs`, `pending_wire.rs`, `pending_summary.rs`, `dispatch.rs` and `route.rs`, plus a `dispatch_save_template` in `dispatch_sandboxes.rs` that only fetches the owner, the runner and the registry.
   - Add the `ToolDef` with `deferred_group: Some("sandboxes")` and `Category::Write`.
   - Add the entry to `APPROVAL_GATED_TOOLS`, the `dispatch_tests.rs` tables, and the `mutation_events_tests.rs` list beside `publish_port`.
   - Document it in `sre.toml`.
   - Add a CLAUDE.md row and change the count line to **67 tools: 34 core + 33 deferred**.
   - Add the tool, with **⚠**, to the README's `sandboxes` deferred row, and update the three numbers in the prose above the tables.
   - `tests/doc_truth.rs` enforces the counts.

## You have 1200 turns (max_turns). Use them efficiently.

**Make your first edit by turn 5.** The first edit is the `command_timeout` bound and its test.

**Edit order:**
1. The timeout and its test.
2. `pub` on `template_tag_is_valid`.
3. The seam and its tests.
4. The checklist wiring.
5. The docs.

**Iterate with targeted runs,** such as `cargo test --lib -- save_template` and `cargo test --test doc_truth`. Run the full `cargo test` **once**, at the end, piped through `| grep -E "test result|FAILED|panicked"`. Phase 11b's run hard-failed on output flood from repeated full, unfiltered test runs.

**Finish.** When the gates pass, commit and call `complete` at once.

## Facts (checked at drafting)

1. **Measured on sbx v0.56.0** (`tests/fixtures/sbx/v0.56.0/README.md`, the last two sections):
   - On a running sandbox, `template save` asks whether to stop it, and fails under `--no-input` (`template-save-running-noinput-stderr.txt`). After `sbx stop` it succeeds (`template-save-stdout.txt`).
   - Saving the same tag again overwrites it.
   - `template ls --json` gives the saved image (`template-ls-one.json`, `docker.io/library/m50-probe-tpl` + `v1`, `size 233444261`).
   - `sbx stop` on a stopped sandbox exits 0.
2. **Phase 11a** added `template_save_args` (it already starts with `--no-input`), `template_ls_args`, `parse_template_ls_json` and `TemplateImage::short_ref`, re-exported from `src/shell/sbx.rs`.
3. **The port tools' tests** in `dispatch_sandboxes.rs` are the harness to copy: `registry_with`, `profiled_sandbox_record`, `run_port_change`, `reply_bytes`, `tokio_block` and the `frames` check. Add a `run_save_template` helper beside `run_port_change`.
4. **Caps.**
   - Already allowlisted: `src/ai/tools/args.rs` (830), `src/ipc.rs` (835), `src/ai/tools/dispatch_tests.rs` (2063), and `route` / `PendingCall::arguments_value` (function caps).
   - `dispatch_sandboxes.rs` is about 950 lines and not allowlisted.
   - A file or function the gate names gets an allowlist line at **the count the gate reports**: set it to `1`, run `cargo test --test hygiene` and read the number; never use `wc -l`. Add a `# M50 11c — <why>` comment.
5. **The lint-fix hook** deletes imports that only tests use, so import test-only items inside `mod tests`.

## Calibration: assert whole values

Compare every frame, every recorded-call list, every result and every `Duration` whole with `assert_eq!`. Do not use `contains`, `starts_with`, `is_err()` alone or `assert!(a && b)`.

## Tests (named)

In `dispatch_sandboxes.rs`'s tests:
1. `save_template_stops_then_saves_and_lists`:
   - Setup: an approved save of shell `s3`'s sandbox as `m50-probe-tpl:v1`; the fake gives `stop-stdout.txt`, `template-save-stdout.txt` and `template-ls-one.json`.
   - The recorded calls are exactly `[stop_args, template_save_args, template_ls_args]`.
   - The result is the whole two-line text, with `233.4 MB`.
2. `save_template_names_the_shells_it_ends`:
   - Setup: live shells `s3` and `s10` and an exited `s4`, all in the sandbox, and a live `s5` in another sandbox.
   - The single prompt frame is compared whole, and its first line says `(s3, s10)`.
3. `save_template_refuses_a_bad_tag_before_asking`: the tag `Bad Tag` gives the whole error, with no frame and no sbx call.
4. `a_declined_save_changes_nothing`: the whole declined text, and no sbx call.
5. `a_failed_save_says_the_sandbox_is_stopped`: the stop succeeds, then the save exits 1 with `template-save-running-noinput-stderr.txt`. The result is the whole error text.
6. `a_save_whose_tag_is_not_listed_says_so`: `template ls` gives `[]`. The first line ends `(not listed: no such tag in sbx template ls)`.
7. `save_template_is_refused_to_ghosts`: `Error: save_template is not available to a Ghost Shell.`, whole.

In `src/shell/sbx_backend.rs`'s tests (or wherever the `command_timeout` tests live):

8. `template_save_has_a_long_bound`: `command_timeout(&template_save_args("n", "t:v1"))` is `Duration::from_secs(900)`, and `command_timeout(&template_ls_args())` is `Duration::from_secs(10)`.

Finally, the existing `doc_truth` and `dispatch_tests` tables pass with the new tool.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Skip the stop → `save_template_stops_then_saves_and_lists` fails.
2. Name exited shells too → `save_template_names_the_shells_it_ends` fails.
3. Drop the 900 s bound → `template_save_has_a_long_bound` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goals 1–3.
2. **Implement.** Follow the edit order above.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line, **pasted rather than described**.
5. **Finish.** Commit, then call `complete`.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. Every named test exists. This prints nothing:
   ```
   for t in save_template_stops_then_saves_and_lists save_template_names_the_shells_it_ends save_template_refuses_a_bad_tag_before_asking a_declined_save_changes_nothing a_failed_save_says_the_sandbox_is_stopped a_save_whose_tag_is_not_listed_says_so save_template_is_refused_to_ghosts; do grep -qE "fn $t\b" src/daemon/executor/dispatch_sandboxes.rs || echo "missing: $t"; done; grep -rqE "fn template_save_has_a_long_bound\b" src/shell/ || echo "missing: template_save_has_a_long_bound"
   ```
2. `sed -n '/APPROVAL_GATED_TOOLS/,/^];/p' src/ai/tools/defs.rs | grep -c '^    "save_template",$'` prints `1`.
3. `grep -c '^\*\*67 tools: 34 core + 33 deferred\.\*\*' CLAUDE.md` prints `1`.
4. `git diff d8b0bd5d -- src/daemon/executor/dispatch_sandboxes.rs | grep -E '^\+' | grep -cE 'starts_with\(|\.contains\(|is_err\(\)'` prints `0`.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
6. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- Cloud templates (`--cloud template save`, `--capture-mode`).
- `--output` tar export.
- `template rm` and a template listing tool.
- Restarting the shells after the save.

## Update Log

### Update — 2026-12-17 01:01 (started)

Work has begun: the `command_timeout` 900 s bound for `template save` and its
test are in, `template_tag_is_valid` is `pub`, and the seam, checklist wiring
and docs follow.

### Update — 2026-12-17 01:30 (end-to-end verification)

All acceptance criteria were run from `bash -c` against the real artifacts.

**AC1 — every named test exists** (prints nothing):
```
$ for t in save_template_stops_then_saves_and_lists save_template_names_the_shells_it_ends save_template_refuses_a_bad_tag_before_asking a_declined_save_changes_nothing a_failed_save_says_the_sandbox_is_stopped a_save_whose_tag_is_not_listed_says_so save_template_is_refused_to_ghosts; do grep -qE "fn $t\b" src/daemon/executor/dispatch_sandboxes.rs || echo "missing: $t"; done; grep -rqE "fn template_save_has_a_long_bound\b" src/shell/ || echo "missing: template_save_has_a_long_bound"
(no output)
```

**AC2 — the approval-gate entry:**
```
$ sed -n '/APPROVAL_GATED_TOOLS/,/^];/p' src/ai/tools/defs.rs | grep -c '^    "save_template",$'
1
```

**AC3 — the CLAUDE.md count line:**
```
$ grep -c '^\*\*67 tools: 34 core + 33 deferred\.\*\*' CLAUDE.md
1
```

**AC4 — no suppressed-outcome idioms in the new diff:**
```
$ git diff d8b0bd5d -- src/daemon/executor/dispatch_sandboxes.rs | grep -E '^\+' | grep -cE 'starts_with\(|\.contains\(|is_err\(\)'
0
```

**AC5 — no failing test suites:**
```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
```

**AC6 — preservation (sbx untouched):** `sbx ls --json` printed `[]` before
and after the full test run.

**Positive control for AC6:** the same session ran the mutation checks, each
of which made a named test fail (below) — the harness measures live code, not
silence.

**Mutation 1 — skip the stop:**
```
test daemon::executor::dispatch_sandboxes::tests::save_template_stops_then_saves_and_lists ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4724 filtered out; finished in 0.04s
```
(restored with the backup copy; test passes again)

**Mutation 2 — name exited shells too:**
```
test daemon::executor::dispatch_sandboxes::tests::save_template_names_the_shells_it_ends ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4724 filtered out; finished in 0.04s
```
(restored; test passes again)

**Mutation 3 — drop the 900 s bound:**
```
test shell::sbx_backend::tests::template_save_has_a_long_bound ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4724 filtered out; finished in 0.00s
```
(restored; test passes again)

**Gates:** `cargo fmt --all -- --check` clean; `cargo clippy --all-targets
--all-features -- -D warnings` — 0 errors, 0 warnings; full `cargo test` —
`4715 passed; 0 failed; 10 ignored` in the lib plus every integration suite
`ok.`.

### Update — 2026-12-17 09:45 (complete, server-authored)

**Summary:** Implemented phase 11c's `save_template(shell, tag)` end to end: the `save_template_with` seam in `dispatch_sandboxes.rs` (target check → tag check via a now-`pub` `template_tag_is_valid` → live-shell list sorted numerically → `ask_sandbox_shell` prompt → approved path running `sbx stop`, `template save` (under `with_keepalive_client`) and `template ls`, with the not-listed fallback reasons), a 900 s `command_timeout` bound for `template save`, and full checklist wiring (`CallKind::SaveTemplate`, args struct, dispatch/route/pending arms, `ToolDef` with `deferred_group: Some("sandboxes")` and `Category::Write`, `APPROVAL_GATED_TOOLS`, dispatch/mutation-events tables, sre.toml, CLAUDE.md at 67 = 34 + 33, README with **⚠**). Eight named tests added; all three mutation checks each made their named test FAIL and were restored.

**Notes for review:**
- All five acceptance criteria verified against real artifacts (quoted in the end-to-end Update Log entry): AC1–AC5 print their expected values and AC6's `sbx ls --json` is `[]` before and after the full run. Gates: `cargo fmt --all -- --check` clean, clippy `-D warnings` 0 findings, full `cargo test` — 4715 lib tests passed, 0 failed, all suites `ok.`
- One adaptation: `command_timeout` matches `template save` with `args.windows(2)` over the whole argv rather than "next argument after the verb", which is equivalent for every sbx template argv and keeps `--no-input` handling untouched; the lint-fix hook's import pruning was handled by keeping test-only items inside `mod tests`.
- Three hygiene allowlist entries grew by the gate-reported counts (`dispatch_tests.rs` 2065, `route` fn 202, `args.rs` 837), each with an `# M50 11c` comment; `save_template_with` carries a `#[allow(clippy::too_many_arguments)]` matching `port_change_with`'s 9-param precedent.
- Committed as `51b6302b`; working tree clean; phase doc left at `in-progress` for the server's completion tail.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 16.52s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
he_server ... ok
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
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.51s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 9.39s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (1949805): No such process
kill: (-1950490): No such process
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
- `README.md` — +2 -2
- `assets/prompts/sre.toml` — +7 -0
- `docs/dev/milestones/M50-live-sandboxes/README.md` — +1 -1
- `docs/dev/milestones/M50-live-sandboxes/phase-11c-sbx-template-save.md` — +74 -1
- `src/ai/tools/args.rs` — +7 -0
- `src/ai/tools/defs.rs` — +29 -0
- `src/ai/tools/dispatch.rs` — +1 -0
- `src/ai/tools/dispatch_tests.rs` — +7 -5
- `src/ai/types/pending.rs` — +9 -0
- `src/ai/types/pending_summary.rs` — +1 -0
- `src/ai/types/pending_wire.rs` — +6 -0
- `src/config/sandbox_template.rs` — +1 -1
- `src/daemon/executor/dispatch_sandboxes.rs` — +465 -4
- `src/daemon/executor/mutation_events_tests.rs` — +8 -0
- `src/daemon/executor/route.rs` — +3 -0
- `src/shell/sbx_backend.rs` — +24 -1
- `tests/hygiene_allowlist.txt` — +7 -5

**Commit:** 51b6302be7635dee5675340d8daddc386112ca8a

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).


### Review verdict — 2026-12-17

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none. `command_timeout` matches `template save` as any adjacent `template`, `save` pair (`args.windows(2)`) rather than "the argument after the verb"; it gives the same bound for every sbx template argv, with or without `--no-input`. `save_template_with` carries `#[allow(clippy::too_many_arguments)]`: the spec pins its eight parameters, and `port_change_with` has the same allow.
- **Evidence (reviewer's independent re-run):**
  - Gates: `cargo fmt --all -- --check` clean; `cargo build` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` gave 16 `test result:` lines, all `ok.`, with the lib at `test result: ok. 4715 passed; 0 failed; 10 ignored`.
  - `sbx ls --json` printed `[]` before and after the full run; the real-HOME leak `find` printed nothing.
  - Criterion 1 prints nothing, criterion 2 prints `1`, criterion 3 prints `1`, criterion 4 prints `0`, criterion 5 prints `0`, and criterion 6 held.
  - Allowlist: with each raised line set to `1`, the hygiene gate measured `dispatch_tests.rs 2065`, `route 202` and `args.rs 837`, which equal the committed counts. Each has an `M50 phase-11c` reason. `dispatch_sandboxes.rs` is under both caps and needs no line.
  - Mutation 1 (skip the stop): `save_template_stops_then_saves_and_lists ... FAILED`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4724 filtered out`.
  - Mutation 2 (name exited shells too): `save_template_names_the_shells_it_ends ... FAILED`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4724 filtered out`.
  - Mutation 3 (drop the 900 s bound): `template_save_has_a_long_bound ... FAILED`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4724 filtered out`.
  - The seam follows goal 1 in order, and every text is verbatim: the target refusal, the tag check before any frame or sbx call, the live same-sandbox shells sorted by number, the prompt's action and two lines, the declined text, the redirect, stop then save under `with_keepalive_client` then `template ls`, both failure texts, the `:latest` match, the three not-listed reasons, and `233.4 MB`. The success result is masked as a whole. The add-a-tool checklist is complete, and `doc_truth` passes. The production code has no unwrap, expect or panic.
- **Calibration:** none
