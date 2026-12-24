# Phase 11c: chat-polish

**Milestone:** M52 — UX and quality of life
**Status:** todo
**Depends on:** 11b (done)
**Estimated diff:** ~120 lines
**Tags:** language=rust, kind=fix, size=s

## Goal

Two things phase 11's live close found in the chat (findings 7 and 8):

1. **The bar reads idle during the greeting.** While the greeting turn streams (its spinner is up), the status bar's state part reads `💤 idle`. `run_greeting_turn` (`src/cli/commands/chat_loop.rs`) does not put the bar's `ChatState` into its working state the way an ordinary turn does, and does not return it to idle at the end.
2. **The old tagline.** The chat banner's subtitle is `AGENTIC OPERATOR` (`src/cli/commands/chat.rs`), and the README title is `# DaemonEye: Agentic Operator`. The PE-approved line is "AI agency, on your terms, at scale."

## Design

1. The greeting turn sets the bar's state exactly as an ordinary turn does while it streams (working, with its thinking time), and leaves it idle when it ends, cancelled or failed included. Reuse what an ordinary turn does; do not copy it. The OSC 7501 report follows the same state, as for any turn.
2. The banner subtitle reads `AI AGENCY, ON YOUR TERMS, AT SCALE`, centred as today; on a pane too narrow for it, it is left out rather than wrapped or cut. The README title reads `# DaemonEye: AI agency, on your terms, at scale`.

## Where things are (checked 2026-12-24, so you need not search)

- An ordinary turn starts the bar with `sb.begin_turn(Instant::now())`, called from `echo_user_turn` (`chat_loop.rs`) and `start_auto_turn` (`chat_turn.rs`), and ends it with `sb.end_turn(Instant::now(), reached_daemon)` in `run_chat_turn` (`chat_turn.rs`). `run_greeting_turn` (`chat_loop.rs`) calls neither, and only calls `sb.set_daemon_up`. `begin_turn` and `end_turn` live on `StatusModel` in `src/cli/status_bar.rs`.
- Do not bump `sb.turn` in the greeting: phase 11b made the bar take the daemon's count from `SessionInfo`, and the daemon counts the greeting.
- `banner_lines(chat_width, palette)` (`src/cli/commands/chat.rs`) holds `let subtitle = "AGENTIC OPERATOR";` and centres it with the logo's padding. It has no tests yet: add a `#[cfg(test)]` module in `chat.rs`, or a `chat_tests.rs` child file if `chat.rs` nears its test-line cap.
- Make your first edit within 10 turns: the subtitle line.

## Spec

1. **Break down** — find where an ordinary turn sets and clears the state, and where the banner is centred.
2. **Implement** — both behaviours. Tests (names fixed):
   - `the_greeting_turn_reads_working` — while the greeting runs the bar's state is the working state, and it is idle after.
   - `the_banner_carries_the_tagline` and `a_narrow_banner_leaves_the_tagline_out`.
3. **DoD** — the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence** — a mutation per test and its failing output, then the gate tails, in the Update Log.

## Facts

- Tests that touch `~/.daemoneye` take `crate::test_home()` once per test (it is not re-entrant). `test_home_guard()` only takes the lock and does **not** move HOME: a test using it writes into the real home. Never run the `daemoneye` binary (`cargo run` included) without `HOME=<temp dir>` on the same command line.
- `tests/hygiene.rs` caps production lines at 800 per file and test lines at 2000; run it before you add to a large file. Over a cap → put the new code in a child module, or add an allowlist line with a reason.
- You have 1200 turns (max_turns). Use them efficiently: make your first edit within your first 15 turns, and commit after each step that builds.

**Closed file list:** `src/cli/commands/chat_loop.rs`, `src/cli/commands/chat.rs`, `src/cli/commands/chat_turn.rs` (only to share the state setting), their tests, `README.md` (the title line only), this phase doc.

## Acceptance criteria

- `grep -rn 'AGENTIC OPERATOR\|Agentic Operator' src README.md` prints nothing.
- The three tests exist and pass; each fails with its mutation.
- The four gates pass.

## Update Log

<!-- entries appended below this line -->
