# Phase 08c1 — config-ai-tools: the AI reads and changes its own config

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-06
**Depends on:** 08b2 (done)
**Estimated diff:** about +900 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — drafted (todo).
- 2026-12-06 — todo → in-progress (dispatched).
- 2026-12-06 — in-progress → done (hard_fail: NoProgressStall after 60 read-only turns with no source edit; architect takeover).

## Goal

This is design § 3.6: the agent configures itself. Four AI tools over
the schema and the 08b1 edit core:
- **`find_config_keys(query)`** finds keys by what they do.
- **`explain_config_key(key)`** returns a key's documentation, type,
  default, reload class and dependencies, plus its current effective
  value with secrets masked.
- **`set_config(key, value)`** and **`unset_config(key)`** change
  `config.toml`:
  - the candidate is checked before anything is asked, so an `Error`
    goes back to the model and the user is never prompted;
  - the approval panel shows the masked diff and is **always asked**;
  - ghosts are refused;
  - the result carries the reload report.

The four tools form one new deferred group, `config`. Phase 08c2
teaches the prompt to use them, removes `edit_file`'s config.toml
exception, and adds the reload class to the panel.

## Architecture references

- `docs/design/m46-config.md` § 3.6.
- `CLAUDE.md` § "Adding a new AI tool (checklist)". Follow every step
  for each of the four tools. Steps 8 to 10 (the CLAUDE.md table and
  count, the README tables and counts, `APPROVAL_GATED_TOOLS` with the
  README `**⚠**`) are enforced by `tests/doc_truth.rs`.
