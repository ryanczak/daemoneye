# Phase 06c: commands

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 06b
**Estimated diff:** ~450 lines, about half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

A person drives a factory run from the shell, with `daemoneye factory start|status|answer|stop`, or from the chat, with `/factory`. Both go through 06b's four `Factory*` IPC requests and share one renderer. A parked run tells the person how to answer it.

## Behaviour

### The shared pieces (`src/cli/commands/factory_run.rs`, new; a child module of `factory.rs`)

**`render_runs(runs: &[FactoryRunSummary]) -> String`** is pure.
- No runs gives exactly `no factory runs\n`.
- Otherwise, one block per run, in the order given (the daemon sends newest first):
  - `<run>  <state_word>  <milestone>  phase <phase>`, then ` (<phase_id>)` when there is one, then `  $<cost, 2 decimals>  assists <n>`;
  - `  repo <repo>  branch <branch>`;
  - only when parked:
    - `  park <park> (<gate>): <detail's first line>`;
    - `  answer: daemoneye factory answer <run> approve|reject|stop [--note <text>]`.
- Every piece of outside text (detail, milestone, repo, branch, phase id) goes through `crate::ai::mask_sensitive`, then `crate::util::escape_controls`. A park detail is written by a model and may carry a secret or an escape sequence.

**`resolve_repo(cwd: &Path, arg: &str) -> Result<PathBuf, String>`**
- An absolute `arg` is used as is; a relative one is joined to `cwd`.
- The result is `std::fs::canonicalize`d. A missing path is refused with a message naming it.

**`answer_word(word: &str) -> Result<&'static str, String>`**
- Accepts `approve`, `reject` and `stop`, in any case, and returns the lowercase word.
- Anything else is refused with a message naming the three.

### The CLI (`src/cli/commands/factory.rs`)

`FactoryCommands` gains four subcommands:

| Subcommand | Arguments |
|---|---|
| `Start` | `repo`, `milestone` |
| `Status` | optional `run` |
| `Answer` | `run`, `answer`, `--park <id>`, `--note <text>` |
| `Stop` | `run` |

- `run_factory` becomes `async`, and `main.rs`'s `Commands::Factory` arm awaits it. `init` stays as it is.
- Each new subcommand sends one request through `super::ipc_client::request_once` and prints the reply:
  - `FactoryStarted` prints `started <run>`, or `queued <run> (waits for a free slot)`;
  - `FactoryRuns` prints `render_runs`;
  - `FactoryDone` prints its message.
- A `Response::Error` prints `factory <sub> refused: <message>` on stderr and exits 1.
- A daemon that cannot be reached prints the same line `daemoneye mcp list` prints, and exits 1.
- `start` resolves `repo` with `resolve_repo` against the current directory before it sends.
- `answer` checks its word with `answer_word` before it sends.

### `/factory` (`src/slash_commands.rs`, `src/cli/commands/slash_factory.rs` new, `chat_loop.rs`)

**The table row.** A new `Command::Factory` row:
- `name` `/factory`, `args` `[run | answer <run> <word> [note] | stop <run> | start <repo> <milestone>]`;
- `Group::Runs`, summary `factory runs: status, answer a park, stop, start`, see `/runs`;
- `forms` naming the four forms, and no completions.

**The parse.** `factory_action(rest: &str) -> Option<FactoryAction>` is pure. `None` means a usage error. The `FactoryAction` variants:

| Typed | Variant |
|---|---|
| empty | `Status(None)` |
| one word | `Status(Some(run))` |
| `answer <run> <word> [note words…]` | `Answer { run, word, note }`; `note` is the rest of the line, trimmed, `None` if empty |
| `stop <run>` | `Stop(run)` |
| `start <repo> <milestone>` | `Start { repo, milestone }` |
| anything else | `None` |

**The command.** `cmd_factory(ctx, rest)` sends the matching request. It shows `render_runs` in a panel titled `factory` (`commit_panel`, as `/shells` does), and any other reply as a note line. A start resolves `repo` against the chat client's current directory. `dispatch_local_or_slash` gains the arm.

### The README

`README.md`'s In-chat slash commands table gains a `/factory` row. `tests/doc_truth.rs` holds the table to the code's.

## Scope

**Scoping hints.** The closed file list:
- `src/cli/commands/factory_run.rs` and `factory_run_tests.rs` (new);
- `src/cli/commands/factory.rs`, `src/main.rs` (the one arm);
- `src/slash_commands.rs`, `src/cli/commands/slash_factory.rs` (new, declared from `slash.rs` the way its other child modules are), `src/cli/commands/chat_loop.rs` (the one arm), `src/cli/commands/slash.rs` (the `mod` line only);
- `README.md`, this phase doc.

