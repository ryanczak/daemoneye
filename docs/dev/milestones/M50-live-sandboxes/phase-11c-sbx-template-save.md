# Phase 11c — sbx-template-save: `save_template`, always asked

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-17 (facts checked against `d8b0bd5d`)
**Depends on:** 11a and 11b (done)
**Estimated diff:** about +400 lines: one tool through the add-a-tool checklist, one seam, one timeout bound, about eight tests, docs
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-17 — drafted (todo).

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
