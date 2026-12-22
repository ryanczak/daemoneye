# Phase 06b: capabilities-block

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-06a (done)
**Estimated diff:** ~300 lines, most of it tests
**Tags:** language=rust, kind=feature, size=s

## Goal

The model does not know what this daemon can do right now (milestone README, Findings, "Tool awareness"). Nothing in its context says whether the sandbox is on, which profiles exist, or which MCP servers are connected. In three of 17 sessions it ran `sbx` by hand, and in one it grepped DaemonEye's source for config keys. PE decision 1 says the prompt states the live capabilities. This phase adds a `[CAPABILITIES]` block beside `[HOSTS]`. It also adds a short note to a command's result when the command runs `sbx` itself or edits `config.toml` by hand.

## Design

**The block.** A new pure function `capabilities_block(config, mcp_servers) -> String` in a new file `src/daemon/capabilities.rs`. It is rendered on every chat turn, first and later, by both `build_first_turn_prompt_in` and `build_subsequent_turn_prompt_in` (`src/daemon/prompt.rs`), next to `{hosts_block}` and before `User:`. It starts with `[CAPABILITIES]` and holds at most two lines:

- **Sandbox**, always present.
  - **On** (`[sandbox] enabled = true`): the profile names, sorted, each with `local` or `cloud` (a profile with a `cloud` table is cloud). It then names the profile `wait: false` chat commands use (`[sandbox] profile`) and the profile scheduled scripts use (`script_profile`), when they are set. It ends with the tools to use: `open_shell` with `sandbox`, `run_sandbox` and `inspect_sandbox`, "not `sbx` in a shell". With more than 12 profiles, list 12 and then `… N more`.
  - **Off**: say it is off, that the sandbox tools refuse while it is off, and that `explain_config_key sandbox.enabled` says how to turn it on.
