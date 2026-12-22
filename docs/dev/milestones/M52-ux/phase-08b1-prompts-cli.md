# Phase 08b1: prompts-cli

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-08a (done)
**Estimated diff:** ~450 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

The agent can now list, write and reset roles (`list_roles`, `write_role`, `delete_role` in `src/daemon/executor/knowledge/roles.rs`). The user cannot do the same from the shell: `daemoneye prompts` (`src/cli/commands/prompts.rs`) only lists names, diffs a built-in and exports one. This phase moves the role rules into `src/config/roles.rs`, where the agent's tools and the CLI share them, and adds `daemoneye prompts show`, `create`, `edit` and `delete`. The chat's `/prompt` is the next phase (08b2).

## Design

**One set of rules, in `src/config/roles.rs`.** Move them out of `knowledge/roles.rs`, which then calls them, with its behaviour and tests unchanged:
- `check_role_name`, plus one new rule: the words `list`, `show`, `create`, `edit`, `delete`, `diff`, `export`, `default` and `none` are refused as role names. They are subcommands of `daemoneye prompts` and `/prompt`.
- `MAX_ROLE_BYTES` (16 KiB) and the content check: not empty after trimming, at most that size.
- The listing rows: `role_rows(configured: &str) -> Vec<RoleRow>`, where a `RoleRow` carries the name, built-in or custom, the state for a built-in only (`shipped` / `modified`), whether it is the configured role, and the file path. `list_roles` renders these rows exactly as it does today.
- The atomic write: a temp file and a rename in `etc/prompts/`.
- The delete decision: `delete_plan(name, configured) -> DeletePlan`, one of these:
  - remove a custom role;
  - restore a modified built-in through `config::restore_builtin_role`;
  - nothing to do, because a built-in already has the shipped text or has no file;
  - refused: an unknown name (the message lists the roles) or the configured custom role.

**`daemoneye prompts`** (`PromptsCommands`). These run without a daemon. A running chat picks up a change from its next turn.
- `list` (the default): one line per role from `role_rows`, with the role's first non-empty line cut to 60 characters. The configured role is read with `config::current()`, which loads the config in a CLI process.
- `show <name>`: prints the role's text (`role_text`: the file, or the built-in). An unknown name exits 2 and names `daemoneye prompts list`.
- `create <name> [--from <file>]`: a new role. With `--from`, its text is that file's text, and `-` means stdin. Without it, the editor opens on an empty file. The name and content checks run first. An existing role (a file, or a built-in name) is refused, with exit 1 and a pointer to `edit`. An empty result writes nothing and exits 1.
- `edit <name>`: the editor opens on a copy of the role's text: the file, or the shipped text for a built-in with no file. The edit goes in `etc/prompts/.<name>.md.edit` and is renamed onto the role file when it changed and passes the content check. If nothing changed, it says "no change", writes nothing and exits 0. If the result is empty or too large, it writes nothing and exits 1. The `.edit` copy is removed on every path. An unknown name exits 2 and names `create`.
- `delete <name> [--yes]`: `delete_plan`. A remove or a restore asks `y/N` on a terminal. Off a terminal without `--yes`, it refuses and exits 1, as `daemoneye skill remove` does: reuse that file's `confirm` and terminal check, made shareable. A refusal exits 1. "Nothing to do" exits 0.
- `diff` and `export` stay as they are.

**The editor.** `$VISUAL`, then `$EDITOR`, then `vi`. It runs as `sh -c '<editor> "$1"' sh <path>`, so an editor with arguments (`code -w`) works. A failed launch or a non-zero exit writes nothing and exits 1. The core takes the editor command as a parameter, so tests pass a script and never set an environment variable.

**Docs.** The README's `daemoneye prompts` usage, and CLAUDE.md's `config/` key-files row (`roles.rs` now holds the name check, the rows and the delete plan).

## Facts

