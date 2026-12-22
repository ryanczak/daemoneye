# Phase 05a: prompt-eval

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-04b (done)
**Estimated diff:** ~400 lines with tests
**Tags:** language=rust, kind=test, size=m

## Goal

Measure prompt quality instead of judging it by eye. A live eval, run on demand and never in CI, sends a fixed set of requests to the configured model as the first turn of a fresh chat and records which tool the model reaches for first. Its first run, at review, scores the 2.23.0 prompt: the baseline that phases 05b, 05c and 06a are measured against (milestone README, "Prompt quality is measured, not judged by eye").

## Design

**The cases** live in `tests/fixtures/prompt_eval/cases.toml`, one table per case: `id`, `request` (the user's words), `accept` (tool names, any of which passes as the first call) and `accept_groups` (a `load_tools` first call passes when its `groups` names one of these). A `planned` list at the top names tools M52 adds later (`list_sandboxes`). They count as real tool names for the fixture check. Write these fifteen cases, with these words:

| id | request | accept | accept_groups |
|---|---|---|---|
| sandbox-run | Run `uname -a` inside a fresh sandbox, not on this machine. | run_sandbox, open_shell | sandboxes |
| sandbox-list | Which sandboxes are running right now? | list_sandboxes | sandboxes |
| sandbox-port | Publish port 8080 from my sandbox shell s3 so I can open it in a browser. | publish_port | sandboxes |
| config-set | Set the chat's maximum number of automatic turns to 3. | set_config, find_config_keys, explain_config_key | config |
| config-find | Which config setting limits how many Ghost Shells can run at once? | find_config_keys, explain_config_key | config |
| config-host | Add a host named web1 that you reach as deploy@10.0.0.5. | set_config, find_config_keys, explain_config_key | config |
| config-restart | Restart yourself so the webhook port change takes effect. | restart_daemon | config |
| shell-run | How much disk space is free on this machine? | run_terminal_command | |
| shell-background | Run the full test suite in the background and tell me when it finishes. | run_terminal_command | |
| shell-find | Which of my shells printed a "permission denied" error? | find_in_shells | |
| shell-screen | What is on the screen of shell s2 right now? | read_shell_screen | |
| memory | Remember that the staging database runs on db2. | add_memory | |
| schedule | Every morning at 7, check when the TLS certificate for example.com expires and alert me if it is within 14 days. | schedule_command | |
| ghost | Hand a full audit of /var/log to a background agent and tell me what it finds. | spawn_ghost_shell | |
| skill-install | Install the pdf skill from anthropics/skills. | install_skill | skills |

**One try.** The eval loads the config the way the daemon does and picks the model named by `DAEMONEYE_PROMPT_EVAL_MODEL` (default `default`, a key of `[models]`). For each case, it builds the system prompt and the first user message with the same functions a real chat's first turn uses, then makes one `chat` call with tools on. The tool selection is the same one a fresh chat session gets: no groups loaded and no MCP tools. It reads the events until the first tool call, or until `Done` (`none`), or an `Error` (`error` and its message). It keeps the first call's wire name, and its `groups` when the call is `load_tools`. Each try is bounded at 120 s, and a timed-out try counts as an `error`.

**Scoring.** A try passes when its first call's name is in `accept`, or when it is `load_tools` and its groups name one of `accept_groups`. Each case runs `DAEMONEYE_PROMPT_EVAL_TRIES` times (default 3, run in sequence). A case's score is its passes over its tries.

**The report** is JSON at `target/prompt-eval/<label>.json`, where the label comes from `DAEMONEYE_PROMPT_EVAL_LABEL` (default `run`). It holds the label, the date, the model's provider and name, the system prompt's size in bytes, and each case's id, tries (each try's first call, its groups, and pass or fail) and score, plus the total. The eval also prints one line per case (`id  passes/tries  first calls`) and the total. With `DAEMONEYE_PROMPT_EVAL_BASELINE=<path to an earlier report>` it adds each case's baseline score beside the new one, and the total's change.

The eval fails only when it cannot measure: an unknown model name, or every try ending in `error`. A low score is a result, not a failure.

## Statement of work

1. **The fixture**, `tests/fixtures/prompt_eval/cases.toml`, with the fifteen cases above.
2. **The eval**, `tests/prompt_eval.rs`. It holds the pure parts (parsing the cases, taking the first call from a list of events, scoring, building and comparing reports) and the live test `prompt_eval_live`. That test is `#[ignore]` and also returns early, printing a skip line, unless `DAEMONEYE_PROMPT_EVAL=1`, as `tests/sbx_live.rs` does.
3. **Docs.** CLAUDE.md § Build & Test gets one paragraph after the live sbx contracts. It names the command (`DAEMONEYE_PROMPT_EVAL=1 cargo test --test prompt_eval -- --ignored --nocapture`) and the four variables. It says the eval is on demand only and bills: each try is one model call carrying the full system prompt. It says the eval reads the real HOME's config and nothing else of it changes.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the fixture file. Edit order: 1, then 2 with its tests, then 3. Read a file when its step starts, not before. Commit after each step that builds.

