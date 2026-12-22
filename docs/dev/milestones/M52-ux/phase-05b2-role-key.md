# Phase 05b2: role-key

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-05b1 (done)
**Estimated diff:** ~300 lines of code and tests
**Tags:** language=rust, kind=feature, size=s

## Goal

`[ai] role` names the role every chat and ghost uses, in place of `[ai] prompt` (milestone README, decision 8). Everyone moves to the new `daemoneye` role, configs that name `sre` included: there is no backward compatibility for prompts. A config that still holds `[ai] prompt` loads with a warning, and the daemon removes that line itself at start. The chat's `/prompt <role>` switch keeps the conversation and applies from the next turn.

## Design

**The key.** `AiConfig.prompt` becomes `AiConfig.role`: a string, default `daemoneye`, live on reload. Its doc comment is the schema text: it names a role in `etc/prompts/` (without `.md`) or a built-in (`daemoneye`, `sre`); the role's text, then the built-in base, make the system prompt; a role with no text falls back to `daemoneye`. Every reader of `config.ai.prompt` reads `config.ai.role` (`grep -rn 'ai\.prompt' src tests` lists them). The `/prompt` override (`Request::Ask`'s `prompt` field) still wins for its turn.

**The old key.** `[ai] prompt` is a removed key, but a **`Warning`**, not an `Error`: a config holding it still loads, its value ignored, and every other key keeps working. The warning sits at `ai.prompt` and says it was removed in 2.24.0, that roles replaced prompts, and that the daemon removes the line at its next start. It is the one report for that key: no unknown-key error beside it. Today an unknown key fails deserialization (`deny_unknown_fields`) and every removed key is an `Error` (`key_changes.rs`), so the load must change to let this one key through.

**The removal at start.** After the daemon holds the instance lock, when `config.toml` has `[ai] prompt`, it removes that key through the edit core (`plan_edit` with `Edit::Unset`, then `write_config_atomically`). Comments and every other line are kept. It then logs one `info` line naming the old value and the role now in use, and says `etc/prompts/sre.toml`, when it exists, is no longer read. It logs the same `config_edit` event the `set_config` tool logs. A plan or write that fails is logged at `warn` and the start goes on: the key stays and keeps warning. Nothing else in the file changes, and `sre.toml` is never touched.

**The mid-chat switch.** `/prompt <role>` already sends the role per turn. Pin with a test that a role switch inside one session changes the next turn's system prompt and keeps the session's earlier messages in what the model is sent.

## Statement of work

1. `src/config/models.rs`: the `role` key in place of `prompt`, and every reader in `src` and `tests`.
2. `src/config/key_changes.rs` + `src/config/load.rs` (and `unknown_key.rs` if needed): `[ai] prompt` as a removed key with a `Warning`, loading.
3. `src/daemon/startup.rs` (or a new small module under `src/daemon/`): the removal at start.
4. The generated docs: `config-reference.md` (`assets/memory/knowledge/`) and the schema follow from the doc comment; the tests that compare them say what to regenerate. README: every `[ai] prompt` mention names `[ai] role`. CLAUDE.md: the `workspace_check.rs` row's `[ai] prompt`.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: rename the field in `models.rs` and let the compiler list the readers. Edit order: 1, 2, 3, 4. Commit after each step that builds.

## Facts

1. `check_config_text` (`src/config/load.rs`) runs `removed_key_diagnostics` on the parsed table, then deserializes; `removed_key_covers` drops the unknown-key report for a removed key. The removed-key message text must contain "was removed in" for that match.
2. The edit core's `plan_edit` returns `EditPlan` (its candidate text) or `EditError`; `write_config_atomically(path, expected_current, candidate)` refuses when the file changed. `dispatch_config.rs` shows the `config_edit` event's fields.
3. Tests that touch `etc/` take `crate::test_home()` first. A test never writes the real `~/.daemoneye`.
4. The post-write lint hook removes an import only a test uses: put such imports in the test module.
5. Headroom: `models.rs`, `load.rs` and `startup.rs` are near or over the 800-line production cap. A file that goes over (or further over) gets its `tests/hygiene_allowlist.txt` line with a reason. Do not squeeze lines to fit.

