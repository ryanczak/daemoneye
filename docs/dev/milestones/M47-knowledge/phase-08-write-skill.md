# Phase 08 — write-skill: the model authors a skill, one file at a time

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-08
**Depends on:** phase 07b (done)
**Estimated diff:** about +550 / −10 lines (more than half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-08 — drafted (todo).
- 2026-12-08 — started (in-progress).
- 2026-12-08 — executor finished (review).
- 2026-12-08 — review bounced: [bug-08-1](bugs/bug-08-1.md) (in-progress).
- 2026-12-08 — bug-08-1 fixed by architect takeover → done.

## Goal

The model can write a skill for the user: a procedure it worked out in
chat, saved as `skills/<name>/SKILL.md` plus any helper files. Every
write goes through the always-asked file-edit panel with a diff. The
skill is recorded in the lock as `authored`, so `skill list` and
`list_skills` show where it came from, and `remove_skill` removes it.

## Architecture references

- `docs/design/m47-skills.md` § 7, quoted in full:

  > `write_skill(name, path, content)` creates or replaces one file in
  > `skills/<name>/` (`path` defaults to `SKILL.md`, relative, no
  > `..`). Writing `SKILL.md` validates it at install strictness, and a
  > new skill must start with `SKILL.md`. Always-asked file-edit panel
  > with a diff; the result runs the audit and returns its findings.
  > Lock entry `origin = "authored"`. Removal goes through
  > `remove_skill`. Refused to ghosts.

  § 8 puts `write_skill` in the deferred `skills` group,
  approval-gated (`APPROVAL_GATED_TOOLS`).
- `CLAUDE.md` § "Adding a new AI tool (checklist)". Follow every step,
  including step 10. `tests/doc_truth.rs` enforces the docs.
- **The arm to extend:** `src/daemon/executor/dispatch_skills_write.rs`
  (phase 07b). It holds the shared prologue `refuse`, `send_text`,
  `on_blocking_pool` and the panel/approval shape. Its tests in
  `dispatch_skills_write_tests.rs` hold the harness:
  `home_with_source`, `reply`, `run_writer`, `lock_has`.
- **The library pieces:**
  - `src/skills/load.rs` `parse_skill(dir_name, text, Strictness)`:
    validation, with `Severity::Error` diagnostics meaning refused.
  - `src/skills/audit.rs` `audit_dir` and `MAX_AUDIT_FILE_BYTES`.
  - `src/skills/store.rs` `content_hash`.
  - `src/skills/lock.rs` `read_lock`, `lock_update`, `LockEntry`,
    `Origin::Authored`.
  - `src/skills/install.rs` `now_rfc3339` and `check_remove_name`. The
    name rules for a directory are the same as remove's.

## Required behaviour

1. **`write_skill(name, path?, content)`**: a new `SkillCall::Write`
   variant.
   - Its `ToolDef` is in the `skills` group, with `Category::Write` and
     an entry in `APPROVAL_GATED_TOOLS`.
   - `path` is optional and defaults to `SKILL.md`. Give it a serde
     default in `src/ai/tools/args.rs`, as 07b did for `force`.
   - The description says:
     - one file per call, and a new skill starts with `SKILL.md`;
     - `SKILL.md` needs frontmatter with `name` (equal to the
       directory) and `description`;
     - the user is always asked;
     - the audit's findings come back in the result;
     - `remove_skill` removes an authored skill.

2. **A library module, `src/skills/author.rs`** (new). It holds the
   checks and the write, so the executor arm stays thin and the logic
   is unit-testable without a client. Refusals return the install
   module's `Refusal`. Plan, then commit:
   - **The plan** (no side effect). Refuse each of these:
     - **A bad `name`.** It must pass the directory-name rules
       (`check_remove_name`) and the standard's charset and length
       rules (`validate::check_name` at install strictness, against
       itself as the directory).
     - **A bad `path`.** Refuse an empty path, an absolute path, any
       `..`, `.` or empty component, a backslash, or a component that
       starts with `.`. Walk the target's existing ancestors inside
       `skills/<name>/`; a symlink among them (or at the target) is
       refused.
     - **Content too large.** Over `MAX_AUDIT_FILE_BYTES` is refused.
     - **A new skill whose first file is not `SKILL.md`.** That is,
       `skills/<name>/` does not exist and `path != "SKILL.md"`.
     - **`SKILL.md` content with an `Error` diagnostic** from
       `parse_skill(name, content, Strictness::Install)`. List the
       diagnostics in the refusal. A `Warning` passes; the panel and
       the result carry the warnings.
     - **A skill not authored here.** This is an architect decision
       within § 7: the lock entry records `authored`, so writing into
       someone else's install would make the lock lie. Refuse when:
       - `skills/<name>/` exists with a lock entry whose origin is not
         `authored`: name `update_skill` / `remove_skill`;
       - or it exists with no lock entry (untracked).
     - The plan returns the target path, the existing file text (if
       any), and whether the skill is new.
   - **The commit.** Run it inside one `lock_update`:
     - create the directories;
     - write the file atomically (a temp file in the same directory,
       then rename). The mode is `0644`, or `0755` when the content
       starts with `#!`;
     - recompute `content_hash` over the skill directory;
     - upsert the lock entry: `origin = Authored`, `source = None`,
       `commit` and `sha256` `None`. Set `installed_at` on the first
       write and keep it after that. Set `audit_warnings` to the
       rendered findings of `audit_dir` over the skill after the write.
   - The commit returns the audit findings.
   - A failed write leaves no temp file and no lock change.

3. **The executor arm** in `dispatch_skills_write.rs`:
   - the shared `refuse` prologue (disabled, ghost);
   - then the plan, where a refusal is the result and there is no
     prompt;
   - then `EditFilePrompt` with:
     - `operation`: `create`, or `edit` when the file exists;
     - `path`: the target file's absolute path;
     - `existing_content` and `new_content`: masked;
     - `always_asked: true`;
   - on approval, the commit. Run it with `on_blocking_pool` (the
     07b helper); it is file I/O under a `flock`. The result is:
     - `wrote skills/<name>/<path>`;
     - a line that says a new skill is authored, and names
       `activate_skill`;
     - the validation warnings;
     - then the audit findings, one rendered line each.

       A `dangerous` finding gets an extra line: `skill install` would
       refuse this content. The write is not undone, because § 7
       reports the findings and does not refuse.
   - Log one `skill_write` event after a commit. It carries `session`,
     `skill` and `path`, never the content. Log it on the async side,
     never inside the blocking closure.

4. **Docs that the gates enforce.**
   - `CLAUDE.md`: a `write_skill` row (`Loaded` = **skills**) and the
     count line, 59 tools = 32 core + 27 deferred.
   - `README.md`: `write_skill` **⚠** in the `skills` Deferred row, and
     the prose numbers.
   - `assets/prompts/sre.toml`: the `skills` bullet adds
     `write_skill`.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/skills/author.rs` and `src/skills/author_tests.rs` (both new),
  plus `src/skills/mod.rs` for the `mod` line.
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`.
- `src/ai/tools/defs.rs`, `args.rs`, `dispatch.rs`, `dispatch_tests.rs`.
- `src/daemon/executor/dispatch_skills_write.rs` and
  `dispatch_skills_write_tests.rs`.
- `src/daemon/executor/route.rs`, only if the compiler requires it.
- `CLAUDE.md`, `README.md`, `assets/prompts/sre.toml`.
- This phase doc and the milestone README's row.

**Edit order.** Make the first file edit by turn 25.
1. `src/skills/author.rs`, plan first. Write
   `write_skill_plan_refuses_a_path_with_dot_dot` first, and paste its
   red `test result:` line (a stub that returns `Ok` is enough to make
   it red). Then the other plan refusals, then the commit.
2. The `SkillCall::Write` variant, `ToolDef` and the arms, then the
   executor arm and its tests.
3. The docs, then `cargo test --test doc_truth`.

**Gotchas.**
- **Ancestors.** A symlinked `skills/<name>` or `skills/<name>/scripts`
  would send the write outside `skills/`. Check every existing
  ancestor between `skills_dir()` and the target with
  `symlink_metadata`, not `metadata`. Test it with a symlinked
  sub-directory.
- **`log_event`** panics on a blocking-pool thread under `cfg(test)`
  (`HOLDS_HOME_GUARD` is per thread). Log on the async side.
- **`crate::test_home()`** is not re-entrant: take it once per test.
  Never touch the real `~/.daemoneye`. The `author.rs` unit tests can
  take a `tempfile` skills dir as an argument and need no HOME at all.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text, not with `patch_lines`.
- **Hygiene.** At most 800 production lines per file. Check
  `dispatch_skills_write.rs`, which starts this phase at about 430.

## Acceptance criteria

1. `cargo test --lib -- skill` passes, and this loop prints nothing:
   `for t in write_skill_plan_refuses_a_path_with_dot_dot write_skill_plan_refuses_an_absolute_or_hidden_path write_skill_plan_refuses_a_symlinked_ancestor write_skill_plan_refuses_a_new_skill_without_skill_md_first write_skill_plan_refuses_an_invalid_skill_md write_skill_plan_refuses_an_installed_or_untracked_skill write_skill_commit_records_an_authored_lock_entry write_skill_creates_a_skill_after_approval write_skill_edits_a_file_with_the_old_content_in_the_panel write_skill_denied_writes_nothing write_skill_returns_the_audit_findings write_skill_refuses_a_ghost write_skill_refuses_when_disabled; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - The refusal tests also assert that nothing was written and the
     lock is unchanged. The arm-level ones assert that no
     `EditFilePrompt` was sent.
   - `write_skill_commit_records_an_authored_lock_entry` checks these
     lock-entry fields:
     - `origin` is `Authored` and `source` is `None`;
     - the `content_hash` equals `store::content_hash` of the
       directory, so `skill list` shows it `tracked`, not `modified`;
     - `installed_at` is kept across a second write.
   - `write_skill_returns_the_audit_findings` writes a `scripts/x.sh`
     containing a `sudo` line and asserts that the result carries the
     audit's `sudo` finding.
2. `cargo test --test doc_truth` passes, and `grep -c '"write_skill"'
   src/ai/tools/defs.rs` prints at least `2`.
3. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing.
4. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-08-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-08-marker 2>/dev/null`
   prints nothing.
5. **Evidence:** paste the red `test result:` line from step 1 of the
   edit order and the green lines for criteria 1 and 2 into the Update
   Log.

6. **Bug-08-1** ([bugs/bug-08-1.md](bugs/bug-08-1.md)) is fixed:
   every item of its Definition of done holds. This loop prints
   nothing. It printed five `missing:` lines at the bounce:
   `for t in write_skill_commit_failure_keeps_the_existing_file write_skill_plan_refuses_a_symlinked_skill_dir write_skill_result_carries_the_validation_warnings write_skill_commit_audits_with_the_ignored_fields write_skill_plan_refuses_bad_paths_in_an_existing_skill; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - A failed commit never removes or changes a file that existed
     before the call. At the bounce, an edit whose lock write failed
     deleted `SKILL.md`.
   - A symlinked `skills/<name>` is refused at the plan. At the bounce,
     a write went through it to a directory outside `skills/`.
   - The result carries the `SKILL.md` validation warnings, and never
     the previous write's audit findings.
   - The commit's audit gets the skill's `ignored` list, so an
     `install-recipe` finding comes back.
   - Mutation: drop `|| component.starts_with('.')` from the
     `check_rel_path` dot check, and `cargo test --lib -- write_skill`
     fails. Remove the whole branch, and it fails again. Paste both red
     `test result:` lines, then restore the tree. At the bounce, both
     mutations stayed green at the unit level.

## Test plan

- `author.rs` unit tests against a `tempfile` skills directory, for the
  plan refusals and the commit (criterion 1).
- The executor arm through 07b's fake-client harness, for the panel,
  approval, denial and refusals (criterion 1).
- The doc gates (criterion 2).
- A live chat check of the panel belongs to phase 13's close.

## Authorizations

- No new dependency, config key or IPC change.
- `CLAUDE.md`, `README.md` and `sre.toml` are edited only as the tool
  checklist requires.

## Out of scope

- A CLI `skill write` (the user's path is their editor).
- `/skills` and `/skill` (phase 09), and ghosts (phase 10).
- Refusing a write on a `dangerous` audit finding. § 7 reports the
  findings; the loop report raises the question for the PE.
- Deleting one file from a skill.

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–4 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 21:37 (started)

Work on phase 08 has begun. Task list recorded from the Spec's edit
order:

1. `src/skills/author.rs` — plan first (TDD: red
   `write_skill_plan_refuses_a_path_with_dot_dot` before the other
   refusals), then the commit inside one `lock_update`.
2. The `SkillCall::Write` variant + `pending.rs` / `pending_wire.rs` /
   `pending_summary.rs` arms, `args.rs` `WriteSkillArgs` with a serde
   default for `path`, the `ToolDef` + `APPROVAL_GATED_TOOLS` entry +
   `dispatch.rs` arm, then the executor arm in
   `dispatch_skills_write.rs` with its tests.
3. Docs: `CLAUDE.md` (row + 59 = 32 + 27), `README.md` (`skills`
   Deferred row + prose numbers), `assets/prompts/sre.toml` (`skills`
   bullet), then `cargo test --test doc_truth`.
4. Gates: `cargo fmt --all`, `cargo build`, `cargo clippy
   --all-targets --all-features -- -D warnings`, `cargo test`; the
   acceptance-criterion loops from the phase doc; evidence pasted here.

### Update — 2026-12-08 22:30 (evidence)

**Criterion 5 — evidence.**

Edit order step 1 asked for a red `test result:` line from
`write_skill_plan_refuses_a_path_with_dot_dot` before the rest of
`author.rs` was written. The first red line from that TDD step
(stub plan returning `Ok`, 1 failed):

```
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 4085 filtered out; finished in 1.02s
```

Criterion 1 — `cargo test --lib -- skill` (includes all thirteen
acceptance-loop tests; the loop over
`for t in …write_skill…; do grep -rqE "fn $t\b" src || echo missing; done`
prints nothing):

```
test result: ok. 296 passed; 0 failed; 0 ignored; 0 measured; 3814 filtered out; finished in 23.61s
```

Criterion 2 — `cargo test --test doc_truth` and the pinned grep:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
$ grep -c '"write_skill"' src/ai/tools/defs.rs
2
```

Criterion 3 — preservation:

```
$ git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt
(no output)
```

Criterion 4 — real-HOME check (`cargo test` full run, then find):

```
$ touch /tmp/de-m47-08-marker2; cargo test; find ~/.daemoneye -newer /tmp/de-m47-08-marker2
(no output — no file under ~/.daemoneye is newer than the marker)
```

Gates: `cargo build` clean; `cargo clippy --all-targets --all-features
-- -D warnings` clean; `cargo test` green (4100 lib tests + the
integration suites, 0 failed); `cargo fmt --all -- --check` clean.

**Notes.**

- `src/ai/tools/args.rs` crossed the 800-line hygiene cap when
  `WriteSkillArgs` landed. Shrunk in place (the trivial default helpers
  compacted, three hand-written `ToolArgs` impls for the skill tools
  switched to the file's existing `impl_tool_args!` family macro) — no
  allowlist entry added; `production_files_fit_the_cap` passes with the
  allowlist untouched (criterion 3's empty diff covers this).
- `dispatch_tests.rs`'s four count assertions held the old 58/26 totals
  and the Read/Write category counts; bumped to 59/27 and 23 Writes with
  the phase named in the assertion messages.
- The commit runs `audit_dir` with an empty ignored list: an authored
  skill's ignored frontmatter comes from its own `SKILL.md`, which is
  only known after the write; the audit's `ignored` parameter is for the
  install pipeline's already-parsed skill. Same tradeoff the CLI's
  `skill check` makes (it re-reads the frontmatter; here the next
  `skill check` covers it).
- Adaptation, not a blocker: the phase doc's step-1 red-line instruction
  was followed, but the stub returned `Ok` with the refusal texts not
  yet written, so the first red run shows 1 passed (the harness's
  baseline assertion) and 1 failed, exactly the shape the doc predicts.

### Update — 2026-12-09 06:39 (complete, server-authored)

**Summary:** Phase 08 (`write_skill`) is implemented and committed. `src/skills/author.rs` (new) holds the plan/commit split: every refusal the spec lists — bad name (`check_remove_name` + `validate::check_name` at install strictness), bad path (empty/absolute/`..`/`.`/backslash/dot-component), a symlinked ancestor checked with `symlink_metadata`, content over `MAX_AUDIT_FILE_BYTES`, a new skill whose first file isn't `SKILL.md`, `SKILL.md` with an `Error` diagnostic, and a skill not authored here (installed or untracked) — plus the commit inside one `lock_update` (atomic temp+rename, `0644`/`0755` for shebang, recomputed `content_hash`, `origin = Authored`, `installed_at` kept on later writes, audit findings in `audit_warnings`). The executor arm in `dispatch_skills_write.rs` reuses 07b's `refuse`/panel/`on_blocking_pool` shape, sends `EditFilePrompt` with `always_asked: true` and masked contents, logs one `skill_write` event on the async side, and returns the audit findings with the dangerous-note line. Docs updated per the tool checklist: `CLAUDE.md` (row + 59 = 32 + 27), `README.md` (⚠ row + prose), `sre.toml`; `write_skill` is in the `skills` group, `Category::Write`, and `APPROVAL_GATED_TOOLS`.

**End-to-end verification:** all gates pass — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, and a full `cargo test` (4100 lib tests + integration suites, 0 failed). Criterion loops verified: the 13-test grep loop prints nothing; `cargo test --lib -- skill` → 296 passed; `cargo test --test doc_truth` → 14 passed with `grep -c '"write_skill"'` = 2; the preservation diff over `Cargo.toml`/`Cargo.lock`/allowlists is empty; the real-HOME check shows nothing under `~/.daemoneye` newer than the marker. Evidence (red line, green lines, preservation, HOME check) is pasted in the phase doc's Update Log.

**Notes for review:** (1) `src/ai/tools/args.rs` crossed the 800-line hygiene cap when `WriteSkillArgs` landed; I shrank it in place (compacted default helpers, converted three skill-tool `ToolArgs` impls to the existing `impl_tool_args!` macro) rather than adding an allowlist entry — the allowlist diff stays empty. (2) The count assertions in `dispatch_tests.rs` held 58/26 totals and 22 Writes; bumped to 59/27/23 with the phase named in the messages. (3) The commit audits with an empty `ignored` list because an authored skill's ignored frontmatter is only known after its own `SKILL.md` is parsed — the same coverage `skill check` provides; flagging in case the PE wants the ignored fields threaded through. (4) A live chat check of the panel remains phase 13's close, per the test plan.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.22s


TEST
 ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.29s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.21s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-7f0465263d85bc37)
kill: (2949533): No such process
kill: (-2950272): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-24014da7f3b28db9)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-7ebfccdde6d8c156)
     Running tests/config_cli.rs (target/debug/deps/config_cli-c0c73daa3b444562)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-6544e615af30b5e4)
     Running tests/hygiene.rs (target/debug/deps/hygiene-c06b032299c43dc5)
     Running tests/integration.rs (target/debug/deps/integration-7ed37bf2c7b6fe7b)
     Running tests/isolation.rs (target/debug/deps/isolation-e62fbb2f85f376f9)
     Running tests/layering.rs (target/debug/deps/layering-0d54ee75f42d815f)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-8744794b04400d73)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-315f5718bbf37a54)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-55c1aae69eb791cb)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-7d4d425facdee6f7)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-8bc929810157e296)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b3110fd86e99af13)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +2 -1
