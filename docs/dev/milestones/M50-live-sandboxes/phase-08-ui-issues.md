# Phase 08 — ui-issues: the escape-parser residue (#30) and the `update_schedule` panel (#32)

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-16 (facts checked against `c55877ff`)
**Depends on:** none
**Estimated diff:** about +200 lines: a parser moved to its own file with three fixes, one optional wire field, one panel heading, about nine tests
**Tags:** language=rust, kind=fix, size=s

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-16 — review: bounced (bug-08-1 an 8-bit SGR restyles the text before it; bug-08-2 an `allow(unused_imports)` on an unused `apply_sgr` re-export; bug-08-3 the `stream_prompts.rs` allowlist count is 866, the gate measures 811).
- 2026-12-16 — takeover → done: the architect fixed bug-08-1, -2 and -3 directly (51a18794).

## Goal

1. **#30, three text-residue gaps in `parse_ansi_to_spans`.** None of them lets an escape reach the terminal; they leave visible text or lose colour.
   - **An ESC inside an unfinished CSI** is taken as the CSI's final byte. `"\x1b[1\x1b[31mred"` shows `[31mred`, uncoloured. It should drop the unfinished CSI, and the SGR that follows should apply: one span, `red`, in red.
   - **ESC ESC** drops both characters. `"\x1b\x1b[31mred"` shows `[31mred`. It should drop the first ESC and let the second start the SGR: one span, `red`, in red.
   - **The 8-bit CSI `\u{9b}`** is not parsed. `"\u{9b}5m"` shows `5m`. Treat `\u{9b}` exactly as `ESC [`: `"\u{9b}31mred"` gives one red `red` span, and `"\u{9b}5m"` gives no span at all.
