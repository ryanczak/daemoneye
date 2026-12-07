# Bug 1 on phase-10c: `config set-secret` deletes an existing secret on a refused plan; the reader tests do not test the readers

**Severity:** major
**Status:** fixed
**Filed:** 2026-12-07

## What's wrong

### 1. A refused plan deletes the key's existing secret file (major)

`run_config_set_secret` (`src/cli/commands/config_cmd.rs:355-454`) writes
the secret file first (`write_secret_file`, line ~411), then plans strictly
(`plan_edit`, line ~424). When the plan is refused it runs
`std::fs::remove_file(&stored)` with no check of whether the file existed
before. The same unconditional removal follows a failed
`write_config_atomically` (line ~447).

So a rotation against a config that has any unrelated `Error` overwrites
the old secret, then deletes it. `config.toml` still points at the file,
which is now gone. Reproduced at review with the built binary in a
throwaway HOME, after a successful
`printf %s … | daemoneye config set-secret models.default.api_key`
(file present, 12 bytes) and appending `[webhook]` `bogus_key_zz = 1`:

```
$ printf %s sk-test-rotated | daemoneye config set-secret models.default.api_key
…/config.toml:21:1: error: webhook.bogus_key_zz: unknown key `bogus_key_zz`
refused: config.toml is unchanged
exit=1
$ ls -la ~/.daemoneye/etc/secrets/
-rw------- 1 matt matt  26 Dec  7 14:56 models.lit.api_key
```

`models.default.api_key` is gone, and the config still names it. Required
behaviour 3 says "a refused plan, exits 1 and changes nothing". The
daemon's path does not have this bug. It plans first with
`plan_edit_with_pending_secret_file`, so a config error refuses before
any write, and its `undo` removes only a file that did not exist before
(`existed`, `dispatch_config_secret.rs:80-90`).

### 2. The echo-off byte test drives a test-only copy of the loop (major)

`the_echo_off_reader_handles_backspace_and_ctrl_c` calls `fold_byte`
(`config_cmd.rs:557`). `fold_byte` is `#[cfg(test)]` and has no
production caller. `read_secret_line_echo_off` (`config_cmd.rs:~510-550`)
keeps its own `match` on `0x03` / `0x7f` / `\r` / `\n`. If you delete
the production backspace or Ctrl-C arm, the test still passes. The
phase's Gotcha says: "A test drives the line reader through its
byte-handling function". That means the production reader goes through
that function.

### 3. `set_secret_reads_a_piped_value` does not call the piped reader (major)

Criterion 3 says: "the value-reading function, fed
`"sk-test-0123456789abcdef\n"` as non-terminal input, returns the value
without the newline". Instead, the test calls
`config::secret_store::typed_value` directly. That function already has
its own test (`trailing_line_endings_are_trimmed_and_empty_is_none` in
`secret_store_tests.rs`). `read_secret_line_piped` (`config_cmd.rs:496`)
reads `tokio::io::stdin()` and is never run by a test. If you remove its
`typed_value` call, or make it read only one chunk, the tests stay green.
`an_empty_value_cancels` has the same problem.

### 4. A CLI rotation says "nothing changed" and never reloads the daemon (minor)

When the key already names its file, `plan.diff` is empty. The CLI then
prints `nothing changed — <key> already names <file>` and returns before
`reload_running_daemon` (`config_cmd.rs:~432`). But the secret file was
just replaced. Secret files are read when the config loads
(`Secret::from_file`, `src/config/secret.rs`), so a running daemon keeps
the old value. Behaviour 3 says "Then, either way: … reloads a running
daemon". The daemon's own rotation path does reload
(`applied_text` → `format_edit_reload_report`).

Reproduced: with the file already referenced,
`printf %s sk-test-rotated2 | daemoneye config set-secret models.default.api_key`
printed `nothing changed — …`, and the file went from 12 to 16 bytes.

### 5. `holds_reference` is copied in two places (minor)

The same `holds_reference` function appears verbatim in
`src/cli/commands/config_cmd.rs:~456` and
`src/daemon/executor/dispatch_config_secret.rs:~126`. Required
behaviour 1 says the shared helpers live in `config`, "and nothing is
copied".

## What should happen

- `config set-secret` with a refused plan, or with a failed config
  write, leaves the secrets directory exactly as it was, including a
  file that existed before.
- The production echo-off reader and the piped reader run through the
  functions their tests call. A mutation of the production byte or trim
  handling turns a test red.