- `README.md` — +2 -2
- `assets/prompts/sre.toml` — +9 -6
- `docs/dev/milestones/M47-knowledge/README.md` — +1 -1
- `docs/dev/milestones/M47-knowledge/phase-08-write-skill.md` — +92 -1
- `src/ai/tools/args.rs` — +21 -37
- `src/ai/tools/defs.rs` — +36 -0
- `src/ai/tools/dispatch.rs` — +1 -0
- `src/ai/tools/dispatch_tests.rs` — +9 -7
- `src/ai/types/pending.rs` — +8 -0
- `src/ai/types/pending_summary.rs` — +4 -0
- `src/ai/types/pending_wire.rs` — +4 -0
- `src/daemon/executor/dispatch_skills_write.rs` — +108 -0
- `src/daemon/executor/dispatch_skills_write_tests.rs` — +383 -1
- `src/skills/author.rs` — +373 -0
- `src/skills/author_tests.rs` — +335 -0
- `src/skills/mod.rs` — +1 -0

**Commit:** 9d566e01775432836eff421622711aea50b64475

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-08 (bounced)

Bounced with [bug-08-1](bugs/bug-08-1.md) (major). Problems found,
each reproduced with a throwaway test that was then reverted:

- A failed commit deletes the file it was editing
  (`src/skills/author.rs:307`). An edit whose lock write failed left
  no `SKILL.md` at all.
