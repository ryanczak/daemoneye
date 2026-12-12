# Phase 02 — agent-merge: `create_agent` updates an agent without wiping it

**Milestone:** M48 — Issue backlog
**Status:** done
**Drafted:** 2026-12-12
**Depends on:** phase 01 (done)
**Estimated diff:** about +550 / −80 lines (more than half of it tests)
**Tags:** language=rust, kind=bugfix, size=m

## Status history

- 2026-12-12 — drafted (todo).

## Goal

GitHub issue #24. When `create_agent` is called on an existing agent,
it rewrites `agents/<name>/config.toml` from the tool's arguments alone.
That silently drops `read_namespaces`, `skills` and `tools`, which the
tool cannot express, and every comment in the file. The PE chose merge
semantics (M48 decision 3):
- the three fields become arguments;
- on an existing agent, an omitted argument keeps the field's current
  value;
- the file is edited through `toml_edit`, so comments and key order
  survive;
- the approval panel shows the real diff, and the result names the
  fields that changed.

## Architecture references

- `src/daemon/executor/knowledge/agents.rs`:
  - `create_agent` and `CreateAgentArgs`. Both the preview config and
    the saved config hard-code the three fields to empty.
  - The phase-01 tests `create_agent_logs_agent_write` and
    `create_agent_denied_logs_no_event` use the approving and denying
    `StreamClient` harness. Reuse it.
- `src/agents/mod.rs`:
  - `AgentConfig`;
  - `load_agent`, which normalises an empty `memory_namespace` to the
    agent's name;
  - `save_agent`, which re-serialises the whole config;
  - `validate_agent_name` and `validate_agent_namespaces`;
  - `config_path`.
- `src/ipc/tool_policy.rs` `ToolPolicy`, with `allow` / `deny`.
- `src/config/edit.rs` `plan_edit_allowing` is the analogue for parsing
  the current text into a `toml_edit::DocumentMut`, changing only the
  named keys, and rendering the candidate. `toml_edit` is already a
  dependency. `agents` sits above `config` in the layer table, so it may
  call `crate::config` but does not need to.
- The tool's path from model to executor:
  - `src/ai/tools/defs.rs`: the `create_agent` `ToolDef`. A list
    parameter is a `ParamTy::Str` that accepts a real array or a
    JSON-encoded string; see `auto_approve_scripts`.
  - `src/ai/tools/args.rs`: `CreateAgentArgs` and its `to_event`. The
    helper `extract_string_vec` reads a list parameter.
  - `src/ai/types/pending.rs`: `ArtifactCall::CreateAgent`, plus a test
    that builds one.
  - `src/ai/types/pending_wire.rs`: its serialisation arm.
  - `src/daemon/executor/dispatch_artifacts.rs`: its arm.

## Required behaviour

1. **Arguments.** `create_agent` takes three new optional arguments:
   - `read_namespaces` and `skills`: lists, in the same shape as
     `auto_approve_scripts`;
   - `tools_allow` and `tools_deny`: lists that set the `[tools]`
     policy.

   Every argument except `name` becomes optional in the schema
   (`required: false`), and in `ArtifactCall::CreateAgent` it becomes
   an `Option`. That includes `description`, `prompt`, `memory_namespace`,
   `auto_approve_read_only` and `auto_approve_scripts`. **Omitted** must
   be distinguishable from **empty** all the way from the arguments to
   the executor. The tool description says: create, or update the
   fields given; an omitted field keeps its value; `""` clears `model`
   and `sandbox`; `[]` clears a list.
2. **A new agent** (no `config.toml`):
   - `description` and `prompt` are required. A call missing either is
     refused, with no prompt, naming the missing argument.
   - The file is written as today, from an `AgentConfig` that now
     includes the three fields.
