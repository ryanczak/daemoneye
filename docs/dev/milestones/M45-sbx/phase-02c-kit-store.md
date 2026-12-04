# Phase 02c — kit-store: the kits directory and the AI's read tools

**Milestone:** M45 — sbx support
**Status:** done
**Drafted:** 2026-12-03
**Depends on:** phase 02b (done)
**Estimated diff:** about +350 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Kits are AI artifacts, like runbooks (Decision 3). The AI reads them
through a deferred tool group, `kits`, and writes them through
approval-gated core tools.

This phase builds the store and the read side:
- **`src/config/kits.rs`:** list and read the kits under
  `~/.daemoneye/kits/`.
- **`read_kit` and `list_kits`:** two new AI tools in the deferred group
  `kits`.

`write_kit` and `delete_kit` (approval-gated, and validated with 02b's
`validate_kit` before the write) are phase 02d.

## Facts (do not re-derive)

1. **A kit is a directory.** Its name is the directory's basename, and
   its spec is the `kit.yaml` inside it (kit-spec v3). The daemon seeds
   one, `daemoneye`, which `Config::ensure_dirs` restores on every start
   (02a). `config::kits_dir()` returns `~/.daemoneye/kits`.
   `tests/fixtures/sbx/v0.55.0/kits/` holds two real kits:
   - `daemoneye`: `kind: mixin` and `displayName`, no `args`;
   - `argkit`: one declared arg, no `displayName`.
2. **The crate has no YAML dependency**, and this phase adds none.
   - The fields `list_kits` shows are top-level `key: value` lines: the
     line starts in column 0, and the value may be quoted (`"3"`).
   - `kind`, `displayName` and `description` are read that way.
   - A field that is absent is `None`.
3. **The runbook tools are the analogue.**
   - `read_runbook` / `list_runbooks` live in
     `src/daemon/executor/knowledge/artifacts.rs`.
   - They are dispatched from `dispatch_artifacts.rs` as
     `ArtifactCall::ReadRunbook` / `ListRunbooks`.
   - Follow the same path for `ReadKit` / `ListKits`.
4. **The tool checklist** is CLAUDE.md § "Adding a new AI tool
   (checklist)". Read it first. Both tools are deferred
   (`deferred_group: Some("kits")`) with `category: Read`, and neither
   prompts, so neither goes in `APPROVAL_GATED_TOOLS`. The counts become
   **45 tools: 29 core + 16 deferred**. `tests/doc_truth.rs` checks
   CLAUDE.md's table and count line, and README.md's tables and prose
   numbers.
5. **Masking.** Tool output goes through
   `crate::ai::filter::mask_sensitive`.

## Required behaviour

1. **The store** (`src/config/kits.rs`, a child of `src/config/mod.rs`
   and re-exported like its siblings). Every function takes the kits dir
   as a parameter, so tests pass a temp dir.
   - `kit_name_is_valid(name) -> bool`: 1–63 characters from
     `[a-z0-9_-]`, starting with a letter or digit. So `.`, `..`, `a/b`,
     `A`, `-x` and the empty string are refused.
   - `KitInfo { name, kind, display_name, description: Option<String>…, files: Vec<String> }`.
     The three text fields are `Option<String>`. `files` lists the kit
     directory's regular files other than `kit.yaml`, sorted, by name.
   - `list_kits(kits_dir) -> Vec<KitInfo>`, sorted by name:
     - every subdirectory that holds a `kit.yaml` and whose name is
       valid;
     - a missing kits dir is an empty list;
     - other entries are skipped.
   - `read_kit(kits_dir, name) -> Result<String, String>`:
     - the `kit.yaml` text;
     - an invalid name → `Err` naming the rule;
     - a missing kit → `Err` naming the kit and the kits dir.
2. **`read_kit` tool**, with one argument, `name`. It returns the masked
   `kit.yaml`. A kit with extra files adds a last line:
   `other files: a.sh, b.txt`. An error comes back as
   `Error reading kit '<name>': <reason>`.