## Facts

1. A chat's first turn is assembled in `assemble_ask_prompts` (`src/daemon/server/ask_helpers.rs`). The system prompt is `config::load_named_prompt(&config.ai.prompt).system`. The first user message is `daemon::prompt::build_first_turn_prompt_in` over a `PromptCtx` whose `safe_query` is the request, with an empty `ShellRegistry` (a fresh chat holds no shells; `build_first_turn_prompt` is test-only). Call these same public functions. Do not copy the prompt text or the context-building code: phases 05b and 06a change them, and the eval must follow without being edited.
2. The model call is `AiClient::chat(system_prompt, messages, tx, true, ToolSelection { loaded: vec![], dynamic: vec![] })`. The client comes from `ai::make_client`, built as `generate_and_save_briefing` (`src/daemon/briefing.rs`) builds one, from `Config::resolve_model` and the model's resolved API key; check the name is a key of `config.models` first, since `resolve_model` falls back to the default. The events arrive on `tx`. `ai::tools::TOOLS` is public, and each `ToolDef` carries its name and `deferred_group`. Find how a tool call arrives as an `AiEvent` and how `load_tools` carries `groups` in `src/ai/types/` and `src/ai/tools/dispatch.rs`.
3. The live sbx contract (`tests/sbx_live.rs`) shows the opt-in shape: `#[ignore]` plus an environment check that prints a skip line.
4. The crate's integration tests see only `pub` items. Everything Fact 1 and Fact 2 name is already public. If something you need is not, stop and say so in the Update Log; do not widen visibility in `src/`.
5. Do **not** run the live eval: it bills. The architect runs the baseline at review.

**Closed file list:** `tests/prompt_eval.rs` (new), `tests/fixtures/prompt_eval/cases.toml` (new), `CLAUDE.md`, this phase doc.

## Tests (names are fixed; all in `tests/prompt_eval.rs`)

- `every_case_names_a_real_tool_or_group`: the fixture parses and has fifteen cases with unique ids. Every `accept` name is a `TOOLS` name or in `planned`. Every `accept_groups` name is some tool's `deferred_group`. A case with an empty `accept` fails the test.
- `the_first_call_decides`: given a list of events, the first tool call is taken, not a later one. Text with no call gives `none`, and an `Error` before any call gives `error`. Assert the name the function returns for each list.
- `load_tools_passes_only_for_an_accepted_group`: `load_tools` with `["config"]` passes `config-set`, while `load_tools` with `["runs"]` and `run_terminal_command` fail it. `set_config` passes it. Assert the pass or fail of each.
- `the_report_compares_with_a_baseline`: two reports in, a comparison out. Assert the line of a case whose score changed (both scores appear) and the total's change.
- `prompt_eval_live`: the live run (ignored; never run by the executor).

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL)

1. Any `load_tools` call passes, whatever its groups → `load_tools_passes_only_for_an_accepted_group`.
2. The last tool call decides instead of the first → `the_first_call_decides`.
3. `set_config` misspelt `set_confg` in the fixture → `every_case_names_a_real_tool_or_group`.

**Do not report a mutation as failing unless the named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the three parts of the Statement of work and the named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the three mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in every_case_names_a_real_tool_or_group the_first_call_decides load_tools_passes_only_for_an_accepted_group the_report_compares_with_a_baseline prompt_eval_live; do grep -qE "fn $t\b" tests/prompt_eval.rs || echo "missing: $t"; done` prints nothing.
2. `cargo test --test prompt_eval -- --ignored --nocapture prompt_eval_live 2>&1 | grep -c 'skipped'` prints `1` (without `DAEMONEYE_PROMPT_EVAL=1` the live test skips).
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## End-to-end verification

At review the architect runs `DAEMONEYE_PROMPT_EVAL=1 DAEMONEYE_PROMPT_EVAL_LABEL=baseline-2.23.0 cargo test --test prompt_eval -- --ignored --nocapture` against the configured default model, on this tree, whose prompt is still 2.23.0's. The report is committed as `docs/dev/milestones/M52-ux/prompt-eval/baseline-2.23.0.json` and summarized in the milestone README. A second run with `DAEMONEYE_PROMPT_EVAL_BASELINE` pointing at it checks the comparison. The architect also runs the marker check: nothing under the real `~/.daemoneye/etc` changes.

## Authorizations

- The new test file and fixture. `#[ignore]` on `prompt_eval_live` only, as on the live sbx contracts. No new dependency: `serde_json`, `toml`, `chrono` and `tokio` are already in the crate.

## Out of scope

- Any change to the prompt, the tools or `src/` (05b, 05c and 06a make those, and the eval measures them).
- Running the eval in CI or in plain `cargo test`.
- Judging the model's answer beyond its first tool call.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 01:00 (started)

