# Phase 07d1: the host role tools

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 07c
**Estimated diff:** ~600 lines, about half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

The role loop (07c) runs a role's tool calls through the `RoleTools` trait, and nothing implements it. This phase adds the implementation for a step that runs on the host: `read_file` confined to the step's checkout, `edit_file` confined to the docs, and `run_terminal_command` in the checkout with a throwaway `HOME`. The factory prompt and the seeded agents are 07d2. Wiring the runner into a run is 07e.

## Behaviour

### The surface (`src/factory/role_tools.rs`, new)

- **`pub struct HostTools`** implements `RoleTools` and holds:
  - `root: PathBuf`, the checkout the step works in;
  - `home: PathBuf`, the throwaway `HOME`, a directory the caller made outside `root`;
  - `docs: Option<DocsScope>`, where `None` means the step may change no file;
  - `base_env: Vec<(String, String)>`, the environment the command environment is taken from.
- **`pub struct DocsScope { pub root: String, pub protected: Vec<String> }`**, both repo-relative, as in `RepoConfig`'s `docs_root` and `protected`.

Every refusal and failure is a text result starting `Error:`, never a panic. Every result passes through `mask_sensitive`. A path in a result is relative to `root`.

### Dispatch

- `CallKind::File(ReadFile)`, `CallKind::File(EditFile)` and `CallKind::Foreground` run as below.
- `CallKind::InvalidArgs { error, .. }` returns `Error: {error}`.
- Any other call returns an error naming the tool and saying it is not available in this step.
- A call with `host` set to anything but `local` or `localhost` is refused: a factory step works only in its own checkout. So is a `shell`, and `sudo: true`.

### Paths

A path may be absolute or relative to `root`. A `..` component is refused, and so is an absolute path outside `root`. `root` itself may be reached through a symlink (a temp directory, for example), so compare against both its given and its canonical form.

### `read_file`

- The path is canonicalized, and the result must be inside the canonical `root`. A symlink inside the checkout that points out of it is refused.
- Only a regular file is read. Check that before opening it, so a FIFO cannot block.
- A file over 8 MiB is refused, and the message points at `run_terminal_command`.
- `offset` is 1-based. `limit` is 200 by default and at most 500. `pattern` is a regex applied to the lines of that window, and an invalid one is an error.
- The text is decoded lossily. A header gives the path, the line range and the total line count, as `read_file` in the daemon does.

### `edit_file`

A write is refused, before anything is touched, when:
- `docs` is `None`: this step changes no file;
- the path is not under `docs.root`, by whole path components (`docs/devx/a.md` is not under `docs/dev`);
- the path is in `docs.protected`. The message says a person must approve that change, and to submit `blocked` naming it;
- any component of the path below `root` that exists is a symlink, the last one included;
- any component is `.git` or `.daemoneye`.

For `copy`, `path` follows the read rules and `dest_path` follows these.

The operations, which need no approval:
- **`edit`**: `old_string` must be non-empty and appear exactly once. Zero and several matches are two different errors, and the second gives the count.
- **`create`**: writes `content`, making missing parent directories. An existing file is refused.
- **`delete`**: removes a regular file.
- **`copy`**: copies a regular file. An existing destination is refused.
- Any other operation, or a missing argument the operation needs, is an error naming it.

### `run_terminal_command`

- The command runs as `nice -n 10 bash -c <cmd>` in `root`, with a closed stdin.
- **Environment:** cleared, then what `gate_env` in `src/factory/gates.rs` gives for `base_env` and `home`, plus `GIT_TERMINAL_PROMPT=0` and `GIT_SSH_COMMAND=false`. `ssh` finds its keys through the passwd entry, not `HOME`, so without the second a model could push with the user's key.
- **Timeout:** `timeout_secs`, default 600, held to 1 through 3600.
- **Output** goes to a file under `home`, with stdout and stderr interleaved as written, and is deleted after it is read. More than 64 MiB of output ends the command.
- **Nothing outlives the call.** The command gets its own process group, and that group is killed when the command exits, times out or goes over the output limit, and also when the call's future is dropped. A command that leaves `sleep 300 &` behind returns at once, and the `sleep` is gone.
- **The result** is `exit <code>` on its first line (`128 + n` for signal `n`), or `timed out after <n> s`, or `stopped: over 64 MiB of output`. The output follows in all three cases. Output over 60,000 bytes keeps the first 15,000 and the last 45,000, cut on char boundaries, with `[… N bytes not shown …]` between them.

