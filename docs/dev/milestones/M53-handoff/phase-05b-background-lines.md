# M53 phase 05b — background-line display

**Status:** done (taken directly; escalated)
**Executor:** Claude Code (direct), at the PE's request after the live checks passed, 2026-12-26.

## Statement of work

The PE asked for three changes to the chat's background-command lines before the 2.25.0 release:

1. Replace the `bg:` lead with `⛭`.
2. While a turn runs, list the background commands under the spinner row.
3. Name each command by where it runs: `⛭ matt@pinky:s7 <command> <elapsed>` locally, `⛭ matt@bender:s9 …` on a configured host. Cut the command so each line fits one row; the `user@host:sN` label and the elapsed time always show.

## Spec

1. **Label** — `BackgroundRun` gains `where_label` (`#[serde(default)]`, so no protocol bump). `counters_for_session` collects each run's host, sandbox and profile under the registry lock and builds the label through `shell_label_for` after the lock is released (it may read the passwd database and the config). An older daemon's run has no label, and the chat shows its bare shell id.
2. **Mark** — the glyph sets gain `background_line`: `⛭` in emoji and symbols, `bg:` in ascii (a terminal without the glyph keeps a readable lead). `background_lines` takes the mark; the fold line reads `⛭ … N more running`.
3. **Position** — `split_spinner_and_background` moves the rows `split_background` carves below the spinner row in the idle and spinner regions, so the input box keeps its row when a turn starts. The prompt region keeps the lines above its prompt row, next to its box.

## Acceptance

- [x] `⛭ matt@pinky:s5 cargo build 3m12s`; a configured host's run reads its host label; an unlabelled run reads its shell id (`background_lines` tests).
- [x] The command is cut with `…` at narrow widths and CJK; the mark, label and elapsed time survive.
- [x] Under the spinner while a turn runs, with the box on its idle row (`the_background_lines_sit_under_the_spinner`).
- [x] A 2.24.0 frame without `where_label` decodes.
- [x] Four gates.

## Update Log

### 2026-12-26 — done (Claude Code direct)

- **Files:** `src/ipc_types.rs`, `src/daemon/counters.rs`, `src/config/glyphs.rs`, `src/cli/background_lines.rs`, `src/cli/render_ratatui.rs`, the tests in `src/ipc.rs`, `src/cli/commands/chat_presence.rs` and `src/cli/render_ratatui_layout_tests.rs`; `README.md`, `CLAUDE.md` and `docs/architecture.md` wording; four `bg:`-line comments now say "background line".
- **Gates:** `cargo fmt --all` clean; build 0 warnings; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test`: lib `test result: ok. 5129 passed; 0 failed; 10 ignored`, every other suite ok (hygiene included).
- **Live look** (throwaway HOME, GLM-5.3-Flash, 160 columns): a `wait: false` `hostname; sleep 240; echo "sleep done"` with a foreground `sleep 40` read, mid-turn,
  `(○) run_terminal_command (16s) · ctrl+b ctrl+b background` then `⛭ matt@pinky:s0 hostname; sleep 240; echo "sleep done" 18s` on the row under it, then the input box. Idle, the line stayed directly above the box. At 48 columns it read `⛭ matt@pinky:s0 hostname; sleep 240; echo… 1m02s`. A configured-host run was not tried live (the harness has no `[hosts]`); its label is the approval panel's `shell_label_for`. The real `~/.daemoneye` is untouched; the harness is torn down.
