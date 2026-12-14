# Phase 09b1 — apply-prompt: the wire pair and chat panel for applying a fit

**Milestone:** M49 — Sandbox fitting
**Status:** in-progress
**Drafted:** 2026-12-14
**Depends on:** phase 07b1 (the trial panel, the shape this copies)
**Estimated diff:** about +250 lines: one new client panel file, two wire variants and their one-line plumbing (about half tests)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-14 — drafted (todo).

## Goal

`apply_sandbox_fit` (phase 09b2) binds a fit: the kit, the profile, the target's binding and the sbx credential binding. It is always asked, and its panel names every write and every grant in plain words (PE, 2026-12-12: "a plain-language always-asked panel for the binding").

This phase builds the wire pair and the chat panel:
- `Response::ApplyFitPrompt { id, target, lines }`;
- `Request::ApplyFitResponse { id, approved }`;
- a yes/no panel, never session-approved;
- the raw-mode auto-deny.

Phase 09a's `ApplyPlan.lines` are the `lines`. Nothing sends the prompt until 09b2.

## Architecture references (facts, so you need not re-read the tree)

The trial prompt (07b1) is the shape to copy, site for site:
- **The wire.**
  - `Request::TrialResponse { id, approved }` is at `src/ipc.rs:201`.
  - `Response::TrialPrompt { id, target, grants }` is at `src/ipc.rs:599`, with its round-trip test `trial_prompt_and_response_round_trip` at `src/ipc.rs:846`.
  - `Response::TrialPrompt { .. } => "TrialPrompt"` is at `src/ipc_types.rs:456`.
  - `| R::TrialPrompt { .. }` appears in both lists in `src/cli/program_status_emit.rs`, at lines 102 and 127.
- **The panel.**
  - `src/cli/commands/stream_prompts_trial.rs` (80 production lines) holds:
    - `TRIAL_PROMPT`;
    - `trial_prompt_lines(target, grants)`;
    - `trial_approved` (only `y` / `yes`);
    - `handle_trial_prompt(msg, tx, renderer, stdin, sb, status)`.
  - It is declared in `src/cli/commands/stream.rs:344` with `#[path = "stream_prompts_trial.rs"] mod prompts_trial;`.
  - It is dispatched in `src/cli/commands/stream_ask.rs:555`.
- **Raw mode.**
  - `auto_deny_raw_prompt` in `src/cli/commands/ask.rs:120` maps `TrialPrompt` to `TrialResponse { approved: false }`.
  - Its test is `raw_mode_denies_a_trial_prompt` (line 202).
- **`PROTOCOL_VERSION`** is unchanged by an added variant (CLAUDE.md, Important Invariants).

## Required behaviour

1. **The wire pair** (`src/ipc.rs`). Put each variant next to its `Trial…` sibling, with a doc comment.
   - `Response::ApplyFitPrompt { id: String, target: String, lines: Vec<String> }`. Doc: the AI asks to apply a sandbox fit (M49 09b). The client must ask yes or no (never a session approval) and return `Request::ApplyFitResponse`. `lines` name every write and every grant, one plain-language line each.
   - `Request::ApplyFitResponse { id: String, approved: bool }`.
   - Add `Response::ApplyFitPrompt { .. } => "ApplyFitPrompt"` to `src/ipc_types.rs`, beside the `TrialPrompt` line.
   - Add `| R::ApplyFitPrompt { .. }` to both lists in `src/cli/program_status_emit.rs`, beside `R::TrialPrompt`.

2. **The panel** (`src/cli/commands/stream_prompts_apply_fit.rs`, new). Copy the trial panel's shape.
   - Declare it in `stream.rs` with `#[path = "stream_prompts_apply_fit.rs"] mod prompts_apply_fit;`, beside `prompts_trial`.
   - Dispatch it in `stream_ask.rs`, beside the trial arm, in the same form.
   - `const APPLY_FIT_PROMPT: &str = "  Apply the fit? [Y]es  [N]o  › ";`
   - `pub(super) fn apply_fit_prompt_lines(target: &str, lines: &[String]) -> Vec<String>` gives exactly:
     - `"\n  ⧉ AI wants to apply a sandbox fit for <target>\n"`;
     - `"  always asked; nothing is written unless you say yes, and then all of it is\n"`;
     - `"    <line>\n"` per line, or, when `lines` is empty, `"  (the plan names nothing)\n"`;
     - `"  scheduled runs of the target use this sandbox from now on\n"`.
   - `fn apply_fit_approved(input: &str) -> bool`: only `y` / `yes`, trimmed and case-insensitive.
   - `pub(super) async fn handle_apply_fit_prompt(...)` follows `handle_trial_prompt` line for line. It commits these lines:
     - `"  ⏱ approval timed out — nothing was written\n"` on a timeout;
     - `"  ✓ approved — the fit is written now\n"` or `"  ✗ not applied\n"` after the answer.

     It sends `Request::ApplyFitResponse { id, approved }`.

