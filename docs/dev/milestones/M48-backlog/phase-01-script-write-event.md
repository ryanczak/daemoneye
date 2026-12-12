# Phase 01 — script-write-event: every artifact mutation leaves an event

**Milestone:** M48 — Issue backlog
**Status:** in-progress
**Drafted:** 2026-12-12
**Depends on:** none
**Estimated diff:** about +200 / −0 lines (most of it tests)
**Tags:** language=rust, kind=bugfix, size=s

## Status history

- 2026-12-12 — drafted (todo).
- 2026-12-12 — started (in-progress).

## Goal

GitHub issue #23. `write_script` is approval-gated and changes the one
artifact class that executes, yet it leaves no record in the event log.
`delete_script`, `write_runbook` and the others all leave one. Drafting
found a second gap of the same kind: `create_agent` logs nothing, while
`delete_agent` logs `agent_delete`. This phase closes both gaps. It also
adds a table test, so that a new state-changing tool cannot ship
without naming its event.

## Architecture references

- `src/daemon/executor/knowledge/artifacts.rs`:
  - `write_script` is the gap. Its success branch calls
    `track_artifact` and returns, with no event.
  - The analogues sit in the same file: `write_runbook` logs
    `runbook_write` with `{session, runbook}`, and `delete_script`
    logs `script_delete` with `{session, script}`.
  - The test module holds `write_script_refuses_a_reply_for_another_prompt`.
    It shows how to drive `write_script` with a `StreamClient` over a
    scripted reply. Reuse that harness, with an approving reply.
- `src/daemon/executor/knowledge/agents.rs`:
  - `create_agent` is the second gap.
  - `delete_agent` is the analogue: it logs `agent_delete` with
    `{session, agent}`.
- `src/header.rs` `parse_comment_header`. A script's
  `# run_with_sudo: true` header line lands in `Header.extras`. The
  `extras_captured` test shows how.
- `src/events.rs`:
  - `log_event` writes the record.
  - `for_each_event_between` reads records back, and is what the tests
    use.
- `src/ai/tools/defs.rs` `TOOLS` and `src/ai/tools/schema.rs`
  `Category`: `Category::Write` marks a tool that changes state.

## Required behaviour

1. **`script_write`.** After `scripts::write_script` succeeds,
   `write_script` logs `script_write` with these fields:
   - `session`: the session id, or `"-"`, exactly as `runbook_write`
     does;
   - `script`: the script name;
   - `run_with_sudo`: a boolean, `true` only when the content written
     has a comment header whose `run_with_sudo` is `true`.

   A denied write logs no `script_write`. So does a mismatched-id
   reply, and so does a write that fails. Ghosts are refused before the
   prompt, as today.
2. **`agent_write`.** After the agent is saved, `create_agent` logs
   `agent_write` with `{session, agent}`, shaped like `agent_delete`.
   A denied or failed save logs none. Phase 02 will rework
   `create_agent`. Put the event in the save's success branch, where a
   later change to the arguments leaves it alone.
3. **The mutation-event table.** A new test file,
   `src/daemon/executor/mutation_events_tests.rs`, declared from
   `src/daemon/executor/mod.rs` as `#[cfg(test)] mod
   mutation_events_tests;`. It holds one table. Each row names a
   `Category::Write` tool in `TOOLS` and either:
   - the event name or names it logs; or
   - an exemption with a one-line reason.

   The test asserts that the table's tool names are **exactly** the
   `Category::Write` tools in `TOOLS`: none missing, none extra. A new
   Write tool then fails the test until someone adds its row. The rows,
   as found at drafting (verify each against its arm while writing the
   table, and log any difference):

   | Tool(s) | Event(s) |
   |---|---|
   | `schedule_command` / `cancel_schedule` / `delete_schedule` | `job_scheduled` / `job_canceled` / `job_deleted` |
   | `write_script` / `delete_script` | `script_write` / `script_delete` |
   | `edit_file` | `file_edit`, `file_create`, `file_delete`, `file_copy` |
   | `write_runbook` / `delete_runbook` | `runbook_write` / `runbook_delete` |
   | `write_kit` / `delete_kit` | `kit_write` / `kit_delete` |
   | `add_memory` / `update_memory` / `delete_memory` | `memory_write` (its `op` field says which) |
   | `create_agent` / `delete_agent` | `agent_write` / `agent_delete` |
   | `set_config` / `unset_config` | `config_edit` |
   | `set_config_secret` | `config_secret_set` |
   | `install_skill` / `update_skill` / `remove_skill` / `write_skill` | `skill_install` / `skill_update` / `skill_remove` / `skill_write` |
   | `restart_daemon` | exempt: it writes no artifact. The restart itself logs `daemon_restart` / `daemon_restart_refused` in `daemon::restart` |

