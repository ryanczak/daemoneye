# Phase 11 — index-doctor: skills in search, and the doctor's skills row

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-09
**Depends on:** phase 10b (done)
**Estimated diff:** about +400 / −20 lines (more than half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-09 — drafted (todo).
- 2026-12-09 — work begun (in-progress).
- 2026-12-09 — hard_fail (NoProgressStall, 100 read-only turns at turn 318, after most of the edits); architect takeover; done.

## Goal

Two things the design names (§ 3, § 8) that are not built yet:

1. **Skills are searchable.** The artifact index holds each installed
   skill as `kind = "skill"`, so `search_repository` finds a skill by
   its name, description or body.
2. **`daemoneye doctor` has a `skills` row.** It warns on an invalid
   skill, a `modified` skill, a skill not ready on this host, or an
   audit finding. It never FAILs.

## Architecture references

- `docs/design/m47-skills.md`:
  - § 3, "`daemoneye reindex` and the artifact corpus …";
  - § 8, "Doctor".
- `src/memory/index/reconcile.rs`: `rebuild_artifacts`. Its runbook and
  script loops are the analogue.
- `src/memory/index/mod.rs`:
  - `index_artifact`, `remove_artifact` and `SCHEMA_VERSION`;
  - a schema mismatch drops and recreates the index, which is then
    rebuilt from disk when empty.
- `src/runbook.rs` and `src/scripts.rs`: their best-effort
  `index_artifact` and `remove_artifact` calls after a write or a
  delete. A failure logs and never fails the caller.
- `src/skills/store.rs`: `scan` and `Entry`, the name, the parsed
  `Skill` and the lock status.
- The skill writers, each a commit point:
  - `src/skills/install.rs` `commit_install` and `remove`;
  - `src/skills/install/update.rs` `commit_update`;
  - `src/skills/author.rs` `commit_write_skill`.
- `src/search.rs`: `search_repository_with_namespaces` and
  `search_artifact_dir_fts`. The latter maps a hit back to its file:
  `<name>.md` for a runbook, `<name>` for a script.
- `src/ai/tools/defs.rs`: the `search_repository` entry's `kind` text.
- `src/cli/doctor.rs`:
  - `Check`, `DoctorInputs`, `gather` and `evaluate`;
  - `doctor_secrets.rs` is the analogue for a row in its own child
    module.
- `src/cli/commands/skill.rs`: `render_check` and `check_exit_code`.
  They hold `daemoneye skill check`'s readout: the diagnostics, the
  lock status and the audit (`skills::audit::audit_dir`).
- `src/skills/readiness.rs`: `requirements.missing(&RealHost)`.

## Required behaviour

1. **The index holds skills.**
   - `rebuild_artifacts` adds one row per installed skill whose
     `SKILL.md` parses. The row has:
     - `kind = "skill"`;
     - `name` = the directory name;
     - `tags` = the description;
     - `body` = the whole `SKILL.md` text.
   - An invalid skill is left out.
   - Indexing does not depend on `[skills] enabled`.
   - `SCHEMA_VERSION` goes up by one. An existing index is then
     recreated and rebuilt from disk, which picks up the skills already
     installed. Any test that pins the old number follows the constant.
2. **Incremental updates, best-effort.** After a successful commit:
   - `commit_install`, `commit_update` and `commit_write_skill`
     re-index the skill. `commit_write_skill` does so whichever file
     was written, and only when the skill's `SKILL.md` parses.
   - `remove` removes the skill's row.

   An index failure logs a warning and never fails the commit, as for
   runbooks.
3. **`search_repository`.**
   - A new `kind` value, `skills`, searches the skill rows. A hit maps
     back to `skills/<name>/SKILL.md` for its line matches.
   - `all` includes skills.
   - The tool's description and its `kind` parameter text name
     `skills`.
   - The CLAUDE.md `search_repository` row names skills.
4. **The doctor `skills` row**, in a new child module
   `src/cli/doctor_skills.rs`. `doctor.rs` sits near the 800-line cap,
   so it gains only:
   - the `mod` line;
   - one `DoctorInputs` field;
   - one `gather` line, calling a function in the new module;
   - one `evaluate` entry, placed after `mcp`.

   What the row reports:
   - `[skills] enabled = false` → OK `skills disabled`.
   - No skill installed → OK `none installed`.
   - Otherwise it collects one problem per skill, `<name>: <reason>`,
     for each of these:
     - an `Error` diagnostic (`invalid`);
     - lock status `modified`;
     - missing readiness requirements (`not ready — missing: …`);
     - an audit finding (`audit: N warning(s)`, or `N dangerous`).

     With any problem, the row is WARN listing them, with the fix
     `run daemoneye skill check`. With none, it is OK
     `N installed, all valid and ready`.
   - It is never a FAIL, so it never changes doctor's exit code.
   - The row's facts are gathered once into the `DoctorInputs` field,
     so `evaluate` stays pure and the tests hand-build them.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/memory/index/reconcile.rs`, `src/memory/index/mod.rs` (the
  constant), and their tests in `src/memory/index/incremental_tests.rs`
  or `tests.rs`.
- `src/skills/install.rs`, `src/skills/install/update.rs` and
  `src/skills/author.rs`, with tests beside them.
- `src/search.rs` and its tests, and `src/ai/tools/defs.rs` (the
  `search_repository` text only).
- `src/cli/doctor.rs` (the four lines above, plus `inputs_base` in its
  tests), and `src/cli/doctor_skills.rs` (new) with its tests.
- `CLAUDE.md` (the `search_repository` row and the `doctor.rs` row's
  list of checks), this phase doc, and the milestone README's row.

**Edit order.** Make the first file edit by turn 25.
1. `rebuild_artifacts` and the schema bump. Write
   `reconcile_indexes_installed_skills` first, and paste its red
   `test result:` line.
2. The incremental calls, then `search_repository`.
3. The doctor row, then `CLAUDE.md`.

**Gotchas.**
- **`crate::test_home()`** is not re-entrant: take it once per test.
  Never touch the real `~/.daemoneye`. The index path is under the test
  HOME, so each test has its own database.
- **Doctor tests are pure.** Test `skills_check` over a hand-built
  `DoctorInputs` (start from `inputs_base`). Never call `gather` in a
  test, because it probes the real config, sbx and the daemon.
- **A skill writer's tests** build skills in the test HOME's
  `skills_dir()`, as the existing `install_tests.rs` and
  `author_tests.rs` do. Never run a network fetch: a local-path source
  is enough.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.
- **Golden strings.** Assert substrings, never a whole rendered row.
- **Hygiene.** At most 800 production lines per file. `doctor.rs` is
  close to that, so run `cargo test --test hygiene` after step 3.
- **Layering.** `skills` is in the knowledge unit with `memory`, so
  `memory::index` may read `crate::skills` and the reverse. `cli` may
  read both. Run `cargo test --test layering` after step 2.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in reconcile_indexes_installed_skills reconcile_leaves_out_an_invalid_skill write_skill_commit_indexes_the_skill install_commit_indexes_the_skill remove_unindexes_the_skill search_repository_finds_a_skill_by_its_description search_repository_all_includes_skills skills_check_ok_when_disabled skills_check_ok_when_none_installed skills_check_warns_naming_each_problem skills_check_ok_when_all_valid_and_ready; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `skills_check_warns_naming_each_problem` covers four skills: one
     invalid, one `modified`, one not ready and one with an audit
     warning. It asserts the row is WARN, not FAIL, and that each
     skill's name appears in it.
   - `search_repository_finds_a_skill_by_its_description` searches for
     a word that occurs only in the description. It asserts a result
     whose kind is `skill` and whose name is the directory name.
2. **Preservation:**
   - `git diff --stat 4a03635d -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
     prints nothing.
   - `cargo test --test doc_truth` passes.
3. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-11-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-11-marker 2>/dev/null`
   prints nothing.
4. **Evidence:** paste the red line from step 1 of the edit order and
   the green lines for criteria 1 and 2 into the Update Log.

## Test plan

- Index tests over a temp HOME holding a valid and an invalid skill
  (criterion 1).
- Writer tests that check the row appears or goes, through the index's
  own query (criterion 1).
- `search_repository` tests over the temp HOME (criterion 1).
- Pure doctor-row tests (criterion 1).
- A live `daemoneye doctor` with installed skills belongs to phase 13's
  close.

## Authorizations

- The `SCHEMA_VERSION` bump.
- A new `search_repository` `kind` value. No new tool, and no protocol
  change.
- No new dependency or config key.

## Out of scope

- Indexing a skill's other files. Only `SKILL.md` is indexed.
- The README and `sre.toml` text about skills. That is phase 12.
- A `skills` filter in `recall_context`.

## Spec

1. **Break down** — read the files named in Architecture references.
   Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–4 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-09 14:25 (started)

Task breakdown for this phase:

1. Break down — read the architecture references.
2. Implement, in the Spec's edit order:
   a. `reconcile_indexes_installed_skills` + skills loop in `rebuild_artifacts`,
      `SCHEMA_VERSION` 2 → 3.
   b. Incremental re-index in `commit_install`, `commit_update`,
      `commit_write_skill`, `remove`.
   c. `search_repository` `skills` kind + `all`, tool text, `enum_values`.
   d. Doctor `skills` row in new `src/cli/doctor_skills.rs` (four lines in
      `doctor.rs`).
   e. `CLAUDE.md` rows.
3. Definition of done — fmt / build / clippy / test, acceptance criteria 1–3.
4. Evidence — red line from step 1, green lines, end-to-end verification entry.

### Update — 2026-12-09 (architect takeover after hard_fail)

**Why:** the run stopped at turn 318 on `NoProgressStall` (100
consecutive read-only turns). It had written nearly all of behaviours
1–4 and was chasing a real-HOME leak its own change caused.

**The leak (found and fixed):** the new incremental updates in
`commit_install`, `commit_update`, `commit_write_skill` and `remove`
write the `HOME`-derived `memory.db`. The existing install, update and
author tests call those functions with a temp skills directory but the
real `HOME`, so every `cargo test` wrote the real
`~/.daemoneye/var/index/memory.db` (the marker check showed
`memory.db-wal` / `-shm` newer than `/tmp/de-m47-11-marker`). The fix:
the index mirrors the configured skills directory only, so a commit into
any other directory leaves it alone (`is_indexed_dir`).

**Changes on top of the executor's tree:**
- New `src/skills/index.rs`: `reindex_skill` and `unindex_skill`, moved
  out of `install.rs` (which had grown to 810 production lines, over the
  800 cap), both gated on the configured skills directory, both
  best-effort with a `warn` on failure.
- `reindex_skill` now drops the row of a skill that is no longer valid,
  as the rebuild leaves it out (before, a write that broke `SKILL.md` kept
  a stale row).
- `update_commit_reindexes_the_skill` runs under `crate::test_home()`
  with the configured directories (it read the real index before).
- `doctor_config.rs`: the moved `login_shell_executable` had been put
  between `binary_present`'s doc comment and its function; the comments
  are back on their functions.
- Two tests in `src/skills/index.rs`:
  `reindex_drops_a_skill_that_is_no_longer_valid`,
  `reindex_leaves_the_index_alone_outside_the_configured_directory`.

**Mutations (each restored after):**
- M1, `rebuild_artifacts` indexes only invalid skills: caught by
  `reconcile_indexes_installed_skills` and both search tests.
- M2, no incremental index (`is_indexed_dir` → false): caught by the
  install, remove, write and update tests.
- M3, `all` searches a nonexistent skills directory: caught by
  `search_repository_all_includes_skills`.
- M4, the doctor row FAILs: caught by
  `skills_check_warns_naming_each_problem` and
  `skills_check_warns_on_a_dangerous_audit_finding`.
- M5, an invalid skill keeps its row: caught by
  `reindex_drops_a_skill_that_is_no_longer_valid`.
- M6, every directory indexed: caught by
  `reindex_leaves_the_index_alone_outside_the_configured_directory`.

**Gates (final tree):**
- `cargo fmt --all -- --check` passes.
- `cargo clippy --all-targets --all-features -- -D warnings` passes.
- `cargo test` passes: `test result: ok. 4182 passed; 0 failed; 10
  ignored`. Every integration binary is green, including hygiene,
  layering and doc_truth.

**Acceptance:**
- Criterion 1: the named-test loop prints nothing.
- Criterion 2: the preservation `git diff --stat 4a03635d -- Cargo.toml
  Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
  prints nothing.
- Criterion 3: `find ~/.daemoneye -newer /tmp/de-m47-11s-marker` prints
  nothing after the full `cargo test`.

**Left as found, for the PE:** the executor's run wrote the real
`~/.daemoneye/var/index/memory.db` before the fix. The tests that leaked
could have added `kind = 'skill'` rows for test skill names there, and
the schema went from 2 to 3. The index is derived, so `daemoneye
reindex` rebuilds it. That is the PE's call, because nothing here runs
the binary against the real HOME.