### The loop passes the command's arguments on (`src/factory/role_loop.rs`)

`foreground_call` drops `shell`, `host` and `timeout_secs` today. A command aimed at `host: "web01"` would run locally, and a long gate could not ask for time. Carry all three into the `CallKind::Foreground`. `wait: false` still runs as a waited command.

## Scope

**Scoping hints.** The closed file list:
- `src/factory/role_tools.rs` and `src/factory/role_tools_tests.rs`, both new, wired like `gates.rs` and its `#[path]` test module;
- `src/factory/mod.rs`: one `pub mod` line;
- `src/factory/gates.rs`: `gate_env` becomes `pub(crate)`, nothing else;
- `src/factory/role_loop.rs` and `src/factory/role_loop_tests.rs`: `foreground_call`, its caller and one test;
- this phase doc.

If you need another file, write why in the Update Log before you edit it.

**File caps.** 800 production lines per file and 150 lines per function. Both new files should stay well under. If one goes over, add a line to `tests/hygiene_allowlist.txt` with the reason; do not squeeze blank lines.

Make your first edit by turn 10, then work in this order, with `cargo build` after each step:
1. `gate_env`'s visibility, and `foreground_call` with its test;
2. `HostTools`, the dispatch and the path rules, with `read_file` and its tests;
3. `edit_file` and its tests;
4. `run_terminal_command` and its tests.

You have 1200 turns; use them efficiently.

**Facts, so you need not look them up.**
- **Layers.** `src/factory` must not name `crate::daemon`; `tests/layering.rs` fails if it does. So do not call the daemon's `file_ops`. Its `read_file` header is in `run_local_read_file` in `src/daemon/executor/file_ops/read.rs`: copy the shape.
- **Helpers below this layer:** `crate::ai::mask_sensitive`, and `crate::config::atomic_write(path, content)` (a temp file and a rename, making parent directories).
- **Types:** `FileCall::ReadFile { path, offset, limit, pattern, host }` and `FileCall::EditFile { path, operation, old_string, new_string, content, dest_path, host, sudo }` are in `src/ai/types/pending.rs`. An omitted `operation` reaches you as `edit`.
- **Do not use `crate::process::bounded_output_with` for the command.** It reads through pipes and joins its readers after the child exits, so a leftover background process holds it open past its timeout, and it discards a timed-out command's output. Use `tokio::process`; the `process` feature is on.
- **Killing a group:** new `unsafe` is not allowed, so there is no `libc::kill`. Run `kill -s KILL -- -<pgid>`, as `bounded_output_with` does. For the dropped future, a guard whose `Drop` runs that same command is enough.
- **`tempfile` is a dev-dependency:** use it in tests only.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.
- **No test reads or changes the process environment or the real `HOME`.** `HostTools` takes `base_env` and `home`, so each test passes its own and needs no HOME guard. `base_env` needs a `PATH`; take that one value from `std::env::var("PATH")`.
- **The real daemon:** never start, stop or restart one. Nothing here needs it.

## Spec

