# Phase 11c: chat-polish

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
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

### Update — 2026-12-24 20:30 (started)

Work has begun on phase 11c: the greeting turn's status-bar state and the
banner tagline. Breakdown done — `begin_turn`/`end_turn` on `StatusModel`
(`src/cli/status_bar.rs`) are the ordinary-turn seam, and `banner_lines`
(`src/cli/commands/chat.rs`) centres the subtitle.

### Update — 2026-12-24 21:10 (end-to-end verification)

**Grep for the pinned literals:**
- `grep -rn 'AGENTIC OPERATOR\|Agentic Operator' src README.md` → no matches
  (exit 1), as the acceptance criterion requires.
- `grep -n "AI AGENCY" src/cli/commands/chat.rs` →
  `257:const TAGLINE: &str = "AI AGENCY, ON YOUR TERMS, AT SCALE";`
- `grep -n "AI agency" README.md | head -1` →
  `1:# DaemonEye: AI agency, on your terms, at scale`

**Mutation per test and its failing output** (each mutation applied to the
working tree, test run, tree restored; the same file contents were rebuilt and
re-verified green afterwards):

- `the_banner_carries_the_tagline` — mutation: `let subtitle = "";` →
  `thread 'cli::commands::chat::tests::the_banner_carries_the_tagline' panicked
  at src/cli/commands/chat.rs:524:14 … test result: FAILED. 0 passed; 1 failed`
- `a_narrow_banner_leaves_the_tagline_out` — mutation: the narrowness guard
  `if sub_width <= chat_width` replaced with `if true` →
  `thread '…a_narrow_banner_leaves_the_tagline_out' panicked at
  src/cli/commands/chat.rs:542:17: a narrow banner leaves the tagline out:
  "AI AGENCY, ON YOUR TERMS, AT SCALE" … FAILED. 0 passed; 1 failed`
- `the_greeting_turn_reads_working` — mutation: `sb.begin_turn(…)` deleted from
  `greet_turn_bar` →
  `thread '…the_greeting_turn_reads_working' panicked at
  src/cli/commands/chat_loop.rs:900:9: assertion 'left == right' failed: while
  the greeting streams the bar reads working … FAILED. 1 passed; 1 failed`

**Positive control:** the mutations above are it — each test fails loudly when
the production line it pins is broken, so a green run means the line is live.

**Gate tails (final run):**
- `cargo fmt --all` → clean (no output).
- `cargo build` → `Finished `dev` profile [unoptimized + debuginfo] target(s)
  in 0.16s` (zero warnings).
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished `dev`
  profile … in 23.16s`.
- `cargo test` → `total passed: 5249 failed: 0` (18 suites, all `ok`; includes
  `tests/hygiene.rs` line-cap checks).
