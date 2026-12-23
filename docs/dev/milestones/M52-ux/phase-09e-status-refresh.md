# Phase 09e: status-refresh

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09d2
**Estimated diff:** ~600 lines, much of it the old section renderers removed
**Tags:** language=rust, kind=refactor, size=m

## Goal

`daemoneye status` still prints the old boxed sections: RUNTIME, SESSION, EXECUTION, KNOWLEDGE, GHOST SHELLS, AGENTS, TOOLING, WEBHOOKS, REDACTIONS, LIMITS, COST TODAY, MCP and SANDBOX. Each one is a list of lifetime counters, most of them zero. The PE asked for `status` to share `top`'s look, data and code, with the lifetime counters moved under `status --all` (milestone README, the `status` exit criterion). The new `status` shares `top`'s rendering and data, puts problems first, hides zero counters, prints plain text into a pipe, and keeps the lifetime counters under `--all`.

## Design

1. **The command.** `Commands::Status` (`src/main.rs`) gains `--all` (`#[arg(long)] all: bool`), and `run_status(all)` takes it. The daemon-down path is unchanged: the liveness line and the restart-failure record go to stderr, and the command exits 1. `daemoneye sandbox status` is unchanged too, and keeps its own section renderer.
2. **The data.** Use the `Request::Status` report as today. Add `top`'s snapshot, taken the way `top --once` takes it (`take_snapshot` with a fresh `RunCache` and the config's daily cap), and the `Request::ContainerStatus` report as today. The MCP list is already in the status report (`report.mcp`).
3. **The page.** A pure builder in a new `src/cli/status_page.rs` (a child module of `status.rs`) turns one input struct into `Vec<PageRow>`. The struct holds:
   - the report;
   - the snapshot;
   - the sandbox report (optional);
   - `all`;
   - the glyphs, the palette, `now` and the width.

   The builder takes that struct, not eight arguments, and has no `#[allow]`. It reuses `top`'s pieces through `pub(crate)`:
   - `top_page.rs`'s header row, so row 0 is `top`'s header, and its heading, indent and tone helpers. Generalise the heading to take a label, since status has its own headings.
   - `top_screen.rs`'s `needs_you` and `spend` builders, and its slot helpers.

   The sections, in order, each heading bold and each item indented two spaces. A section with nothing to show is left out.
   - **NEEDS YOU.** `top`'s items (alerts, blocked or failed programs, today's failures), then status's own problems:
     - a version or protocol mismatch (`Bad`);
     - each MCP server that is `restarting` or `invalid`, with its detail (`Warn`);
     - the sandbox enabled but not usable (`runtime_ok` false), with its `runtime_detail` (`Warn`).
   - **DAEMON.** `version <ver> · protocol <n>`, `pid <n>`, the socket path (with `~` for HOME, as today), and the webhook endpoint when it is set.
   - **NOW.** The current counts, built as slots and fitted like `top`'s lines: sessions, chats attached, the context (prompt tokens over the window, with its percentage), schedules, runbooks, scripts, active ghosts, connected MCP servers, and the sandbox's running sandboxes. **A zero count is left out.** A section whose counts are all zero is left out.
   - **SPEND.** `top`'s spend items.
   - **With `--all` only:**
     - **LIFETIME**: one line per family. The families are foreground commands, background commands, scheduled commands, ghosts, webhooks, runbooks, scripts, schedules, memories, file edits and compactions. Each line shows the family's nonzero counters (approved, denied, succeeded, failed, created, executed, deleted, recalled, received, rejected, launched, completed). A family whose counters are all zero is left out.
     - **REDACTIONS**: the nonzero counts.
     - **LIMITS**: today's rows.
     - **AGENTS**: each defined agent, active or idle.
     - **COST**: today's total, by provider and by agent, when there is any.
4. **Printing.** Print the rows the way `top --once` prints the page. On a terminal, use the palette's colours and the terminal width. Into a pipe, use plain text: spans joined, no ANSI, through `escape_controls`, at width 100. Make one shared function in `top.rs` or `top_page.rs` that turns rows into the plain text, and use it for both commands. Resolve the glyph set with `top`'s shared function.
5. **Remove the old renderer.** `render_daemon_status` and the four `render_*_sections` functions go, along with `mcp_section`, `query_and_render_sandbox_section`, and the helpers only they use. Their tests go with them. Keep `sandbox_section`, `Section`/`Row` and the colour helpers that `daemoneye sandbox status` still uses, and `fmt_uptime`, which `top`'s header uses.

## Facts

1. Where things are:
   - The old status: `src/cli/status.rs` (`run_status`, `Section`, `sandbox_section`, `fmt_uptime`) and `src/cli/status_sections.rs` (the renderers and `mcp_section`).
   - `top`'s page helpers: `src/cli/commands/top_page.rs`. Its builders: `top_screen.rs`.
   - The `--once` glyph resolution and printing: `run_top` in `top.rs`.
   - `DaemonStatusReport`, `ContainerStatusReport` and `McpServerInfo`: `src/ipc_types.rs`.
2. Layering: `cli` code may use `cli::commands::top`. Status is in the same layer.
3. The main.rs test `matches!(cli.command, Commands::Status)` must become `Commands::Status { .. }`. Add a parse test for `status --all`.
4. Tests are pure: build a `DaemonStatusReport` and a `TopSnapshot` by hand, as the page tests do. `DaemonStatusReport` does not derive `Default`, and `src/ipc_types.rs` is outside the file list. Copy the full constructor that `src/ipc_tests.rs` uses into one test helper. **Never run the daemoneye binary, `cargo run` included, without `HOME=<a temp dir>` on the same command line.** The real `~/.daemoneye` must not change. With a temp HOME no daemon runs, so `status` prints the down line and exits 1. That is the only end-to-end run this phase needs.
5. Production code is capped at 800 lines per file. Run `cargo test --test hygiene` after each step. A file pushed over its cap gets an allowlist line with a reason. Do not touch `src/cli/status_bar_tests.rs`, which is at its cap.

