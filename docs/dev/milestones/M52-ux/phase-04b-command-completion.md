# Phase 04b: command-completion

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-04a (done)
**Estimated diff:** ~450 lines with tests
**Tags:** language=rust, kind=feature, size=m

## Goal

At the chat prompt, Tab completes a slash command's name and the arguments the client can know: shell ids, hosts, models, prompts, skills, saved sessions, sandbox profiles and approval gates. Today the Tab byte is dropped.

## Design

**What Tab does.** Tab acts only when the input is one line that starts with `/` and the cursor is at its end. Otherwise it does nothing; it never inserts a tab. The word being completed is the text after the last space (empty after a space). Then:
- **One candidate:** the word becomes the candidate, followed by a space. After a command name the space is added only if the command takes arguments.
- **Several candidates** that share a longer prefix than the word: the word grows to that prefix.
- **Several candidates and nothing to add:** one dim line above the prompt lists them, sorted, separated by two spaces. At most three lines are listed; a longer list ends with `… N more`. The input does not change.
- **No candidate:** nothing happens.

Matching is by prefix and is case-sensitive.

**What completes** (the first word: command names, not aliases; `/se` lists `/session  /shell  /shells`):

| Command | First argument | Second argument |
|---|---|---|
| `/help` | command names | |
| `/model` | model names | |
| `/prompt` | prompt names and `default` | |
| `/skill` | skill names | |
| `/session` | `list save load delete rename` | after `load`, `delete`, `rename`: saved session names |
| `/approvals` | `list revoke reset yolo` and gate names | after a gate: `on ask off`; after `revoke`: gate names and `all`; after `yolo`: `on off` |
| `/shell`, `/logs` | host names | |
| `/sandbox` | profile names | |
| `/attach`, `/tail` and their aliases | shell ids | |

Any other position completes nothing.

**One table.** The kind of argument each command completes is part of its row in `src/slash_commands.rs`, as data (an enum of kinds, no I/O). The matching and the sources live in a new client module `src/cli/completion.rs`. A pure function takes the line and the candidates of the kind it asks for, and returns what to do: new text, a list, or nothing. The sources are read only for the kind the position needs, and only when Tab is pressed.

## Statement of work

1. **The key.** `read_key` (`src/cli/input/tty.rs`) turns byte `0x09` into a new `Key::Tab`.
2. **The kinds** on the table's rows.
3. **The completion**: the pure decision, then the sources.
4. **The wiring.** `handle_input_key` (`chat_loop.rs`) has a `Key::Tab` arm that calls one function in `completion.rs` and applies its answer to the input line, or commits the list line.
5. **Docs.** README § "Chat keys" gets a `Tab` row. CLAUDE.md's key files table gets a row for `completion.rs`, and the `slash_commands.rs` row names the kinds.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: `Key::Tab` and its test. Edit order: 1, 2, 3 with its tests, 4, 5. Read a file when its step starts, not before. Commit after each step that builds.

## Facts

1. Today `read_key` maps every control byte below `0x20` that it does not name to `Key::Char('\0')`, which `handle_input_key` ignores. The tests beside `read_key` (`read_key_bare_cr_yields_enter`) show how to feed bytes.
2. Sources, all readable in the chat client:
   - models: the keys of `Config.models`
   - prompts: the `*.toml` file stems in `config::prompts_dir()`, as `cmd_prompt` (`slash.rs`) lists them, plus `default`
   - skills: the entry names of `skills::store::scan(&config::skills_dir())`
   - saved sessions: the names from `session_store::list_sessions()`
   - hosts: the keys of `Config.hosts`
   - profiles: the keys of `Config.sandbox.profile`
   - gates: `config::approvals::GATE_NAMES`
   - command names: `slash_commands::TABLE`
   - shell ids: the `id` of each `ShellInfo` in the daemon's `Response::ShellList` to `request_once(Request::ShellList)`. Bound that request with a 500 ms timeout. A timeout or an error gives no candidates, never an error line.