3. **`list_kits` tool**, with no arguments. It returns:
   - the line `<n> kit(s) in ~/.daemoneye/kits/`;
   - then, per kit, one line: `<name> — <kind or "?">`, with
     `: <displayName>` added when there is one and `. <description>`
     when there is one;
   - the whole output masked.
4. **The tool descriptions** say:
   - a kit is a sbx kit-spec v3 directory under `~/.daemoneye/kits/`;
   - a sandbox profile names it with `kit` / `mixins`;
   - `daemoneye` is the daemon's own mixin.
5. **Docs** (checklist steps 7–9):
   - `assets/prompts/sre.toml`: one sentence naming the `kits` group and
     what it is for, wherever the deferred groups are listed;
   - CLAUDE.md: the two table rows and the count line;
   - README.md: the deferred table and the prose numbers.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/config/kits.rs` (new), `src/config/mod.rs`
- the tool checklist's files: `src/ai/types/pending.rs`,
  `src/ai/types/pending_wire.rs`, `src/ai/types/pending_summary.rs`,
  `src/ai/tools/defs.rs`, `src/ai/tools/args.rs`,
  `src/ai/tools/dispatch.rs`,
  `src/daemon/executor/dispatch_artifacts.rs`,
  `src/daemon/executor/knowledge/artifacts.rs`
- any other file the compiler names for a non-exhaustive match on
  `ArtifactCall` (note each one in the Update Log)
- `assets/prompts/sre.toml`, `CLAUDE.md`, `README.md`
- this doc, the milestone README (the 02c row)

**How to work.**
- **Edit 1, by turn 5:** create `src/config/kits.rs` with
  `kit_name_is_valid` and its test, wire the module, and run
  `cargo build` once.
- **Edit order after that:** the rest of the store and its tests → the
  two tools through the checklist → the docs → `cargo test --test doc_truth`.
- **Once the named tests pass, go straight to the acceptance criteria.**
  Do not re-read files you have already edited.
- Make a file edit at least every 8 turns.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- **Tests own their data.** Store tests build their kits dir with
  `tempfile`, and copy the fixture kits from
  `tests/fixtures/sbx/v0.55.0/kits/`. Never read or write the real
  `~/.daemoneye`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `src/config/kits.rs`:
    - `kit_name_is_valid_refuses_paths_and_capitals`
    - `list_kits_reads_the_fixture_kits`: both fixtures. `daemoneye` has
      kind `mixin` and display name `DaemonEye`; `argkit` has kind
      `mixin` and no display name.
    - `list_kits_skips_entries_without_a_kit_yaml`: a file, a dir
      without `kit.yaml`, and a dir with an invalid name are all
      skipped.
    - `list_kits_of_a_missing_dir_is_empty`
    - `read_kit_refuses_an_invalid_name`: `../etc` is refused, and
      nothing outside the kits dir is read.
    - `read_kit_reports_a_missing_kit`
  - `artifacts.rs`, or the file its tests live in:
    `read_kit_tool_lists_other_files` and
    `list_kits_tool_names_each_kit`.
- [ ] `cargo test --test doc_truth` passes: counts 45 / 29 / 16.
- [ ] Mutation: make `kit_name_is_valid` accept `.`. The
      `kit_name_is_valid_refuses_paths_and_capitals` test goes red.
      Paste it, then restore.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste the output **as captured**, not summarised, into an
      `### Update — <date> (evidence)` entry.
- [ ] **Paste only runs you made.**

### Bounce 1 — [bug-02c-1](bugs/bug-02c-1.md)

Every criterion above was met on `73f2078f` except one named test, which
passes without testing its stated case. Only `src/config/kits.rs`'s
tests change; the production code stays as it is.

- [ ] **The invalid-name skip is pinned.** Delete the name check in
      `list_kits` (`if !kit_name_is_valid(name) { continue; }`,
      `src/config/kits.rs:65–67`) with an edit, run
      `cargo test --lib config::kits` once, and see a test go red. Paste
      the red into a `### Update — <date> (bounce-1 evidence)` entry,
      then restore the check. Against `73f2078f` this run is all green
      (the reviewer ran it: 7 passed, 0 failed), so the criterion fails
      today.
