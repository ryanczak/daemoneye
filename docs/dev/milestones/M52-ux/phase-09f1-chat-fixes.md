# Phase 09f1: chat-fixes

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09e
**Estimated diff:** ~350 lines
**Tags:** language=rust, kind=fix, size=m

## Goal

The PE found five chat problems in testing (2026-12-24). This phase fixes them:
1. The running tool's line reads `run_terminal_command 3m12s` in one colour. The PE wants the tool name blood red and the duration white inside blood-red brackets: `run_terminal_command (3m12s)`.
2. With `[sandbox] enabled`, every chat `wait: false` command runs in the chat's sbx sandbox, and nothing in the config turns that off. The PE decided on a new key, `[sandbox] chat_background`. It defaults to `true` (today's behaviour). With `false`, a chat `wait: false` command runs on a plain dedicated shell on the host, as it does when the sandbox is off.
3. `/shells` lists exited shells. It must list only live shells.
4. The background-command lines above the prompt (one per running `wait: false` command) do not update during a turn. The daemon pushes `PresencePush::Counters` on the chat's presence connection, but only the prompt's input wait reads that channel (`chat_loop.rs`). The turn's own loop never does, so a `wait: false` started during a turn shows no line until the turn ends, and a finished one stays up.
5. Each background line gets a `bg: ` prefix, so the user can tell what it is: `bg: s5 cargo build 3m12s`, and `bg: … 2 more running` for the overflow line.

## Design

1. **The running line.** `RunningTool::live_line` (`src/cli/commands/running_tool.rs`) returns a styled `ratatui` `Line<'static>`, not a `String`. It takes the palette. The spans are:
   - the tool name, in `palette.red()` (the DaemonEye blood red);
   - ` (` in the same red;
   - the elapsed time (`status_bar::words::elapsed_str`, as today) in white;
   - `)` in the red.

   The cutting rule stays: the name is cut with `…` so the line fits the width, and the bracketed time is never cut. `draw_spinner_tick` (`stream_ask.rs`) draws the line as it is. This applies to every tool's running line, not only `run_terminal_command`'s.
2. **`[sandbox] chat_background`.** A `bool` on `SandboxConfig` (`src/config/sandbox.rs`), documented in a doc comment. It defaults to `true`.
   - `chat_sandbox::chat_sandbox_enabled` is `enabled && chat_background`. Every caller already goes through it: `dispatch_background.rs` and the completion watcher.
   - The key is **live**: a reload applies it, as `sandbox.script_profile` is applied (`config/handle.rs` and the live-key list in `config/schema.rs`).
   - Regenerate the config reference: `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`, then run that test once more without the variable.
3. **`/shells`.** `render_shell_list` (`src/cli/commands/slash.rs`) leaves out every shell with `exited_unix` set. When nothing is left, it shows the existing empty sentence. The `exited … ago` state text goes, since no exited row remains. The tests that pinned exited rows now assert that those rows are absent.
4. **Background lines during a turn.**
   - Hand the presence receiver to the turn, through `ChatTurnIo` (`chat_turn.rs`) and down to the ask loop in `stream_ask.rs`. The ask loop selects on it beside the stream.
   - While the turn runs, a `Counters` push updates the status model (`sb.set_session_counters`), an `Alerts` push the alerts, and an `Approvals` push the grants, exactly as the prompt does. The next spinner tick redraws, and `draw_spinner_tick` already sets the extra rows from `sb.running`.
   - A `Text` or `Wake` push that arrives during a turn behaves as it does today: it is handled after the turn, at the prompt, in arrival order. Hold such pushes and hand them back. The prompt's input wait must see them before it reads anything new.
   - Make the in-turn handling a pure function over `(&mut StatusModel, PresencePush)` that returns the push when it must be held, so it can be tested without a terminal.
5. **`bg: `.** `background_lines` (`src/cli/background_lines.rs`) starts every line with `bg: `, the overflow line included. The prefix, the shell id and the elapsed time are never cut; only the command is. The width rules and the three-line cap are unchanged.

## Facts

1. `SandboxConfig` **derives `Default`, so a derived `bool` field defaults to `false`.** `chat_background` must be `true` both when the key is absent from a config file (serde) and from `SandboxConfig::default()`. Give the field a serde default function, and write `Default` by hand or otherwise make the struct default `true`. The test below checks both.
2. `PresencePush` is in `src/cli/commands/chat_presence.rs`. The prompt's handling of each push is in `chat_loop.rs` (the `select!` over `pushes.recv()`). Reuse that handling; do not copy it.
3. `palette.red()` is the blood red (`src/cli/palette.rs`). White is `Color::White`.
4. Tests are pure. **Never run the daemoneye binary, `cargo run` included, without `HOME=<a temp dir>` on the same command line.** The real `~/.daemoneye` must not change. Config tests use the crate's test-home guard, as the `script_profile` reload tests in `config/handle.rs` do.
5. Production code is capped at 800 lines per file, and test code at 2000. Run `cargo test --test hygiene` after each step. A file over its cap gets an allowlist line with a reason. Do not touch `src/cli/status_bar_tests.rs`, which is at its cap.

