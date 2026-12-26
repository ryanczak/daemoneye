# Phase 05a — live-close fixes

**Milestone:** M53 — Hand-off
**Status:** done
**Depends on:** 05 (its live session)
**Executor:** Claude Code (direct) — the PE asked for all seven live-close findings fixed before the release (2026-12-26). The fixes cross six files with shared seams, and five of M53's eight executor phases ended in a takeover.
**Tags:** language=rust, kind=fix, size=m

## Goal

Fix the seven findings of phase 05's live session (`phase-05-live-close.md` § Live session):

1. A timed or Ctrl-B hand-off's result carries the command's own output so far: the screen rows after this command's begin marker (all rows when the marker has scrolled off), never the marker wrapper or an earlier command's output.
2. The result names how long the command actually ran (`still running in s0 after 3s` after a Ctrl-B at 3 s), not the hand-off point.
3. The hand-off's `command` event records `status: "handed_off"` with no exit code. The completion event stays the one with the exit code.
4. A handed-off (and a `wait: false`) run's `RunStarted` names the plain session id as a chat turn does, so `top` reads `chat:<8>`. A running run the daemon holds in flight is `live` whatever its log's age, so a quiet background command is not `stale`.
5. The `bg:` line's elapsed counts from the command's start, not the hand-off.
6. A `/stop` completion says the run was stopped and where its output is, without the "may still be running … double-apply" sentence.
7. Ctrl-B inside tmux: when the chat runs under tmux and `prefix` or `prefix2` is `C-b`, the running line's hint reads `ctrl+b ctrl+b background` (tmux's default `send-prefix` binding passes the second press through). The README says so.

## Spec

1. **Implement** — the seven fixes above, each with a unit test that fails without it.
2. **DoD** — `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
3. **Evidence** — the gate tails, and a live re-check of findings 1–6 in the phase 05 harness.

## Acceptance criteria

- [x] Each finding has a test that pins its fix.
- [x] All four gates pass.
- [x] The live re-check shows a hand-off result without marker lines, the real elapsed time after Ctrl-B, `exit -` for the hand-off's `command` row, `chat:<8>` and `live` in `top` WORKING, the `bg:` line's elapsed counting from the start, and a `/stop` completion without the double-apply sentence.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-26 (Claude Code, direct)

- **Fixes:**
  1. `handoff.rs` — `output_since_begin` keeps the screen rows after the last `DE_BEG <nonce>` row (every row when it has scrolled off), and the result says `Its output so far:`.
  2. `handoff.rs` — the elapsed time is counted from the command's run mark (`in_flight_started`), read before the guard clears it.
  3. `dispatch_foreground.rs` — `command_record_status`: a handed-off result (`ShellRunResult.handed_off`, new) logs `status: "handed_off"`, `exit: null`.
  4. `handoff.rs`, `bg_shell.rs` (`run_session`) — a chat's background `RunStarted` names the plain session id. `top.rs` `liveness`: a run the daemon holds is `Live`, whatever its log's age.
  5. `handoff.rs` — the handed-off mark keeps the command's own `started_unix`.
  6. `bg_shell.rs` — `stopped_message` for a `/stop`. Found during the re-check and fixed with it: a stopped run now finishes `Cancelled` (`finished_state`), not `HardFail`, so `top`'s NEEDS YOU does not list it as a failure.
  7. `tmux_client.rs` — `probe_ctrl_b_prefix` (run once at chat start) reads tmux's `prefix` / `prefix2`; `running_tool.rs` shows `ctrl+b ctrl+b background` when either is `C-b`. The README says to press it twice inside tmux.
- **Tests:** `the_handoff_output_starts_after_the_begin_marker` (the live screen), `a_hand_off_request_hands_off_at_once` (elapsed ≤ 2 s, no `DE_`), `a_handed_off_command_keeps_its_start`, `a_handed_off_run_records_no_exit_code`, `a_running_run_the_daemon_does_not_hold_is_dead` and `a_detail_row_uses_the_daemons_in_flight_runs` (a held run is `Live`), `a_stopped_run_is_reported_as_stopped` (message and `Cancelled`), `a_chat_background_run_names_the_plain_session`, `a_ctrl_b_prefix_is_recognised`, `the_hint_names_the_double_press_under_a_ctrl_b_prefix`. `a_command_without_the_full_screen_waits_for_the_point` now accepts 0 s or 1 s, since the start is whole seconds.
- **Gates:** `cargo fmt --all` clean; `cargo build` 0 warnings; clippy clean; `cargo test`: `test result: ok. 5127 passed; 0 failed; 10 ignored`, no FAILED suite. The real `~/.daemoneye` was untouched (no file there newer than the run; `config.toml` 2026-12-24).
- **Live re-check** (phase 05 harness, release build):
  - The hint read `run_terminal_command (0s) · ctrl+b ctrl+b background` (the harness tmux has the default prefix).
  - `long.sh` returned `still running in s0 after 15s; … /stop f0864cc1ba47488f. Its output so far:` followed by `long-step 1`, `long-step 2`, `long-step 3`, with no marker rows. Its `command` events were `handed_off` / `exit: null`, then `completed` / `exit: 0`.
  - Ctrl-B 6 s into `sleep 120` returned `still running in s0 after 6s`, with no output section. The `bg:` line read `12s` a few seconds later.
  - 47 s later, `top --once` WORKING read `a3a7abf87a5548f9 · chat:c6f45488 · 47s`, with no `stale` and no doubled prefix.
  - `/stop` gave `was stopped with /stop before it finished.` and `Its output so far is in shell s0's log (read_shell).`
  - After the `Cancelled` fix, a second stopped run's log ends `{"Cancelled":{"stage":"stopped with /stop","turns":0}}` under `{"Chat":{"session":"fd9ef3662344ca64"}}`, and it is absent from NEEDS YOU. Only the two runs stopped under the old binary remain listed there.
- **Not checked live:** the double press from a real terminal inside tmux (PE check).

### Review verdict — 2026-12-26

- **Verdict:** escalated
- **Bounces:** none (taken directly at the PE's request to fix all seven before the release)
- **Executor:** Claude Code (direct)
- **Scope deviations:** a stopped run's state (`Cancelled`, not `HardFail`), found by the re-check, was fixed with finding 6
- **Calibration:** a live close's re-check turns up what the first pass hid behind a bigger finding. Here a stopped run read as a failure once its doubled prefix was gone.