- A rotation through the CLI says the value was replaced, not that
  nothing changed, and reloads a running daemon.
- One `holds_reference`, in `config::secret_store` (or the shared
  module), used by both callers.

## Root cause

- Item 1: the CLI writes before it plans (`config_cmd.rs:~411` before
  `~424`). Its cleanup does not record whether the file existed, which
  the daemon path does.
- Items 2–3: the tests were written against test-only or adjacent
  functions, because the real readers take the process's stdin or tty
  directly (`tokio::io::stdin()`, `AsyncStdin::new()`). Nothing lets a
  test hand them the bytes.
- Item 4: `if plan.diff.is_empty() { …; return Ok(()) }` comes before
  the reload tail.
- Item 5: the function was copied, not moved.

## Definition of done

- [x] In a throwaway HOME (`H=$(mktemp -d)`, `HOME=$H`, never the real
      HOME): `daemoneye setup`; then
      `printf %s sk-test-0123456789abcdef | daemoneye config set-secret models.default.api_key`;
      then append `[webhook]` `bogus_key_zz = 1` to
      `$H/.daemoneye/etc/config.toml`; then
      `printf %s sk-test-rotated | daemoneye config set-secret models.default.api_key`
      exits 1, and afterwards
      `cat $H/.daemoneye/etc/secrets/models.default.api_key` prints
      `sk-test-0123456789abcdef`. (It FAILS on 816d359e: the file is
      gone.)
- [x] A unit test named
      `a_refused_plan_keeps_an_existing_secret_file` passes. It sets up a
      secrets file with a known value and a config holding an unrelated
      `Error`, runs the set-secret flow, and asserts the file still holds
      the old value.
- [x] `grep -n 'cfg(test)' -A1 src/cli/commands/config_cmd.rs | grep -c 'fn fold_byte'`
      prints `0`, and `read_secret_line_echo_off`'s body calls the byte
      function `the_echo_off_reader_handles_backspace_and_ctrl_c` calls.
- [x] `set_secret_reads_a_piped_value` and `an_empty_value_cancels` call
      the piped reading function (fed in-memory bytes as non-terminal
      input), not `typed_value` directly.
- [x] Rotating through the CLI (the key already names its file) prints
      no `nothing changed` and reaches the reload tail. In the throwaway
      HOME with no daemon, its output holds
      `the daemon is not running; the change applies when it starts`.
- [x] `grep -rn 'fn holds_reference' src | wc -l` prints `1`.
- [x] Phase criteria 1–10 still pass, including the four gates, the
      real-HOME `find … -newer` check and the `pgrep` check.

## Fix — 2026-12-07 (architect takeover)

- **Item 1.** `config set-secret` now runs in its own child module,
  `src/cli/commands/config_set_secret.rs`, in the daemon's order:
  1. `plan_reference` plans first with
     `plan_edit_with_pending_secret_file`, so a config with an error
     refuses before any value is read or written.
  2. `apply` stores the file through the new
     `config::secret_store::store_secret_file`, which keeps the file's
     previous bytes (zeroized).
  3. It re-plans strictly and writes config.toml.

  Any refusal after the write calls `StoredSecret::undo`, which restores
  the previous value or removes a file that was new. The daemon's
  `set_config_secret` uses the same undo. Before this fix it removed only a
  new file, so a refused rotation there also left the overwritten value in
  place.
- **Items 2–3.** The production readers are the tested functions:
  - `read_piped<R: AsyncRead>` is called with `tokio::io::stdin()`, and
    its tests feed it in-memory bytes.
  - `read_secret_line_echo_off` reads through
    `read_line_with(|| stdin.read_byte())`, which folds each byte with
    `fold_byte` (no longer `#[cfg(test)]`). The test drives
    `read_line_with` with a byte iterator.

  Backspace is 0x7f or 0x08, and Ctrl-D ends the line. The line buffer is
  `Zeroizing` on every path.
- **Item 4.** A rotation prints `Replaced the secret for <key> in <file>
  (config.toml already names it).`, then goes through the reload tail.
- **Item 5.** `holds_reference` lives once, in `config::secret_store`.
- **Also:** `asked_value` (daemon) returns the typed bytes unchanged. The
  `from_utf8_lossy` round trip is gone.
- **Mutation check.** Each of these mutations turned a test red:
  - removing the backspace `pop`;
  - making Ctrl-C continue;
  - skipping `typed_value` in `read_piped`;
  - removing the `undo` after a refused strict re-plan.
