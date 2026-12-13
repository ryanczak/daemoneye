# Phase 08 — prompt-discipline: narrate before acting, and three Discipline fixes

**Milestone:** M48 — Issue backlog
**Status:** todo
**Drafted:** 2026-12-12
**Depends on:** phase 07b (done)
**Estimated diff:** about +15 / −6 lines in one file
**Tags:** language=toml, kind=prompt, size=s

## Status history

- 2026-12-12 — drafted (todo). Awaiting PE approval of the two architect
  wordings (M48 decision 6) before dispatch.
- 2026-12-13 — PE approved both architect wordings (behaviours 3 and 4)
  as written.

## Goal

GitHub issue #20, Problems A and C (M48 decision 6). The `### Discipline`
section of `assets/prompts/sre.toml` tells the model to act and never to
say what it is doing. This phase puts the issue's narration block in
verbatim, and makes the three Problem C changes.

## Required behaviour

All edits are in `assets/prompts/sre.toml`, `### Discipline` only.

1. **Narration (issue #20 Problem A, verbatim).** Replace the bullet that
   begins `- Call tools proactively for all commands` with these two
   bullets, kept exactly as written:

   ```
   - Call tools proactively for all commands, including destructive ones — do not ask \
     permission first. Do not present commands as copy-paste text suggestions. Do not \
     echo command output back unless asked — "do not summarize output" means do not \
     restate the results, NOT that you should act silently.
   - Speak before you act. Open every turn with a sentence of intent, not a tool call, \
     and give one line before each state-changing call saying what it does and what you \
     expect. The user sees the command in chat regardless; your sentence is the part they \
     cannot infer from it, and it is what lets them interrupt early when you are wrong. \
     Below ~4 steps one announcement covers the batch; at 5 or more state-changing steps, \
     narrate each — especially when privileged, destructive, or on a host that is someone's \
     only way in. Never jump from tool output straight into a memory write or another call \
     without a line saying what that next action is and why.
   ```

2. **Repeats (the issue's own wording).** Replace
   `- Never call the same tool twice in one turn.` with:

   ```
   - Don't repeat an identical call (the same tool with the same arguments) in one \
     turn; re-reading after a change is fine.
   ```

3. **Lookups (architect wording, PE-approved 2026-12-13).** Replace
   `- If a fact isn't found after one lookup, ask the user.` with:

   ```
   - If a fact isn't found after a reasonable search (the likely sources, each checked \
     once, on every host it could live on), ask the user.
   ```

4. **Retraction (architect wording, PE-approved 2026-12-13).** Add this
   bullet directly after the `After writing a runbook/memory/script` bullet:

   ```
   - If evidence contradicts something you said earlier, say so at once and plainly: \
     name the wrong statement and the correction before you continue.
   ```

## Scope

**Closed file list:**
- `assets/prompts/sre.toml`;
- this phase doc, and its row in the milestone README.

**Gotchas.**
- **TOML continuations.** Each wrapped line ends in ` \`, inside the
  prompt's multi-line basic string, as its neighbours do.
- **The real prompt copy.** Never write to `~/.daemoneye/etc/prompts/`.

## Acceptance criteria

1. `python3 -c "import tomllib,sys; tomllib.load(open('assets/prompts/sre.toml','rb'))"`
   exits 0, and `cargo test` passes.
2. Each of these prints `1`:
   - `grep -c 'Speak before you act' assets/prompts/sre.toml`
   - `grep -c 'NOT that you should act silently' assets/prompts/sre.toml`
   - `grep -c "Don't repeat an identical call" assets/prompts/sre.toml`
   - `grep -c 'after a reasonable search' assets/prompts/sre.toml`
   - `grep -c 'If evidence contradicts something you said earlier' assets/prompts/sre.toml`
3. Each of these prints `0`:
   - `grep -c 'same tool twice' assets/prompts/sre.toml`
   - `grep -c 'after one lookup' assets/prompts/sre.toml`
   - `grep -c 'summarize command output unless asked' assets/prompts/sre.toml`
4. **Preservation:** `git diff --stat 654c7954 -- src tests Cargo.toml Cargo.lock`
   prints nothing, and the real `~/.daemoneye/etc/prompts/sre.toml` is
   byte-unchanged.

## Out of scope

- The seed record and the `prompts` command (phases 07a and 07b).
- Any other section of the prompt.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–4.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — paste the criterion outputs into the Update Log, then
   set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log