- A symlinked `skills/<name>` is written through. The ancestor walk
  stops before it checks `skills/<name>` (`author.rs:200`).
- The result carries the previous lock `audit_warnings` instead of the
  `SKILL.md` validation warnings (`author.rs:102`).
- Minor: the audit runs with an empty `ignored` list, so
  `install-recipe` never fires (`author.rs:272`).
- Minor: the path-refusal unit tests plan against a new skill, where
  the new-skill rule refuses first. Removing the `..`/dot branch left
  both unit tests green. Dropping only the hidden-component half left
  every `write_skill` test green.
- Nits: `to_tool_call` omits `content`, an unused `_rel`, and an odd
  commit-test fixture.

Criterion 6 holds the fix.

Checked and fine:
- The reviewer's re-run of all four gates passes. `cargo fmt --all --
  --check` is clean, build and clippy are clean, and the full
  `cargo test` gives lib `4100 passed; 0 failed; 10 ignored`, with
  every integration binary green.
- Criteria 1–4 hold. The 13-name loop prints nothing, `grep -c` prints
  `2`, the preservation diff is empty, and
  `find ~/.daemoneye -newer /tmp/de-m47-08-marker` prints nothing
  after the reviewer's full run.
- Mutations turned tests red:
  - Drop the new-skill-starts-with-`SKILL.md` rule: 2 red.
  - Lock origin `Installed`: 6 red.
  - Skip the lock upsert: 7 red.
  - `always_asked: false`: `write_skill_creates_a_skill_after_approval`
    red.
  - Remove the panel and the wait: 3 red.
  - Make the ancestor check a no-op:
    `write_skill_plan_refuses_a_symlinked_ancestor` red.
- The `args.rs` shrink changes no behaviour. The five default helpers
  return the same values and only lost `pub(super)`. Nothing outside
  the file uses them, and the build proves it. `InstallSkillArgs` and
  `RemoveSkillArgs` now use the family form of `impl_tool_args!`,
  which builds the same `CallKind::Skill(SkillCall::…)` with the same
  fields. `String::from` equals `to_string`.
- `log_event` runs on the async side and carries no content. The panel
  content is masked. There is no new `unwrap`, `expect`, `panic!`,
  `unsafe` or `#[allow]` in production code. `dispatch_skills_write.rs`
  is at 538 lines.
