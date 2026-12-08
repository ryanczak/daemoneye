# Bug 1 on phase-04a: relative sources refused, root-level offenders installed, a refused install deletes another skill

**Severity:** major
**Status:** closed (fixed: 722dcca0 and the bug-04a-2 takeover, 2026-12-08)
**Filed:** 2026-12-08

## What's wrong

All four gates pass and the scratch-HOME run for criterion 7 works. That
run uses only an absolute path to a source directory that is itself the
skill, which is the one case most of the problems below miss. Each item
was reproduced at review against `23e26e58`.

1. **`./` and `../` sources are always refused** (behaviour 2).
   `src/skills/install/source.rs:38`: when the expanded spec is not
   absolute, `looks_like_relative_path(trimmed)` returns the
   "not an existing directory" refusal straight away. It never checks
   the path. So `(cd $H && daemoneye skill install ./src-skill --yes)`
   prints `"./src-skill" is not an existing directory (only local
   directories are supported so far)` and exits 1. `../src-skill` from a
   subdirectory fails the same way. Neither test catches this.
   `a_dot_relative_path_parses` (`source_tests.rs:26`) parses an
   *absolute* path that contains `/./`. `a_dot_slash_prefix_is_a_relative_path`
   (`source_tests.rs:76`) asserts a refusal, and the code refuses every
   `./` path anyway.

2. **The lock records the raw spec, not the canonicalised absolute
   path** (behaviour 2, last sentence). `source.rs:64` stores
   `spec: trimmed.to_string()`. Installing `~/src-skill` writes
   `"spec": "~/src-skill"` into `.lock.json`. Installing the bare name
   `src-skill` from `$H` writes `"spec": "src-skill"`, which depends on
   the cwd. Phase 04b's `update` re-reads this spec, so it would fetch
   from wherever the cwd or `HOME` points at that time.

3. **A symlink or hard link inside a root-level skill is installed,
   not refused** (behaviour 4, last bullet). When the source directory
   is itself the skill, discovery makes the root candidate with
   `rel_dir = ""` (`discover.rs:182`). `validate_inside_skill`
   (`install.rs:341`) then builds `prefix = "/"`. Offender paths are
   relative (`link`, `hard`), so none equal `""` and none start with
   `/`. The refusal never fires. Reproduced: a source with `SKILL.md`
   (name `symprobe`) and `link -> /etc/hostname` installs with exit 0
   (`installed symprobe (1 files) from …`). A source with a hard link
   `hard` installs the same way. Nested in a subdirectory, the same
   symlink is refused. Every offender test (`install_refuses_a_symlink_inside_the_skill`,
   `install_refuses_a_hard_linked_file`) uses a nested skill, so the
   most common shape, and the one criterion 7 uses, is untested.

4. **A refused concurrent install deletes the other install's skill**
   (behaviour 7). `commit_install` (`install.rs:478-484`) rolls back on
   any `lock_update` error when `skills/<name>` exists:
   `if to.symlink_metadata().is_ok() { rename(&to, quarantine/rollback-<name>) }`.
   The quarantine is then dropped, which deletes that directory. But the
   in-lock re-check (the name already in the lock, or the directory
   already there) fails *before* this install's rename. In that case
   `skills/<name>` is the other install's directory. Sequence: install
   B passes `check_name_free` and blocks on the `flock` while install A
   commits `pdf`. B then takes the lock and its re-check refuses. B's
   rollback moves A's `skills/pdf` into B's quarantine and deletes it.
   A's lock entry stays, with no directory behind it. Reproduced at
   review with a temporary test: one thread holds `lock_update`, a
   second runs `commit_install` and blocks, the first creates
   `skills/pdf` and inserts the entry. The assertion "the winner's skill
   directory survives the loser's refusal" failed. The re-check exists
   for exactly this race, and in that race the code destroys the skill
   that won.

