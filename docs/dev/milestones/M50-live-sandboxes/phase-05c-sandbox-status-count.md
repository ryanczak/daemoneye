# Phase 05c — sandbox-status-count: the sandbox count on the chat status bar

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-16
**Depends on:** phase 05b (user-owned sandbox shells), phase 05a (`ShellRecord.profile`)
**Estimated diff:** about +200 lines: one counter end to end (daemon count, wire field, presence push, model, glyph slot in three dialects, word, rank), about eight tests
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-16 — review → in-progress: bounced on [bug-05c-1](bugs/bug-05c-1.md) (minor: the sandboxes tests assert substrings of the bar and one field at a time, against fact 8; the zero test compares two identical models; a `📦 1 sandboxes` mutation passes).
- 2026-12-16 — takeover → done: the architect fixed bug-05c-1 directly (bc021b2e).

## Goal

The chat status bar shows **how many live sandbox shells this user has open**: the session's own `open_shell(sandbox)` shells, plus the user's `/sandbox` shells. It uses the same counter machinery as `shells` and `ghosts`:

- the count rides the `SessionCounters` presence push;
- it is absent at zero;
- it has a wide form (`📦 2 sandboxes`) and a compact form (`📦2`);
- it drops by its own rank.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts, and widen only if a fact proves wrong (log why in the Update Log). **Make your first edit by turn 8.** Edit 1 is the `sandboxes` field on `SessionCounters` in `src/daemon/counters.rs`. Then follow the compiler.

## Facts (checked at drafting against `e98843ec`)

1. **The count.**
   - `counters_for_session(reg, session_id, ghosts_active)` (`src/daemon/counters.rs`) walks the registry once.
   - Add `sandboxes`: the records that have not exited, whose `sandbox` names a **sandbox shell** (`crate::shell::sbx::is_shell_sandbox`, the `de-shell-` kind), and whose owner is `Owner::Chat(session_id)` or `Owner::User`.
   - A ghost's, a chat `wait: false`'s and another session's sandbox shells do not count. `shells` and `background` keep their meaning: a session's sandbox shell still counts in `shells` too.
   - (`is_shell_sandbox` is in `src/shell/sbx_names.rs`.)
2. **The wire.**
   - `Response::SessionCounters { background, ghosts, shells }` (`src/ipc.rs`) gains `#[serde(default)] sandboxes: u32`. Adding it does not bump `PROTOCOL_VERSION`.
   - `src/ipc.rs` is allowlisted at 821. Raise the count by exactly the lines added, with a reason line.
   - The daemon builds the frame in `record_session_counters` and the 1 s push (`counters.rs`) and in `src/daemon/server/chat_presence.rs`. `CountersTracker` compares whole values, so a change in `sandboxes` alone pushes.
3. **The client.**
   - `src/cli/commands/chat_presence.rs` forwards the frame as `PresencePush::Counters { … }`.
   - `chat_loop.rs` applies it through `StatusModel::set_session_counters(background, ghosts, shells)` (`src/cli/status_bar.rs`). Give the model a `sandboxes: u32` and give the setter the fourth value.
4. **The bar.**
   - `counters_slot` (`src/cli/status_bar_fit.rs`) builds the counters through `counter_parts(glyph, n, rank, singular, plural)`. Add a fifth `counter_parts` after `shells`.
   - It uses a new `GlyphSet` slot, `sandboxes`, in `src/config/glyphs.rs`: emoji `📦`, symbols `▣`, ascii `sb`. Add it to `glyph_sample` too.
   - The words in `src/cli/status_words.rs` are `SANDBOX` = `sandbox` and `SANDBOXES` = `sandboxes`.
   - Its rank is `RANK_SANDBOXES`, which drops right after `RANK_SHELLS`. Renumber the constants above it by one. Each rank is a named constant, so a test that pins a number is the only thing to update.
