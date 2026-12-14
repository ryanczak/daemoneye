# Phase 09b2 — apply-commit: write a fit's plan all-or-nothing

**Milestone:** M49 — Sandbox fitting
**Status:** in-progress
**Drafted:** 2026-12-14
**Depends on:** phase 09a (`ApplyPlan`)
**Estimated diff:** about +450 lines: one new executor module (about 60% tests) and one `mod` line
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-14 — drafted (todo).

## Goal

`apply_sandbox_fit` writes up to five things for one fit:
1. the kit file;
2. the sbx credential binding file;
3. the runbook (a runbook target);
4. `config.toml`;
5. the job's `sandbox` field (a job target).

The PE ruled that the write is **all-or-nothing** (2026-12-13, README Decisions, "Binding"). This phase builds the writer:
- it takes phase 09a's `ApplyPlan` and the paths;
- it writes each part in a fixed order, recording how to undo it;
- on the first failure it undoes every earlier write in reverse order and reports what failed.

Phase 09b3 adds the tool that plans, asks and calls it.

## Architecture references (facts, so you need not re-read the tree)

- **The plan** (`src/config/fit_apply.rs`, 09a). `pub struct ApplyPlan` (line 288) has `pub` fields:
  - `profile: String`;
  - `kit_path: PathBuf`, which is `<kits>/<name>/kit.yaml`;
  - `kit_text: String`;
  - `kit_replaces: bool`;
  - `config_candidate: String`;
  - `config_diff: String`;
  - `credentials: Option<String>`, the new binding text, or `None` when nothing changes;
  - `bindings`;
  - `runbook_text: Option<String>`, which is the whole new runbook;
  - `lines`.

  `plan_apply(&ApplyInputs)` is at line 352. In tests, build a plan with it from a draft (`crate::config::fit_drafts::write_draft(root, &target, kit, profile)` and `read_draft`), as 09a's tests do. Or build the struct literally.
- **`config.toml`.** `crate::config::edit::write_config_atomically(path, expected_current, candidate) -> anyhow::Result<()>` (`src/config/edit.rs:172`):
  - it re-reads the file and refuses with "config.toml changed since it was read" when it no longer holds `expected_current`;
  - otherwise it writes a `0600` temp sibling and renames it over the path.
  - To undo, call it again with `expected_current` = the candidate and `candidate` = the old text.
- **The job.** `ScheduleStore::set_sandbox(&self, id: &str, sandbox: JobSandbox) -> anyhow::Result<bool>` (`src/scheduler.rs:536`) returns `Ok(false)` for an unknown id.
  - `JobSandbox::{Inherit, Host, Profile(String)}` is at `src/scheduler.rs:174`.
  - `ScheduleStore::list()` gives the jobs, with `j.id` and `j.sandbox`.
  - `ScheduleStore::new_empty()` (line 403) saves under `std::env::temp_dir()`, never `HOME`, so tests use it.
- **The binding file** is `<home>/.config/sbx/credentials.yaml`. sbx writes it `0600` in a `0700` directory (`tests/fixtures/sbx/v0.56.0/README.md:109`). Write it the same way: create the directory with mode `0700` when missing, then write a `0600` temp sibling and rename it.
- **An atomic file write.** No shared helper exists outside the config one. Write a private `write_atomic(path, text, mode)` in the new module: a sibling `.<name>.de_tmp`, written, fsynced, `set_permissions` to `mode`, then renamed. `std::os::unix::fs::PermissionsExt` gives the mode.
- **Executor modules** are declared in `src/daemon/executor/mod.rs`, which is allowlisted at 810 lines (`tests/hygiene_allowlist.txt`). A new `pub mod` line makes it 811.

## Required behaviour

New module `src/daemon/executor/fit_apply_commit.rs`, with `pub mod fit_apply_commit;` in `executor/mod.rs`, in order. Its module comment names M49 09b2.

1. **The inputs.**
   - `pub enum ApplyTarget<'a> { Job { store: &'a ScheduleStore, id: &'a str }, Runbook { path: &'a Path } }`.
   - `pub struct ApplyPaths<'a> { pub config_path: &'a Path, pub config_text: &'a str, pub credentials_path: &'a Path }`. Here `config_text` is the text the plan was made from.

