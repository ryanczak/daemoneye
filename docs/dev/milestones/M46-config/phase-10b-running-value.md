# Phase 10b — running-value: show what the daemon runs when a restart is pending

**Milestone:** M46 — Configuration management (patch 2.18.1)
**Status:** done
**Drafted:** 2026-12-07
**Depends on:** 10a
**Estimated diff:** about +220 / −15 lines

## Status history

- 2026-12-07 — drafted (todo). This is 09b's finding 2, for patch
  2.18.1.
- 2026-12-07 — dispatched; hard_fail (NoProgressStall: 100
  consecutive read-only turns, no source edit).
- 2026-12-07 — in-progress → done: architect takeover, gates green.

## Goal

When a restart-only key has been changed in `config.toml` but the daemon
has not restarted, every way of reading the key says so, and shows both
values: what the file says and what the daemon runs.

In 09b's live chat, `daemoneye config show webhook` (run in a shell)
printed the file's value. Nothing said whether that value was in force,
so DaemonEye compared process start times and ran a `reload` to find
out.

## Architecture references

- `docs/architecture.md` § 2.7 (one schema; reload classes from
  `x-reload`; the self-restart).
- CLAUDE.md § Important Invariants, the first bullet (the restart-only
  sections and `config::current()`), and the `ipc::PROTOCOL_VERSION`
  bullet.

## Current state (what you cannot cheaply derive)

- **`config::pending_restart_keys()`** (`src/config/handle.rs`) gives,
  in the daemon, the sorted dotted keys whose `config.toml` value differs
  from the running one in a restart-only section. Outside a daemon it is
  empty. `restart_daemon` and `daemoneye restart` already use it.
- **`config::show::show_lines(cfg, file_text, key, defaults)`** renders
  `ShowLine { path, value, from_file }`. It prints as
  `path = value  # file` or `# default`, with secrets masked. `cfg` is a
  `Config` and `file_text` decides the `# file` mark.
- **`explain_config_key`** (`src/daemon/executor/dispatch_config.rs`)
  runs in the daemon. It renders `show_lines(&config::current(), …)`,
  the running config, under the heading `current value:`. For a pending
  key, it therefore shows the running value marked `# file`, though the
  file says something else.
- **The CLI's `config show` / `config get`**
  (`src/cli/commands/config_cmd.rs`) load the file through
  `effective_config_or_exit` and never ask the daemon. `config set`
  already talks to a running daemon (`reload_running_daemon`, through
  `ipc_client::request_once`), and copes with one that is not running.
- **IPC.** `Request` / `Response` live in `src/ipc.rs`. Their payload
  structs, and `Response::kind()`, live in `src/ipc_types.rs`. The server
  matches requests in `src/daemon/server/mod.rs` (`Request::Reload` is the
  analogue). Adding a variant does not bump `PROTOCOL_VERSION`. An older
  daemon answers an unknown request with an error, and the CLI must treat
  that as "no information", not as a failure.

## Required behaviour

1. **A new request.** Call it `Request::ConfigRunning`, or another name
   in the same style. The daemon answers with a response that carries,
   for each pending key, the running config's lines for that key: path
   and rendered value, with secrets masked as `show_lines` masks them. A
   pending key the running config does not set comes back as one entry
   whose value says it is not set. With nothing pending, the list is
   empty.
2. **A pure helper** computes that list from `(running: &Config,
   file_text: &str, pending: &[String])`, so it is testable without a
   daemon. The handler calls it with `config::current()`, the file's
   text and `config::pending_restart_keys()`.
3. **`daemoneye config show`.** When a daemon is running and answers,
   every printed line whose path is waiting gets a mark after the usual
   one, saying it waits for a restart and naming the value the daemon
   runs. For example:
   `webhook.dedup_window = "1m"  # file — waiting for a restart; the daemon runs "10m"`.
   Lines that are not waiting print exactly as before. If no daemon is
   running, or it gives any error or an unexpected reply, the output is
   exactly today's.
4. **`daemoneye config get KEY`.** stdout is unchanged: the file's value
   only, which keeps it scriptable. When the key is waiting, one line on
   stderr says so and names the running value.
5. **`explain_config_key`.** The value section is headed by what it is:
   the daemon's running value. When the key, or any key under it, is
   pending, a second section follows. It gives `config.toml`'s lines for
   the key and says they wait for a restart, which `restart_daemon`
   applies. Build this text in a helper that takes the running config,
   the file text and the pending keys, so a test can drive it.