3. **Raw mode** (`src/cli/commands/ask.rs`). In `auto_deny_raw_prompt`, `Response::ApplyFitPrompt { id, .. }` gives `Some(Request::ApplyFitResponse { id: id.clone(), approved: false })`.

4. **Nothing else changes.** No AI tool, daemon code, config key, prompt or doc change. No change to `stream_prompts_trial.rs`.

**Tests.**
- **`src/ipc.rs`: `apply_fit_prompt_and_response_round_trip`.** Copy the trial round-trip test:
  - `ApplyFitPrompt` survives serialise and deserialise with its target and lines, and `kind()` is `"ApplyFitPrompt"`;
  - `ApplyFitResponse { id: "c1", approved: true }` survives too.
- **The panel file's tests:**
  - **`the_apply_fit_panel_names_the_target_and_each_line`.** Target `job:a1`, lines `["profile fit-job-a1: written to config.toml", "grant: host: api.example.com"]`. The joined lines contain the header with `job:a1`, `always asked`, each line indented four spaces, and `scheduled runs`.
  - **`an_apply_fit_with_no_lines_says_so`.** Empty `lines` gives `(the plan names nothing)`.
  - **`only_yes_applies_a_fit`.** `y`, `Y`, ` yes ` and `YES` apply. `a`, `n`, the empty string and `yess` do not.
- **`src/cli/commands/ask.rs`: `raw_mode_denies_an_apply_fit_prompt`.** Copy `raw_mode_denies_a_trial_prompt`.

**Gotchas.**
- **Caps.** `stream.rs` is 1458 lines, mostly tests. Its production gains one `mod` line. If any gate names a file over its cap, add one allowlist line with the count it reports and the reason `M49 phase-09b1 — apply-fit prompt`. Never squeeze blank lines.
- **No `#[allow]`.** The variants are `pub` in a `pub` enum, so there is no dead-code lint.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`.

## Acceptance criteria

Today criterion 1 prints five `missing:` lines, and criterion 2 prints `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in apply_fit_prompt_and_response_round_trip the_apply_fit_panel_names_the_target_and_each_line an_apply_fit_with_no_lines_says_so only_yes_applies_a_fit raw_mode_denies_an_apply_fit_prompt; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The plumbing.** `grep -c 'ApplyFitPrompt { .. }' src/ipc_types.rs src/cli/program_status_emit.rs src/cli/commands/stream_ask.rs` prints `1`, `2` and `1`.
3. **Mutation checks, run once each.** Paste the `test result:` lines. Restore each file with `git checkout -- <file>`, never from a backup copy, so commit your work first.
   - Make `apply_fit_approved` also accept `a`. `only_yes_applies_a_fit` fails.
   - Map `ApplyFitPrompt` to `approved: true` in raw mode. `raw_mode_denies_an_apply_fit_prompt` fails.
4. **Preservation.** `git diff --stat 7f633cc9 -- src/daemon/ src/config/ src/ai/ Cargo.toml Cargo.lock src/cli/commands/stream_prompts_trial.rs` prints nothing. `grep -n 'PROTOCOL_VERSION: u32' src/ipc.rs` shows the same number as before. `cargo test --test hygiene --test layering --test doc_truth` passes.
5. **No silencer.** `git diff 7f633cc9 -- src/ | grep -c '^+.*#\[allow'` prints `0`.
6. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from criterion 3, and the green lines for criteria 1 and 4. Use no `...` elisions and add no lines of your own.

## Scope

In scope:
- the wire pair and its plumbing;
- the panel and its dispatch;
- raw mode;
- the tests.

Out of scope:
- the `apply_sandbox_fit` tool, the write and the docs. Those are phase 09b2.

## Instructions

Read the scoping hints above first, and widen your reading only if a hint proves wrong; log why in the Update Log. The closed file list is:
- `src/ipc.rs`;
- `src/ipc_types.rs`;
- `src/cli/program_status_emit.rs`;
- `src/cli/commands/stream_prompts_apply_fit.rs` (new);
- `src/cli/commands/stream.rs`;
- `src/cli/commands/stream_ask.rs`;
- `src/cli/commands/ask.rs`;
- `tests/hygiene_allowlist.txt`;
- this doc and the milestone README's row.

