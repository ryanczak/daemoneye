# Phase 10c — move-literal-secret: move a literal key into a secrets file, and `config set-secret`

**Milestone:** M46 — Configuration management (patch 2.18.1)
**Status:** todo
**Drafted:** 2026-12-07
**Depends on:** 10b
**Estimated diff:** about +350 / −90 lines

## Status history

- 2026-12-07 — drafted (todo). This is 09b's finding 3, for patch 2.18.1.
  The PE chose an AI tool plus a CLI command (2026-12-07).

## Goal

A secret already written as a literal in `config.toml` can be moved into
`~/.daemoneye/etc/secrets/<key>` without anyone typing it again and
without the value reaching the model. And a user without a daemon (for
example, one refused at start for lack of an API key) can store a secret
with one command instead of writing a file by hand.

In 09b's live chat, the PE asked DaemonEye to move the literal
`models.default.api_key` into a file. No tool could, so DaemonEye wrote
the file with a Python script in a shell. The value was never printed,
but its length, a hash prefix and its first three characters went into
the chat.

## Architecture references

- `docs/architecture.md` § 2.7 (secrets; the agent configures itself).
- CLAUDE.md § Adding a new AI tool, steps 1–4 (an argument added to an
  existing tool touches the same files), and the `set_config_secret` row.
- `tests/layering.rs`: `config` is below `daemon` and `cli`. Code that
  both use lives in `config`.

## Current state (what you cannot cheaply derive)

- **`set_config_secret`** is in
  `src/daemon/executor/dispatch_config_secret.rs`:
  - It refuses a ghost, or a key that is not a secret (`is_secret_key`,
    from `secret_paths()`).
  - It plans the `{ file = "~/.daemoneye/etc/secrets/<name>" }`
    reference with `edit::plan_edit_with_pending_secret_file`. The
    planner allows that file not to exist yet.
  - It asks the always-asked panel (`ask_edit`), unless the key already
    names the file (a rotation, where the diff is empty).
  - It asks for the value with `credential_round_trip`, then writes it
    with `write_secret_file` (directory 0700, temp file 0600, synced,
    renamed). It re-plans strictly, now that the file exists.
  - It writes the config with `write_config_atomically`, removing a
    newly written secret file if that fails. It then logs a
    `config_secret_set` event (key only) and returns `applied_text`,
    which carries the reload report.

  `secret_file_name`, `is_secret_key`, `typed_value` and
  `write_secret_file` are private to that daemon module.
- **The tool's argument** is `key` only. Adding `move_literal` touches:
  - `ConfigCall::SetConfigSecret` in `src/ai/types/pending.rs`;
  - its wire JSON in `pending_wire.rs` and its summary in
    `pending_summary.rs`;
  - `SetConfigSecretArgs` and `impl_tool_args!` in
    `src/ai/tools/args.rs`;
  - the `ToolDef` in `src/ai/tools/defs.rs`;
  - the match arm in `src/daemon/executor/dispatch_config.rs`.

  `restart_daemon`'s optional `cancel_running` is the analogue for an
  optional bool.
- **The CLI** `daemoneye config` is `ConfigCommands` plus `run_config` in
  `src/cli/commands/config_cmd.rs`. `run_config_edit` there is the `set`
  / `unset` path: it plans, prints the masked diff, writes atomically,
  then `reload_running_daemon`. The CLI has no way to store a secret
  value.
- **Echo off on a terminal.** `src/cli/input/tty.rs` has `set_raw_mode`
  and `restore_termios`, which already hold the `unsafe` termios calls.
  Reuse them; add no new `unsafe`.
- **Messages that make the user write a file by hand.** Five places tell
  the user to put a key in a file and run
  `daemoneye config set <key> '{ file = "…" }'`:
  - `src/config/handle.rs` (the webhook bind refusal);
  - `src/daemon/startup_tasks.rs` and `src/daemon/webhook/server.rs`
    (the "no auth" warnings);
  - `src/cli/doctor.rs` (the api-key fix);
  - `src/daemon/startup.rs` (the no-API-key start refusal).

## Required behaviour

1. **Shared code in `config`.** The secret-file helpers move from the
   daemon module to a new `src/config/` module (for example
   `secret_store.rs`): the file name, the is-a-secret check, the
   typed-value trim and the atomic 0600 write. Both the daemon and the
   CLI use them from there, and nothing is copied. Add one function
   there that reads the literal string a key holds in a config text. It
   returns `None` when the key is unset, holds `{ env }` / `{ file }`, or
   is not a string. The value it returns is zeroized on drop.
