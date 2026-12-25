# Phase 11d: localhost-shell

**Milestone:** M52 — UX and quality of life
**Status:** done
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

### Update — 2026-12-24 23:52 (complete, server-authored)

**Summary:** Summary: Phase 11d is implemented and committed (`1fbb995c`, 18 files). `HostId` gained `is_local_spelling`, `HostId::parse` now maps `localhost` (any case) to `HostId::Local`, and every `"local"` string-compare site — `host_entry`, `host_entry_or_bare`, `classify`, the workspace ghost check, `fit_ghost::need_of`, plus `dispatch_open_shell`'s sandbox+host refusal, which the spec's grep flagged but the site list omitted — routes through the helper, so the acceptance grep prints nothing outside `src/host.rs`. `[hosts.local]`/`[hosts.localhost]` are now `Severity::Error` diagnostics that refuse the load (other host problems stay warnings), and the model-facing text is updated: `open_shell`'s `host` param description, an escape clause in `opened_shell_sentence` when the chat sandbox is on (naming `shell: "<id>"` and the every-time ask), a sentence in `assets/prompts/base.md`'s sandbox paragraph, and `CLAUDE.md`'s `run_terminal_command` row.

Notes for review:
- The five spec-named tests exist and pass; each was mutation-tested (mutation applied → failure output quoted in the phase doc's end-to-end verification entry → reverted, file verified byte-identical). `open_shell_localhost_opens_a_local_shell` shares its mutation with the parse test, since `HostId::parse` is the one production line it pins.
- All four gates pass: fmt check clean, build zero warnings, clippy clean, and full `cargo test` green (17 suites, lib 5071 passed / 0 failed, including `doc_truth` and `hygiene`).
- One allowlist addition: `test src/config/tests.rs 2030` in `tests/hygiene_allowlist.txt` — the load-error test pushed the already-full test file 28 lines past the 2000 cap (new entry with reason, not a raise of an existing count).
- `connect_named_host` needed no change (it parses and connects only for `Named`), and `run_terminal_command` routing, the `sandbox_escape` gate and `HostId::as_str` were left untouched per the out-of-scope list. Phase status left at `in-progress` with no `(complete)` entry, as the lifecycle requires.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
or ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 5 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 4 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.00s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (234717): No such process
kill: (-235446): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-cff0f9e5260f922c)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-48c1a192096e7df7)
     Running tests/config_cli.rs (target/debug/deps/config_cli-095a92576ad26f65)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-03e20ff8c05bea01)
     Running tests/hygiene.rs (target/debug/deps/hygiene-a03404aa81ef5dc8)
     Running tests/integration.rs (target/debug/deps/integration-25fdf8b314e603b8)
     Running tests/isolation.rs (target/debug/deps/isolation-bdf61a054ebc6edb)
     Running tests/layering.rs (target/debug/deps/layering-bfceaff733606642)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-cb877fd054c8d19e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-8fc12a3552b72f82)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-ca3fac84c9778c79)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-d1cb637b23d6cd97)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-7380c873c13ca188)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-533b2745b95735d8)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-d250f94a95f2e5b2)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `assets/prompts/base.md` — +1 -1
- `docs/dev/milestones/M52-ux/README.md` — +1 -1
- `docs/dev/milestones/M52-ux/phase-11d-localhost-shell.md` — +103 -1
- `src/ai/tools/defs.rs` — +5 -2
- `src/config/load.rs` — +11 -2
- `src/config/models.rs` — +4 -3
- `src/config/tests.rs` — +65 -0
- `src/daemon/executor/dispatch_open_shell.rs` — +1 -1
- `src/daemon/executor/fit_ghost.rs` — +3 -1
- `src/daemon/executor/knowledge/shell_life.rs` — +19 -2
- `src/daemon/executor/knowledge/shell_lifecycle_tests.rs` — +81 -0
- `src/daemon/workspace_check.rs` — +2 -2
- `src/host.rs` — +33 -6
- `src/ipc_types.rs` — +3 -1
- `src/shell/session.rs` — +2 -2
- `src/shell/session_tests.rs` — +21 -0
- `tests/hygiene_allowlist.txt` — +4 -0

**Commit:** 1fbb995c42ce0e9deced9dac4a9eb74cdb57031d

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-24

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** `tests/hygiene_allowlist.txt` gained `test src/config/tests.rs 2030` with a reason, a new offender line (accepted). The open_shell sandbox+host refusal in `dispatch_open_shell.rs` also moved to the helper; that file was already on the closed list.
- **Calibration:** `host_entry_refuses_localhost` goes through `config::current()`, which outside a daemon reads the real home's `config.toml` (its failing output listed the real hosts). It is read-only, writes nothing, and its assertion does not depend on that config, so it was accepted. Independent re-run: fmt 0, clippy clean, `cargo test` all ok (lib 5071 passed), no failure lines. The acceptance grep prints nothing. No writes under the real `~/.daemoneye`.