2. **#32, the `update_schedule` approval panel.** It reuses `ScheduleWritePrompt`, so today it reads:
   ```
     ⚙ AI wants to schedule: m48-host-job (every 1m)
     Action: script: whereami.sh; sandbox: host → inherit

     ⚙
     Approve? [y/N] ›
   ```
   - **The heading names the change.** `⚙ AI wants to change job m48-host-job: sandbox host → inherit`, followed by its where-it-runs clause when there is one, then `Action: script: whereami.sh` (the job's action, without the change).
   - **No empty `⚙` line above `Approve?`.** `prompt_yes_no_ratatui` commits `"\n  ⚙ {info}\n"` even when `info` is empty. Four callers pass `""` (`prompt_schedule_write_ratatui` and three others in `stream_prompts.rs`). With an empty `info`, nothing is committed. A non-empty `info` is unchanged.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts, and widen only if one proves wrong (log why in the Update Log). **Make your first edit by turn 5.** Edit 1 is the parser move.

## Facts (checked at drafting)

1. **The parser** is `pub fn parse_ansi_to_spans(input: &str) -> Vec<Span<'static>>` and the private `fn apply_sgr(style, seq)`. Both sit at the top of `src/cli/render_ratatui.rs` and end at line 154.
   - `render_ratatui.rs` has **797** production lines, against the 800 cap. So the parser fixes cannot go there.
   - **Move both functions, unchanged**, into a new child file `src/cli/render_ansi.rs`. Declare it in `render_ratatui.rs` with `#[path = "render_ansi.rs"] mod ansi;` and `pub use ansi::parse_ansi_to_spans;`, plus `#[cfg(test)] use ansi::apply_sgr;` if a test still needs it.
   - Callers use `crate::cli::render_ratatui::parse_ansi_to_spans` (`src/cli/markdown/mod.rs`), and that path must keep working.
   - The parser tests in `src/cli/render_ratatui_tests.rs` (`use super::*;`, around line 253) keep compiling.
   - Commit the move by itself first, with every test green, then make the fixes in `render_ansi.rs`.
2. **Where each gap lives** (the loop in `parse_ansi_to_spans`):
   - **The CSI arm.** It reads parameter bytes (`0x20..=0x3f`), then `chars.next()` as the final byte. When the next char is `\x1b`, it must **not** be consumed: drop the unfinished CSI, and let the loop see that ESC next.
   - **The "any other escape" arm** (`Some(_) => { chars.next(); }`). When the next char is `\x1b`, consume nothing; the second ESC starts the next sequence.
   - **The loop's first test** (`if ch != '\x1b'`). Treat `'\u{9b}'` as an ESC whose next char is `[`. The cleanest way is to factor the CSI arm into a helper that both paths call.
3. **The wire.** `Response::ScheduleWritePrompt { id, name, kind, action }` is in `src/ipc.rs`.
   - Add `#[serde(default)] change: Option<String>`. A `#[serde(default)]` field does not bump `PROTOCOL_VERSION` (CLAUDE.md).
   - Every constructor and destructure gains the field: `grep -rn "ScheduleWritePrompt" src`. `schedule_command` sends `change: None`.
4. **The daemon side.** `update_schedule` in `src/daemon/executor/schedule.rs` today builds `action_text = format!("{}; sandbox: {} → {}{}", job.action.describe(), old, new, clause)`. Make it send:
   - `action: job.action.describe()`;
   - `change: Some(format!("sandbox {} → {}{}", job.sandbox.as_str(), new_sandbox.as_str(), clause))`, where `clause` is `sandbox_clause(…).unwrap_or_default()` as today (it starts `"; "`).
5. **The client side.**
   - In `src/cli/commands/stream_prompts.rs`, add a pure `fn schedule_write_heading(name, kind, action, change: Option<&str>) -> String` that `prompt_schedule_write_ratatui` commits:
     - with `None`: today's text, unchanged: `"\n  ⚙ AI wants to schedule: {name} ({kind})\n  Action: {action}\n"`;
     - with `Some(c)`: `"\n  ⚙ AI wants to change job {name}: {c}\n  Action: {action}\n"`.

     Thread `change` through from `stream_ask.rs`'s match arm.
   - `prompt_yes_no_ratatui` commits its `⚙` line only when `info` is not empty.
6. **Caps.** `stream_prompts.rs` has 790 production lines. If the heading pushes it over 800, add `file src/cli/commands/stream_prompts.rs <N>` to `tests/hygiene_allowlist.txt`, with a comment line giving the reason (`# M50 08: the update_schedule panel heading`). `schedule.rs` has 677.
7. **Existing tests that change on purpose.** `update_schedule`'s panel test in `schedule.rs` (around line 1714, `action.contains("inherit") && action.contains("host")`) now reads `change`. Rewrite it to `assert_eq!` the whole `action` and the whole `change`. Derive the job's action text from the test's own job.
8. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.

## Calibration: assert whole values

Four M50 UI phases in a row bounced on assertion shape. Every new test compares whole values with `assert_eq!`:
- the whole `Vec<Span>` the parser returns, e.g. `vec![Span::styled("red", Style::default().fg(Color::Red))]`;
- the whole heading string;
- the whole `action` and `change` strings.

Do not use `contains` or `starts_with`, `<=` bounds, or `assert!(a && b)`.

## Tests (named)

In `src/cli/render_ansi.rs`'s own `#[cfg(test)] mod tests`, under a `// ── #30 residue (M50 08)` line:
1. `an_esc_inside_an_unfinished_csi_starts_a_new_sequence`: `"\x1b[1\x1b[31mred"` gives one red `red` span.
2. `esc_esc_drops_only_the_first`: `"\x1b\x1b[31mred"` gives one red `red` span.
3. `an_8bit_csi_is_parsed_as_esc_bracket`: `"\u{9b}31mred"` gives one red `red` span, and `"\u{9b}5m"` gives `vec![]`.
4. `an_8bit_csi_with_a_non_sgr_final_is_dropped_whole`: `"a\u{9b}2Kb"` gives `vec![Span::raw("a"), Span::raw("b")]`.
9. (bug-08-1) `an_8bit_sgr_after_text_keeps_the_text_unstyled`: `"plain\u{9b}31mred"` gives `vec![Span::raw("plain"), Span::styled("red", Style::default().fg(Color::Red))]`, exactly as `"plain\x1b[31mred"` does.

In `stream_prompts.rs`'s tests:
5. `a_new_job_heading_is_unchanged`: `schedule_write_heading("nightly", "every 1m", "script: check.sh", None)` equals the exact string for today's text.
6. `an_update_heading_names_the_change`: `schedule_write_heading("m48-host-job", "every 1m", "script: whereami.sh", Some("sandbox host → inherit"))` equals `"\n  ⚙ AI wants to change job m48-host-job: sandbox host → inherit\n  Action: script: whereami.sh\n"`.

In `schedule.rs`'s tests:
7. `update_schedule_sends_the_change_apart_from_the_action`. Rewrite or rename the existing panel test (fact 7): `assert_eq!` the whole `action`, and `change == Some(…)`, the whole string.
8. `schedule_command_sends_no_change`: a new-job prompt carries `change: None`.

For the empty-info rule, test a pure helper if you split one out (e.g. `fn yes_no_info(info) -> Option<String>`). Otherwise read the code; the review checks it.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Consume the ESC as the CSI's final byte again → `an_esc_inside_an_unfinished_csi_starts_a_new_sequence` fails.
2. Drop the `\u{9b}` case → `an_8bit_csi_is_parsed_as_esc_bracket` fails.
3. Make `schedule_write_heading` ignore `change` → `an_update_heading_names_the_change` fails.
4. (bug-08-1) Remove the pending-text flush before an 8-bit CSI → `an_8bit_sgr_after_text_keeps_the_text_unstyled` fails.

## Spec

1. **Break down.** Make edit 1 (the move, fact 1) by turn 5 and commit it green, then seed tasks from goals 1 and 2.
2. **Implement.** The three parser fixes, then the wire field, the daemon side, the client heading and the empty-info rule, each with its tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `test -f src/cli/render_ansi.rs && grep -c "pub fn parse_ansi_to_spans" src/cli/render_ansi.rs` prints `1`, and `grep -c "fn parse_ansi_to_spans\|fn apply_sgr" src/cli/render_ratatui.rs` prints `0`.
2. `for t in an_esc_inside_an_unfinished_csi_starts_a_new_sequence esc_esc_drops_only_the_first an_8bit_csi_is_parsed_as_esc_bracket an_8bit_csi_with_a_non_sgr_final_is_dropped_whole; do grep -qE "fn $t\b" src/cli/render_ansi.rs || echo "missing: $t"; done` prints nothing.
3. `for t in a_new_job_heading_is_unchanged an_update_heading_names_the_change; do grep -qE "fn $t\b" src/cli/commands/stream_prompts.rs || echo "missing: $t"; done; for t in update_schedule_sends_the_change_apart_from_the_action schedule_command_sends_no_change; do grep -qE "fn $t\b" src/daemon/executor/schedule.rs || echo "missing: $t"; done` prints nothing.
4. `for f in src/cli/render_ansi.rs; do sed -n '/#30 residue (M50 08)/,$p' $f | grep -cE 'starts_with\(|\.contains\('; done` prints `0`.
5. `grep -c 'change: Option<String>' src/ipc.rs` prints `1`.
6. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
7. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).
8. (bug-08-1) `grep -qE "fn an_8bit_sgr_after_text_keeps_the_text_unstyled\b" src/cli/render_ansi.rs || echo "missing: an_8bit_sgr_after_text_keeps_the_text_unstyled"` prints nothing, and that test passes.
9. (bug-08-2) `grep -c "allow(unused_imports)\|use ansi::apply_sgr" src/cli/render_ratatui.rs` prints `0`, and `grep -c "pub(crate) fn apply_sgr" src/cli/render_ansi.rs` prints `0`.
10. (bug-08-3) `grep -c "^file src/cli/commands/stream_prompts.rs 811$" tests/hygiene_allowlist.txt` prints `1`.

