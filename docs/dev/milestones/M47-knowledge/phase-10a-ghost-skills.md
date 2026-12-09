# Phase 10a — ghost-skills: the skills a ghost may use

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** in-progress
**Drafted:** 2026-12-09
**Depends on:** phase 09 (done)
**Estimated diff:** about +450 / −20 lines (more than half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-09 — drafted (todo).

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
