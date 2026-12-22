# Phase 05c: prompt-text

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-05b2 (done), phase-06b (done), phase-07b2 (done)
**Estimated diff:** ~40 lines of prompt text, eval fixture and eval harness
**Tags:** language=markdown, kind=docs, size=s

## Goal

The prompt text, written by the architect and approved by the PE. The `sre` role is shown beside the old `sre` prompt, and the base revision is shown old beside new. Both are measured with the 05a live eval (milestone README, decisions 6–8).

## Spec

1. **Break down** — the role text, the base revision, the eval cases still at 0/3.
2. **Implement** — `assets/prompts/roles/sre.md`, `assets/prompts/base.md`, `tests/fixtures/prompt_eval/cases.toml`, `DAEMONEYE_PROMPT_EVAL_ROLE` in `tests/prompt_eval.rs`.
3. **DoD** — the PE approves the text; the prompt tests and `doc_truth` pass; nothing under the real `~/.daemoneye` changes.
4. **Evidence** — the eval reports in `prompt-eval/`.

## What changed

- **The `sre` role.** It was the old prompt's opening, copied word for word. It now reads "DaemonEye in the role of" a principal SRE and security engineer. It keeps a short conductor paragraph, because a role replaces the `daemoneye` role rather than adding to it. The five principles stay, written as plain bullets. The PE approved the text on 2026-12-22. Compared paragraph by paragraph, only the identity and the principles of the old 44 KB `sre.toml` are missing from the base; the rest was the tool manual, which the base still carries.
- **The base.** Eight edits. The first line now looks up only what the request does not give, and a request that carries what the call needs goes straight to its tool. A named shell id is passed to the tool directly, without `list_shells`. A restart request calls `restart_daemon` directly. The "run inspect_sandbox before publishing a port" line is gone. The two stale "same group" lines are rewritten. The config reference points at `find_config_keys` / `explain_config_key`. The PE approved these on 2026-12-22. The `/prompt` line and the `etc/prompts/sre.toml` lines are left for 05d and 08a, which change that behaviour.
- **The eval.** `DAEMONEYE_PROMPT_EVAL_ROLE` scores any role (default: the config's `[ai] role`), and the report records it. Two cases are widened, on the PE's approval. In shell-run, an installed skill such as `disk-report` may answer. In ghost, finding or writing a runbook first passes, because `spawn_ghost_shell` needs one.

## Evidence

The model was `openai/deepseek-v4.1-flash`, with 15 cases × 3 tries. The 2.23.0 baseline was 21/45.

| Run | daemoneye | sre |
|---|---|---|
| New role, old base (`m52-05c-*.json`) | 26/45 | 21/45 |
| New role, revised base (`m52-05c-base-*.json`) | 35/45 | 33/45 |

No case dropped between the two runs. Under the revised base, three cases were still at 0/3: shell-run, ghost and schedule. The first two are widened above, and schedule stays strict. Both runs were scored against the old fixture.

The base is 43,213 bytes. The milestone exit criterion says it is at most half of 2.23.0's `sre.toml` (44,321 bytes). That criterion is not met, and it is raised with the PE.

## Update Log

<!-- entries appended below this line -->

### Review verdict — 2026-12-22

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** Claude Code (direct). The phase is PE-approved prompt text, and the loop stops at it.
- **Scope deviations:** none
- **Calibration:** none