5. **Off a terminal without `--yes`, the quarantine is left behind**
   (behaviour 1: "gone on every exit path"). `run_install`
   (`src/cli/commands/skill.rs:133-137`) calls `process::exit(1)` while
   `prepared` is still alive. `process::exit` runs no destructors, so
   `QuarantineDir::drop` never runs. Reproduced: after
   `HOME=$H daemoneye skill install $H/src-skill </dev/null`,
   `ls -A $H/.daemoneye/var/skills-quarantine` prints
   `install-1881500-18ef462d44e9c3df0`.

6. **Two criterion-1 tests pass with the behaviour they name removed.**
   - `discover_honours_a_marketplace_json` (`install_tests.rs:386`):
     `write_skill(&src.join("plugins").join("alpha"), "alpha", "")`
     puts `SKILL.md` at `plugins/alpha/alpha`. The marketplace names
     `./plugins/alpha`, which holds no `SKILL.md`, so every entry is
     ignored and discovery falls back to the walk. The asserted
     `["plugins/alpha/alpha", "plugins/beta/beta"]` is the walk's
     result. Mutation at review: replace `marketplace_candidates(root)`
     in `discover` with an empty `Vec`. The test stays green.
   - `a_failed_lock_write_leaves_no_temp_file` (`lock_tests.rs:270`)
     makes `.lock.json` a directory and goes through `lock_update`. The
     **read** then fails (`EISDIR`), and `lock_update` returns before
     `write_atomically` runs. No temp file is ever created. Criterion 1
     said to call the atomic writer directly for this reason. Mutation
     at review: delete the temp-file `remove_file` in `write_atomically`.
     The test stays green.

7. **The tests leak about 40 MB and 10,000 files into `/tmp` on every
   run.** `unique_temp` (`install_tests.rs:26`, `source_tests.rs:85`)
   creates directories that are never removed. Only `Roots` cleans up,
   and every `src`, `src2`, `src3` and `home` stays.
   `install_refuses_a_source_over_the_cap` leaves a 10,001-file `src2`
   and a 50 MiB sparse file on each run. After a few runs at review,
   `find /tmp/de_install_test_* | wc -l` printed `141580`. This is the
   likely cause of the `Disk quota exceeded` that the executor's own
   run hit.

8. **Minor: the golden vector is not written out.**
   `content_hash_matches_a_golden_vector` (`store_tests.rs:485`)
   recomputes the hash with `sha2` instead of pinning a literal. The
   spec asked for "its expected `sha256:…` string written out in the
   test". `grep -c 'sha256:[0-9a-f]\{64\}' src/skills/store_tests.rs`
   prints `0`.

Nits (fix or decline with a reason):
- `set_mtime` (`install_tests.rs:773-795`) adds an `unsafe`
  `libc::utimensat`, and its comment says `File::set_modified` cannot
  set a directory's mtime. On Linux, `File::open(dir)?.set_modified(t)`
  does set it, so the `unsafe` is not needed.
- `local_source_parses_paths_and_refuses_the_rest`
  (`install_tests.rs:103-157`) has dead bindings (`rel`, `dot_dir`,
  `cwd`, `home`). It also takes `test_home_guard()` once for nothing
  before it takes `test_home()`.
- `commit_install` runs `set_mode_0700(skills_dir)` on an existing
  `skills/` as well (`install.rs:434`). The spec says to set the mode
  only when the directory is created.
- `fetch::measure_into` counts `.git` toward the 50 MiB / 10,000-file
  caps, but `.git` is never copied. A git checkout with a large history
  would be refused. Phase 04b depends on this.
- `installed probe (1 files)`: the success line pluralises wrongly.

## What should happen

- Behaviour 2: a spec starting `./` or `../` is resolved against the
  cwd and accepted when it names a directory. The lock's `spec` is the
  canonicalised absolute path, for every accepted spec form.
- Behaviour 4: a recorded symlink, hard link or special file anywhere
  inside the selected skill's directory refuses the install. That
  includes a selected skill that is the source root.
- Behaviour 7: the rollback moves a directory out of `skills/` only
  when this install's rename put it there. A refusal from the in-lock
  re-check leaves `skills/` untouched.
- Behaviour 1: no CLI exit path leaves a quarantine subdirectory behind.
- Criterion 1: each named test fails when the behaviour it names is
  removed. The temp-file test calls `write_atomically` directly.
