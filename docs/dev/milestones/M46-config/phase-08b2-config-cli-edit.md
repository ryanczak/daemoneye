# Phase 08b2 — config-cli-edit: `daemoneye config get`, `set` and `unset`

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-06
**Depends on:** 08b1 (done)
**Estimated diff:** about +400 lines
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-06 — drafted (todo).
- 2026-12-06 — todo → done (hard_fail: NoProgressStall after 60 read-only turns with no edit; architect takeover).

## Goal

This phase adds the CLI half of design § 3.5's editing commands. All
three are thin wrappers:
- **`daemoneye config get KEY`** prints one effective value.
- **`daemoneye config set KEY VALUE`** edits `config.toml` through
  08b1's edit core.
- **`daemoneye config unset KEY`** does the same.

After `set` or `unset` writes the file, a running daemon reloads and
its report is printed. The AI tools (08c) reuse the same core.

## Architecture references

- `docs/design/m46-config.md` § 3.5.
- 08b1: `config::edit::{Edit, plan_edit, write_config_atomically, EditPlan, EditError}`.
  - `EditPlan` carries `candidate`, the masked `diff`, `reload` and
    `warnings`.
  - `EditError` is either `Invalid(reason)` or
    `Refused(Vec<Diagnostic>)`.
- 08a2: `config::show::show_lines(cfg, file_text, Some(key), false)`
  gives a key's effective lines, with secrets masked.
- `src/cli/commands/config_cmd.rs`: `ConfigCommands`, `run_config`,
  and the `process::exit(1)` convention.
- `src/cli/commands/reload.rs`: `run_reload`, i.e. `request_once(Request::Reload)`
  answered with `Response::Reloaded { applied, restart_required, warnings }`
  and printed through `format_reload`.

## Current state (what you cannot cheaply derive)

- **`run_config` is synchronous.** `set` and `unset` need the async IPC
  client for the reload.
  - Make `run_config` `async`.
  - Change the one `src/main.rs` arm to `.await`. That is the only
    `main.rs` change; the file is at 795 of its 800-line cap.
- **`crate::daemon::daemon_liveness().await`** returns
  `DaemonLiveness::NotRunning` when no daemon listens.
  - It is a report, never an authorization (CLAUDE.md invariant). Here
    it only chooses which message to print.
- `request_once` fails when it cannot connect.
- **Gotcha (M46 06a):** `tests/config_cli.rs`'s `TestHome` runs the
  binary with `HOME` set to a tempdir. Every new test uses it. No test
  may start a daemon or touch the real `~/.daemoneye`.

## Required behaviour

1. **`config get KEY`.**
   - Read the effective config the way `config show` does: a config
     with an `Error` prints the errors and exits 1.
   - Take `show_lines` for the key.
     - Exactly one leaf at `KEY`: print its value alone, with no path
       and no mark.
     - A table or section: exit 1 with
       ``KEY is a table; use `daemoneye config show KEY` ``.
     - No value: print `KEY: not set` to stderr and exit 1.
     - An unknown key: explain's error, exit 1.
   - A literal secret prints `"<secret>"`; an `{ env }` or `{ file }`
     secret prints its source table.
2. **`config set KEY VALUE` and `config unset KEY`.**
   - **Plan:** read `config_path()` (a missing file is `""`) and call
     `plan_edit`.
     - `Invalid` prints its reason to stderr and exits 1.
     - `Refused` prints each diagnostic and exits 1.
     - In both cases the file is untouched.
   - **Nothing changed:** an empty diff prints `nothing changed`, exits
     0 and writes nothing.
   - **Otherwise:**
     1. Print the masked diff and each warning.
     2. Print `takes effect: live (on reload)` or
        `takes effect: restart (at the next daemon start)` from
        `plan.reload`.
     3. Write with `write_config_atomically(path, current, &candidate)`.
        A failure prints the error and exits 1.
   - **Then the reload:**
     - With no daemon running, print `the daemon is not running; the
       change applies when it starts` and exit 0.
     - Otherwise send `Request::Reload`:
       - `Reloaded` prints `format_reload`'s report and exits 0;
       - an `Error` reply prints `config.toml was written, but the
         daemon refused the reload: <e>` and exits 1. The running
         daemon keeps its config; the file stays written.
   - **The value's text** is the edit core's: it parses as TOML or is
     taken as a plain string. A secret literal is refused by the core,
     so its value never reaches the file. Neither the refusal nor any
     other output echoes it.
   - **Pure renderers:** put the post-write message choice (not
     running / reloaded / refused) in a pure function over the reload
     outcome, so a unit test covers all three without a daemon.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/cli/commands/config_cmd.rs`
- `src/main.rs` (the one `.await`)
- `tests/config_cli.rs`
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. `run_config` async and the `main.rs` arm.
2. `get`.
3. `set` and `unset` with the pure reload renderer and its unit tests.
4. The `tests/config_cli.rs` cases.
5. The gates.

## Acceptance criteria

1. `cargo test --lib -- config_cmd::` passes. It includes at least 3
   new tests, covering the three reload outcomes.
2. `cargo test --test config_cli` passes and covers each of the
   following, all against the binary under a temporary `HOME` with no
   daemon:
   - `config set webhook.port 9501` exits 0 and prints the diff and
     `the daemon is not running`. Afterwards `config get webhook.port`
     prints `9501`, and the file still holds its `#:schema` line and
     its comments;
   - `config set webhook.port notaport` exits 1 and leaves the file
     byte-identical;
   - `config set models.default.api_key sk-cli-literal-XYZ` exits 1,
     and neither its output nor the file contains
     `sk-cli-literal-XYZ`;
   - `config set models.default.api_key '{ env = "ANTHROPIC_API_KEY" }'`
     exits 0, after which `config get models.default.api_key` prints
     `{ env = "ANTHROPIC_API_KEY" }`;
   - `config unset webhook.port` exits 0, and a second unset exits 1;
   - `config get webhook` exits 1 naming `config show`;
   - `config get no.such.key` exits 1.