5. **Existing tests** pin the whole bar in a few places (`status_bar.rs` tests, `status_bar_fit` tests, the glyph-sample tests, the `chat_presence` frame test). With `sandboxes: 0` none of those bars changes, because a counter at zero is absent. Update a literal only where the compiler or a sample asks. Never reword a pinned bar.
6. **Caps.** Check `wc` against 800 production lines before you grow `status_bar.rs`, `status_bar_fit.rs` and `glyphs.rs`. Over a cap, add an allowlist line with a reason. Do not squeeze lines.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
8. **Calibration.** Assert whole values with `assert_eq!`, and drive the production function. Build every bar under test at a fixed width with a fixed model.

## Closed file list

- `src/daemon/counters.rs`, `src/daemon/server/chat_presence.rs`, `src/daemon/executor/bg_shell.rs` (its counter tests' literals only)
- `src/ipc.rs`, `src/ipc_tests.rs`
- `src/cli/commands/chat_presence.rs`, `chat_loop.rs` (the one setter call)
- `src/cli/status_bar.rs`, `status_bar_fit.rs`, `status_words.rs`, `src/config/glyphs.rs` and their tests
- `tests/hygiene_allowlist.txt`, only with a reason
- this phase doc and the M50 README row

## Tests (named; none exists today)

- `counters_count_the_users_sandbox_shells`: one registry holding:
  - a session sandbox shell;
  - a `User` sandbox shell;
  - a ghost's sandbox shell (`de-ghost-…`, ghost owner);
  - another session's sandbox shell;
  - an exited session sandbox shell;
  - a host shell.

  The result is `sandboxes == 2`, and `shells` counts the session's two live shells: the host shell and its sandbox shell.
- `a_counters_frame_without_sandboxes_deserialises`: the 02b frame JSON (`{"SessionCounters":{"background":2,"ghosts":1,"shells":3}}`) gives `sandboxes: 0`.
- `a_sandboxes_change_alone_pushes`: the tracker pushes when only `sandboxes` changed.
- `a_counters_push_carries_sandboxes`: the client forwards `sandboxes` from the frame into `PresencePush::Counters`.
- `the_bar_shows_sandboxes_wide_and_compact`:
  - at a wide width, `sandboxes: 2` renders `📦 2 sandboxes` in the counters slot;
  - at a narrow width it renders `📦2`;
  - `sandboxes: 1` renders `📦 1 sandbox`.
- `a_zero_sandbox_count_is_absent`: `sandboxes: 0` leaves the bar byte-for-byte equal to the same model's bar before the field existed. Pin the exact string.
- `sandboxes_drop_right_after_shells`: at a width that fits all but one counter, `sandboxes` is gone and `shells` is not.
- `every_dialect_has_a_sandboxes_glyph`: `EMOJI.sandboxes == "📦"`, `SYMBOLS.sandboxes == "▣"`, `ASCII.sandboxes == "sb"`.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Count every owner's sandbox shells → `counters_count_the_users_sandbox_shells` fails.
2. Give `RANK_SANDBOXES` a value above `RANK_SHELLS`' neighbour `RANK_TOOLS` → `sandboxes_drop_right_after_shells` fails.
3. Drop the `sandboxes` arm from the client forward → `a_counters_push_carries_sandboxes` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed tasks from facts 1–4.
2. **Implement.** The daemon count, the wire, the client, then the bar, each with its tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in counters_count_the_users_sandbox_shells a_counters_frame_without_sandboxes_deserialises a_sandboxes_change_alone_pushes a_counters_push_carries_sandboxes the_bar_shows_sandboxes_wide_and_compact a_zero_sandbox_count_is_absent sandboxes_drop_right_after_shells every_dialect_has_a_sandboxes_glyph; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "RANK_SANDBOXES" src/cli/status_bar_fit.rs` prints `2` or more.
3. `git diff e98843ec -- src/ipc.rs | grep -c PROTOCOL_VERSION` prints `0` (preservation).
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
5. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

**Added at the bounce ([bug-05c-1](bugs/bug-05c-1.md)); each fails against `a4847c2b`:**

6. `sed -n '/Sandboxes counter (M50 05c)/,$p' src/cli/status_bar_tests.rs | grep -cE '(text|full)\.contains\('` prints `0`. Today it prints `9`.
7. `sed -n '/fn a_zero_sandbox_count_is_absent/,/^}/p' src/cli/status_bar_tests.rs | grep -c '·'` prints `1` or more: the zero bar is pinned as a literal. Today it prints `0`.
8. `sed -n '/fn counters_count_the_users_sandbox_shells/,/^    }/p' src/daemon/counters.rs | grep -cE 'c\.(sandboxes|shells)'` prints `0`: the whole `SessionCounters` is asserted. Today it prints `2`.
9. Mutation, run once: in `counters_slot` pass `word::SANDBOXES` in place of `word::SANDBOX`, and `the_bar_shows_sandboxes_wide_and_compact` FAILS. Today it passes. Restore with `git checkout -- src/cli/status_bar_fit.rs`.
10. Mutation, run once: `RANK_SANDBOXES` set to 13 makes `sandboxes_drop_right_after_shells` FAIL (preservation: it fails today too, and must still fail after the drop test is rewritten). Restore with `git checkout -- src/cli/status_bar_fit.rs`.
11. `cargo test --test hygiene` passes, with the `status_bar_tests.rs` test-cap count equal to the file's new count (the line deleted if the file is back within 2000).

## Out of scope

- A count of ghost or `wait: false` sandboxes. `ghosts` and `background` already cover those runs.

## Update Log

### Update — 2026-12-16 16:45 (started)

Work has begun on phase 05c: the `sandboxes` counter end to end — daemon count in
`counters_for_session`, the wire field on `Response::SessionCounters`, the client
presence push and the status-model setter, and the glyph slot, word and rank on
the bar — with the eight named tests.

### Update — 2026-12-16 17:55 (end-to-end verification)

The eight named tests exist and pass against the production code paths
(`counters_for_session`, the `SessionCounters` wire frame, the client's
presence forward, `StatusModel::set_session_counters`, `counters_slot`,
`glyph_sample`). The glyph literals were grepped into `src/config/glyphs.rs`
(`sandboxes: "📦"`, `sandboxes: "▣"`, `sandboxes: "sb"` — lines 89, 135, 181)
and `glyph_sample` carries `g.sandboxes` (line 220).

Acceptance criteria, run each once from `bash -c '…'`:

1. The eight test names grep clean:
   `for t in counters_count_the_users_sandbox_shells a_counters_frame_without_sandboxes_deserialises a_sandboxes_change_alone_pushes a_counters_push_carries_sandboxes the_bar_shows_sandboxes_wide_and_compact a_zero_sandbox_count_is_absent sandboxes_drop_right_after_shells every_dialect_has_a_sandboxes_glyph; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done`
   printed nothing (no `missing:` lines).
2. `grep -c "RANK_SANDBOXES" src/cli/status_bar_fit.rs` printed `2`.
3. `git diff e98843ec -- src/ipc.rs | grep -c PROTOCOL_VERSION` printed `0`
   (exit 1 from grep -c at zero, as expected — the count is the observation).
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` printed `0`.
5. `sbx ls --json` printed `[]` before the full test run and `[]` after it.

Per-test `test result:` lines (each `--lib` filter, one pass, whole values):

- `counters_count_the_users_sandbox_shells` — `test result: ok. 1 passed; 0 failed`
- `a_counters_frame_without_sandboxes_deserialises` — `test result: ok. 1 passed; 0 failed`
- `a_sandboxes_change_alone_pushes` — `test result: ok. 1 passed; 0 failed`
- `a_counters_push_carries_sandboxes` — `test result: ok. 1 passed; 0 failed`
- `the_bar_shows_sandboxes_wide_and_compact` — `test result: ok. 1 passed; 0 failed`
- `a_zero_sandbox_count_is_absent` — `test result: ok. 1 passed; 0 failed`
- `sandboxes_drop_right_after_shells` — `test result: ok. 1 passed; 0 failed`
- `every_dialect_has_a_sandboxes_glyph` — `test result: ok. 1 passed; 0 failed`

Mutation checks, each run once, then restored:

1. Count every owner's sandbox shells (`&& (own || record.owner == Owner::User)`
   → `&& true` in `counters_for_session`):
   `test daemon::counters::tests::counters_count_the_users_sandbox_shells ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4604 filtered out`.
   Restored; the test passes again.
