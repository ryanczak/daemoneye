# Phase 11b: top-and-status

**Milestone:** M52 — UX and quality of life
**Status:** todo
**Depends on:** 11a
**Estimated diff:** ~400 lines, about half tests
**Tags:** language=rust, kind=fix, size=m

## Goal

Five things `top` and `status` showed wrong in phase 11's live close (findings 2–6):

1. **Turn numbers disagree.** A chat's own status bar read `turn 4` while its `top` CHATS row read `turn 6` (another session: 4 against 5). The bar counts turns on the client (`chat_loop.rs`, `chat_turn.rs`). The row takes the daemon's `history.turn_count` (`src/daemon/server/top.rs`), which counts more: the greeting turn and other daemon-side turns.
2. **A chat that has exited keeps a live-looking row.** After its client quit, the session still showed in CHATS as `💤 idle`, and the header read `2 chats` while `status` said `1 attached chat`.
3. **`status` shows the webhook address with the webhook off.** `DAEMON` printed `webhook http://127.0.0.1:9393/webhook` with `[webhook] enabled = false` (`handle_status` in `src/daemon/server/handlers.rs` always fills `webhook_url`).
4. **`status --all` calls a finished agent active.** `AGENTS` showed `reviewer  active  Task: …` after that ghost had completed; `active_agents` (`handlers.rs`) is built from ghost sessions still in the store, finished or not.
5. **RECENT shows raw notice fields.** A `notice` record falls through to `generic_summary` (`src/cli/commands/top.rs`) and prints `body= fingerprint=… id=…`; a `ghost_lifecycle` record for a start printed no summary at all.

## Design

1. **One turn number.** The CHATS row shows the number that chat's own bar shows. Find why the two counts differ, and fix it at whichever end is wrong. The daemon's `turn_count` also drives `[limits] max_turns` and auto-naming: do not change what those count; if the row needs a different number, carry it as its own field (`#[serde(default)]`, no protocol bump).
2. **A detached chat reads detached.** A `ChatRow` with `attached: false` draws its state part as the word `detached` (keep the idle glyph; no new glyph slot), and the whole row is `Tone::Dim`. The header's chat count counts attached chats only, and reads `1 chat` / `2 chats`.
3. **The webhook line only when the webhook is on.** `webhook_url` is empty when `[webhook] enabled` is false, so the existing check leaves the line out.
4. **Active means running.** An agent is `active` only while a ghost run of that agent is in flight; a finished run's session does not count.
5. **RECENT reads like the rest.** A `notice` row's summary is its `title` (one line, `escape_controls`ed like every outside text), prefixed with the source when the title does not already say it. A `ghost_lifecycle` row always has a summary: find what the start record carries (where it is written in `src/daemon/webhook/process.rs` / `publish_ghost_event`) and show the runbook and the moment.

Two real records, as the journal holds them (shapes to pin tests on):

```json
{"body":"<output>\nDEADMAN OK: …\n</output>","event":"notice","fingerprint":"1fc0…","id":"1fc0…","labels":{"exit_code":"0","kind":"script","script":"deadman-check.py"},"name":"deadman-watchdog","session":null,"severity":"info","source":"scheduler","source_id":"530c…","status":"event","title":"`deadman-check.py` succeeded (exit 0)","ts":"2026-12-24T00:50:01Z"}
{"body":"This alert fires continuously. …","event":"notice","fingerprint":"4c25…","id":"a58d…","labels":{"kind":"alert","severity":"info"},"name":"Watchdog","session":null,"severity":"info","source":"webhook","source_id":"alertmanager","status":"firing","title":"[Webhook Alert] [FIRING] Watchdog — Watchdog heartbeat - always firing","ts":"2026-12-24T00:51:31Z"}
```

## Spec

1. **Break down** — for each of the five items, name the cause (file and function) in the Update Log before editing.
2. **Implement** — the five behaviours, each with at least one test that fails without the fix. Names fixed:
   - `a_chat_row_shows_the_bars_turn`
   - `a_detached_chat_row_reads_detached_and_dim` and `the_header_counts_attached_chats`
   - `status_leaves_out_a_disabled_webhook`
   - `a_finished_ghost_leaves_its_agent_idle`
   - `a_notice_row_shows_its_title` and `a_ghost_lifecycle_start_row_has_a_summary`
3. **DoD** — the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence** — in the Update Log, one mutation per item and its failing test output, then the gate tails.

## Facts

- Tests that touch `~/.daemoneye` take `crate::test_home()` once per test (it is not re-entrant). `test_home_guard()` only takes the lock and does **not** move HOME: a test using it writes into the real home. Never run the `daemoneye` binary (`cargo run` included) without `HOME=<temp dir>` on the same command line.
- `tests/hygiene.rs` caps production lines at 800 per file and test lines at 2000; run it before you add to a large file. Over a cap → put the new code in a child module, or add an allowlist line with a reason.
- You have 1200 turns (max_turns). Use them efficiently: make your first edit within your first 15 turns, and commit after each step that builds.
- `top`'s rows are drawn by the status bar's own code (`StatusModel::from_chat_row`, `status_bar_line`); change the model, not a copy of the bar.

**Closed file list:** `src/daemon/server/top.rs`, `src/daemon/server/handlers.rs`, `src/ipc_types.rs` (only a new `#[serde(default)]` field), `src/cli/status_from_row.rs`, `src/cli/status_bar.rs` / `src/cli/status_words.rs` (only if the state word needs a variant), `src/cli/commands/top.rs`, `top_page.rs`, `top_screen.rs`, `src/cli/commands/chat_loop.rs` / `chat_turn.rs` (only if the client count is the wrong end), `src/daemon/webhook/process.rs` (only if the start record lacks what the row needs), their test files, this phase doc.

## Acceptance criteria

- The eight tests above exist and pass; each item's mutation fails its test (shown in the Update Log).
- The four gates pass.

## Out of scope

- New sections, new glyph slots, or other RECENT event shapes.

## Update Log

<!-- entries appended below this line -->
