# Bug 2 on phase-04a: every `skill install` / `skill remove` refusal exits 0; the `./` half of the relative-path test never runs

**Severity:** major
**Status:** closed (fixed: architect takeover, 2026-12-08)
**Filed:** 2026-12-08

## What's wrong

The fix for bug-04a-1 (`722dcca0`) holds on most items, and all four
gates pass. Two problems remain. Both were reproduced at review against
`8184c9d6`.

1. **Every refusal now exits 0** (behaviour 10: "A refusal prints its
   reason to stderr and exits 1"; "Off a terminal without `--yes`,
   refuse (exit 1)"). To stop `process::exit` from skipping the
   quarantine's `Drop`, `run_install` and `run_remove` now return
   `anyhow::Result<i32>` and return `Ok(1)` on a refusal
   (`src/cli/commands/skill.rs:113-117`, `:131`, `:156`, `:196`). The
   caller discards that code. `run_skill` does
   `run_install(&source, name.as_deref(), yes)?;` and
   `run_remove(&name, yes)?;` (`skill.rs:56`, `:59`), then returns
   `Ok(())`, so `main` exits 0. Reproduced with a scratch HOME. Every
   one of these prints its refusal on stderr and exits **0**:
   - a missing source;
   - a source that is itself the skill and holds a symlink;
   - `skill install` and `skill remove` off a terminal without `--yes`;
   - `skill remove` of an unknown name;
   - a second install of an installed name.

   At `31c7a5a8` these all exited 1. Bug-04a-1's DoD step
   "`… skill install $H/sym --yes` exits 1 and names `link`" fails: it
   names `link` and exits 0. A script or CI step that runs
   `daemoneye skill install … --yes` cannot tell a refusal from an
   install.

2. **`a_relative_dot_path_parses` never checks a `./` spec under
   `cargo test`** (bug-04a-1 DoD item 1: "It parses a `./…` spec and a
   `../…` spec"). The `./` assertion runs only when the temp directory
   is under the cwd (`src/skills/install/source_tests.rs:78`,
   `if !rel_dot.starts_with("..")`). `cargo test` runs from the repo
   root and the temp directory is under `/tmp`, so the branch is always
   skipped. Mutation at review: refuse every spec starting `./` at the
   top of `Source::parse`. `cargo test --lib -- skills::` stays green
   (`144 passed; 0 failed`). The `../` half and
   `a_relative_path_outside_the_cwd_names_a_real_directory` do run, but
   they never reach a `./` spec. The original bug-04a-1 regression
   (every `./` refused) would pass the suite again.

3. **Minor: a new `/tmp` leak.**
   `install_refuses_an_offender_inside_a_root_level_skill`
   (`src/skills/install_tests.rs:355`) writes the hard link's target to
   `std::env::temp_dir().join("de_hard_target_<pid>")` and never
   removes it. Each `cargo test --lib -- skills::` run leaves one more
   file: `ls -d /tmp/de_hard_target_* | wc -l` went from 18 to 19
   across the reviewer's run. The `de_install_test_*` /
   `de_source_test_*` delta is 0, as bug-04a-1 asked.

Nit (fix or decline with a reason):
- The success line prints the user's text, not the spec:
  `installed probe (1 file) from ./src-skill`
  (`skill.rs:152` formats `{source}`). Behaviour 10 says
  `from <spec>`, and the spec is now the canonical path that the lock
  records.

## What should happen

- Behaviour 10: every refusal from `skill install` and `skill remove`
  exits 1, off-terminal included. It still prints its reason to stderr
  and still leaves no quarantine subdirectory (bug-04a-1 item 5). A
  success or a `Cancelled.` exits 0.
- Bug-04a-1 DoD item 1: `a_relative_dot_path_parses` parses a spec
  that starts with `./` on every run. A `Source::parse` that refuses
  `./` specs turns it red. As before, it must not call
  `std::env::set_current_dir`.
- Tests clean up every file they create in `/tmp`.

## Root cause

- (1) The exit code moved from `process::exit` into a return value,
  and the one caller drops it. `i32` is not `#[must_use]`, so nothing
  warns.
- (2) The test builds its `./` spec from a cwd-relative path. That
  path starts with `..` whenever the temp directory is outside the
  cwd. The test then skips the `./` case instead of building a `./`
  spec that still reaches it.
- (3) The hard-link target is created outside the test's owned `Temp`
  tree.

## Definition of done

Each item was run against `8184c9d6` and fails there as noted.

- [ ] Scratch HOME, from one `bash -c`, `H` a fresh `mktemp -d` (not
      removed). `$H/src-skill/SKILL.md` names `probe`. `$H/sym` holds a
      copy of that `SKILL.md` and `link -> /etc/hostname`. Each command
      prints `1` (each prints `0` today):
      - `HOME=$H ./target/debug/daemoneye skill install $H/nope --yes; echo $?`
      - `HOME=$H ./target/debug/daemoneye skill install $H/sym --yes; echo $?` (stderr names `link`)
      - `HOME=$H ./target/debug/daemoneye skill install $H/src-skill </dev/null; echo $?`, then `ls -A $H/.daemoneye/var/skills-quarantine` prints nothing
      - `HOME=$H ./target/debug/daemoneye skill remove probe </dev/null; echo $?`
      - `HOME=$H ./target/debug/daemoneye skill remove nope --yes; echo $?`
      - after `HOME=$H ./target/debug/daemoneye skill install $H/src-skill --yes` (prints `0`), the same command again: `echo $?` prints `1`
- [ ] The criterion-7 flow (install, list, remove, list, `ls`) still
      exits 0 at each step and prints what criterion 7 says.
- [ ] Mutation evidence pasted into the Update Log: add a refusal of
      every spec starting `./` at the top of `Source::parse`. Then
      `cargo test --lib -- a_relative_dot_path_parses` is red. Paste
      the red `test result:` line, then revert. Today the whole
      `skills::` filter stays green under this mutation.
- [ ] `grep -n 'set_current_dir' src/skills/install/source_tests.rs | grep -v '^[0-9]*: *//'`
      prints nothing. It prints nothing today. This item guards the fix.
- [ ] `n0=$(ls -d /tmp/de_install_test_* /tmp/de_source_test_* /tmp/de_hard_target_* 2>/dev/null | wc -l); cargo test --lib -- skills::; n1=$(ls -d /tmp/de_install_test_* /tmp/de_source_test_* /tmp/de_hard_target_* 2>/dev/null | wc -l); echo $((n1-n0))`
      prints `0` (prints `1` today).
- [ ] Every item of bug-04a-1's DoD and criteria 1–10 of the phase doc
      still hold, and the four gates pass.
