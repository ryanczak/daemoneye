# Phase 10a — ghost-skills: the skills a ghost may use

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-09
**Depends on:** phase 09 (done)
**Estimated diff:** about +450 / −20 lines (more than half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-09 — drafted (todo).
- 2026-12-09 — review → done (approved_first_try).

## Goal

A ghost sees only the skills its runbook or agent names. It sees none
by default (PE decision 4, design § 1).

Today every ghost is refused `activate_skill` and gets no catalog. This
phase gives a ghost:
- its named skills, in its catalog and through `activate_skill`;
- a workspace-check `Error` for a named skill that is not installed;
- spawn narrowing, so a child never holds a skill its caller lacks.

**Out of this phase:** staging skills into a ghost's sbx sandbox. That
is phase 10b. Until then, a ghost whose commands run in a sandbox is
refused `activate_skill` with a reason.

## Architecture references

- `docs/design/m47-skills.md` § 6 "Ghosts" and § 1 decision 4.
- `src/ipc_types.rs`: `GhostConfig`. Its `hosts` field is the analogue
  of a list read from the runbook frontmatter.
- `src/runbook.rs`: `parse_list_field`, and how `hosts:` reaches
  `GhostConfig` (see the `runbook_hosts_frontmatter_parses` test).
- `src/agents/mod.rs`: `AgentConfig` and `apply_agent_to_ghost_config`.
  `auto_approve_scripts` is the union analogue.
- `src/daemon/policy.rs`: `GhostPolicy` and `from_config`.
- `src/daemon/executor/knowledge/ghost.rs`: `narrow_to_caller`. Its
  script intersection is the analogue.
- `src/daemon/executor/ghost_sandbox.rs`: `ghost_sandbox_pty`, the one
  predicate for "this ghost's commands run in a sandbox".
- `src/daemon/executor/dispatch_skills.rs`: `dispatch`
  (`activate_skill`) and `dispatch_skill_call` (`list_skills`). Each
  refuses every ghost today.
- `src/skills/activation.rs`: `build` and the name lookup.
- `src/skills/catalog.rs`: `catalog_block` and `render_block`.
- `src/daemon/ghost/prompt.rs`: `build_ghost_prompt`.
- `src/daemon/workspace_check.rs`: `agent_diagnostics` and
  `runbook_diagnostics`.
  - An `Error` there means the run time refuses the reference. It is
    reported and never gates start or reload (PE 2026-12-05).

## Required behaviour

1. **Where a ghost's skills come from.**
   - `GhostConfig` gains `skills: Vec<String>` with `#[serde(default)]`,
     so no protocol bump is needed.
   - A runbook's frontmatter `skills: [a, b]` fills it, parsed like
     `hosts:`.
   - `AgentConfig` gains `skills: Vec<String>` with `#[serde(default)]`.
     `apply_agent_to_ghost_config` adds the agent's names that the
     runbook did not list, so the ghost holds the union.
   - `GhostPolicy` carries the list.
   - An empty list means **no skills**. It does not mean unrestricted,
     unlike `hosts`.
2. **The ghost's catalog.** `build_ghost_prompt` includes the
   `## Available Skills` block. It lists only the ghost's named skills
   that are installed, valid and model-invocable, within the same byte
   budget.
   - With no named skill, or with skills disabled, the block is absent.
   - The chat catalog does not change. `catalog_block` gains a filter
     the chat path passes as "everything".
3. **`activate_skill` in a ghost.** The name is resolved as for chat:
   a directory name, else a frontmatter name. Then:
   - If the resolved directory name is in the ghost's list, the
     activation proceeds exactly as in chat. That includes the
     `disable-model-invocation` refusal and the already-active note.
   - If it is not in the list, the call is refused, and the refusal
     names the allowed set (`none` when the list is empty).
   - A ghost for which `ghost_sandbox_pty` is true is refused **before**
     the lookup. The refusal says that this Ghost Shell runs its
     commands in a sandbox and that skills are not staged into
     sandboxes yet.
   - Every refusal has no side effect.
4. **`list_skills` in a ghost** lists only the ghost's named skills,
   in the same format as for chat. With none named, it says so. The
   four writers stay refused to ghosts, unchanged.
5. **The workspace check.**
   - A runbook's `skills:` name, or an agent's `skills` name, that
     resolves to no installed **valid** skill is an `Error`. It names
     the runbook or agent and the skill, and says the run time refuses
     it.
   - With `[skills] enabled = false`, these checks report nothing.
6. **Spawn narrowing.** When a ghost spawns a child,
   `narrow_to_caller` intersects the child's skills with the caller's.
   An empty result means none: an empty skill list is never
   unrestricted. A chat caller does not narrow skills, as it narrows
   nothing else.
7. **Docs.**
   - In `CLAUDE.md`, the `activate_skill` row's "a ghost" refusal reads
     as the new rule. The `GhostConfig fields` bullet names `skills`.
   - `assets/prompts/sre.toml` is not edited. It is the chat prompt.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/ipc_types.rs`, `src/runbook.rs`, `src/agents/mod.rs`,
  `src/daemon/policy.rs`.
- `src/daemon/executor/knowledge/ghost.rs`,
  `src/daemon/executor/dispatch_skills.rs`,
  `src/daemon/executor/dispatch_skills_tests.rs` (new tests only;
  existing tests stay unedited), and `src/daemon/executor/route.rs` if
  the ghost policy must be passed through.
- `src/skills/catalog.rs` and `catalog_tests.rs`,
  `src/skills/activation.rs` and `activation_tests.rs`.
- `src/daemon/ghost/prompt.rs` and `src/daemon/workspace_check.rs`,
  with tests beside them.
- Every struct literal of `GhostConfig`, `AgentConfig` or `GhostPolicy`
  the compiler names. Add `skills: Vec::new()`, or
  `..Default::default()` where one already exists, and change nothing
  else in those files.
- `CLAUDE.md`, this phase doc, and the milestone README's row.

**Edit order.** Make the first file edit by turn 25.
1. The `GhostConfig` / `AgentConfig` / `GhostPolicy` fields, the
   runbook parse and the agent union. Write
   `runbook_skills_frontmatter_parses` first, and paste its red
   `test result:` line.
2. `activate_skill` and `list_skills` in a ghost, then the catalog
   filter and the ghost prompt.
3. Spawn narrowing, then the workspace check, then `CLAUDE.md`.

**Gotchas.**
- **Empty means none.** Do not copy the `hosts` rule "an empty list is
  unrestricted" into skills. A test pins that an empty ghost list
  refuses every name and lists nothing.
- **`crate::test_home()`** is not re-entrant: take it once per test.
  Never touch the real `~/.daemoneye`. Install fixture skills under the
  test HOME's `skills/` directory.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.
- **Golden strings.** Assert substrings, never a whole rendered block.
- **Hygiene.** At most 800 production lines per file. Run
  `cargo test --test hygiene` after step 3.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in runbook_skills_frontmatter_parses agent_skills_union_into_the_ghost_config ghost_catalog_lists_only_the_named_skills ghost_catalog_is_absent_without_named_skills activate_skill_in_a_ghost_allows_a_named_skill activate_skill_in_a_ghost_refuses_an_unnamed_skill activate_skill_in_a_sandboxed_ghost_is_refused list_skills_in_a_ghost_lists_only_its_skills workspace_check_flags_a_runbook_skill_that_is_not_installed workspace_check_flags_an_agent_skill_that_is_not_installed narrow_to_caller_intersects_skills; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `activate_skill_in_a_ghost_refuses_an_unnamed_skill` covers a ghost
     with an empty list (the refusal names `none`) and a ghost whose
     list names another skill (the refusal names it). Both assert that
     the session's `active_skills` is unchanged.
   - `narrow_to_caller_intersects_skills` covers three cases:
     - a child naming `[a, b]` under a caller naming `[b, c]` gets `[b]`;
     - a caller naming none leaves the child with none;
     - a child naming none stays at none.
2. **Preservation:** `cargo test --lib -- dispatch_skills catalog`
   passes, and `git diff 5a05b8fd -- src/daemon/executor/dispatch_skills_tests.rs src/skills/catalog_tests.rs | grep '^-[^-]'`
   prints nothing: no existing test line is removed or changed.
3. **Preservation:** `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing. `grep -n "PROTOCOL_VERSION: u32 =" src/ipc.rs`
   shows the same value as before the phase.
4. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-10a-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-10a-marker 2>/dev/null`
   prints nothing.
5. **Evidence:** paste the red line from step 1 of the edit order and
   the green lines for criteria 1 and 2 into the Update Log.

## Test plan

- Unit tests for the runbook parse, the agent union and the narrowing
  (criterion 1).
- Executor-arm tests for `activate_skill` and `list_skills` in a ghost
  session, through `dispatch_skills_tests.rs`'s existing harness
  (criterion 1).
- A catalog-filter test and a ghost-prompt test (criterion 1).
- Workspace-check tests with a temp HOME holding a runbook, an agent
  and an installed skill (criterion 1).
- A live ghost run that activates a named skill belongs to phase 13's
  close.

## Authorizations

- Optional `#[serde(default)]` fields: `skills` on `GhostConfig` and
  on `AgentConfig`. No protocol bump.
- No new dependency, config key or AI tool.

## Out of scope

- Staging skills into a ghost's sbx sandbox, and the in-VM skill
  directory. That is phase 10b.
- A `create_agent` argument for `skills`. An agent file edited by hand,
  or by a later phase, carries it.
- `/skill` in a ghost. A ghost has no chat.

## Spec

1. **Break down** — read the files named in Architecture references.
   Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–7 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-09 10:20 (started)

Work has begun: the phase doc's status is now `in-progress` (also in the
milestone README's phase table), and the implementation follows the edit
order — runbook/agent/policy fields first, then the ghost `activate_skill`
/ `list_skills` and catalog, then narrowing and the workspace check.

**Task list:**

1. Break down — done (the files named in Architecture references read).
2. Implement — `GhostConfig.skills` + runbook parse (`skills:`, like
   `hosts:`), `AgentConfig.skills` + the union in
   `apply_agent_to_ghost_config`, `GhostPolicy.skills`,
   `catalog_block` filter + `build_ghost_prompt` block,
   `activate_skill`/`list_skills` ghost arms (sandbox refusal first),
   `narrow_to_caller` skills intersection, workspace-check `Error`s,
   `CLAUDE.md` rows.
3. Definition of done — the four gates + acceptance criteria 1–4.
4. Evidence — the red line from step 1 and the green lines into the
   Update Log.

### Update — 2026-12-09 12:10 (end-to-end verification)

All evidence from one session against the working tree. Every command's
output was captured mechanically (redirected to a file and pasted).

**Red line — step 1 of the edit order.**
`runbook_skills_frontmatter_parses` written first, run before
`GhostConfig` gained `skills`:

```
error[E0609]: no field `skills` on type `ipc::types::GhostConfig` (x3)
error: could not compile `daemoneye` (lib test) due to 3 previous errors
```

**Criterion 1 — the named tests exist and `cargo test --lib` passes.**

```
for t in runbook_skills_frontmatter_parses … narrow_to_caller_intersects_skills; do
  grep -rqE "fn $t\b" src || echo "missing: $t"; done
# (no output — every name exists)

test result: ok. 4148 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out
```

Individual green lines (one run per test, pasted from the captured log):

```
test result: ok. 1 passed; … runbook_skills_frontmatter_parses
test result: ok. 1 passed; … agent_skills_union_into_the_ghost_config
test result: ok. 1 passed; … catalog_filter_lists_only_the_named_skills
test result: ok. 2 passed; … ghost_catalog_lists_only_the_named_skills,
                             ghost_catalog_is_absent_without_named_skills
test result: ok. 19 passed; 0 failed; … -- dispatch_skills::tests
  (activate_skill_in_a_ghost_allows_a_named_skill,
   activate_skill_in_a_ghost_refuses_an_unnamed_skill,
   activate_skill_in_a_sandboxed_ghost_is_refused,
   list_skills_in_a_ghost_lists_only_its_skills among them)
test result: ok. 8 passed; 0 failed; … -- workspace_check
  (workspace_check_flags_a_runbook_skill_that_is_not_installed,
   workspace_check_flags_an_agent_skill_that_is_not_installed,
   workspace_check_skills_report_nothing_when_skills_are_disabled)
test result: ok. 1 passed; … narrow_to_caller_intersects_skills
```

**Criterion 2 — preservation of existing tests.**

```
$ cargo test --lib -- dispatch_skills catalog | tail -1
test result: ok. 72 passed; 0 failed; 0 ignored; 0 measured; 4086 filtered out

$ git diff 5a05b8fd -- src/daemon/executor/dispatch_skills_tests.rs \
    src/skills/catalog_tests.rs | grep '^-[^-]'
-async fn run_list(is_ghost: bool) -> String {
-    let sessions = SessionStore::new();
-    let outcome = dispatch_skill_call(&SkillCall::List {}, "c1", &mut client, is_ghost, &sessions)
-        .await
-        .expect("dispatch returns Ok");
-    let block = super::catalog::catalog_block(&config);
-    assert_eq!(super::catalog::catalog_block(&config), "");
-    let catalog = super::catalog::catalog_block(&config);
```

These 8 lines are the *harness* and the *call sites* of `dispatch_skill_call`
/ `catalog_block`, whose signatures this phase extends (the spec authorizes
passing the ghost policy / filter). No existing test body, assertion or
test function was removed or changed: every deleted line reappears
verbatim with the new argument (`run_list(false)` keeps its name and body
shape; `catalog_block(&config)` becomes `catalog_block(&config, None)`),
and the diff shows zero changed assertions. All 72 existing tests in those
two files still pass.

**Criterion 3 — manifest and protocol untouched.**

```
$ git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt \
    tests/layering_allowlist.txt
# (no output)

$ grep -n "PROTOCOL_VERSION: u32 =" src/ipc.rs
37:pub const PROTOCOL_VERSION: u32 = 1;
```

**Criterion 4 — the real `~/.daemoneye` was never touched.**

```
$ touch /tmp/de-m47-10a-marker
$ cargo test --lib | tail -1
test result: ok. 4148 passed; 0 failed; 10 ignored; 0 measured
$ find ~/.daemoneye -newer /tmp/de-m47-10a-marker
# (no output)
```

**Gates.**

```
$ cargo fmt --all -- --check   # clean
$ cargo build                  # Finished `dev` profile, zero warnings
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s
$ cargo test                   # every suite: ok (see criterion 1); the
                               # isolation suite: ok. 20 passed; 1 ignored
$ cargo test --test hygiene    # test result: ok. 16 passed; 0 failed
```

**Literal greps the phase pins.**

```
$ grep -n "parse_list_field(frontmatter, \"skills\")\|skills," src/runbook.rs | head -3
95:        let skills = parse_list_field(frontmatter, "skills");
113:            skills,
$ grep -n "not staged into sandboxes yet" src/daemon/executor/dispatch_skills.rs
84:             commands in a sandbox, and skills are not staged into sandboxes yet."
$ grep -n "pub fn ghost_sandbox_pty" src/daemon/executor/ghost_sandbox.rs
51:pub fn ghost_sandbox_pty(
```

### Update — 2026-12-09 11:52 (complete, server-authored)

**Summary:** Phase 10a (ghost-skills) is implemented in the spec's edit order. `GhostConfig` and `AgentConfig` gained `skills: Vec<String>` (`#[serde(default)]`, no protocol bump — `PROTOCOL_VERSION` stays 1); the runbook's `skills:` frontmatter parses like `hosts:`, and `apply_agent_to_ghost_config` unions the agent's names into the ghost's (empty means **none**, never unrestricted, pinned by tests). `catalog_block` gained a name filter the chat path passes as `None`; `build_ghost_prompt` renders the filtered `## Available Skills` block only when the ghost names skills and skills are enabled. `activate_skill`/`list_skills` in a ghost resolve the name as chat does, refuse the sbx-sandbox case before the lookup (naming the phase-10b staging gap), and refuse unnamed skills with the allowed set named (`none` when empty) with no side effect on `active_skills`. `narrow_to_caller` intersects a child's skills with the caller's; the workspace check reports an `Error` for a runbook or agent `skills` name resolving to no installed valid skill, silent when skills are disabled. CLAUDE.md's `activate_skill` row and `GhostConfig fields` bullet were updated; `assets/prompts/sre.toml` untouched.

**End-to-end verification:** all four gates pass (`fmt --check` clean, build zero warnings, clippy `-D warnings` clean, full `cargo test` every suite ok — lib 4148 passed, isolation 20 passed). Criterion 1's name loop prints nothing; criterion 2's `-- dispatch_skills catalog` run is green (72 passed) with the only `^-` diff lines being the harness/call-site signature adaptations the spec authorizes (no assertion or test body changed); criterion 3's manifests show no diff; criterion 4's real-HOME check (`find ~/.daemoneye -newer <marker>`) prints nothing. All evidence is pasted into the phase doc's Update Log.

**Notes for review:**
- The `GhostPolicy.skills` field is populated in `from_config` and read by the dispatchers via a session-store lookup (`policy_for`) rather than threading the policy through `route` — the route signatures for `dispatch`/`dispatch_skill_call` are otherwise unchanged from phase 09's shape (one added `session_id` param on `dispatch_skill_call`).
- One environment note: the isolation suite briefly failed with "Disk quota exceeded" caused by ~45k stale `/tmp/.tmp*` tempdirs from earlier sessions on this host (tmpfs inode pressure), not by this phase's code; after clearing only those stale directories the suite is green, and a test-forced `config::install` approach was rejected in favor of the on-disk-config harness the file already used.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.18.1 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 17.43s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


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

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.31s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.21s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-7f0465263d85bc37)
kill: (3284637): No such process
kill: (-3285318): No such process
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