- 08a1/08a2/08b1:
  - `config::explain::explain` and `KeyDoc`;
  - `config::show::show_lines`;
  - `config::edit::{Edit, plan_edit, write_config_atomically, EditPlan, EditError}`;
  - `config::reference` (the generated reference's row walk).
- **Analogues:**
  - `write_kit` / `delete_kit` in
    `src/daemon/executor/knowledge/kit_writes.rs`: the ghost refusal
    before anything else, the checks before any prompt, then
    `Response::EditFilePrompt { always_asked: true, … }` and
    `file_ops::await_edit_file_response`;
  - the config branch of `edit_file` in
    `src/daemon/executor/file_ops/ops.rs` (`format_edit_reload_report`
    runs `config::daemon_reload()` and renders it with
    `config::format_reload`);
  - the `agents` group, whose approval-gated deferred tools are
    `create_agent` and `delete_agent`.

## Current state (what you cannot cheaply derive)

- `CallKind` has six sub-enum families plus direct variants (see the
  checklist).
  - Add a seventh family, `CallKind::Config(ConfigCall)`, with
    `Find { query }`, `Explain { key }`, `Set { key, value }` and
    `Unset { key }`.
  - It is dispatched by a new
    `src/daemon/executor/dispatch_config.rs`, which matches
    exhaustively with no `_` arm, as the other family modules do.
  - `src/ai/tools/args.rs` gains the four `…Args` structs and
    `impl_tool_args!` lines.
- **Daemon-side code reads config through `config::current()`, never
  `Config::load()`** (CLAUDE.md invariant).
  - The file's text for `show_lines` and `plan_edit` comes from
    `config::config_path()`.
  - A missing file reads as `""`; any other read error is returned to
    the model.
- **`config::edit::mask_secrets` is private.** Expose a `pub fn`
  (for example `masked_text(text) -> String`) so the panel's
  `existing_content` / `new_content` are the masked texts. The panel
  must never receive a literal secret.
- **`config::reference`'s walk already visits every key** with its
  dotted path (`<name>` for a map key), type words and description, to
  render the generated reference.
  - Expose those rows (for example a `pub(crate) fn reference_rows()`
    that the Markdown renderer also uses), so `find_config_keys`
    searches the same list the reference prints.
  - `config_reference_is_generated` must still pass unchanged.
- **Gotcha (M46 06a, and every config test):** `config_path()` derives
  from `HOME`.
  - Executor unit tests hold `crate::test_home()` for the whole test
    body; never `std::mem::forget` its guard.
  - `test_home_guard()` alone does **not** move `HOME`.
  - No test may write under the real `~/.daemoneye`.
- **Gotcha:** `config::daemon_reload()` with no installed
  `ConfigHandle` (a unit test) returns an error. The result then says
  the write succeeded but the reload was refused. Tests assert the
  write and the result's wording, not a successful reload.

## Required behaviour

1. **`find_config_keys(query)`** — a Read tool in group `config`.
   - Split `query` into lowercase words and score each reference row
     by how many words occur in its dotted path or its description.
   - Return up to 20 rows with a score above 0, best first, one per
     line: `path — type — first sentence of the description`.
   - No match returns `no config key matches "<query>"` with a hint to
     try other words.
   - No prompt; ghosts may call it.
2. **`explain_config_key(key)`** — a Read tool in group `config`.
   - Return `explain(key)`'s `KeyDoc` text.
   - Then a `current value:` section: the `show_lines(current(), text, Some(key), false)`
     lines, with `not set` when there are none.
   - An unknown key returns explain's error.
   - Secrets are masked by `show_lines`.
   - No prompt; ghosts may call it.
3. **`set_config(key, value)` and `unset_config(key)`** — Write tools
   in group `config`, added to `APPROVAL_GATED_TOOLS`.
   - **A ghost** is refused first, before any read:
     `Error: a Ghost Shell cannot change the daemon's config (requires
     user approval).`
   - **Plan** with `plan_edit(&config_path(), &current_text, &edit)`:
     - `Invalid` returns `Error: <reason> — config.toml is unchanged.`
       and sends no prompt;
     - `Refused` returns every diagnostic the same way, with no prompt;
     - an empty diff returns `nothing changed`, with no prompt.
   - **Prompt:** `Response::EditFilePrompt` with:
     - `path` = the config path;
     - `operation` = `"edit"`;
     - the masked current and candidate texts;
     - `always_asked: true`.
     A denial or a redirect is the outcome `await_edit_file_response`
     returns, as for `write_kit`.
   - **Write** with `write_config_atomically(path, &current_text, &plan.candidate)`.
     An error is returned to the model.
   - **Then** run `config::daemon_reload()` and return:
     - `Set <key>.` (or `Unset <key>.`);
     - `takes effect: live|restart`;
     - the warnings;
     - the reload report, rendered as `edit_file`'s config path
       renders it. Reuse or share `format_edit_reload_report` rather
       than copying it.
   - **Secrets:**
     - a literal is refused by the core;
     - the refusal, the panel and the result never contain a literal
       secret's value;
     - the `{ env }` and `{ file }` forms pass.
   - Log one `config_edit` event (`session`, `key`, `op`), never the
     value.
4. **The checklist's doc steps for all four tools:**
   - `sre.toml`: one short paragraph naming the `config` group and
     when to load it;
   - CLAUDE.md: the four table rows, and the count line, which becomes
     51 tools: 31 core and 20 deferred;
   - README: the Deferred table row for `config`, the three numbers in
     its prose, and the `**⚠**` on `set_config` and `unset_config`.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`
- `src/ai/tools/defs.rs`, `dispatch.rs`, `args.rs`
- `src/daemon/executor/route.rs`, `src/daemon/executor/mod.rs`,
  `src/daemon/executor/dispatch_config.rs` (new) and its test module
  (new, `dispatch_config_tests.rs` if the tests outgrow the file)
- `src/daemon/executor/file_ops/ops.rs`, only to share
  `format_edit_reload_report`
- `src/config/edit.rs` (the masked-text export),
  `src/config/reference.rs` (the rows export)
- `assets/prompts/sre.toml`, `CLAUDE.md` (the tool table and count
  line only), `README.md` (the AI tools tables and numbers only)
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. `ConfigCall` and the args, so the crate builds with an empty
   dispatcher.
2. `find_config_keys` and `explain_config_key` with their tests.
3. `set_config` and `unset_config` with their tests.
4. The defs, the gate list and the docs, until `tests/doc_truth.rs`
   passes.
5. The gates.

## Acceptance criteria

1. `cargo test --lib -- dispatch_config` passes, with at least 10
   tests covering:
   - **find:** `webhook port` ranks `webhook.port` first; a nonsense
     query gives `no config key matches`;
   - **explain:** an unknown key gives explain's error; a literal
     `api_key` in the test config shows `"<secret>"` and never the
     literal;
   - **set:**
     - an accepted `set_config` sends one `EditFilePrompt` with
       `always_asked: true`, then writes the file and returns
       `takes effect:`;
     - a denial leaves the file byte-identical;
     - an invalid value or an unknown key sends no prompt and leaves
       the file unchanged;
     - a literal secret sends no prompt, and the result does not
       contain the literal;
     - the panel's two contents never contain a literal already in
       the file;
     - a ghost is refused with no prompt;
   - **unset:** `unset_config` removes a key.
2. `cargo test --test doc_truth` passes, so the CLAUDE.md table and
   counts, the README tables and counts, and `APPROVAL_GATED_TOOLS`
   with its `**⚠**` agree with `TOOLS`.
3. `grep -c '^| `\(find_config_keys\|explain_config_key\|set_config\|unset_config\)`' CLAUDE.md`
   prints `4`, and `grep -c '51 tools: 31 core + 20 deferred' CLAUDE.md`
   prints `1`.
4. `cargo test --lib -- config::reference::` passes, so the generated
   reference is unchanged.
5. **Real-HOME check:**
   `touch /tmp/de-08c1-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-08c1-marker`
   prints nothing.
6. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* src/main.rs src/ipc.rs src/ipc_types.rs`
   prints nothing at the end of the phase.
7. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`.
8. After `cargo test`, `pgrep -af '^/home/matt/src/daemoneye/target'`
   prints nothing.

## Test plan

- **`dispatch_config` tests** use the fake `ToolClient` that the
  `write_kit` tests use. It answers the `EditFilePrompt` with approve
  or deny and records the frames.
- Each test holds `crate::test_home()` for its whole body and writes
  its own `etc/config.toml`.
- `tests/doc_truth.rs` holds the docs.

## Authorizations

- **CLAUDE.md and README.md:** the AI-tools table rows, the count line
  and the prose numbers only, which the tool checklist requires and
  `doc_truth` enforces. No other text in either file.
- No new dependencies. No IPC change: the panel is today's
  `EditFilePrompt`.

## Out of scope

- The reload class on the approval panel, the `sre.toml` guidance on
  *when* to reach for a setting, and `edit_file` losing its config.toml
  exception (08c2).
- Secrets set from a prompt (08d).

## Spec

1. **Break down** — read this doc, the CLAUDE.md tool checklist,
   `src/daemon/executor/knowledge/kit_writes.rs` and the public items
   of `src/config/edit.rs`; write a task breakdown into the Update Log.
2. **Implement** — Required behaviour 1–4, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–8.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log

### Update — 2026-12-06 23:30 (started)

Work has begun on the four config AI tools (`find_config_keys`,
`explain_config_key`, `set_config`, `unset_config`) and the `config`
deferred group.

### Update — 2026-12-06 (escalation)

**Lever:** session takeover (assist 1 of 3). The run ended `hard_fail`
(`NoProgressStall`, 60 consecutive read-only turns, 75 turns) having
edited only this doc and the milestone README. The architect implemented
the phase directly.

### Update — 2026-12-06 (review: takeover, done)

- **`CallKind::Config(ConfigCall)`**, the seventh family:
  - its variants are `FindConfigKeys`, `ExplainConfigKey`, `SetConfig`
    and `UnsetConfig`, named for the tools rather than `Find`/`Set`,
    matching the other families;
  - it runs through the four args structs, the dispatch arms, the wire
    and summary arms and `tool_name`;
  - the two read tools are in `should_emit_tool_feedback`.
- **`src/daemon/executor/dispatch_config.rs`** matches exhaustively:
  - `find_config_keys` scores each `config::reference::reference_rows()`
    row. A word in the path counts 2 and a word only in the description
    counts 1; a tie goes to the shorter path. It returns at most 20
    rows.
  - `explain_config_key` returns the `KeyDoc` text plus `current value:`
    from `show_lines` over `config::current()`.
  - `set_config` / `unset_config` go through `change_config`:
    1. a ghost is refused;
    2. `plan_edit`, where a refusal or an empty diff returns with no
       prompt;
    3. `EditFilePrompt` with `config::edit::masked_text` on both texts
       and `always_asked: true`;
    4. `write_config_atomically`;
    5. a `config_edit` event (session, key, op — never the value);
    6. `takes effect:`, the warnings, and the shared
       `format_edit_reload_report`.
- **`config::reference`**: rows are now `ReferenceRow`s that the
  Markdown renderer formats; `reference_rows()` is the walk
  `find_config_keys` searches.
- **`config::edit::masked_text`** = `mask_sensitive(mask_secrets(text))`.
- **Files outside the closed list:**
  - `src/ai/mod.rs` and `src/ai/types/mod.rs` re-export `ConfigCall`,
    as they do the other families;
  - `src/daemon/executor/file_ops/mod.rs` re-exports
    `format_edit_reload_report` so it is shared rather than copied;
  - `src/ai/tools/dispatch_tests.rs` pins the tool table (51/31/20,
    the deferred-group list, the category counts, sample args for the
    round trip), and every tool addition updates it.
- **Left for phase 09:** CLAUDE.md's Key files row listing the
  `dispatch_*.rs` modules does not name `dispatch_config.rs`. This
  phase's authorization covers the tool table only.
- **Evidence:**
  1. `cargo test --lib -- dispatch_config` gave `test result: ok. 10 passed; 0 failed`.
  2. `cargo test --test doc_truth` gave `test result: ok. 14 passed; 0 failed`.
  3. The `grep -c` of the four table rows printed `4`, and the
     `grep -c` of `51 tools: 31 core + 20 deferred` printed `1`.
  4. `cargo test --lib -- config::reference::` gave
     `test result: ok. 5 passed; 0 failed`.
  5. The real-HOME `find -newer /tmp/de-08c1-marker` printed nothing.
  6. The preservation diff-stat printed nothing.
  7. Gates:
     - `cargo fmt --all -- --check` is clean;
     - clippy with `-D warnings` is clean;
     - `cargo test` exits 0, with 16 `test result: ok` and no `FAILED`.
  8. `pgrep -af '^/home/matt/src/daemoneye/target'` printed nothing.
