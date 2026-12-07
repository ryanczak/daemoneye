# Phase 08c2 — config-ai-prompt: one way in, the panel's reload class, and the prompt

**Milestone:** M46 — Configuration management
**Status:** in-progress
**Drafted:** 2026-12-06
**Depends on:** 08c1 (done)
**Estimated diff:** about +350 / −600 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — drafted (todo).

## Goal

This phase finishes design § 3.6.
- **One way in.** `edit_file` loses its `config.toml` exception. The AI
  changes config only through 08c1's `set_config` and `unset_config`.
  `read_file` of `config.toml` stays, with secrets masked.
- **The panel shows the reload class.** A config change's approval
  panel says whether the change takes effect on reload or at the next
  daemon start.
- **The prompt teaches the pattern.** When the user asks for different
  behaviour, look for a setting before suggesting a workaround: find
  it, explain it, set it, and say whether it applies now.

## Architecture references

- `docs/design/m46-config.md` § 3.6 ("One way in", "The prompt").
- 08c1: `src/daemon/executor/dispatch_config.rs` (`change_config`, which
  sends the `EditFilePrompt` and calls the shared
  `file_ops::format_edit_reload_report`).
- **The exception today:**
  - `src/daemon/executor/file_ops/write.rs` admits
    `is_daemoneye_config(path)` and refuses every other operation, host
    and sudo on it;
  - `src/daemon/executor/file_ops/ops.rs` (the edit arm's `is_config`
    branch) checks the candidate, masks the panel, sets
    `always_asked: is_config` and appends the reload report.
- **The panel:** `Response::EditFilePrompt` in `src/ipc.rs`. The client
  renders it in `src/cli/commands/stream_prompts.rs` (the edit-file
  prompt function, which already prints the `always_asked` warning
  line); `src/cli/commands/stream_ask.rs` and
  `src/cli/commands/ask.rs` destructure it.

## Current state (what you cannot cheaply derive)

- **`is_daemoneye_config` stays.** `read_file` (`file_ops/read.rs`)
  uses it to admit the masked read; only the write side loses it.
- **`ops_config_tests.rs` mixes two subjects.** Its first half (to
  about line 540) tests root edits on hosts and is unrelated: keep it.
  From `config_edit_test_home` on, the tests pin the exception:
  - delete the tests whose subject is an `edit_file` config edit;
  - replace them with the refusal tests below;
  - keep `edit_file_still_refuses_other_daemoneye_paths` and
    `edit_file_ordinary_edit_prompt_is_not_masked`, which are not about
    the exception;
  - re-point `the_seeded_template_round_trips_through_a_config_edit`
    at `set_config` in `dispatch_config_tests.rs`, or delete it if
    `set_config` already covers its property. Log which.
- **Adding a field to `EditFilePrompt`:**
  - it is `#[serde(default, skip_serializing_if = "Option::is_none")]`,
    so `PROTOCOL_VERSION` does **not** change (CLAUDE.md invariant);
  - every struct-literal constructor must name it, and the compiler
    lists them (about 14 files, tests included).
- **The generated reference's preamble** (`PREAMBLE` in
  `src/config/reference.rs`) says a change lands through `edit_file`.
  - Change that paragraph, then re-bless with
    `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`.
  - The filter must be exactly `config::reference::`.
  - The blessed file is `assets/memory/knowledge/config-reference.md`.
- **Gotcha:** every config test holds `crate::test_home()` for its whole
  body. No test may write under the real `~/.daemoneye`.

## Required behaviour

1. **`EditFilePrompt` gains `takes_effect: Option<String>`.**
   - `set_config` and `unset_config` send `Some("live")` or
     `Some("restart")` from `plan.reload`; every other sender sends
     `None`.
   - The client's edit-file prompt prints one line under the header
     when it is `Some`: `  ⟳ takes effect on reload` for `live`, and
     `  ⟳ takes effect at the next daemon start` for `restart`.
   - Put the line's choice in a pure function the prompt calls, unit
     tested for `live`, `restart`, `None` and an unknown value (which
     prints nothing).