**Closed file list:**
- `src/main.rs`;
- `src/cli/status.rs`, `src/cli/status_sections.rs` (emptied, or deleted with its module line), and the new `src/cli/status_page.rs` and its tests;
- `src/cli/commands/top_page.rs`, `top_screen.rs` and `top.rs` (`pub(crate)` and the shared print function);
- `src/cli/commands/mod.rs` and `src/cli/mod.rs` (re-exports);
- `CLAUDE.md` (a row for `status_page.rs`, and the `status` mentions);
- `tests/hygiene_allowlist.txt`, only if the gate says so;
- this phase doc.

Widen the list only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: `--all` on `Commands::Status`, with the parse test. Edit order:
1. the flag;
2. the page builder with its tests, section by section;
3. printing and `run_status`;
4. removing the old renderer;
5. CLAUDE.md.

Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log, as output, not prose.

## Test plan

- `status_all_parses`: `daemoneye status --all` parses with `all: true`, and `daemoneye status` with `all: false`.
- `status_opens_with_tops_header`: row 0's text is the same as `top`'s header row for the same snapshot.
- `status_puts_problems_first`: a critical alert and a protocol mismatch. The first heading after the header is `NEEDS YOU`, and it holds both. With neither, there is no `NEEDS YOU` heading.
- `status_names_an_unhealthy_mcp_server_and_sandbox`: an `invalid` MCP server and an enabled sandbox with `runtime_ok` false each give a `NEEDS YOU` item naming the server's detail and the runtime detail. A `connected` server gives none.
- `status_hides_zero_counters`: a report with 2 sessions and 0 scripts. The `NOW` line names the sessions and has no `scripts`. A report whose counts are all zero has no `NOW` heading.
- `status_keeps_lifetime_counters_under_all`: a report with runbooks created. Without `all`, there is no `LIFETIME` heading and no `created`. With `all`, there is a `LIFETIME` heading and a line naming the runbooks and their created count. A family whose counters are all zero is absent.
- `status_prints_plain_text_into_a_pipe`: the plain text holds no ESC or BEL byte (including when an alert's name carries one) and starts with `daemoneye`.

## Acceptance criteria

- [ ] `cargo test --lib --bins -- status_all_parses status_opens_with_tops_header status_puts_problems_first status_names_an_unhealthy_mcp_server_and_sandbox status_hides_zero_counters status_keeps_lifetime_counters_under_all status_prints_plain_text_into_a_pipe 2>&1 | grep -E 'test result: ok. [1-9]' | awk '{s+=$4} END {print s}'` prints `7`. (`--lib --bins`: the `harness = false` test binaries ignore filters and would inflate the sum.) Run it once.
- [ ] `cat src/cli/status*.rs | grep -cE 'fn (render_daemon_status|render_header_and_core_sections|render_knowledge_and_ghosts_sections|render_agents_and_tooling_sections|render_limits_and_cost_sections|query_and_render_sandbox_section)\b'` prints `0`.
- [ ] `HOME=$(mktemp -d) target/debug/daemoneye status; echo "exit $?"` prints the daemon-down line and `exit 1`.
- [ ] All four gates are green: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test`.

## Mutations

Run each one, paste the failing `test result:` line, then restore the file and check it with `git diff --stat`:
1. Build the `LIFETIME` section whether or not `all` is set: `status_keeps_lifetime_counters_under_all` fails.
2. Show zero counts in `NOW`: `status_hides_zero_counters` fails.
3. Put `DAEMON` before `NEEDS YOU`: `status_puts_problems_first` fails.

## End-to-end verification

The temp-HOME run above. The live check against a running daemon is in phase 11.

## Authorizations

- Removing the old status section renderers and their tests, as listed above.
- Making the named `top_page.rs` and `top_screen.rs` helpers `pub(crate)`.

## Out of scope

- `daemoneye sandbox status` and `daemoneye doctor`.
- New daemon-side fields in `DaemonStatusReport`. If a fact is not in the report, leave it out and log it.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 14:00 (started)

Work has begun. The breakdown, in the edit order the design gives:

1. `Commands::Status` gains `--all`, `run_status(all)` takes it, and the main.rs parse tests change (`status_subcommand_still_parses` to `Commands::Status { .. }`, plus a `status --all` parse test).
2. The page builder `src/cli/status_page.rs` (a child module of `status.rs`), with its tests, section by section: input struct, `top`'s header, `NEEDS YOU`, `DAEMON`, `NOW`, `SPEND`, then the `--all` sections (`LIFETIME`, `REDACTIONS`, `LIMITS`, `AGENTS`, `COST`).
3. Printing and `run_status`: the shared plain-text print in `top_page.rs`/`top.rs`, glyph resolution through `top`'s shared function, width 100 and no ANSI into a pipe, palette colours and terminal width on a terminal.
4. The old renderer goes: `render_daemon_status`, the four `render_*_sections`, `mcp_section`, `query_and_render_sandbox_section` and their tests, from `src/cli/status.rs` and `status_sections.rs`; `sandbox_section`, `Section`/`Row`, the colour helpers and `fmt_uptime` stay.
5. CLAUDE.md rows for `status_page.rs` and the `status` mentions.

`cargo test --test hygiene` after each step; a commit after each step that builds.
