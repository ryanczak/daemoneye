# Phase 02 — skill-store: the skills directory, the lock file, the content hash, and `daemoneye skill list / info / check`

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** todo
**Drafted:** 2026-12-07
**Depends on:** phase 01 (done)
**Estimated diff:** about +700 / −10 lines (about half of it tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-07 — drafted (todo).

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