- Tests clean up what they create, as `Roots` already does.

## Root cause

- (1) The `./`/`../` branch was written as a refusal instead of a
  cwd-relative resolution.
- (2) The `Source` stores the user's text as `spec`, and the plan and
  the lock take it from there.
- (3) The prefix test assumes `rel_dir` is non-empty. The root
  candidate, added late as a deviation, breaks that assumption.
- (4) The rollback condition is "the destination exists", when it
  should be "this install renamed into it".
- (5) `process::exit` skips `Drop`.
- (6) Neither fixture was checked against a mutation of the behaviour
  it names.
- (7) `unique_temp` has no cleanup owner.

## Definition of done

Each item below was run against `23e26e58` and fails there as noted.

- [ ] `cargo test --lib -- a_relative_dot_path_parses` runs at least 1
      test and passes (runs 0 today). It parses a `./…` spec and a
      `../…` spec that name real directories, without
      `std::env::set_current_dir`, which is process-global and races
      other tests. Example: build the relative path from the test's own
      cwd to a temp directory.
- [ ] `cargo test --lib -- the_lock_records_the_canonical_path` runs at
      least 1 test and passes (runs 0 today). A `~/…` install's lock
      `spec` equals the source's canonicalised absolute path.
- [ ] `cargo test --lib -- install_refuses_an_offender_inside_a_root_level_skill`
      runs at least 1 test and passes (runs 0 today). A source that is
      itself the skill, holding a symlink, is refused and names the
      path. So is one holding a hard-linked file.
- [ ] `cargo test --lib -- a_refused_concurrent_install_keeps_the_other_skill`
      runs at least 1 test and passes (runs 0 today). One thread holds
      `lock_update` while `commit_install` for the same name blocks on
      it. The holder then creates `skills/<name>` and inserts its entry.
      The blocked commit is refused, and `skills/<name>/SKILL.md` and
      the holder's lock entry both remain. (The review's repro failed
      today on "the winner's skill directory survives".)
- [ ] Mutation evidence pasted into the Update Log: with
      `marketplace_candidates(root)` replaced by an empty `Vec` in
      `discover`, `discover_honours_a_marketplace_json` is red (green
      today). With the temp-file removal in `write_atomically` deleted,
      `a_failed_lock_write_leaves_no_temp_file` is red (green today).
      Revert both.
- [ ] `grep -c 'sha256:[0-9a-f]\{64\}' src/skills/store_tests.rs`
      prints at least 1 (prints `0` today).
- [ ] Scratch HOME, from one `bash -c`, `H` a fresh `mktemp -d` (not
      removed), with `$H/src-skill/SKILL.md` naming `probe` (fails
      today at each step marked):
      - `(cd $H && HOME=$H ./target/debug/daemoneye skill install ./src-skill --yes)`
        exits 0 (exits 1 today). Remove it with
        `skill remove probe --yes`.
      - `HOME=$H ./target/debug/daemoneye skill install '~/src-skill' --yes; grep '"spec"' $H/.daemoneye/skills/.lock.json`
        prints the absolute path (prints `"~/src-skill"` today). Remove
        it.
      - `mkdir $H/sym && cp $H/src-skill/SKILL.md $H/sym/ && ln -s /etc/hostname $H/sym/link && HOME=$H ./target/debug/daemoneye skill install $H/sym --yes`
        exits 1 and names `link` (exits 0 today).
      - `HOME=$H ./target/debug/daemoneye skill install $H/src-skill </dev/null; ls -A $H/.daemoneye/var/skills-quarantine`
        prints nothing from `ls` (prints an `install-…` directory
        today).
- [ ] `n0=$(ls -d /tmp/de_install_test_* /tmp/de_source_test_* 2>/dev/null | wc -l); cargo test --lib -- skills::; n1=$(ls -d /tmp/de_install_test_* /tmp/de_source_test_* 2>/dev/null | wc -l); echo $((n1-n0))`
      prints `0`. Today it prints about 24.
- [ ] Every original criterion (1–9 of the phase doc) still holds, and
      the four gates pass.
