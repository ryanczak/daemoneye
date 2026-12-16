# Phase 05b — sandbox-slash: `/sandbox` lists, opens and attaches

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16
**Depends on:** phase 03b (`open_approved_sandbox_shell_with`), phase 05a (`ShellInfo.sandbox` / `profile`)
**Estimated diff:** about +350 lines: one IPC request, one daemon handler file, one client module, the help line, nine tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).

## Goal

The user gets the sandbox shell the AI already has. **`/sandbox <profile> [agent]`** opens a sandbox shell **owned by the user**, built from that profile and optionally running an sbx built-in agent. It works like `/shell`: it opens, then attaches.

A bare **`/sandbox`** lists the live sandbox shells and the configured profile names.

The user typed the command, so there is no approval panel. That matches `/shell`.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts, and widen only if a fact proves wrong (log why in the Update Log). **Make your first edit by turn 8.** Edit 1 is the `Request::SandboxOpen` variant.

## Facts (checked at drafting against `2ba96855`)

1. **`/shell` is the template.**
   - `shell_command(query)` in `src/cli/commands/chat.rs` parses it.
   - `handle_shell_open_slash` in `chat_loop.rs` sends `Request::ShellOpen { host }`.
   - The daemon's `handle_shell_open` in `src/daemon/server/shells.rs` answers `Response::ShellOpened { id }` or `Response::Error(msg)`, and the client then calls `crate::cli::attach::run_attach(stdin, sigwinch, renderer, &id)`.
   - `request_once` has no timeout, so the ~20 s sandbox create is fine.
2. **The open engine** is `crate::daemon::executor::dispatch_open_shell::open_approved_sandbox_shell_with(sandboxes, shells, owner, cfg, profile, agent, (rows, cols), max_per_owner, spawn)`.
   - It returns `Result<String, String>`. Read its body for what the `Ok` string is.
   - The AI's call passes `|id, sandbox| async move { crate::shell::spawn_sbx_host(id, &sandbox, Some(profile), rows, cols).await }`.
   - Refuse first with `crate::daemon::executor::shell_sandbox::sandbox_shell_refusal(&cfg.sandbox, profile, agent)`, which covers a disabled sandbox, an unknown profile, a cloud profile and an unknown agent.
   - The size defaults are `config::current().shells.rows` / `.cols`, and the cap is `.shells.max_per_owner`.
   - The owner is `crate::shell::Owner::User`, as `/shell` uses.
3. **Caps.**
   - `src/daemon/server/shells.rs` sits at its allowlisted 801. Put the new handler in a **new file**, `src/daemon/server/sandbox_open.rs` (`mod sandbox_open;` in `server/mod.rs`). Make it generic over the spawn closure and `SbxRunner`-free: the sandboxes' own `sbx_runner()` is the seam, set in tests with `SandboxState::set_sbx_runner`. It takes `(tx, sandboxes, shells, profile, agent, spawn)`, not the whole `DaemonState`. The dispatch arm in `server/mod.rs` passes `&state.sandboxes`, `&state.shells` and the production spawn.
   - Put the client side in a **new child module**, `src/cli/commands/slash_sandbox.rs` (declared like `slash_session.rs`). It holds the parser, the pure list render and the open-and-attach function. `chat_loop.rs` gets one dispatch branch next to `/shell`'s.
   - `src/ipc.rs` is allowlisted at 812. A new variant adds a few lines, so raise its count by exactly that, with a reason line.
4. **The wire.** Add `Request::SandboxOpen { profile: String, #[serde(default)] agent: Option<String> }`. A new variant does not bump `PROTOCOL_VERSION`. Its answers are the existing `ShellOpened` and `Error`.
5. **The list.**
   - `render_shell_list` (`slash.rs`, `pub(super)`) renders `ShellInfo` rows; phase 05a added `sandbox:<profile>`.
   - The bare `/sandbox` requests `Request::ShellList`, keeps only rows with `sandbox.is_some()` and renders them with `render_shell_list`.
   - It then adds a line `profiles: <a>, <b>`, sorted, from `crate::config::current().sandbox.profile` keys, or `profiles: none configured`.
   - With no sandbox shells, the first line is `no sandbox shells — /sandbox <profile> [agent] opens one`.
   - It is committed as a `commit_panel("sandbox", …)`, as `/shells` does.
6. **The help.** `HELP_TEXT` (`chat.rs`) gains `  /sandbox   sandbox shells           (/sandbox [profile] [agent]; opens and attaches)` after the `/shell` line.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
8. **Calibration.** Assert whole values with `assert_eq!`. A test drives the production function it names. The daemon tests use the fake runner (`ghost_sandbox::test_support::{fake, push_ready, ok_run, spawn_in_process_host}`), one `crate::test_home()` each, and a profile in a `SandboxConfig` installed the way phase 03b's `dispatch_open_shell` tests install theirs.