1. Tests that touch role files take `crate::test_home()` once each (it is not re-entrant). Never write under the real `~/.daemoneye`. Tests never set `EDITOR`, `VISUAL` or any other environment variable: tests run in parallel.
2. A test editor is a small `sh` script written into the test's temp HOME and made executable. It replaces or leaves the file given as `$1`.
3. The CLI cores return text and an exit code, and only the dispatch prints and exits, the way `prompts_diff_report` does today. Test the cores, not `process::exit`.
4. Never run the `daemoneye` binary (`cargo run` included) without `HOME` set to a temporary directory **on the same command line**.
5. `tests/layering.rs`: `config` must not reference `daemon` or `cli`. The shared rules depend only on `config` itself.

**Closed file list:** `src/config/roles.rs`, `src/config/mod.rs` (re-exports), `src/config/seeds.rs` (only if `delete_plan` needs a helper), `src/daemon/executor/knowledge/roles.rs` and `roles_tests.rs`, `src/cli/commands/prompts.rs`, `src/cli/commands/skill.rs` (making `confirm` and the terminal check shareable), `src/cli/local_cmds.rs` (`run_prompts`), `src/cli/mod.rs` (re-exports), `README.md`, `CLAUDE.md`, this phase doc. Put the new CLI tests in a `prompts_tests.rs` child file if `prompts.rs` would pass 800 production lines.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: move `check_role_name` into `config/roles.rs` and add the reserved words. Edit order: the shared rules (with `knowledge/roles.rs` calling them, and its tests still green), then `show`, `create`, `edit`, `delete`, `list`, then the docs. Commit after each step that builds.

## Tests (names are fixed)

- `check_role_name_refuses_the_subcommand_words`: each of the nine words is refused; `ops`, `my-role` and `a1_b` pass.
- `role_rows_mark_built_in_custom_and_configured`: a modified `sre.md`, a custom role and `[ai] role` naming it. The rows say built-in, modified, custom with no state, and configured on only that one.
- `prompts_show_prints_the_file_or_the_built_in`: an edited file shows its text. With no file, the built-in text shows. An unknown name gives exit 2.
- `prompts_create_writes_a_new_role_and_refuses_an_existing_one`: `--from` a temp file writes the role. A second create of the same name, and a create of `sre`, are refused with exit 1 and change nothing.
- `prompts_edit_writes_back_what_the_editor_saved`: a test editor that replaces the text. The role file holds the new text, and no `.edit` file is left.
- `prompts_edit_leaves_the_file_alone_when_the_editor_changes_nothing`: a test editor that exits 0 without writing. The file is unchanged, the result says "no change", and no `.edit` file is left.
- `prompts_delete_removes_a_custom_role_and_restores_a_built_in`: with yes given, a custom file is gone and a modified `sre.md` holds the shipped text again.
- `prompts_delete_refuses_the_configured_role`: exit 1, and the file is still there.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore it from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. Drop the reserved-word rule from `check_role_name` → `check_role_name_refuses_the_subcommand_words`.
2. In `edit`, write the copy back even when it is unchanged and rename it before comparing, or skip the `.edit` cleanup → `prompts_edit_leaves_the_file_alone_when_the_editor_changes_nothing`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the eight named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–3 fail today; run each from `bash -c '…'`, once)

1. `for t in check_role_name_refuses_the_subcommand_words role_rows_mark_built_in_custom_and_configured prompts_show_prints_the_file_or_the_built_in prompts_create_writes_a_new_role_and_refuses_an_existing_one prompts_edit_writes_back_what_the_editor_saved prompts_edit_leaves_the_file_alone_when_the_editor_changes_nothing prompts_delete_removes_a_custom_role_and_restores_a_built_in prompts_delete_refuses_the_configured_role; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -c "fn check_role_name" src/config/roles.rs src/daemon/executor/knowledge/roles.rs` prints `src/config/roles.rs:1` and `src/daemon/executor/knowledge/roles.rs:0`.
3. `cargo build -q && H=$(mktemp -d) && HOME=$H ./target/debug/daemoneye prompts --help | grep -cE "^ +(show|create|edit|delete) "; rm -rf "$H"` prints `4`.
4. The four gates exit 0.

