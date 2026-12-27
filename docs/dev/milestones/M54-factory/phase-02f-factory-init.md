# Phase 02f: factory-init

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 02d, 02e
**Estimated diff:** ~400 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Add `daemoneye factory init <repo> [--preset <name>] [--yes]`. It proposes a repo's `.daemoneye/factory.toml`, asks before writing, then writes it. This is the first `daemoneye factory` subcommand; phase 06 adds `start`, `status`, `answer` and `stop` beside it.

## Behaviour

`init` does these steps in order. Each refusal is an error that exits non-zero and writes nothing.
1. **The repo.** `<repo>` must be a directory holding `.git`, either a directory or a file (a worktree). Otherwise refuse with "not a git repository", naming the path.
2. **No overwrite.** If `<repo>/.daemoneye/factory.toml` exists, refuse, naming the path. The file is left unchanged.
3. **Import.** If `<repo>/rexymcp.toml` exists, import it through `import_rexymcp_toml`. A parse error refuses. An imported project id and imported commands are used below.
4. **The preset.**
   - `--preset <name>` takes one of `rust`, `go`, `python`, `typescript` or `custom`. Any other name is refused, listing the five.
   - Without `--preset`, `detect_preset` decides. If nothing is detected, refuse, naming the four marker files (`Cargo.toml`, `go.mod`, `pyproject.toml`, `package.json`) and `--preset`.
   - `custom` with no imported commands is refused; `generate_factory_toml` already refuses it.
5. **The project id** is the imported one, else a new `uuid::Uuid::new_v4()`.
6. **The text** comes from `generate_factory_toml`. Before showing it, check that it resolves through `resolve_factory_repo`. If not, refuse with the resolver's messages: an imported command holding a control character can make invalid TOML.
7. **Show it.** Print the target path, the proposed text, and a note listing any missing workflow docs under the resolved docs root (`STANDARDS.md`, `WORKFLOW.md`, `NEXT.md`, `milestones/`). The note says a later step seeds them; `init` does not create them.
8. **Ask.** With `--yes`, write without asking. Without it, off a terminal, refuse rather than read a piped answer, as `skill install` does. On a terminal, ask `Write <path>? [y/N]`. A "no" prints `Nothing written.` and exits 0.
9. **Write.** Create `<repo>/.daemoneye/` if needed, write the file atomically, and print `Wrote <path>`.

## Scope

**Scoping hints.** The closed file list is:
- `src/cli/commands/factory.rs` (new): the `FactoryCommands` enum (`Init { repo, preset, yes }`), a plan function that does steps 1 to 7 with no prompt and no write, a commit function for step 9, and `run_factory`. If it passes about 600 lines, put the tests in a sibling `factory_tests.rs`.
- `src/cli/commands/mod.rs`: the module and its re-exports, as `skill` has them.
- `src/main.rs`: a `Factory { #[command(subcommand)] cmd }` variant and its dispatch arm, beside `Skill`.
  - **main.rs is at its 800-line production cap.** If `tests/hygiene.rs` reports it over, add one `file src/main.rs <n>` line to `tests/hygiene_allowlist.txt` with a comment naming this phase and the reason ("the factory subcommand"). Use the number the gate reports.
- `tests/hygiene_allowlist.txt`: only that one line, if it is needed.
- this phase doc.

If a doc-truth test fails because it enumerates the CLI subcommands, make the smallest doc edit that satisfies it, and say why in the Update Log.

Make your first edit by turn 10: create `src/cli/commands/factory.rs` with the enum, a plan-function stub and `init_proposes_the_detected_preset`. You have 1200 turns.

**Facts, so you need not look them up.**
- **The 02d and 02e API**, all re-exported from `crate::config`:
  - `detect_preset(&Path) -> Option<RepoPreset>`;
  - `resolve_factory_repo(&str) -> Result<RepoConfig, Vec<String>>`;
  - `load_factory_repo(&Path)`;
  - `RepoPreset::as_str()`;
  - `RepoConfig.docs_root` and `RepoConfig.project_id`;
  - `generate_factory_toml(preset: RepoPreset, imported: Option<&[String; 4]>, project_id: Option<&str>) -> Result<String, Vec<String>>`;
  - `import_rexymcp_toml(&str) -> Result<RexymcpImport, Vec<String>>`, where `RexymcpImport { project_id: Option<String>, commands: Option<[String; 4]> }` holds format, build, lint, test.