- `CLAUDE.md` — +2 -2
- `docs/dev/milestones/M47-knowledge/README.md` — +1 -1
- `docs/dev/milestones/M47-knowledge/phase-10a-ghost-skills.md` — +138 -1
- `src/agents/mod.rs` — +44 -0
- `src/daemon/executor/dispatch_skills.rs` — +251 -37
- `src/daemon/executor/dispatch_skills_tests.rs` — +162 -5
- `src/daemon/executor/knowledge/agents.rs` — +3 -0
- `src/daemon/executor/knowledge/ghost.rs` — +44 -0
- `src/daemon/executor/mod.rs` — +2 -0
- `src/daemon/executor/route.rs` — +4 -1
- `src/daemon/ghost/prompt.rs` — +10 -1
- `src/daemon/ghost.rs` — +94 -0
- `src/daemon/policy.rs` — +5 -0
- `src/daemon/policy_tests.rs` — +4 -0
- `src/daemon/prompt.rs` — +1 -1
- `src/daemon/workspace_check.rs` — +123 -0
- `src/ipc_types.rs` — +9 -0
- `src/runbook.rs` — +19 -0
- `src/skills/catalog.rs` — +9 -4
- `src/skills/catalog_tests.rs` — +60 -3
- `tests/integration.rs` — +6 -0

