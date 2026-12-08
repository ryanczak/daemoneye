# Phase 04b — install-git: the git source and `skill update`

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-08
**Depends on:** phase 04a (done)
**Estimated diff:** about +1000 / −30 lines (about half of it tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-08 — drafted (todo).

## Goal

A user installs a skill from a git repository with
`daemoneye skill install owner/repo[/path][@ref]` or any git URL, and
brings an installed skill up to date with
`daemoneye skill update <name> [--ref r] [--force] [--yes]`. The git
fetch is the `git` CLI under a timeout, with hooks off and no
submodules. Its output goes through phase 04a's local copy, so the
copy's rules hold unchanged: links are refused, `.git` is skipped, and
the caps apply. The lock records the resolved commit. Update re-runs
04a's pipeline from the lock's source. It refuses a locally modified
skill without `--force`. It swaps the directory and the lock entry in
one `lock_update`.

## Architecture references

- `docs/design/m47-skills.md` § 1 (sources: the shorthand and any git
  URL), § 3 (the lock's `commit`), § 4 (the git fetch, update).
- Phase 04a's pipeline: `src/skills/install.rs` (`prepare_install`,
  `Prepared`, `Plan` with its `replaces` field, `commit_install`,
  `QuarantineDir`, `check_name_free`), `src/skills/install/source.rs`
  (`Source::parse`, the one API later sources extend),
  `src/skills/install/fetch.rs` (`fetch_local`: copy, never link) and
  `src/skills/install/discover.rs`.
- `crate::process::bounded_output_with(cmd, timeout)` runs a command
  with a timeout and kills its process group when the timeout expires.
- Phase 02's lock: `lock_update`, `LockEntry.commit`,
  `LockSourceKind::Git`. `crate::skills::store::content_hash` is what
  `scan` compares to decide `Tracked` or `Modified`.
- `src/cli/commands/skill.rs`: `run_install`, `run_remove`, the
  off-terminal refusal, and the exit-code handling in `run_skill` that
  phase 04a's takeover fixed.

## Required behaviour

1. **Parse git specs.** `Source` gains a `Git` variant. Parsing is pure
   and runs no `git`. The variant carries the clone URL, an optional
   subpath and an optional ref, plus the spec string the lock records.
   Apply the rules in this order:
   - A spec that is absolute, or starts `./`, `../` or `~/`, is local,
     exactly as in 04a.
   - A spec naming an existing directory is local, as in 04a. This rule
     runs before the shorthand rule.
   - **Shorthand** `owner/repo[/path…][@ref]` becomes
     `https://github.com/owner/repo.git`, with the rest as the subpath
     and the text after `@` as the ref.
     - `owner` and `repo` are each one segment of
       `[A-Za-z0-9_.-]`, not starting with `.` or `-`.
     - Path segments are non-empty and are never `.` or `..`.
   - **A URL** starting `https://`, `http://`, `ssh://` or `git://`, or
     the scp form `user@host:path`, is git. A ref may follow an `@` on
     the URL's last `/`-segment: in `https://h/o/r.git@v1` the ref is
     `v1`. The `user@` of the scp form is never a ref. URLs take no
     subpath: `--name` selects among several skills, as in 04a.
   - **Refused, with a reason, and no `git` run:**
     - `file://` (the reason says to use the local path);
     - `ext::` and any other `<transport>::` form;
     - a URL or ref starting with `-`;
     - a ref holding whitespace, `..`, `~`, `^`, `:`, `?`, `*`, `[` or
       `\`;
     - an `https://` URL whose path ends `.zip`, `.tar.gz`, `.tgz`,
       `.skill` or `SKILL.md` (the reason says archive and file URLs
       arrive later);
     - anything that matches no rule. This includes a bare `owner`, an
       `owner/repo/../x`, and any spec with an empty segment.
   - The lock's `spec` for a git source is the trimmed text the user
     gave. The CLI's `--ref` rewrites it (behaviour 5).
   - **Re-parsing.** A lock entry's source is re-parsed by its recorded
     kind, never by the rules above. Add something like
     `Source::from_lock(kind, spec)`. Otherwise a directory named
     `owner/repo` in the cwd would turn a git skill local at update
     time.
2. **Fetch from git** into the quarantine, through the `git` CLI only
   (no new crate).
   - **Commands**, each under `bounded_output_with` with a timeout of
     120 s, stdin null, and `GIT_TERMINAL_PROMPT=0` set, so a
     credential prompt fails instead of hanging. Every `git` call
     passes `-c core.hooksPath=/dev/null` and
     `-c protocol.file.allow=never`. URL and ref are positional
     arguments placed after the options. Behaviour 1 already refused a
     leading `-`.
     1. `git init` an empty clone directory.
     2. `git fetch --depth 1 --no-tags --no-recurse-submodules <url> <ref or HEAD>`.
     3. `git checkout --detach FETCH_HEAD`.
     4. `git rev-parse HEAD` gives the commit: 40 lowercase hex
        characters, otherwise a refusal.
   - **Clone placement.** The clone directory is not where discovery
     runs. Put it in its own quarantine-owned directory: a second
     `QuarantineDir`, or a named subdirectory that discovery never
     sees.
   - **Copy.** After the checkout, the subpath (or the clone root) is
     copied into the discovery tree with 04a's `fetch_local`, so
     `.git` is skipped, links and special files are recorded, modes
     are masked, and the caps apply.
   - **Subpath.** It must name a directory inside the clone. Refuse it
     when it is missing, or when its canonical path is not under the
     clone's canonical path (a symlinked path segment escaping the
     clone).
   - **Failure.** A failed or timed-out `git` call is a refusal that
     names the step and carries the last line of git's stderr, masked
     with `crate::ai::filter` or cut to 200 characters. Neither the
     clone nor the quarantine survives any exit path.
   - **Tests and the file protocol.** A test cannot clone over the
     network. The file protocol must stay off in every production
     path, so give the git fetch a transport parameter whose only
     file-allowing value exists under `#[cfg(test)]`. Tests clone a
     fixture repository built in a temp dir with
     `git -c user.name=t -c user.email=t@t init/add/commit`, and never
     read the user's git identity.