2. **`edit_file` refuses `~/.daemoneye/etc/config.toml` like any other
   `~/.daemoneye/` path.**
   - Every operation is refused, local or with a host.
   - The refusal for that path names the tools:
     `Error: edit_file cannot change the daemon's config — use
     set_config / unset_config (load_tools(groups=["config"])).`
   - Nothing is prompted and the file is unchanged.
   - The `is_config` branch in `ops.rs` goes, and its prompt is never
     `always_asked` again.
   - `format_edit_reload_report` moves into `dispatch_config.rs`, its
     only caller, and the `file_ops` re-export goes.
3. **`sre.toml`:**
   - Replace the paragraphs that teach `edit_file` on `config.toml`
     (the "one `~/.daemoneye` path both admit" block and the
     filesystem-map bullet) so they say:
     - `read_file` reads it masked;
     - changes go through the `config` group.
   - Add the pattern to the `config` group paragraph 08c1 wrote: when
     the user asks for different behaviour, look for a setting
     (`find_config_keys`) before suggesting a workaround; explain it;
     set it after the user approves; and tell the user whether it
     applies now or at the next restart.
   - No other prompt text changes.
4. **The reference preamble:** its "How a change lands" paragraph
   describes `set_config` / `unset_config` (checked first, always
   asked, masked, then reloaded) and `daemoneye config set`. Re-bless
   it.
5. **Docs** (the tool tables only):
   - the `edit_file` and `read_file` rows in CLAUDE.md's AI tools table;
   - the `edit_file` row in README's Core table.
   Drop the exception text from these rows and say config changes go
   through `set_config`.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/ipc.rs` (the one field), and every file that constructs or
  destructures `EditFilePrompt` (the compiler names them; add
  `takes_effect: None` or read the field)
- `src/cli/commands/stream_prompts.rs`, `stream_ask.rs`,
  `src/cli/commands/ask.rs`
- `src/daemon/executor/file_ops/write.rs`, `ops.rs`, `mod.rs`,
  `ops_config_tests.rs`
- `src/daemon/executor/dispatch_config.rs`, `dispatch_config_tests.rs`
- `src/config/reference.rs`, `assets/memory/knowledge/config-reference.md`
  (blessed, never hand-edited)
- `assets/prompts/sre.toml`
- `CLAUDE.md`, `README.md` (the rows in Required behaviour 5 only)
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. The `EditFilePrompt` field: `ipc.rs`, then build and add
   `takes_effect: None` wherever the compiler asks.
2. The client line and its pure-function tests.
3. `set_config`'s `Some(...)` and its test assertion.
4. The `edit_file` refusal, the `ops.rs` branch removal, the moved
   reload report, and the test rewrite.
5. `sre.toml`, the preamble and its re-bless, then the doc rows.
6. The gates.

## Acceptance criteria

1. `cargo test --lib -- dispatch_config` passes, and an approved
   `set_config webhook.port` test asserts the prompt's `takes_effect` is
   `Some("restart")`.
2. `cargo test --lib -- stream_prompts` passes with the four new
   line-choice cases.
3. `cargo test --lib -- file_ops` passes. It includes a test showing
   that `edit_file` with `operation="edit"` on
   `~/.daemoneye/etc/config.toml`:
   - sends no frame;
   - returns the refusal naming `set_config`;
   - leaves the file byte-identical.
   The same holds for `create`, `delete` and `copy`.
4. `grep -n "is_config" src/daemon/executor/file_ops/ops.rs` prints
   nothing, and
   `grep -rn "format_edit_reload_report" src --include=*.rs | grep -v dispatch_config`
   prints nothing.
5. `grep -n "the model uses \`edit_file\`" assets/memory/knowledge/config-reference.md`
   prints nothing, `grep -c "set_config" assets/memory/knowledge/config-reference.md`
   prints at least `1`, and `cargo test --lib -- config::reference::`
   passes. Other rows that mention `edit_file` (for example
   `approvals.file_edits`) are correct and stay.
6. `grep -n "both admit\|editable with \`edit_file\`" assets/prompts/sre.toml`
   prints nothing, and `grep -c "find_config_keys" assets/prompts/sre.toml`
   prints at least `2`.
7. `cargo test --test doc_truth` passes.
8. **Preservation:**
   - `git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION` prints
     nothing;
   - `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* src/main.rs`
     prints nothing.
9. **Real-HOME check:**
   `touch /tmp/de-08c2-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-08c2-marker`
   prints nothing.
10. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
    `cargo clippy --all-targets --all-features -- -D warnings` and
    `cargo test`. After them,
    `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.