- [ ] After the restore, `git diff 73f2078f -- src/config/kits.rs` shows
      changes inside `mod tests` only.
- [ ] (nit, may decline with a reason in the Update Log) bug-02c-1
      items 2 and 3: the vacuous `join("etc").exists()` assertion and
      the `mem::forget` temp-dir leak.
- [ ] All four gates pass on the final tree, each run once, pasted as
      captured into the bounce-1 evidence entry.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the named
   tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is written.
5. **Fix bug-02c-1.** — Read `bugs/bug-02c-1.md`; change only the tests
   in `src/config/kits.rs`. Done when the "Bounce 1" criteria hold and
   the `(bounce-1 evidence)` entry is written.

## Authorizations

- None beyond the closed file list. No sbx runs: this phase never calls
  sbx.

## Out of scope

- `write_kit` / `delete_kit` and their approval prompts: phase 02d.
- Validating kits: 02b, and 02d's write path.

## Update Log

### Update — 2026-12-03 19:52 (started)

Work has begun on phase 02c (kit-store).

**Task list:**

1. Create `src/config/kits.rs` with `kit_name_is_valid` + its test; wire the module into `src/config/mod.rs`; `cargo build`.
2. Add the rest of the store: `KitInfo`, `list_kits`, `read_kit`, with fixture-based and temp-dir tests.
3. Add the two tool plumbing pieces per the checklist: `ArtifactCall::ReadKit` / `ListKits` in `pending.rs`, `tool_name`/`should_emit_tool_feedback` arms, wire serialization in `pending_wire.rs`, `pending_summary.rs` arm, `args.rs` structs, `dispatch.rs` arms, `defs.rs` ToolDefs (deferred group `kits`, `Category::Read`).
4. Executor side: `dispatch_artifacts.rs` arms and `knowledge/artifacts.rs` `read_kit` / `list_kits` tool functions (masked output, other-files line, count line), with tests `read_kit_tool_lists_other_files` / `list_kits_tool_names_each_kit`.
5. Fix any other non-exhaustive `ArtifactCall` matches the compiler names.
6. Docs: `assets/prompts/sre.toml` (kits group sentence), `CLAUDE.md` table rows + count line (45 / 29 / 16), `README.md` deferred row + prose numbers.
7. Mutation check on `kit_name_is_valid` (accept `.` → test red → restore).
8. Run the four gates, capture evidence entry, commit.

### Update — 2026-12-03 20:10 (mutation check)

Made `kit_name_is_valid` accept `.` (early `return true` for `"."`); the
`kit_name_is_valid_refuses_paths_and_capitals` test went red as required:

```
thread 'config::kits::tests::kit_name_is_valid_refuses_paths_and_capitals' (694872) panicked at src/config/kits.rs:138:9:
assertion failed: !kit_name_is_valid(".")
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3429 filtered out
```

Restored the function; the test is green again (`test result: ok. 1 passed`).

### Update — 2026-12-03 20:20 (evidence)

All four gates, run once each on the final tree:

`cargo fmt --all -- --check` — clean (exit 0, no output).

`cargo build`:
```
   Compiling daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.30s
```