2. **`set_config_secret` with `move_literal: true`.**
   - Ghosts are refused, and so are keys that are not secrets, as
     today.
   - A key that holds no literal is refused, before any prompt, with a
     message saying so. If the key holds a reference, the message names
     it.
   - Otherwise: the always-asked panel shows the masked diff (literal to
     `{ file = … }`). On approval, the literal is written to the secrets
     file with no value prompt. The config is then re-planned strictly
     and written, and the daemon reloads, as today. A failure removes a
     newly written secret file.
   - The result names the key and the file, never the value. The
     `config_secret_set` event carries the key and `"moved": true`.
   - Without `move_literal`, the tool behaves exactly as today.
3. **`daemoneye config set-secret <key> [--move-literal]`**, the same
   flow from the CLI (the user is at the keyboard, so there is no
   approval panel):
   - **Without `--move-literal`:**
     - On a terminal, it prompts on stderr and reads one line with echo
       off.
     - Otherwise, it reads stdin to the end, so
       `printf %s "$KEY" | daemoneye config set-secret …` works.
     - Trailing line endings are trimmed. An empty value prints
       `cancelled — nothing was written` and exits 1.
   - **With `--move-literal`:** it moves the literal, as in behaviour 2.
   - **Then, either way:**
     - It writes the file 0600 and plans the reference through the edit
       core.
     - It prints the masked diff and the reload class, writes
       atomically, and reloads a running daemon (`run_config_edit`'s
       tail).
     - A key that is not a secret, or a refused plan, exits 1 and
       changes nothing.
   - The value is never printed, logged or put in argv.
4. **The five messages** say
   `daemoneye config set-secret <key>`, naming the real key, in place of
   the hand-written file. For example, the no-key start refusal says to
   export the variable or run
   `daemoneye config set-secret models.default.api_key`. The webhook
   messages still also offer `webhook.bind_addr` = `127.0.0.1` where they
   do today.
5. **Docs for the AI and the user.**
   - `set_config_secret`'s description and its new parameter's
     description in `defs.rs`.
   - `assets/prompts/sre.toml`'s secret bullet: when a key already holds
     a literal, move it with `move_literal: true`. Never handle a secret
     value in a shell.
   - The README's `config` command row names `set-secret`.

## Scope

**Closed file list.** Log a reason in the Update Log before you touch
any other file.
- `src/config/mod.rs`, the new `src/config/` module and its tests
- `src/daemon/executor/dispatch_config_secret.rs`,
  `src/daemon/executor/dispatch_config.rs`,
  `src/daemon/executor/dispatch_config_tests.rs`
- `src/ai/types/pending.rs`, `src/ai/types/pending_wire.rs`,
  `src/ai/types/pending_summary.rs`, `src/ai/tools/args.rs`,
  `src/ai/tools/defs.rs`, and their existing test files if a test names
  the variant
- `src/cli/commands/config_cmd.rs`
- the five message files of behaviour 4, and their existing tests
- `assets/prompts/sre.toml`, `README.md`
- this phase doc (Update Log)

**Edit order.** Make your first edit by turn 30.
1. The new `config` module: move the helpers, add the literal reader
   and its tests (red first), and repoint `dispatch_config_secret.rs`.
   Build.
2. The `move_literal` argument through the `CallKind` files, then
   behaviour 2 and its tests.
3. `config set-secret` and its tests.
4. The five messages, the docs, then the gates.

## Gotchas

- **Never the value.** No test, log line, event, result, panel text or
  error may hold a secret value. Each test that moves or stores a
  secret asserts that the result text, and the rendered diff, do not
  contain the test's secret string. Use an obviously fake value such as
  `sk-test-0123456789abcdef`.
- **Real HOME.** Each test that writes files takes
  `crate::test_home_guard()` once (it is not re-entrant), points `HOME`
  at a `tempfile::tempdir()`, and writes only there. `secrets_dir()` and
  `config_path()` follow `HOME`. Never touch `~/.daemoneye`.
- **Mode bits.** A test of the write asserts `0o600` on the file and
  `0o700` on the directory, with `PermissionsExt::mode() & 0o777`.
- **The literal reader** must find a literal under a quoted or dotted
  name (`mcp.servers.web.headers."X-Api-Key"`) the way the edit core
  addresses keys. Reuse `explain::key_segments` for the path. Do not
  split on `.`.
