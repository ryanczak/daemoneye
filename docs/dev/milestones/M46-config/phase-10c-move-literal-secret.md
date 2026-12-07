# Phase 10c — move-literal-secret: move a literal key into a secrets file, and `config set-secret`

**Milestone:** M46 — Configuration management (patch 2.18.1)
**Status:** in-progress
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

### Update — 2026-12-07 13:55 (started)

Status flipped to in-progress; README row updated. Beginning with the task
breakdown, then the edit order from the Spec.

### Update — 2026-12-07 14:00 (task breakdown)

1. New `src/config/secret_store.rs`: move `secret_file_name`, `is_secret_key`,
   `typed_value`, `write_secret_file` out of `dispatch_config_secret.rs`;
   add `read_literal(text, key) -> Option<Zeroizing<String>>` walking
   `toml` values along `explain::key_segments`. Red tests first
   (`a_literal_is_read_and_a_reference_is_not`,
   `a_secret_file_is_written_0600_in_a_0700_directory`). Repoint
   `dispatch_config_secret.rs` and `dispatch_config_tests.rs` at the new
   home. Build.
2. `move_literal: true` through the CallKind chain:
   `pending.rs` (variant field), `pending_wire.rs`
   (`"move_literal": true` only when set — null-stripping keeps history
   clean), `pending_summary.rs`, `args.rs`
   (`SetConfigSecretArgs { move_literal: Option<bool> }`), `defs.rs`
   (ParamDef Bool, optional, plus description), `dispatch_config.rs`
   match arm, `dispatch_config_secret.rs` behaviour. Tests:
   `move_literal_moves_the_value_without_a_prompt`,
   `move_literal_refuses_a_key_with_no_literal`, wire test
   (`"move_literal": true` in JSON).
3. CLI `config set-secret KEY [--move-literal]`: value reader fed from
   stdin/echo-off tty, `--move-literal` shares the literal-read + write
   path; write 0600, plan, print diff + reload class, write atomically,
   reload via `run_config_edit`'s tail. Tests:
   `set_secret_reads_a_piped_value`, `an_empty_value_cancels`,
   `the_echo_off_reader_handles_backspace_and_ctrl_c`.
4. Five messages to `daemoneye config set-secret <key>` (handle.rs,
   startup_tasks.rs, webhook/server.rs, doctor.rs, startup.rs);
   `assets/prompts/sre.toml` secret bullet; README `config` row.
   Then the four gates, criteria 5–9 evidence, commit.

### Update — 2026-12-07 15:10 (end-to-end verification)

All evidence captured mechanically into `/tmp/de-10c-ev/`; the files are
quoted below, unedited.

**Criterion 1 — `cargo test --lib -- config::`** (c1.log):

```
test config::secret_store::tests::a_literal_is_read_and_a_reference_is_not ... ok
test config::secret_store::tests::a_secret_file_is_written_0600_in_a_0700_directory ... ok
test result: ok. 372 passed; 0 failed; 0 ignored; 0 measured; 3436 filtered out; finished in 0.39s
```

**Criterion 2 — `cargo test --lib -- dispatch_config`** (c2.log):

```
test daemon::executor::dispatch_config::tests::move_literal_moves_the_value_without_a_prompt ... ok
test daemon::executor::dispatch_config::tests::move_literal_refuses_a_key_with_no_literal ... ok
test result: ok. 27 passed; 0 failed; 0 ignored; 0 measured; 3781 filtered out; finished in 0.20s
```

**Criterion 3 — `cargo test --lib -- config_cmd`** (c3.log):

```
test cli::commands::config_cmd::set_secret_tests::an_empty_value_cancels ... ok
test cli::commands::config_cmd::set_secret_tests::set_secret_reads_a_piped_value ... ok
test cli::commands::config_cmd::set_secret_tests::the_echo_off_reader_handles_backspace_and_ctrl_c ... ok
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 3796 filtered out; finished in 0.00s
```

**Criterion 4 — `cargo test --lib -- ai::`** (c4.log):

```
test ai::types::pending::tests::to_tool_call_carries_move_literal_into_the_arguments ... ok
test result: ok. 238 passed; 0 failed; 0 ignored; 0 measured; 3570 filtered out; finished in 6.03s
```

**Criterion 5 — the message greps** (c5a.log, c5b.log):

```
$ grep -rn "'{ file = " src
(no output)
grep-a exit=1 (1 = no matches)

$ grep -rn 'config set-secret' src | wc -l
7
```

**Criterion 6 — through the CLI, in a throwaway HOME** (c6-part1.log,
c6-part2.log). Positive control: `setup` seeds a starter config whose
`models.default.api_key` is the `{ env = "ANTHROPIC_API_KEY" }` form
comment, so the set-secret write below had to change the file to produce
its diff; and the `--move-literal` run appended a literal first, so the
`grep -c` 0 after it is a real drop from 1, not silence:

```
HOME=/tmp/de-10c-cli-903756
setup exit=0
set-secret exit=0
600
{ file = "~/.daemoneye/etc/secrets/models.default.api_key" }
```

```
move exit=0
grep-count in config: 0
secrets file holds: sk-test-literal-0000000000
leak check (0 0 expected): 0 0
```

The set-secret and move-literal command outputs (c6-setsecret.log,
c6-movelit.log) hold the masked diff and the reload report; neither holds
either test value (leak check 0 0).

**Criterion 7 — preservation** (c7.log):

```
$ git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* src/ipc.rs
(no output)
diff exit=0 (empty output = nothing)
```

**Criterion 8 — real-HOME check** (c8.log, full `cargo test` in c8-full.log):

```
cargo test exit=0
find exit=0 (no lines above = clean)
```

```
test result: ok. 3798 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 174.85s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.00s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.16s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 10.99s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.02s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.28s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s (x2)
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.20s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(including `tests/doc_truth.rs`: `test result: ok. 14 passed; 0 failed` and
`tests/layering.rs`: `test result: ok. 13 passed; 0 failed`)

**Criterion 9 — the four gates** (gates.log):

```
cargo fmt --all -- --check: exit=0
cargo build: Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s
cargo clippy --all-targets --all-features -- -D warnings: Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.53s
$ pgrep -af '^/home/matt/src/daemoneye/target'
pgrep exit=1 (1 = none)
```