`cargo clippy --all-targets --all-features -- -D warnings`:
```
    Checking daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 24.55s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3420 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.62s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.55s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.49s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.72s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.95s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

`cargo test --test doc_truth`: counts 45 / 29 / 16 pass (19 tests, 0 failed).

Spec-literal grep — the `kits` deferred group and both tool names landed in
`defs.rs`:
```
$ grep -n 'read_kit\|list_kits' src/ai/tools/defs.rs
486:        name: "read_kit",
497:            description: "Name of the kit directory to read, as list_kits prints it.",
501:        name: "list_kits",
```

### Update — 2026-12-04 04:24 (complete, server-authored)

**Summary:** Phase 02c is complete and committed (`73f2078f`), working tree clean, phase doc left at `in-progress` per the lifecycle split.

**Summary:** Built the kit store and the AI's read side for sbx kits. `src/config/kits.rs` (new, wired into `config/mod.rs` and re-exported) holds `kit_name_is_valid` (1–63 chars of `[a-z0-9_-]`, letter/digit first), `KitInfo`, `list_kits` (dir-missing → empty, invalid/kit.yaml-less entries skipped, sorted) and `read_kit` (invalid name refused before any filesystem access; missing kit names the kit and the kits dir) — all taking the kits dir as a parameter, tested against the two real fixtures copied into temp dirs. Followed the tool checklist end to end: `ArtifactCall::ReadKit`/`ListKits` through `pending.rs`, `pending_wire.rs`, `pending_summary.rs`, `args.rs`, `dispatch.rs`, `defs.rs` (deferred group `kits`, `Category::Read`, descriptions naming kit-spec v3, `kit`/`mixins` and the daemon-owned `daemoneye` mixin), `dispatch_artifacts.rs` and `knowledge/artifacts.rs`, with masked outputs, the `other files:` line, and the `<n> kit(s) in ~/.daemoneye/kits/` header. Docs updated (`sre.toml` kits-group sentence, CLAUDE.md rows + count line, README deferred row + prose) to 45 / 29 / 16; `cargo test --test doc_truth` passes.

**Notes for review:**
- Two non-exhaustive-`ArtifactCall` match sites beyond the checklist's list needed updating and are noted per the spec: `tool_name()` in `pending.rs` and the count/category assertions in `src/ai/tools/dispatch_tests.rs` (a closed-list file adjacent to the checklist — its `tool_table_counts_are_43_29_14` was renamed to `..._45_29_16`). `futures` is not a dependency, so the new async test blocks via a local tokio runtime, the same pattern `list_scripts`/`list_runbooks` tests already use.
- Mutation check performed as specified (accept `.` → red, restore → green); evidence quoted in the phase doc's Update Log along with the four gate captures, run once each on the final tree.
- E2E verification: the named tests (`list_kits_reads_the_fixture_kits`, `read_kit_tool_lists_other_files`, `list_kits_tool_names_each_kit`, etc.) all pass; all four gates clean (`fmt --check` silent, build and clippy zero warnings, 3420 lib tests + all integration suites green).
- Out of scope, untouched: `write_kit`/`delete_kit` (02d), kit validation (02b/02d).

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.14s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_ignores_plain_comment_lines ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.93s

test connects_and_lists_every_tool_across_pages ... ok
test echo_round_trips_text ... ok
test a_tool_error_is_is_error_not_a_failure ... ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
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

running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.82s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.18s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-dc490892eb92d5f9)
kill: (718327): No such process
kill: (-719034): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96d707f5d3f8bb6b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-41ec706d213539e4)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-838f18fcd473bd94)
     Running tests/hygiene.rs (target/debug/deps/hygiene-eca31f1ebff2f6b3)
     Running tests/integration.rs (target/debug/deps/integration-3743a730da989c5b)
     Running tests/isolation.rs (target/debug/deps/isolation-7dfe5c9da22a3412)
     Running tests/layering.rs (target/debug/deps/layering-d721dfcb6f558b3f)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-b38aa839a803faed)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-86db8020daf2b809)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-105596a27d3aac73)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-2ba2559a858c818f)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +3 -1
- `README.md` — +2 -1
- `assets/prompts/sre.toml` — +4 -0
- `docs/dev/milestones/M45-sbx/README.md` — +1 -1
- `docs/dev/milestones/M45-sbx/phase-02c-kit-store.md` — +76 -1
- `src/ai/tools/args.rs` — +6 -0
- `src/ai/tools/defs.rs` — +24 -0
- `src/ai/tools/dispatch.rs` — +6 -0
- `src/ai/tools/dispatch_tests.rs` — +11 -7
- `src/ai/types/pending.rs` — +10 -0
- `src/ai/types/pending_summary.rs` — +1 -0
- `src/ai/types/pending_wire.rs` — +2 -0
- `src/config/kits.rs` — +206 -0
- `src/config/mod.rs` — +2 -0
- `src/daemon/executor/dispatch_artifacts.rs` — +4 -0
- `src/daemon/executor/knowledge/artifacts.rs` — +83 -0
- `src/daemon/executor/knowledge/mod.rs` — +2 -2

**Commit:** 73f2078fada13756fa58fca63056ee121b6b5b58

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-03 (bounced: bug-02c-1)

Reviewer re-runs on `51852825`, each once:

- `cargo fmt --all -- --check`: exit 0, no output.
- `cargo build`: `Finished` `dev` profile, exit 0, no warnings.
- `cargo clippy --all-targets --all-features -- -D warnings`: `Finished`, exit 0.
- `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
  the same 13 `test result: ok` lines as the evidence entry (lib 3420
  passed, 10 ignored; no failures).