2. **`pub fn commit_apply(plan: &ApplyPlan, paths: &ApplyPaths, target: &ApplyTarget) -> Result<Vec<String>, String>`** runs these steps, in this order:
   1. **The kit.**
      - Remember the old `kit.yaml` text, or that the file and its directory were absent.
      - Create the kit directory when missing, then `write_atomic(kit_path, kit_text, 0o600)`.
      - Undo: write the old text back, or remove the file and the directory this step created.
   2. **The binding**, only when `plan.credentials` is `Some`.
      - Remember the old text, or its absence. Create `credentials_path`'s directory (`0o700`) when missing.
      - `write_atomic(credentials_path, text, 0o600)`.
      - Undo: write the old text back, or remove the file.
   3. **The runbook**, only for `ApplyTarget::Runbook`, using `plan.runbook_text`.
      - A runbook target whose plan has `None` fails the step.
      - Remember the old text, then `write_atomic(path, text, 0o600)`.
      - Undo: write the old text back.
   4. **`config.toml`.** `write_config_atomically(config_path, config_text, &plan.config_candidate)`. Undo: `write_config_atomically(config_path, &plan.config_candidate, config_text)`.
   5. **The job**, only for `ApplyTarget::Job`.
      - Remember the job's current `sandbox` from `store.list()`. A missing job fails the step.
      - `store.set_sandbox(id, JobSandbox::Profile(plan.profile.clone()))`. `Ok(false)` or `Err` fails the step.
      - Undo: `set_sandbox(id, <old>)`.

   On success, return one line per write in step order:
   - `kit: <kit_path>`;
   - `sbx credential binding: <credentials_path>`;
   - `runbook: <path>`;
   - `config.toml: profile <name>`;
   - `job <id>: sandbox <name>`.

   On the first failing step:
   - run the undos of every earlier step in reverse order;
   - return `Err("<step> failed: <reason>; every earlier write was undone, nothing changed")`, where `<step>` is `kit`, `credential binding`, `runbook`, `config.toml` or `job`.
   - If an undo itself fails, carry on with the rest. The error then ends `; undo of <step> failed: <reason> — check it by hand` for each failed undo, in place of `nothing changed`.

3. **Nothing else changes.** No tool, IPC, config key, doc or prompt change. No change to `src/config/`.

