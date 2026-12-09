# Phase 07b — skills-writers: `install_skill`, `update_skill`, `remove_skill`

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-08
**Depends on:** phase 07a (done)
**Estimated diff:** about +700 / −20 lines (more than half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-08 — drafted (todo).
- 2026-12-08 20:00 — started (in-progress).
- 2026-12-08 — hard_fail (NoProgressStall, 100 consecutive read-only turns at turn 396) with the work nearly complete; architect takeover → done.

## Goal

The model can install, update and remove skills for the user from chat.
The user approves every change in an always-asked panel, so the agent
configures itself and the user never edits files.

- Three tools join the deferred group `skills`: `install_skill`,
  `update_skill` and `remove_skill`.
- Each one runs the same install pipeline `daemoneye skill install /
  update / remove` runs (`src/skills/install.rs`,
  `src/skills/install/update.rs`). A refusal comes back with no prompt.
  Otherwise the user sees the plan and `SKILL.md` in the file-edit
  panel with `always_asked` (never session-approved), and the change is
  made only on approval.

## Architecture references

- `docs/design/m47-skills.md`:
  - § 4: the pipeline (fetch, discover, validate, audit, plan, approve,
    commit). A refusal in step 5 is "returned with no prompt". Step 6
    is "the always-asked file-edit panel (never session-approved),
    showing the plan and `SKILL.md`". Update re-runs the pipeline from
    the lock's source; remove is always asked.
  - § 8: `install_skill(source, name?)`, `update_skill(name, ref?,
    force?)`, `remove_skill(name)`. They are approval-gated
    (`APPROVAL_GATED_TOOLS`) and refused to ghosts.
- `CLAUDE.md` § "Adding a new AI tool (checklist)". Follow every step,
  including step 10 (`APPROVAL_GATED_TOOLS` and the README `**⚠**`).
  `tests/doc_truth.rs` enforces the docs.
- **The CLI flows to mirror:** `run_install`, `run_update`,
  `run_remove` and `read_selected_skill_md` in
  `src/cli/commands/skill.rs`. The tools run the same library calls
  (`prepare_install` / `commit_install`, `prepare_update` /
  `commit_update`, `remove`) and print the same success lines.
- **The panel to copy:** `write_kit` and `delete_kit` in
  `src/daemon/executor/knowledge/kit_writes.rs`. They show the ghost
  refusal, the checks before the prompt, `Response::EditFilePrompt`
  with `always_asked: true`, `await_edit_file_response`, and the
  `log_event` after a write. Their tests, in `kit_writes_tests.rs`,
  show how a fake client answers the panel.
- **The group's arm:** `dispatch_skill_call` in
  `src/daemon/executor/dispatch_skills.rs`, phase 07a's `list_skills`,
  with its disabled and ghost refusals. Its tests are in
  `dispatch_skills_tests.rs`.
- **Blocking work:** `with_keepalive_client` in
  `src/daemon/executor/client.rs`; `dispatch_mcp.rs` shows how it is
  used.

## Required behaviour

1. **Three `SkillCall` variants.**
   - `Install { source, name: Option }`.
   - `Update { name, r#ref: Option, force: bool }`. `force` defaults to
     false when omitted.
   - `Remove { name }`.
   - Each one has its `ToolDef` in the `skills` group with
     `Category::Write` and an entry in `APPROVAL_GATED_TOOLS`. Wire each
     through every arm the 07a `List` variant goes through.
   - The descriptions say:
     - what each tool does;
     - that the user is always asked and sees the plan and the audit;
     - which sources `install_skill` takes (the same ones as
       `daemoneye skill install --help`: a local directory, a
       `.zip` / `.skill` / `.tar.gz` / `.tgz` file, an https archive
       or `SKILL.md` URL, `owner/repo[/path…][@ref]`, a git URL);
     - that a source holding several skills needs `name`.

2. **The shared prologue.** All three tools refuse before any other
   work, with no prompt:
   - when `[skills] enabled = false`, with `list_skills`' wording;
   - for a ghost: "cannot install / update / remove skills in a Ghost
     Shell (requires user approval)", as `write_kit` words it.

3. **`install_skill`.**
   - Run `prepare_install` **off the async runtime**: inside
     `tokio::task::spawn_blocking`, wrapped in `with_keepalive_client`
     so the chat stays alive during a slow clone or download. Resolve
     `skills_dir()` and `skills_quarantine_dir()` on the async side and
     pass them in.
   - A `Refusal` is returned as the result with no prompt. That covers
     a validation `Error`, a `dangerous` audit finding, an installed
     name, several skills with no `name`, a bad source, and so on.
   - Otherwise send `EditFilePrompt` with:
     - `operation: "create"`;
     - `path`: the skill's target directory, `skills/<name>/`;
     - `new_content`: the rendered plan (`Prepared::render_plan`, which
       carries the audit lines) followed by the selected `SKILL.md`,
       masked;
     - `always_asked: true`.
   - On approval, run `commit_install` inside `spawn_blocking`. The
     result is:
     - the CLI's success line,
       `installed <name> (<n> files) from <spec>[ at <commit> | (sha256 …)]`;
     - the audit warnings, if any;
     - a line saying to load it with `activate_skill`.
   - On denial, or a typed redirect, the `Prepared` is dropped. Nothing
     is installed, and the quarantine directory is empty again.

4. **`update_skill`.**
   - Run `prepare_update(name, ref, force, …)` the same way,
     off-runtime.
   - A `Refusal` is the result, with no prompt. That covers an
     untracked or authored skill, a `modified` skill without `force`,
     a renamed skill, a fetch failure, and so on.
   - `UpdateOutcome::UpToDate` is the result `<name> is up to date
     (<current>)`, with no prompt.
   - `UpdateOutcome::Prepared` sends `EditFilePrompt` with:
     - `operation: "edit"`;
     - `existing_content`: the installed `skills/<name>/SKILL.md`;
     - `new_content`: `PreparedUpdate::render()` followed by the new
       `SKILL.md`, both masked;
     - `always_asked: true`.
   - On approval, run `commit_update` off-runtime. The result is the
     CLI's line, `updated <name>: <old> → <new>`, or one of its two
     same-identity forms.

5. **`remove_skill`.**
   - Before the prompt, refuse what `install::remove` would refuse:
     - a bad name (`check_remove_name`);
     - a name with neither a directory nor a lock entry.
   - Factor that check into one `pub fn` in `src/skills/install.rs`.
     `remove` calls it too, so the two cannot drift. `install.rs` is
     near the 800-line production cap; keep the change small.
   - Then send `EditFilePrompt` with:
     - `operation: "delete"`;
     - `path`: `<skills_dir>/<name>/ (the whole skill directory)`;
     - `existing_content`: the masked `SKILL.md`, or, when the directory
       is already gone, a line saying only the lock entry is removed;
     - `always_asked: true`.
   - On approval, run `remove` off-runtime. The result is
     `removed <name>`, plus `remove`'s note when it returns one.

6. **Events.** Log one event after each committed change:
   - the events are `skill_install`, `skill_update` and `skill_remove`;
   - each carries `session` and `skill`, and install and update also
     carry the source spec;
   - never log content, and never log an event on a refusal or a
     denial;
   - call `log_event` on the async side, never inside `spawn_blocking`
     (see Gotchas).

7. **Docs that the gates enforce.**
   - `CLAUDE.md`: three rows (`Loaded` = **skills**) and the count line,
     58 tools = 32 core + 26 deferred.
   - `README.md`: the three tools in the `skills` Deferred row, each
     marked `**⚠**`, and the prose numbers.
   - `assets/prompts/sre.toml`: the `skills` bullet names the writers
     and says the user is always asked.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`
- `src/ai/tools/defs.rs`, `src/ai/tools/dispatch.rs`,
  `src/ai/tools/dispatch_tests.rs`
- `src/daemon/executor/route.rs`,
  `src/daemon/executor/dispatch_skills.rs`
- `src/daemon/executor/dispatch_skills_write.rs` (new, a child module
  of `src/daemon/executor/mod.rs`; add its `mod` line there) and
  `dispatch_skills_write_tests.rs` (new)
- `src/daemon/executor/mod.rs`: the `mod` line only
- `src/skills/install.rs`: the removability check, behaviour 5
- `CLAUDE.md`, `README.md`, `assets/prompts/sre.toml`
- This phase doc and the milestone README's row

**Edit order.** Make the first file edit by turn 25.
1. `remove_skill` end to end: the variant, the `ToolDef`, every arm,
   the new module and its tests. It is the smallest writer and needs no
   `spawn_blocking` for its check.
   - Write `remove_skill_refuses_an_unknown_name_with_no_prompt` first
     and paste its red `test result:` line.
2. `install_skill`, then `update_skill`.
3. The docs (behaviour 7). Then run `cargo test --test doc_truth`.

**Gotchas.**
- **`prepare_install` and `prepare_update` must run in
  `spawn_blocking`.**
  - The download path builds its own current-thread tokio runtime
    (`src/skills/install/download.rs`). Calling it on a runtime thread
    panics with "Cannot start a runtime from within a runtime".
  - A git source runs `git` subprocesses, which block.
  - `Prepared` / `PreparedUpdate` move into and out of the closure. If
    the compiler says one is not `Send`, report it in the Update Log
    and stop. Do not work around it.
- **`log_event` panics on a blocking-pool thread under `cfg(test)`.** It
  checks the thread-local `HOLDS_HOME_GUARD`, which only the test's own
  thread holds. Log on the async side after the blocking call returns.
  `HOME` itself is process-wide, so a blocking thread sees the test's
  temp `HOME`.
- **Tests are hermetic.**
  - No network. Install from a local directory under the test's temp
    dir.
  - An update re-reads a local-directory source, too
    (`LockSourceKind::Local`). Edit the source directory's `SKILL.md`
    between the install and the update.
  - `crate::test_home()` is **not re-entrant**: take it once per test.
    Never touch the real `~/.daemoneye`.
- **Answering the panel in a test.** The fake client's reader holds one
  `Request::EditFileResponse` line (`approved: true` or `false`) with
  the call's id, as `kit_writes_tests.rs` does. A refusal test asserts
  that no `EditFilePrompt` frame was sent.
- **No `_` fallback.** A new `SkillCall` variant must be handled in
  every exhaustive `match`, and `let SkillCall::List {} = call;` in
  `dispatch_skill_call` becomes a `match`. Add no `_` fallback.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text, not with `patch_lines`.

## Acceptance criteria

1. `cargo test --lib -- skill` passes, and this loop prints nothing:
   `for t in install_skill_installs_from_a_local_directory_after_approval install_skill_denied_installs_nothing_and_empties_the_quarantine install_skill_refuses_a_dangerous_skill_with_no_prompt install_skill_refuses_an_installed_name_with_no_prompt update_skill_up_to_date_sends_no_prompt update_skill_replaces_the_skill_after_approval update_skill_refuses_a_modified_skill_without_force_with_no_prompt remove_skill_removes_after_approval remove_skill_refuses_an_unknown_name_with_no_prompt skill_writers_refuse_a_ghost skill_writers_refuse_when_disabled; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - The approval tests assert that the `EditFilePrompt` frame has
     `always_asked: true` and the expected `operation`. Its content
     must contain:
     - the source spec;
     - the audit's warning line, for a skill seeded with one (a
       `sudo` line is enough);
     - a line from the source's `SKILL.md` body.
   - On disk, the skill is present (install), shows the new body
     (update), or is gone along with its lock entry (remove).
   - Every refusal test asserts that no `EditFilePrompt` frame was
     sent and that `skills/` is unchanged.
