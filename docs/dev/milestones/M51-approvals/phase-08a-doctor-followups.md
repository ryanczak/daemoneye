# Phase 08a — doctor-followups: the doctor approvals row, and two fixes to the 07d diff view

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** phases 03 (`[approvals]` config) and 07d (`src/cli/diff.rs`)
**Estimated diff:** about +250 lines, most of them tests.
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-19 — drafted (todo).

## Goal

1. **`daemoneye doctor` gets an `approvals` row**, in a new `src/cli/doctor_approvals.rs` (the same pattern as `doctor_skills.rs`). It is the last row, after `sudo scripts`. A pure `approvals_check(cfg: &crate::config::ApprovalsConfig) -> Check` reads `[approvals]`; `gather()` fills a new `DoctorInputs.approvals` from the loaded config, and `inputs_base()` uses the default.
   - **WARN** while `yolo = true`. Detail: `yolo = true — every chat session starts in YOLO (the floor still asks)`. Fix: `set [approvals] yolo = false and turn YOLO on per session with \`daemoneye chat --yolo\` or /approvals yolo on`.
   - **OK** otherwise. Detail: `commands <mode>; allow: <gates>; deny: <gates>`. `<mode>` is `commands`'s mode (`safe`, `ask`, `allow` or `deny`). The two lists name, comma-separated in `ApprovalsConfig::gates()` order, every **other** gate whose mode is `allow` or `deny`, or read `none`. Under the default config the detail is exactly `commands safe; allow: none; deny: none`.
   - **Never a FAIL.** A bad `[approvals]` is already an Error on the `config` row.
2. **07d follow-up: a content line that starts with `--` or `++`.** `render_unified_text` (`src/cli/diff.rs`) treats any `---` / `+++` line as a file header, so removing a SQL `-- comment` (the diff line `--- comment`) is drawn bold and left out of the count. Only a `---` / `+++` line **before the first `@@` line** is a header. After it, such a line is a removed or added line: red or green, and counted in the summary.
3. **07d follow-up: indentation in the Ctrl+O view.** `open_diff_viewer` (`src/cli/commands/stream_prompts_approval.rs`) builds the viewer text with `trim_start_matches("  ")`. That strips **every** leading pair of spaces, so a context line loses its own indent. Strip the one `INDENT` the row carries (`strip_prefix`) and keep the rest. Move the text-building into a pure `fn viewer_text(view: &DiffView) -> String` so it can be tested.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 5:** create `src/cli/doctor_approvals.rs` with `approvals_check`. Edit order: `doctor_approvals.rs` and its tests → the `doctor.rs` wiring → the `diff.rs` header rule → `viewer_text`. Run `cargo build` after each.

## Facts (checked at drafting against `b93570b1`)

1. **Config API.**
   - `ApprovalsConfig::gates() -> Vec<(&'static str, &GateSetting)>` lists every gate in table order, `commands` included.
   - `GateSetting::mode()` returns an `ApprovalMode` whose `as_str()` gives `ask` / `allow` / `deny` / `safe`.
   - `ApprovalsConfig.yolo: bool`.
   - The type is re-exported from `crate::config`; check `src/config/mod.rs` for the exact path.
2. **Doctor seams.**
   - `Check::ok(name, detail)` and `Check::warn(name, detail, fix)` live in `src/cli/doctor.rs`.
   - `evaluate()` lists the rows in a fixed order, and `doctor_orders_the_checks` pins that order. Add `"approvals"` last there; that is the one change allowed to an existing assertion.
   - `doctor_skills.rs` is declared with `#[path = "doctor_skills.rs"] mod doctor_skills;`. Copy that.
3. **Cap headroom.** `src/cli/doctor.rs` has about 795 production lines (its `mod tests` starts near line 796), and the cap is 800. Keep its additions to the wiring. If `tests/hygiene.rs` still reports it over, add a `tests/hygiene_allowlist.txt` line for it with its count and a one-line reason. That is acceptable; do not squeeze blank lines or comments to fit.
4. **The diff module** is `src/cli/diff.rs`: `render_unified_text`, `added_lines`, `removed_lines` and `diff_row`. Its tests are in its own `mod tests`.
5. **Lint fix.** The hook deletes imports that only tests use. Import test-only items inside `mod tests`.
6. **Timing.** `cargo build` takes about 40 s; the full suite takes about 4 minutes.

## Closed file list

`src/cli/doctor_approvals.rs` (new), `src/cli/doctor.rs`, `src/cli/diff.rs`, `src/cli/commands/stream_prompts_approval.rs`, `tests/hygiene_allowlist.txt` (only per Fact 3), this phase doc, and the M51 README row.

## Tests (named; none exists today)