3. **Real-HOME check:**
   `touch /tmp/de-08b2-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-08b2-marker`
   prints nothing.
4. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* README.md CLAUDE.md src/config`
   prints nothing at the end of the phase. `git diff HEAD -- src/main.rs`
   shows only the `.await` line, and `wc -l < src/main.rs` prints at
   most 800.
5. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`.
6. After `cargo test`, `pgrep -af '^/home/matt/src/daemoneye/target'`
   prints nothing.

## Test plan

- **Unit tests in `config_cmd.rs`** for the reload renderer's three
  outcomes.
- **`tests/config_cli.rs`** as acceptance criterion 2. Seed the temp
  `HOME` with one run first, so the starter config, with its
  `#:schema` line, exists.

## Authorizations

- None beyond the closed file list. No new dependencies.

## Out of scope

- The AI tools and `edit_file` (08c).
- Setting a secret's value (08d).
- An interactive confirmation for `set`: the user typed the command,
  and a refused candidate never writes.

## Spec

1. **Break down** — read this doc, `src/config/edit.rs` (the public
   items only), `src/cli/commands/config_cmd.rs` and
   `src/cli/commands/reload.rs`; write a task breakdown into the Update
   Log.
2. **Implement** — Required behaviour 1–2, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–6.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log

### Update — 2026-12-06 (escalation)

**Lever:** session takeover (assist 1 of 3). The run ended `hard_fail`
(`NoProgressStall`, 60 consecutive read-only turns) with no edit and no
status flip. The architect implemented the phase directly.

### Update — 2026-12-06 (review: takeover, done)

- **`run_config` is `async`.** The `src/main.rs` arm gains `.await`;
  that is the only `main.rs` change, and the file is still 795 lines.
- **`config get KEY`:**
  - Reads the effective config through `effective_config_or_exit`,
    which is now shared with `show`.
  - A leaf with one line prints its value alone.
  - An unset leaf prints `KEY: not set` to stderr and exits 1.
  - A table, which `explain` reports by its non-empty `keys`, exits 1
    naming `config show KEY`.
- **`config set KEY VALUE` / `config unset KEY`** go through
  `run_config_edit`:
  1. `plan_edit`, where `Invalid` or `Refused` exits 1 and leaves the
     file unchanged;
  2. `nothing changed` on an empty diff;
  3. the masked diff, the warnings and the `takes effect:` line;
  4. `write_config_atomically`;
  5. `reload_running_daemon`. It uses `daemon_liveness` only to choose
     the not-running message; otherwise it sends `Request::Reload`.
  - `reload_message` is the pure renderer of the three outcomes.
- **Evidence:**
  1. `cargo test --lib -- config_cmd::` gave `test result: ok. 7 passed; 0 failed`,
     including the 3 new reload-outcome tests.
  2. `cargo test --test config_cli` gave `test result: ok. 16 passed; 0 failed`,
     with the five new set/unset/get tests covering every criterion-2
     case.
  3. The real-HOME `find -newer` marker check printed nothing.
  4. The preservation diff-stat (Cargo, allowlists, README.md,
     CLAUDE.md, `src/config`) printed nothing. The `src/main.rs` diff
     is the one `.await` line, and `wc -l` gives 795.
  5. Gates:
     - `cargo fmt --all -- --check` is clean;
     - clippy with `-D warnings` is clean;
     - `cargo test` exits 0, with 16 `test result: ok` and no `FAILED`.
  6. `pgrep -af '^/home/matt/src/daemoneye/target'` printed nothing.