- **MCP**, present only when `[mcp.servers]` has an entry. Each server by name, sorted, with its state from the supervisor's snapshot.
  - A connected server gives its tool count and its group, `load_tools(["mcp:<name>"])`.
  - A disabled server is left out.
  - Every other state is one word: connecting, invalid, or failed/backoff (use the `McpServerState` variants' meaning; no error text).

Hosts are not repeated: `[HOSTS]` already lists them. The block never names a secret, an env value or a kit argument. It runs no `sbx` command and no probe; it reads only the config and the snapshot. This is the same rule as `format_hosts_context`, which runs on every prompt assembly.

**Plumbing.** `PromptCtx` gets the MCP snapshot as `&[McpServerStatus]`. The ask path takes `state.mcp.snapshot()` before `assemble_ask_prompts_off_runtime` and passes it through; the test-only `PromptCtx` builders pass `&[]`.

**The result note.** A new pure function in a new file `src/daemon/executor/tool_hint.rs`, `tool_hint(cmd) -> Option<&'static str>`. It is appended to a foreground `run_terminal_command`'s result text in `finish_run` (`dispatch_foreground.rs`), next to `with_subshell_note`. The command still runs; this is a note, never a refusal.

- **`sbx` as a command.** The note fires when `sbx` is the command word of any simple command in the line. That includes after `sudo`, `env`, a `VAR=x` assignment, `&&`, `||`, `;` or `|`. The note names the sandbox tools.
  - Must fire: `sbx ls`, `sbx --cloud ls --json`, `sudo sbx rm de-chat-1`, `cd /tmp && sbx exec de-shell-1 ls`, `/usr/local/bin/sbx ls` (path basename).
  - Must NOT fire: `echo sbx`, `grep sbx notes.txt`, `cat ~/sbx.log`, `ls ~/sbx`, `man sbxtool`, `sbxctl status`.
- **A hand edit of the config.** The note fires when the command names DaemonEye's `config.toml` (`.daemoneye/etc/config.toml`, through `~`, `$HOME` or an absolute path) and the M51 `safe` classifier (`crate::daemon::approval::safe::is_safe_command(cmd, &[], &[])`) says it is not read-only. The note names `set_config`, `unset_config` and `find_config_keys`.
  - Must fire: `sed -i 's/a/b/' ~/.daemoneye/etc/config.toml`, `echo x >> $HOME/.daemoneye/etc/config.toml`, `cp new.toml /home/u/.daemoneye/etc/config.toml`.
  - Must NOT fire: `cat ~/.daemoneye/etc/config.toml`, `grep model ~/.daemoneye/etc/config.toml`, `sed -i 's/a/b/' ./config.toml` (not DaemonEye's).
- When both fire, append both notes.

## Facts

1. `[HOSTS]` is built by `hosts_context_block` / `format_hosts_context` in `src/daemon/executor/knowledge/shell.rs`; follow its shape, a pure formatter plus tests that hand-build the input. Its test `prompts_carry_the_hosts_block` in `src/daemon/prompt.rs` is the analogue for the prompt test.
2. `McpServerStatus` and `McpServerState` are in `src/mcp/supervisor.rs`. Tests build `McpServerStatus` values by hand, with no supervisor and no server.
3. `SandboxConfig` (`enabled`, `profile`, `script_profile`) and `SandboxProfile` (`cloud: Option<CloudProfile>`) are in `src/config/sandbox.rs`. Check `Config` for where the chat profile name lives before you assume a field.
4. Shell-word reading already exists. `src/daemon/approval/safe_words.rs` and `src/daemon/utils/sudo.rs` (`command_has_sudo`) split a line into simple commands and read command words through quotes. Reuse one of them if it fits; a new splitter must handle the must-fire and must-not-fire lists above.
5. Never run the `daemoneye` binary (`cargo run` included) without `HOME` set to a temporary directory **on the same command line** (`HOME=$(mktemp -d) cargo run -- …`). An `export HOME` does not carry over between your bash calls, and the binary seeds files into the real `~/.daemoneye`.
6. Each new file is well under the 800-line production cap. `dispatch_foreground.rs` and `prompt.rs` gain only a few lines.

**Closed file list:** `src/daemon/capabilities.rs` (new), `src/daemon/mod.rs` (the `mod` line), `src/daemon/prompt.rs`, `src/daemon/server/ask_helpers.rs`, `src/daemon/server/ask.rs`, `src/daemon/executor/tool_hint.rs` (new), `src/daemon/executor/mod.rs` (the `mod` line), `src/daemon/executor/dispatch_foreground.rs` (`finish_run` only), `CLAUDE.md` (a Key files row for each new file), this phase doc.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: create `tool_hint.rs` with its function and its two tests. It is pure and touches nothing else. Edit order: `tool_hint.rs`, `finish_run`, `capabilities.rs` with its tests, `PromptCtx` and the two builders, the ask path, CLAUDE.md. Commit after each step that builds.

## Tests (names are fixed)

- `a_hand_run_sbx_gets_a_tool_hint` (`tool_hint.rs`): every must-fire `sbx` line gives a note naming `run_sandbox`; every must-not-fire line gives `None`.
- `a_hand_edit_of_the_config_gets_a_tool_hint` (`tool_hint.rs`): every must-fire config line gives a note naming `set_config`; every must-not-fire line gives `None`.
- `capabilities_name_the_sandbox_profiles` (`capabilities.rs`): sandbox on, two profiles, one of them cloud, a chat profile set. The block contains `[CAPABILITIES]`, both names in sorted order, `cloud` and `local`, the chat profile's name and `run_sandbox`.
- `capabilities_say_when_the_sandbox_is_off` (`capabilities.rs`): sandbox off. The block says it is off and names `sandbox.enabled`, and names no profile even when profiles are configured.
- `capabilities_list_the_mcp_servers` (`capabilities.rs`): one connected server with two tools, one connecting, one disabled. The block names the connected one with `2 tools` and `mcp:<name>`, and names the connecting one. The disabled one is absent. With no servers there is no MCP line.
- `prompts_carry_the_capabilities_block` (`prompt.rs`): the first-turn and subsequent-turn prompts both contain `[CAPABILITIES]` before `User:`.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL — a mutation that does not compile is not evidence)

1. Match `sbx` as a substring anywhere in the line → `a_hand_run_sbx_gets_a_tool_hint`.
2. Always print `local` for a profile → `capabilities_name_the_sandbox_profiles`.
3. Drop `{capabilities_block}` from the subsequent-turn `format!` → `prompts_carry_the_capabilities_block`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the six named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the three mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in a_hand_run_sbx_gets_a_tool_hint a_hand_edit_of_the_config_gets_a_tool_hint capabilities_name_the_sandbox_profiles capabilities_say_when_the_sandbox_is_off capabilities_list_the_mcp_servers prompts_carry_the_capabilities_block; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'CAPABILITIES' src/daemon/prompt.rs` prints a number greater than `0`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## End-to-end verification

At review the architect will:
- start the daemon in a throwaway home with a fake recording model, one sandbox profile and one MCP entry, and read the `[CAPABILITIES]` block out of a request body;
- run `sbx version` through `ask` and read the note in the tool result.

## Authorizations

- The new block and the note (PE decision 1). No new dependency. No change to the base prompt text (05c).

## Out of scope

- `list_sandboxes` and the stop/remove tools (07b): the block names only tools that exist today.
- Background (`wait: false`) results, ghost prompts (`build_ghost_prompt`), and any refusal of `sbx` or a config edit.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 06:00 (started)

Task breakdown, in edit order:

1. `src/daemon/executor/tool_hint.rs` (new): `tool_hint(cmd)` pure function, tests `a_hand_run_sbx_gets_a_tool_hint` and `a_hand_edit_of_the_config_gets_a_tool_hint`.
2. `src/daemon/executor/dispatch_foreground.rs`: append the hint in `finish_run` beside `with_subshell_note`.
3. `src/daemon/capabilities.rs` (new): `capabilities_block(config, mcp_servers)` pure function, tests `capabilities_name_the_sandbox_profiles`, `capabilities_say_when_the_sandbox_is_off`, `capabilities_list_the_mcp_servers`.
4. `src/daemon/prompt.rs`: `PromptCtx` gains `&[McpServerStatus]`; both builders render `{capabilities_block}`; test `prompts_carry_the_capabilities_block`.
5. `src/daemon/server/ask_helpers.rs`, `src/daemon/server/ask.rs`: thread `state.mcp.snapshot()` through `assemble_ask_prompts_off_runtime`.
6. `src/daemon/mod.rs`, `src/daemon/executor/mod.rs`: `mod` lines. `CLAUDE.md`: Key files rows.
7. Mutation checks, gates, end-to-end verification entry, commit.

### Escalation — 2026-12-21 (hard fail, architect takeover)

The executor stopped at turn 163 on `NoProgressStall` (100 read-only turns). It left a sound partial tree: `tool_hint.rs` with both tests passing, the `finish_run` hook, and `capabilities.rs` with its three tests. That tree did not compile:
- `crate::mcp::supervisor` is private; the types are re-exported from `crate::mcp`.
- It used a `profile_chat` field that does not exist.

The second is a **spec bug**. The Design said the block names "the profile `wait: false` chat commands use (`[sandbox] profile`)". There is no such key: `[sandbox] profile` is the table of profiles, and a chat sandbox uses `profile_for(cfg, None)`, the default profile. The block now names only `script_profile`, and the test checks that.

The takeover:
- fixed the imports;
- gave the block one `- ` line per item;
- added `mcp_servers` to `PromptCtx` and rendered the block in both builders;
- passed `state.mcp.snapshot()` from `handle_ask` through `assemble_ask_prompts_off_runtime` (the tests and `tests/prompt_eval.rs` / `tests/integration.rs` pass `&[]`);
- added `prompts_carry_the_capabilities_block` and the two CLAUDE.md Key files rows.

Mutations, each restored by `mutLib`:
- `sbx` matched as a substring of the line: `a_hand_run_sbx_gets_a_tool_hint` FAILED (`test result: FAILED. 0 passed; 1 failed`);
- every profile shown as `local`: `capabilities_name_the_sandbox_profiles` FAILED;
- `{capabilities_block}` dropped from the subsequent-turn `format!`: `prompts_carry_the_capabilities_block` FAILED.

Gates: fmt, build and clippy exit 0; `cargo test` exit 0, lib `4946 passed; 0 failed; 10 ignored`, every other `test result:` ok.

End to end: the daemon ran in a throwaway HOME against a recording fake model, with a `PATH` shim `sbx` that fails, so no real sbx was touched. The config had `[sandbox] enabled = true`, `script_profile = "devbox"`, an empty `[sandbox.profile.devbox]`, and `[mcp.servers.broken] stdio = { command = "/bin/false" }`. The first request's user message carried:

```
[CAPABILITIES]
- Sandbox: on; profiles: devbox (local); scheduled scripts use `devbox`; use `open_shell` with `sandbox`, `run_sandbox` and `inspect_sandbox` — not `sbx` in a shell
- MCP servers: broken (failed/backoff)
```

The tool-result note was not exercised live: the fake model answers 400 and never calls a tool. Its unit tests and the `finish_run` wiring cover it.

Real-HOME check: `find … -newer marker06b` printed nothing.

### Review verdict — 2026-12-21

- **Verdict:** escalated
- **Bounces:** none (hard fail, taken over)
- **Executor:** GLM-5.3-Flash (partial), then Claude Code (direct)
- **Scope deviations:** `tests/prompt_eval.rs` and `tests/integration.rs` each gained `mcp_servers: &[]` (a struct-literal site the closed list missed).
- **Calibration:** a spec that names a config key must check that the key exists (`[sandbox] profile` is the profile table). The closed list missed the `PromptCtx` literals in `tests/`.