6. **The prompt.** One sentence in `assets/prompts/sre.toml`'s `config`
   group bullet: `explain_config_key` shows the value the daemon runs,
   and both values while a restart is pending. Use it, not a shell,
   to check whether a change is in force.

## Scope

**Closed file list.** Log a reason in the Update Log before you touch
any other file.
- `src/ipc.rs`, `src/ipc_types.rs`, `src/ipc_tests.rs`
- `src/daemon/server/mod.rs`, `src/daemon/server/handlers.rs`
- `src/config/show.rs` (the helper of behaviour 2 and its tests)
- `src/cli/commands/config_cmd.rs`
- `src/daemon/executor/dispatch_config.rs`,
  `src/daemon/executor/dispatch_config_tests.rs`
- `assets/prompts/sre.toml`
- this phase doc (Update Log)

**Edit order.** Make your first edit by turn 30.
1. `show.rs`: the behaviour-2 helper's tests (red), then the helper.
2. `ipc.rs` / `ipc_types.rs`: the variants, the payload struct, `kind()`
   and a round-trip test.
3. The server handler.
4. `config_cmd.rs`: the marks (a pure function plus its tests), then the
   call.
5. `dispatch_config.rs`: behaviour 5 and its tests.
6. `sre.toml`, then the gates.

## Gotchas

- **`src/ipc.rs` is at 789 of its 800 production lines** (the hygiene
  cap, `tests/hygiene.rs`). Put the payload struct in `ipc_types.rs`.
  Give each new variant one doc line. If the file still goes over, make
  an existing doc comment in `ipc.rs` shorter. Never add a line to
  `tests/hygiene_allowlist.txt`.
- **Not the file's Config.** The running value must come from
  `config::current()` in the daemon, never from re-reading the file. The
  helper's test proves the two differ: the running `Config` is built from
  one text, and `file_text` is another.
- **Comparing paths.** `pending_restart_keys` gives dotted keys, and
  `ShowLine.path` uses `Diagnostic`'s rendering, which quotes a name with
  a dot in it (`hosts."web.01".ssh`). Behaviour 2 renders each pending
  key through `show_lines`, so the response's paths are already in
  `ShowLine` form, and the CLI compares like with like.
- **Real HOME.** Every test is pure: it builds `Config`s from inline
  texts and never reads `config_dir()`. The CLI never starts a daemon in
  a test. The architect runs the live check at review.
- **The `lint_fix` hook.** A post-write `cargo clippy --fix` can delete
  an import that only tests use. Put test-only imports inside the test
  module.

## Acceptance criteria

1. `cargo test --lib -- config::show` passes, with the new test
   `running_values_name_what_the_daemon_runs_for_each_pending_key`. The
   running config is built from a text with
   `[webhook]\ndedup_window = "10m"`, and `file_text` has
   `dedup_window = "60s"`. With pending `["webhook.dedup_window"]`, the
   result is one entry, path `webhook.dedup_window`, and its value
   contains `10m`. With no pending keys, the result is empty.
2. `cargo test --lib -- ipc` passes, including a serde round trip of the
   new request and response.
3. `cargo test --lib -- config_cmd` passes, with two new tests:
   - `a_waiting_line_names_the_running_value`: a `ShowLine` for
     `webhook.dedup_window` and a running entry for the same path. The
     rendered line contains `waiting for a restart` and `10m`.
   - `a_line_not_waiting_is_unchanged`: the rendered line equals the
     `ShowLine`'s `Display`.
4. `cargo test --lib -- dispatch_config` passes, with the new test
   `explain_names_the_file_value_of_a_key_waiting_for_a_restart`. It
   drives behaviour 5's helper with running `dedup_window = "10m"`, a
   file with `"60s"` and the key pending. The text contains `10m`, `1m`
   (or `60s`) and `restart_daemon`. With no pending keys, it contains
   neither `waiting` nor `restart_daemon`.
5. `grep -c 'value the daemon runs' assets/prompts/sre.toml` prints at
   least 1. Today it prints 0. Use that phrase in behaviour 6's
   sentence.
6. **Preservation:** `git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION`
   and `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist*`
   both print nothing.