**Closed file list:** `src/config/models.rs`, `src/config/key_changes.rs`, `src/config/load.rs`, `src/config/unknown_key.rs`, `src/config/schema.rs`, `src/config/reference.rs`, `src/config/tests.rs`, `src/daemon/startup.rs`, one new module under `src/daemon/` if you split the removal out, `src/daemon/mod.rs` (its `mod` line), `src/daemon/server/ask_helpers.rs`, `src/daemon/ghost/prompt.rs`, `src/daemon/workspace_check.rs`, `src/cli/local_cmds.rs`, `tests/prompt_eval.rs`, `tests/hygiene_allowlist.txt`, `assets/memory/knowledge/config-reference.md`, `README.md`, `CLAUDE.md`, this phase doc. Also any test file the compiler names for the rename.

## Tests (names are fixed)

- `the_ai_role_key_names_the_role`: a config with `[ai] role = "sre"` loads with `role` `sre`; with no `[ai]` table, `daemoneye`.
- `an_old_prompt_key_warns_and_loads`: `[ai]\nprompt = "sre"` plus one other valid key: `check_config_text` gives exactly one diagnostic at `ai.prompt`, a `Warning` containing "was removed in", and the config loads with `role` `daemoneye` and the other key's value.
- `the_daemon_removes_the_old_prompt_key`: a `config.toml` holding a comment, `[ai] prompt = "sre"` and another key, run through the start-up removal, keeps the comment and the other key, loses `prompt`, and loads with no diagnostic. A second run changes nothing.
- `a_role_switch_keeps_the_conversation`: in one session with earlier messages, an ask with the `prompt` override `sre` then one with `daemoneye`: the second turn's system prompt starts with the `daemoneye` role, and the earlier messages are still in what is sent.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL — a mutation that does not compile is not evidence)