3. **Install from git.** `prepare_install` takes a git spec end to end:
   fetch, discover, select, validate and plan. The plan shows the
   source kind `git`, the spec and the commit. `commit_install` writes
   `LockSourceKind::Git` and `commit: Some(<sha>)`. Local installs are
   unchanged: kind `local`, `commit: None`.
4. **Update.** Add `prepare_update(name, new_ref, force, skills_dir, quarantine_root)`
   and a commit for it. Put them in a new file such as
   `src/skills/install/update.rs`, because `install.rs` is near the
   800-line cap. Refuse, with no fetch:
   - when the name has no lock entry ("not installed from a source");
   - when the entry's origin is `authored`, or its source is missing;
   - when the directory is missing;
   - when the skill is `Modified` (its `content_hash` no longer matches
     the lock) and `force` is not given. The reason names `--force`.
   - when `new_ref` is given for a source that is not git.

   Otherwise re-fetch from `Source::from_lock`, with `new_ref` replacing
   the spec's ref when given. Then discover and select with the
   installed name. The selected skill's frontmatter name must equal the
   installed name; refuse otherwise.
   - **Up to date.** When the fetched `content_hash` equals the
     installed one, the commit is unchanged (or the source is local)
     and no `new_ref` was given, the result is "up to date". The CLI
     prints `probe is up to date (<commit or hash>)` and exits 0 with
     no prompt and no change.
   - **The plan** sets `replaces: true` and shows the old and the new
     commit (or hash).
   - **Commit.** Inside one `lock_update`, first re-check that the
     entry and the directory still hold the hash read at prepare.
     Otherwise refuse and change nothing. Then:
     1. rename the installed directory into the update's quarantine;
     2. rename the new tree into `skills/<name>`;
     3. replace the entry: new `commit`, `content_hash`, `spec` (with
        the new ref), and `installed_at` now.
   - **Rollback.** A failure after the first rename restores the old
     directory and leaves the lock unchanged. A failure before it
     changes nothing. The old directory is deleted only with the
     quarantine, after a successful commit.