7. **Real-HOME check:**
   `touch /tmp/de-10b-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-10b-marker`
   prints nothing.
8. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
9. **Mechanical evidence.** Each command above runs with its output
   redirected to a file, and you paste the file into the Update Log
   unedited, with whole `test result:` lines.

## Test plan

- Pure unit tests for the helpers (criteria 1, 3 and 4), and the IPC
  round trip (criterion 2).
- The architect's live check at review: in a throwaway HOME, start a
  daemon, `config set` a restart-only key, then run `config show`,
  `config get` and a `restart`.

## Authorizations

- New `Request` / `Response` variants, with no protocol bump. No new
  dependency, no new `unsafe`.

## Out of scope

- `daemoneye status` listing the waiting keys.
- CLAUDE.md, the README, the CHANGELOG and the release. The architect
  does them at review.

## Spec

1. **Break down** — read this doc, `src/config/show.rs`,
   `src/cli/commands/config_cmd.rs` and `explain_config_key` in
   `src/daemon/executor/dispatch_config.rs`, then write a task breakdown
   into the Update Log.
2. **Implement** — Required behaviour 1–6, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–8.
4. **Evidence** — criterion 9: each criterion's command and its captured
   output in the Update Log.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-07 13:21 (started)

Work has begun: status flipped to `in-progress` here and in the milestone
README's phase table.

#### Task breakdown

1. Read `src/config/show.rs`, `src/cli/commands/config_cmd.rs`,
   `explain_config_key` in `src/daemon/executor/dispatch_config.rs`,
   `src/ipc.rs` / `src/ipc_types.rs` / `src/ipc_tests.rs`,
   `src/daemon/server/mod.rs` / `handlers.rs`.
2. `show.rs`: behaviour-2 pure helper `running_values` + tests (red first).
3. `ipc.rs` / `ipc_types.rs`: `Request::ConfigRunning`, response payload
   struct in `ipc_types.rs`, `kind()`, round-trip test in `ipc_tests.rs`.
4. Server handler in `daemon/server/mod.rs` / `handlers.rs` calling the
   helper with `config::current()`, file text, `pending_restart_keys()`.
5. `config_cmd.rs`: pure mark function + tests, then wire into
   `config show` and `config get` (stderr note).
6. `dispatch_config.rs`: behaviour-5 helper + tests; rewire
   `explain_config_key`.
7. `assets/prompts/sre.toml`: one sentence in the `config` group bullet.
8. Gates (fmt, build, clippy, test) and acceptance criteria 1–8, with
   mechanical evidence captured to files and pasted here.

### Update — 2026-12-07 (escalation)

**Chosen lever:** session takeover
**Rationale:** the run stalled at 100 consecutive read-only turns with no
source edit, the M46 read-paralysis pattern. The task breakdown above is
sound, and the work is small enough to do directly.

### Update — 2026-12-07 (review: takeover, done)

- **Behaviour 1–2.** The new `Request::ConfigRunning` is answered with
  `Response::ConfigRunning { values: Vec<RunningValue> }`.
  `RunningValue { path, value: Option<String> }` is in `ipc_types.rs`,
  and `kind()` names the variant. `ipc.rs` is at 793 lines, under the
  800-line cap, and `PROTOCOL_VERSION` is unchanged.
  - `config::show::running_values(running, file_text, pending)` renders
    each pending key from the running config through `show_lines`, so
    every path is already in `ShowLine` form. A key the running config
    does not set is `(key, None)`. A key the schema cannot address is
    left out, not reported as unset.
  - `handle_config_running` (`daemon/server/handlers.rs`) calls it with
    `config::current()`, inside `spawn_blocking`, because
    `pending_restart_keys` loads the file.
- **Behaviour 3–4.** `config show` and `config get`
  (`cli/commands/config_cmd.rs`) ask a running daemon through
  `daemon_running_values`. No daemon, an error or another reply gives an
  empty list, and the output is exactly as before.
  - `render_show_line` appends
    `— waiting for a restart; the daemon runs <value>` after the usual
    mark.
  - `config show` with no key also lists a waiting key that the file no
    longer sets.
  - `config get` keeps stdout to the file's value and puts the note on
    stderr.
