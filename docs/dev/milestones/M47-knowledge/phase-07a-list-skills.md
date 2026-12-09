# Phase 07a — list-skills: the `skills` group's first tool, and the catalog fixes

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** todo
**Drafted:** 2026-12-08
**Depends on:** phase 06 (done)
**Estimated diff:** about +350 / −90 lines (half of it tests)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-08 — drafted (todo).

## Goal

The model can see every installed skill, including the ones the
system-prompt catalog drops or never lists.

- A new deferred tool group, `skills`, holds one tool for now:
  `list_skills`. Phase 07b adds the approval-gated writers to the group.
- `list_skills` lists every installed skill with its name, lock status,
  validity, readiness, origin, ignored fields and description.
- The catalog's overflow line names the tool. The catalog also stops
  dropping a skill when a larger description cap would fit them all
  (a nit carried from the phase 03b review).

## Architecture references

- `docs/design/m47-skills.md`:
  - § 5: the catalog drops skills "with `(+N more — list_skills)`";
  - § 8: the deferred group `skills`, and `list_skills` (name,
    description, origin, readiness, `modified`, ignored fields).
- `CLAUDE.md` § "Adding a new AI tool (checklist)". Follow it step by
  step: `tests/doc_truth.rs` enforces the CLAUDE.md table and counts,
  and the README tables.
- The analogue is the `config` group: the `ConfigCall` sub-enum in
  `src/ai/types/pending.rs`, carried by `CallKind::Config`, with its
  arms in `pending_wire.rs`, `pending_summary.rs`,
  `src/ai/tools/dispatch.rs` and `src/daemon/executor/route.rs`.
- `src/daemon/executor/dispatch_skills.rs` (`activate_skill`) and its
  tests in `dispatch_skills_tests.rs`. Copy their harness: `crate::test_home()`,
  skills written under `crate::config::skills_dir()`, `StreamClient`
  over a `Vec`, and `[skills] enabled = false` written to
  `etc_dir()/config.toml`.
- `src/cli/commands/skill.rs`: `render_list`, `list_line` and `cut`,
  the `skill list` renderer, tested in `skill_tests.rs`.
- `src/skills/store.rs` (`scan`, `Scan`, `Entry`) and
  `src/skills/lock.rs` (`LockStatus::render`, `LockEntry.origin`).
- `src/skills/catalog.rs`: `render_block` and `catalog_block`.

## Required behaviour

1. **A shared listing renderer in `src/skills`.**
   - Move the `skill list` renderer out of `src/cli/commands/skill.rs`
     into a new module, `src/skills/listing.rs`. The executor is in the
     `daemon` layer, which may not import `cli` (`tests/layering.rs`).
   - `skill list` prints what it printed before: its existing tests in
     `skill_tests.rs` keep passing with their assertions unchanged.
     Only the import path changes.
   - The tool's form adds two things to each skill: its origin (the
     lock entry's `origin`, `installed` or `authored` (`lock::Origin`),
     or `untracked` with no lock entry), and its ignored fields (an
     `ignored: a, b` line when `Skill.ignored` is not empty).
   - Choose the shape: two functions, or one function with a flag.

2. **`list_skills`, in the deferred group `skills`.**
   - Add a `SkillCall` sub-enum with one variant, `List`, carried by a
     new `CallKind` variant. Phase 07b adds `Install`, `Update` and
     `Remove`.
   - Add the `ToolDef`: no parameters, `deferred_group: Some("skills")`,
     `Category::Read`. It is not approval-gated.
   - The description says what the tool returns, and that a skill is
     loaded with `activate_skill`.
   - The executor arm:
     - when `[skills] enabled = false`, refuses with the same reason
       `activate_skill` gives;
     - refuses a ghost (ghosts get named skills in phase 10);
     - otherwise scans `skills_dir()` and returns the tool form of the
       listing, masked like `activate_skill`'s result;
     - on an empty store, says that no skills are installed and names
       the directory.
   - Lock entries with no directory (`Scan.missing`) are listed, as
     `skill list` lists them.

3. **The catalog.**
   - The overflow line becomes `(+N more — list_skills)`.
   - **Cap search.** `render_block` currently binary-searches the
     description cap C, but the block's byte length is not monotone in
     C: `…` is one char but three bytes, and a text exactly C chars long
     is not cut at all. The search must return the **largest** C ≥ 60
     at which the block fits.
     - The 03b reviewer's probe: four skills with 61-char descriptions
       and one with a 300-char description, at a budget of 430 bytes.
       At C = 61 all five fit in exactly 430 B, but the renderer
       dropped one.
     - A descending scan is fine. So is any other correct search.
     - The block must never exceed the budget, and the existing catalog
       tests keep passing.
   - `catalog_block`'s production `.expect("filtered to valid entries")`
     becomes a `filter_map`.

