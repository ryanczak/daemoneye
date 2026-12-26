# Phase 05 — live close and the 2.25.0 release

**Milestone:** M53 — Hand-off
**Status:** done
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

- [x] Every live item above is recorded in the Update Log with what was seen.
- [x] The PE has signed off the live checks.
- [x] The four gates pass on the release commit; `git tag -l v2.25.0` names the tag.

## Out of scope

- New features; a finding becomes a fix phase or an issue, by the PE's call.

## Update Log

<!-- entries appended below this line -->

### Live session — 2026-12-26 (Claude Code, direct)

Throwaway HOME under the session scratchpad, private tmux (`-S`, `TMUX` unset), the release build of `51d756e2` master (2.24.0 + M53), GLM-5.3-Flash at brain, `[sandbox]` and `[webhook]` off, `[approvals] commands = "allow"`, `handoff_secs` at its default (15). Results read from the session JSONL and `events.jsonl`. The real `~/.daemoneye` was not touched (`config.toml` mtime 2026-12-24); every harness process was killed by its `HOME`.

- *Quick command:* `echo quick-check` answered inline — `quick-check`, `[ran in shell s0]`, `auto-approved: config`. Unchanged.
- *Hand-off:* `fx/long.sh` (8 × 5 s) showed `run_terminal_command (6s) · ctrl+b background`, then returned `still running in s0 after 15s; its result will arrive as a [Background Task Completed] message — do not poll it. To stop it: /stop 3af2dc194ce54d44. Its screen now: …`. `bg: s0 …/long.sh` showed above the prompt and `⏳ 1 bg` in the bar. The completion (`finished with exit code 0`, long-step 1–8, long-done) arrived about 25 s later and woke the idle chat (`⚙ auto-turn`).
- *Full-screen:* `less fx/notes.txt` with `interactive` unset returned at once: `the command took the full screen in s0 …`, `[waited 0.5 s: the screen settled]`, `Shell s0 — running less (TUI) — 40x120 … alt screen`. `top --once` WORKING listed `matt@pinky:s0 · chat:6b6e086b · less (TUI)`. After `send_input` `q`, the completion arrived and woke the chat.
- *Ctrl-B:* `sleep 90; echo slept-ok` with `timeout_secs: 300`. The hint showed at `(0s)`; Ctrl-B handed it off 0.3 s after the key, and the turn was idle 7.4 s later with `bg: s0 sleep 90; echo slept-ok 7s`. `top --once` listed it.
- */stop:* `/stop 3d21cf6743b04dfd` — the completion read `did not complete: stopped with /stop before it finished` (`status: failed`, `exit: null`), the auto-turn relayed it, and no `sleep` was left under the harness HOME.
- *Ask:* `daemoneye ask` refused the command before it ran (P1 below), so there is nothing to hand off. Same as 2.24.0.
- *Ghost:* a runbook (`profile: host`) running `sleep 20; echo ghost-done` — the ghost's call waited and returned `ghost-done` about 20 s later, with no hand-off. Same as 2.24.0.

**Findings in M53's own changes** (for the PE):
1. *major* — the hand-off result's `Its screen now:` is the raw PTY screen, not the command's output so far. It carries the marker wrapper echo (`printf '\x1fDE_''BEG …'`, `DE_rc=$?; set +eux …`), the `DE_BEG` / `DE_END` lines and the previous command's output. After Ctrl-B it was only the previous command's output (`long-step 3 … long-done`), none of the `sleep`'s. An ordinary foreground result strips all of this.
2. *major* — a Ctrl-B hand-off says `still running in s0 after 300s` (the `timeout_secs`) when the command had run about 3 s.
3. *minor* — at the hand-off a `command` event is logged `status: approved, exit: 0`, before the command has exited (a second event follows at completion). `top` RECENT shows the still-running command as `exit 0`.
4. *minor* — `top` WORKING shows a handed-off run as `<run id> · chat:chat:<full session id>` (the prefix doubled, the id unshortened) and marked it `2m stale` while `less` was still running.
5. *minor* — the `bg:` line's elapsed starts at the hand-off (`1s`), not at the command's start (the running line had read 15 s).
6. *nit* — the `/stop` completion says `stopped with /stop`, then adds the generic "may still be running … retrying could double-apply its effect" sentence.
7. *design, for the PE* — Ctrl-B is tmux's default prefix. A chat inside tmux with the default prefix gets Ctrl-B only as prefix + Ctrl-B. The harness's `send-keys` goes around the prefix, so this needs the PE's live check.

**Pre-existing findings:**
- P1 *major* — `daemoneye ask` has no session, so it has no PTY shell. Every `run_terminal_command` is refused (`no PTY shell to run … in, and there is no tmux fallback`, since M27). The model still said up front that the command "will be handed off".
- P2 *major* — for a ghost from a runbook with no `agent:`, the spawn result says `agent: (default)`. `await_agent_result` refused `(default)`, then with `default` waited the full 300 s, although the ghost finished in 30 s (no mailbox was written anywhere). The model then reported the ghost as still running. Same family as M52 finding 1 (11a fixed the named-agent case). Ghost rules fold into the software-factory milestone.
- P3 *minor* — `echo quick-$((6*7))` was shown `runs as root (sudo)` and asked despite `commands = "allow"`: the elevation check reads the arithmetic expansion as an unresolvable command word.
- P4 *nit* — `Session history compacted (28 → 28 messages)`, a compaction notice that removed nothing.

**Not checked live** (PE checks): Ctrl-B from a real terminal inside tmux (finding 7); the hand-off in the chat sandbox (codex or vim), and in an ssh shell.

### Update — 2026-12-26 (after phase 05a)

All seven findings were fixed in phase 05a ([`phase-05a-live-close-fixes.md`](phase-05a-live-close-fixes.md)) and re-checked live in this harness. P1 and P2 are still open (from before M53), filed as #43 and #44. Next: the PE's checks — the double press of Ctrl-B from a real terminal inside tmux, and the hand-off in the chat sandbox and an ssh shell — then the release.

### Release — 2026-12-26 (Claude Code, direct)

The PE's live checks passed (the double Ctrl-B inside tmux, the hand-off in the chat sandbox and an ssh shell), and the PE asked for the background-line display done in 05b, then the release. Retrospective in the milestone README; `Cargo.toml` 2.25.0 (`Cargo.lock` follows); CHANGELOG `## [2.25.0] — 2026-12-26 — M53 Hand-off`. Gates on the release tree: `cargo fmt --all -- --check` 0; build 0 warnings; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` lib `test result: ok. 5129 passed; 0 failed; 10 ignored`, every other suite ok. Commit `chore: release DaemonEye 2.25.0 (M53)`, annotated tag `v2.25.0`. Not pushed: waiting for the PE's go-ahead and a credential scan.