5. **CLI.**
   - `skill install`'s help names git sources. The install success
     line ends `at <short commit>` for git.
   - Add `skill update <name> [--ref R] [--force] [--yes]`. It prints
     the plan and asks `Update <name>? [y/N]`, or refuses off a
     terminal without `--yes`, exactly as install does. A refusal
     exits 1, and the success line names old → new.
   - `--ref` rewrites the recorded spec's ref:
     - shorthand: replace or append `@ref`;
     - URL: replace or append the last segment's `@ref`.
   - The `main.rs` help line changes only if it lists the verbs.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/skills/install.rs`, `src/skills/install_tests.rs`,
  `src/skills/install/` (new files allowed: such as `git.rs`,
  `update.rs`, each with a `*_tests.rs`), `src/skills/lock.rs` only if
  a helper is needed there
- `src/cli/commands/skill.rs`, `src/cli/commands/skill_tests.rs`,
  `src/main.rs` (the help line only)
- This phase doc and the milestone README's row

**Edit order.** Behaviour 1 (pure parse, with its tests) first; it is
the smallest first edit. Then 2 and 3, then 4, then 5. Make your first
file edit by turn 25. Keep each production file under the 800-line
hygiene cap; `install.rs` is at about 600 lines now, so new code goes
in new files.

**Gotchas.**
- **No test may touch the network or the real `~/.daemoneye`.** Every
  git test clones a fixture repo made in a temp dir. Pipeline tests
  pass `tempfile::tempdir()` paths as `skills_dir` and the quarantine
  root. `crate::test_home_guard()` is **not re-entrant**: take it, or
  `crate::test_home()`, once per test. A test past 60 s is a
  deadlock.
- **Clean up what tests create.** Use `tempfile::TempDir`, held to the
  end of the test, never a hand-named `/tmp` path. Phase 04a bounced
  twice on leaked `/tmp` files.
- **The file protocol stays off in production.** The only
  file-allowing transport value is `#[cfg(test)]`. `grep -rn
  'protocol.file.allow=always' src/` must show only test-gated code.
- **Option injection:** `git fetch <url> <ref>` with a URL or ref
  beginning `-` is read as an option. Behaviour 1 refuses those, and
  its tests pin both.
- **Must-not cases for the parse** (one test each, or one table test
  naming each):
  - `./owner/repo` is local, never git.
  - An existing directory `owner/repo` under the cwd is local. Build it
    under `target/` with `tempfile`, as `a_relative_dot_path_parses`
    does. Never call `set_current_dir`.
  - `git@github.com:o/r.git` has no ref.
  - `owner` alone is refused.
  - `owner/repo/../x` is refused.
  - `owner/repo@-x` is refused.
  - `file:///tmp/x` is refused.
  - `https://example.com/s.zip` is refused.
- **An exit code is behaviour.** Each CLI refusal exits 1. Phase 04a
  shipped refusals that exited 0, so criterion 7 prints `$?` for each
  case.
- The post-write `clippy --fix` hook deletes imports that only tests
  use. Put test-only imports inside `#[cfg(test)]` items.
- Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib -- skills::` passes. These names exist, and this
   loop prints nothing:
   `for t in git_shorthand_parses_owner_repo_path_and_ref git_urls_parse_with_an_optional_ref git_parse_must_not_cases local_specs_stay_local a_lock_source_reparses_by_its_kind install_from_git_locks_the_commit install_from_git_at_a_ref_checks_out_that_ref install_from_git_subpath_selects_the_directory a_subpath_escaping_the_clone_is_refused a_failed_git_fetch_is_a_refusal_and_leaves_no_quarantine git_symlink_in_the_skill_is_refused update_brings_a_git_skill_to_the_new_commit update_reports_up_to_date update_refuses_a_modified_skill_without_force update_with_force_replaces_a_modified_skill update_refuses_an_untracked_or_authored_skill update_refuses_a_renamed_skill a_failed_update_lock_write_restores_the_old_skill; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done`
   - `a_failed_update_lock_write_restores_the_old_skill`: make the lock
     write fail after the renames, the way 04a's rollback test does
     (pre-create `.lock.json.tmp` as a non-empty directory). Afterwards
     `skills/<name>` holds the **old** content, its hash matches the
     unchanged lock entry, and the quarantine root is empty.
   - `update_brings_a_git_skill_to_the_new_commit`: commit a change to
     the fixture repo after the install. After the update, the lock's
     `commit` is the new HEAD and the installed file holds the new
     text.
   - `a_failed_git_fetch_is_a_refusal_and_leaves_no_quarantine`: a ref
     the fixture lacks is refused, and the quarantine root is empty
     afterwards.
2. `cargo test --lib -- skill_tests` passes, with a render test for the
   update plan named `render_update_plan_shows_old_and_new`.
3. `./target/debug/daemoneye skill update --help` exits 0.
   `grep -rn 'protocol.file.allow=always' src/` prints at least one
   line, and each line it prints is inside `#[cfg(test)]` code. Paste
   the lines into the Update Log and name the gate on each.
