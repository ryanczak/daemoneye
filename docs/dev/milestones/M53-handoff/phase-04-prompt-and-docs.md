# Phase 04: prompt-and-docs

**Milestone:** M53 — Hand-off
**Status:** done
**Depends on:** 01a–03b
**Tags:** language=rust, kind=docs, size=s

## Goal

M53 Behaviour 5: the prompt and the descriptions say what the hand-off does. Specifically:

- `assets/prompts/base.md` names the hand-off, the completion message and Ctrl-B, says not to poll or re-run a handed-off command, and keeps `wait: false` for a command the model knows will be long.
- The `run_terminal_command` description and its `timeout_secs` parameter in `src/ai/tools/defs.rs` say the same.
- README covers it: the tool row, a features bullet, the running-line bullet, and `[shells] handoff_secs` in the `[shells]` table and example.
- CLAUDE.md covers it: the tool row and a key-files row for `handoff.rs` / `bg_stop.rs`.
- `docs/architecture.md` gets a **Hand-off** paragraph.
- A prompt eval against `docs/dev/milestones/M52-ux/prompt-eval/m52-11i-glm.json` (48/54) checks that the longer description costs no first-tool accuracy. It is run at the PE's go-ahead.

Taken directly by the architect: docs-only phases have stalled the executor repeatedly.

## Spec

1. **Implement**: the edits above.
2. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` (including `tests/doc_truth.rs`) pass.
3. **Evidence**: the gate tails, and the eval score beside the 48/54 baseline.

## Acceptance criteria

- [x] `grep -c 'handed off' assets/prompts/base.md` prints at least 1.
- [x] `grep -c 'hand-off point' src/ai/tools/defs.rs` prints at least 1.
- [x] `grep -c 'handoff_secs' README.md` prints at least 2.
- [x] `grep -c 'handoff.rs' CLAUDE.md` prints at least 1.
- [x] `grep -c '^\*\*Hand-off\*\*' docs/architecture.md` prints 1.
- [x] All four gates pass.
- [x] The prompt eval scores no lower than 48/54, or the drop is explained.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-26 (architect, direct)

- **Edits:** `base.md` (the waiting bullet, the `[Background Task Completed]` annotation, `wait: false` for a command known to be long); the `run_terminal_command` and `timeout_secs` descriptions; README (the tool row, a "Long commands hand off" features bullet, the running-line bullet with `ctrl+b background`, `handoff_secs` in the `[shells]` table and example); CLAUDE.md (the tool row, a key-files row for `handoff.rs` / `bg_stop.rs`); `docs/architecture.md` (step 4 and a **Hand-off** paragraph).
- **Gates:** `cargo fmt --all -- --check` exit 0; `cargo build` 0 warnings; clippy clean; `cargo test`: `test result: ok. 5120 passed; 0 failed; 10 ignored`, no FAILED suite (the `/tmp` quota was cleared first).
- **Prompt eval** (GLM-5.3-Flash on the local LM Studio host, role `daemoneye`, system prompt 19852 bytes against 19340): two runs, `prompt-eval/m53-04-glm.json` **46/54** and `prompt-eval/m53-04-glm-b.json` **51/54**, against the baseline `m52-11i-glm` **48/54**. The mean is 48.5. The first run's drops were single tries (config-host, memory, skill-install, codex-sandbox), all 3/3 in the second run. That is run-to-run noise, not a regression. `schedule` stays 0/3 in all three runs (unchanged since M52).

### Review verdict — 2026-12-26

- **Verdict:** escalated
- **Bounces:** none (taken directly: docs-only phases stall the executor)
- **Executor:** Claude Code (direct)
- **Scope deviations:** none
- **Calibration:** with three tries per case, a single run's ±1 per case is noise; run the eval twice before calling a change.