## The parse (`sandbox_command(query) -> Option<SandboxCommand>`)

| Input | Parse |
|---|---|
| `/sandbox` | `List` |
| `/sandbox dev` | `Open { profile: "dev", agent: None }` |
| `/sandbox dev claude` | `Open { profile: "dev", agent: Some("claude") }` |
| `/sandbox a b c` | `Usage`: the client commits `  usage: /sandbox [profile] [agent]\n` |
| `/sandboxes`, `/sandboxx`, `sandbox dev` | `None` |

## Closed file list

- `src/ipc.rs` and its tests (`src/ipc_tests.rs`), `src/daemon/server/mod.rs` (the mod line and one arm), the new `src/daemon/server/sandbox_open.rs`
- `src/cli/commands/chat.rs` (`HELP_TEXT` and its test), `chat_loop.rs` (one branch), `slash.rs` (the module declaration), the new `src/cli/commands/slash_sandbox.rs`
- `tests/hygiene_allowlist.txt`, only for the `ipc.rs` count, with a reason
- `README.md` § chat slash commands: one `/sandbox` row, if the README has such a table
- this phase doc and the M50 README row

## Tests (named; none exists today)

- `sandbox_command_parses_list_open_and_agent`: the first three rows of the parse table.
- `sandbox_command_refuses_extra_words_and_other_commands`: the last two rows.
- `the_sandbox_list_shows_only_sandbox_shells`: a host shell and two sandbox shells in; exactly the two rendered rows plus the `profiles:` line out.
- `an_empty_sandbox_list_says_how_to_open_one`: the exact lines, with `profiles: none configured`.
- `a_sandbox_open_round_trips`: `Request::SandboxOpen` with and without `agent` survives serde, and JSON without `agent` gives `None`.
- `a_sandbox_open_refuses_an_unknown_profile_with_no_sbx_call`: the reply is `Response::Error` naming the profile, and the argv is empty.
- `a_sandbox_open_opens_a_user_shell_in_the_profile`: the reply is `Response::ShellOpened { id }`, and the record for `id` has `owner == Owner::User`, a `de-shell-` sandbox and `profile == Some(<p>)`. Tear the sandbox down at the end.
- `a_sandbox_open_refuses_a_cloud_profile`: `Response::Error` with the "sandbox shells run locally" sentence, and no sbx call.
- `help_lists_sandbox`: `HELP_TEXT` holds the exact `/sandbox` line.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Skip `sandbox_shell_refusal` in the handler → `a_sandbox_open_refuses_an_unknown_profile_with_no_sbx_call` fails.
2. Drop the `sandbox.is_some()` filter → `the_sandbox_list_shows_only_sandbox_shells` fails.
3. Open as `Owner::Adopted` → `a_sandbox_open_opens_a_user_shell_in_the_profile` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed tasks from facts 3–6.
2. **Implement.** The wire, then the daemon handler, then the client parse, list and open, then the help, each with its tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in sandbox_command_parses_list_open_and_agent sandbox_command_refuses_extra_words_and_other_commands the_sandbox_list_shows_only_sandbox_shells an_empty_sandbox_list_says_how_to_open_one a_sandbox_open_round_trips a_sandbox_open_refuses_an_unknown_profile_with_no_sbx_call a_sandbox_open_opens_a_user_shell_in_the_profile a_sandbox_open_refuses_a_cloud_profile help_lists_sandbox; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "SandboxOpen" src/ipc.rs` prints `1` or more.
3. `git diff 2ba96855 -- src/ipc.rs | grep -c "PROTOCOL_VERSION"` prints `0` (preservation).
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
5. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- The status-bar sandbox count (phase 05c).
- Keeping a sandbox after its shell closes (phase 11).

## Update Log
### Update — 2026-12-16 15:10 (started)

Flipped the phase's `Status:` to `in-progress` and the M50 README's 05b row
with it. Facts re-checked against the tree: `open_approved_sandbox_shell_with`
and `sandbox_shell_refusal` are where fact 2 says, `render_shell_list` is
`pub(super)` in `slash.rs`, `ipc.rs` is allowlisted at 812, and the ghost
`test_support` fake (`fake`, `push_ready`, `ok_run`,
`spawn_in_process_host`) plus `SandboxState::set_sbx_runner` all exist.
Beginning Edit 1: the `Request::SandboxOpen` variant.