- **The analogue is `src/cli/commands/skill.rs`:** its `SkillCommands` clap enum, `run_skill`, and the shared `confirm(question) -> bool` and `stdin_is_terminal()` (both `pub(crate)`). Reuse them; do not write new ones.
- **Atomic write:** `crate::config::roles::atomic_write(path, content)` (or its re-export).
- **Testing the plan:** the plan function takes the new project id as an argument (or a closure), so tests pin it. Tests use `tempfile::tempdir()` with an empty `.git` directory created inside. Never use the real repo or `~/.daemoneye`.
- Read only `skill.rs`'s enum, `run_skill` and `confirm`, and `src/config/factory_rexymcp.rs`, before your first write.

## Spec

1. **Break down** the work: the enum and wiring, the plan (steps 1 to 7), the commit (step 9), the prompt (step 8), the tests.
2. **Implement** it. Tests have fixed names:
   - `init_proposes_the_detected_preset`: a temp repo (`.git` plus `Cargo.toml`) plans:
     - the path `<repo>/.daemoneye/factory.toml`;
     - text that resolves to the rust preset's four gates;
     - the injected project id.
   - `init_imports_an_existing_rexymcp_toml`: a temp repo whose `rexymcp.toml` holds `[project] id` and four commands plans text that resolves to those commands and that id. The injected id is not used.
   - `init_refuses_an_existing_factory_toml`: an existing `.daemoneye/factory.toml` is refused, naming its path, and its content is unchanged afterwards.
   - `init_refuses_a_repo_it_cannot_place`: a directory without `.git` is refused with "not a git repository". A repo with `.git`, no marker file and no preset is refused with a message containing `--preset`.
   - `an_explicit_preset_wins_over_detection`: `Cargo.toml` is present, and `--preset go` plans text that resolves to the go gates.
   - `an_unknown_preset_name_is_refused`: `java` is refused, and the message lists `rust`, `go`, `python`, `typescript` and `custom`.
   - `init_names_the_missing_workflow_docs`:
     - a bare temp repo plans a missing-docs list naming `docs/dev/STANDARDS.md`, `docs/dev/WORKFLOW.md`, `docs/dev/NEXT.md` and `docs/dev/milestones`;
     - with all four present, the list is empty.
   - `committing_an_init_writes_the_file`: committing a plan creates `.daemoneye/` and the file, and `load_factory_repo` then loads it with the planned preset.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the existing-file check removed, which fails `init_refuses_an_existing_factory_toml`;
   - the import ignored, which fails `init_imports_an_existing_rexymcp_toml`.

   Restore each and show the test passing. Then give the four gate tails, and the output of the end-to-end criterion below.

## Acceptance criteria

- [ ] `grep -rhoE 'fn (init_proposes_the_detected_preset|init_imports_an_existing_rexymcp_toml|init_refuses_an_existing_factory_toml|init_refuses_a_repo_it_cannot_place|an_explicit_preset_wins_over_detection|an_unknown_preset_name_is_refused|init_names_the_missing_workflow_docs|committing_an_init_writes_the_file)\b' src/cli/commands | sort -u | wc -l` prints 8.
- [ ] **End to end**, after `cargo build`, from `bash -c`. This fails today, because `factory` is not a subcommand:
  ```
  T=$(mktemp -d); R=$T/repo; mkdir -p $R/.git; touch $R/Cargo.toml
  HOME=$T target/debug/daemoneye factory init $R --yes; echo "first=$?"
  grep -c 'preset = "rust"' $R/.daemoneye/factory.toml
  HOME=$T target/debug/daemoneye factory init $R --yes; echo "second=$?"
  R2=$T/repo2; mkdir -p $R2/.git; touch $R2/go.mod
  echo y | HOME=$T target/debug/daemoneye factory init $R2; echo "piped=$?"; test -e $R2/.daemoneye/factory.toml; echo "written=$?"
  ```
  It prints `first=0`, then `1`, then a non-zero `second=`, a non-zero `piped=`, and `written=1`.