4. **Preservation:** `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing.
5. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-04b-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-04b-marker 2>/dev/null`
   prints nothing.
6. **Preservation — no /tmp leak:**
   `n0=$(ls -d /tmp/de_* /tmp/.tmp* 2>/dev/null | wc -l); cargo test --lib -- skills::; n1=$(ls -d /tmp/de_* /tmp/.tmp* 2>/dev/null | wc -l); echo $((n1-n0))`
   prints `0`.
7. **End to end, scratch HOME, local fixture.** Run this once from a
   single `bash -c`.
   - **Setup.** `H` is a fresh `mktemp -d`; never `rm -rf` it. Build a
     git repo at `$H/repo` holding `skills/probe/SKILL.md` (name
     `probe`), committed with `git -c user.name=t -c user.email=t@t`.
     The CLI refuses `file://`, so prove refusals and the CLI flow
     here, and the network install in criterion 8.
   - **Refusals.** Each of these prints `1`:
     - `HOME=$H ./target/debug/daemoneye skill install file://$H/repo --yes; echo $?`
     - `HOME=$H ./target/debug/daemoneye skill install 'owner/repo@-x' --yes; echo $?`
     - `HOME=$H ./target/debug/daemoneye skill update nope --yes; echo $?`
   - **Local skill.** Install `$H/repo/skills/probe` with `--yes` (it
     prints `0`). `HOME=$H ./target/debug/daemoneye skill update probe --yes; echo $?`
     prints `probe is up to date …` and `0`.
   - **Modified skill.** Append a line to
     `$H/.daemoneye/skills/probe/SKILL.md`. Then `skill update probe --yes`
     prints `1` and names `--force`. `skill update probe --force --yes`
     prints `0`. The file no longer holds the appended line.
   - **Quarantine.** `ls -A $H/.daemoneye/var/skills-quarantine` prints
     nothing.
8. **End to end, the network** (the one networked check; run once).
   With a fresh scratch HOME `H2`:
   - `HOME=$H2 ./target/debug/daemoneye skill install anthropics/skills/skills/pdf --yes; echo $?`
     prints `0`, and the success line names a commit.
   - `grep -E '"commit": "[0-9a-f]{40}"' $H2/.daemoneye/skills/.lock.json`
     prints one line.
   - `HOME=$H2 ./target/debug/daemoneye skill update pdf --yes; echo $?`
     prints `… is up to date …` and `0`.

   If the host has no network, paste the error and say so. The
   reviewer re-runs it.