**Closed file list:**
- `src/cli/commands/running_tool.rs`, `stream_ask.rs`, `chat_turn.rs`, `chat_loop.rs`, `chat_presence.rs`, `slash.rs` (and its tests file if it has one);
- `src/cli/background_lines.rs`;
- `src/config/sandbox.rs`, `src/config/handle.rs`, `src/config/schema.rs`, `assets/memory/knowledge/config-reference.md` (blessed, not hand-edited);
- `src/daemon/executor/chat_sandbox.rs`;
- `CLAUDE.md`: the `background_lines.rs` row and the Sandbox section's "Chat `wait: false`" bullet;
- `tests/hygiene_allowlist.txt`, only if the gate says so;
- this phase doc.

Widen the list only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the `bg: ` prefix in `background_lines.rs`, with its test. Edit order:
1. `bg: `;
2. `/shells`;
3. the running line;
4. `chat_background`;
5. the in-turn pushes;
6. CLAUDE.md.

Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log, as output, not prose.

## Test plan

- `background_lines_start_with_bg`: one run gives `bg: s5 cargo build 3m12s`. Five runs give three lines, each starting `bg: `, the last `bg: … 3 more running`. At widths 20 and 40 a long command is cut, and the line still starts `bg: s7 `, ends ` 3m12s` and fits the width. The existing tests change to the new text.
- `shell_list_shows_only_live_shells`: a live shell and two exited shells (one with `exited_unix` in the past, one in the future). Only the live shell's row is listed, and no row contains `exited`. All three exited gives the empty sentence.
- `live_line_colours_the_duration_white_in_red_brackets`: the line's text is `run_terminal_command (3m12s)`. The name span and both bracket spans are `palette.red()`, and the elapsed span is `Color::White`. At a width too narrow for the name, the text ends `(3m12s)`, contains `…`, and fits the width.
- `chat_background_defaults_on`: `SandboxConfig::default().chat_background` is `true`, and a `[sandbox]` table with only `enabled = true` loads with `chat_background` `true`.
- `chat_background_off_keeps_wait_false_on_the_host`: `chat_sandbox_enabled` is `true` for `enabled = true` alone, `false` for `enabled = true` with `chat_background = false`, and `false` for `enabled = false`.
- `chat_background_is_applied_by_reload`: a reload that changes only `sandbox.chat_background` applies it and names it in the report, as the `script_profile` reload test does.
- `a_turn_applies_counters_and_holds_a_wake`: the in-turn function applied to a `Counters` push with one running command sets `sb.running` to it and holds nothing. Applied to a `Wake` and a `Text` push, it changes nothing in the model and holds each one, in order.

## Acceptance criteria

- [ ] `cargo test --lib --bins -- background_lines_start_with_bg shell_list_shows_only_live_shells live_line_colours_the_duration_white_in_red_brackets chat_background_defaults_on chat_background_off_keeps_wait_false_on_the_host chat_background_is_applied_by_reload a_turn_applies_counters_and_holds_a_wake 2>&1 | grep -E 'test result: ok. [1-9]' | awk '{s+=$4} END {print s}'` prints `7`. Run it once.
- [ ] `grep -c 'chat_background' assets/memory/knowledge/config-reference.md` prints a number greater than `0`.
- [ ] All four gates are green: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test`.

## Mutations

Run each one, paste the failing `test result:` line, then restore the file and check it with `git diff --stat`:
1. Drop the `bg: ` prefix from the overflow line only: `background_lines_start_with_bg` fails.
2. Make `chat_sandbox_enabled` return `cfg.enabled` alone: `chat_background_off_keeps_wait_false_on_the_host` fails.
3. Make the in-turn function apply a `Counters` push to nothing: `a_turn_applies_counters_and_holds_a_wake` fails.
4. Draw the elapsed span in the red: `live_line_colours_the_duration_white_in_red_brackets` fails.

## End-to-end verification

The live check (a `wait: false` started mid-turn shows its `bg:` line while a foreground command runs, and the running line's colours) is in phase 11.

## Authorizations

- Changing `live_line`'s return type and its callers.
- Handing the presence receiver into the turn.
- Removing the exited-shell rows and their state text from `/shells`.

## Out of scope

- The sandbox shell label in chat history and in `top` (phase 09f2).
- `list_shells` (the AI tool) and `top`'s shell rows.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-24 00:54 (started)

Work on 09f1 has begun. Breakdown of steps, in the doc's edit order:

1. `bg: ` prefix on `background_lines` (`src/cli/background_lines.rs`), prefix never cut, tests updated.
2. `/shells` shows only live shells (`render_shell_list` in `slash.rs`); exited rows and the `exited … ago` state text go.
3. `RunningTool::live_line` returns a styled `Line<'static>`: red name, red ` (`, white elapsed, red `)`.
4. `[sandbox] chat_background` (`bool`, default `true`, serde default fn, hand-written `Default`), wired through `chat_sandbox_enabled`, live on reload; config reference re-blessed.
5. In-turn presence handling: `ChatTurnIo` carries the presence receiver; the ask loop selects on it; a pure in-turn function applies `Counters`/`Alerts`/`Approvals` to the status model and holds `Text`/`Wake` for the prompt.
6. CLAUDE.md: `background_lines.rs` row and the Sandbox section's "Chat `wait: false`" bullet.