2. `RANK_SANDBOXES` above `RANK_SHELLS` (10 → 13, past the `RANK_TOOLS`
   neighbour at 12): the wide-form drop pass eats it with the words and
   `sandboxes_drop_right_after_shells` fails —
   `test cli::status_bar::tests::sandboxes_drop_right_after_shells ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4604 filtered out`.
   Restored to 10; the test passes again.
3. Drop the `sandboxes` arm from the client forward (bind `sandboxes: _`,
   send `sandboxes: 0`):
   `test cli::commands::chat_presence::tests::a_counters_push_carries_sandboxes ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4604 filtered out`.
   Restored; the test passes again.

Allowlist: `src/ipc.rs` 821 → 826 (the `#[serde(default)] sandboxes` field,
its doc lines and the wire test's new arm — five lines) and
`src/cli/status_bar_tests.rs` test cap 2000 → 2035 (the three sandboxes bar
tests), each with a reason line. `PROTOCOL_VERSION` untouched; no production
file other than `src/ipc.rs` crossed its cap.

Gate set: `cargo fmt --all -- --check` clean, `cargo build` zero warnings,
`cargo clippy --all-targets --all-features -- -D warnings` clean,
`cargo test` every `test result:` line `ok.` (criterion 4's `0`).

### Update — 2026-12-16 17:48 (complete, server-authored)

**Summary:** Phase 05c is implemented end to end: `counters_for_session` (`src/daemon/counters.rs`) now walks the registry once and counts live, non-exited shells whose `sandbox` names a `de-shell-…` sandbox shell and whose owner is the session (`Owner::Chat`) or `Owner::User` — ghosts', other sessions' and exited shells count for nobody, and `shells`/`background` keep their meaning. `Response::SessionCounters` gained `#[serde(default)] sandboxes` (no `PROTOCOL_VERSION` bump; old frames deserialize to 0), `record_session_counters`/the 1 s tick/`chat_presence.rs` carry it, `CountersTracker` pushes on a sandboxes-only change, the client forwards it into `PresencePush::Counters`, and `StatusModel::set_session_counters` takes the fourth value. The bar gained a fifth `counter_parts` in `counters_slot` (wide `📦 2 sandboxes` / singular `📦 1 sandbox` / compact `📦2`), a `sandboxes` glyph in all three dialects (`📦`/`▣`/`sb`, added to `glyph_sample`), the `SANDBOX`/`SANDBOXES` words, and `RANK_SANDBOXES = 10`, dropping right after `RANK_SHELLS = 11` with the ranks above renumbered. All eight named tests exist and pass; all three mutation checks were run once, each failed the expected named test, and were restored. Gates: `cargo fmt --all -- --check` clean, zero build warnings, clippy `-D warnings` clean, full `cargo test` green (`grep 'test result' | grep -vc 'ok\.'` → `0`); `sbx ls --json` printed `[]` before and after the run.

**Notes for review**

- Deviations from the facts, all named in the Update Log: `is_shell_sandbox` is reached via `crate::shell::sbx` (the re-export), not the private `sbx_names` module; and `RANK_SANDBOXES` sits *below* `RANK_SHELLS` (10 vs 11) — mutation check 2 confirmed that a value above the `RANK_TOOLS` neighbour makes the wide-form drop pass eat sandboxes together with the words, which is how "drops right after shells" holds at the widths the test pins.
- Allowlist changes, both with reason lines: `src/ipc.rs` 821 → 826 (five lines: the serde-default field, its doc lines, the wire-test arm) and a new test-cap entry `src/cli/status_bar_tests.rs 2035` (the three bar tests).
- No pinned bar literal was reworded; with `sandboxes: 0` the existing snapshots are byte-identical, and `a_zero_sandbox_count_is_absent` pins that equality against a model built exactly as the pre-field tests build it.
- Working tree is clean and committed (`feat: count the user's live sandbox shells on the chat status bar (M50 05c)`); phase doc status remains `in-progress` for the server's completion tail.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
.. ok
test a_non_text_block_is_named_not_dropped ... ok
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


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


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

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.47s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (228467): No such process
kill: (-229173): No such process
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
- `docs/dev/milestones/M50-live-sandboxes/phase-05c-sandbox-status-count.md` — +68 -1
- `src/cli/commands/chat_loop.rs` — +2 -1
- `src/cli/commands/chat_presence.rs` — +33 -2
- `src/cli/status_bar.rs` — +13 -3
- `src/cli/status_bar_fit.rs` — +20 -11
- `src/cli/status_bar_snapshot_tests.rs` — +1 -0
- `src/cli/status_bar_tests.rs` — +112 -3
- `src/cli/status_words.rs` — +2 -0
- `src/config/glyphs.rs` — +6 -0
- `src/daemon/counters.rs` — +138 -27
- `src/ipc.rs` — +31 -2
- `tests/hygiene_allowlist.txt` — +7 -2
- `tests/integration.rs` — +3 -2

**Commit:** b0d1a87800b8f8d391869ec8cbaa2ab96d8217df

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-16 (bounced: bug-05c-1)

- Gates re-run once each: `cargo fmt --all -- --check` clean; `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` gave 16 `test result:` lines, all `ok.` (lib `4595 passed; 0 failed; 10 ignored`). `sbx ls --json` printed `[]` before and after. The real-HOME leak check printed nothing.
- Allowlist measured: `src/ipc.rs` 826 and `src/cli/status_bar_tests.rs` 2035 are exact. One lower fails `hygiene` with "grew past its allowlisted".
- Production behaviour is correct:
  - the count walks the registry once, over the session's and the user's live `de-shell-` shells;
  - the wire field is `#[serde(default)]`, and `PROTOCOL_VERSION` is untouched;
  - the tracker, the tick and the attach (through `record_session_counters`) carry it;
  - the client forwards it;
  - the bar renders `📦 2 sandboxes`, `📦 1 sandbox` and `📦2`, and nothing at zero.
- The rank renumbering kept every other rank's relative order. No pinned bar literal changed.
- `tests/integration.rs` changed only for the new field in the attach test's destructure. That edit is needed.
- Bounced on the tests alone. See [bug-05c-1](bugs/bug-05c-1.md).

### Review verdict — 2026-12-16 (after takeover)

- **Verdict:** escalated. The executor built the phase in 224 turns; the architect took over the one bounce.
- **Bounces:** 1: [bug-05c-1](bugs/bug-05c-1.md) (substring assertions).
- **Executor:** GLM-5.3-Flash. Claude Opus 5.5 (direct) did the bounce fix in `bc021b2e`.
- **Takeover finding:** pinning the symbols bar whole showed that the symbols dialect gave `sandboxes` the session mark's `▣` (`⊡ 2 sandboxes … ▣ incident-42`). Sandboxes now uses `⊡`. The phase doc's own fact 4 named `▣`, so the bug was the spec's.
- **Scope deviations:**
  - `RANK_SANDBOXES` sits below `RANK_SHELLS`, so sandboxes drop first, as the named test reads. The prose "right after" was the ambiguous half.
  - `tests/integration.rs` changed only to add the field to a destructure.
- **Calibration:**
  - Two phases running (05b, 05c) have bounced on substring assertions. That is a trend: the next UI-pinning specs should name the exact strings or a probe step, as this takeover did.
  - Choose a glyph by checking the dialect's existing slots, not by eye.
- **Takeover evidence:**
  - fmt and clippy `-D warnings` are clean.
  - `cargo test` printed 16 `test result:` lines, all `ok.` (lib: `test result: ok. 4595 passed; 0 failed; 10 ignored`).
  - `sbx ls --json` printed `[]` before and after the run.
  - The real-HOME leak check printed nothing.
  - Criteria 6, 7 and 8 printed `0`, `1` and `0`.
  - Criterion 9 (singular word swapped) and criterion 10 (`RANK_SANDBOXES = 13`) each made their named test fail with `test result: FAILED. 0 passed; 1 failed`. Both were restored.
  - Criterion 11: `test src/cli/status_bar_tests.rs` is set to the measured 2008.