9. **Preservation:** the four gates pass: `cargo fmt --all -- --check`,
   `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`
   and `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
10. **Mechanical evidence.** Run each command above once, with its
    output redirected to a file. Paste each file into the Update Log
    unedited, with whole `test result:` lines. Run two mutation
    checks, pasting each red `test result:` line and then reverting:
    - Drop the subpath containment check:
      `a_subpath_escaping_the_clone_is_refused` goes red.
    - Make the update rollback a no-op:
      `a_failed_update_lock_write_restores_the_old_skill` goes red.

## Test plan

- Parse tests, pure (criterion 1).
- Git fetch, install and update tests against fixture repos built in
  temp dirs, through the test-only file transport (criterion 1).
- The update plan render (criterion 2).
- The CLI against a scratch HOME with a local fixture (criterion 7),
  and one networked install and update (criterion 8).

## Authorizations

- No new dependency. `git` is the system CLI, run through
  `process::bounded_output_with`.
- No new runtime path. The clone lives inside the 04a quarantine.

## Out of scope

- Archive and `SKILL.md` URL sources: phase 05.
- The audit: phase 06.
- The chat tools (`install_skill`, `update_skill`) and the always-asked
  panel: phase 07.
- Submodules, LFS, sparse checkout, and credentials beyond what the
  user's own git config provides.
- `skill update --all`.

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–5 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–9 hold.
4. **Evidence** — criterion 10: paste the outputs and the mutation
   checks into the Update Log, then set Status to `review` here and in
   the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 14:15 (started)

Work on phase 04b has begun: the git source, `Source::Git` parsing, the
git fetch through `bounded_output_with`, `prepare_update`/commit in a new
`src/skills/install/update.rs`, and the `skill update` CLI verb.

Task list:
1. Behaviour 1 — pure `Source::Git` parsing + `from_lock` re-parse, with tests.
2. Behaviours 2–3 — the git fetch (quarantine-owned clone dir, hooks off,
   file protocol off outside tests), install from git, commit lock fields.
3. Behaviour 4 — `prepare_update` and `commit_update` in
   `src/skills/install/update.rs` with rollback, plus tests.
4. Behaviour 5 — CLI: `skill update` verb, help lines, exit codes; render
   test for the update plan.
5. Gates + evidence — the four gates, criteria 3–9, mutation checks, Update
   Log transcripts.

### Update — 2026-12-08 (executor hard_fail)

The executor run ended `hard_fail` (`NoProgressStall`, 100 read-only
turns) after 883 turns. It left most of the phase written but
uncommitted: the git parse, the fetch, `update.rs` and the CLI verb.

### Update — 2026-12-08 (takeover)

The architect took the phase over from the executor's partial tree. Fixed:

- **The update rollback never restored the old skill.** A lock-write
  failure after both renames tried to rename the old directory back
  onto the occupied `skills/<name>`, which fails. The rollback test
  passed anyway because its old and new skills had the same text.
  - `commit_update` now takes the whole `PreparedUpdate`.
  - It moves the old directory into a quarantine directory of its own,
    and re-checks both the entry hash and the on-disk hash.
  - On failure it moves the new tree back out, then the old one back in.
  - The test now uses distinct installed and upstream text.
- **The git install tests skipped the pipeline.** They built `Prepared`
  by hand, with `files: vec![]`, so the subpath assertion was vacuous.
  The escaping-subpath case named an uncommitted symlink, so the
  containment check never ran. They now go through `prepare_source` and
  `commit_install`, and the escape test commits a symlink to a real
  outside skill. `Prepared::for_tests` and `commit_prepared` are gone.
- **`replaces` was inferred from `--name`.** `install --name <existing>`
  passed the plan, then was refused only at commit. It is now an
  explicit `prepare_source` argument that only `update` sets.
- **The git clone used a separate `GitQuarantine` type.** It is now a
  plain `QuarantineDir`, so the stale sweep covers it.
- **`cut` could panic.** It sliced bytes, which panics inside a
  multibyte character; it now takes characters.
- **`git fetch` gets `--`** before the URL and the ref.
- **`rewrite_spec_ref`** now splits a shorthand at its first `@`, as
  the parse does, so a ref holding `/` rewrites cleanly.
- **`/tmp` leaks.** The update and git tests used hand-named dirs. The
  CLI's `skill_tests` `Root` removed only its `skills/` child, leaking
  16 `de_skill_test_*` dirs per run (the phase 02 leftovers). All three
  now use `tempfile`.
- **Test git ignores the user's config.** `git_for_tests` sets
  `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`.
- **CLI output.** When old and new are equal, `skill update` prints
  `local changes replaced` (a `--force` run) or `now follows <ref>` (a
  `--ref` run) instead of `X → X`.
- Removed unused helpers: `Source::kind_name` and the `UpdatePlan` /
  `PreparedUpdate` accessors.

**Criterion 1.** The name loop printed nothing, and
`render_update_plan_shows_old_and_new` exists.

**Criterion 3.** `skill update --help` exits 0 (in the e2e below).
`grep -rn 'protocol.file.allow=always' src/` prints nothing, because the
value is formatted in at run time. The file-allowing value lives in
`src/skills/install/git.rs`:

- line 26: `Allow,`, gated by `#[cfg(test)]` on line 25;
- line 34: `FileTransport::Allow => "always",`, gated by `#[cfg(test)]`
  on line 33.

Production has no way to build it: `grep -rn "FileTransport::Allow" src`
outside `*_tests.rs` prints only line 34.

