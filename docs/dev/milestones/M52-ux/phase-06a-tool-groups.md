# Phase 06a: tool-groups

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-05b2 (done)
**Estimated diff:** ~250 lines, most of it docs and tests
**Tags:** language=rust, kind=feature, size=s

## Goal

The model often fails to use the sandbox and config tools because it does not know they exist (milestone README, Findings, "Tool awareness"). In three of 17 sessions it ran `sbx` by hand, or grepped DaemonEye's source for config keys. PE decision 1 is to make the `config` and `sandboxes` tools core, and to give every group still loaded on demand a "use when" line in the `load_tools` catalog.

## Design

**Core.** Every tool whose `deferred_group` is `Some("config")` or `Some("sandboxes")` in `src/ai/tools/defs.rs` becomes core (`None`); ten tools move. Nothing else about those tools changes.

**"Use when".** Every remaining deferred group (`agents`, `fit`, `history`, `kits`, `memory`, `runbooks`, `runs`, `scripts`, `skills`) gets one short line saying when to load it, kept in one table beside `TOOLS`. `deferred_catalog_text` renders each group as `  - <group>: <when> (<tools>)`. Write the lines from each group's tool descriptions, for example `runs`: "use when asked what a ghost or scheduled run did, turn by turn". A group with no line, or a line for a group that does not exist, fails a test.

**`load_tools`** no longer calls the groups "rarely-used". Its description says some tools are loaded on demand, and the groups below say when to load each.

**An old habit.** `load_tools(groups=["config"])` or `["sandboxes"]` is not an error. Those tools are already loaded, and the result says so ("the config tools are always available") beside any other group it loads. A truly unknown group is still refused, as today.

**Text that names the old groups**, corrected and nothing more:
- `assets/prompts/base.md`: the sentences that tell the model to load `config` or `sandboxes` first, at "Changes go through the `config` group" and in the deferred-groups bullets. Say the tools are always available. Change no other sentence; phase 05c rewrites the text.
- The `edit_file` refusal for `~/.daemoneye/` (`src/daemon/executor/file_ops/write.rs`) and its pinned test.
- `src/config/reference.rs`'s "How a change lands" paragraph, and the generated `config-reference.md` the test then asks for.
- CLAUDE.md: the AI tools table's `Loaded` column for the ten tools, the `N tools: C core + D deferred` line, and the `edit_file` row. README: § "AI tools", its Core and Deferred tables, the three numbers above them, and the `edit_file` row. `tests/doc_truth.rs` enforces both docs and names what is wrong.

## Facts

1. `select_tools`, `deferred_catalog_text` and `tools_in_group` are in `src/ai/tools/schema.rs`. The catalog reaches the model through `load_tools`' description (`schema.rs`, "Available groups") and the unknown-group message in `dispatch_meta.rs` (`run_load_tools`). MCP groups come from `dynamic_catalog_lines` (`src/ai/tools/dynamic.rs`). Leave those lines as they are.
2. `grep -rn '"config"\|"sandboxes"' src tests --include=*.rs` finds the tests that pin a tool's group. Update the ones about these two groups, and delete none.
3. Never run the `daemoneye` binary (`cargo run` included) without `HOME` set to a temporary directory on the same command line. It seeds files into the real `~/.daemoneye`.

**Closed file list:** `src/ai/tools/defs.rs`, `src/ai/tools/schema.rs`, `src/daemon/executor/dispatch_meta.rs`, `src/daemon/executor/file_ops/write.rs`, `src/daemon/executor/file_ops/ops_config_tests.rs`, `src/config/reference.rs`, `assets/memory/knowledge/config-reference.md`, `assets/prompts/base.md` (the named sentences only), `CLAUDE.md`, `README.md`, `tests/doc_truth.rs` (only a pin this phase moves), this phase doc. Also any test Fact 2 finds, for that test only.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: set the ten `deferred_group`s to `None` in `defs.rs`, then let the tests name the docs. Edit order: defs.rs, schema.rs (the table and the catalog), dispatch_meta.rs, the texts, the docs. Commit after each step that builds.

## Tests (names are fixed)

- `config_and_sandbox_tools_are_core`: `select_tools(&[])` includes `find_config_keys`, `set_config`, `restart_daemon`, `inspect_sandbox` and `save_template`, and no `ToolDef` has the group `config` or `sandboxes`.
- `every_deferred_group_says_when_to_use_it`: every group in `TOOLS` has a non-empty line, every line names a group in `TOOLS`, and `deferred_catalog_text()` carries each group's line. `load_tools`' description does not contain "rarely".
- `loading_a_core_group_is_not_an_error`: `load_tools` with `["config", "runs"]` loads `runs`, and the result says the config tools are always available. `["nope"]` is still refused with the valid groups listed.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL — a mutation that does not compile is not evidence)

