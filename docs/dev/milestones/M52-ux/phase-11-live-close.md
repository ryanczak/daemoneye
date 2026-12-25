# Phase 11 — live close and the 2.24.0 release

**Status:** done
**Milestone:** M52 — UX and quality of life
**Executor:** Claude Code (direct) — a live close needs a terminal and the PE

## Goal

M52's exit criteria are checked live in a throwaway HOME, the prompt eval re-runs against the 2.23.0 baseline on the baseline's model, and DaemonEye 2.24.0 is released (push only on the PE's go-ahead).

## Pre-flight

- Phase 10 is `done`; the tree is clean on master.
- The eval's model is the baseline's, `deepseek-v4.1-flash` (the PE's `[models.default1]`), PE 2026-12-24.

## Spec

1. **Eval** — `DAEMONEYE_PROMPT_EVAL=1`, model `default1`, role `daemoneye`, label `m52-close-daemoneye`, baseline `baseline-2.23.0.json`; the report is copied into `prompt-eval/`. The `daemoneye` role must not score below its 05c result (35/45).
2. **Live session** — a throwaway HOME (`[sandbox] enabled = false`: no real sbx in a harness), a private tmux, the GLM model. Drive and record:
   - chat order: the model's text before the tool call it introduces, each tool shown as it starts;
   - the running line `<tool> (<elapsed>)` and the `bg:` lines above the prompt, live during a turn;
   - `/help`, `/help <command>`, and Tab completion of commands and arguments;
   - a role switch (`/prompt sre`, `/prompt default`) and `/prompt edit` handing the terminal to `$EDITOR`;
   - a named agent's prompt reaching its ghost (the run's system prompt starts with the agent's text);
   - `/shells` listing live shells only, and shell labels `user@host:sN`;
   - `top` (live and `--once`) and `status` / `status --all`;
   - the seeded agents are `architect` and `reviewer`.
3. **PE checks** — what a harness cannot do: the chat sandbox and its `**.` allow-list patterns against real sbx (`sbx policy log`), `max_memory` refusing a create, sandbox labels `<user>@sbx-<profile>:sN`.
4. **Release** — `REXYMCP.md` § Versioning: the retrospective, the `Cargo.toml` bump to 2.24.0, the CHANGELOG entry, the roadmap row, the four gates, the release commit and the annotated tag `v2.24.0`. Push only on the PE's go-ahead, after a credential scan.

## Acceptance criteria

- The eval report is in `prompt-eval/` and the `daemoneye` role scores at least 35/45.
- Every live item above is recorded in the Update Log with what was seen.
- The four gates pass on the release commit; `git tag -l v2.24.0` names the tag.

## Out of scope

- New features; a finding becomes a fix phase or an issue, by the PE's call.

## Update Log

<!-- entries appended below this line -->

### Live close — 2026-12-24 (Claude Code, direct)

**Eval.** `deepseek-v4.1-flash` (`default1`), role `daemoneye`, system prompt 18,858 bytes (2.23.0: 42,734): **41/45** (91 %) against the baseline's 21/45 (47 %). Every case at 3/3 except `sandbox-port` 2/3 (unchanged; one try listed shells first) and `schedule` 0/3 (unchanged; `search_repository` first every time). The criterion (≥ 35/45) is met. Report: `prompt-eval/m52-close-daemoneye.json`.

**Live session** (throwaway HOME under the job's tmp, private tmux, GLM-5.3-Flash at brain, `[sandbox]` off, `[webhook]` off):
- *Chat order:* "I'll run the sleep-and-echo command…" committed above the `matt@pinky:new` panel, before the approval panel; after the run, the command panel (`auto-approved: session`), then the output panel, then the reply.
- *Running line:* `run_terminal_command (0s)` … `(6s)` under the model's sentence while `sleep 8` ran.
- *bg: lines:* `bg: s1 sleep 45; echo bg-done 6s` appeared above the running `run_terminal_command (3s)` in the same turn, kept counting at the idle prompt, and went when the completion arrived; the auto-turn (`⚙ auto-turn — …`) followed. `/shells` then listed only `s0` (the closed background shell left out).
- *`/help`:* grouped Chat / Agent / Shells / Runs with aligned summaries; `/help prompt` showed usage and every form.
- *Tab:* `/pr` → `/prompt`; `/model ` → `default`; `/shell ` → `zoidberg`; `/approvals ` listed the gates and actions.
- *Roles:* `/prompt` listed `● daemoneye built-in (shipped) (configured)`, `sre`; `/prompt sre` → the model answered as "a principal SRE and security engineer"; `/prompt default` returned. `/prompt create tester` with `EDITOR` set to a fixture script handed over the terminal, wrote `etc/prompts/tester.md`, and the chat came back usable; `/prompt tester` → the model quoted "You are Tester, a terse role used by the live check." as its prompt's first sentence.
- *Named agent:* a runbook with `agent: reviewer`, the agent's prompt carrying a codename; the ghost replied `VERMILION-42`, and its mailbox was written under `agents/reviewer/`.
- *Seeded agents:* `setup` wrote `architect` and `reviewer` only.
- *`top`:* the header, CHATS rows in the bar's style, WORKING `matt@pinky:s0 · chat:29503857 · idle · 1m`, SPEND, RECENT, `… 12 more`; Enter on it opened RECENT unfolded, Esc returned. `status` / `status --all` printed DAEMON, NOW, SPEND, LIFETIME, LIMITS, AGENTS, COST, zero counts hidden.

**Findings** (for the PE; none is an M52 regression found in its own changes except where marked):
1. *major, pre-existing* — `spawn_ghost_shell`'s result says `agent: (default)` when the runbook sets `agent: reviewer`; the model passed `agent_name: "default"` to `await_agent_result`, which waited 300 s on the wrong mailbox while the ghost had finished in 20 s.
2. *minor* — `top`'s CHATS row read `turn 6` while that chat's own bar read `turn 4`.
3. *minor* — `top` kept a CHATS row for the chat that had exited (`2 chats`, `status` said `1 attached chat`), with nothing marking it detached.
4. *minor* — `status` shows `webhook http://127.0.0.1:9393/webhook` with `[webhook] enabled = false`.
5. *minor* — `status --all` AGENTS shows `reviewer active` after its ghost finished.
6. *minor* — RECENT's `notice` rows print `body= fingerprint=… id=…`, and a `ghost_lifecycle` start row has no summary.
7. *nit* — the chat bar reads `💤 idle` while the greeting turn streams.
8. *nit* — the chat banner and the README title still read "Agentic Operator".
9. *doc, fixed here* — the README's "Live output" bullet still described the tail 03c2 removed; it now describes the timed running row.

**Not checked l**Not checked live** (PE checks, real sbx): the chat sandbox and its `**.` allow-list patterns (`sbx policy log`), `max_memory` refusing a create, the `<user>@sbx-<profile>:sN` labels.

### Update — 2026-12-25 (after the fix phases)

- **Routing (PE, live):** after `cargo install` and `daemoneye restart` with 11h and 11i, the PE confirmed that routing works: ordinary commands stay in the chat sandbox, a daemon-host command goes to `host: "localhost"` and is asked through the escape, and `[A]` grants it for the session.
- **Prompt eval on GLM** (`prompt-eval/m52-11i-glm.json`): 48/54 (89%) against 11f's 42/48 (88%). daemon-host went 0/3 → 3/3; the new sandbox-default and codex-sandbox cases are each 3/3. Dips: sandbox-port 2/3 and shell-screen 1/3, both from a look-first call. schedule stays 0/3.
- **Live sbx contract** (sbx v0.57.0): `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored` → `test result: ok. 2 passed`.


- **PE sandbox checks (live, real sbx, 2026-12-25):** all three passed — the `**.` allow-list patterns (`sbx policy log`), the `<user>@sbx-<profile>:sN` labels, and `max_memory` refusing a create.

### Review verdict — 2026-12-25

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** Claude Code (direct)
- **Scope deviations:** the live check's findings became fix phases 11a–11i
- **Calibration:** see the milestone retrospective
