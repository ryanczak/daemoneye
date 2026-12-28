# Phase 07d1: the host role tools

**Milestone:** M54 — Factory foundations
**Status:** in-progress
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

- [ ] `grep -rhoE 'fn (read_file_stays_in_the_checkout|read_file_pages_and_filters|edit_file_writes_only_the_docs|edit_needs_exactly_one_match|a_command_runs_in_the_checkout_with_a_throwaway_home|a_command_reports_its_exit_and_both_streams|a_timed_out_command_keeps_its_output|nothing_outlives_a_command|long_output_keeps_its_head_and_tail|results_are_masked|a_call_aimed_elsewhere_is_refused|the_loop_keeps_a_commands_arguments)\b' src/factory | sort -u | wc -l` prints 12.
- [ ] `grep -c 'impl RoleTools for HostTools' src/factory/role_tools.rs` prints 1.
- [ ] `grep -n 'crate::daemon' src/factory/role_tools.rs` prints nothing.
- [ ] `git diff 99b28ab1 -- tests/layering_allowlist.txt Cargo.toml` prints nothing.
- [ ] All four gates pass.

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