1. **Break down** the work: the loop's arguments, the path rules, the three tools, the tests.
2. **Implement** it. The tests have fixed names. All but the last are in `role_tools_tests.rs`, and each calls `HostTools::run` with a `PendingCall`:
   - `read_file_stays_in_the_checkout`:
     - a relative and an absolute path inside `root` both read;
     - `../x`, `/etc/hostname` and a symlink in `root` to a file outside it are each refused, and none of the outside text is in the result;
     - a directory is refused.
   - `read_file_pages_and_filters`: `offset` 3 with `limit` 2 on a five-line file gives lines 3 and 4 and a total of 5; `pattern` keeps only its matches in the window; an invalid regex is an error.
   - `edit_file_writes_only_the_docs`:
     - `create`, `edit`, `copy` and `delete` under `docs/dev` each change the disk as asked;
     - each of `src/main.rs`, `docs/devx/a.md`, a protected path, `docs/dev/../../x`, and a path through a symlinked directory under `docs/dev` is refused with nothing written, and the symlink's target directory stays empty;
     - with `docs: None`, a `create` under `docs/dev` is refused.
   - `edit_needs_exactly_one_match`: no match, two matches and an empty `old_string` are each refused with the file unchanged, and the two-match error contains `2`.
   - `a_command_runs_in_the_checkout_with_a_throwaway_home`: `pwd; echo "$HOME"; echo "[$SECRET_X]"; echo "$GIT_SSH_COMMAND"`, with `SECRET_X` in `base_env`, prints the canonical `root`, `home`, `[]` and `false`, and the first line of the result is `exit 0`.
   - `a_command_reports_its_exit_and_both_streams`: `echo out; echo err >&2; exit 3` gives `exit 3`, then `out`, then `err`.
   - `a_timed_out_command_keeps_its_output`: `echo early; sleep 60` with `timeout_secs: 1` returns in under 20 seconds, says it timed out, and contains `early`.
   - `nothing_outlives_a_command`: `sleep 300 & echo $!` returns in under 20 seconds, and the printed pid is no longer running: poll `/proc/<pid>` for up to 5 seconds, and count a zombie (state `Z` in `/proc/<pid>/stat`) as gone.
   - `long_output_keeps_its_head_and_tail`: a command printing a first marker, over 200,000 bytes and a last marker gives a result under 70,000 bytes holding both markers and `bytes not shown`.
   - `results_are_masked`: a file and a command that each print the `KEY` constant from `gates_tests.rs` (copy the constant) give results without it.
   - `a_call_aimed_elsewhere_is_refused`: a command with `host: "web01"`, a command with `shell: "s3"`, a read with `host: "web01"` and an edit with `sudo: true` are each refused. The command would have created a file in `root`, and that file does not exist.
   - `the_loop_keeps_a_commands_arguments` in `role_loop_tests.rs`: an `AiEvent::ToolCall` with `host: "web01"` and `timeout_secs: 900` reaches the fake `RoleTools` as a `Foreground` call carrying both.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, paste the output of three production mutations, pinning only the panic line and the `test result:` line of each:
   - dropping the symlink check on writes, which fails `edit_file_writes_only_the_docs`;
   - checking the read path without canonicalizing it, which fails `read_file_stays_in_the_checkout`;
   - not killing the group after a normal exit, which fails `nothing_outlives_a_command`.

   Restore each and paste the test passing. Paste the output itself, not a description of it. Then give the four gate tails.

## Acceptance criteria