4. **Docs that the gates enforce.**
   - `CLAUDE.md`: a `list_skills` row in the Current AI tools table
     with `Loaded` = **skills**, and the count line bumped.
   - `README.md` § "AI tools": a `skills` row in the Deferred table,
     and the three numbers in the prose above it.
   - `assets/prompts/sre.toml`: one bullet, next to the `kits` group's,
     saying the `skills` group holds `list_skills`.
   - Run `cargo test --test doc_truth` to check these.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/skills/listing.rs` (new), `src/skills/mod.rs`,
  `src/skills/catalog.rs`, `src/skills/catalog_tests.rs`
- `src/cli/commands/skill.rs`, `src/cli/commands/skill_tests.rs`
- `src/ai/types/pending.rs`, `src/ai/types/pending_wire.rs`,
  `src/ai/types/pending_summary.rs`, `src/ai/tools/defs.rs`,
  `src/ai/tools/dispatch.rs`, `src/ai/tools/dispatch_tests.rs`
- `src/daemon/executor/route.rs`,
  `src/daemon/executor/dispatch_skills.rs`,
  `src/daemon/executor/dispatch_skills_tests.rs`
- `CLAUDE.md`, `README.md`, `assets/prompts/sre.toml`
- This phase doc and the milestone README's row

**Edit order.** Make the first file edit by turn 25.
1. The catalog (behaviour 3): write
   `catalog_lists_every_skill_when_a_larger_cap_fits` first, run it
   and paste its red `test result:` line, then fix it.
2. The listing move (behaviour 1). The gates stay green.
3. The tool (behaviour 2), then the docs (behaviour 4).

**Gotchas.**
- `crate::test_home()` / `crate::test_home_guard()` is **not
  re-entrant**: take it once per test. It moves `HOME` to a temp dir.
  Never touch the real `~/.daemoneye`.
- `src/config/seeds.rs` embeds `assets/prompts/sre.toml` with
  `include_str!` (`SRE_PROMPT_TOML`), so the asset is the only copy to
  edit.
- The post-write `clippy --fix` hook deletes imports that only tests
  use. Put test-only imports inside `#[cfg(test)]` items.
- A new `CallKind` variant has to be handled in every exhaustive
  `match` on `CallKind`. The compiler lists each one; add no `_`
  fallback.
- Do not use `sed -i`; the executor refuses it. Edit with `patch`
  against a unique `old` text, not with `patch_lines`.
- Hygiene caps: at most 800 production lines per file. Check
  `src/cli/commands/skill.rs` and `dispatch_skills.rs` after the edit.

## Acceptance criteria

1. `cargo test --lib -- skill` passes, these names exist, and this loop
   prints nothing:
   `for t in list_skills_lists_each_skill_with_status_origin_readiness_and_ignored_fields list_skills_on_an_empty_store_says_none_installed list_skills_lists_a_missing_skill list_skills_refuses_when_disabled list_skills_refuses_a_ghost catalog_lists_every_skill_when_a_larger_cap_fits catalog_overflow_line_names_list_skills; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - The first test installs at least two skills. One is tracked
     through a lock entry with an origin. One is untracked and has an
     ignored field (for example `allowed-tools`), and one skill's
     requirement is not met. It asserts each skill's name, status,
     origin, readiness and `ignored:` line in the result text.
   - `catalog_lists_every_skill_when_a_larger_cap_fits` uses the
     reviewer's probe (four 61-char descriptions and one 300-char
     description, budget 430). It asserts that all five names are
     listed, that no overflow line appears, and that the block is at
     most 430 bytes.
2. `cargo test --test doc_truth` passes.
3. `grep -c 'more not listed\|filtered to valid entries' src/skills/catalog.rs`
   prints `0`.
4. **Preservation:** every `render_list_*` test in
   `src/cli/commands/skill_tests.rs` still exists and passes, with its
   assertions unchanged.
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing.
5. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-07a-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-07a-marker 2>/dev/null`
   prints nothing.
6. **End to end**, from one `bash -c`, with a throwaway `HOME`
   (`H=$(mktemp -d)`):
   - write two skill directories under a scratch source dir;
   - install each with `HOME=$H ./target/debug/daemoneye skill install <dir> --yes`;
   - `HOME=$H ./target/debug/daemoneye skill list` prints both names,
     one line each, as before;
   - then `rm -rf "$H"`.

   Paste the output.
7. **Evidence:** paste the red `test result:` line from step 1 of the
   edit order, and the green `test result:` lines for criteria 1 and 2,
   into the Update Log.

## Test plan

- The executor arm, through `dispatch_skills`' harness (criterion 1).
- The catalog, pure `render_block` tests (criterion 1).
- The doc gates (criterion 2).
- The CLI listing, through its existing tests (criterion 4).

## Authorizations

- No new dependency and no config key.
- `CLAUDE.md`, `README.md` and `sre.toml` are edited only as the tool
  checklist requires.

## Out of scope

- `install_skill`, `update_skill`, `remove_skill` and the always-asked
  panel (phase 07b).
- `write_skill` (phase 08).
- Ghost access to skills (phase 10).
- Two carried 03b nits, held for a later phase:
  - `try_snapshot` renders the compaction block under the
    `SessionStore` lock;
  - the emergency compaction path's skill handling has no test.
- The `shorten` off-by-one nit (`C − 1` chars plus `…`). Leave it.

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–4 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–6 hold.
4. **Evidence** — criterion 7: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log
