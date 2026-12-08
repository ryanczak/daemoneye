# Phase 05a — install-archive: hardened extraction and the archive file source

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-08
**Depends on:** phase 04b (done)
**Estimated diff:** about +900 / −40 lines (more than half of it tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-08 — drafted (todo).

## Goal

A user installs a skill from a local `.zip`, `.skill`, `.tar.gz` or
`.tgz` file with `daemoneye skill install ./pdf.skill`, and
`skill update` re-reads that file. The extraction is hardened:

- a traversal or absolute entry refuses the whole archive;
- links and special files are recorded and never written, as phase
  04a's copy does;
- modes are masked;
- an encrypted entry is refused;
- the file and byte caps hold against what is actually decompressed.

The lock records the archive's sha256. Phase 05b adds archive and
`SKILL.md` URLs on top of this extraction.

## Architecture references

- `docs/design/m47-skills.md` § 1 (sources: archives `.skill` / `.zip` /
  `.tar.gz`), § 3 (the lock's `sha256` for an archive), § 4 (step 1:
  "symlinks, hard links, device files, absolute paths and `..`
  components are refused; setuid/setgid bits dropped"; the
  total-size and file-count caps), § 8 (the dependencies `zip`, `tar` +
  `flate2`: design-approved; this phase pins them).
- The pipeline (phases 04a–04b):
  - `src/skills/install.rs`: `prepare_install`, `prepare_source(source,
    requested_name, replaces, skills_dir, quarantine_root, transport)`,
    `Prepared`, `Plan`, `commit_install`, `QuarantineDir`,
    `validate_inside_skill`, `MAX_TOTAL_BYTES`, `MAX_FILES`;
  - `src/skills/install/source.rs`: `Source`, `Source::parse`,
    `Source::from_lock`;
  - `src/skills/install/fetch.rs`: `fetch_local` and `FetchOutcome
    { offenders, files, bytes }`. The archive extraction returns the
    same `FetchOutcome`, so the offender check downstream is unchanged.
  - `src/skills/install/update.rs`: `prepare_update`, `commit_update`.
- `sha2` is already a dependency (`crate::skills::store::content_hash`
  uses it).

## Required behaviour

1. **Dependencies.** Add exactly these three to `[dependencies]` in
   `Cargo.toml`:

   ```toml
   zip = { version = "9.9", default-features = false, features = ["deflate-flate2"] }
   tar = { version = "0.4.46", default-features = false }
   flate2 = "1.1"
   ```

   - These are the versions the architect pinned. They are clear of
     the known advisories: zip's RUSTSEC-2025-0168 affects versions
     before 2.3.0, and tar's RUSTSEC-2026-0067/0068 were fixed in
     0.4.45.
   - Never call `zip`'s `extract` or `tar`'s `unpack` / `unpack_in`.
     Iterate the entries yourself under the rules below.

2. **Extraction.** Add a new file `src/skills/install/extract.rs` with
   its tests in `extract_tests.rs`. The entry point is something like
   `extract_archive(archive: &Path, kind: ArchiveKind, to: &Path, caps:
   Caps) -> Outcome<FetchOutcome>`.
   - `ArchiveKind` is `Zip` or `TarGz`, and `.skill` is a zip.
   - `Caps` carries the file and byte limits; production passes
     `MAX_FILES` and `MAX_TOTAL_BYTES`. Tests pass small caps, so no
     test writes 50 MiB.
   - `to` is the discovery quarantine.

   **Refuse the whole archive** with a reason naming the entry when any
   entry:
   - has a **raw** name that is absolute (starts `/`), contains `\`,
     or has a `..` component. A `.` component or a leading `./` is
     fine.
   - is encrypted. The reason says "encrypted" or "password".
   - repeats an earlier entry's path, or needs a file where a
     directory is (or the other way round).
   - is a tar entry type other than regular, directory, symlink, hard
     link, character or block device, or FIFO. A GNU sparse entry is
     an example. The tar crate itself reads long names and PAX headers.
   - pushes the total past a cap. Count the files written and the
     bytes actually written, and read each entry through a
     `take(remaining + 1)` limit, so a header that lies about its size
     cannot get past the cap. For a zip, check the entry count against
     the file cap before reading anything.
   - cannot be read: a corrupt or truncated archive, a bad gzip stream,
     or an unsupported zip compression method. The reason names the
     format.

   **Record, never write:** symlinks (a zip entry where `is_symlink()`
   is true; a tar `Symlink`), hard links (tar `Link`), devices and
   FIFOs. Each one's relative path goes in `FetchOutcome.offenders`,
   exactly as `fetch_local` records them, and the pipeline's
   `validate_inside_skill` then refuses a skill that holds one.

   **Write** regular files with `OpenOptions` `create_new`. The mode is
   the entry's mode `& 0o777` with owner read and write added: setuid,
   setgid and sticky are dropped. A zip entry with no unix mode gets
   `0o644`. Create directories `0o755`.

   On a refusal, leave the partial tree for the caller's
   `QuarantineDir` to drop. Write nothing outside `to`.

3. **The archive file source.** `Source` gains something like
   `Archive { spec, path, kind }`; phase 05b extends it with a URL form.
   - **Parse.** A spec that would parse as local is an archive when it
     names an existing regular **file** whose name ends, ignoring case,
     in `.zip`, `.skill`, `.tar.gz` or `.tgz`. This covers an absolute
     path, `./`, `../` or `~/`, and a bare name that exists. The spec
     the lock records is the canonical path, as for a local directory.
     The suffix decides the kind.
   - **Refused:** a local spec naming a file with any other suffix. The
     reason says a source is a directory or a `.zip` / `.skill` /
     `.tar.gz` / `.tgz` file.
   - **Must not change:** a *directory* named `x.zip` is still a local
     directory, and every git and local rule from 04b holds.
   - **`Source::from_lock(LockSourceKind::Archive, spec)`** re-parses the
     recorded path as an archive file. It is refused if the path is no
     longer a file. `--ref` on an archive is refused, as for any
     non-git source.

4. **Pipeline and lock.**
   - **Prepare.** `prepare_source`'s archive arm computes the sha256 of
     the archive's bytes (lowercase hex), then extracts into the
     discovery quarantine. Discover, select, validate and plan run
     unchanged. A GitHub-style wrapper directory (`repo-main/…`) is
     found by discovery's depth-4 walk.
   - **What `Prepared` carries.** It carries the lock source kind and
     the `sha256`, alongside the existing `commit`. `commit_install`
     writes `LockSourceKind::Archive` and `sha256: Some(…)`, with
     `commit: None`. It no longer infers the kind from whether a commit
     is present: replace that inference both in `commit_install` and in
     `update::commit_update`, which must write the kind and `sha256` it
     was prepared with.
   - **The plan** shows a `sha256: <hex>` line for an archive.
   - **Update** from an archive file re-extracts it:
     - "up to date" when the content hash is unchanged;
     - otherwise the usual plan and commit, with the new `sha256` in the
       lock.

5. **CLI.** `skill install`'s help names archive files. An archive
   install's success line ends with `(sha256 <first 12 hex>)`. A
   refusal exits 1, as for every source.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `Cargo.toml`, `Cargo.lock` (the three dependencies only)
- `src/skills/install.rs`, `src/skills/install_tests.rs`,
  `src/skills/install/` (new: `extract.rs`, `extract_tests.rs`;
  existing: `source.rs`, `update.rs` and their tests)
- `src/cli/commands/skill.rs`, `src/cli/commands/skill_tests.rs`
- This phase doc and the milestone README's row

**Edit order.** Behaviour 1, with `cargo build`, is the first edit;
make it by turn 25. Then behaviour 2 and its tests, which form one
self-contained file. Then 3, then 4, then 5. `install.rs` is about 600
lines; new code goes in the new files.

**Gotchas** (each was measured against these crate versions while
drafting):
- **`enclosed_name()` is not a check.** zip 9.9's `enclosed_name()`
  rewrites `/abs` to `abs` and `a\b` to `a/b`, and returns `None` only
  for `..`. Judge the **raw** `name()`, which is a
  `ZipResult<Cow<str>>` in 9.9, and refuse it.
- **Building malicious fixtures:**
  - **zip:** `ZipWriter::start_file` accepts `../evil`, `/abs` and
    `a\b` as they are. `add_symlink(name, target, options)` writes a
    symlink entry.
  - **zip and setuid:** the zip writer drops setuid on its own:
    `unix_permissions(0o4755)` reads back as `0o100755`. Test the
    setuid mask with tar.
  - **tar names:** `tar::Header::set_path` refuses `..`. For a
    traversal entry, copy the raw name bytes into
    `header.as_old_mut().name`, then call `set_size`, `set_mode`,
    `set_entry_type` and `set_cksum`, then
    `Builder::append(&header, data)`.
  - **gzip:** compress with `flate2::write::GzEncoder`.
  - **Encrypted zip:** build a normal zip, then set bit 0 of the
    general-purpose flag. It is at offset 6 of the local header, which
    starts at 0, and at offset 8 of the central directory header, found
    by its signature `50 4b 01 02`. `by_index` then fails with
    "Password required to decrypt file". Map that failure to the
    refusal.
- **Tests go through the real pipeline.** Install and update tests
  call `prepare_install` or `prepare_source`, then `commit_install` or
  `commit_update`. Never build a `Prepared` by hand. An update test
  uses different text before and after. Phase 04b shipped two tests
  that passed without exercising anything.
- **No test may touch the network or the real `~/.daemoneye`.** Use
  `tempfile::TempDir`, held to the end of the test, for every path,
  never a hand-named `/tmp` path. `crate::test_home_guard()` is **not
  re-entrant**: take it, or `crate::test_home()`, once per test. A test
  past 60 s is a deadlock.
- **Assert nothing escaped.** Extract into a subdirectory of the
  test's temp dir. After a traversal refusal, assert that neither the
  temp dir nor its parent holds the `evil` file.
- The post-write `clippy --fix` hook deletes imports that only tests
  use. Put test-only imports inside `#[cfg(test)]` items.
- Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib -- skills::` passes. These names exist, and this
   loop prints nothing:
   `for t in a_zip_extracts_files_and_keeps_modes a_tar_gz_extracts_files_and_masks_modes archive_traversal_entries_are_refused archive_links_and_devices_are_recorded_not_written an_encrypted_zip_entry_is_refused archive_caps_are_enforced a_duplicate_archive_entry_is_refused a_corrupt_archive_is_refused archive_specs_parse install_from_a_zip_file_records_the_archive_and_sha256 install_from_a_tar_gz_with_a_wrapper_directory a_symlink_inside_an_archived_skill_is_refused update_from_an_archive_file_brings_the_new_content; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done`
   - `archive_traversal_entries_are_refused` covers:
     - zip `../evil`, zip `/abs`, zip `a\b`;
     - tar `../evil` (raw header), tar `/abs`.

     Each case asserts the refusal and that no `evil` or `abs` file
     exists anywhere under the test's temp dir outside `to`.
   - `archive_caps_are_enforced` covers the file cap and the byte cap,
     each for zip and tar.gz, with small `Caps`.
   - `a_tar_gz_extracts_files_and_masks_modes` covers a `0o4755` entry,
     which lands as `0o755`.
   - `install_from_a_zip_file_records_the_archive_and_sha256` checks
     the lock entry: kind `archive`, `commit` `None`, and `sha256`
     equal to a sha256 the test computes over the file's bytes itself.
   - `archive_specs_parse` covers:
     - `.zip`, `.skill`, `.tar.gz`, `.tgz` and an upper-case `.SKILL`
       parse as archives;
     - a `notes.txt` file is refused;
     - a directory named `x.zip` parses local.
   - `update_from_an_archive_file_brings_the_new_content` rewrites the
     archive at the same path with different text. After the update the
     installed file holds the new text and the lock's `sha256` changed.
2. **The dependency diff:**
   `git diff HEAD -- Cargo.toml | grep '^[+-][a-z]'` prints exactly the
   three lines of behaviour 1, all `+`. Also,
   `grep -rn 'unpack\|\.extract(' src/skills` prints nothing.
3. **Preservation:**
   `git diff --stat HEAD -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing.
4. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-05a-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-05a-marker 2>/dev/null`
   prints nothing.
5. **Preservation — no /tmp leak:**
   `n0=$(ls -d /tmp/de_* /tmp/.tmp* 2>/dev/null | wc -l); cargo test --lib -- skill; n1=$(ls -d /tmp/de_* /tmp/.tmp* 2>/dev/null | wc -l); echo $((n1-n0))`
   prints `0`.
6. **End to end, scratch HOME.** Run this once from a single `bash -c`.
   - **Setup.** `H` is a fresh `mktemp -d`; never `rm -rf` it. Build
     `$H/src/probe/SKILL.md` (name `probe`, body `first`).
   - **Install from zip.** Make the zip with
     `(cd $H/src && python3 -m zipfile -c $H/probe.zip probe)`, then
     `HOME=$H ./target/debug/daemoneye skill install $H/probe.zip --yes; echo $?`.
     It prints a line ending `(sha256 <12 hex>)` and then `0`.
   - **Up to date.**
     `HOME=$H ./target/debug/daemoneye skill update probe --yes; echo $?`
     prints `probe is up to date …` and `0`.
   - **Update.** Change the body to `second`, and rebuild the zip at
     the same path (remove the old zip first). Run `skill update probe --yes`;
     it prints `0`. `grep -c second $H/.daemoneye/skills/probe/SKILL.md`
     prints `1`.
   - **tar.gz.** Build `$H/t.tgz` with `tar czf $H/t.tgz -C $H/src probe`.
     `HOME=$H ./target/debug/daemoneye skill install $H/t.tgz --yes; echo $?`
     prints `1`, because `probe` is already installed. With a second
     fresh HOME `H3`,
     `HOME=$H3 ./target/debug/daemoneye skill install $H/t.tgz --yes; echo $?`
     prints `0`.
   - **Refusals.** Each of these prints `1`:
     - `HOME=$H ./target/debug/daemoneye skill install $H/src/probe/SKILL.md --yes; echo $?`
       (a file that is not an archive);
     - `HOME=$H ./target/debug/daemoneye skill update probe --ref v1 --yes; echo $?`.
   - **Quarantine.** `ls -A $H/.daemoneye/var/skills-quarantine` prints
     nothing.
7. **Preservation:** the four gates pass: `cargo fmt --all -- --check`,
   `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`
   and `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
8. **Mechanical evidence.** Run each command above once, with its
   output redirected to a file. Paste each file into the Update Log
   unedited, with whole `test result:` lines. Run two mutation checks,
   pasting each red `test result:` line and then reverting. Confirm
   each revert with `git diff`:
   - Drop the `..`-component check:
     `archive_traversal_entries_are_refused` goes red.
   - Drop the `take(remaining + 1)` byte limit, reading each entry
     whole: `archive_caps_are_enforced` goes red.

## Test plan

- Extraction unit tests over archives built in the test with
  `zip::ZipWriter`, `tar::Builder` and `flate2::write::GzEncoder`
  (criterion 1).
- Parse tests and pipeline install/update tests over archive files in
  temp dirs (criterion 1).
- The CLI against a scratch HOME, with archives made by `python3 -m
  zipfile` and `tar` (criterion 6).

## Authorizations

- New dependencies: `zip` 9.9 (no default features, `deflate-flate2`),
  `tar` 0.4.46 (no default features), `flate2` 1.1. They are approved
  in the design (§ 8), and the architect pinned the versions and
  features above. Nothing else.
- No new runtime path: extraction lands in the 04a quarantine.

## Out of scope

- Archive and `SKILL.md` URLs, the download, and
  `[skills] max_download_bytes`: phase 05b.
- The audit (phase 06), including "an archive inside the bundle".
- Other formats: `.tar` without gzip, `.tar.bz2`, `.tar.xz`, `.7z`.
- The chat tools: phase 07.

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–5 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–7 hold.
4. **Evidence** — criterion 8: paste the outputs and the mutation
   checks into the Update Log, then set Status to `review` here and in
   the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 17:55 (progress)

Work has begun. Task breakdown from the Spec:

1. **Dependencies** — add `zip` 9.9 (`deflate-flate2`, no default
   features), `tar` 0.4.46 (no default features), `flate2` 1.1 to
   `Cargo.toml`; `cargo build`.
2. **Extraction** — new `src/skills/install/extract.rs` +
   `extract_tests.rs`: `extract_archive(archive, kind, to, caps)`,
   raw-name traversal checks, encrypted refusal, duplicate/path-type
   refusal, tar entry-type allowlist, caps enforced on bytes actually
   written via `take(remaining + 1)`, links/devices/FIFOs recorded as
   offenders, modes masked, `create_new` writes.
3. **Archive file source** — `Source::Archive { spec, path, kind }`,
   parse rules (existing regular file with an archive suffix, ignoring
   case; a directory named `x.zip` stays local; other suffixes refused),
   `from_lock` for `Archive`, `--ref` refusal.
4. **Pipeline and lock** — `prepare_source` archive arm (sha256 over the
   archive bytes, extract into the discovery quarantine), `Prepared`
   carries the lock kind and sha256, `commit_install` /
   `commit_update` write the prepared kind instead of inferring from the
   commit, plan shows `sha256: <hex>`, update from an archive
   re-extracts.
5. **CLI** — install help names archive files; success line ends with
   `(sha256 <first 12 hex>)`.

Then the evidence runs (criteria 1–8), the mutation checks, and the
end-to-end verification entry.

### Update — 2026-12-08 (executor hard_fail)

The executor run ended `hard_fail` (`NoProgressStall`, 100 read-only
turns) at turn 141. It had added the three dependencies to `Cargo.toml`,
then read the vendored `zip` 9.9 source without making another edit.

### Update — 2026-12-08 (takeover)

The architect implemented the phase from the executor's `Cargo.toml`
edit.

- **`src/skills/install/extract.rs`:** `ArchiveKind` (with `from_name`
  by suffix), `Caps` (`Caps::DEFAULT` is the 04a caps) and
  `extract_archive`.
  - It judges each entry by its raw name: absolute, `\`, NUL and `..`
    refuse the whole archive.
  - An encrypted zip entry is refused, whether the zip reader reports
    "Password required" or the entry's `encrypted()` flag is set.
  - A duplicate path, or a path under a file, refuses.
  - A tar entry type outside regular, directory, symlink, hard link,
    char, block and FIFO refuses (PAX global headers are skipped).
  - Links, devices and FIFOs, including a zip entry whose unix type is
    not regular, are recorded as offenders and never written.
  - Files are written `create_new`, with mode `& 0o777 | 0o600`;
    directories are `0o755`.
  - The byte cap is checked against the declared size before writing
    and against the bytes actually written, through
    `take(remaining + 1)`. A zip's entry count is checked against the
    file cap before reading anything.
- **`Source::Archive { spec, path, kind }`:** a local spec naming an
  archive file parses as an archive. Any other file is refused, naming
  the accepted suffixes, and a directory named `x.zip` stays local.
  `Source::from_lock(Archive, …)` re-checks the suffix and that the
  file still exists.
- **The pipeline:** the archive arm hashes the file (`sha256`, hex) and
  extracts it into the discovery quarantine.
  - `Plan` gains `sha256`, which the plan renders as a `sha256:` line.
  - `Prepared` carries the lock `kind`, so `commit_install` and
    `commit_update` write the kind and `sha256` they were prepared with;
    the commit-presence inference is gone.
- **The CLI:** the install help names archive files, and the success
  line ends `(sha256 <12 hex>)` (`at <7>` for git). The `--ref`
  refusal now reads "was installed from an archive".
- **Tests:** `extract_tests.rs` holds the extraction tests and the
  archive pipeline tests. They build archives with `zip::ZipWriter`,
  `tar::Builder` with raw header names, and `flate2`. The 04b re-parse
  test now expects the archive suffix refusal, and the plan render test
  covers the `sha256` line.

**Deviation, criterion 8's second mutation.** The byte cap is enforced
twice: against the declared size, and through the `take` limit.
Dropping only the `take` therefore leaves the declared-size check
catching the overrun. The mutation instead disables both comparisons
(`if false && declared > remaining`, `if false && written > remaining`).

**Criterion 1.** The name loop printed nothing.

**Criterion 2.** The `Cargo.toml` diff is exactly the three `+` lines of
behaviour 1, under a comment block. `grep -rn 'unpack\|\.extract(' src/skills`
printed nothing (exit 1).

**Criterion 3.** The `git diff --stat` of the two allowlists printed
nothing.

**Criteria 4 and 7** (marker `/tmp/de-m47-05a-marker`, then the four
gates; `sort | uniq -c` of the output):

```
fmt ok
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.91s
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 18.48s
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 4006 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 175.67s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.17s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.16s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 11.69s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.10s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.39s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.24s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

`find ~/.daemoneye -newer /tmp/de-m47-05a-marker` and
`pgrep -af '^/home/matt/src/daemoneye/target'` both printed nothing.

**Criterion 5.** The `/tmp` delta was `0` over
`cargo test --lib -- skill` (202 passed).

**Criterion 6** (e2e). The update step rewrites `SKILL.md` and
re-zips at the same path; `python3 -m zipfile -c` overwrites, so no
`rm` was needed.

```
H=/tmp/claude-1000/s/487693940265/scratchpad/e2e05a.EEdf
--- install zip
installed probe (1 file) from /tmp/claude-1000/s/487693940265/scratchpad/e2e05a.EEdf/probe.zip (sha256 49559ee3d9d7)
0
--- up to date
probe is up to date (sha256:3fe290b938122ca1749274f2b916b6bf133fbf538697b85b5c82247be6525bdd)
0
--- update
updated probe: sha256:3fe290b938122ca1749274f2b916b6bf133fbf538697b85b5c82247be6525bdd → sha256:d3d8da563e87bc60f8f26c115ddd309a08641839c726ea8e3f7b2d73e227c2e0
0
1
--- tar.gz
a skill directory named "probe" already exists in /tmp/claude-1000/s/487693940265/scratchpad/e2e05a.EEdf/.daemoneye/skills
1
installed probe (1 file) from /tmp/claude-1000/s/487693940265/scratchpad/e2e05a.EEdf/t.tgz (sha256 222f2fab4997)
0
--- refusals
"/tmp/claude-1000/s/487693940265/scratchpad/e2e05a.EEdf/src/probe/SKILL.md" is not an existing directory or a .zip / .skill / .tar.gz / .tgz file
1
--ref applies only to a git source; "probe" was installed from a archive source
1
--- lock
        "kind": "archive",
      "sha256": "73986e2ca95a6e9df1036924a4dbc8edb2eef9c60dada76c5e475626b5a222d9",
--- quarantine
/tmp/claude-1000/s/487693940265/scratchpad/e2e05a.EEdf/.daemoneye/var/skills-quarantine:

/tmp/claude-1000/s/487693940265/scratchpad/e2e05a3.8pOD/.daemoneye/var/skills-quarantine:
```

**Criterion 8** (mutations, each reverted and confirmed by grep):

- With the `..` check dropped (`".." => parts.push("..")`):

  ```
  thread 'skills::install::extract::tests::archive_traversal_entries_are_refused' (2241229) panicked at src/skills/install/extract_tests.rs:108:24:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4015 filtered out; finished in 0.00s
  ```

- With both byte-cap comparisons disabled:

  ```
  thread 'skills::install::extract::tests::archive_caps_are_enforced' (2241552) panicked at src/skills/install/extract_tests.rs:108:24:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4015 filtered out; finished in 0.00s
  ```

Both fail in the `refused` helper ("expected a refusal, extracted …"):
the archive extracted where it should have been refused.

### Review — 2026-12-08 (done, escalated)

Verdict: escalated. The executor stalled at turn 141 after the
`Cargo.toml` edit, and the architect took the phase over. Executor:
GLM-5.3-Flash, then Claude.

Scope: the closed file list, plus `src/skills/install/git_tests.rs`
(the re-parse test's archive case, which this phase changes).

Calibration: the second stall in a row, both read-only, and both on a
phase that needed an external crate's API or a large multi-file design.
Measured API facts in the spec (the gotchas) did not stop the read
loop. A phase built on a new crate may suit a smaller first dispatch:
the dependency plus the extraction module only.

Carried: none new. The full-suite `/tmp` leak and 03b's findings stay
carried, as noted in 04b.