## Test plan

- The `dispatch_config` and `stream_prompts` unit tests as above.
- The `file_ops` refusal tests replace the exception's tests, in
  `ops_config_tests.rs`.

## Authorizations

- `src/ipc.rs`: one `#[serde(default)]` field on `EditFilePrompt`. No
  protocol bump.
- CLAUDE.md and README.md: the rows named in Required behaviour 5. No
  other text.
- No new dependencies.

## Out of scope

- Secrets set from a prompt (08d), and the self-restart (08e/08f).
- The seeded knowledge files that tell a user to hand-edit
  `config.toml` (`webhook-setup.md` and others): phase 09.

## Spec

1. **Break down** — read this doc, `dispatch_config.rs`,
   `file_ops/write.rs` and the `is_config` branch of `file_ops/ops.rs`;
   write a task breakdown into the Update Log.
2. **Implement** — Required behaviour 1–5, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–10.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log

### Update — 2026-12-06 23:55 (started)

Work begun: status flipped to in-progress, README row updated, task
breakdown below.

**Task breakdown:**
1. Add `takes_effect: Option<String>` to `EditFilePrompt` in
   `src/ipc.rs` (`#[serde(default, skip_serializing_if = "Option::is_none")]`);
   build and add `takes_effect: None` at every constructor the compiler names.
2. Client: pure line-choice function in `stream_prompts.rs` (unit-tested for
   `live`, `restart`, `None`, unknown); call it in the edit-file prompt;
   touch `stream_ask.rs` / `ask.rs` destructures if needed.
3. `dispatch_config.rs`: `set_config`/`unset_config` send `Some("live")` or
   `Some("restart")` from `plan.reload`; extend the test asserting
   `takes_effect == Some("restart")` for `webhook.port`.
4. `edit_file` refusal: `file_ops/write.rs` refuses
   `~/.daemoneye/etc/config.toml` naming `set_config`/`unset_config`;
   delete the `is_config` branch in `ops.rs`; move
   `format_edit_reload_report` into `dispatch_config.rs` and drop the
   `file_ops` re-export; rewrite `ops_config_tests.rs` (delete config-edit
   tests from `config_edit_test_home` on, add refusal tests for
   edit/create/delete/copy, keep the unrelated and non-exception tests,
   re-point or delete the template round-trip test).
5. `assets/prompts/sre.toml`: rewrite the "both admit" block and the
   filesystem-map bullet; add the pattern to the `config` group paragraph.
6. `src/config/reference.rs` preamble rewrite; re-bless
   `assets/memory/knowledge/config-reference.md` with
   `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`.
7. Doc rows: CLAUDE.md `edit_file`/`read_file` rows, README `edit_file` row.
8. Gates + acceptance criteria 1–10, evidence into this log.

### Update — 2026-12-07 00:20 (progress)

Tasks 1–3 done: `takes_effect` field added (no protocol bump),
`takes_effect_line` pure function unit-tested (4 cases), `set_config`
sends the class from `plan.reload`, `webhook.port` test asserts
`Some("restart")`. Starting task 4 (the `edit_file` refusal and test
rewrite).


### Update — 2026-12-07 00:45 (progress)

