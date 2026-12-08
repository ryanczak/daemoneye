# Phase 02 — skill-store: the skills directory, the lock file, the content hash, and `daemoneye skill list / info / check`

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-07
**Depends on:** phase 01 (done)
**Estimated diff:** about +700 / −10 lines (about half of it tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-07 — drafted (todo).
- 2026-12-08 — in-progress (implementation complete, gates and evidence
  recorded) → review.
- 2026-12-07 — review → in-progress: bounced on
  [bug-02-1](bugs/bug-02-1.md). An unreadable locked skill drops its lock
  entry and reads `untracked`. `check`'s exit code is untested. There is
  a production `unreachable!`. Criteria 10–13 are new.
- 2026-12-07 — in-progress (architect takeover of bug-02-1) → done
  (escalated).

## Goal

DaemonEye finds the skills installed under `~/.daemoneye/skills/` and
knows where each one came from and whether it has changed since. A
user can see them with `daemoneye skill list`, `skill info <name>` and
`skill check`. Nothing installs a skill yet (phase 04), and the model
does not see them yet (phase 03).

## Architecture references

- `docs/design/m47-skills.md` § 3 (storage) and § 8 (the CLI).
- `src/skills/load.rs`: `parse_skill(dir, text, Strictness)` from phase
  01. Use it at `Strictness::Load`.
- Analogues:
  - `kits_dir()` and its rows in `src/config/path_audit.rs` and
    `src/config/lifecycle.rs`;
  - `Config::ensure_dirs` in `src/config/seeds.rs`;
  - the atomic rewrite in `src/daemon/executor/sbx_cloud_ledger.rs`
    (`write_names`);
  - the `flock` in `src/instance.rs`;
  - `daemoneye mcp list` (`src/cli/commands/mcp.rs`): a run function
    plus a pure render.

## Required behaviour

1. **The directory.** `skills_dir()` (`~/.daemoneye/skills/`) sits beside
   `kits_dir()`. `Config::ensure_dirs` creates it. Add path-audit and
   lifecycle rows for `skills` and `skills/.lock.json`: both
   `KeepForever`, user content. The existing path-audit and lifecycle
   tests say what a row needs.

2. **The scan** (`src/skills/`). It takes a root directory (tests pass a
   temp dir) and returns one entry per immediate subdirectory holding
   `SKILL.md`, or `skill.md` when `SKILL.md` is absent. The entries are
   sorted by directory name.
   - **Identity.** The **directory name** is the skill's identity. It is
     what `info` takes, and what install creates in phase 04.
   - **Skipped silently:** entries whose name starts with `.`, and plain
     files.
   - **Skipped with a `Warning`:** a symlinked directory. A directory with
     no `SKILL.md` is listed as invalid with an `Error`.
   - **File cap.** A `SKILL.md` over 1 MiB is not read, and the skill is
     invalid with an `Error`.
   - **Each entry carries:** the directory name, the path, the
     `Option<Skill>` and diagnostics from `parse_skill` at `Load`, the
     status (Required behaviour 4), and the lock entry if there is one.
   - **Duplicate names.** When two valid skills have the same frontmatter
     `name`, the later directory (in sorted order) gets a `Warning` naming
     the earlier one.

3. **The lock file.** `skills/.lock.json` holds
   `{ "version": 1, "skills": { "<dir name>": entry } }`. Each entry is
   `source` (`kind`: `git` | `local` | `archive` | `url` | `authored`,
   and `spec`: the string the user gave), `commit` (optional), `sha256`
   (optional), `content_hash`, `installed_at` (RFC 3339), `origin`
   (`installed` | `authored`) and `audit_warnings` (a list of strings).
   Every optional field has a serde default.
   - **Reading.** A missing file reads as empty. An unreadable or
     unparseable file, or one with a `version` other than 1, is an
     `Error` diagnostic; the scan carries on with no lock entries and
     never rewrites the file.
   - **Writing.** One read-modify-write function: an exclusive `flock` on
     `skills/.lock.json.lck` held across the read, the caller's change,
     and an atomic write (a temp file in the same directory, then rename),
     mode `0600`. Nothing calls it in this phase except its tests; phase
     04 is the first writer. Make it `pub` so clippy does not flag dead
     code.

4. **The content hash and status.** `content_hash(dir)` is
   `sha256:<hex>`, computed over every file under the skill directory:
   - Order: sort the files by their `/`-joined relative path.
   - For each file, feed the path bytes, a NUL, the file's bytes, then a
     NUL.
   - A symlink inside the directory is not followed: feed its target
     path in place of its bytes.

   The status follows from the lock:
   - `Tracked`: a lock entry exists and the hash matches.
   - `Modified`: a lock entry exists and the hash differs.
   - `Untracked`: there is no lock entry.
   - `Missing`: a lock entry exists with no directory. List it, with no
     skill.

   Add `sha2` (version `0.11`) as a direct dependency. It is already in
   the tree through `rmcp`, so `Cargo.lock` gains no new crate.

5. **The CLI.** `daemoneye skill list | info <name> | check` reads the
   disk directly; no daemon is needed.
   - **Where the code goes.** `src/main.rs` is close to its 800-line cap.
     Define the subcommand enum in `src/cli/commands/skill.rs` and
     re-export it as `cli::ConfigCommands` is. `main.rs` gains only the
     `Skill { cmd }` variant and its dispatch arm.
   - **`list`.** One line per entry: the name, the status, `valid` or
     `invalid`, the readiness (`ready`, or `needs: …` from
     `Requirements::missing` with the real host probe), and the
     description cut to 60 characters. With no skills it prints
     `no skills installed in <path>`.
   - **`info <name>`.** Every readout field, the ignored fields, the
     requirements and what is missing, every diagnostic, and the lock
     entry. An unknown name exits 1 with a message that lists the
     installed names.
   - **`check`.** Every diagnostic of every skill and of the lock file,
     each as `<severity> <file> <key path>: <message>`, then a count
     line. It exits 1 when any diagnostic is an `Error`.
   - Each command is a pure render over the scan result, plus a thin
     `run_` function.

6. **Carry items from the phase 01 review** (small):
   - In `name_rules_flag_every_bad_name`, test `-pdf` in a directory
     named `-pdf` and `pdf-` in a directory named `pdf-`. That isolates
     the leading/trailing-hyphen rule from the directory-mismatch rule.
     Assert each yields exactly the one hyphen diagnostic.
   - Drop the unused `_strictness` parameter of `description_or_skip` in
     `src/skills/load.rs`.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `Cargo.toml`, `Cargo.lock`
- `src/config/load.rs`, `src/config/seeds.rs`,
  `src/config/path_audit.rs`, `src/config/lifecycle.rs`, and their
  existing test files if a table test needs a new expectation
- `src/skills/` (new files `store.rs`, `lock.rs` and their `*_tests.rs`,
  or as you see fit; `load.rs`, `mod.rs` and `validate_tests.rs` for the
  carry items)
- `src/cli/commands/skill.rs` (+ tests), `src/cli/commands/mod.rs`,
  `src/cli/mod.rs`, `src/main.rs`
- this phase doc (Update Log)

**Edit order.** Make your first edit by turn 25.
1. The two carry items.
2. `skills_dir`, `ensure_dirs` and the table rows.
3. The lock and hash tests, red; then the lock and hash.
4. The scan tests, red; then the scan.
5. The CLI render tests, red; then the CLI and `main.rs`.
6. The gates.

## Gotchas

- **Real HOME.** Scan and lock tests take a root path and use a
  `tempfile::tempdir()`. Never call `skills_dir()` in a test without
  `crate::test_home_guard()`: take it once (it is not re-entrant), point
  `HOME` at a temp dir, and run `Config::ensure_dirs()`. Any test that
  reaches `ensure_dirs` must hold the guard. The real-HOME criterion
  below catches a leak.
- **Hygiene caps.** At most 800 production lines per file, at most 2000
  test lines, at most 150 lines per function. Never add an allowlist
  line.
- **The `lint_fix` hook** deletes imports that only tests use. Keep
  test-only imports inside the test modules.
- **`flock` in tests.** Holding a lock across a blocking test callback
  hangs the test. Test the read-modify-write sequentially, not with
  threads contending.

## Acceptance criteria

1. `cargo test --lib -- skills::` passes. The new tests include these
   names, and this loop prints nothing:
   `for t in scan_lists_skill_directories_sorted scan_skips_dot_entries_and_files scan_warns_on_a_symlinked_directory scan_reads_lowercase_skill_md scan_marks_a_directory_without_skill_md_invalid scan_refuses_an_oversized_skill_md scan_warns_on_a_duplicate_name lock_missing_reads_empty lock_round_trips lock_with_an_unknown_version_is_an_error lock_update_writes_atomically_with_mode_0600 content_hash_is_stable_and_order_independent content_hash_changes_when_a_file_changes status_is_tracked_modified_untracked_or_missing; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done`
   - `content_hash_is_stable_and_order_independent`: the same files
     written in two different orders hash the same.
   - `content_hash_changes_when_a_file_changes`: one changed byte
     changes the hash, and so does a rename.
2. `cargo test --lib -- cli::commands::skill` passes, with render tests
   for:
   - `list` on an empty root;
   - `list` with a valid, an invalid and a modified skill;
   - `info` on an unknown name, listing the installed names;
   - `check`'s exit code (1 with an `Error`, 0 with only `Warning`s).
3. `name_rules_flag_every_bad_name` passes with the isolated hyphen cases.
   `grep -n '_strictness' src/skills/load.rs` prints nothing.
4. `cargo test --lib -- config::path_audit config::lifecycle` passes,
   and `grep -c '"skills' src/config/path_audit.rs src/config/lifecycle.rs`
   counts at least 2 in each file.
5. An end-to-end run against a throwaway HOME, run once from one
   `bash -c`:
   `H=$(mktemp -d); mkdir -p $H/.daemoneye/skills/pdf && printf -- '---\nname: pdf\ndescription: Read PDFs.\n---\nbody\n' > $H/.daemoneye/skills/pdf/SKILL.md && HOME=$H ./target/debug/daemoneye skill list; HOME=$H ./target/debug/daemoneye skill check; echo "check_exit=$?"; HOME=$H ./target/debug/daemoneye skill info nope; echo "info_exit=$?"; rm -rf $H`
   - The `list` line names `pdf`, `untracked`, `valid` and `ready`.
   - `check_exit=0`.
   - `info nope` names `pdf`, and `info_exit=1`.
6. **Preservation:** `git diff --stat HEAD -- src/daemon src/ai src/ipc.rs src/ipc_types.rs tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing, and `cargo tree -d 2>/dev/null | grep -c '^sha2'`
   prints `0`, as it does before the phase (`sha2` gains no new version).
7. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-02-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/skills -newer /tmp/de-m47-02-marker 2>/dev/null`
   prints nothing.
8. **Preservation:** the four gates pass: `cargo fmt --all -- --check`,
   `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`
   and `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
9. **Mechanical evidence.** Run each command above with its output
   redirected to a file. Paste each file into the Update Log unedited,
   with whole `test result:` lines. Mutation-check one new test: break
   the line it covers, paste the red `test result:` line, then revert.
10. **Bug 02-1 § 1: an unreadable locked skill keeps its lock entry.**
    A store test named
    `scan_keeps_the_lock_entry_of_an_unreadable_skill` covers two locked
    skills. One directory has no `SKILL.md`. The other has a `SKILL.md`
    over 1 MiB. For each, the test asserts that the status is not
    `Untracked` and that `lock_entry` is `Some`.
    `grep -rqE 'fn scan_keeps_the_lock_entry_of_an_unreadable_skill\b' src/skills || echo missing`
    prints nothing, and `cargo test --lib -- scan_keeps_the_lock_entry_of_an_unreadable_skill`
    gives `test result: ok. 1 passed`. Run this end to end once, from one
    `bash -c`:
    `H=$(mktemp -d); S=$H/.daemoneye/skills; mkdir -p $S/pdf $S/big && echo x > $S/pdf/notes.txt && head -c 1100000 /dev/zero | tr '\0' a > $S/big/SKILL.md && printf '{"version":1,"skills":{"pdf":{"content_hash":"sha256:x","installed_at":"2026-12-07T00:00:00Z"},"big":{"content_hash":"sha256:y","installed_at":"2026-12-07T00:00:00Z"}}}' > $S/.lock.json && HOME=$H ./target/debug/daemoneye skill list; HOME=$H ./target/debug/daemoneye skill info pdf | grep '^lock:'; rm -rf "$H"`.
    Neither `list` line contains `untracked`. The `lock:` line is not
    `lock: (none — untracked)`.
11. **Bug 02-1 § 2: `check`'s exit code is tested through production
    code.** The `Check` arm of `run_skill` takes its exit decision from
    `check_exit_code(&Scan) -> i32`, a function in
    `src/cli/commands/skill.rs`. The test `check_exit_code_is_1_on_an_error_and_0_on_warnings_only`
    calls it three times: on a scan with a skill `Error` (1), on one
    with a lock-file `Error` (1), and on one with only `Warning`s (0).
    `grep -c 'check_exit_code(' src/cli/commands/skill.rs` prints at
    least `2`. `grep -cE 'fn check_exit_code_is_1_on_an_error_and_0_on_warnings_only\b' src/cli/commands/skill_tests.rs`
    prints `1`. Mutation-check it: change `Severity::Error` in
    `check_exit_code` to `Severity::Warning`, paste the red
    `test result:` line, then revert.
12. **Bug 02-1 § 3: no panic in production.**
    `grep -nE 'unreachable!|panic!\(|\.unwrap\(\)|\.expect\(' src/skills/lock.rs src/skills/store.rs src/cli/commands/skill.rs`
    prints nothing.
13. Criteria 1–9 still hold after the fix.

## Test plan

- Unit tests in `src/skills/*_tests.rs` and
  `src/cli/commands/skill*_tests.rs` (criteria 1–3).
- The existing path-audit and lifecycle table tests (criterion 4).
- The end-to-end CLI run against a temp HOME (criterion 5).

## Authorizations

- `sha2 = "0.11"` as a direct dependency (already in the tree through
  `rmcp`). Nothing else.
- No IPC change, no new `unsafe`, no config key. Take the lock with
  std's `File::lock()`, the safe `flock` that `src/instance.rs` already
  uses (as `try_lock`).

## Out of scope

- Writing skills: install, update, remove and authoring (phases 04–08).
  Phase 04 is the first caller of the lock writer.
- The catalog and `activate_skill` (phase 03).
- The doctor row and the artifact index (phase 11).
- CLAUDE.md, README and the architecture doc (phase 12).

## Spec

1. **Break down** — read this doc, design § 3, `src/skills/mod.rs` and
   `src/skills/load.rs`. Then write a task breakdown into the Update
   Log.
2. **Implement** — Required behaviour 1–6, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–8.
4. **Evidence** — criterion 9: each criterion's command and its
   captured output in the Update Log.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 02:54 (started)

Phase 02 begun. Status flipped `todo → in-progress` here and in the
milestone README's phase table.

**Task breakdown:**

1. Carry items from the phase 01 review: isolated hyphen cases in
   `name_rules_flag_every_bad_name` (`-pdf` in dir `-pdf`, `pdf-` in dir
   `pdf-`, each yielding exactly one hyphen diagnostic); drop the unused
   `_strictness` parameter of `description_or_skip`.
2. `skills_dir()` beside `kits_dir()` (`src/config/load.rs`),
   `Config::ensure_dirs` creates it (`src/config/seeds.rs`),
   path-audit rows for `skills` and `skills/.lock.json`
   (`src/config/path_audit.rs`), lifecycle rows
   (`src/config/lifecycle.rs`).
3. Lock file (`src/skills/lock.rs`): `LockFile`/`LockEntry` serde types
   with defaults, read (missing = empty; unreadable/unparseable/wrong
   version = an `Error` diagnostic, never rewritten) and one
   read-modify-write with an exclusive `flock` on `.lock.json.lck` held
   across read + change + atomic temp-file rename, mode `0600`.
4. Content hash (`content_hash(dir)`): files sorted by `/`-joined
   relative path, feed path bytes + NUL + file bytes + NUL each; a
   symlink's target path is fed instead of its bytes; over `sha2 0.11`.
   Status derives from the lock: `Tracked` / `Modified` / `Untracked` /
   `Missing`.
5. The scan (`src/skills/store.rs`): immediate subdirectories of a root
   holding `SKILL.md` (or `skill.md`), sorted by directory name; dot
   entries and plain files skipped silently; symlinked directory = a
   `Warning`; no `SKILL.md` = invalid with an `Error`; `SKILL.md` over
   1 MiB not read = invalid with an `Error`; duplicate frontmatter
   `name` = a `Warning` on the later directory; `parse_skill` at
   `Strictness::Load`; each entry carries dir name, path, skill +
   diagnostics, status, lock entry.
6. CLI (`src/cli/commands/skill.rs`): the `SkillCommands` subcommand
   enum defined there and re-exported like `cli::ConfigCommands`;
   `main.rs` gains only the `Skill { cmd }` variant and its dispatch
   arm. Pure renders (`list`, `info`, `check`) over the scan result plus
   thin `run_` functions; `check` exits 1 on any `Error`.
7. Gates and evidence: the four commands, acceptance criteria 1–9.

### Update — 2026-12-08 05:20 (scope note)

Files touched beyond the closed list, with reasons:

- `src/config/runtime_tree.rs` — its `every_policy_path_appears_in_tree`
  test requires every `POLICY_TABLE` path (now including `skills` and
  `skills/.lock.json`) to appear in the rendered runtime tree, and its
  `render_matches_shipped_asset` test requires the render to match the
  shipped asset. Adding the tree nodes is the only way to satisfy them.
- `assets/memory/knowledge/agent-runtime-layout.md` — the shipped asset
  the tree render must match byte-for-byte; adding the `skills/` block
  here is required by the same test pair. User content is not affected
  (only fresh seeds).

### Update — 2026-12-08 05:20 (end-to-end verification)

Positive control: the criterion-5 run starts by seeding a known skill
(`pdf`) into a throwaway HOME, so every observation below is against a
non-empty store; a no-op run would print `no skills installed in ...`
instead. All commands were run once, with output redirected to files
and pasted unedited.

Criterion 1 — required test names present, loop prints nothing:

```
$ for t in scan_lists_skill_directories_sorted scan_skips_dot_entries_and_files scan_warns_on_a_symlinked_directory scan_reads_lowercase_skill_md scan_marks_a_directory_without_skill_md_invalid scan_refuses_an_oversized_skill_md scan_warns_on_a_duplicate_name lock_missing_reads_empty lock_round_trips lock_with_an_unknown_version_is_an_error lock_update_writes_atomically_with_mode_0600 content_hash_is_stable_and_order_independent content_hash_changes_when_a_file_changes status_is_tracked_modified_untracked_or_missing; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done
loop_done
```

(no `missing:` lines; `loop_done` is the sentinel the run ends on)

```
$ cargo test --lib -- skills:: 2>&1 | tail
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.18s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-a9269f52b02217f5)

running 62 tests
test skills::lock_tests::lock_entry_optional_fields_default ... ok
test skills::load::tests::a_non_mapping_frontmatter_is_skipped ... ok
test skills::lock_tests::lock_missing_reads_empty ... ok
test skills::lock_tests::the_lock_status_words_are_pinned ... ok
test skills::lock_tests::lock_file_serialises_the_pinned_shape ... ok
test skills::load::tests::a_good_name_in_its_own_directory_passes ... ok
test skills::load::tests::a_numeric_version_is_kept ... ok
test skills::parse::tests::a_bare_fence_is_skipped_not_a_panic ... ok
test skills::load::tests::non_string_optional_fields_warn_and_are_dropped ... ok
test skills::load::tests::missing_name_takes_the_directory_name ... ok
test skills::parse::tests::diagnostics_name_the_file ... ok
test skills::load::tests::install_strictness_turns_violations_into_errors ... ok
test skills::lock_tests::lock_update_survives_a_missing_lock_by_starting_empty ... ok
[… 48 more `ok` lines, full capture at /tmp/de-m47-02-c1-skills.txt …]
test skills::store_tests::status_is_tracked_modified_untracked_or_missing ... ok

test result: ok. 62 passed; 0 failed; 0 ignored; 0 measured; 3829 filtered out; finished in 0.01s
```

Criterion 2 — CLI render tests:

```
$ cargo test --lib -- cli::commands::skill 2>&1 | tail
running 15 tests
test cli::commands::skill::tests::the_subcommand_enum_has_the_three_readonly_verbs ... ok
test cli::commands::skill::tests::a_scan_type_is_shared_between_the_cli_and_the_store ... ok
test cli::commands::skill::tests::render_check_includes_lock_diagnostics ... ok
test cli::commands::skill::tests::render_check_lines_have_severity_file_key_and_message ... ok
test cli::commands::skill::tests::render_check_with_no_problems_says_so ... ok
test cli::commands::skill::tests::render_info_on_an_unknown_name_is_none ... ok
test cli::commands::skill::tests::render_list_cuts_long_descriptions ... ok
test cli::commands::skill::tests::render_info_shows_every_readout_field_and_the_lock ... ok
test cli::commands::skill::tests::render_list_names_status_validity_readiness_and_description ... ok
test cli::commands::skill::tests::render_list_on_an_empty_root_says_none_installed ... ok
test cli::commands::skill::tests::render_list_shows_a_missing_skill ... ok
test cli::commands::skill::tests::render_list_shows_a_modified_skill ... ok
test cli::commands::skill::tests::render_unknown_lists_the_installed_names ... ok
test cli::commands::skill::tests::render_unknown_on_an_empty_root_says_none ... ok
test cli::commands::skill::tests::skill_check_exits_1_on_an_error_and_0_on_warnings_only ... ok

test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 3876 filtered out; finished in 0.01s
```

Criterion 3 — the isolated hyphen cases and the dropped parameter:

```
$ cargo test --lib -- name_rules_flag_every_bad_name 2>&1 | tail
running 1 test
test skills::validate::tests::name_rules_flag_every_bad_name ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3890 filtered out; finished in 0.00s
```

```
$ grep -n '_strictness' src/skills/load.rs
(no output; grep exits 1)
```

Criterion 4 — path-audit and lifecycle tables:

```
$ cargo test --lib -- config::path_audit config::lifecycle 2>&1 | tail
running 33 tests
test config::lifecycle::tests::policy_table_covers_every_memory_category ... ok
test config::path_audit::tests::classify_text_omits_bare_runtime_root ... ok
test config::path_audit::tests::classify_text_returns_unknown_for_invented_path ... ok
test config::path_audit::tests::classify_text_returns_superseded_with_reason ... ok
test config::path_audit::tests::classify_text_returns_current_for_good_literal ... ok
test config::path_audit::tests::classify_text_reports_all_literals_including_good_ones ... ok
test config::path_audit::tests::classify_text_in_reports_a_missing_child_as_unknown ... ok
test config::path_audit::tests::fenced_absolute_system_path_is_not_a_path ... ok
test config::path_audit::tests::fenced_block_yields_multi_segment_paths ... ok
test config::path_audit::tests::fenced_block_yields_bare_relative_path ... ok
test config::path_audit::tests::fenced_shebang_is_not_a_path ... ok
test config::path_audit::tests::fenced_url_is_not_a_path ... ok
test config::path_audit::tests::fenced_token_strips_surrounding_punctuation ... ok
test config::path_audit::tests::fenced_bare_top_level_dir_is_skipped ... ok
test config::path_audit::tests::fenced_slash_command_is_not_a_path ... ok
test config::path_audit::tests::classify_text_in_counts_an_existing_child_of_a_known_dir ... ok
test config::path_audit::tests::extracts_real_path_spans ... ok
test config::path_audit::tests::legacy_entry_is_reported ... ok
test config::path_audit::tests::inline_span_stops_at_whitespace ... ok
test config::path_audit::tests::normalisation_collapses_placeholder_segments ... ok
test config::path_audit::tests::extractor_detects_historical_stale_literals ... ok
test config::path_audit::tests::normalisation_strips_prefix_and_trailing_slash ... ok
test config::path_audit::tests::normalisation_truncates_at_n_and_date_placeholders ... ok
test config::path_audit::tests::inline_backticks_still_extracted_outside_fences ... ok
test config::path_audit::tests::rejects_slash_commands_and_shebangs ... ok
test config::path_audit::tests::unterminated_backtick_span_is_discarded ... ok
test config::path_audit::tests::all_assets_audit_clean_with_empty_quarantine ... ok
test config::lifecycle::tests::every_eager_policy_entry_is_created_by_ensure_dirs ... ok
test config::lifecycle::tests::every_existing_directory_has_a_policy_entry ... ok
test config::lifecycle::tests::every_policy_entry_corresponds_to_a_real_path ... ok
test config::lifecycle::tests::mutation_check_uncovered_directory_fails_gate ... ok
test config::path_audit::tests::inventory_contains_all_config_constructors ... ok
test config::path_audit::tests::seeded_assets_have_no_unknown_fenced_paths ... ok

test result: ok. 33 passed; 0 failed; 0 ignored; 0 measured; 3858 filtered out; finished in 0.02s
```

```
$ grep -c '"skills' src/config/path_audit.rs src/config/lifecycle.rs
src/config/path_audit.rs:2
src/config/lifecycle.rs:2
```

Criterion 5 — the end-to-end CLI run against a throwaway HOME (positive
control: the seeded `pdf` skill must appear; it does):

```
$ H=$(mktemp -d); mkdir -p $H/.daemoneye/skills/pdf && printf -- '---\nname: pdf\ndescription: Read PDFs.\n---\nbody\n' > $H/.daemoneye/skills/pdf/SKILL.md && HOME=$H ./target/debug/daemoneye skill list; HOME=$H ./target/debug/daemoneye skill check; echo "check_exit=$?"; HOME=$H ./target/debug/daemoneye skill info nope; echo "info_exit=$?"; rm -rf $H
pdf  untracked  valid  ready  Read PDFs.
no problems found
check_exit=0
no skill named 'nope'. installed: pdf
info_exit=1
```

Criterion 6 — preservation:

```
$ git diff --stat HEAD -- src/daemon src/ai src/ipc.rs src/ipc_types.rs tests/hygiene_allowlist.txt tests/layering_allowlist.txt
(empty output; rc=0)

$ cargo tree -d 2>/dev/null | grep -c '^sha2'
0
(grep exits 1 on zero matches — no duplicated sha2 version)
```

Criterion 7 — real-HOME check (the marker `/tmp/de-m47-02-marker` was
already touched; `cargo test` runs, then the find must print nothing):

```
$ cargo test   # summary line from the same run
test result: ok. 3881 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 174.86s

$ find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/skills -newer /tmp/de-m47-02-marker
(no output; find exits 1 = nothing newer)
```

Criterion 8 — the four gates, then the pgrep check:

```
$ cargo fmt --all -- --check
rc=0 (no output)

$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.36s
rc=0

$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 18.09s
rc=0

$ cargo test   # one whole `test result:` line per suite
test result: ok. 3881 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 175.57s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.33s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.19s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.16s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 11.59s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.04s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
rc=0

$ pgrep -af '^/home/matt/src/daemoneye/target'
(no output; pgrep exits 1)
```

Criterion 9 — mutation check on
`skills::store_tests::scan_lists_skill_directories_sorted`. Mutating
`SkillEntry::is_valid` in `src/skills/store.rs` from
`self.skill.is_some()` to `self.skill.is_none()` (the line the test
covers) turns the test red:

```
$ cargo test --lib -- scan_lists_skill_directories_sorted
test skills::store_tests::scan_lists_skill_directories_sorted ... FAILED
thread 'skills::store_tests::scan_lists_skill_directories_sorted' panicked at src/skills/store_tests.rs:78:5:
all valid
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3890 filtered out; finished in 0.00s
```

Reverted; the same test is green again:

```
$ cargo test --lib -- scan_lists_skill_directories_sorted
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3890 filtered out; finished in 0.00s
```

One earlier full `cargo test` run during this phase failed on
`config::runtime_tree::tests::every_policy_path_appears_in_tree` before
the tree/asset rows were added; every run after that fix has been green.

### Update — 2026-12-08 05:50 (re-verification after a flaky pre-existing test)

The gate re-run after the commit failed once on
`daemon::server::ask::helpers::off_runtime_tests::
assemble_off_runtime_matches_the_inline_assembly`, a pre-existing test
outside this phase's scope: it calls `format_current_time_line()`
(`Local::now()`, second resolution) in the inline path and again in the
off-runtime path, and a second boundary between the two calls produced
`...05:43:58 UTC...` vs `...05:43:57 UTC...` — a one-second clock skew,
not a behaviour change. Re-run alone, it passes:

```
$ cargo test --lib -- daemon::server::ask::helpers::off_runtime_tests
running 1 test
test daemon::server::ask::helpers::off_runtime_tests::assemble_off_runtime_matches_the_inline_assembly ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3890 filtered out; finished in 0.09s
```

A subsequent full `cargo test` (all 16 suites) is green:

```
test result: ok. 3881 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 175.27s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.34s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.16s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.16s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 11.23s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.04s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The time dependency in that test is a review concern for the phase that
owns `ask_helpers.rs` (its clock is not injected), noted here as an
adjacent observation only — not touched in this phase.

### Review — 2026-12-07 (bounced: bug-02-1)

The reviewer re-ran the gates independently. `fmt`, `build` and
`clippy` pass. The first `cargo test` failed only on the pre-existing
flake `assemble_off_runtime_matches_the_inline_assembly`: its two
clock reads fell either side of a second boundary (`06:03:21` against
`06:03:22 UTC`). The second run was green in all 16 suites (lib:
`test result: ok. 3881 passed; 0 failed; 10 ignored`). After both
runs the real-HOME `find` and the `pgrep` printed nothing. Criteria 1
and 3–8 hold. The reviewer ran criterion 5 against a scratch HOME and
got the same output as the log.

These were checked and are fine:

- The `runtime_tree.rs` edit and the asset edit fall outside the file
  list. They are justified: `every_policy_path_appears_in_tree` and
  `render_matches_shipped_asset` require them, and the asset text is
  accurate.
- Only the one `test_home_guard()` double-take exists, and the
  architect already fixed it (`drop(root);` in `skill_check_exits_…`).
  No other test takes the guard twice.
- No test calls `skills_dir()`.
- `cargo tree -d | grep -c '^sha2'` prints `0`.
- The lock holds `File::lock()` across the read, the change and the
  write. The write goes to a temp file, then a rename, at mode `0600`.
  An unreadable lock is never rewritten.
- The hash feeds the path, a NUL, the bytes and a NUL, in sorted order.
  It never follows a symlink.
- The mutation evidence is real: the line `self.skill.is_some()`
  exists in `Entry::is_valid`.

Bounced on [bug-02-1](bugs/bug-02-1.md) (criteria 10–12):

1. An unreadable locked skill reads `untracked` and has no lock entry.
2. `check`'s exit code is tested only through a copy of the predicate.
3. `lock.rs` has a production `unreachable!`.

Nits. These are optional, so fix them only if you are already in the
file:

- `a_symlink_inside_the_directory_is_not_followed` asserts that a hex
  digest does not contain `"secret"`, which is always true.
- `unreadable_files_use_strict_permissions_in_temp_dirs` asserts only
  that the mode is not `0`.
- `the_subcommand_enum_has_the_three_readonly_verbs` asserts nothing.
- `LockUpdateError::Unreadable` also carries write failures.
- The `Vec<Diagnostic>` that `lock_update` returns is always empty.
- `skill info` on a `missing` name says it is unknown.

### Update — 2026-12-07 (architect takeover: bug-02-1)

**Executor:** Claude (direct). The bounce was three small, precise fixes
on the second round of the phase, so the architect took it over rather
than spend another executor run.

- **§ 1.** `scan_entry` (`src/skills/store.rs`) reads the file through
  `read_skill_file`, which returns the text or the message of the
  `Error`, and looks up the lock and the hash on every path. A locked
  skill whose `SKILL.md` is gone, over the cap or not UTF-8 keeps its
  lock entry and reads `modified` (its hash no longer matches). New
  test: `scan_keeps_the_lock_entry_of_an_unreadable_skill`.
- **§ 2.** `check_exit_code(&Scan) -> i32` in
  `src/cli/commands/skill.rs`; the `Check` arm of `run_skill` exits
  with it. `check_exit_code_is_1_on_an_error_and_0_on_warnings_only`
  replaces the predicate-copy test and covers a skill `Error`, a
  lock-file `Error` and warnings only.
- **§ 3.** `LockGuard::with` takes the first diagnostic with
  `diagnostics.first()`; the `unreachable!` is gone.

Criterion 5 and 10 ran against a fixed scratch HOME, not `mktemp -d`:
Claude Code's safety check refuses the `rm -rf "$H"`.

**Criterion 10:**
```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3891 filtered out; finished in 0.03s
big  modified  invalid  needs: unknown (invalid)  
pdf  modified  invalid  needs: unknown (invalid)  
lock: content_hash sha256:x installed_at 2026-12-07T00:00:00Z origin installed source (none)
```

**Criterion 11** (`grep -c 'check_exit_code('`, the name count, the test):
```
2
1
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3891 filtered out; finished in 0.00s
```

**Criterion 11 mutation** (`Severity::Error` → `Severity::Warning` in
`check_exit_code`, the red run, then the restored run):
```
65:        .any(|d| d.severity == crate::config::diagnostic::Severity::Warning);
thread 'cli::commands::skill::tests::check_exit_code_is_1_on_an_error_and_0_on_warnings_only' (1364396) panicked at src/cli/commands/skill_tests.rs:308:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3891 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3891 filtered out; finished in 0.00s
```

**Criterion 12:** the grep prints nothing (`wc -l` = 0).

**Criteria 7, 8 and 13.** Marker `/tmp/de-m47-02-marker` touched before
the gates. The four gates:
```
fmt rc=0
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.22s
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s
test result: ok. 3882 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 175.15s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.03s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 11.23s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.05s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.30s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.19s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
After them, the real-HOME `find` and `pgrep -af '^/home/matt/src/daemoneye/target'`
print nothing. Criterion 6: the protected-path `git diff --stat` prints
nothing; `cargo tree -d | grep -c '^sha2'` prints `0`.

### Review verdict — 2026-12-07

- **Verdict:** escalated
- **Bounces:** 1 ([bug-02-1](bugs/bug-02-1.md), major — closed)
- **Executor:** GLM-5.3-Flash (implementation, resumed once), then
  Claude (direct) for bug-02-1
- **Assists:** resume after the read-only stall (the architect fixed the
  `test_home_guard()` double-take deadlock in
  `skill_check_exits_1_on_an_error_and_0_on_warnings_only`), then the
  bug-02-1 takeover.
- **Scope deviations:** `src/config/runtime_tree.rs` and
  `assets/memory/knowledge/agent-runtime-layout.md`, required by
  `every_policy_path_appears_in_tree` and `render_matches_shipped_asset`
  (reviewer-verified).
- **Calibration:** the first run spent about 130 turns on a deadlocked
  test, re-running the suite and stracing it, and the governor never
  fired: the occasional patch reset its counters. Phase docs that add
  tests with a `test_home_guard()` fixture now name the non-reentrancy
  and say that a test past 60 s is a deadlock.

Carried forward: the review's nits, plus for phase 04 a golden vector
for the content-hash format, removing the temp file on a failed lock
write, and an fsync of the directory after the rename.