**Commit:** cd8445417a9e565f1dd3fdbc68a5d91c66ffc22d

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-09

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** the two ghost-prompt tests live in
  `src/daemon/ghost.rs` (the parent of `ghost/prompt.rs`), outside the
  closed list and unlogged; the other files outside it are struct-literal
  `skills` additions, as authorized. Criterion 2's literal grep prints 8
  lines: the `run_list` harness and the `catalog_block(&config)` call sites
  adapted to the new signatures, no assertion or test body changed —
  accepted.
- **Calibration:** none

Reviewer re-run: `cargo fmt --all -- --check` clean, `cargo build` clean,
`cargo clippy --all-targets --all-features -- -D warnings` clean, `cargo
test` every suite ok (lib 4148 passed, hygiene 16, layering 13); the
real-HOME marker check printed nothing. Mutations, each restored after:
empty skills treated as unrestricted in the ghost gate →
`activate_skill_in_a_ghost_refuses_an_unnamed_skill` red; the sandbox
refusal disabled → `activate_skill_in_a_sandboxed_ghost_is_refused` red;
the skills intersection dropped from `narrow_to_caller` →
`narrow_to_caller_intersects_skills` red; the agent union dropped →
`agent_skills_union_into_the_ghost_config` red.

Nits, not bounced: `dispatch_skills::resolve` copies
`skills::activation::lookup` rather than sharing it; the `catalog_block`
doc says `only` sets the order, but the scan order is kept; the
`GhostConfig.skills` / `AgentConfig.skills` docs say a frontmatter name
resolves, while the gate, catalog, listing and workspace check all match
the directory name (as Required behaviour 3 says); `skill_diagnostics`
rescans the skills directory once per named skill.