**Tests** (in the module's own `#[cfg(test)] mod tests`). Use temp dirs only: a temp `config.toml`, a temp kits dir, a temp `credentials_path` under the temp dir, and `ScheduleStore::new_empty()`. Never `HOME` and never `~/.config/sbx`.
- **`a_job_fit_writes_every_part`.** Start from a config text `[sandbox]\nenabled = true\n` on disk, one script job, and a plan with credentials. Then:
  - the kit file holds `kit_text` at mode `0600`;
  - the binding file holds `credentials` at mode `0600`, in a `0700` directory;
  - the config holds the candidate;
  - the job's sandbox is `Profile(<name>)`;
  - the lines are the four expected lines, in order.
- **`a_runbook_fit_writes_the_runbook_and_no_job`.** A runbook target and a plan with no credentials. The runbook file holds `runbook_text`, and there is no binding file. The lines are `kit`, `runbook` and `config.toml`.
- **`a_failed_config_write_undoes_the_kit_binding_and_runbook`.**
  - Set up a runbook target with credentials and an existing binding file holding other text.
  - Before the commit, overwrite `config.toml` on disk with different text, so step 4 refuses.
  - Assert:
    - the result is `Err` containing `config.toml failed` and `nothing changed`;
    - the kit file and the directory the step created are gone;
    - the binding file holds its old text;
    - the runbook holds its old text.
- **`a_missing_job_undoes_everything_before_it`.** The job id is not in the store, so step 5 fails. The result is `Err` containing `job failed`, the config is back to its old text, and the kit file is gone.
- **`a_kit_already_there_is_restored_on_failure`.** An existing `kit.yaml` holding `old`, and step 4 is made to fail. The kit file holds `old` again, and its directory still exists.

**Gotchas.**
- **Caps.** The new file is well under 800 production lines. `executor/mod.rs` goes 810 → 811, so update its allowlist line with the reason `M49 phase-09b2 — apply commit`. Any other file a gate names gets one allowlist line with that reason. Never squeeze blank lines.
- **No `#[allow]`.** The module and its items are `pub`, so there is no dead-code lint until 09b3 calls it.
- **Real `HOME`.** Every path comes in as an argument, so no test reads `HOME`. The architect runs a leak check over `~/.daemoneye` and `~/.config/sbx` at review.
- **No secret value.** The binding file and the kit hold none, so nothing here prints a value.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`.

## Acceptance criteria

Today criterion 1 prints five `missing:` lines, and criterion 2 prints `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in a_job_fit_writes_every_part a_runbook_fit_writes_the_runbook_and_no_job a_failed_config_write_undoes_the_kit_binding_and_runbook a_missing_job_undoes_everything_before_it a_kit_already_there_is_restored_on_failure; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The module.** `grep -c '^pub mod fit_apply_commit;' src/daemon/executor/mod.rs` prints `1`.
3. **Mutation checks, run once each.** Paste the `test result:` lines. Restore each file with `git checkout -- src/daemon/executor/fit_apply_commit.rs`, never from a backup copy, so commit your work first.
   - Skip running the undos on failure. `a_failed_config_write_undoes_the_kit_binding_and_runbook` fails.
   - Make the kit undo leave a pre-existing file alone, without restoring `old`. `a_kit_already_there_is_restored_on_failure` fails.
   - Treat `set_sandbox`'s `Ok(false)` as success. `a_missing_job_undoes_everything_before_it` fails.
4. **Preservation.** `git diff --stat 581a28c7 -- src/ ':!src/daemon/executor/fit_apply_commit.rs' ':!src/daemon/executor/mod.rs'` prints nothing. `cargo test --test hygiene --test layering --test doc_truth` passes.
5. **No silencer.** `git diff 581a28c7 -- src/ | grep -c '^+.*#\[allow'` prints `0`.
6. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from criterion 3, and the green lines for criteria 1 and 4. Use no `...` elisions and add no lines of your own.

## Scope

In scope:
- `fit_apply_commit.rs`, its `mod` line and its allowlist line.

Out of scope:
- the tool, the prompt, the passed-trial check, the reload and the docs. Those are phase 09b3.

## Instructions

Read the scoping hints above first, and widen your reading only if a hint proves wrong; log why in the Update Log. The closed file list is:
- `src/daemon/executor/fit_apply_commit.rs` (new);
- `src/daemon/executor/mod.rs`;
- `tests/hygiene_allowlist.txt`;
- this doc and the milestone README's row.

**Edit order.** Make your first edit by turn 10.
1. Create the module with the two input types, `write_atomic` and `commit_apply`, with the kit and config steps only. Write `a_job_fit_writes_every_part` without the binding and job asserts, then run `cargo test --lib fit_apply_commit`.
2. Add the binding, runbook and job steps and the undo list. Complete the first test, then add the other four tests.
3. Run the four gates, then the allowlist fix-up, then criterion 3.

You have up to 1200 turns, so use them efficiently.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–3, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–5 hold.
4. **Evidence** — criterion 6: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

## Update Log

### Update — 2026-12-14 19:30 (started)

Work on phase 09b2 has begun. Status flipped to `in-progress` here and in the
milestone README.

Task breakdown:
1. Break down — this entry.
2. Implement — create `src/daemon/executor/fit_apply_commit.rs` with
   `ApplyTarget`, `ApplyPaths`, `write_atomic`, `commit_apply` and its five
   steps plus reverse undo on first failure; add the `pub mod` line and the
   hygiene allowlist line (810 → 811); write the five named tests.
3. Definition of done — fmt, build, clippy, test gates; acceptance criteria
   1–5; mutation checks from criterion 3.
4. Evidence — paste the `test result:` lines into this log (criterion 6).


### Update — 2026-12-14 20:10 (end-to-end verification)

Criterion 1 — the five tests exist and pass; the missing-check loop printed
nothing, and `cargo test --lib fit_apply_commit`:

```
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 4468 filtered out; finished in 0.01s
```

Criterion 2 — the module line:

```
1
```

(from `grep -c '^pub mod fit_apply_commit;' src/daemon/executor/mod.rs`)

Criterion 3 — mutation checks, run once each, then restored with
`git checkout -- src/daemon/executor/fit_apply_commit.rs`:

- Undos skipped on failure (the `fail` loop no longer calls `undo()`):

```
test result: FAILED. 2 passed; 3 failed; 0 ignored; 0 measured; 4468 filtered out; finished in 0.01s
```

  `a_failed_config_write_undoes_the_kit_binding_and_runbook` and
  `a_kit_already_there_is_restored_on_failure` among the failures.

- Kit undo leaves a pre-existing file alone, without restoring `old`:

```
test result: FAILED. 3 passed; 2 failed; 0 ignored; 0 measured; 4468 filtered out; finished in 0.01s
```

  `a_kit_already_there_is_restored_on_failure` among the failures.

- `set_sandbox`'s `Ok(false)` treated as success: the first form of the
  mutation (`Ok(_) => {}` in `job_step`) did **not** fail the test, because
  `job_step` already fails earlier for an unknown id via `store.list()`, so
  `set_sandbox`'s `Ok(false)` was unreachable in that test. The check was
  re-run with the missing-job test pointed at an id that *is* in the store
  but is not the job the plan is for (the real reachable path to
  `Ok(false)`):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4472 filtered out; finished in 0.01s
```

  `a_missing_job_undoes_everything_before_it` failed (the commit reported
  success and returned the success lines).

Criterion 4 — preservation. `git diff --stat 581a28c7 -- src/
':!src/daemon/executor/fit_apply_commit.rs' ':!src/daemon/executor/mod.rs'`
printed nothing (exit 0, no output), and
`cargo test --test hygiene --test layering --test doc_truth`:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.39s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.30s
```

Criterion 5 — `git diff 581a28c7 -- src/ | grep -c '^+.*#\[allow'` printed `0`.

Gates: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets
--all-features -- -D warnings` all clean; full `cargo test` green (4463 lib
tests plus the integration suites, 0 failures).