## Out of scope

- Other C1 controls (`\u{9d}` and the rest), and any other escape forms.
- `ScheduleRemovePrompt`.

## Update Log
### Update — 2026-12-16 22:26 (started)

Work has begun: the parser move (edit 1) is first, then the three residue fixes and the `update_schedule` panel.

### Update — 2026-12-16 23:05 (end-to-end verification)

All acceptance criteria run from `bash -c`, once each, against the real artifacts:

```
$ bash -c 'test -f src/cli/render_ansi.rs && grep -c "pub fn parse_ansi_to_spans" src/cli/render_ansi.rs'
1
$ bash -c 'grep -c "fn parse_ansi_to_spans\|fn apply_sgr" src/cli/render_ratatui.rs'
0
$ bash -c 'for t in an_esc_inside_an_unfinished_csi_starts_a_new_sequence esc_esc_drops_only_the_first an_8bit_csi_is_parsed_as_esc_bracket an_8bit_csi_with_a_non_sgr_final_is_dropped_whole; do grep -qE "fn $t\b" src/cli/render_ansi.rs || echo "missing: $t"; done'
(no output)
$ bash -c 'for t in a_new_job_heading_is_unchanged an_update_heading_names_the_change; do grep -qE "fn $t\b" src/cli/commands/stream_prompts.rs || echo "missing: $t"; done; for t in update_schedule_sends_the_change_apart_from_the_action schedule_command_sends_no_change; do grep -qE "fn $t\b" src/daemon/executor/schedule.rs || echo "missing: $t"; done'
(no output)
$ bash -c 'sed -n "/#30 residue (M50 08)/,\$p" src/cli/render_ansi.rs | grep -cE "starts_with\(|\.contains\("'
0
$ grep -c 'change: Option<String>' src/ipc.rs
1
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0          (16 result lines, all `ok.` — 4631 lib tests, integration, hygiene, doc-tests)
$ cargo fmt --all -- --check; echo $?
0
$ cargo build 2>&1 | grep -cE "^warning"; cargo clippy --all-targets --all-features -- -D warnings 2>&1 | grep -cE "^error"
0
0
$ sbx ls --json
[]   (before the full test run)
$ sbx ls --json
[]   (after the full test run)
```