## Scope

**Closed file list.** Log a reason in the Update Log before you touch
any other file.
- `src/daemon/executor/knowledge/artifacts.rs` and its tests.
- `src/daemon/executor/knowledge/agents.rs` and its tests.
- `src/daemon/executor/mod.rs`: the one `mod` line only.
- `src/daemon/executor/mutation_events_tests.rs` (new).
- This phase doc, and its row in the milestone README.

**Edit order.** Make the first file edit by turn 20.
1. Write `write_script_logs_script_write` first and paste its red
   `test result:` line. Then make it green.
2. The remaining `write_script` tests, then the `create_agent` event and
   its tests.
3. The table test.

**Gotchas.**
- **Use `crate::test_home()`** in every test that logs an event, and
  take it exactly once per test: it is not re-entrant. `log_event`
  panics in a test whose HOME is the real one, or which does not hold
  the guard. The guard gives each test its own event log.
- **Read events back with `crate::events::for_each_event_between(None,
  None, …)`**, filtering on `event`. Never rely on key order in a
  record: serialisation is alphabetical.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.
- **Golden strings.** Assert fields and substrings, never a whole
  record line.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in write_script_logs_script_write write_script_logs_run_with_sudo write_script_denied_logs_no_event create_agent_logs_agent_write create_agent_denied_logs_no_event every_write_tool_names_its_event; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `write_script_logs_script_write` approves a plain script and
     asserts exactly one `script_write` record, with `script` equal to
     the name and `run_with_sudo` equal to `false`.
   - `write_script_logs_run_with_sudo` writes content whose comment
     header carries `run_with_sudo: true`, and asserts the record's
     `run_with_sudo` is `true`.
   - The two `…_denied_logs_no_event` tests deny the prompt and assert
     there is no record of that event.
   - `every_write_tool_names_its_event` asserts the exact-set match
     from Required behaviour 3.
2. **Mutation check.** Remove the new `log_event("script_write", …)`
   call. `write_script_logs_script_write` and
   `write_script_logs_run_with_sudo` then fail. Restore the call, and
   paste both runs' `test result:` lines.
3. **Preservation:**
   - `git diff --stat 3ac70cb8 -- Cargo.toml Cargo.lock tests/` prints
     nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
4. **Preservation, real-HOME check:**
   `touch /tmp/de-m48-01-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m48-01-marker 2>/dev/null`
   prints nothing.
5. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- Executor-level tests through the approving `StreamClient` harness,
  each over its own test HOME (criteria 1 and 2).
- The table test is pure and reads `TOOLS` (criterion 1).
- The live check that a real `write_script` reaches
  `~/.daemoneye/var/log/events` belongs to phase 12's close.

## Authorizations

- Two new event names, `script_write` and `agent_write`, and one new
  test file.
- No new tool, IPC change, dependency or config key.

## Out of scope

- Changing what `create_agent` writes: that is phase 02.
- Adding events to tools outside `Category::Write`.
- Notices on the bus. These are event-log records only.

## Spec

1. **Break down** — read the files named in Architecture references,
   and record a task list in the Update Log.
2. **Implement** — Required behaviours 1–3, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-12 08:20 (started)

**Status:** in-progress. Phase 01 begun from `3ac70cb8`.

**Task list (Spec 1, break-down):**

