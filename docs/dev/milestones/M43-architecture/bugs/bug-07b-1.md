# Bug 1 on phase-07b: the CLAUDE.md Lifecycle events bullet names a "resume consumer" of `spawn_ghost_shell` that does not exist

**Severity:** minor
**Status:** fixed (a8d83ed2, architect takeover)
**Filed:** 2026-11-30

## What's wrong

Rule 6 asked for the "Ghost Shell conventions" **Lifecycle events** bullet
to say that every spawn path publishes all four moments, including resume
and a ghost spawning a ghost. The new bullet (`CLAUDE.md:254`) reads:

> every spawn path (webhook, scheduled job, resume, and the
> `spawn_ghost_shell` tool with its chat, nested-ghost and resume
> consumers) publishes all four moments.

The `spawn_ghost_shell` tool has **two** consumers, not three. Only two
places consume `ToolCallOutcome::SpawnGhostSession` and run the turn:
- the chat consumer, `src/daemon/stream/conversation_helpers.rs:544`, with
  `ChatSpawnNotices`;
- the nested-ghost consumer, `src/daemon/ghost/turn_helpers.rs:485`, with
  `NestedSpawnNotices`.

Resume (`handle_resume_run`, `src/daemon/server/handlers.rs`) is its own
spawn path, with `ResumeNotices`. It never consumes the tool's outcome. The
bullet already lists it as a path ("…, resume, and the …"), and then names
it a second time as a tool consumer. The bullet directly above it
(`CLAUDE.md:253`, **One spawner**) says "`spawn_ghost_shell` + its two
consumers", so the project instructions now contradict themselves. Every
agent working in this repo reads this file.

## What should happen

The bullet names the paths that exist: webhook, scheduled job, resume, and
the `spawn_ghost_shell` tool with its chat and nested-ghost consumers. It
says that each one publishes all four moments. It agrees with the **One
spawner** bullet, which says the tool has two consumers. Phase 07b rule 6
gives the wording requirement.

## Root cause

When the executor rewrote the bullet (session `6b0d92cd`, turns 96 and 98),
it counted "resume" a second time, as a consumer of the tool, in the
parenthetical about the tool's consumers.

## Definition of done

- [x] `grep 'Lifecycle events' CLAUDE.md | grep -c 'resume consumer'`
      prints `0`. On the current tree it prints `1`.
- [x] `grep 'Lifecycle events' CLAUDE.md | grep -c 'nested'` prints `1`.
      The bullet still names the nested-ghost consumer.
- [x] `grep 'Lifecycle events' CLAUDE.md | grep -c 'resume'` prints `1`.
      The bullet still names resume as a spawn path.
- [x] `git diff --stat` for the fix names only `CLAUDE.md` and the phase
      bookkeeping. **Accepted deviation:** `a8d83ed2` also changes
      `src/daemon/ghost/spawn.rs`. That change fixes the review's unfiled
      duplicate-log observation, changes no notice, and is written down in
      the takeover entry and the Review verdict.