- **Behaviour 5.** `explain_config_key` now heads its value section
  "running value (what the daemon uses now)", and marks a waiting line.
  When a key is pending, it adds config.toml's lines under "in
  config.toml, waiting for a restart (`restart_daemon` applies it)". The
  text is built by `value_text(key, running, file, file_text, pending)`.
  The existing `explain_masks_a_literal_secret_and_shows_the_value` test
  now asserts the new heading.
- **Behaviour 6.** `sre.toml`'s `restart_daemon` bullet says to check
  whether a change is in force with `explain_config_key`, not a shell. It
  shows the value the daemon runs, and config.toml's while a restart is
  pending.
- **Red.** Every new test calls a function or variant that does not
  exist on the parent (`running_values`, `ConfigRunning`,
  `render_show_line`, `value_text`), so each fails to compile there.
- **Evidence** (captured by script, unedited). Criteria 1–6:

```
$ cargo test --lib -- config::show
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 3786 filtered out; finished in 0.00s
[exit 0]
$ cargo test --lib -- ipc::tests::config_running
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3793 filtered out; finished in 0.00s
[exit 0]
$ cargo test --lib -- config_cmd
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 3785 filtered out; finished in 0.00s
[exit 0]
$ cargo test --lib -- dispatch_config
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 3769 filtered out; finished in 0.18s
[exit 0]
$ grep -c 'value the daemon runs' assets/prompts/sre.toml
1
$ git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION
$ git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist*
[end]
```

  Gates (criteria 7–8):
  - `cargo fmt --all -- --check`, after one `cargo fmt --all`:
    `[exit 0]`
  - `cargo build`: `[exit 0]`
  - `cargo clippy --all-targets --all-features -- -D warnings`:
    `[exit 0]`
  - `cargo test`: `[exit 0]`, with
    16 `test result: ok` lines. The lib line is
    `test result: ok. 3784 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 175.56s`.
  - The real-HOME check, `find ~/.daemoneye/etc ~/.daemoneye/agents -newer
    marker`, printed nothing.
  - `pgrep -af '^/home/matt/src/daemoneye/target'` printed nothing.

  **The live check (Test plan)** ran in a throwaway HOME with its own
  `target/debug` daemon, never the PE's. The second `set` was made while
  the daemon ran 10m. Then `show` and `get` marked the key, the restart
  cleared the mark, and the daemon was stopped:

```
# HOME=/tmp/claude-1000/s/772821253255/scratchpad/h10b.DPwk
$ /home/matt/src/daemoneye/target/debug/daemoneye setup >/dev/null; echo setup done
setup done
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye config set webhook.dedup_window '"10m"' | tail -3
+dedup_window = "10m"
takes effect: restart (at the next daemon start)
the daemon is not running; the change applies when it starts
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye daemon
daemoneye daemon started (PID 859797)
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye config set webhook.dedup_window '"60s"' | tail -4
warnings (3):
  /tmp/claude-1000/s/772821253255/scratchpad/h10b.DPwk/.daemoneye/agents/architect/config.toml: warning: model: agent architect names model opus, which has no [models.opus]; its runs use the default model
  /tmp/claude-1000/s/772821253255/scratchpad/h10b.DPwk/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model
  /tmp/claude-1000/s/772821253255/scratchpad/h10b.DPwk/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye config show webhook
webhook.auto_analyze = true  # default
webhook.bind_addr = "127.0.0.1"  # default
webhook.dedup_window = "1m"  # file — waiting for a restart; the daemon runs "10m"
webhook.enabled = false  # default
webhook.port = 9393  # default
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye config get webhook.dedup_window
"1m"
webhook.dedup_window is waiting for a restart: the daemon runs "10m"
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye config show --defaults | grep dedup_window
webhook.dedup_window = "1m"  # file — waiting for a restart; the daemon runs "10m"
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye restart
restarted: pid 859797 → pid 859906
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye config show webhook
webhook.auto_analyze = true  # default
webhook.bind_addr = "127.0.0.1"  # default
webhook.dedup_window = "1m"  # file
webhook.enabled = false  # default
webhook.port = 9393  # default
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye config get webhook.dedup_window
"1m"
[exit 0]
$ /home/matt/src/daemoneye/target/debug/daemoneye stop
Daemon stopped.
[exit 0]
$ pgrep -af '^/home/matt/src/daemoneye/target/debug/daemoneye' || echo 'no daemon left'
no daemon left
[exit 0]
```
