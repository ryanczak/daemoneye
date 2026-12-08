# Phase 04a — install-local: the install pipeline, the local source, `skill install` and `skill remove`

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** todo
**Drafted:** 2026-12-08
**Depends on:** phase 03b (done)
**Estimated diff:** about +1300 / −20 lines (about half of it tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-08 — drafted (todo).

## Goal

A user installs a skill from a local directory with
`daemoneye skill install <path> [--name n] [--yes]` and removes one with
`daemoneye skill remove <name> [--yes]`. Behind the install is one
pipeline that later sources and the chat tools reuse:

1. fetch into a quarantine;
2. discover the skills there;
3. validate at install strictness;
4. build a plan;
5. after approval, commit into `skills/<name>/` with a lock entry.

The quarantine is gone on every exit path. Git sources and `skill update`
are phase 04b, archives phase 05, the audit phase 06, and the chat tools
phase 07.

## Architecture references

- `docs/design/m47-skills.md` § 3 (storage, the lock) and § 4 (the
  pipeline: fetch, discover, validate, plan, approve, commit; remove).
- Phase 02's lock: `crate::skills::lock::lock_update(skills_dir, change)`
  is the one read-modify-write under the `flock`. `LockEntry`,
  `LockSource { kind, spec }`, `LockSourceKind::Local` and
  `Origin::Installed` already exist. `crate::skills::store::content_hash`
  and `scan` are there too.
- Phase 01's parse: `crate::skills::load::parse_skill(dir, text,
  Strictness::Install)`. At install strictness a name or charset
  violation is an `Error`.
- `crate::skills::readiness::RealHost` and `Requirements::missing`.
- Path registration: `src/config/load.rs` (constructors beside
  `skills_dir()`), `src/config/path_audit.rs` (the inventory),
  `src/config/lifecycle.rs` (the lifecycle table),
  `src/config/runtime_tree.rs` (the tree) and
  `assets/memory/knowledge/agent-runtime-layout.md`. Phase 02 added
  `skills/` and `skills/.lock.json` to all four; follow its entries.
  `every_policy_path_appears_in_tree` and `render_matches_shipped_asset`
  fail until a new path is in all of them.
- The one `[y/N]` prompt in `src/main.rs` (agent delete) is the
  confirm analogue.

## Required behaviour

1. **The quarantine.** A new constructor, `skills_quarantine_dir()`,
   returns `~/.daemoneye/var/skills-quarantine`. Register it in the four
   tables above as transient, emptied after each install.
   - Each install takes a fresh subdirectory there (mode `0700`). A
     guard removes it on drop, so it goes on every exit path: success,
     refusal, error, and a plan that is never committed.
   - Before taking one, remove any leftover subdirectory older than
     24 hours (a crashed earlier run).
   - Everything is under `~/.daemoneye`, so the final rename into
     `skills/` stays on one filesystem.

2. **The source** (local only in this phase). `Source::parse(spec)`
   accepts:
   - an absolute path;
   - a path starting `./`, `../` or `~/`, with `~` expanded from
     `HOME`;
   - any other string that names an existing directory.

   Anything else is refused with a message saying that only local
   directories are supported so far. Phase 04b adds git without
   changing this API. The lock records the spec as the canonicalised
   absolute path.

3. **Fetch: copy, never link.** Copy the source tree into the
   quarantine.
   - `.git` directories are not copied.
   - Symlinks, hard-linked files (`nlink > 1`), and device, FIFO and
     socket files are **not copied**; their relative paths are
     recorded.
   - Copied files keep their mode bits `& 0o777`, so setuid, setgid
     and sticky are dropped.
   - Caps, as named constants: 50 MiB in total and 10,000 files. A
     source over either cap is refused.

4. **Discover.**
   - Find every directory in the quarantine holding `SKILL.md` (or
     `skill.md`), down to depth 4 (the root is depth 0). Skip `.git`
     and `node_modules`.
   - When the root has a `.claude-plugin/marketplace.json` whose
     `plugins[].skills[]` entries name relative paths (`./` allowed)
     holding a `SKILL.md`, those paths are the candidates. An entry that
     is absolute, uses `..`, or holds no `SKILL.md` is ignored. A
     marketplace file that yields no candidate falls back to the walk.
   - Selection:
     - With `--name n`, take the candidate whose directory name or
       frontmatter `name` is `n`. No match is a refusal listing the
       candidates.
     - Without a name and with one candidate, take it.
     - With several candidates and no name, the outcome lists them and
       installs none.
   - A recorded symlink, hard link or special file **inside the
     selected skill's directory** refuses the install, naming the path.
     One elsewhere in the source does not.

5. **Validate.**
   - The installed name is the skill's frontmatter `name`. Validate the
     selected `SKILL.md` with `parse_skill(<that name>, text,
     Strictness::Install)`.
   - A missing name, or any `Error` diagnostic, refuses with the
     diagnostics.
   - A name already present in `skills/`, or in the lock, refuses.
     Phase 04b's `update` replaces one.

6. **The plan.** A `Plan` value and a pure `render_plan`, used later by
   the chat panel. They show:
   - the name;
   - the source kind and spec;
   - the content hash of the selected directory;
   - the file list, as sorted relative paths, and the total size;
   - the ignored frontmatter fields;
   - readiness (`Ready.` or `needs: …`);
   - whether it replaces an installed skill (always "no" in this
     phase).

   Phase 06 adds the audit findings. The pipeline's API keeps the plan
   and the quarantine together in one prepared value. Committing it
   consumes it; dropping it discards the quarantine. Phase 07's chat
   tool will build the plan, ask, then commit.

   **Every pipeline function takes `skills_dir` and the quarantine root
   as parameters.** Only the CLI reads `skills_dir()` /
   `skills_quarantine_dir()`, so the pipeline tests need no HOME.

7. **Commit.**
   - Create `skills_dir` with mode `0700` if it is absent.
   - Inside one `lock_update` closure:
     - re-check that the name is free;
     - rename the selected directory from the quarantine to
       `skills/<name>`;
     - insert the `LockEntry`:
       - `source`: `{ kind: local, spec }`;
       - `content_hash` of the installed directory;
       - `installed_at`: now, RFC 3339 UTC;
       - `origin`: `installed`;
       - no `commit`, no `sha256`, and `audit_warnings` empty.
   - If the lock write fails after the rename, move the directory
     back out of `skills/`, so a skill is never installed without its
     lock entry.

8. **Remove.** `remove(skills_dir, quarantine_root, name)`:
   - Inside one `lock_update`:
     - rename `skills/<name>` into a fresh quarantine subdirectory, so
       a half-deleted skill is never left under `skills/`;
     - drop the lock entry;
     - then delete the moved directory.
   - An untracked or authored skill can be removed too.
   - A lock entry whose directory is missing is removed with a note.
   - A name with neither a directory nor an entry is an error.
   - The name must be a single path component: `..`, `/` and
     dot-names are refused.

9. **Phase 02 carry-forwards** (`src/skills/lock.rs`,
   `src/skills/store.rs`):
   - a golden test vector for the `content_hash` format: a fixed
     two-file directory with its expected `sha256:…` string written out
     in the test;
   - `write_atomically` removes its temp file when any step after
     creating it fails;
   - after the rename it fsyncs the `skills/` directory.

10. **CLI.** Add the subcommands
    `daemoneye skill install <source> [--name <n>] [--yes]` and
    `daemoneye skill remove <name> [--yes]`.
    - Install prints the plan and the selected `SKILL.md`, then asks
      `Install <name>? [y/N]`. Remove asks `Remove <name>? [y/N]`.
    - `--yes` skips the question. Off a terminal without `--yes`,
      refuse (exit 1) and say to pass `--yes`.
    - On success print one line: `installed <name> (<N> files) from
      <spec>` or `removed <name>`.
    - A refusal prints its reason to stderr and exits 1.
    - Update the `Skill` subcommand's help line in `src/main.rs`.
    - No daemon is needed. The daemon reads `skills/` on each use.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/skills/` (new pipeline files as you see fit, such as
  `install.rs`, `fetch.rs` and `discover.rs`, each with a `*_tests.rs`;
  `mod.rs`; `lock.rs` and `store.rs` with their tests for behaviour 9)