1. The removed-key diagnostic for `ai.prompt` is an `Error` → `an_old_prompt_key_warns_and_loads`.
2. The start-up removal writes the candidate without the key but drops the comment (e.g. re-serializes the parsed table) → `the_daemon_removes_the_old_prompt_key`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the four parts of the Statement of work and the four named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in the_ai_role_key_names_the_role an_old_prompt_key_warns_and_loads the_daemon_removes_the_old_prompt_key a_role_switch_keeps_the_conversation; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -rn 'ai\.prompt\b' src tests --include=*.rs | grep -v key_changes | grep -v 'fn an_old_prompt_key\|"ai.prompt"\|ai\\]' | wc -l` prints `0`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## End-to-end verification

At review the architect will start a daemon in a throwaway HOME whose `config.toml` holds a comment, `[ai] prompt = "sre"` and a model pointing at a recording fake. It checks that the line is gone and the comment stays, that the log names the removal, and that the first ask's system prompt starts with the `daemoneye` role. It then sets `[ai] role = "sre"` with `daemoneye config set`, reloads, and checks that the next ask starts with the `sre` role.

## Authorizations

- Removing the `[ai] prompt` key from the user's `config.toml` at daemon start, through the edit core (PE, milestone README decision 8). No new dependency.

## Out of scope

- `docs/architecture.md` names `[ai] prompt`; its wording goes to the PE in phase 10.
- Renaming `/prompt` or `daemoneye prompts` (08b). Any change to the prompt texts (05c). A named agent's prompt (05d).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 03:40 (started)

Work has begun on phase 05b2 (role-key). Task breakdown, in edit order:

1. `src/config/models.rs` + readers: `AiConfig.prompt` → `AiConfig.role`, default `daemoneye`; compiler-driven rename in every reader (`schema.rs`, `reference.rs`, `tests.rs`, `ask_helpers.rs`, `workspace_check.rs`, `ghost/prompt.rs`, `local_cmds.rs`, `tests/prompt_eval.rs`).
2. `src/config/key_changes.rs` (+ `load.rs`/`unknown_key.rs` as needed): `[ai] prompt` becomes a removed key with a `Warning` diagnostic at `ai.prompt` — the config still loads, no unknown-key error beside it.
3. `src/daemon/startup.rs` (or a new module under `src/daemon/`): after the instance lock, if `config.toml` holds `[ai] prompt`, remove it through the edit core (`plan_edit` with `Edit::Unset`, `write_config_atomically`), log one `info` line and the `config_edit` event; failures log at `warn` and the start continues.
4. Generated docs (`config-reference.md` via bless), README `[ai] prompt` mentions → `[ai] role`, CLAUDE.md `workspace_check.rs` row.

Tests to add: `the_ai_role_key_names_the_role`, `an_old_prompt_key_warns_and_loads`, `the_daemon_removes_the_old_prompt_key`, `a_role_switch_keeps_the_conversation`.

### 2026-12-21 — architect takeover (Claude Code, direct)

The executor's run hard-failed (`NoProgressStall`, 100 read-only turns, 410 turns). It had committed the rename (`c5066af4`) and the removed-key warning (`eaf2e3a4`), and left `prompt_key_removal.rs` and `a_role_switch_keeps_the_conversation` uncommitted. What was missing or wrong:
- **A config holding `[ai] prompt` did not load:** `AiConfig` is `deny_unknown_fields`, so the warning alone could not help. `AiConfig` now accepts the key as a hidden, ignored field (`serde::de::IgnoredAny`, `#[schemars(skip)]`, never serialized).
- **The start-up removal never removed anything:** the edit core's `plan_edit` refuses a key `explain` does not know, and `ai.prompt` left the schema. The removal now edits with `toml_edit` (comments kept), refuses a candidate with an `Error`, and writes with the core's `write_config_atomically`. Its `an_edit_core_refusal_keeps_the_key` test passed only because of that bug; it is replaced by `a_config_check_error_keeps_the_key` (an unknown key the removal cannot fix). A non-string value is removed too.
- The removal's note checked `sre.md` instead of `sre.toml`.
- `a_role_switch_keeps_the_conversation` built the sent messages with a test-only copy of the loader; it now checks the session's stored history after both turns.
- `the_ai_role_key_names_the_role` and `an_old_prompt_key_warns_and_loads` were missing; written in `src/config/tests.rs`. The second checks the one report at the removed key and that nothing is an `Error` (the default model's pricing warning also appears, so "exactly one diagnostic" in the spec was wrong).

**Real-HOME side effect:** the executor ran `cargo run -- config explain …` (and a `config unset ai.role`, refused) with the real HOME, which seeded `daemoneye.md`, `sre.md` and their records into `~/.daemoneye/etc/prompts/`. The architect confirmed the four files were byte-identical to the built-ins and removed them; `config.toml` was untouched, and `config.schema.json` matches 2.23.0's.

Mutations (each restored and `cmp`-checked; each named test FAILED):
- the `ai.prompt` diagnostic as an `Error` → `an_old_prompt_key_warns_and_loads`: `test result: FAILED. 0 passed; 1 failed`
- the removal re-serializes the parsed table (drops the comment) → `the_daemon_removes_the_old_prompt_key`: `test result: FAILED. 0 passed; 1 failed`

Acceptance: criterion 1 prints nothing; criterion 2 prints `0`; criterion 3: `cargo test` exit 0, lib `test result: ok. 4937 passed; 0 failed; 10 ignored`, every other `test result:` ok. fmt, build and clippy exit 0.

End to end (throwaway HOME, recording fake model): a `config.toml` with a comment and `[ai] prompt = "sre"` lost the line at start and kept the comment (an empty `[ai]` table stays). daemon.log: `config.toml: removed the key [ai] prompt = "sre" (roles replaced prompts in 2.24.0); the daemon now uses the role \`daemoneye\`. etc/prompts/sre.toml is no longer read.` The first ask's system prompt started "You are DaemonEye, a conductor…"; after `daemoneye config set ai.role sre` the next started "You are a principal site reliability engineer…", both with the base. `sre.toml` kept (44618 bytes).

### Review verdict — 2026-12-21

- **Verdict:** escalated
- **Bounces:** none (hard fail, taken over)
- **Executor:** GLM-5.3-Flash (rexyMCP), then Claude Code (direct)
- **Scope deviations:** the removal does not go through `plan_edit` (it refuses a key the schema no longer has); same check and atomic write
- **Calibration:** phase docs must forbid running the `daemoneye` binary without a temporary HOME; the executor's `cargo run` seeded the real `~/.daemoneye`