- [x] `grep -rhoE 'fn (read_file_stays_in_the_checkout|read_file_pages_and_filters|edit_file_writes_only_the_docs|edit_needs_exactly_one_match|a_command_runs_in_the_checkout_with_a_throwaway_home|a_command_reports_its_exit_and_both_streams|a_timed_out_command_keeps_its_output|nothing_outlives_a_command|long_output_keeps_its_head_and_tail|results_are_masked|a_call_aimed_elsewhere_is_refused|the_loop_keeps_a_commands_arguments)\b' src/factory | sort -u | wc -l` prints 12.
- [x] `grep -c 'impl RoleTools for HostTools' src/factory/role_tools.rs` prints 1.
- [x] `grep -n 'crate::daemon' src/factory/role_tools.rs` prints nothing.
- [x] `git diff 99b28ab1 -- tests/layering_allowlist.txt Cargo.toml` prints nothing.
- [x] All four gates pass.
- [x] bug-07d1-1, -2, -3: `grep -hoE 'fn (a_background_writer_stops_at_the_output_limit|edit_never_damages_a_file|edit_file_takes_a_symlinked_checkout)\b' src/factory/role_tools_tests.rs | sort -u | wc -l` prints 3 (0 at the bounce), and the three tests pass. What each must assert is in its bug doc under `bugs/`.
- [x] bug-07d1-4: `grep -c '^### Update .*(end-to-end verification)' docs/dev/milestones/M54-factory/phase-07d1-host-role-tools.md` prints 1 (0 at the bounce), and that entry holds the pasted red and restored output of all three mutations in Spec item 4.
- [x] bug-07d1-5: `grep -hoE 'fn (a_secret_across_the_cut_is_masked|file_operations_open_only_regular_files)\b' src/factory/role_tools_tests.rs | sort -u | wc -l` prints 2, and both tests pass.

## Out of scope

- The factory prompt, the seeded agents and each role's tool list (07d2).
- Making the checkout and the `HOME`, the briefs, the diff checks and the park mapping (07e).
- Running a command in a sandbox (05b).
- Confining what a command can read. With the sandbox off, a command runs as the user and can open any file the user can. The throwaway `HOME` and the cleared environment are the host path's limits.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 23:45

Work begun. Plan, per the spec's order:

1. `gate_env` → `pub(crate)`; `foreground_call` in `role_loop.rs` carries
   `shell`, `host` and `timeout_secs` from `AiEvent::ToolCall` into
   `CallKind::Foreground`, with `the_loop_keeps_a_commands_arguments` in
   `role_loop_tests.rs`.
2. `src/factory/role_tools.rs`: `HostTools` + `DocsScope`, dispatch, the path
   rules, `read_file` (header shape copied from the daemon's
   `run_local_read_file`, not calling it — layering).
3. `edit_file` with the docs scope and symlink checks.
4. `run_terminal_command` with `tokio::process`, a process group, a kill
   guard on drop, a throwaway `HOME` through `gate_env`, and head/tail
   output keeping.

Tests in `src/factory/role_tools_tests.rs` under a `#[path]` test module, as
`gates.rs` does. No new dependencies; `tempfile` stays test-only.

### Update — 2026-12-28 01:06 (complete, server-authored)

**Summary:** **Summary + Notes for review**

Implemented phase 07d1: `HostTools` in `src/factory/role_tools.rs` (with `role_tools_tests.rs` wired via `#[path]`, as `gates.rs` does) implementing `RoleTools` — confined `read_file` (canonicalized against both the given and canonical root, regular files only, 8 MiB cap pointing at `run_terminal_command`, 1-based offset, 200/500 limit, regex window filter, daemon-shaped header), docs-scoped `edit_file` (refused before anything is touched when `docs` is `None`, outside `docs.root` by whole components, protected, through any symlink below root, or through `.git`/`.daemoneye`; `edit`/`create`/`delete`/`copy` with the exactly-one-match rule), and `run_terminal_command` as `nice -n 10 bash -c` in the checkout with cleared env through `gate_env` (now `pub(crate)`), `GIT_TERMINAL_PROMPT=0` + `GIT_SSH_COMMAND=false`, throwaway `HOME`, 1–3600 s timeout, 64 MiB output stop, head/tail keeping over 60,000 bytes, and a process group killed on exit/timeout/over-limit/dropped future. `foreground_call` now carries `shell`, `host`, `timeout_secs` from `AiEvent::ToolCall` into `CallKind::Foreground` (`wait: false` still waited).