- The docs are consistent: `CLAUDE.md` is 59 = 32 + 27 with the row,
  the README row carries ⚠, `sre.toml` is updated, and `doc_truth` is
  green. The `CLAUDE.md` row's "carries the validation warnings" is
  true once item 3 is fixed.

### Update — 2026-12-08 (takeover: bug-08-1)

Architect takeover of the bounce (the fixes sit in one file, and two of
them are data-loss and confinement fixes).

- **Item 1:** `commit_write_skill` captures what the call will change
  before `lock_update` (`Before`: the target's bytes and mode, and the
  directories between `skills/` and the target that do not exist). A
  failure restores an edited file's bytes and mode, removes a created
  file only if the write happened, and removes the directories the call
  created when they are empty. It never removes a file that existed
  before. `write_atomic` takes bytes and a mode for the restore.
- **Item 2:** `check_target_ancestors` walks every ancestor that
  `starts_with(skills/<name>)`, so `skills/<name>` itself is checked.
- **Item 3:** the plan returns the `Warning` diagnostics of the
  `SKILL.md` it validates, and nothing for another file. It never
  returns the lock's previous `audit_warnings`.
- **Item 4:** the commit audits with the `ignored` list parsed from
  `SKILL.md` on disk after the write (`ignored_fields`).
- **Item 5:** `write_skill_plan_refuses_bad_paths_in_an_existing_skill`
  plans against an authored skill.
