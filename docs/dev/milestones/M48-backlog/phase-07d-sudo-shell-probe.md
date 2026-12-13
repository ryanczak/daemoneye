# Phase 07d — sudo-shell-probe: trust the clock, check at the edge, show it

**Milestone:** M48 — Issue backlog
**Status:** todo
**Drafted:** 2026-12-12
**Depends on:** phase 07c (done)
**Estimated diff:** about +260 / −20 lines (half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-12 — drafted (todo). This is the second half of #26.

## Goal

GitHub issue #26 (M48 decision 10). Phase 07c routes a sudo command to
the session's shell whose sudo record is inside `[shells] sudo_window`,
judged by the clock alone. sudo's own timeout may differ from the window,
so near the end of the window the clock is a guess. This phase:
- checks with a non-interactive `sudo -n true` before trusting a record
  near or past the window's end;
- shows the live-sudo shell to the model, in `list_shells` and in the
  `[SHELLS]` context block.

## Architecture references

- `src/shell/session.rs`: `live_sudo_shell_for_owner(reg, owner, host,
  now_unix, window_secs)` from phase 07c. It filters the reuse rule's
  candidates to in-window records, sorts them most recent first, and
  returns the first that is idle at a prompt.
- `src/shell/registry.rs`: `set_sudo_ok(reg, id, unix)` and
  `ShellRecord.sudo_ok_unix`.
- `src/shell/client.rs`: `run_command(sock, cmd, shell_name, timeout) ->
  anyhow::Result<CommandOutcome>`. It runs one marker-wrapped command,
  and `CommandOutcome.exit_code` is its real exit code.
- `src/daemon/executor/knowledge/shell.rs`:
  - `ShellRow` and `collect_row`;
  - `format_shell_rows`, the `list_shells` text;
  - `format_shell_context`, the `[SHELLS]` / `[DEFAULT SHELL]` block,
    and `default_shell_for`.

## Required behaviour

1. **The edge.** Let `edge = min(60, window / 2)` seconds and `age = now -
   sudo_ok_unix`. A candidate in `live_sudo_shell_for_owner` is:
   - **trusted** when `age < window - edge`. It is chosen on the clock, as
     today, with no probe.
   - **at the edge** when `window - edge <= age < 2 * window`. Once it is
     idle at a prompt, `sudo -n true` is run in it.
     - Exit 0: `set_sudo_ok(now)` (sudo renewed its own timer), and choose
       the shell.
     - Any other result, a timeout included: clear the record and go on
       to the next candidate.
   - **expired** when `age >= 2 * window`. Clear the record without a
     probe, and skip it.

   The order stays most recent first. Add a `clear_sudo_ok(reg, id)`
   beside `set_sudo_ok`.
2. **A testable probe.** The decision takes the sudo check as a
   parameter, for example
   `live_sudo_shell_with(reg, owner, host, now, window, sudo_ok: F)` where
   `F: FnMut(ShellId) -> Fut` and `Fut: Future<Output = bool>`.
   `live_sudo_shell_for_owner` keeps its signature and passes the real
   check:
   - `crate::shell::run_command(&launch::socket_path(id.as_str()),
     "sudo -n true", &marker, Duration::from_secs(5))`, where the marker
     is the shell's `shell_marker_name(record)`;
   - true only on `Ok(outcome)` with `outcome.exit_code == 0`.

   `sudo -n` never prompts. The probe is never sent through the prompt
   path.
3. **Shown in `list_shells`.**
   - `ShellRow` gains a `sudo_live: bool`. The collectors set it from the
     record against `crate::config::current().shells.sudo_window` and the
     current time, by the clock alone (formatting does no I/O).
   - `format_shell_rows` adds ` [sudo]` to a live row's flags.
   - The `list_shells` description in `src/ai/tools/defs.rs` and its row
     in `CLAUDE.md` list `sudo` among the flags.
4. **Shown in `[SHELLS]`.**
   - `format_shell_context` adds ` [sudo]` to a live row.
   - When the owner has a live-sudo shell on `HostId::Local` that is not
     busy, by the same tests `default_shell_for` uses, a line follows the
     `[DEFAULT SHELL]` line:
     `[SUDO SHELL] sN — a sudo command with no shell argument lands here`.
   - With several such shells, name the one with the most recent record.
   - No line appears when there is none.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/shell/session.rs` and `src/shell/session_tests.rs`.
- `src/shell/registry.rs`: `clear_sudo_ok`. `src/shell/mod.rs`: its
  re-export.
- `src/daemon/executor/knowledge/shell.rs`, and the tests beside it that
  build `ShellRow` literals. There are 8 literals; the compiler names
  them once the field exists, and each gets `sudo_live: false`.
- `src/ai/tools/defs.rs`: the `list_shells` description only.
- `CLAUDE.md`: the `list_shells` row only.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. `clear_sudo_ok`, then `live_sudo_shell_with` taking the check
   parameter. `live_sudo_shell_for_owner` delegates to it. Write
   `live_sudo_shell_probes_a_record_at_the_edge` first, against a body
   that never calls the check. Run it, and paste its red `test result:`
   line **as your own tool output printed it**. Then the rule and the
   other session tests.
2. `ShellRow.sudo_live`. Run `cargo build`, and add `sudo_live: false` at
   every literal it names. Then the two formatters and their tests.
3. The two docs.

**Facts (verified at 57ee7821).**
- **The 07c rule** collects `(ShellId, u64)` pairs from
  `reuse_candidates` inside one `with_shells`, then
  `sort_by_key(|(_, t)| Reverse(*t))`. It then calls
  `probe_foreground(reg, &id, PROBE_TIMEOUT).await == Foreground::Prompt`
  on each in turn. Today it keeps only `now - t < window` pairs; widen
  that to `< 2 * window` and classify each pair.
- **Session tests.** `session_tests.rs` has
  `live_sudo_shell_prefers_the_most_recent_sudo` and its siblings, built
  from `spawn_in_process_host(id)` and `ShellRecord` literals with
  `sudo_ok_unix: Some(now - age)`. A test's check closure can count its
  calls and return a fixed answer, so no test runs a real `sudo`.
- **The knowledge module.**
  - `collect_row(record: &ShellRecord) -> ShellRow` is mapped over
    `store.values()` in three places in `shell.rs`.
  - Its formatters are pure and take `now_unix`.
  - `default_shell_for(rows, owner_key)` is the model for picking the
    `[SUDO SHELL]` row: not busy, not dedicated, not exited, the same
    owner, `HostId::Local`.
- **The config.** `crate::config::current().shells.sudo_window.get().as_secs()`.

**Gotchas.**
- **No real sudo in a test.** Drive the edge through the check
  parameter. The production check runs only in the daemon.
- **No new `#[allow]`**, `too_many_arguments` included. Group the
  arguments if a signature grows too long.
- **A red line must come from your own tool output.** Earlier phases
  pasted red lines that no tool run printed.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in live_sudo_shell_trusts_a_fresh_record_without_probing live_sudo_shell_probes_a_record_at_the_edge live_sudo_shell_clears_a_record_the_probe_refuses live_sudo_shell_clears_an_expired_record_without_probing list_shells_flags_the_live_sudo_shell shell_context_names_the_sudo_shell shell_context_has_no_sudo_line_without_one; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - The trust test asserts the check was never called.
   - The edge test asserts it was called once, the shell was chosen, and
     the record was renewed to `now`.
   - The refuse test asserts the shell was not chosen and its record is
     `None`.
   - The expired test asserts the check was never called and the record
     is `None`.
   - The formatter tests use hand-built rows.
2. **Mutation check.** Make the rule treat an edge record as trusted (no
   check). `live_sudo_shell_clears_a_record_the_probe_refuses` then fails.
   Restore it, and paste both `test result:` lines as your tool output
   printed them.
3. **Preservation:**
   - `git diff --stat 57ee7821 -- Cargo.toml Cargo.lock tests/ src/cli/ src/main.rs src/ipc.rs src/config/ src/daemon/executor/dispatch_foreground.rs src/daemon/executor/shell_exec.rs`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- The rule's tests, in `session_tests.rs`, with a counting check closure.
- The formatters' tests, beside the existing `format_shell_rows` and
  `format_shell_context` tests, with hand-built rows.

## Authorizations

- `clear_sudo_ok`, and a `sudo_live` field on `ShellRow`.
- A `sudo -n true` command run by the daemon in a chat session's shell
  before the approval prompt, only for a sudo command and only at the
  window's edge. It is non-interactive and never prompts.
- No new dependency, no config key, no IPC change, no new AI tool.

## Out of scope

- Ghost shells, background (`wait: false`) runs, and named-host connect
  flows.
- The prompt prose in `sre.toml` (phase 08).

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–4, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log