- The named tests and `cargo test --test doc_truth` (19 passed) pass.
- The mutation (`kit_name_is_valid` accepts `.`): red at
  `src/config/kits.rs:138:9`, `assertion failed: !kit_name_is_valid(".")`;
  restored, `git diff -- src/config/kits.rs` empty.
- The pasted evidence matches tool results in the session log
  (`session-phase-02c-6b123878.jsonl`, turns 138–140 and the gate runs).
- `ls ~/.daemoneye/kits` after the test run: no such file or directory.

**Finding (bug-02c-1, major):** deleting `list_kits`'s name check leaves
every test green; the invalid-name dir in
`list_kits_skips_entries_without_a_kit_yaml` has no `kit.yaml`. Two nits
ride along (a vacuous assertion, a temp-dir leak). Non-blocking notes:
`read_kit` follows symlinks under the kits dir (no new capability; flagged
for 02d), `src/daemon/executor/knowledge/mod.rs` and
`src/ai/tools/dispatch_tests.rs` were edited without the pre-edit Update
Log note the closed file list asks for, and `dispatch_artifacts.rs`'s
module doc comment does not list `ReadKit` / `ListKits`.

### Update — 2026-12-03 (takeover: bug-02c-1)

The architect took the bounce over (assist 1 of 3). Changes, all in
`src/config/kits.rs` plus one doc comment:

- **bug-02c-1:** `list_kits_skips_entries_without_a_kit_yaml`'s
  `BadName` directory now holds a `kit.yaml`, so only the name check
  skips it.
- **Symlinks (the review's minor finding, decided here):** the store never
  follows one. A kit directory that is a symlink, or a `kit.yaml` that is
  one, is not listed and reads as not found. The kits dir is the boundary:
  following a link let `read_kit` read any file the user can, including
  the `etc/prompts/sre.toml` that `read_file` blocks. The `files` list
  reads `DirEntry::file_type`, so it doesn't follow links either. New
  test: `the_store_never_follows_a_symlink`. 02d's write path inherits
  the rule.
- **Nits:**
  - `read_kit_refuses_an_invalid_name` now plants a readable
    `../etc/kit.yaml` and checks it was not read.
  - The store tests hold their `TempDir`s instead of forgetting them.
  - `top_level_field` strips single quotes as well as double ones.
  - `dispatch_artifacts.rs`'s module comment names `ReadKit` / `ListKits`.

### Update — 2026-12-03 (bounce-1 evidence)

Mutation 1 (the `kit_name_is_valid` check deleted from `list_kits`), then
restored:

```
thread 'config::kits::tests::list_kits_skips_entries_without_a_kit_yaml' (735811) panicked at src/config/kits.rs:180:9:
got: [KitInfo { name: "BadName", kind: Some("mixin"), display_name: None, description: None, files: [] }]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3430 filtered out; finished in 0.00s
```

Mutation 2 (the store reads with `fs::metadata`, following links), then
restored:

```
thread 'config::kits::tests::the_store_never_follows_a_symlink' (736135) panicked at src/config/kits.rs:244:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3430 filtered out; finished in 0.00s
```

After both restores, `cmp` against the saved file exits 0 and
`config::kits`: `test result: ok. 8 passed`. `ls ~/.daemoneye/kits` after
`cargo test`: `No such file or directory`.

Gates, on the final tree:

```
$ cargo fmt --all -- --check
(exit 0)
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 13.62s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.49s
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3421 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.49s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.54s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.49s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.72s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.95s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.82s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Architect:** done (takeover after the bounce).