`src/main.rs` is allowlisted at 807. Your arm change must not add a line. `slash.rs` and `chat_loop.rs` each gain one line.

Make your first edit by turn 10, then work in this order:
1. `factory_run.rs` and its tests;
2. the CLI subcommands;
3. the slash row, the parse, the command and its arm;
4. the README row.

Build after each file. You have 1200 turns; use them efficiently.

**Facts, so you need not look them up.**
- **The IPC types** (06b): `Request::{FactoryStart { repo, milestone }, FactoryStatus { run }, FactoryAnswer { run, park, answer, note }, FactoryStop { run }}` and `Response::{FactoryStarted { run, queued }, FactoryRuns { runs }, FactoryDone { message }, Error(String)}`. `crate::ipc::FactoryRunSummary` has the fields `run, repo, milestone, branch, state_word, phase, phase_id, total_cost_usd, assists, park, park_gate, park_detail`.
- **The analogue CLI:** `src/cli/commands/mcp.rs` (`run_mcp_list`) is a CLI command that sends one request and handles every reply, and `Response::kind()` names an unexpected one.
- **The slash pieces:**
  - `src/cli/commands/slash.rs` `cmd_shells` is the analogue slash command, using `request_once`, `commit_panel`, `render_error` and `note`;
  - `src/cli/commands/slash_session.rs` is the analogue child module;
  - a new command is a `TABLE` row, a `Command` variant and an arm in `dispatch_local_or_slash` (`chat_loop.rs`). That `match` has no `_` arm, and the row order is `/help` order, so append the row after `/stop`.
  - `Command` variant order must match the `TABLE` order: `row()` indexes by `id as usize`.
- **The README** slash table rows look like `| \`/runs\` | Recent runs (chat turns and ghost runs) with their state |`.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.

## Spec

1. **Break down** the work: the shared pieces, the CLI, `/factory`, the README row, the tests.
2. **Implement** it. The tests have fixed names:
   - `render_runs_names_the_park_and_how_to_answer`:
     - a parked run's block has the park line (id, gate, the detail's first line only) and the answer line;
     - a finished run's block has neither;
     - the cost shows two decimals;
     - no runs gives `no factory runs\n`.
   - `render_runs_masks_and_escapes_outside_text`: a park detail holding an `sk-ant-api03-…` key and an `\x1b[31m` escape renders with neither.
   - `resolve_repo_joins_relative_paths_to_the_working_directory`:
     - a relative path under a temp cwd resolves to its canonical absolute path;
     - an absolute path is kept;
     - a missing path is refused with a message naming it.
   - `answer_word_takes_the_three_words`: `Approve` gives `approve`, and `maybe` is refused with a message naming the three.
   - `factory_action_parses_every_form`: every row of the parse table, including a multi-word note, and `answer r` (missing word) giving `None`.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` (`tests/doc_truth.rs` included) all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - `render_runs` skipping the mask, which fails `render_runs_masks_and_escapes_outside_text`;
   - `factory_action` dropping the note, which fails `factory_action_parses_every_form`.

   Restore each and show the test passing. Then give the four gate tails, and `cargo run -- factory status` against no running daemon (its refusal line and exit code).

## Acceptance criteria

- [ ] `test -f src/cli/commands/factory_run.rs && test -f src/cli/commands/slash_factory.rs` succeeds.
- [ ] `grep -rhoE 'fn (render_runs_names_the_park_and_how_to_answer|render_runs_masks_and_escapes_outside_text|resolve_repo_joins_relative_paths_to_the_working_directory|answer_word_takes_the_three_words|factory_action_parses_every_form)\b' src | sort -u | wc -l` prints 5.
- [ ] `grep -c '/factory' README.md` prints at least 1.
- [ ] `git diff --stat` shows no change to `tests/hygiene_allowlist.txt`.
- [ ] All four gates pass.

## Out of scope

- The self-resuming quota and infra parks (phase 06d).
- `top`'s factory section and `status` (phase 10).
- Tab completion of run ids.

## Update Log

<!-- entries below this line -->

### Update — 2026-12-27 15:35 (started)

Work begun on phase 06c: the shared `factory_run.rs` pieces (`render_runs`,
`resolve_repo`, `answer_word`), the four `factory` CLI subcommands, `/factory`
in the chat (table row, parse, command, dispatch arm) and the README row, with
the five pinned tests and the two production mutations as evidence.