Task 4 done: the `edit_file` config exception is gone —
`validate_edit_file_request` refuses `~/.daemoneye/etc/config.toml`
before any operation runs (all four operations, host and sudo
included); the `is_config` branch in `ops.rs` is deleted;
`format_edit_reload_report` moved into `dispatch_config.rs` (its only
caller) and the `file_ops` re-export went. `ops_config_tests.rs` from
`config_edit_test_home` on: the exception's tests deleted, five
refusal tests added (edit/create/delete/copy/host+sudo), the two
unrelated tests kept, and the template round-trip test re-pointed at
`set_config` (it kept the seeded-template, schema-pointer and
parse properties `dispatch_config_tests.rs` had not covered).
Starting task 5 (sre.toml, preamble, doc rows).

### Update — 2026-12-07 01:00 (progress)

Tasks 5–7 done. `sre.toml`: the "both admit" block and the filesystem-map
bullet now say `read_file` reads it masked and changes go through the
`config` group; the `config` group paragraph carries the pattern (look
for a setting before suggesting a workaround, explain it, set it after
approval, say whether it applies now). The reference preamble's "How a
change lands" describes `set_config` / `unset_config` and
`daemoneye config set`; re-blessed with
`DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`.
CLAUDE.md's `edit_file`/`read_file` rows and README's `edit_file` row
updated. `cargo test --test doc_truth` passes (14). Starting the gates.

### Update — 2026-12-07 01:20 (end-to-end verification)

All acceptance criteria run against the real artifacts; outputs captured
mechanically in one session (positive control: the refusal tests drive
the real `~/.daemoneye/etc/config.toml` under a temp HOME and assert the
file is byte-identical — a no-op run would leave the read-back equal to
a mutated file, and the seeded-template test asserts the write actually
landed).

1. `cargo test --lib -- dispatch_config`
   → `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured;
   3698 filtered out; finished in 0.11s`
   (`an_approved_set_prompts_once_always_asked_then_writes` asserts
   `takes_effect == Some("restart")` for `set_config webhook.port`).
2. `cargo test --lib -- takes_effect`
   → `test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured;
   3704 filtered out; finished in 0.00s` (live, restart, None, unknown).
3. `cargo test --lib -- file_ops`
   → `test result: ok. 93 passed; 0 failed; 4 ignored; 0 measured;
   3611 filtered out; finished in 7.32s`. The five new refusal tests
   (`edit_file_refuses_a_config_{edit,create,delete,copy,
   edit_with_a_host_and_sudo}`) each assert the exact refusal text
   naming `set_config` / `unset_config`, one call resolving with no
   frame (a `NoClient` send would panic the test on a frame), and the
   file byte-identical to the pre-call read.
4. `grep -n "is_config" src/daemon/executor/file_ops/ops.rs` → no
   output (rc=1);
   `grep -rn "format_edit_reload_report" src --include=*.rs | grep -v
   dispatch_config` → no output (rc=1).
5. `grep -n "the model uses \`edit_file\`"
   assets/memory/knowledge/config-reference.md` → no output;
   `grep -c "set_config" assets/memory/knowledge/config-reference.md`
   → `1`; `cargo test --lib -- config::reference::` → `test result: ok.
   5 passed; ...`. The `approvals.file_edits` and
   `limits.per_tool_batch` rows that mention `edit_file` are intact.
6. `grep -n "both admit\|editable with \`edit_file\`"
   assets/prompts/sre.toml` → no output;
   `grep -c "find_config_keys" assets/prompts/sre.toml` → `2`.
7. `cargo test --test doc_truth` → `test result: ok. 14 passed; 0
   failed; ...`.
8. Preservation: `git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION`
   → no output; `git diff --stat HEAD -- Cargo.toml Cargo.lock
   tests/*allowlist* src/main.rs` → no output.
9. Real-HOME check: `touch /tmp/de-08c2-marker; cargo test; find
   ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-08c2-marker`
   → no output.
10. Gates: `cargo fmt --all -- --check` clean; `cargo build` →
   `Finished \`dev\` profile`; `cargo clippy --all-targets
   --all-features -- -D warnings` → `Finished \`dev\` profile`;
   `cargo test` → 16 suites, all
   `test result: ok` (3698 lib tests, 0 failed); `pgrep -af
   '^/home/matt/src/daemoneye/target'` → no output (rc=1).




