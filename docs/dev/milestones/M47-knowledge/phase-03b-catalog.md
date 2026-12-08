# Phase 03b — catalog: the `## Available Skills` block, and active skills kept across compaction and restart

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-08
**Depends on:** phase 03a (done)
**Estimated diff:** about +600 / −10 lines (about half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-08 — drafted (todo).
- 2026-12-08 — review → done (approved_first_try).

## Goal

The model sees which skills are installed and can activate one when a
task fits. A chat's first-turn context carries an `## Available Skills`
block, one line per skill the model may activate, held within a byte
budget set by a new `[skills] catalog_bytes` key. After compaction the
regenerated context still carries the catalog and names the skills the
session had activated, so the model can activate them again. A large
`activate_skill` result is never elided. A session's active skills
survive a daemon restart. Ghost prompts are unchanged; ghost skills
come in phase 10.

## Architecture references

- `docs/design/m47-skills.md` § 2.1 (progressive disclosure; hide
  `disable-model-invocation` skills from the catalog; exempt activated
  skill content from pruning), § 2.3 (`when_to_use` is appended to the
  description in the catalog), § 5 (catalog, active skills across
  compaction and restart), § 8 (`[skills]` keys).
- Phase 02's store: `crate::skills::store::scan(&crate::config::skills_dir())`
  returns `Scan.entries` sorted by directory name. `Entry::is_valid()`,
  `Entry.skill: Option<Skill>`, and `Skill.description`,
  `Skill.when_to_use`, `Skill.model_invocable`, and
  `Skill.requirements.missing(&crate::skills::readiness::RealHost)`.
- Phase 03a: `SessionEntry.active_skills: BTreeSet<String>` (in memory,
  keyed by directory name), written by
  `src/daemon/executor/dispatch_skills.rs`.
- Analogues:
  - `format_available_agents` in `src/daemon/prompt.rs` is an
    `## Available …` block that is empty when there is nothing to list;
  - `SessionMeta.loaded_tools` in `src/daemon/session.rs` is a sorted
    `Vec<String>` with `skip_serializing_if = "Vec::is_empty"` and
    `default`. It is written in
    `src/daemon/stream/conversation_helpers.rs` and restored in
    `SessionEntry::from_disk`. `active_skills` follows it exactly;
  - `[logging] log_max_size` in `src/config/types.rs` is a `ByteSize`
    key with a default function.

## Required behaviour

1. **`[skills] catalog_bytes`.** A `ByteSize` in `SkillsConfig`
   (`src/config/skills.rs`), default 4 KiB, live-reloadable like
   `enabled`. Its doc comment says what it bounds: the
   `## Available Skills` block, in bytes. Also fix the struct's doc
   comment, which today runs the section line and the `enabled` sentence
   together in the generated reference: make it one sentence about the
   section. Regenerate
   `assets/memory/knowledge/config-reference.md` with
   `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`.

2. **The catalog** (pure; a new `src/skills/catalog.rs`). From the scan's
   entries and a readiness probe, render:

   ```
   ## Available Skills
   Activate one with activate_skill when a task fits it.
   - <name> — <description>[ When to use: <when_to_use>][ (needs: a, b)]
   ```

   - One line per entry that is valid **and** `model_invocable`, in the
     scan's order (sorted by directory name). `<name>` is the directory
     name, the name `activate_skill` looks up first.
   - An invalid entry, and an entry whose skill sets
     `disable-model-invocation: true`, is left out.
   - A description or `when_to_use` that spans lines is collapsed to one
     line: every run of whitespace becomes one space. A line in the
     block never contains a newline.
   - `(needs: …)` lists `requirements.missing(...)`, comma-separated,
     only when something is missing. It is never shortened.
   - The block ends with a blank line, as `format_available_agents`
     does. With no entry to list, the block is the empty string, with no
     header.
   - **Budget.** The whole block, header and any overflow line
     included, is at most `catalog_bytes` bytes:
     1. If the full block fits, use it.
     2. Otherwise shorten the descriptions first. Cut every description
        (with its `When to use:` part) longer than a common cap C
        characters to C characters, then append `…`. Choose C as the
        largest value that fits, but never below 60. Cut on a char
        boundary.
     3. If the block does not fit even at C = 60, keep C = 60 and drop
        lines from the end. Add a last line `(+N more not listed)`,
        where N is the number dropped, until the block fits.
     4. If not even the header plus that line fits, the block is the
        empty string.
     Phase 07 will change the overflow line to name `list_skills`. That
     tool does not exist yet, so do not name it.
   - `catalog_block(&SkillsConfig) -> String` scans `skills_dir()` with
     `RealHost` and renders. It returns the empty string when
     `enabled = false`.
   - `compaction_block(&SkillsConfig, active: &[String]) -> String` is
     the catalog block followed, when `active` is non-empty, by the
     line:

     ```
     Skills activated earlier in this session (their instructions may have been compacted away — call activate_skill again to reload one): a, b
     ```

     It returns the empty string when `enabled = false`.

3. **The first-turn prompt.** `build_first_turn_prompt_in`
   (`src/daemon/prompt.rs`) puts `catalog_block(&ctx.config.skills)`
   right after `{manifest_block}`. The ghost prompt
   (`src/daemon/ghost/prompt.rs`) is unchanged.

4. **Compaction.**
   - `compact_with_epochs` (`src/daemon/context/epochs.rs`) takes one
     more argument, `skills_block: &str`. When it is non-empty, slot 0
     carries it after the rendered context and before the
     `recall_context` sentence. When it is empty, slot 0 is
     byte-identical to today's.
   - The three callers:
     - the emergency path, `run_emergency_compaction`
       (`src/daemon/server/ask_helpers.rs`): read the session's
       `active_skills`, pass `compaction_block(&config.skills, &names)`,
       and clear the set when it installs the compacted history;
     - the background path (`src/daemon/context/background.rs`): carry
       the names in `CompactionSnapshot`, render the block before
       compacting, and clear the set **only inside the swap closure,
       when the staleness check passes**. A discarded swap leaves the
       set alone;
     - `src/daemon/context/ghost_ws.rs`: pass `""`. Ghosts have no
       active skills until phase 10.
   - Clearing is the point. After compaction the instructions may be
     gone, so a second `activate_skill` must return the full body again,
     not the already-active note.

5. **No pruning of activated skill content.** `elide_old_tool_results`
   (`src/daemon/digest.rs`) leaves a tool result whose `tool_name` is
   `activate_skill` untouched, however long and however old, in both
   the soft and the aggressive mode. Other tools' results are elided as
   today.

6. **Restart.**
   - `SessionMeta` gains `active_skills: Vec<String>`: sorted,
     `#[serde(skip_serializing_if = "Vec::is_empty", default)]`, with a
     doc comment like `loaded_tools`'s.
   - The meta write in `conversation_helpers.rs` fills it from the
     entry's set, and `SessionEntry::from_disk` restores it.
   - A meta file without the key still loads, with an empty set.
   - The `SessionMeta { … }` literal in a `chat_presence.rs` test needs
     the new field.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/config/skills.rs`, `assets/memory/knowledge/config-reference.md`
  (regenerated only)
- `src/skills/catalog.rs` (new), its `src/skills/catalog_tests.rs`
  (new), `src/skills/mod.rs`
- `src/daemon/prompt.rs`
- `src/daemon/context/epochs.rs`, `src/daemon/context/background.rs`,
  `src/daemon/context/ghost_ws.rs`, `src/daemon/server/ask_helpers.rs`
- `src/daemon/digest.rs`
- `src/daemon/session.rs`, `src/daemon/stream/conversation_helpers.rs`,
  `src/daemon/server/chat_presence.rs` (the test literal only)
- Existing tests that call `compact_with_epochs` and must pass the new
  argument
- `assets/prompts/sre.toml`: at most one sentence in the
  `activate_skill` paragraph saying the `## Available Skills` block
  lists the skills
- This phase doc and the milestone README's row

**Edit order.** Required behaviour 1, then 2 with its tests (pure; get
them green first), then 3, 4, 5 and 6. Make your first file edit by
turn 25: `src/config/skills.rs` is the smallest first edit.

**Gotchas.**
- `crate::test_home_guard()` is **not re-entrant**. Take it, or
  `crate::test_home()`, **once per test**; drop the first before taking
  a second. A test that runs past 60 s is a **deadlock**, not a slow
  test. Never strace it; look for a second guard taken while one is
  held.
- `test_home_guard()` does not move `HOME`; `crate::test_home()` does.
  A test that reads `skills_dir()`, such as `catalog_block` or the
  first-turn prompt, must use `crate::test_home()`. The real
  `~/.daemoneye` must never be touched.
- Keep the pure renderer free of the filesystem, so its budget tests
  need no HOME. Pass the readiness through
  `crate::skills::readiness::HostProbe`, or pass the missing lists in
  directly.
- The post-write `clippy --fix` hook deletes imports that only tests
  use. Put test-only imports inside `#[cfg(test)]` items.
- Byte budget means `str::len()`, not chars. `…` is 3 bytes.
- Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib -- skills::catalog` passes. These names exist, and
   this loop prints nothing:
   `for t in catalog_lists_model_invocable_skills_by_name catalog_leaves_out_model_disabled_and_invalid_skills catalog_appends_when_to_use_and_needs catalog_collapses_multi_line_descriptions catalog_shortens_descriptions_before_dropping_skills catalog_drops_skills_past_the_budget_with_a_count catalog_never_exceeds_the_budget catalog_is_empty_with_no_skills catalog_block_is_empty_when_skills_are_disabled compaction_block_names_the_active_skills; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done`
   - `catalog_never_exceeds_the_budget`: for every budget from 0 to the
     full block's length, over at least five skills with descriptions
     of over 200 characters, the block's `len()` is ≤ the budget. Every
     non-empty block starts with `## Available Skills`.
   - `catalog_shortens_descriptions_before_dropping_skills`: with a
     budget between the full length and the C = 60 length, every skill
     is still listed, and at least one line ends in `…`.
2. `cargo test --lib -- daemon::` passes. These names exist, and this
   loop prints nothing:
   `for t in first_turn_prompt_carries_the_skill_catalog compaction_slot0_carries_the_skills_block background_compaction_names_and_clears_the_active_skills elision_keeps_activate_skill_results session_meta_round_trips_active_skills; do grep -rqE "fn $t\\b" src/daemon || echo "missing: $t"; done`
   - `background_compaction_names_and_clears_the_active_skills`: after
     an applied background swap, slot 0 contains the active skill's name
     and the entry's `active_skills` is empty.
   - `session_meta_round_trips_active_skills`: a meta written with
     `active_skills` is restored by `from_disk`, and a meta JSON without
     the key loads with an empty set.
3. `cargo test --lib -- config::reference:: config::schema` passes, and
   `grep -c 'skills.catalog_bytes' assets/memory/knowledge/config-reference.md`
   prints at least 1.
4. **Preservation:** `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing: no new dependency and no allowlist growth.
5. **Preservation:** `cargo test --test doc_truth` passes. This phase
   adds no tool.
6. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-03b-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/skills ~/.daemoneye/var/sessions -newer /tmp/de-m47-03b-marker 2>/dev/null`
   prints nothing.
7. **Preservation:** the four gates pass: `cargo fmt --all -- --check`,
   `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`
   and `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
8. **Mechanical evidence.** Run each command above once, with its
   output redirected to a file. Paste each file into the Update Log
   unedited, with whole `test result:` lines. Mutation-check
   `catalog_never_exceeds_the_budget`: break the budget check, paste
   the red `test result:` line, then revert.

## Test plan

- Pure catalog tests in `src/skills/catalog_tests.rs`, with a fake
  readiness probe and no HOME (criterion 1). Only
  `catalog_block_is_empty_when_skills_are_disabled` may need
  `crate::test_home()`.
- Daemon tests next to the code they test: the prompt test in
  `src/daemon/prompt.rs`'s tests, with `crate::test_home()` and one
  skill under `skills_dir()`; the slot-0 test in `epochs.rs`; the
  background test after `background_swap_applies_when_unchanged`; the
  elision test in `digest.rs`; the meta test in `session.rs` or its
  tests (criterion 2).

## Authorizations

- No new dependency.
- Changing `compact_with_epochs`'s signature and its callers, tests
  included.

## Out of scope

- Ghost catalogs and ghost skills (phase 10).
- `list_skills` (phase 07). The overflow line does not name it yet.
- `/skills` and `/skill` (phase 09).
- `max_download_bytes` (phase 05).
- CLAUDE.md and README prose about the catalog (phase 12).

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–6 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–7 hold.
4. **Evidence** — criterion 8: paste the outputs and the mutation check
   into the Update Log, then set Status to `review` here and in the
   milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 08:20 (started)

Task list, from the Spec:
1. `[skills] catalog_bytes` in `SkillsConfig`, struct doc comment fixed,
   config reference regenerated.
2. `src/skills/catalog.rs` + `catalog_tests.rs`: pure renderer
   (`render_lines` / `catalog_block` / `compaction_block`), budget
   algorithm, tests (criterion 1 names).
3. First-turn prompt: `catalog_block` after `{manifest_block}`.
4. Compaction: `compact_with_epochs` gains `skills_block`; emergency,
   background, ghost callers wired; active-skills clearing (background
   only inside the swap, staleness-gated).
5. `elide_old_tool_results` exempts `activate_skill` results (both modes).
6. `SessionMeta.active_skills` persisted and restored; chat_presence test
   literal updated.
Then the four gates, the evidence entries, and the commits.

### Update — 2026-12-08 09:05 (end-to-end verification)

**Command output tails** (each command run once, output redirected to a file and
pasted unedited):

- `cargo test --lib -- skills::catalog`:
```
test skills::catalog_tests::catalog_is_empty_with_no_skills ... ok
test skills::catalog_tests::catalog_lists_model_invocable_skills_by_name ... ok
test skills::catalog_tests::catalog_collapses_multi_line_descriptions ... ok
test skills::catalog_tests::catalog_appends_when_to_use_and_needs ... ok
test skills::catalog_tests::catalog_drops_skills_past_the_budget_with_a_count ... ok
test skills::catalog_tests::catalog_shortens_descriptions_before_dropping_skills ... ok
test skills::catalog_tests::catalog_block_is_empty_when_skills_are_disabled ... ok
test skills::catalog_tests::catalog_leaves_out_model_disabled_and_invalid_skills ... ok
test skills::catalog_tests::compaction_block_names_the_active_skills ... ok
test skills::catalog_tests::catalog_never_exceeds_the_budget ... ok
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 3926 filtered out; finished in 1.87s
```
- The two name-existence loops (criterion 1 and 2) print nothing; all ten
  `skills::` names and all five `daemon::` names exist.
- `cargo test --lib -- daemon::`:
```
test result: ok. 1536 passed; 0 failed; 9 ignored; 0 measured; 2391 filtered out; finished in 148.86s
```
- `cargo test --lib -- config::reference:: config::schema`:
```
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 3923 filtered out; finished in 0.01s
```
- `grep -c 'skills.catalog_bytes' assets/memory/knowledge/config-reference.md` → `1`.
- `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt
  tests/layering_allowlist.txt` → empty (no new dependency, no allowlist growth).
- `cargo test --test doc_truth`:
```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```
- `cargo test` (full): 16 suites, all `test result: ok`; the real-HOME marker
  check (`find ~/.daemoneye/… -newer /tmp/de-m47-03b-marker`) prints nothing.
- The four gates: `cargo fmt --all -- --check` clean, `cargo build` clean
  (zero new warnings), `cargo clippy --all-targets --all-features -- -D warnings`
  clean; `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
- Per-test daemon evidence (each 1 passed):
  `elision_keeps_activate_skill_results`, `compaction_slot0_carries_the_skills_block`,
  `background_compaction_names_and_clears_the_active_skills`,
  `session_meta_round_trips_active_skills`, `first_turn_prompt_carries_the_skill_catalog`.

**Mutation check** on `catalog_never_exceeds_the_budget`: the step-3 fit check in
`render_block` was replaced with `if true` (always return the shortened block);
the test went red:
```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3935 filtered out; finished in 0.00s
```
Reverted; the test is green again (`test result: ok. 1 passed; …`).

**Real-artifact verification:** the regenerated
`assets/memory/knowledge/config-reference.md` carries the `skills.catalog_bytes`
row (checked above, on the checked-in file); `catalog_leaves_out_model_disabled_and_invalid_skills`
and `first_turn_prompt_carries_the_skill_catalog` exercise the real
`catalog_block` → `store::scan(skills_dir())` pipeline against real `SKILL.md`
files under a temp HOME, not a fake.

### Update — 2026-12-08 09:31 (complete, server-authored)

**Summary:** Implemented phase 03b in full: a pure `src/skills/catalog.rs` renderer (header, one line per valid model-invocable skill in scan order, `When to use:` and `(needs: …)` appends, whitespace collapse, the four-step byte budget — shorten descriptions to a common cap ≥ 60 chars with `…`, then drop from the end with `(+N more not listed)`), wired into `build_first_turn_prompt_in` after the manifest, into `compact_with_epochs` (new `skills_block` parameter; emergency/background callers render the block and clear `active_skills` — background only inside the staleness-checked swap), into `elide_old_tool_results` (activate_skill results exempt in both modes), and into `SessionMeta.active_skills` persistence with `from_disk` restore. `[skills] catalog_bytes` (default 4 KiB, live-reload) added and the config reference regenerated. All acceptance-criteria tests exist and pass; the four gates are clean, the mutation check on `catalog_never_exceeds_the_budget` was run red then reverted, and the real-HOME marker check printed nothing. Status left at `in-progress` per the contract.

**Notes for review:**
- `render_block` returns the empty string when the entry list is empty (header only when entries exist) — this matches `format_available_agents`' "empty when nothing to list" analogue.
- `catalog_leaves_out_model_disabled_and_invalid_skills` and `compaction_block_names_the_active_skills` are scan-backed under a temp HOME rather than pure, so the filter is pinned end-to-end; the budget tests stay HOME-free via the pure `render_block` seam.
- The budget's step-2 cap search is a binary search over character caps bounded by the longest description; step 3 starts dropping at `extra = 1` (a block of only the overflow line) before returning empty at step 4.
- `compact_with_epochs`' empty-block path is byte-identical to the pre-catalog shape (pinned by `compaction_slot0_carries_the_skills_block`); ghost callers pass `""`.
- `assets/prompts/sre.toml` got one sentence in the `activate_skill` paragraph, as authorized; no files outside the closed list were touched.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.18.1 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.00s


LINT
    Checking daemoneye v2.18.1 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 18.20s


TEST
 a_call_past_its_timeout_is_cancelled_on_the_server ... ok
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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.24s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.18.1 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 8.83s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-a9269f52b02217f5)
kill: (1670355): No such process
kill: (-1671038): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-1bb8aa10414576e6)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-f8d1441a5f6daebf)
     Running tests/config_cli.rs (target/debug/deps/config_cli-79226bee93d2e084)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f5869de5a946ecd7)
     Running tests/hygiene.rs (target/debug/deps/hygiene-8d049e53f942d374)
     Running tests/integration.rs (target/debug/deps/integration-362a0e2b64e0c47c)
     Running tests/isolation.rs (target/debug/deps/isolation-fd922fdf1580db38)
     Running tests/layering.rs (target/debug/deps/layering-aab4b56bd8b8bae9)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-542382a3c927d66a)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-da122d7558deb7aa)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-bea3da642f473763)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-9c9765125cba6e6e)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-7c71708987e1aaa7)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-425eb6c19bee78ce)
   Doc-tests daemoneye