- `src/config/load.rs`, `src/config/path_audit.rs`,
  `src/config/lifecycle.rs`, `src/config/runtime_tree.rs`,
  `assets/memory/knowledge/agent-runtime-layout.md` (behaviour 1),
  plus `src/config/mod.rs` if the constructor is re-exported there
- `src/cli/commands/skill.rs`, `src/cli/commands/skill_tests.rs`,
  `src/main.rs` (the help line only)
- This phase doc and the milestone README's row

**Edit order.** Behaviour 9 first: it is small and self-contained, and
`lock.rs` is the smallest first edit. Then 1, 2, 3 and 4 with their
tests, then 5, 6, 7 and 8, then 10. Make your first file edit by turn
25. Keep each production file under the 800-line hygiene cap; a new
file is better than a long one.

**Gotchas.**
- **No pipeline test may touch the real `~/.daemoneye`.** Pass
  `tempfile::tempdir()` paths as `skills_dir` and the quarantine root.
  A test that needs `HOME`, such as the `~/` expansion, uses
  `crate::test_home()`, which moves `HOME`. The bare
  `crate::test_home_guard()` does not move it. A CLI test never calls
  the install or remove runner, only the pure renders.
- `crate::test_home_guard()` is **not re-entrant**. Take it, or
  `crate::test_home()`, **once per test**; drop the first before taking
  a second. A test that runs past 60 s is a **deadlock**, not a slow
  test. Look for a second guard taken while one is held.
- Do not follow a symlink while walking: use `symlink_metadata` /
  `DirEntry::file_type`, never `metadata`, to classify an entry.
- `std::fs::rename` fails if the destination exists and is a non-empty
  directory. Check the name is free inside the lock closure, then
  rename.
- `Diagnostic` is large: clippy's `result_large_err` refuses
  `Result<_, Diagnostic>`. Return a message string, a small enum, or a
  box.