- [ ] All four gates pass.

## Out of scope

- Seeding the workflow docs, and the M49 gate trial in a sandbox (a later phase).
- The chat path (a `factory` tool or `/factory`) and the always-asked agent tool (phases 06 and 07).
- `start`, `status`, `answer` and `stop` (phase 06).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 07:05 (started)

Work on `daemoneye factory init` has begun: the `FactoryCommands` enum, the
plan function (steps 1–7), the commit function (step 9) and the prompt (step
8), plus the eight pinned tests.

### Update — 2026-12-27 07:40 (end-to-end verification)

The acceptance criterion's script, run against the freshly built
`target/debug/daemoneye` (positive control: the same command twice — the
second must refuse, and the piped-stdin run must refuse and write nothing).

```
target: /tmp/tmp.iyE5gulkNx/repo/.daemoneye/factory.toml
# .daemoneye/factory.toml — written by `daemoneye factory init`.
...
preset = "rust"
...
workflow docs missing (a later step seeds them; init does not create them):
  /tmp/tmp.iyE5gulkNx/repo/docs/dev/STANDARDS.md
  /tmp/tmp.iyE5gulkNx/repo/docs/dev/WORKFLOW.md
  /tmp/tmp.iyE5gulkNx/repo/docs/dev/NEXT.md
  /tmp/tmp.iyE5gulkNx/repo/docs/dev/milestones
Wrote /tmp/tmp.iyE5gulkNx/repo/.daemoneye/factory.toml
first=0
1
/tmp/tmp.iyE5gulkNx/repo/.daemoneye/factory.toml already exists — refusing to overwrite it
Error: factory init refused
second=1
target: /tmp/tmp.iyE5gulkNx/repo2/.daemoneye/factory.toml
...
refusing to write off a terminal without --yes; pass --yes to skip the question
Error: factory init refused
piped=1
written=1
```

`grep -rhoE 'fn (...)' src/cli/commands | sort -u | wc -l` prints `8`.

### Update — 2026-12-27 07:45 (mutation evidence)

**Mutation 1 — the existing-file check removed** from `plan_init`:

```
test cli::commands::factory::tests::init_refuses_an_existing_factory_toml ... FAILED
test result: FAILED. 7 passed; 1 failed; 0 ignored; 0 measured; 5181 filtered out
```

Restored; `test result: ok. 1 passed; 0 failed`.

**Mutation 2 — the rexymcp.toml import ignored** (`imported` forced to
`None` in `plan_init`):

```
test cli::commands::factory::tests::init_imports_an_existing_rexymcp_toml ... FAILED
test result: FAILED. 7 passed; 1 failed; 0 ignored; 0 measured; 5181 filtered out
```

Restored; `test result: ok. 1 passed; 0 failed`.

### Update — 2026-12-27 07:50 (gate tails)

```
cargo fmt --all -- --check   → (clean)
cargo build                  → Finished `dev` profile [unoptimized + debuginfo] target(s)
cargo clippy --all-targets --all-features -- -D warnings → Finished `dev` profile
cargo test                   → test result: ok. 5179 passed; 0 failed; 10 ignored; ... (lib)
                               test result: ok. 16 passed; 0 failed; ... (hygiene)
                               all suites ok
```

### Update — 2026-12-27 07:26 (complete, server-authored)