**Edit order.** Make your first edit by turn 10.
1. Add the wire pair, the `kind()` line, the two `program_status_emit` lines and the round-trip test. Build.
2. Create the panel file with its three tests, the `mod` line and the dispatch arm. Run `cargo test --lib apply_fit`.
3. Add the raw-mode arm and its test.
4. Run the four gates, then criterion 3.

You have up to 1200 turns, so use them efficiently.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–4, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–5 hold.
4. **Evidence** — criterion 6: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

## Update Log
### Update — 2026-12-14 18:52 (started)

Work has begun on phase 09b1. Task breakdown:

1. Wire pair: `Response::ApplyFitPrompt` + `Request::ApplyFitResponse` in `src/ipc.rs`, the `kind()` line in `src/ipc_types.rs`, the two `program_status_emit.rs` list lines, and the round-trip test.
2. Panel: new `src/cli/commands/stream_prompts_apply_fit.rs` (prompt lines, approval predicate, handler, three tests), the `mod` line in `stream.rs`, the dispatch arm in `stream_ask.rs`.
3. Raw mode: the auto-deny arm in `ask.rs`'s `auto_deny_raw_prompt` and its test.
4. Gates: fmt, build, clippy, test; mutation checks; preservation checks; evidence pasted here.
### Update — 2026-12-14 19:10 (end-to-end verification)

**Criterion 1 — the tests exist and pass.** The `missing:` loop printed nothing; `cargo test --lib -- apply_fit raw_mode`:

```
test cli::commands::ask::tests::raw_mode_denies_a_restart_prompt ... ok
test cli::commands::ask::tests::raw_mode_denies_an_mcp_call_prompt ... ok
test cli::commands::ask::tests::raw_mode_denies_an_apply_fit_prompt ... ok
test cli::commands::stream::prompts_apply_fit::tests::only_yes_applies_a_fit ... ok
test cli::commands::stream::prompts_apply_fit::tests::an_apply_fit_with_no_lines_says_so ... ok
test cli::commands::stream::prompts_apply_fit::tests::the_apply_fit_panel_names_the_target_and_each_line ... ok
test ipc::apply_fit_wire_tests::apply_fit_prompt_and_response_round_trip ... ok
test cli::render_ratatui::layout_tests::input_box_row_is_stable_across_draw_modes ... ok
test shell::backend::tests::backend_status_reports_raw_mode_under_stty_raw ... ok

test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 4458 filtered out; finished in 5.05s
```

**Criterion 2 — the plumbing.** `grep -c 'ApplyFitPrompt { .. }' src/ipc_types.rs src/cli/program_status_emit.rs src/cli/commands/stream_ask.rs`:

```
src/ipc_types.rs:1
src/cli/program_status_emit.rs:2
src/cli/commands/stream_ask.rs:1
```

**Criterion 3 — mutation checks.** Positive control first: both mutations made their pinned test fail, so the tests bite.

- `apply_fit_approved` also accepting `a`:

```
test cli::commands::stream::prompts_apply_fit::tests::only_yes_applies_a_fit ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4467 filtered out; finished in 0.00s
```

- `ApplyFitPrompt` mapped to `approved: true` in raw mode:

```
test cli::commands::ask::tests::raw_mode_denies_an_apply_fit_prompt ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4467 filtered out; finished in 0.00s
```

Both files were restored with `git checkout --` (work committed first); `git diff --stat` was empty afterwards.

**Criterion 4 — preservation.** `git diff --stat 7f633cc9 -- src/daemon/ src/config/ src/ai/ Cargo.toml Cargo.lock src/cli/commands/stream_prompts_trial.rs` printed nothing. `grep -n 'PROTOCOL_VERSION: u32' src/ipc.rs`:

```
37:pub const PROTOCOL_VERSION: u32 = 1;
```

— the same as `git show 7f633cc9:src/ipc.rs`. `cargo test --test hygiene --test layering --test doc_truth`:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.37s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.25s
```

**Criterion 5 — no silencer.** `git diff 7f633cc9 -- src/ | grep -c '^+.*#\[allow'` printed `0`.

**Gates.** `cargo fmt --all` clean; `cargo build` clean (`Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 6.19s`, zero warnings); `cargo clippy --all-targets --all-features -- -D warnings` clean (`Finished \`dev\` profile ... in 28.12s`); full `cargo test`: 16 `test result: ok.` lines, 0 `FAILED`.