2. `cargo test --test doc_truth` passes.
   `grep -c '"install_skill"\|"update_skill"\|"remove_skill"' src/ai/tools/defs.rs`
   counts each name at least twice: once in its `ToolDef` and once in
   `APPROVAL_GATED_TOOLS`.
3. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing. The existing `install_tests.rs` remove tests pass
   unchanged.
4. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-07b-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-07b-marker 2>/dev/null`
   prints nothing.
5. **End to end (CLI preservation).** From one `bash -c`, with
   `H=$(mktemp -d)`, write one skill directory under a scratch source
   dir, then run each of these with `HOME=$H ./target/debug/daemoneye skill`:
   - `install <dir> --yes` prints `installed …`;
   - `update <name> --yes` prints `… is up to date …`;
   - `remove <name> --yes` prints `removed <name>`.

   Clean up with `python3 -c 'import shutil,sys; shutil.rmtree(sys.argv[1])' "$H"`.
   Paste the output.
6. **Evidence:** paste the red `test result:` line from step 1 of the
   edit order, and the green lines for criteria 1 and 2, into the
   Update Log.

## Test plan

- The three executor arms are tested through a fake `StreamClient`
  that answers the panel (criterion 1).
- The doc gates are covered by criterion 2.
- The CLI flows are preserved, covered by criterion 5.
- A live chat check of the panel belongs to phase 13's close.

## Authorizations

- No new dependency, config key or IPC change. `EditFilePrompt` is
  reused as it is.
- `CLAUDE.md`, `README.md` and `sre.toml` are edited only as the tool
  checklist requires.

## Out of scope

- `write_skill` (phase 08).
- `/skills` and `/skill` slash commands (phase 09).
- Ghost access to skills (phase 10).
- Changing the CLI's install, update or remove behaviour.
- The 03b nits held for phase 11.

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–7 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–5 hold.
4. **Evidence** — criterion 6: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 20:00 (started)

**Task list:**
1. Break down — read `kit_writes.rs`, `dispatch_skills.rs`, `install.rs`, `route.rs`, `defs.rs`, `dispatch.rs`, `pending.rs`.
2. `remove_skill` end to end (variant, ToolDef, arms, module, tests; red-first test).
3. `install_skill` (spawn_blocking prepare, panel, commit).
4. `update_skill` (same shape, UpToDate short-circuit).
5. Docs: `CLAUDE.md`, `README.md`, `sre.toml`; `doc_truth` gate.
6. Gates + evidence: fmt/build/clippy/test, criteria 1–5, E2E CLI check, real-HOME check, commit.

### Update — 2026-12-08 (takeover)

The run hard-failed with `NoProgressStall` (100 consecutive read-only
turns, 396 turns in all). By then the tree held nearly all of the
phase: it built, `cargo test --lib -- skill` passed (271), and fmt,
clippy and `doc_truth` were clean. The architect took it over:

- **Added** `install_skill_installs_from_a_local_directory_after_approval`,
  the one named test that was missing. It asserts:
  - `always_asked`, and `operation: "create"`;
  - the panel shows the source spec, the `runs sudo` audit line and the
    `SKILL.md` body;
  - the result line names the install and `activate_skill`;
  - the skill is on disk, and its lock entry exists.
- **Removed two production `unreachable!`s**: the `List` arm in
  `dispatch_skill_call_write`, and the `let … else` in
  `dispatch_skill_call`. Both now answer with an internal-routing error
  text. `route` binds `c @ SkillCall::List {}` instead of building a
  second call.
- **`remove_skill`'s panel** now matches `delete_kit`:
  `existing_content` carries the masked `SKILL.md` (or the line saying
  only the lock entry is removed), and `new_content` is `None`. The
  remove test pins that.
- **Outside the closed list:** `src/ai/tools/args.rs` was touched for
  the serde default of `update_skill`'s `force`. That is the
  argument-defaults module the checklist names, and it is needed.

**Mutations.** Each one went red, and each was reverted:
- `always_asked: false` fails the three approval tests;
- turning the ghost guard off fails `skill_writers_refuse_a_ghost`;
- turning the remove pre-check off fails
  `remove_skill_refuses_an_unknown_name_with_no_prompt`;
- making install ignore a denial fails
  `install_skill_denied_installs_nothing_and_empties_the_quarantine`.

**Gates.** fmt and clippy are clean. `cargo test` is all ok, with lib
at `4076 passed`. The acceptance-criterion-1 name loop prints nothing.
`defs.rs` names each tool twice.
`git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist.txt`
prints nothing. `find ~/.daemoneye -newer /tmp/de-m47-07b-marker`
prints nothing.

**CLI end to end** (throwaway HOME):
```
installed demo (1 file) from /tmp/claude-1000/s/…/e2e07b.RsnB/src/demo
demo is up to date (sha256:a9092b2711ed85f87273bde8797391880b884c80b462b25d68ff9fdb9d7dcee0)
removed demo
```

### Review — 2026-12-08 (done, escalated)

**Verdict:** done, escalated (a hard_fail, then an architect takeover).
The DoD holds: the four gates pass, and criteria 1–5 hold as above. A
live chat check of the panel is left to phase 13.