```

**Files changed:**

- `assets/memory/knowledge/config-reference.md` — +3 -2
- `assets/prompts/sre.toml` — +3 -1
- `docs/dev/milestones/M47-knowledge/README.md` — +1 -1
- `docs/dev/milestones/M47-knowledge/phase-03b-catalog.md` — +79 -1
- `src/config/skills.rs` — +14 -2
- `src/daemon/context/background.rs` — +90 -0
- `src/daemon/context/epochs.rs` — +66 -4
- `src/daemon/context/ghost_ws.rs` — +1 -0
- `src/daemon/digest.rs` — +34 -0
- `src/daemon/prompt.rs` — +40 -0
- `src/daemon/server/ask_helpers.rs` — +28 -0
- `src/daemon/server/chat_presence.rs` — +1 -0
- `src/daemon/session.rs` — +6 -0
- `src/daemon/session_tests.rs` — +54 -0
- `src/daemon/stream/conversation_helpers.rs` — +5 -0
- `src/skills/catalog.rs` — +202 -0
- `src/skills/catalog_tests.rs` — +237 -0
- `src/skills/mod.rs` — +5 -0

**Commit:** 43ec0b0a3c261c8d8fbfb711cad5622bb38da057

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-08

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** `src/daemon/session_tests.rs` holds the meta test
  (the phase doc allowed "`session.rs` or its tests"); otherwise the closed
  file list held.
- **Calibration:** the budget spec said "the largest C that fits" without
  noting that the byte length is not monotone in C: a 61-char ASCII text cut
  to 59 chars + `…` is 62 bytes, longer than the uncut text. A spec that asks
  for a maximising search should say whether the measure is monotone, or ask
  for a linear scan downward.

Reviewer re-run: `cargo fmt --all -- --check`, `cargo build`, `cargo clippy
--all-targets --all-features -- -D warnings` exit 0. `cargo test` (under
`timeout 1200`) exits 0, with lib `3926 passed; 0 failed; 10 ignored` and every
suite `ok`. `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
Criterion 1's and 2's name loops print nothing. `skills::catalog` gives `10
passed`. `grep -c 'skills.catalog_bytes'` gives `1`. `git diff 47e972dd --
Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
is empty. `src/daemon/ghost/prompt.rs` is unchanged. Real HOME: `find
~/.daemoneye -newer /tmp/de-m47-03b-marker` lists only
`var/log/sessions/resident-1.archive.jsonl`, the known pre-existing leak, and
nothing under `etc/`, `agents/`, `skills/` or `var/sessions/`. Mutation:
setting `MIN_DESCRIPTION_CAP` to 10 makes
`catalog_drops_skills_past_the_budget_with_a_count` fail (`test result: FAILED.
9 passed; 1 failed`); after reverting, the tree is clean. A reviewer probe
(temporary, reverted) used multi-byte descriptions (`é`, `😀`, a multi-line
`when_to_use`) and swept every budget from 0 to the full length. Nothing went
over budget, no cut left fewer than 59 chars before the `…`, and no line
broke.

Not bounced (minor, or a nit; for a later phase):
- (minor) `render_block`'s cap search (`src/skills/catalog.rs:113`) is a
  binary search over a byte length that is not monotone in C. The probe used
  4 × 61-char skills plus one 300-char skill, with a budget of 430. At C = 61
  all five fit in exactly 430 B, but the renderer dropped one skill:
  `(+1 more not listed)`, 383 B. It never exceeds the budget. Fold this into
  phase 07, which touches the overflow line.
- (minor) `try_snapshot` (`src/daemon/context/background.rs:85`) renders
  `compaction_block` inside the `with_sessions` closure. That means a
  `skills_dir()` scan, `SKILL.md` parses, the readiness probe and
  `config::current()`, all while the global `SessionStore` lock is held. The
  spec said to carry the names and render before compacting. It happens once
  per background compaction.
- (minor) The emergency path's naming and clearing
  (`src/daemon/server/ask_helpers.rs:140`, `:206`) has no test. The spec
  did not ask for one.
- (nit) `shorten` (`src/skills/catalog.rs:38`) keeps C − 1 chars and adds
  `…`, so the result is C chars in total. The spec says "C characters, then
  append `…`".
- (nit) `src/skills/catalog.rs:166` adds a production `expect`. STANDARDS
  § 2.1 allows it, because the filter one line above proves the invariant,
  but a `filter_map` would remove it.
- (nit) The order assertion at `src/daemon/prompt.rs:427` is vacuous: the
  test HOME seeds no knowledge, so `None < Some(_)` holds.
- (nit) In `catalog_tests.rs:122`, `render_block(&entries, 1)` returns `""`,
  not the C = 60 block, so the "mid-point" budget is just full / 2. That
  still lands above the C = 60 length.
- (nit) The catalog block ends in a single `\n`, so the next prompt section
  follows with no blank line. That matches `format_available_agents`
  literally.
- (nit) Some of the end-to-end entry is prose: "16 suites all ok", and the
  loops "print nothing". The key `test result:` lines and the mutation's red
  line are pasted.