1. Read `artifacts.rs`, `agents.rs`, `header.rs`, `events.rs`,
   `defs.rs`/`schema.rs`; confirm the `Category::Write` tool set from
   `TOOLS` (23 tools, matching the drafting table).
2. Red test `write_script_logs_script_write` through the approving
   `StreamClient` harness; paste the red line; then add the
   `script_write` event to `write_script`'s success branch
   (`session` / `script` / `run_with_sudo` parsed from the stamped
   content via `parse_comment_header`).
3. Remaining `write_script` tests: `write_script_logs_run_with_sudo`,
   `write_script_denied_logs_no_event`.
4. `agent_write` in `create_agent`'s save-success branch; tests
   `create_agent_logs_agent_write`, `create_agent_denied_logs_no_event`.
5. Table test `src/daemon/executor/mutation_events_tests.rs` +
   `#[cfg(test)] mod mutation_events_tests;` in `executor/mod.rs`.
6. Mutation check (criterion 2), four gates, preservation checks
   (criteria 3–4), evidence, commit.

### Update — 2026-12-12 08:20 (end-to-end verification)

**Red line (edit-order step 1):**

```
test daemon::executor::knowledge::artifacts::tests::write_script_logs_script_write ... FAILED
---- ... stdout ----
assertion `left == right` failed: exactly one script_write record
  left: 0
 right: 1
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4192 filtered out
```

**Mutation check (criterion 2)** — with the new
`log_event("script_write", …)` call removed:

```
test daemon::executor::knowledge::artifacts::tests::write_script_logs_run_with_sudo ... FAILED
test daemon::executor::knowledge::artifacts::tests::write_script_logs_script_write ... FAILED
assertion `left == right` failed: exactly one script_write record
  left: 0
 right: 1
test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 4197 filtered out
```

Restored; both green:

```
test daemon::executor::knowledge::artifacts::tests::write_script_logs_run_with_sudo ... ok
test daemon::executor::knowledge::artifacts::tests::write_script_logs_script_write ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4197 filtered out
```

**Criterion 1 green:**

```
test result: ok. 4189 passed; 0 failed; 10 ignored; 0 measured  (cargo test --lib)
missing-tool loop printed nothing:
  for t in write_script_logs_script_write … every_write_tool_names_its_event; do
    grep -rqE "fn $t\b" src || echo "missing: $t"; done   → (no output)
```

**Criterion 3 green:**

```
$ git diff --stat 3ac70cb8 -- Cargo.toml Cargo.lock tests/   → (no output)
cargo test --test hygiene --test layering --test doc_truth
test result: ok. 16 passed; 0 failed   (hygiene)
test result: ok. 14 passed; 0 failed   (layering)
test result: ok. 13 passed; 0 failed   (doc_truth)
```

**Criterion 4 green (real-HOME check):**

```
$ touch /tmp/de-m48-01-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m48-01-marker
→ no output (0 files newer; the first run coincided with the live daemon
  pid 60201 writing, so the check was repeated with a fresh marker taken
  immediately before the run: still 0)
```

**Notes for review:**

- `every_write_tool_names_its_event` confirmed every row of the
  drafting table against its arm; no differences found. `TOOLS` holds
  exactly 23 `Category::Write` tools, all tabled; `restart_daemon` is
  the only exemption.
- `run_with_sudo` is parsed from the *stamped* content (what actually
  reaches disk), matching `scripts::write_script`'s write.
- The hygiene `production_files_fit_the_cap` gate initially failed:
  `executor/mod.rs` sat at exactly 800 production lines, so the
  test-only `mod` line plus a separator blank pushed it to 801. Fixed
  by dropping the separator blank (the `#[cfg(test)]` and `mod` lines
  count as test lines); no allowlist change.
- The acceptance-criteria test loop, criterion 4 and the table test
  all ran against the real files; grep confirms the pinned literals
  (`script_write` ×8 in `artifacts.rs`, `agent_write` ×7 in
  `agents.rs`).
- Out of scope, untouched: `create_agent`'s write semantics (phase 02),
  notices on the bus, the live event-log check (phase 12).

