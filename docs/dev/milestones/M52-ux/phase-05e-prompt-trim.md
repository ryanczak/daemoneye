# Phase 05e: prompt-trim

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-05c (done)
**Estimated diff:** the base prompt rewritten shorter, one tool description, one test pin
**Tags:** language=markdown, kind=docs, size=s

## Goal

Cut the base prompt to at most two-thirds of 2.23.0's `sre.toml` (44,321 bytes), aiming for half, without the `daemoneye` role scoring below its 05c eval result of 35/45 (milestone README, the Prompt exit criterion, PE 2026-12-22).

## Spec

1. **Break down** — which base text repeats a tool's own description, and which text the model needs only after a group is loaded.
2. **Implement** — `assets/prompts/base.md` rewritten. The rules found only in the `fit` paragraph move into `trial_sandbox`'s description (`src/ai/tools/defs.rs`). `tests/doc_truth.rs` pins the new count of tool headings.
3. **DoD** — the base is at most 29.5 KB; `daemoneye` scores at least 35/45; all four gates pass; the PE approves.
4. **Evidence** — the eval reports in `prompt-eval/` (`m52-05e-*.json`).

## What changed

- **Size.** The base went from 43,213 to 17,710 bytes, 40% of the old `sre.toml`.
- **Tool sections.** Per-tool paragraphs became "when to use which" notes. The parameter lists, defaults, caps and refusal wording stay in each tool's description. The shell tools went from 11 sections to 5.
- **Groups.** The `fit` paragraph is one line. Its four rules that no tool description carried (grant exact hosts; never mount `~/.daemoneye`, `$HOME`, `/` or sbx's state; what a refused need means; secrets via `sbx secret set`) moved into `trial_sandbox`'s description, which is sent only once the group is loaded. The skills writers' paragraph is one line. The ghost runbook frontmatter points to the `ghost-shell-guide` memory.
- **Kept, reworded shorter.** Approvals, config, secrets, restart, sandboxes (including the sbx version quirks), memory, runbook and script formats, scheduling, delegation, discipline, the webhook workflow and context limits. Every 05c behaviour fix is kept.
- **Added.** A ghost task with no runbook needs one found or written first. To publish a port, call `publish_port` with the shell, without inspecting first.
- **Removed as stale.** `list_hosts` / `read_host_file` (no such tools), the legacy `var/log/panes` entry, and "`/prompt` starts a new session".

## Evidence

Model `openai/deepseek-v4.1-flash`, 15 cases × 3 tries, widened cases (05c).

| Run | `daemoneye` | `sre` |
|---|---|---|
| untrimmed, run 1 (re-scored) / run 2 | 41 / 39 | 39 / 37 |
| trimmed, run 1 / run 2 | 38 / 38 | 36 / 38 |
| trimmed + port sentence | 40 | 36 |

The same prompt varies by about 2 tries between runs. The trim costs 1–2 tries on average, which is within that noise. sandbox-port is weak in every run of both versions (the model calls `inspect_sandbox` or `list_shells` first), and schedule stays 0/3 by design. Under `sre`, config-restart and memory often look things up first, which fits that role's "read before you write".

Gates: fmt, build, clippy and test all exit 0 (lib 4962 passed). Nothing under the real `~/.daemoneye` changed.

## Update Log

<!-- entries appended below this line -->

### Review verdict — 2026-12-22

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** Claude Code (direct). PE-approved prompt text; the loop stops at it.
- **Scope deviations:** none
- **Calibration:** none