3. **An existing agent** is changed through a new module,
   `src/agents/edit.rs`, which takes the current file text and the
   given fields and returns:
   - the candidate text;
   - the names of the fields whose value changed.

   Rules:
   - Only the keys for given fields are touched. Every other key, every
     comment and the key order stay byte-for-byte where `toml_edit`
     keeps them.
   - `model` or `sandbox` given as `""` removes the key. A list given
     as `[]` writes an empty list. `memory_namespace` keeps its meaning
     (`""` = the agent's own name).
   - `tools_allow` or `tools_deny` replaces the whole `[tools]` table
     with that one list.
   - Giving both `tools_allow` and `tools_deny` is refused.
   - `tools_deny = []` removes the `[tools]` table, so the agent is
     unrestricted again.
   - `tools_allow = []` is refused: it would permit no tool.
   - The candidate must parse as an `AgentConfig` and pass the same
     name and namespace validation `save_agent` applies. Otherwise the
     call is refused with no prompt.
   - An existing file that does not parse as an `AgentConfig` refuses
     the call with no prompt, naming the file. Today such a file is
     silently treated as absent and overwritten. That must stop.
   - When no field changes, the result is `nothing changed` with no
     prompt and no write.
4. **The panel and the write.**
   - The `ScriptWritePrompt` for an update carries the file's real
     current text as `existing_content` (not a re-serialisation) and
     the candidate as `content`.
   - On approval, the candidate is written atomically (temp file then
     rename, as `save_agent` does). It is written exactly as the panel
     showed it.
5. **The result and the event.**
   - An update's result says `Agent '<name>' updated` and lists the
     changed field names. A creation keeps today's `created at` text.
   - The phase-01 `agent_write` event keeps `{session, agent}` and gains
     `op: "create" | "update"`.
   - A denial, a refusal or a failed write logs no event and writes
     nothing.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/agents/edit.rs` (new), with its tests, and the `pub mod edit;`
  line in `src/agents/mod.rs`. `src/agents/mod.rs` may also gain a small
  validate-and-write helper for raw text.
- `src/daemon/executor/knowledge/agents.rs` and its tests.
- `src/daemon/executor/dispatch_artifacts.rs`.
- `src/ai/tools/args.rs`, `src/ai/tools/defs.rs` (the `create_agent`
  entry only) and `src/ai/tools/dispatch_tests.rs`, whose existing
  `CreateAgent` tests follow the new types.
- `src/ai/types/pending.rs` and `src/ai/types/pending_wire.rs` (the
  `CreateAgent` variant, its arm and its test only).
- `CLAUDE.md`: the `create_agent` row says "Create, or update the
  fields given (comments kept)".
- This phase doc, and its row in the milestone README.

**Edit order.** Make the first file edit by turn 25.
1. `src/agents/edit.rs` and its tests. Write
   `merge_keeps_omitted_fields_and_comments` first, and paste its red
   `test result:` line.
2. The argument plumbing (`defs.rs` → `args.rs` → `pending.rs` /
   `pending_wire.rs` → `dispatch_artifacts.rs`). Run `cargo build` after
   it.
3. `create_agent` in the executor, then its tests, then `CLAUDE.md`.

**Gotchas.**
- **Layering.** `ArtifactCall` lives in the `ai` layer, below `agents`,
  so it cannot name an `agents` type. It carries plain `Option` fields,
  and the executor converts them. Run `cargo test --test layering`
  after step 2.
- **`src/daemon/executor/mod.rs` is at the 800-line production cap.**
  It is not in this phase's file list; do not add to it.
- **`crate::test_home()`** is not re-entrant: take it once per test.
  Never touch the real `~/.daemoneye`. Agent files go under the test
  HOME's `agents/`.
- **Golden strings.** Assert substrings and parsed values. To pin a
  comment surviving, assert the candidate text contains the comment
  line, not that it equals a whole file.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in merge_keeps_omitted_fields_and_comments merge_reports_changed_fields merge_with_identical_values_changes_nothing empty_string_clears_model tools_deny_empty_removes_the_policy tools_allow_and_deny_together_refused tools_allow_empty_refused create_agent_update_keeps_unexposed_fields create_agent_preview_shows_the_file_text create_agent_nothing_changed_sends_no_prompt create_agent_new_agent_needs_description_and_prompt create_agent_refuses_an_unparseable_existing_file create_agent_parses_read_namespaces_skills_and_tools create_agent_omitted_fields_parse_as_none; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `create_agent_update_keeps_unexposed_fields` runs end to end
     through `create_agent` with an approving client. It starts from an
     agent file holding `read_namespaces = ["global"]`, `skills`, a
     `[tools]` allow list and a `#` comment line, and calls with only
     `model`. It asserts that the file afterwards has the new model and
     still has all three fields and the comment line, and that the
     result names `model`.
   - `create_agent_refuses_an_unparseable_existing_file` asserts that no
     prompt frame was sent and that the file's bytes are unchanged.
2. **Mutation check.** Make the merge write the three fields as empty
   (today's behaviour). `merge_keeps_omitted_fields_and_comments` and
   `create_agent_update_keeps_unexposed_fields` then fail. Restore the
   merge, and paste both runs' `test result:` lines.
3. **Preservation:**
   - `git diff --stat f99c04dd -- Cargo.toml Cargo.lock tests/` prints
     nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
4. **Preservation, real-HOME check:**
   `touch /tmp/de-m48-02-marker; cargo test; find ~/.daemoneye/agents -newer /tmp/de-m48-02-marker 2>/dev/null`
   prints nothing.
5. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- Pure merge tests in `src/agents/edit.rs` over literal file texts
  (criterion 1).
- Executor tests through the `StreamClient` harness over the test HOME
  (criterion 1). Read the prompt frame from the client's output buffer
  to check `existing_content`.
- Argument-parsing tests in `dispatch_tests.rs` (criterion 1).
- A live update of a real agent belongs to phase 12's close.

## Authorizations

- Changing the `create_agent` schema: new optional arguments, and
  `description` / `prompt` no longer required. The tool stays in the
  `agents` group, approval-gated, with no new tool.
- No IPC protocol change: the prompt is still `ScriptWritePrompt`.
- No new dependency or config key.

## Out of scope

- `daemoneye agent create` (the CLI). It refuses an existing agent
  already.
- Checking that a named model, sandbox profile or skill exists. The
  workspace check reports those.
- A separate `update_agent` tool.

## Spec

1. **Break down** — read the files named in Architecture references,
   and record a task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-12 17:20 (started)

Work has begun. Task breakdown:

1. Read the files in Architecture references; record this task list. *(this entry)*
2. `src/agents/edit.rs` + tests, `pub mod edit;` in `src/agents/mod.rs` — write
   `merge_keeps_omitted_fields_and_comments` first (red), then the merge.
3. Argument plumbing: `defs.rs` (schema) → `args.rs` (parse) →
   `pending.rs` / `pending_wire.rs` (`ArtifactCall::CreateAgent` fields become
   `Option`s) → `dispatch_artifacts.rs`. `cargo build` + layering test after.
4. `create_agent` in the executor: refusal rules, merge path, approval panel
   with real `existing_content`, atomic write of the candidate, result text,
   `agent_write` event with `op`. Then its tests, then `CLAUDE.md`.
5. Verification: gates, acceptance criteria 1–4, evidence into this log.

### Update — 2026-12-12 (executor run ended: hard_fail)

The executor (GLM-5.3-Flash, run `c1178b9f`) wrote the whole phase:
`src/agents/edit.rs` + `edit_tests.rs`, the argument plumbing, the
`create_agent` merge path, its tests and the `CLAUDE.md` row. All four
gates were green on its tree, and all 14 named tests existed. It then
spent 100 read-only turns hunting for other docs to update and was
stopped at turn 315 by `NoProgressStall`, with no evidence written.

### Update — 2026-12-12 (architect takeover: finish and review)

Taken over in the main loop (assist 1 of 3). The tree was code-complete,
so a re-dispatch would only have produced evidence. Review of the
executor's diff found four things, fixed here:

1. **`#[allow(clippy::large_enum_variant)]` on `ArtifactCall`.** This is
   a lint-silencing shim (DoD). `create_agent`'s arguments are now
   boxed in `ArtifactCall::CreateAgent(Box<CreateAgentCall>)`
   (`src/ai/types/pending.rs`, re-exported from `ai::types`). The
   pattern sites in `pending.rs`, `pending_summary.rs`,
   `pending_wire.rs`, `args.rs`, `dispatch_artifacts.rs` and
   `dispatch_tests.rs` follow. `pending_summary.rs` and
   `src/ai/types/mod.rs` are outside the closed file list. Each is a
   one-line consequence of the boxing.
2. **A new agent dropped `tools_allow` / `tools_deny`** (`tools: None`),
   and skipped the both-lists and `tools_allow = []` refusals. That
   breaks Required behaviour 2 ("an `AgentConfig` that now includes the
   three fields"). `src/agents/edit.rs` now has `check_tools` (shared by
   merge and create) and `tools_policy`. A new test,
   `create_agent_new_agent_keeps_its_tools_policy`, covers it. It went
   red with `tools: None` restored, and green with the fix.
3. **An existing file was only checked as TOML, not as an
   `AgentConfig`, before the merge, and an unreadable file counted as
   absent** (so a create would overwrite it). The existing text is now
   parsed as an `AgentConfig` first, and the refusal names the file. Only
   `NotFound` counts as absent; any other read error is refused.
4. **`create_agent` grew to 191 lines.** The executor added a fn
   allowlist entry for it, plus a test-lines entry for
   `dispatch_tests.rs`, and that broke preservation criterion 3. The
   function now splits at its real seam:
   - `plan_agent_write` / `plan_new_agent` decide what to write, or
     refuse with no prompt, and return an `AgentPlan`
     (`Create { config, text }` / `Update { candidate, changed }`);
   - `create_agent` asks and writes.

   It is now 103 lines, and the create path builds its `AgentConfig`
   once instead of twice. Boxing (1) also brought `dispatch_tests.rs`
   back under its cap, so both allowlist entries are gone and
   `tests/hygiene_allowlist.txt` is unchanged.

Smaller fixes:
- `write_candidate_atomically` propagates `sync_all`'s error.
- The `skills` parameter now describes what the list does: the skills
  a ghost running as this agent may activate. The old text said
  "preloaded".

**Evidence (reviewer re-run, each gate once, separately):**

- `cargo fmt --all -- --check`: exit 0.
- `cargo build`: `Finished`.
- `cargo clippy --all-targets --all-features -- -D warnings`: `Finished`,
  no warnings.
- `cargo test`: lib `test result: ok. 4208 passed; 0 failed; 10 ignored`,
  and every integration suite `ok` (hygiene 16, layering 13, doc_truth 29).
- Criterion 1: the named-test loop prints nothing.
- Criterion 2: with the merge mutated to write `read_namespaces = []`,
  `skills = []` and no `[tools]`:
  - `merge_keeps_omitted_fields_and_comments`:
    `test result: FAILED. 0 passed; 1 failed` (panicked at
    `src/agents/edit_tests.rs:43`);
  - `create_agent_update_keeps_unexposed_fields`:
    `test result: FAILED. 0 passed; 1 failed`.

  With the merge restored, both are `test result: ok. 1 passed`.
- Criterion 3: `git diff --stat f99c04dd -- Cargo.toml Cargo.lock tests/`
  prints nothing.
- Criterion 4: `find ~/.daemoneye/agents -newer <marker>` after
  `cargo test` prints nothing.

### Review verdict — 2026-12-12

- **Verdict:** escalated
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (315 turns, hard_fail `NoProgressStall`),
  finished by Claude Code (direct)
- **Scope deviations:** `src/ai/types/pending_summary.rs` and
  `src/ai/types/mod.rs` were touched for the boxing (one line each).
- **Calibration:** the stall came after the code was complete. The
  executor went looking for docs the spec never asked for (README,
  `architecture.md`, `sre.toml`, NEXT-HISTORY). Later phases should
  close the docs list explicitly ("no doc other than the named
  `CLAUDE.md` row"). It also reached for `#[allow]` and allowlist
  entries rather than a seam. Specs that touch `ArtifactCall` should
  name `large_enum_variant` and say: box, don't allow.