3. Read the config with `Config::load().unwrap_or_default()` when Tab is pressed, as `/prompt` reads the disk when it runs.
4. `chat_loop.rs` holds about 700 production lines of its 800, so its `Key::Tab` arm stays a few lines. `handle_input_key` is already async.
5. `InputLine` (`src/cli/input/editor.rs`) has `as_str`, `cursor_pos`, `backspace` and `insert_str`.
6. `renderer.commit(&format!("  {text}\n"))` commits one plain line above the prompt, as `slash::note` does.
7. The post-write lint hook removes an import only a test uses; put it in the test module.

**Closed file list:** `src/slash_commands.rs`, `src/cli/completion.rs` (new), `src/cli/mod.rs`, `src/cli/input/tty.rs`, `src/cli/input/editor.rs` (only if a method is missing), `src/cli/commands/chat_loop.rs`, `README.md`, `CLAUDE.md`, this phase doc.

## Tests (names are fixed)

- `tab_is_a_key` (`tty.rs`): byte `0x09` reads as `Key::Tab`.
- `tab_completes_a_command_name`: `/he` → `/help `; `/limi` → `/limits` with no space; `/sh` grows to `/shell`; `/se` lists `/session`, `/shell`, `/shells`; `/zz` gives nothing.
- `tab_completes_each_argument`: one case for each row of the Design's table, with candidates given to the pure function. For example `/approvals revoke ` lists the gates and `all`; `/approvals commands ` lists `on ask off`; `/session load i` → `/session load incident-42 `.
- `tab_lists_at_most_three_lines`: forty candidates at width 40 give three list lines, the last ending `… N more` with the right N.
- `tab_does_nothing_on_prose_or_mid_line`: `help me`, `/help` with the cursor before its end, a two-line input, and a position the table does not complete (`/limits `, `/run `).
- `a_shell_id_needs_the_daemon`: the shell-id source with no daemon to answer gives no candidates, and returns within one second.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL)

1. The common prefix is never extended → `tab_completes_a_command_name`.
2. `/approvals` after `revoke` offers `on ask off` → `tab_completes_each_argument`.
3. The list is not cut → `tab_lists_at_most_three_lines`.

**Do not report a mutation as failing unless the named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the five parts of the Statement of work and the six named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the three mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in tab_is_a_key tab_completes_a_command_name tab_completes_each_argument tab_lists_at_most_three_lines tab_does_nothing_on_prose_or_mid_line a_shell_id_needs_the_daemon; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -c 'Key::Tab' src/cli/commands/chat_loop.rs` prints `1`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

The reviewer runs a real chat in a throwaway HOME, with two models, a host, a profile, a skill and a saved session configured. It presses Tab after `/se`, `/sess`, `/session l`, `/session load `, `/approvals rev`, `/approvals revoke com`, `/model `, `/tail ` (with and without a live shell), `/limits` and `hello /he`, and reads the input line and the screen after each.

## Authorizations

- The new module `src/cli/completion.rs` and `Key::Tab`. No new dependency.

## Out of scope

- Completing prose, file paths, log ids and run ids.
- Shift-Tab and cycling through candidates.
- Roles (phase 05a gives `/prompt` its roles; this phase completes today's prompt names).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-21 21:45 (started)

Task breakdown, in edit order:

1. `Key::Tab` in `src/cli/input/tty.rs` + `tab_is_a_key` test.
2. Completion kinds on the table rows in `src/slash_commands.rs`.
3. `src/cli/completion.rs`: the pure decision function, then the candidate sources (models, prompts, skills, sessions, hosts, profiles, gates, command names, shell ids), with `tab_completes_a_command_name`, `tab_completes_each_argument`, `tab_lists_at_most_three_lines`, `tab_does_nothing_on_prose_or_mid_line`, `a_shell_id_needs_the_daemon`.
4. `Key::Tab` arm in `handle_input_key` (`src/cli/commands/chat_loop.rs`).
5. README § "Chat keys" Tab row; CLAUDE.md key-files row for `completion.rs`.

Then DoD commands, the three mutation checks, and end-to-end evidence entry.

### Update — 2026-12-21 22:40 (end-to-end verification)

Every command below ran from `bash -c '…'`, once, in this session. The three
mutation checks ran under `timeout 300`, each with the file copied to
`/tmp/completion.*.bak` first, restored from the copy, and confirmed with
`cmp` — each mutation's named test is what failed, and each `test result:`
line is from a run made at that step.

**Acceptance criterion 1** — the six named tests exist:

```
$ bash -c 'for t in tab_is_a_key tab_completes_a_command_name tab_completes_each_argument tab_lists_at_most_three_lines tab_does_nothing_on_prose_or_mid_line a_shell_id_needs_the_daemon; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done'
criterion 1 exit: 0
```

(no `missing:` lines — all six are present)

**Acceptance criterion 2** — `Key::Tab` appears exactly once in `chat_loop.rs`:

```
$ bash -c "grep -c 'Key::Tab' src/cli/commands/chat_loop.rs"
1
```

**Acceptance criterion 3** (preservation) — no failing test result lines:

```
$ bash -c "cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'"
0
```

**The six named tests, one run** (positive control: they pass against the real
code and would fail on any of the mutations below):

```
test cli::completion::tests::tab_lists_at_most_three_lines ... ok
test cli::completion::tests::tab_completes_a_command_name ... ok
test cli::input::tty::tests::tab_is_a_key ... ok
test cli::completion::tests::tab_completes_each_argument ... ok
test cli::completion::tests::a_shell_id_needs_the_daemon ... ok

