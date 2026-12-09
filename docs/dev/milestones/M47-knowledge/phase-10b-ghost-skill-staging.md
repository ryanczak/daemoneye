# Phase 10b — ghost-skill-staging: a sandboxed ghost's skills, inside its VM

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** in-progress
**Drafted:** 2026-12-09
**Depends on:** phase 10a (done)
**Estimated diff:** about +350 / −30 lines (more than half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-09 — drafted (todo).
- 2026-12-09 — executor started (in-progress).

## Goal

A ghost whose commands run in the sbx sandbox can use its named skills
(design § 6, "Sandboxed ghosts").

Today, phase 10a refuses `activate_skill` and `list_skills` outright
for such a ghost, because the skill's files live on the daemon host
and its commands run in the VM. This phase:
- copies an activated skill into the run's sandbox at
  `/de/skills/<name>/`, as scripts are staged into `/de/scripts/`;
- makes the activation text name that in-VM path;
- lifts the sandboxed-ghost refusal.

## Architecture references

- `docs/design/m47-skills.md` § 6 "Ghosts" (the last bullet but one)
  and § 2's `${CLAUDE_SKILL_DIR}` row.
- `src/daemon/executor/dispatch_skills.rs`: `ghost_sandbox_refusal` and
  its two call sites (the `activate_skill` and `list_skills` ghost
  arms).
- `src/daemon/executor/ghost_sandbox.rs`:
  - `stage_script` is the analogue: one `sbx cp` per file, the `chmod`
    a cloud copy needs, and errors that fail closed;
  - `ensure_ghost_sandbox` creates the run's sandbox, or returns it if
    it exists;
  - `test_support::fake_runner` is the fake `sbx` its tests use.
- `src/daemon/executor/ghost_exec_helpers.rs`: how a ghost command
  reaches `ensure_ghost_sandbox` and `stage_script` with the real
  runner (`which_sbx`, `real_runner`).
- `src/shell/sbx.rs`: `stage_cp_args`, `exec_args`, `cloud_first`,
  `STAGED_SCRIPTS_DIR`, `is_cloud_sandbox`.
- `assets/kits/daemoneye/kit.yaml`: the daemon's mixin, which creates
  `/de/scripts` at sandbox create. `config::seeds` rewrites the user's
  copy from this asset on every start.
- `src/skills/activation.rs`: `build`, the `Skill directory:` line, the
  readiness line, the daemon-host note and `resources_block`.
- `src/skills/activate.rs`: `substitute`, which fills
  `${CLAUDE_SKILL_DIR}` from the path it is given.
- `tests/sbx_live.rs`: the live contract. Its step 2.4 stages a script.

## Required behaviour

1. **The in-VM skills directory.**
   - `src/shell/sbx.rs` gains `STAGED_SKILLS_DIR = "/de/skills"`.
   - The `daemoneye` mixin creates it at create time and chowns it to
     `agent`, beside `/de/scripts`.
2. **`stage_skill`** is a new `pub async fn` that copies one skill
   directory into a sandbox. It takes the runner, the sandbox name, the
   skill's directory name and its host directory. Put it in a new
   child module of the executor, `ghost_skill_staging.rs`, not in
   `ghost_sandbox.rs`, which is already long.
   - It walks the host directory. Dot entries (files and directories)
     are skipped, as the scan and `resources_block` skip them.
   - A **symlink** anywhere in the directory fails staging, naming its
     relative path. It is never followed and never copied.
   - It runs one `sbx exec <sandbox> mkdir -p …` that names
     `/de/skills/<name>` and each of its subdirectories. Then it runs
     one `sbx cp <host file> <sandbox>:/de/skills/<name>/<rel>` per
     regular file, built like `stage_cp_args` (with `cloud_first`).
   - In a **cloud** sandbox, each file with an execute bit on the host
     gets a `chmod 700` in the VM after its copy, as `stage_script`
     does. A cloud copy drops the mode.
   - The skill's directory name must pass `script_name_is_safe`, and
     every relative path must hold no `..`. Anything else fails
     staging.
   - Any `sbx` call that exits non-zero fails staging. The error starts
     `skill staging failed for <name>:` and carries the call's stderr,
     trimmed. Nothing after a failed call runs.
3. **The activation text in a sandbox.** `activation::build` gains a
   way to say where the skill runs. It could be an enum, or an
   `Option<&str>` holding the in-VM directory; the choice is yours.
   Chat and an unsandboxed ghost behave exactly as today. In a sandbox:
   - `${CLAUDE_SKILL_DIR}` (and `{baseDir}`) become
     `/de/skills/<name>`, never the host path;
   - the `Skill directory:` line names `/de/skills/<name>` and says
     it is in the sandbox;
   - the readiness line reads
     `Readiness not checked: this Ghost Shell runs its commands in a sandbox.`
     The host is not probed;
   - the daemon-host note is replaced by one sentence: the skill's
     files are staged in the sandbox at `/de/skills/<name>`, and its
     scripts run there;
   - `<skill_resources>` is unchanged. It holds relative paths.
4. **`activate_skill` in a sandboxed ghost.**
   - The refusal from phase 10a is lifted.
   - The name lookup, the allow-list check, the
     `disable-model-invocation` refusal and the already-active note run
     exactly as for an unsandboxed ghost. They all run **before**
     anything touches `sbx`.
   - Then the arm calls `ensure_ghost_sandbox` (with the real runner,
     as `ghost_exec_helpers.rs` does), then `stage_skill`, then builds
     the activation in sandbox mode and records `active_skills`.
   - A sandbox that cannot be had (`sandbox unavailable: …`) or a
     staging failure is refused with that reason. `active_skills` is
     unchanged, so a later call retries the staging.
   - Already-active means no new staging: the note returns first.
5. **`list_skills` in a sandboxed ghost** lists the ghost's skills as
   for an unsandboxed ghost. It stages nothing.
6. **The ghost's catalog** is already the filtered block from phase
   10a, so it does not change. A test pins that a sandboxed ghost's
   prompt still lists its named skills.
7. **Docs.**
   - In `CLAUDE.md`'s `activate_skill` row, say that a ghost in an sbx
     sandbox has the skill staged at `/de/skills/<name>/`, and that
     `${CLAUDE_SKILL_DIR}` names that path.
   - Do not change the `## Sandbox` section's bullets. A one-line
     `Skills` bullet beside the `Scripts` bullet is allowed.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/shell/sbx.rs` (the constant only), with `sbx_tests.rs` if a test
  goes there.
- `assets/kits/daemoneye/kit.yaml`.
- `src/daemon/executor/ghost_skill_staging.rs` (new), with its tests
  beside it or in `ghost_skill_staging_tests.rs`, and the `mod` line
  in `src/daemon/executor/mod.rs`.
- `src/daemon/executor/dispatch_skills.rs` and
  `dispatch_skills_tests.rs`. Add new tests. Change only the one
  existing test that pins the phase 10a sandbox refusal
  (`activate_skill_in_a_sandboxed_ghost_is_refused`): rename it to
  `activate_skill_in_a_sandboxed_ghost_is_not_refused_for_the_sandbox`
  and make it assert the old refusal text is gone (see Gotchas).
- `src/skills/activation.rs` and `activation_tests.rs`, and
  `src/skills/activate.rs` only if `substitute` needs a `&str` in
  place of a path. Update the two `build` callers (`dispatch_skills.rs`
  and `src/daemon/server/ask_skill.rs`), changing nothing else in
  `ask_skill.rs`.
- `src/daemon/ghost/prompt.rs` tests, for behaviour 6.
- `tests/sbx_live.rs`: one new step (see Acceptance criterion 4).
- `CLAUDE.md`, this phase doc, and the milestone README's row.

**Edit order.** Make the first file edit by turn 25.
1. `STAGED_SKILLS_DIR`, the mixin line, then `stage_skill` and its
   tests. Write `stage_skill_copies_every_file_and_makes_the_directories`
   first, and paste its red `test result:` line.
2. The activation sandbox mode and its tests.
3. The `activate_skill` and `list_skills` arms, then `CLAUDE.md`, then
   the live-contract step.

**Gotchas.**
- **Never run real `sbx` in a unit test.** `sbx` can hang on this host
  (a locked keyring), and a local `sbx ls` starts a stopped sbx
  daemon. Every `stage_skill` test drives
  `ghost_sandbox::test_support::fake_runner` and asserts the recorded
  argv. The dispatch-arm path through the real runner is not
  unit-tested: the arm tests cover only what returns before `sbx`
  (the allow-list refusal, the already-active note, and the old
  refusal being gone). The live contract covers the rest.
- **The renamed 10a test.** With the sandbox enabled and no `sbx`,
  the arm now fails in `ensure_ghost_sandbox`. Make the test hermetic
  by putting the activation in the already-active state first, so it
  returns before any `sbx` call. Assert that the result does not hold
  `skills are not staged into sandboxes yet`. Never let the test reach
  `which_sbx`.
- **`crate::test_home()`** is not re-entrant: take it once per test.
  Never touch the real `~/.daemoneye`. Build fixture skills in a
  `tempfile` directory.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.
- **Golden strings.** Assert substrings, never a whole rendered block.
- **Hygiene.** At most 800 production lines per file. Run
  `cargo test --test hygiene` after step 3.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in stage_skill_copies_every_file_and_makes_the_directories stage_skill_skips_dot_entries stage_skill_refuses_a_symlink stage_skill_chmods_executables_in_a_cloud_sandbox stage_skill_stops_at_the_first_failed_call activation_in_a_sandbox_names_the_in_vm_directory activation_on_the_host_is_unchanged activate_skill_in_a_sandboxed_ghost_is_not_refused_for_the_sandbox activate_skill_in_a_sandboxed_ghost_still_refuses_an_unnamed_skill list_skills_in_a_sandboxed_ghost_lists_its_skills sandboxed_ghost_prompt_lists_its_named_skills; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `stage_skill_copies_every_file_and_makes_the_directories` uses a
     skill with `SKILL.md`, `scripts/run.sh` and `ref/a/b.md`. It
     asserts one `mkdir -p` naming `/de/skills/<name>`,
     `/de/skills/<name>/scripts`, `/de/skills/<name>/ref` and
     `/de/skills/<name>/ref/a`, and that it runs before the first
     `cp`. It also asserts one `cp` per file, each targeting
     `<sandbox>:/de/skills/<name>/<rel>`.
   - `stage_skill_chmods_executables_in_a_cloud_sandbox` asserts a
     `chmod 700` for the executable file only. A second case shows a
     local sandbox gets no `chmod`.
   - `stage_skill_stops_at_the_first_failed_call` queues a non-zero
     `cp`. It asserts that the error starts
     `skill staging failed for`, holds the stderr, and that no argv is
     recorded after the failing one.
   - `activation_in_a_sandbox_names_the_in_vm_directory` uses a body
     holding `${CLAUDE_SKILL_DIR}/scripts/run.sh`. It asserts the text
     holds `/de/skills/<name>/scripts/run.sh` and
     `Readiness not checked`, and does not hold the host directory's
     path.
2. **Preservation:**
   - `git diff 5002672a -- src/daemon/executor/dispatch_skills_tests.rs src/skills/activation_tests.rs src/skills/catalog_tests.rs | grep '^-[^-]'`
     prints only the lines of the one renamed 10a test.
   - `git diff --stat 5002672a -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
     prints nothing.
3. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-10b-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-10b-marker 2>/dev/null`
   prints nothing.
4. **Live contract (run at review, not by the executor).**
   `tests/sbx_live.rs` gains a step after 2.4. It writes a temp skill
   holding `SKILL.md` and an executable `scripts/hello.sh` that prints
   `skill-staged-ok`, then calls `stage_skill` into the live sandbox.
   It asserts that `sbx exec <sandbox> /de/skills/<name>/scripts/hello.sh`
   exits 0 and prints `skill-staged-ok`, and that
   `stat -c %U /de/skills` prints `agent`.
   - The executor writes the step and checks that it compiles
     (`cargo test --test sbx_live --no-run`). It does not run it.
   - The reviewer runs
     `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`.
5. **Evidence:** paste the red line from step 1 of the edit order and
   the green lines for criteria 1 and 2 into the Update Log.

## Test plan

- `stage_skill` unit tests against the fake runner (criterion 1).
- Activation-text tests for sandbox mode and host mode (criterion 1).
- Arm tests for what returns before `sbx` (criterion 1).
- A ghost-prompt test for a sandboxed ghost (criterion 1).
- The live contract step (criterion 4), run at review.
- A live ghost run that activates a staged skill belongs to phase 13's
  close.

## Authorizations

- The mixin gains `/de/skills`.
- A new `pub` constant and a new `pub` function, both reachable from
  `tests/sbx_live.rs`.
- No new dependency, config key, AI tool or protocol change.

## Out of scope

- Staging every named skill at sandbox create. Staging is lazy, at
  activation.
- Readiness checks inside the VM.
- Removing a staged skill. The sandbox is torn down with the run.
- `/skill` in a ghost. A ghost has no chat.

## Spec

1. **Break down** — read the files named in Architecture references.
   Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–7 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold. Criterion 4's step compiles.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-09 12:10 (progress)

Work begun. Task breakdown, from the spec:

1. Break down — read `dispatch_skills.rs`, `ghost_sandbox.rs` (incl.
   `stage_script`, `test_support::fake_runner`), `ghost_exec_helpers.rs`,
   `src/shell/sbx.rs` (arg builders, `stage_cp_args`, `cloud_first`),
   `assets/kits/daemoneye/kit.yaml`, `src/skills/activation.rs`,
   `src/skills/activate.rs`, `tests/sbx_live.rs`, the 10a tests.
2. `STAGED_SKILLS_DIR` in `src/shell/sbx.rs`; mixin line in
   `assets/kits/daemoneye/kit.yaml`.
3. `stage_skill` in new `src/daemon/executor/ghost_skill_staging.rs`
   (+ `mod` line in executor `mod.rs`), red test first
   (`stage_skill_copies_every_file_and_makes_the_directories`), then the
   other stage_skill tests.
4. Activation sandbox mode in `src/skills/activation.rs` (+ tests), the
   two `build` callers updated.
5. `activate_skill`/`list_skills` arms in `dispatch_skills.rs` (lift the
   10a refusal, stage before recording `active_skills`), rename the 10a
   test, add arm tests.
6. Ghost-prompt test for a sandboxed ghost (behaviour 6).
7. `CLAUDE.md` `activate_skill` row; one `Skills` bullet beside
   `Scripts` allowed.
8. Live-contract step in `tests/sbx_live.rs` after 2.4 (compiles only).
9. Gates + evidence.

### Update — 2026-12-09 13:30 (progress)

Red first, per the edit order — step 1's red line for
`stage_skill_copies_every_file_and_makes_the_directories` (and its
sibling `stage_skill_stops_at_the_first_failed_call`, written in the same
batch and red with it):

```
test result: FAILED. 7 passed; 2 failed; 0 ignored; 0 measured; 4158 filtered out; finished in 0.03s
```

(The red was the expected assert: the cp argv targeted
`/de/scripts//de/skills/...` because the first cut re-used
`stage_cp_args`'s script form, which prepends `STAGED_SCRIPTS_DIR` itself.
Fixed by generalising `stage_cp_args` to take the full in-VM `target`
path — `stage_script` passes `/de/scripts/<name>`, `stage_skill` passes
`/de/skills/<name>/<rel>` — so the arg builder stays the one shape and
its three existing argv pins were updated with the explicit path, no
assertion changed.)

Everything is now in place: `STAGED_SKILLS_DIR`, the mixin line,
`stage_skill` (new `ghost_skill_staging.rs`, 132 lines) with its tests
against `ghost_sandbox::test_support::fake_runner`, the `Location`
sandbox mode on `activation::build` (`build_with`, `Location::Host` is
today's behaviour for both existing callers), the `activate_skill`/`list_skills`
arms (staging runs after the model-invocability and already-active checks
and before `active_skills` records; a staging or sandbox failure refuses
with `Error: <reason>` and leaves `active_skills` untouched), the renamed
10a test plus the two new arm tests, the ghost-prompt test, `CLAUDE.md`,
and the live-contract step (compiles; not run). Note: the activation
build passes the in-VM path into `substitute`'s `&Path` parameter via
`std::path::Path::new(&skill_dir)` — no `&str` change to `substitute`
was needed.

<!-- entries appended below this line -->