The `update_schedule` test asserts the daemon's real wire frames against its own job: the panel now sends
`action = "script: check.sh"` (the job's own action, no change appended) and
`change = Some("sandbox inherit → host; runs on the host, unsandboxed")`, asserted with whole-value `assert_eq!`.

Mutation checks (each run once against the live parser/heading, then restored):

```
1. Removed the ESC-peek guard in parse_csi (ESC consumed as final byte again):
   test cli::render_ratatui::ansi::tests::an_esc_inside_an_unfinished_csi_starts_a_new_sequence ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4640 filtered out
2. Dropped the \u{9b} introducer arm:
   test cli::render_ratatui::ansi::tests::an_8bit_csi_is_parsed_as_esc_bracket ... FAILED (2 failed with its sibling)
   test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 4639 filtered out
3. Made schedule_write_heading ignore `change`:
   test cli::commands::stream::prompts::schedule_write_heading_tests::an_update_heading_names_the_change ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4640 filtered out
```

All three mutations were reverted (guard restored, `\u{9b}` arm restored, `change` honoured) and the full suite is green again.

### Update — 2026-12-16 23:30 (complete, server-authored)

**Summary:** Phase 08 is complete and committed (`d0c5631e`); the phase doc's status remains `in-progress` for the server's completion tail.

- **Edit 1 (parser move):** `parse_ansi_to_spans` and `apply_sgr` moved unchanged to `src/cli/render_ansi.rs`, declared via `#[path]` in `render_ratatui.rs`; `crate::cli::render_ratatui::parse_ansi_to_spans` still works; committed green first.
- **#30 fixes:** the CSI arm was factored into a `parse_csi` helper; an ESC peeked after the parameters leaves the sequence unfinished and is re-seen by the loop; `ESC ESC` drops only the first ESC; `\u{9b}` is treated exactly as `ESC [`. Four named whole-value tests added in `render_ansi.rs`.
- **#32:** `Response::ScheduleWritePrompt` gained `#[serde(default)] change: Option<String>`; `schedule_command` sends `change: None`; `update_schedule` sends the job's own action plus `change: Some("sandbox {old} → {new}{clause}")`; the client commits a `schedule_write_heading` that names the change; `prompt_yes_no_ratatui` commits the `⚙` line only when `info` is non-empty (via a `yes_no_info` helper). Six named tests added; the old `update_schedule` panel test was rewritten as whole-value `assert_eq!` on both `action` and `change`.
- **End-to-end verification:** all seven acceptance criteria ran once from `bash -c` and pass (pasted in the end-to-end Update Log entry, including `sbx ls --json` → `[]` before and after the full test run, and `cargo test … | grep -vc 'ok\.'` → `0`). All three mutation checks were run once and each named test FAILED, then the mutation was reverted and the full suite is green again.

**Notes for review**

- One real parser adaptation: the pre-existing `Some('\x40'..='\x7e') => {}` arm in the CSI match swallowed non-SGR finals (`2K`), leaving `a`/`b` merged into one span — removing it makes the non-SGR-final residue flush `current_text` as the old inline code did; existing ratatui tests (`non_sgr_csi_keeps_the_current_style`, `other_escapes_are_dropped`, `\x1b[?1049h`) still pass, so behaviour for those cases is unchanged.
- The moved `apply_sgr` is `pub(crate)` and re-exported `#[cfg(test)]` from `render_ratatui.rs` so the pre-existing `apply_sgr_parses_truecolor_foreground` test keeps compiling; it needed `#[allow(unused_imports)]` on that re-export in non-test builds.
- `tests/hygiene_allowlist.txt` gained an entry for `stream_prompts.rs` (866 lines) and raised `src/ipc.rs` (830) / `src/ipc_tests.rs` (2033) with comment lines giving the reason.
- The escape mutation check required two tries because the ESC-peek guard lives *after* the parameter loop, not before it — the first removal targeted the wrong construct and did not flip the test; the second correctly removed the guard and the test failed.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.22s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
ropped ... ok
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
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.47s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (822801): No such process
kill: (-823500): No such process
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

- `docs/dev/milestones/M50-live-sandboxes/README.md` — +1 -1
- `docs/dev/milestones/M50-live-sandboxes/phase-08-ui-issues.md` — +54 -1
- `src/cli/commands/stream_ask.rs` — +12 -3
- `src/cli/commands/stream_prompts.rs` — +51 -5
- `src/cli/program_status_emit_tests.rs` — +1 -0
- `src/cli/render_ansi.rs` — +246 -0
- `src/cli/render_ratatui.rs` — +6 -166
- `src/daemon/executor/schedule.rs` — +48 -16
- `src/ipc.rs` — +6 -2
- `src/ipc_tests.rs` — +16 -14
- `tests/hygiene_allowlist.txt` — +9 -4

**Commit:** d0c5631eb5f98fd18948065394bd4452e4c460d5

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-16 (bounced)

Gates re-run once each at `ddd97379`: `cargo fmt --all -- --check` exit 0; `cargo build` exit 0; `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` 16 `test result:` lines, all `ok.` (lib `4631 passed; 0 failed; 10 ignored`). `sbx ls --json` → `[]` before and after. The real-HOME leak check (`find ~/.daemoneye -newer /tmp/claude-m50-p08-marker …`) printed nothing. The three mutation checks each FAILED their named test (`test result: FAILED. 0 passed; 1 failed` each).

Held: the move commit (`89f952dd`) kept the parser unchanged; the ESC-path fixes; complete non-SGR CSI sequences after ESC (`ESC[2K`, `ESC[?1049h`, `ESC[H`) parse as at the base (the dropped `'\x40'..='\x7e'` arm was a no-op there, since the ESC path flushes first); #32 wire, daemon and client sides; the empty `⚙` line; the `src/ipc.rs` (830) and `src/ipc_tests.rs` (2033) allowlist counts are exact.

Bounced on:
- [bug-08-1](bugs/bug-08-1.md) (major): `"plain\u{9b}31mred"` gives one red `plainred` span — the 8-bit path skips the pending-text flush the ESC path does.
- [bug-08-2](bugs/bug-08-2.md) (minor): `#[allow(unused_imports)]` on an unused `#[cfg(test)]` `apply_sgr` re-export, and `apply_sgr` widened to `pub(crate)`.
- [bug-08-3](bugs/bug-08-3.md) (minor): the `stream_prompts.rs` allowlist entry is 866 (`wc -l`); the gate measures 811.

Acceptance criteria 8–10, test 9 and mutation check 4 carry the outstanding work.

### Review verdict — 2026-12-16 (after takeover)

- **Verdict:** escalated. The executor built the phase in 220 turns. The architect took over the one bounce (three small bugs) directly.
- **Bounces:** 1:
  - [bug-08-1](bugs/bug-08-1.md): an 8-bit SGR restyled the text before it.
  - [bug-08-2](bugs/bug-08-2.md): an `#[allow]` hid an unused re-export.
  - [bug-08-3](bugs/bug-08-3.md): the allowlist count was inflated.
- **Executor:** GLM-5.3-Flash. Claude Opus 5.5 (direct) fixed the bounce in `51a18794`.
- **The fix:** the pending-text flush now runs once, before either path (ESC or `\u{9b}`). So the 8-bit CSI is handled exactly as `ESC [`, as goal 1 asked.
- **Scope deviations:**
  - `color_from_256` moved with `apply_sgr`, which uses it.
  - `#[allow(clippy::too_many_arguments)]` on `prompt_schedule_write_ratatui` follows the file's five existing allows.
  - The allowlist raises for `ipc.rs` (830) and `ipc_tests.rs` (2033) are exact and caused by the new wire field. Accepted.
- **Calibration:**
  - "Treat X exactly as Y" needs a named test that compares the two paths on the same input. The phase's tests checked each path alone, so the missing flush passed. The new test asserts `"plain\u{9b}31mred"` and `"plain\x1b[31mred"` against one expected value.
  - Allowlist counts must be the gate's measured count, not `wc -l`. Next spec: "set it to the count the gate reports when you set it to 1".
- **Takeover evidence:**
  - `cargo fmt --all -- --check` and clippy `-D warnings` are clean.
  - `cargo test` printed 16 `test result:` lines, all `ok.` (lib: `test result: ok. 4632 passed; 0 failed; 10 ignored`).
  - `sbx ls --json` printed `[]` before and after the run.
  - The real-HOME leak check printed nothing.
  - Criteria 8, 9 and 10 printed nothing, `0` and `0`, and `1`.
  - Mutation 4 (no pending-text flush before an 8-bit CSI): `an_8bit_sgr_after_text_keeps_the_text_unstyled` gave `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4641 filtered out`.