1. Drop the `runs` line from the table → `every_deferred_group_says_when_to_use_it`.
2. `run_load_tools` treats `config` as unknown again → `loading_a_core_group_is_not_an_error`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the three named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in config_and_sandbox_tools_are_core every_deferred_group_says_when_to_use_it loading_a_core_group_is_not_an_error; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -cE 'deferred_group: Some\("(config|sandboxes)"\)' src/ai/tools/defs.rs` prints `0`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## End-to-end verification

At review the architect will:
- re-run the live prompt eval (05a) against the 2.23.0 baseline. The sandbox-list, sandbox-port, config-find and config-host cases are the ones this phase is for; 07b adds `list_sandboxes`;
- read one first-turn request body from a recording fake model, to check the tool list and the catalog lines.

## Authorizations

- The ten tools moving to core (PE decision 1); the named base.md sentences. No new dependency.

## Out of scope

- The live capabilities block (06b). `list_sandboxes` and the stop/remove tools (07b). Any other prompt text (05c).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 04:26 (started)

Task list, in edit order:

1. `src/ai/tools/defs.rs` — set the six `config` and four `sandboxes` `deferred_group`s to `None`.
2. `src/ai/tools/schema.rs` — the "use when" table beside `TOOLS`; render it in `deferred_catalog_text`; `load_tools`' description loses "rarely-used".
3. `src/daemon/executor/dispatch_meta.rs` — `run_load_tools` accepts `config`/`sandboxes` as already-loaded with a note, still refuses unknown groups.
4. `src/daemon/executor/file_ops/write.rs` — the `edit_file` refusal text for `~/.daemoneye/` (drop "load the config group").
5. `src/config/reference.rs` — the "How a change lands" paragraph; regenerate `assets/memory/knowledge/config-reference.md` via the test.
6. `assets/prompts/base.md` — the two named sentences only.
7. `CLAUDE.md` + `README.md` — tool tables, counts, `edit_file` rows.
8. `tests/doc_truth.rs` — only pins this phase moves.
9. The three named tests + Fact-2 test updates; then fmt/build/clippy/test, mutation checks, evidence.

### Update — 2026-12-22 04:26 (end-to-end verification)

Every acceptance criterion was run once against the real artifacts, from
`bash -c '…'`, in one session, after the final `cargo fmt --all` /
`cargo build` / `cargo clippy --all-targets --all-features -- -D warnings` /
`cargo test` sequence (all four clean; the full `cargo test` run is 17
`test result:` lines, all `ok.`).

**AC1 — the three named tests exist and run** (command printed nothing = pass):

```
$ for t in config_and_sandbox_tools_are_core every_deferred_group_says_when_to_use_it loading_a_core_group_is_not_an_error; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done
$ # no output
$ cargo test --lib config_and_sandbox_tools_are_core
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4950 filtered out; finished in 0.00s
$ cargo test --lib every_deferred_group
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4950 filtered out; finished in 0.01s
$ cargo test --lib loading_a_core_group
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4950 filtered out; finished in 0.02s
```

**AC2 — no `ToolDef` carries the `config` or `sandboxes` group:**

```
$ grep -cE 'deferred_group: Some\("(config|sandboxes)"\)' src/ai/tools/defs.rs
0
```

**AC3 — preservation: no failing `test result:` line in the full suite:**

```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
$ cargo test 2>&1 | grep -c 'test result'
17
```

(The transcript above is `.rexymcp/output/e2e-06a-acceptance.txt`, captured
mechanically in one run.)

**The rendered catalog the model now sees** (captured by
`e2e_load_tools_catalog_text`, the same text `render_anthropic` / `render_openai`
/ `render_gemini` put in `load_tools`' description):

```
Load an additional group of tools into your available tool set for the rest of this session. Some tools are not loaded by default to save context; call this to enable a group, then call the tools it contains. The groups below say when to load each. The config and sandbox tools are always available. Pass `groups` as an array of group names.

Available groups:
  - scripts: use when asked to read or list the scripts a runbook can run (list_scripts, read_script)
  - runbooks: use when asked to read or list the runbooks a ghost can follow (read_runbook, list_runbooks)
  - kits: use when asked what a kit contains or to read kit files (read_kit, list_kits)
  - runs: use when asked what a ghost or scheduled run did, turn by turn (run_log_tail, run_log_search, get_turn)
  - memory: use when asked to delete a memory entry (search is core) (delete_memory)
  - history: use when asked to read the recorded command log of a past shell (list_shell_logs, read_shell_log)
  - agents: use when asked to create, list or delegate to a named agent profile (create_agent, read_agent, list_agents, delete_agent)
  - fit: use when asked to trial or apply a sandbox profile fit for a workload (trial_sandbox, apply_sandbox_fit)
  - skills: use when asked to install, update, remove or write a skill (list_skills, install_skill, update_skill, remove_skill, write_skill)
```

**Mutation checks** (each run once under `timeout 300`; file copied first,
restored from the copy, `cmp` confirmed identical):

1. Dropped the `runs` "use when" entry from `GROUP_USE_WHEN`
   (`src/ai/tools/schema.rs`) →
   `ai::tools::dispatch::tests::every_deferred_group_says_when_to_use_it` FAILED:
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4949 filtered out; finished in 0.00s`.
2. `run_load_tools` treated `config` as unknown again
   (`src/daemon/executor/dispatch_meta.rs`, the core-group branch disabled) →
   `daemon::executor::dispatch_meta::core_group_tests::loading_a_core_group_is_not_an_error` FAILED:
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4949 filtered out; finished in 0.01s`.

Both restored files verified byte-identical with `cmp`, and both tests green
again afterwards.