- `doctor_approvals_warns_while_yolo_is_set`. `yolo = true` gives `Level::Warn`, with `yolo` in the detail and `--yolo` in the fix.
- `doctor_approvals_summarises_the_gates`:
  - the default config gives `Level::Ok` with exactly `commands safe; allow: none; deny: none`;
  - `scripts = "allow"`, `runbooks = "allow"` and `deletes = "deny"` (built in code or parsed from TOML) give exactly `commands safe; allow: scripts, runbooks; deny: deletes`.
- `doctor_approvals_never_fails`. `yolo = true` with `commands = "deny"` is not `Level::Fail`.
- `a_content_line_starting_with_dashes_is_a_removed_line`. The diff `--- a\n+++ a\n@@ -1,2 +1,2 @@\n--- comment\n+++ added\n ctx\n`:
  - the `--- comment` row is red and the `+++ added` row green;
  - the summary row contains `+1 -1`;
  - the first `--- a` row is still bold.
- `the_viewer_keeps_a_context_lines_own_indent`. For a diff whose context line is `     indented` (a space, then four spaces of indent), `viewer_text` holds `     indented` with all five leading spaces.

## Mutation checks (run each once under `timeout 180`; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `approvals_check` ignores `yolo` → `doctor_approvals_warns_while_yolo_is_set` fails.
2. The summary leaves out the `deny` list (always `none`) → `doctor_approvals_summarises_the_gates` fails.
3. The header rule goes back to any `---` / `+++` line → `a_content_line_starting_with_dashes_is_a_removed_line` fails.
4. `viewer_text` goes back to `trim_start_matches` → `the_viewer_keeps_a_context_lines_own_indent` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make the first edit by turn 5, then seed tasks per the edit order.
2. **Implement** the row, the two fixes and the five tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in doctor_approvals_warns_while_yolo_is_set doctor_approvals_summarises_the_gates doctor_approvals_never_fails a_content_line_starting_with_dashes_is_a_removed_line the_viewer_keeps_a_context_lines_own_indent; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'trim_start_matches' src/cli/commands/stream_prompts_approval.rs` prints `0`.
3. `grep -c '"approvals"' src/cli/doctor.rs` prints at least `1`.
4. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- The new file `src/cli/doctor_approvals.rs`.
- A hygiene allowlist line for `src/cli/doctor.rs`, only per Fact 3.
- No new dependency.
- No IPC change.

## Out of scope

- The README, CLAUDE.md, `sre.toml` and `architecture.md` text. That is phase 08b, done by the architect.
- Keeping text typed before Ctrl+O. The reader starts a fresh line after the viewer, as the pre-M51 panel did.

## Update Log

### Update — 2026-12-19 12:15 (started)

Work has begun: `src/cli/doctor_approvals.rs` (the `approvals` row), the
`doctor.rs` wiring, the `diff.rs` header rule, and the `viewer_text` fix in
`stream_prompts_approval.rs`, then the five named tests and the mutation
checks.

### Update — 2026-12-19 12:45 (end-to-end verification)

The five named tests run against the real production functions
(`approvals_check` in `src/cli/doctor_approvals.rs`, `render_unified_text`
in `src/cli/diff.rs`, `viewer_text` in
`src/cli/commands/stream_prompts_approval.rs`); the doctor wiring is pinned
by `doctor_orders_the_checks`, which now ends `..., "sudo scripts",
"approvals"`.

**Mutation checks.** Each mutation was applied to a copy-then-restore cycle
(restore confirmed with `cmp`); each kept, named test FAILED:

1. `approvals_check` ignoring `yolo`:
   `test cli::doctor::doctor_approvals::tests::doctor_approvals_warns_while_yolo_is_set ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4813 filtered out`
2. The summary hard-coding `deny: none`:
   `test cli::doctor::doctor_approvals::tests::doctor_approvals_summarises_the_gates ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4813 filtered out`
3. `diff_row` styling any `---`/`+++` line as a header again:
   `test cli::diff::tests::a_content_line_starting_with_dashes_is_a_removed_line ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4813 filtered out`
4. `viewer_text` back on `trim_start_matches`:
   `test cli::commands::stream::prompts_approval::tests::the_viewer_keeps_a_context_lines_own_indent ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4813 filtered out`

**Acceptance criteria.**

1. The five `grep -rqE "fn $t\b" src` probes printed nothing (all present).
2. `grep -c 'trim_start_matches' src/cli/commands/stream_prompts_approval.rs`
   → `0`.
3. `grep -c '"approvals"' src/cli/doctor.rs` → `1`.
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0` (full
   suite green, one run).

**Gates.** `cargo fmt --all -- --check` clean; `cargo build` finished with
zero warnings; `cargo clippy --all-targets --all-features -- -D warnings`
finished clean; `cargo test` all green (AC 4's count covers it). The hygiene
gate's `file src/cli/doctor.rs 807` allowlist line was added per Fact 3.