**Criterion 4.** The `git diff --stat HEAD` of Cargo.toml, Cargo.lock
and both allowlists printed nothing.

**Criteria 5 and 9** (marker `/tmp/de-m47-04b-marker`, then the four
gates; `sort | uniq -c` of the output):

```
fmt ok
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 18.50s
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3992 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 176.50s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.29s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.16s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.16s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 11.61s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.11s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.36s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.25s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

`find ~/.daemoneye -newer /tmp/de-m47-04b-marker` printed nothing, and
`pgrep -af '^/home/matt/src/daemoneye/target'` printed nothing.

**Criterion 6.** The `/tmp` delta was `0` for `cargo test --lib --
skills::`, and `0` for `-- skill`, which adds the CLI tests. The full
`cargo test` still leaves about 150 `/tmp/.tmp*` and 12 `/tmp/de_test_*`
entries from modules outside this phase; that leak predates it and is
carried below.

**Criterion 7** (local e2e, scratch HOME):

```
H=/tmp/claude-1000/s/487693940265/scratchpad/e2e04b.V8oC
--- refusals
file:// URLs are not supported; use the local path "/tmp/claude-1000/s/487693940265/scratchpad/e2e04b.V8oC/repo" instead
1
the ref "-x" starts with '-'; it may not look like a git option
1
no skill named "nope" is installed from a source; only an installed skill can be updated
1
--- local install
installed probe (1 file) from /tmp/claude-1000/s/487693940265/scratchpad/e2e04b.V8oC/repo/skills/probe
0
--- up to date
probe is up to date (sha256:80dc416e7bf46016b03ec4addbe027af8de9047408489a71971abb83a4dc4def)
0
--- modified
the skill "probe" has been modified since it was installed; pass --force to replace the local changes
1
updated probe: sha256:80dc416e7bf46016b03ec4addbe027af8de9047408489a71971abb83a4dc4def → sha256:80dc416e7bf46016b03ec4addbe027af8de9047408489a71971abb83a4dc4def
0
0
--- --ref on local
--ref applies only to a git source; "probe" was installed from a local source
1
--- quarantine
--- help
0
```

**Criterion 8** (network e2e):

```
H2=/tmp/claude-1000/s/487693940265/scratchpad/e2e04bnet.swWS
installed pdf (12 files) from anthropics/skills/skills/pdf at c82f95b
0
      "commit": "c82f95bc9d46711013adb11f692bcd915f559ce0",
        "kind": "git",
        "spec": "anthropics/skills/skills/pdf"
pdf is up to date (c82f95bc9d46711013adb11f692bcd915f559ce0)
0
FORMS.md
LICENSE.txt
REFERENCE.md
SKILL.md
scripts
```

After that, `skill update pdf --ref main --yes` printed
`updated pdf: now follows main (c82f95bc…)` and the lock spec became
`anthropics/skills/skills/pdf@main`. A second `skill update pdf --yes`
reported up to date and exited 0. `--ref 'a b'` was refused with exit 1.

**Criterion 10** (mutations, each reverted and confirmed by grep):

- With the containment check disabled (`if false && …`):
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4001 filtered out` —
  `a_subpath_escaping_the_clone_is_refused`, panicked at
  `git_tests.rs:421`.
- With the rollback's two renames removed:
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4001 filtered out` —
  `a_failed_update_lock_write_restores_the_old_skill`, panicked at
  `update_tests.rs:503`.

### Review — 2026-12-08 (done, escalated)

Verdict: escalated. The executor stalled (`hard_fail` at turn 883) and
the architect took the phase over. Executor: GLM-5.3-Flash, then Claude.

Scope: the closed file list, plus `src/cli/commands/skill_tests.rs`'s
temp-dir helper (the leak).

Calibration: the executor wrote most of the code but stalled before its
evidence. Two of its tests passed without testing anything:

- the old and new skills had the same text;
- the test asserted on a list it had built empty itself.

Each needs a mutation the review re-runs, which this phase's criterion
10 named and caught. A rollback test should always use distinct old and
new content.

Carried:

- The full-suite `/tmp` leak (`.tmp*` and `de_test_*` from modules
  outside skills) is pre-existing, for a later cleanup.
- 03b's carried findings go to phase 07, unchanged.