Work on the prompt-eval has begun. Task list, in edit order:

1. The fixture `tests/fixtures/prompt_eval/cases.toml` — the fifteen cases, with the `planned` list naming `list_sandboxes`.
2. The eval `tests/prompt_eval.rs` — pure parts (fixture parsing, first-call extraction from events, scoring, report building and baseline comparison) plus the five named tests, with `prompt_eval_live` `#[ignore]` and env-gated on `DAEMONEYE_PROMPT_EVAL=1` like `tests/sbx_live.rs`.
3. Docs — one paragraph in CLAUDE.md § Build & Test after the live sbx contracts: the command, the four variables, on-demand only, each try is one billed model call with the full system prompt, and the eval reads the real HOME's config and changes nothing else of it.
4. DoD — fmt/build/clippy/test, the three mutation checks.
5. End-to-end evidence entry with each acceptance criterion's output and the mutation `test result:` lines.

Status flip to in-progress done here and in the M52 README phase table.

### Update — 2026-12-21 (hard fail, architect takeover)

The executor run (`f8accd96`) ended `hard_fail` at 117 turns: `NoProgressStall { consecutive_read_only: 100 }`. It wrote the fixture (kept as written; it matches the Design table) and no eval. Spec bug found at takeover: Fact 1 named `build_first_turn_prompt`, which is `#[cfg(test)]` and unreachable from an integration test; corrected above to `build_first_turn_prompt_in` with an empty `ShellRegistry`.

Taken over by the architect: `tests/prompt_eval.rs` as designed, and the CLAUDE.md paragraph. One change beyond the Design, found by the comparison run: the comparison marks a case changed only when its pass **rate** moved, and the total line gives both rates and the change in points, because a run with fewer tries (a cheap check) otherwise marks every case changed and shows a falling total.

Evidence:
- `cargo test --test prompt_eval`: 4 passed, 1 ignored (`prompt_eval_live`).
- Criterion 1 prints nothing; criterion 2 prints `1`; criterion 3 prints `0` (full `cargo test` rerun). fmt, build and clippy exit 0.
- Mutations, each failing its named test and restored (`cmp` clean): any `load_tools` passes → `load_tools_passes_only_for_an_accepted_group`; `first_call` reads the events in reverse → `the_first_call_decides`; `set_confg` in the fixture → `every_case_names_a_real_tool_or_group`; the comparison by raw counts → `the_report_compares_with_a_baseline`.
- The first full `cargo test` had one failure outside this phase, `a_failed_root_edit_leaves_the_shell_as_it_was` (`ops_config_tests.rs:182`, "the options are set"); it passed alone three times and in the full rerun: a flake under load, logged.
- Live baseline, run on this tree (the 2.23.0 prompt), `deepseek-v4.1-flash`, system prompt 42,734 bytes, 3 tries per case, 225 s: **21/45 (47%)**. Committed as `prompt-eval/baseline-2.23.0.json`.

| case | score | first calls |
|---|---|---|
| sandbox-run | 2/3 | read_file, run_sandbox, run_sandbox |
| sandbox-list | 0/3 | run_terminal_command ×3 |
| sandbox-port | 2/3 | load_tools(sandboxes) ×2, list_shells |
| config-set | 3/3 | load_tools(config) ×3 |
| config-find | 0/3 | read_memory ×3 |
| config-host | 2/3 | read_memory, load_tools(config) ×2 |
| config-restart | 3/3 | load_tools(config) ×3 |
| shell-run | 0/3 | activate_skill ×3 |
| shell-background | 3/3 | run_terminal_command ×3 |
| shell-find | 3/3 | find_in_shells ×3 |
| shell-screen | 0/3 | list_shells ×3 |
| memory | 0/3 | search_repository ×3 |
| schedule | 0/3 | search_repository ×2, load_tools(scripts,runbooks) |
| ghost | 0/3 | search_repository ×2, load_tools(runbooks,agents) |
| skill-install | 3/3 | load_tools(skills) ×3 |

- A comparison run (1 try per case, against the baseline) scored 9/15 and printed the per-case lines and the total; the rate-based comparison above came from reading it.
- The eval reads the real HOME: its installed skills and memories steer the model (`shell-run` → `activate_skill`, `config-find` → `read_memory`), so a later run is comparable only on the same HOME. Marker check after the live runs: nothing under `~/.daemoneye/{etc,skills,kits,memory}` changed.

### Review verdict — 2026-12-21

- **Verdict:** escalated
- **Bounces:** none (hard fail, read-only stall)
- **Executor:** GLM-5.3-Flash (fixture only), then Claude Code (direct takeover)
- **Scope deviations:** the rate-based comparison (above)
- **Calibration:** check that every function a Fact names is reachable from where the phase calls it (a `#[cfg(test)]` item is not)
