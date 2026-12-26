# Phase 05 — live close and the 2.25.0 release

**Milestone:** M53 — Hand-off
**Status:** in-progress
**Depends on:** 01a–04
**Executor:** Claude Code (direct) — a live close needs a terminal and the PE
**Tags:** language=rust, kind=live-close, size=s

## Goal

M53's exit criteria are checked live in a throwaway HOME, against the release build of `master`, and DaemonEye 2.25.0 is released (push only on the PE's go-ahead).

## Pre-flight

- Phase 04 is `done`; the tree is clean on master.
- The prompt-eval criterion is already met (phase 04: 46/54 and 51/54 against `m52-11i-glm.json`'s 48/54); it is not re-run.

## Spec

1. **Live session** — a throwaway HOME under the session scratchpad, a private tmux (`-S`, `TMUX` unset), the release build, GLM-5.3-Flash at brain, `[sandbox] enabled = false` (no real sbx in a harness), `[webhook] enabled = false`, `[approvals] commands = "allow"`, `[shells] handoff_secs` at its default. Drive and record, reading results from the session JSONL, not the model's prose:
   - **quick command** — a sub-second command answers inline, unchanged;
   - **hand-off** — a foreground script running ~40 s returns `still running in sN after 15s` with its run id and output so far; a `bg:` line shows it at the prompt and `top --once` lists it; its `[Background Task Completed]` message arrives at the end and wakes the idle chat (`⚙ auto-turn`);
   - **full-screen** — a TUI started without `interactive` returns once its screen settles, the result naming the alternate screen;
   - **Ctrl-B** — during a long foreground command with a large `timeout_secs`, the running line shows `ctrl+b background`, Ctrl-B hands it off at once, and the chat takes the next line straight away;
   - **/stop** — `/stop` on a handed-off command stops it, and the completion says so;
   - **ask** — `daemoneye ask` with a command running past 15 s waits for it (no hand-off), as in 2.24.0.
2. **PE checks** — whatever the PE wants to see live: the hand-off in a real chat (a codex or vim launch in the chat sandbox, a local and an ssh shell).
3. **Release** — `REXYMCP.md` § Versioning: the retrospective, the `Cargo.toml` bump to 2.25.0, the CHANGELOG entry, the roadmap row, the four gates, the release commit and the annotated tag `v2.25.0`. Push only on the PE's go-ahead, after a credential scan.

## Acceptance criteria

- [ ] Every live item above is recorded in the Update Log with what was seen.
- [ ] The PE has signed off the live checks.
- [ ] The four gates pass on the release commit; `git tag -l v2.25.0` names the tag.

## Out of scope

- New features; a finding becomes a fix phase or an issue, by the PE's call.

## Update Log

<!-- entries appended below this line -->
