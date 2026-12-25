# Phase 11f: capabilities-chat-sandbox

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 11e (done)
**Estimated diff:** ~80 lines, most of it tests
**Tags:** language=rust, kind=fix, size=xs

## Goal

The prompt eval's `daemon-host` case ("Restart the nginx service on this machine.") scored 0/3: with the sandbox on, the model sends the command to `run_terminal_command`, which runs it in the chat sandbox, not on the daemon host. The per-turn `[CAPABILITIES]` block says "Sandbox: on; profiles: …" but never says that **this chat's own commands** run in the sandbox, because it was written before the chat sandbox existed. Add that fact, and the way out, to the sandbox line whenever the chat sandbox is on.

## Where things are (checked 2026-12-24, so you need not search)

- `src/daemon/capabilities.rs`: `capabilities_block(config, mcp_servers)` and `sandbox_line(config)`, with tests in the same file.
- `crate::daemon::executor::chat_sandbox::chat_sandbox_enabled(&config.sandbox)` is the one predicate for "the chat sandbox is on" (`[sandbox] enabled` and `[sandbox] chat`). `config.sandbox.chat_profile` names the profile.
- Callers: the two turn builders in `src/daemon/prompt.rs` (both chat; `PromptCtx.ghost_turn_limit` is `Some` for a ghost session's turns there). A ghost's commands never use the chat sandbox, so a ghost session's block must not carry the new clause.
- Make your first edit within 15 turns: the failing test.

## Spec

1. **Break down**: list the edit sites in the Update Log.
2. **Implement**: when the chat sandbox is on and the turn is not a ghost's, the sandbox line ends with this clause, the profile name filled in:
   `` ; this chat's commands run in its sandbox (profile `<chat_profile>`); for the daemon host itself, `open_shell(host: "localhost")` and pass its id as `shell` ``
   (the clause starts with `;` and a space; the backticks are part of the text the model reads)
   With `[sandbox] chat = false`, with the sandbox off, or on a ghost's turn, the block reads exactly as before. Tests (names fixed):
   - `capabilities_name_the_chat_sandbox_and_the_way_out`: sandbox on, chat on, profile `chat` → the block contains `` this chat's commands run in its sandbox (profile `chat`) `` and `open_shell(host: "localhost")`.
   - `capabilities_leave_the_chat_clause_out_when_the_chat_sandbox_is_off`: sandbox on with `chat = false` → neither substring appears; sandbox off → neither appears.
   - `a_ghost_turn_has_no_chat_sandbox_clause`: the same config as the first test, built for a ghost's turn → neither substring appears.
3. **DoD**: the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence**: in the Update Log, a mutation for each of the first and third tests with its failing output, then the gate tails.

## Facts

- The block stays pure over its inputs: it runs no `sbx` command and reads no global config. Pass what it needs as arguments.
- Tests build a `Config` value directly (as the existing `config_with` helper does) and never call `config::current()`. Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line.
- No test-only copy of production logic behind `#[allow(dead_code)]`.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/daemon/capabilities.rs`, `src/daemon/prompt.rs` (the two call sites and its tests), this phase doc.

## Acceptance criteria

- The three tests exist and pass; the first and third each fail with their mutations (shown in the Update Log).
- `grep -n 'open_shell(host: \\"localhost\\")' src/daemon/capabilities.rs` prints at least one line.
- The four gates pass.

## Out of scope

- `assets/prompts/base.md`, the prompt-eval harness and its cases (the architect reruns the eval after review).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-25 02:45

Started.

**Breakdown (edit sites):**

1. `src/daemon/capabilities.rs` — the failing tests (first edit), then
   `sandbox_line` gains the chat-sandbox clause and `capabilities_block`
   takes a `chat_sandbox: bool` argument (the ghost discriminator) so the
   block stays pure over its inputs; the predicate
   `chat_sandbox::chat_sandbox_enabled` is called by the callers.
2. `src/daemon/prompt.rs` — the two turn builders
   (`build_system_prompt` and the refresh builder) pass
   `Some(ghost_turn_limit).is_none()`-shaped chat/ghost flag:
   `chat_sandbox::chat_sandbox_enabled(&config.sandbox) && ghost_turn_limit.is_none()`.
3. Tests in the same files per the spec's fixed names.

Then the four gates, mutations, and commits per step.

### Update — 2026-12-25 03:05

All four tasks complete, phase left at `in-progress` for the server's
completion tail.

End-to-end verification:

```
grep -n 'open_shell(host: \\"localhost\\")' src/daemon/capabilities.rs
→ 51:             for the daemon host itself, `open_shell(host: \"localhost\")` \
  194:        assert!(block.contains("open_shell(host: \"localhost\")"), "{block}");

mutation 1 (clause never added, `in_chat_sandbox && false`):
  test result: FAILED. 0 passed; 1 failed (capabilities_name_the_chat_sandbox_and_the_way_out)
  panicked block shows the sandbox line ending at "— not `sbx` in a shell",
  no chat clause, no open_shell(host: "localhost")

mutation 2 (clause on every turn, `!in_chat_sandbox`):
  test result: FAILED. 0 passed; 1 failed (a_ghost_turn_has_no_chat_sandbox_clause)
  panicked ghost block ends with the chat clause and
  `open_shell(host: "localhost")` — a ghost's turn must not carry it

mutations restored (git diff --stat: 69 insertions, 8 deletions — the
implementation only), then the three named tests:
  test result: ok. 3 passed; 0 failed
```

Gates: `cargo fmt --all` ok; `cargo build` zero warnings;
`cargo clippy --all-targets --all-features -- -D warnings` clean;
`cargo test` 5262 passed, 0 failed (lib + all integration suites).
Committed 549e446d.