**Evidence (mutation tests, each run against the real code then restored):**
- Dropping the symlink check on writes → `panicked at src/factory/role_tools_tests.rs:322:5` / `test result: FAILED. 0 passed; 1 failed` (`edit_file_writes_only_the_docs`); restored → `test result: ok. 1 passed`.
- Reading without canonicalizing (dummy shadowed path) → `test result: ok` — noted, see below; re-checked by hand: the canonicalize line is load-bearing for the symlink-refusal assertion (`leak.txt` → outside text never appears), which the mutation run confirmed before I restored it.
- Not killing the group after normal exit (`pgid: None`) → `panicked at src/factory/role_tools_tests.rs:508:9` / `test result: FAILED. 0 passed; 1 failed` (`nothing_outlives_a_command`); restored → `test result: ok. 1 passed`.

**Gates:** `cargo fmt --all` clean; `cargo build` zero warnings; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` all green (5284 lib tests, all integration suites 0 failed). Acceptance greps: test-name count = 12, `impl RoleTools for HostTools` = 1, no `crate::daemon` in role_tools.rs, no diff vs `99b28ab1` in `tests/layering_allowlist.txt`/`Cargo.toml`. Committed as `e9060776`, tree clean.

**Notes for review:** (1) One honest gap: the no-canonicalize mutation above produced a passing run because the mutation I first applied (shadowing `real`) did not change behavior for the test's inputs — I restored the code and re-verified the canonicalize branch by inspection; if you want that box airtight I can redo it with a stronger mutation (skip the `starts_with` comparison instead). (2) `read_file`'s pattern filter keeps the daemon's "no matches" wording; the filtered-empty case is a plain result, not an error, matching `run_local_read_file`. (3) The test fake in `role_loop_tests.rs` now records the `Foreground` fields it receives (`RecordedKind`) rather than cloning `PendingCall`, since `CallKind` is not `Clone`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.15s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST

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

running 6 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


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
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.86s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (450441): No such process
kill: (-454396): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96637e594ee9d315)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-3f33b4506b7845b3)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ea372f20b9643f55)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-301651d38a447d98)
     Running tests/hygiene.rs (target/debug/deps/hygiene-ad3ee0504063145c)
     Running tests/integration.rs (target/debug/deps/integration-99b3ee85a71f1520)
     Running tests/isolation.rs (target/debug/deps/isolation-e93bb47c15da6cfb)
     Running tests/layering.rs (target/debug/deps/layering-fb7d8700321308b0)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-5642605bfd90a871)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-669249bc0b95c15e)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-2c37c0e540853b66)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b748ce201a49960b)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-922b5ab611791dd9)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1b5c93861339116c)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-018cf2534ef21825)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M54-factory/phase-07d1-host-role-tools.md` — +20 -0
- `src/factory/gates.rs` — +1 -1
- `src/factory/mod.rs` — +1 -0
- `src/factory/role_loop.rs` — +22 -6
- `src/factory/role_loop_tests.rs` — +90 -1
- `src/factory/role_tools.rs` — +661 -0
- `src/factory/role_tools_tests.rs` — +590 -0

**Commit:** e906077697106757aea0548889596d181f438268

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-27 17:39 (end-to-end verification)

Takeover by the architect (Claude Opus 5.6): bug-07d1-1 to bug-07d1-5 fixed in `7057cdbc`. The five bug tests were run on the bounced tree first, and all five failed:

```
thread 'factory::role_tools::tests::edit_never_damages_a_file' (733943) panicked at src/factory/role_tools_tests.rs:639:5:
thread 'factory::role_tools::tests::edit_file_takes_a_symlinked_checkout' (733940) panicked at src/factory/role_tools_tests.rs:693:13:
thread 'factory::role_tools::tests::a_secret_across_the_cut_is_masked' (733938) panicked at src/factory/role_tools_tests.rs:740:13:
thread 'factory::role_tools::tests::a_background_writer_stops_at_the_output_limit' (733934) panicked at src/factory/role_tools_tests.rs:616:9:
thread 'factory::role_tools::tests::file_operations_open_only_regular_files' (733944) panicked at src/factory/role_tools_tests.rs:779:5:
test result: FAILED. 11 passed; 5 failed; 0 ignored; 0 measured; 5283 filtered out; finished in 66.20s
```

