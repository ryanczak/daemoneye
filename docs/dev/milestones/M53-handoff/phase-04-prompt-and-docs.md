# Phase 04: prompt-and-docs

**Milestone:** M53 — Hand-off
**Status:** in-progress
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

- [ ] `grep -c 'handed off' assets/prompts/base.md` prints at least 1.
- [ ] `grep -c 'hand-off point' src/ai/tools/defs.rs` prints at least 1.
- [ ] `grep -c 'handoff_secs' README.md` prints at least 2.
- [ ] `grep -c 'handoff.rs' CLAUDE.md` prints at least 1.
- [ ] `grep -c '^\*\*Hand-off\*\*' docs/architecture.md` prints 1.
- [ ] All four gates pass.
- [ ] The prompt eval scores no lower than 48/54, or the drop is explained.

## Update Log

<!-- entries appended below this line -->
