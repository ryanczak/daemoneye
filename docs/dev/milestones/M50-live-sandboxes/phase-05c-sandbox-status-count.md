# Phase 05c — sandbox-status-count: the sandbox count on the chat status bar

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16
**Depends on:** phase 05b (user-owned sandbox shells), phase 05a (`ShellRecord.profile`)
**Estimated diff:** about +200 lines: one counter end to end (daemon count, wire field, presence push, model, glyph slot in three dialects, word, rank), about eight tests
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-16 — drafted (todo).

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