**Summary:** Implemented `daemoneye factory init <repo> [--preset <name>] [--yes]` in a new `src/cli/commands/factory.rs` (~215 lines): a `FactoryCommands` clap enum wired into `main.rs` beside `Skill`, a `plan_init` function covering steps 1–7 (`.git` check, no-overwrite refusal, `rexymcp.toml` import via `import_rexymcp_toml`, preset choice — explicit `--preset` over `detect_preset`, `generate_factory_toml` + `resolve_factory_repo` check, missing-workflow-docs note), a `commit_init` step-9 writer using `create_dir_all` + `atomic_write`, and the step-8 prompt reusing skill's `confirm`/`stdin_is_terminal`. All eight pinned tests were written and pass.

**Notes for review:**
- Both production mutations were exercised: removing the existing-file check failed `init_refuses_an_existing_factory_toml`; forcing the import to `None` failed `init_imports_an_existing_rexymcp_toml`. Each was restored and shown passing again.
- End-to-end script output matches the spec exactly: `first=0`, grep count `1`, non-zero `second=`, non-zero `piped=`, `written=1`.
- `main.rs` crossed the 800-line production cap (807) with the new enum variant + dispatch arm; per the phase doc's instruction I added one `file src/main.rs 807` line to `tests/hygiene_allowlist.txt` citing this phase.
- No doc-truth test failures occurred, so no doc edits beyond the phase's own Update Log were needed. All four gates pass clean; working tree committed (two commits: the feature, the phase-doc evidence).

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
 ok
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
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.80s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.25.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 9.51s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (882414): No such process
kill: (-883108): No such process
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

- `docs/dev/milestones/M54-factory/phase-02f-factory-init.md` — +71 -0
- `src/cli/commands/factory.rs` — +209 -0
- `src/cli/commands/factory_tests.rs` — +170 -0
- `src/cli/commands/mod.rs` — +2 -0
- `src/main.rs` — +7 -0
- `tests/hygiene_allowlist.txt` — +4 -0

**Commit:** ddafda318820a1d9bb85a7c5a680e43b4d21b849

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-27

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none
- **Calibration:** none

Reviewer re-run: `cargo fmt --all` left the tree clean, `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings` finished with no warnings, and `cargo test` passed with `test result: ok. 5179 passed; 0 failed; 10 ignored` for the lib and every other suite ok. The test-name grep prints 8. The end-to-end criterion, run from `bash -c` against a scratch HOME, printed `first=0`, `1`, `second=1`, `piped=1`, `written=1`. Under `script` (a real terminal), `n` printed `Write <path>? [y/N] Nothing written.`, exited 0 and created no `.daemoneye/`; `y` printed `Wrote <path>`. Also checked by hand: no `.git` → "not a git repository"; `--preset java` lists the five; no marker → names the four files and `--preset`; `custom` with no import is refused; a bad `rexymcp.toml` refuses before the preset check; an imported command holding a control character is refused with the resolver's message, and no text is shown; a `.git` file (worktree) is accepted. The refusals run in the spec's order, and `commit_init` runs only after the plan and the prompt. The missing-docs note joins the resolved `docs_root`. `confirm` and `stdin_is_terminal` are imported from `skill.rs`, not copied. `file src/main.rs 807` has its phase-and-reason comment, and 807 is the pre-phase 800 plus the seven production lines the phase added to `main.rs`. The mutation evidence names both mutations and pins the `test result:` lines. No files under the real HOME's `~/.daemoneye` (outside `var/`) changed after the dispatch marker.

Non-blocking findings, for a later phase:
- `import_steps` treats a `rexymcp.toml` it cannot read (not UTF-8, unreadable, a directory) as absent, so `init` goes on with a new id and the preset's commands. Step 3 asks for a refusal.
- `daemoneye factory --help` reads "… then start, watch, answer and stop (phase 06)". That is a phase number, and commands that do not exist yet, in user-facing help.
- The executor's end-to-end entry cuts the generated file down to `...`. STANDARDS §1 asks for mechanically captured output. The reviewer's own run matches it line for line.
- 02e's `generate_factory_toml` still writes a control character as `\u{7}`, which is not valid TOML. 02f's resolve check catches it, as the spec intended.
- A dangling symlink at `.daemoneye/factory.toml` passes the `exists()` check, and the atomic write would replace the link.