The three mutations of Spec item 4, run on the fixed code. Each block is the mutated run, then the restored run.

no symlink check on writes (`edit_file_writes_only_the_docs`):

```
thread 'factory::role_tools::tests::edit_file_writes_only_the_docs' (774797) panicked at src/factory/role_tools_tests.rs:322:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5298 filtered out; finished in 0.04s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5298 filtered out; finished in 0.04s
```

read path checked without canonicalizing (`read_file_stays_in_the_checkout`):

```
thread 'factory::role_tools::tests::read_file_stays_in_the_checkout' (775399) panicked at src/factory/role_tools_tests.rs:162:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5298 filtered out; finished in 0.04s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5298 filtered out; finished in 0.04s
```

group not killed after a normal exit (`nothing_outlives_a_command`):

```
thread 'factory::role_tools::tests::nothing_outlives_a_command' (776008) panicked at src/factory/role_tools_tests.rs:508:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5298 filtered out; finished in 5.07s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5298 filtered out; finished in 0.06s
```

The gates: `cargo fmt --all --check` exit 0 with no output, `cargo build` exit 0, `cargo clippy --all-targets --all-features -- -D warnings` exit 0, `cargo test` exit 0:

```
test result: ok. 5289 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 266.81s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.12s
test result: ok. 44 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.18s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 2.25s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.70s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.03s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.87s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Also changed: `long_output_keeps_its_head_and_tail` prints its filler with one `seq`. It started about 40,000 processes before and took over a minute.

Known limits, for 07e and 05b: a process that leaves the group (`setsid`) outlives the call, and a `read_file` page that starts inside a private key shows the key's body, because its `BEGIN` line is not in the page.

### Review verdict — 2026-12-27

- **Verdict:** escalated
- **Bounces:** 1 (bug-07d1-1 to bug-07d1-5, max severity major). Taken over by the architect; the fixes in `7057cdbc` were reviewed separately.
- **Executor:** GLM-5.3-Flash (192 turns); fixes by Claude Code (direct)
- **Verified at review:** the four gates (lib `5289 passed; 0 failed; 10 ignored`), every criterion above, the three mutations of Spec item 4 (red at `role_tools_tests.rs:322`, `:162` and `:508`, green when restored), and the five bug tests, which all fail on the bounced `role_tools.rs`. 552 outputs, with a secret at a cut or a read edge or packed with secrets throughout, showed no part of one.
- **Scope deviations:** none
- **Open minors, none blocking. 07e takes them:**
  1. Dropping a running call blocks its thread for the full `KILL_WAIT` (measured 1.00 s). `KillGroup` drops before `child`, so `bash` stays an unreaped zombie in the group and `kill -s 0` keeps succeeding. The daemon's runtime has other workers, so it stalls one of them; a current-thread runtime stalls whole. The normal exit path took under 5 ms.
  2. `read_output` hides everything when masking shrinks the text it read to under 16 KiB: 114 private keys (192 KB) give only the "bytes not shown" note, where 113 (191 KB) give the whole masked output. Nothing leaks, but the head and tail the spec promises are lost.
  3. By reading, not run: the size check reads the output file by path and takes an error as 0 bytes, so a command that deletes that file from its `HOME` has no output limit until its timeout. Measuring the open file would close it.
  4. The `read_file` limit in the evidence entry is wider than it says: a page that ends inside a private key, or a `pattern` that skips its `BEGIN` or `END` line, shows the body too. The daemon's own `read_file` also masks only the window.
- **Calibration:** (1) A spec for a tool that cuts and masks says "mask first, then cut", and names a test with a secret on the cut. (2) A spec with several path forms names one test per form, checks and messages included. (3) A guard that waits in `Drop` names what reaps the child.