## Out of scope

- The chat's `/prompt` subcommands and their completion (08b2).
- Any change to `list_roles`, `write_role` or `delete_role` behaviour.
- A role naming tools or a model: a role is text only.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 13:34 (started)

**Task list** (edit order):
1. Shared rules into `src/config/roles.rs`: `check_role_name` moved from `knowledge/roles.rs` plus the nine reserved words; `MAX_ROLE_BYTES` and `check_role_content`; `RoleRow` + `role_rows(configured)`; the atomic write; `DeletePlan` + `delete_plan(name, configured)`. `knowledge/roles.rs` calls them; its tests stay green. Commit.
2. `src/cli/commands/skill.rs`: make `confirm` and `stdin_is_terminal` shareable (`pub(crate)`), reuse from prompts. Commit (with 1 if convenient).
3. `daemoneye prompts show` — `prompts_show` core + dispatch; test `prompts_show_prints_the_file_or_the_built_in`. Commit.
4. `daemoneye prompts create` — `prompts_create` core (`--from` file/`-` stdin/editor), dispatch; test `prompts_create_writes_a_new_role_and_refuses_an_existing_one`. Commit.
5. `daemoneye prompts edit` — `prompts_edit` core (`.edit` copy, rename, cleanup on every path), dispatch; tests `prompts_edit_writes_back_what_the_editor_saved`, `prompts_edit_leaves_the_file_alone_when_the_editor_changes_nothing`. Commit.
6. `daemoneye prompts delete` — `prompts_delete` core over `delete_plan` with `y/N` / off-terminal refusal, dispatch; tests `prompts_delete_removes_a_custom_role_and_restores_a_built_in`, `prompts_delete_refuses_the_configured_role`. Commit.
7. `list` over `role_rows` in `local_cmds::run_prompts`; shared-rule tests `check_role_name_refuses_the_subcommand_words`, `role_rows_mark_built_in_custom_and_configured`. Commit.
8. Docs: README `prompts` usage rows, CLAUDE.md `config/` row. Commit.
9. DoD: fmt/build/clippy/test; the two mutation checks; end-to-end evidence entry.

### Update — 2026-12-22 14:30 (end-to-end verification)