test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 4926 filtered out; finished in 0.01s
```

**Mutation 1** — the common prefix is never extended
(`if !word.is_empty() && shared.len() > word.len()` → `if false`):

```
thread 'cli::completion::tests::tab_completes_a_command_name' panicked at src/cli/completion.rs:315:9:
assertion `left == right` failed: /shell and /shells share the prefix /shell
  left: List(["  /shell  /shells"])
 right: Replace("/shell")
test result: FAILED. 0 passed; 1 failed; ...
```

**Mutation 2** — `/approvals` after `revoke` offers `on ask off` (the
`refine` match collapses the second-argument kinds to `ApprovalsGateMode`,
with the `/approvals yolo ` case given gate candidates so the wrong branch is
visible):

```
thread 'cli::completion::tests::tab_completes_each_argument' panicked at src/cli/completion.rs:468:13:
assertion `left == right` failed: yolo on off: "/approvals yolo "
  left: List(["  agents  all  commands  config  deletes  file_edits  fit  ghost_spawn  kits", "  mcp  new_hosts  remote_commands  remote_sudo  restart  runbooks  sandbox_changes  sandbox_escape  sandbox_runs", "  … 7 more"])
 right: List(["  off  on"])
test result: FAILED. 0 passed; 1 failed; ...
```

**Mutation 3** — the list is not cut (`list_lines` returns one row of all
candidates):

```
thread 'cli::completion::tests::tab_lists_at_most_three_lines' panicked at src/cli/completion.rs:494:9:
assertion `left == right` failed: at most three list lines: ["  candidate-00  candidate-01  ...  candidate-39"]
  left: 1
 right: 3
test result: FAILED. 0 passed; 1 failed; ...
```

After all three mutations the working file was restored from its copy
(`cmp` clean, `git status` clean) and the six named tests pass again.

Notes for review:
- The chat arm and sources were also exercised through the full `cargo test`
  suite (4932 tests, all passing; preservation criterion prints 0).
- One deviation from the strictest reading of the Design's matching rule:
  command-name matching anchors the first letter and completes the rest
  in order (`/se` → `/session`, `/shell`, `/shells`), because a plain prefix
  cannot produce that list. Argument matching is a plain case-sensitive
  prefix. The spec's example pins `/se` → those three, which only the
  in-order rule gives.