- **Terminal state.** Restore the termios on every path out of the echo-off
  read, including Ctrl-C (byte 0x03 in raw mode, which then cancels)
  and errors. A test drives the line reader through its byte-handling
  function, never a real terminal.
- **The `lint_fix` hook.** A post-write `cargo clippy --fix` can delete
  an import that only tests use. Put test-only imports inside the test
  module.

## Acceptance criteria

1. `cargo test --lib -- config::` passes, with new tests in the new
   module:
   - `a_literal_is_read_and_a_reference_is_not`: on a text with
     `[models.default]` `api_key = "sk-test-0123456789abcdef"` and
     `[webhook]` `secret = { env = "HOOK" }`, the reader returns the
     literal for `models.default.api_key`, and `None` for
     `webhook.secret` and for `models.other.api_key`.
   - `a_secret_file_is_written_0600_in_a_0700_directory`.
2. `cargo test --lib -- dispatch_config` passes, with new tests:
   - `move_literal_moves_the_value_without_a_prompt`: in a temp HOME
     whose config holds the literal, a `set_config_secret` call with
     `move_literal: true`, against a client that approves the edit
     panel, writes the secrets file holding exactly the literal. The
     config then holds the `{ file = … }` reference and no longer
     contains the literal. No credential prompt is sent, and the
     result does not contain the literal.
   - `move_literal_refuses_a_key_with_no_literal`: the key holds
     `{ env = "X" }`. The result is a refusal, no prompt is sent, and
     no file is written.
3. `cargo test --lib -- config_cmd` passes, with new tests:
   - `set_secret_reads_a_piped_value`: the value-reading function, fed
     `"sk-test-0123456789abcdef\n"` as non-terminal input, returns the
     value without the newline.
   - `an_empty_value_cancels`.
   - `the_echo_off_reader_handles_backspace_and_ctrl_c`: the byte
     handler, fed `a`, `b`, 0x7f, `c`, `\r`, gives `ac`. Fed 0x03, it
     cancels.
4. `cargo test --lib -- ai::` passes. The wire JSON of a
   `set_config_secret` call with `move_literal: true` holds
   `"move_literal": true`.
5. `grep -rn "'{{ file = " src` prints nothing. Today it prints 5 lines,
   one for each message.
   `grep -rn 'config set-secret' src | wc -l` prints at least 5.
6. **Through the CLI, against a throwaway HOME** (no daemon):
   ```
   H=$(mktemp -d); export HOME=$H
   target/debug/daemoneye setup
   printf %s sk-test-0123456789abcdef | target/debug/daemoneye config set-secret models.default.api_key
   ```
   It exits 0. `stat -c %a $H/.daemoneye/etc/secrets/models.default.api_key`
   prints `600`, and `daemoneye config get models.default.api_key` prints
   the `{ file = … }` reference. Then append a literal
   `api_key = "sk-test-literal-0000000000"` under a new `[models.lit]`
   (with `provider`/`model` as the starter config's models have them),
   and run `daemoneye config set-secret models.lit.api_key --move-literal`.
   It exits 0, `grep -c sk-test-literal $H/.daemoneye/etc/config.toml`
   prints `0`, and the secrets file holds the literal. The command's own
   output contains neither test value. Never use the real HOME.
7. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* src/ipc.rs`
   prints nothing.
8. **Real-HOME check:**
   `touch /tmp/de-10c-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-10c-marker`
   prints nothing.
9. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test` (`tests/doc_truth.rs` and `tests/layering.rs` included).
   After them, `pgrep -af '^/home/matt/src/daemoneye/target'` prints
   nothing.
10. **Mechanical evidence.** Each command above runs with its output
    redirected to a file, and you paste the file into the Update Log
    unedited, with whole `test result:` lines.

## Test plan

- Unit tests for the shared module, the dispatcher and the CLI's value
  reading (criteria 1–4).
- The CLI walk in a throwaway HOME (criterion 6).
- The architect checks the chat path live at review.

## Authorizations

- No new dependency, no IPC change, no new `unsafe`.

## Out of scope

- `{ env = … }` references. Moving an environment variable into a file
  is not asked for.
- CLAUDE.md, the CHANGELOG and the release. The architect does them at
  review.

## Spec

1. **Break down** — read this doc, `src/daemon/executor/dispatch_config_secret.rs`
   and `run_config_edit` in `src/cli/commands/config_cmd.rs`, then write a
   task breakdown into the Update Log.
2. **Implement** — Required behaviour 1–5, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–9.
4. **Evidence** — criterion 10: each criterion's command and its captured
   output in the Update Log.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log