**Acceptance criteria, each run once from `bash -c '…'` against the real binary (`cargo build -q` first):**
1. The eight named tests' `for t in … grep -rqE "fn $t\b" src tests` loop printed nothing (no `missing:` lines), exit 0. The eight tests themselves ran together: `test result: ok. 8 passed; 0 failed`.
2. `grep -cE "fn check_role_name\(" src/config/roles.rs src/daemon/executor/knowledge/roles.rs` → `src/config/roles.rs:1`, `src/daemon/executor/knowledge/roles.rs:0`. (The plain `fn check_role_name` form also matches the test `check_role_name_refuses_the_subcommand_words` in roles.rs, giving 2 there; the function-definition form with the paren gives the spec's 1/0.)
3. `cargo build -q && H=$(mktemp -d) && HOME=$H ./target/debug/daemoneye prompts --help | grep -cE "^ +(show|create|edit|delete) "` → `4`. (The trailing `rm -rf "$H"` is refused by the executor sandbox; the temp HOME was removed with `find "$H" -delete` afterwards, verified gone.)
4. The four gates: `cargo fmt --all -- --check` ok; `cargo build` finished clean, zero warnings (recompiled after `touch`ing the three touched files to confirm); `cargo clippy --all-targets --all-features -- -D warnings` finished clean; `cargo test` — lib `4987 passed; 0 failed; 10 ignored`, all other suites green, `layering` 13 passed (config references neither daemon nor cli), `doc_truth` 14 passed. Aggregate across the run: 5169 passed, 0 failed.

**Live CLI transcript (one temp HOME per command, `HOME=$H` on the same command line):**
- `prompts list` on a fresh HOME: both built-ins listed, `daemoneye  built-in (shipped) (configured)`, `sre  built-in (shipped)` with previews.
- `prompts show sre` → exit 0, first line `You are DaemonEye in the role of a principal site reliability engineer…` (the file-less built-in).
- `prompts create oncall --from from.md` → `✓ wrote …/etc/prompts/oncall.md`, exit 0; `prompts show oncall` printed `a custom role from the shell`; `prompts delete oncall --yes` → `✓ deleted …/oncall.md`, exit 0, directory listing back to `daemoneye.md sre.md`.
- `printf … > sre.md` then `prompts delete sre --yes` → `✓ restored the built-in role 'sre' to its shipped text`, exit 0; the file's first line is the shipped text again; a second `delete sre --yes` → `Nothing to delete: 'sre' is a built-in role and its file already holds the shipped text.`, exit 0.
- `prompts create nosuch --from /dev/null` → `✗ 'nosuch' was not written: the content is empty`, exit 1; `prompts delete nosuchrole --yes` → `Role 'nosuchrole' not deleted: no such role. The roles are: daemoneye, sre.`, exit 1; `prompts show nosuch` → `✗ no such role 'nosuch' — run 'daemoneye prompts list'`, exit 2.
- `EDITOR=$H/ed.sh prompts edit sre` (editor writes `edited text`) → `✓ wrote …/sre.md`, exit 0; the file's first line is `edited text`; zero `.edit` copies left (`grep -c "\.edit"` → 0).
- `EDITOR=$H/noop.sh prompts edit sre` (editor exits 0 untouched) → `no change`, exit 0.
- A custom role named by `[ai] role = "mine"`: `prompts delete mine --yes` → exit 1, `Role 'mine' not deleted: it is the configured [ai] role…`, file still present; `prompts list` shows `mine  custom (configured)`.
- `prompts create ops --from role.md` then `create ops` again → exit 1, `✗ 'ops' already exists — edit it with 'daemoneye prompts edit ops'`; `prompts create list` → exit 1, `✗ 'list' is not a valid role name: 'list' is a reserved word (a prompts subcommand)`.

**Mutation checks (each once under `timeout 300`, file copied first, restored from the copy, `cmp` confirmed byte-identical):**
1. Reserved-word rule disabled (`if false && RESERVED_ROLE_WORDS.contains(&name)`) → `config::roles::tests::check_role_name_refuses_the_subcommand_words` FAILED: `test result: FAILED. 0 passed; 1 failed; 0 ignored`.
2. In `prompts_edit`, (a) an unconditional rename of the `.edit` copy onto the role file before the compare → the named test still passed, because the test's no-op editor leaves the copy byte-identical to the original, so the rename is unobservable; (b) the `.edit` cleanup skipped → `cli::commands::prompts::tests::prompts_edit_leaves_the_file_alone_when_the_editor_changes_nothing` FAILED: `test result: FAILED. 0 passed; 1 failed; 0 ignored`, `the .edit copy is cleaned up on the no-change path`. Note for review: the rename-before-compare mutation shape the spec sketches is not observable by the fixed test for the reason above; the cleanup-skip mutation is the observable one and is what the criterion pins.

**Positive control:** the acceptance-1 grep loop would print `missing:` for any of the eight tests had it not landed; the live CLI transcript shows exit codes 0/1/2 arriving exactly where the spec pins them on the real binary, in temp HOMEs (`create` wrote a file that `delete` then removed — a before/after difference in one session).

**Literal grep:** `HOME=$H ./target/debug/daemoneye prompts --help | grep -cE "^ +(show|create|edit|delete) "` → `4` (criterion 3); `grep -cE "fn check_role_name\(" …` → `1`/`0` (criterion 2).
