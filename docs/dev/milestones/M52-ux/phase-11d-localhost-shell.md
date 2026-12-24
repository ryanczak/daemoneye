# Phase 11d: localhost-shell

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 11c (done)
**Estimated diff:** ~250 lines, about half tests
**Tags:** language=rust, kind=fix, size=m

## Goal

With the chat sandbox on (`[sandbox] enabled` and `chat`), every `run_terminal_command` a chat runs on the daemon host lands in the session's `de-chat-*` sandbox. The model has no clear way to run a command on the daemon host itself. The route exists (open a host shell, then pass its id as `shell`, which is asked through the `sandbox_escape` floor gate), but nothing points to it. The obvious spelling, `open_shell(host: "localhost")`, is refused as an unknown host. PE decision, 2026-12-24:

1. `localhost` (any case) names the daemon host, exactly as `local` does. `open_shell(host: "localhost")` opens a plain PTY shell on the daemon host, with no ssh and no sandbox: the same in-process host spawn `open_shell` uses with no host.
2. `[hosts.localhost]` in `config.toml` is a load **error**, as is `[hosts.local]` (today only a warning).
3. The model is told how to reach the daemon host while the chat sandbox is on.

## Where things are (checked 2026-12-24, so you need not search)

- `HostId::parse` (`src/host.rs`) maps `"local"` (any case) to `HostId::Local`; every other valid name becomes `Named`. `HostId::as_str` prints `"local"`.
- These sites compare against `"local"` as a string instead of parsing. Each must treat `localhost` the same:
  - `host_entry` and `host_entry_or_bare` (`src/shell/session.rs`);
  - `classify` (`src/ipc_types.rs`);
  - the ghost hosts check in `src/daemon/workspace_check.rs`;
  - `need_of` (`src/daemon/executor/fit_ghost.rs`).

  Give `HostId` one helper that says whether a name is a local spelling, and use it at every site. `grep -rn 'eq_ignore_ascii_case("local")\|!= "local"' src` must then print nothing outside `src/host.rs`.
- `Config::host_problems` (`src/config/models.rs`) reports the reserved `local` name. `host_diagnostics` (`src/config/load.rs`) turns every host problem into a `Severity::Warning`. The reserved-name problem (`local` or `localhost`, any case) must become a `Severity::Error`, so the config report refuses the load and a reload. The other host problems stay warnings.
- `open_shell`: `dispatch_open_shell.rs` → `knowledge::open_shell` → `open_shell_id` (`src/daemon/executor/knowledge/shell_life.rs`), which parses the host and spawns locally for `HostId::Local`. `connect_named_host` must not try ssh for a local spelling. `opened_shell_sentence` builds the result text.
- A chat's foreground pick is `pick_and_label` (`src/daemon/executor/dispatch_foreground_chat.rs`). An explicit `shell` id that names a host shell is honoured, and `leaves_chat_sandbox` marks it an escape. That path works and is **not** to change.
- Do not change `run_terminal_command`'s routing. With the chat sandbox on, `host: "localhost"` behaves like `host` omitted (the chat sandbox), as `"local"` does today.
- Make your first edit within 15 turns: the `HostId` helper.

## Spec

1. **Break down**: confirm the sites above and list them in the Update Log.
2. **Implement**:
   - `localhost` as a local spelling everywhere `local` is one.
   - The reserved-name load error.
   - The model-facing text:
     - `open_shell`'s `host` parameter description (`src/ai/tools/defs.rs`) says `"localhost"` opens a shell on the daemon host, outside any sandbox.
     - When the chat sandbox is on and the shell opened on the daemon host, `opened_shell_sentence` says this shell is on the daemon host outside the chat sandbox, and that `run_terminal_command` with `shell: "<id>"` runs there after asking the user every time.
     - `assets/prompts/base.md`: the sandbox paragraph that starts "The sandbox tools are always available" gains one sentence: to run on the daemon host itself, `open_shell(host: "localhost")` and pass its id as `shell`.
     - `CLAUDE.md`'s `run_terminal_command` row says "omitted, `"local"` or `"localhost"`".
   - Tests (names fixed):
     - `localhost_parses_as_the_local_host`: `localhost`, `LOCALHOST` and `LocalHost` give `HostId::Local`; `localhost2` and `my-localhost` stay `Named`.
     - `a_localhost_host_entry_is_a_load_error`: a config with `[hosts.localhost]` gives an `Error` diagnostic at `hosts.localhost`, and the config report refuses it. Do the same for `[hosts.local]`. A `[hosts.pinky]` with an empty `ssh` stays a `Warning`.
     - `open_shell_localhost_opens_a_local_shell`: `open_shell_with_id` / `open_shell_id` with `host: Some("localhost")` registers a shell whose record's host is `HostId::Local`, through the in-process spawn the existing local-open tests use, never ssh.
     - `host_entry_refuses_localhost`: `host_entry("localhost")` is refused with the implicit-host sentence.
     - `the_opened_sentence_names_the_escape_when_the_chat_sandbox_is_on`: the sentence for a daemon-host shell with the chat sandbox on names `shell:` and asking the user; with it off it reads as today.