- The post-write `clippy --fix` hook deletes imports that only tests
  use. Put test-only imports inside `#[cfg(test)]` items.
- Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib -- skills::` passes. These names exist, and this
   loop prints nothing:
   `for t in local_source_parses_paths_and_refuses_the_rest install_local_copies_and_locks_the_skill install_names_the_skill_by_its_frontmatter_name install_refuses_a_symlink_inside_the_skill install_ignores_a_symlink_outside_the_skill install_refuses_a_hard_linked_file install_drops_setuid_bits install_does_not_copy_git_directories install_refuses_a_source_over_the_cap discover_finds_skills_to_depth_four discover_honours_a_marketplace_json several_skills_without_a_name_install_none install_by_name_selects_one_of_several install_refuses_an_invalid_skill install_refuses_an_installed_name the_quarantine_is_removed_on_every_exit a_failed_lock_write_rolls_the_install_back remove_deletes_the_directory_and_the_lock_entry remove_refuses_a_path_name content_hash_matches_a_golden_vector a_failed_lock_write_leaves_no_temp_file; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done`
   - `the_quarantine_is_removed_on_every_exit`: the quarantine root is
     empty after a refusal, after a prepared plan is dropped, and after
     a commit.
   - `install_refuses_an_invalid_skill`: neither `skills_dir` nor the
     quarantine root holds anything afterwards.
   - `discover_finds_skills_to_depth_four`: a `SKILL.md` at depth 4 is
     found and one at depth 5 is not.
   - `a_failed_lock_write_leaves_no_temp_file`: make `.lock.json` a
     directory and call the atomic writer directly; the final rename
     fails. `.lock.json.tmp` is absent afterwards. The writer is
     private, so the test lives in `lock_tests.rs`.
   - `a_failed_lock_write_rolls_the_install_back`: pre-create
     `.lock.json.tmp` as a non-empty directory, so the lock **read**
     succeeds and the change runs, but the **write** fails. The install
     fails, and `skills/<name>` is absent afterwards. Do not make
     `.lock.json` itself a directory here: the read would fail before
     the rename, and the test would prove nothing.
2. `cargo test --lib -- skill_tests` passes, with
   `render_plan_lists_name_source_files_and_readiness` in
   `src/cli/commands/skill_tests.rs` or `src/skills/`. Check it with
   the same `grep -rqE` over `src/`.
3. `cargo test --lib -- config::` passes. `skills-quarantine` is in the
   inventory, the lifecycle table and the tree, and
   `grep -c 'skills-quarantine' assets/memory/knowledge/agent-runtime-layout.md`
   prints at least 1.
4. `./target/debug/daemoneye skill install --help` and
   `./target/debug/daemoneye skill remove --help` both exit 0.
5. **Preservation:** `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing: no new dependency and no allowlist growth.
6. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-04a-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/skills ~/.daemoneye/var/skills-quarantine ~/.daemoneye/var/sessions -newer /tmp/de-m47-04a-marker 2>/dev/null`
   prints nothing.
7. **End to end, against a scratch HOME.** Run this once from a
   single `bash -c`, with `H` set to a fresh `mktemp -d`. Do not
   remove `H` with `rm -rf`. Build a skill directory `src-skill` under
   `H` with a valid `SKILL.md` (name `probe`), then:
   `HOME=$H ./target/debug/daemoneye skill install $H/src-skill --yes; HOME=$H ./target/debug/daemoneye skill list; HOME=$H ./target/debug/daemoneye skill remove probe --yes; HOME=$H ./target/debug/daemoneye skill list; ls -A $H/.daemoneye/var/skills-quarantine`.
   - The first `list` shows `probe` as tracked.
   - The second prints `no skills installed in …`.
   - The `ls` prints nothing.
8. **Preservation:** the four gates pass: `cargo fmt --all -- --check`,
   `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`
   and `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
9. **Mechanical evidence.** Run each command above once, with its
   output redirected to a file. Paste each file into the Update Log
   unedited, with whole `test result:` lines. Mutation-check
   `install_refuses_a_symlink_inside_the_skill`: break the check, paste
   the red `test result:` line, then revert.

## Test plan

- Pipeline tests in `src/skills/`, on temp directories passed as
  parameters (criterion 1).
- A render test for the plan (criterion 2).
- The config path-audit, lifecycle and tree tests (criterion 3).
- The CLI end to end against a scratch HOME (criterion 7).

## Authorizations

- No new dependency. Walking, copying and hashing use `std` and the
  existing `sha2`.
- The new runtime path `var/skills-quarantine` and its four table
  entries.

## Out of scope

- Git sources and `skill update`: phase 04b.
- Archive and `SKILL.md` URL sources, and `[skills] max_download_bytes`:
  phase 05.
- The audit and its findings in the plan: phase 06.
- The chat tools and the always-asked panel: phase 07.
- Indexing an installed skill for `search_repository`: phase 11.

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–10 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–8 hold.
4. **Evidence** — criterion 9: paste the outputs and the mutation check
   into the Update Log, then set Status to `review` here and in the
   milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log