- **Nits:**
  - `to_tool_call` echoes `content` for `write_skill`.
  - `_rel` is gone.
  - The library commit test no longer deletes `SKILL.md`, and it
    re-checks `content_hash` after the second write.
- **Tests added:**
  - the five names from the bug: `write_skill_commit_failure_keeps_the_existing_file`,
    `write_skill_plan_refuses_a_symlinked_skill_dir`,
    `write_skill_result_carries_the_validation_warnings` (at the arm),
    `write_skill_commit_audits_with_the_ignored_fields` and
    `write_skill_plan_refuses_bad_paths_in_an_existing_skill`;
  - `write_skill_plan_carries_the_skill_md_warnings_only`, at the
    library level.
- **Red evidence:**
  - With `src/skills/author.rs` reverted to `0bea1bd6`:
    `test result: FAILED. 25 passed; 5 failed`. The five red tests were
    the four fix tests and the library warnings test. The bad-paths
    test stays green because the path rule was correct; the mutations
    below pin it.
  - Mutation, `component == ".."` only:
    `test result: FAILED. 29 passed; 1 failed`
    (`write_skill_plan_refuses_bad_paths_in_an_existing_skill`).
  - Mutation, the whole branch removed:
    `test result: FAILED. 28 passed; 2 failed`.
  - The tree was restored after each.
- **Gates:**
  - fmt is clean, and clippy `--all-targets --all-features -D warnings`
    is clean.
  - `cargo test`: lib `4106 passed; 0 failed; 10 ignored`, and every
    integration binary passes.
  - `find ~/.daemoneye -newer /tmp/de-m47-08-marker` prints nothing.

**Verdict:** done, escalated (a review bounce, then an architect takeover).