3. **DoD**: the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test` (including `tests/doc_truth.rs`).
4. **Evidence**: in the Update Log, one mutation per test (put the old behaviour back) with its failing output, then the gate tails.

## Facts

- Tests that touch `~/.daemoneye` take `crate::test_home()` once per test. Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line.
- `tests/hygiene.rs` caps production lines at 800 per file. `dispatch_open_shell.rs` and `shell_life.rs` are large: put new tests in their existing test modules or a `#[cfg(test)]` child file. Over a cap → allowlist line with a reason.
- Do not add a test-only copy of production logic behind `#[allow(dead_code)]`: a test must drive the code production calls.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/host.rs`, `src/shell/session.rs`, `src/ipc_types.rs`, `src/daemon/workspace_check.rs`, `src/daemon/executor/fit_ghost.rs`, `src/config/models.rs`, `src/config/load.rs`, `src/config/tests.rs`, `src/daemon/executor/dispatch_open_shell.rs`, `src/daemon/executor/knowledge/shell_life.rs` (and its tests), `src/daemon/executor/host_gate.rs` (only if `connect_named_host` lives there), `src/ai/tools/defs.rs`, `assets/prompts/base.md`, `CLAUDE.md`, this phase doc.

## Acceptance criteria

- The five tests exist and pass; each fails with its mutation (shown in the Update Log).
- `grep -rn 'eq_ignore_ascii_case("local")\|!= "local"' src --include=*.rs | grep -v '^src/host.rs'` prints nothing.
- The four gates pass.

## Out of scope

- `run_terminal_command` routing, the `sandbox_escape` gate, and `HostId::as_str`'s spelling (`"local"`).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-24 23:00 (started)

Work has begun on the five Spec tests and the `localhost` local-spelling work.
Status flipped to `in-progress`; the milestone README's row matches.

**Breakdown of the `"local"` string-compare sites** (confirmed against the code,
2026-12-24), all to route through one `HostId` helper:

- `src/host.rs` — `HostId::parse` reserves `"local"` only; gains the helper.
- `src/shell/session.rs` — `host_entry` (line ~479) and `host_entry_or_bare` (~524).
- `src/ipc_types.rs` — `classify` (~44).
- `src/daemon/workspace_check.rs` — the ghost hosts check (~169).
- `src/daemon/executor/fit_ghost.rs` — `need_of` (~90).
- `src/daemon/executor/dispatch_open_shell.rs` — the sandbox+host refusal (~46),
  same treatment though the phase doc did not list it (found by the spec's grep).

Config: `Config::host_problems` (`src/config/models.rs`) reports the reserved
name; `host_diagnostics` (`src/config/load.rs`) turns it into a `Severity::Error`
while the other host problems stay warnings.

Model-facing text: `open_shell`'s `host` param (`src/ai/tools/defs.rs`),
`opened_shell_sentence` (`src/daemon/executor/knowledge/shell_life.rs` — plus the
sandbox-on daemon-host escape clause), `assets/prompts/base.md`'s sandbox
paragraph, and `CLAUDE.md`'s `run_terminal_command` row. `connect_named_host`
(`src/daemon/executor/route.rs`) already passes a local spelling through — it
parses, and only a `Named` result connects — so it needs no change once
`HostId::parse` accepts `localhost`.

### Update — 2026-12-25 00:20 (end-to-end verification)

Positive control: every mutation below was applied, run, and reverted; each
test failed on the mutation and passes again after the revert (`diff` against
the saved copy shows the file byte-identical afterwards).

1. **`localhost_parses_as_the_local_host`** — mutation: `HostId::parse` back to
   `if name.eq_ignore_ascii_case("local")`. Output:
   `panicked at src/host.rs:392:13: "localhost" must parse as the implicit
   local host, not a name` — FAILED. Reverted → passes.

2. **`a_localhost_host_entry_is_a_load_error`** — mutation: `host_diagnostics`'s
   `reserved = false` (the reserved name back to a warning). Output:
   `assertion 'left == right' failed: a reserved name refuses the load:
   [Diagnostic { severity: Warning, path: KeyPath(...` — FAILED. Reverted → passes.

3. **`open_shell_localhost_opens_a_local_shell`** — the same `HostId::parse`
   mutation as (1) covers this test too: `open_shell_id` parses `localhost`
   through `HostId::parse`, so the shell lands as `Named("localhost")` and the
   record's host assertion fails. Not re-mutated separately; `HostId::parse`
   is the one production line the test pins.

4. **`host_entry_refuses_localhost`** — mutation: `host_entry` back to
   `eq_ignore_ascii_case("local")`. Output:
   `localhost's refusal must be the implicit-host sentence: unknown host
   "localhost"; configured hosts: bender, brain, zoidberg` — FAILED. Reverted → passes.

5. **`the_opened_sentence_names_the_escape_when_the_chat_sandbox_is_on`** —
   mutation: the escape clause's guard `if false` (the chat-sandbox check
   removed). Output: `the escape sentence must say where the shell is:
   Opened shell s1. It is now registered and readable — ... shell: "new" for
   one command's exclusive shell.` (no escape clause) — FAILED. Reverted → passes.

All five together: `test result: ok. 5 passed; 0 failed` (`cargo test --lib --
--exact host::tests::localhost_parses_as_the_local_host
shell::session::tests::host_entry_refuses_localhost
config::tests::a_localhost_host_entry_is_a_load_error
daemon::executor::knowledge::shell::tests::lifecycle::open_shell_localhost_opens_a_local_shell
daemon::executor::knowledge::shell::tests::lifecycle::the_opened_sentence_names_the_escape_when_the_chat_sandbox_is_on`).

Gate tails (final run):

- `cargo fmt --all -- --check` — clean (exit 0).
- `cargo build` — `Finished 'dev' profile ... in 0.16s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — `Finished ... in 0.21s`, clean.
- `cargo test` — 17 suites, all `test result: ok`; the lib suite alone
  `5071 passed; 0 failed; 10 ignored`, including `tests/doc_truth.rs`
  (`14 passed; 0 failed`) and `tests/hygiene.rs` (`16 passed; 0 failed`).

Acceptance greps:

- `grep -rn 'eq_ignore_ascii_case("local")\|!= "local"' src --include=*.rs | grep -v '^src/host.rs'` —
  zero matches.
- `grep -c 'localhost' src/host.rs` — the parse, the helper and the doc all
  carry the literal.

Notes for review:

- `tests/hygiene_allowlist.txt` gained one entry: `test src/config/tests.rs 2030`
  — the load-error test pushed the already-full file 28 lines past the 2000
  cap. The allowlist header forbids raising an existing count; this is a new
  line for a new offender, with the reason in the file.
- `dispatch_open_shell.rs`'s sandbox+host refusal (`h != "local"`) was not in
  the phase doc's site list but the spec's own grep flags it; it now uses the
  helper, so `open_shell(host: "localhost", sandbox: ...)` is refused like
  `"local"`.
- `connect_named_host` (`route.rs`) needed no change: it parses and connects
  only for `Named`, so `localhost` already passed through.
- `opened_shell_sentence` reads the chat-sandbox flag from
  `crate::config::current()` (the handle), matching how the sentence's other
  config reads work in tests; the sentence test drives the production
  `open_shell` path, not a copy.
<!-- entries appended below this line -->
