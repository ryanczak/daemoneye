# M47 — Knowledge: Agent Skills

**Goal:** DaemonEye uses Agent Skills written for Claude Code, Hermes,
OpenClaw and other harnesses. A user (or the agent, on request) installs
a skill from a git repository, a local directory or an archive URL,
behind an always-asked approval and a static audit; the model sees a
catalog of installed skills and activates one when a task fits it; the
agent can write its own skills in the same portable format.

**Status:** done. Scoped 2026-12-07 against `d6afe996` (2.18.1).
Design: [`docs/design/m47-skills.md`](../../../design/m47-skills.md),
approved by the PE 2026-12-07.

**Release:** 2.19.0

**Depends on:** M46 (released as 2.18.0; patch 2.18.1).

**Sources:** the PE (2026-12-07): "The goal of this "Knowledge"
milestone is to enable daemoneye to use Skills designed for use with
Claude Code, Hermes, OpenClaw, and other agentic harnesses. As a
Daemoneye user I need to be able to download and install Skills that add
new capabilities or enhance existing capabilities."

## Decisions (PE, 2026-12-07)

1. **Sources:** git (GitHub shorthand or any git URL, pinned to a
   commit), local directory, archive URL (`.skill`/`.zip`/`.tar.gz`),
   direct `SKILL.md` URL. Registries and reading other harnesses'
   directories in place are out.
2. **Trust:** a static audit at install; `dangerous` refuses with no
   override; installs always-asked; skill scripts run only through the
   normal command approval; no skill field grants anything.
3. **Authoring:** `write_skill`, always-asked, validated.
4. **Ghosts:** only the skills a runbook or agent names.
5. **Not in M47** (recorded for a later milestone): the original
   Knowledge items — shell logs as a corpus, postmortems (PE: opt-in
   only, keep the agent briefing), proposed runbooks, fleet fan-out,
   `requires_review`.

## Exit criteria

- A skill from `anthropics/skills` (e.g. `pdf`), a Hermes-format skill
  and an OpenClaw-format skill each install from their real source,
  appear in the catalog with the right readiness, and activate in chat
  with their files resolved against the skill directory.
- A fixture built on the ClawHavoc pattern (a base64 "prerequisite"
  piped to a shell) is refused at install, from the CLI and from chat,
  with nothing left under `skills/` or the quarantine.
- No skill content executes anything by itself: `` !`cmd` `` is never
  run, `install[]` is never run, `allowed-tools` grants nothing, and
  every script run goes through the command approval.
- A ghost whose runbook names a skill can activate it (sandboxed or
  not) and is refused any other.
- The agent writes a skill that `skills-ref`'s rules accept.
- All four gates pass; `doc_truth` holds the new tools.

## Phases

| #  | Phase | Status |
|----|-------|--------|
| 01 | skill-format ([phase-01-skill-format.md](phase-01-skill-format.md)) — `src/skills/`: `SKILL.md` parse (YAML dependency), validation at load and install strictness, the harness-extension readout, readiness | done                                                |
| 02 | skill-store ([phase-02-skill-store.md](phase-02-skill-store.md)) — `skills_dir()`, the scan, `.lock.json`, content hash, `daemoneye skill list / info / check` (read-only), the layering unit | done |
| 03a | activate-skill ([phase-03a-activate-skill.md](phase-03a-activate-skill.md)) — `[skills] enabled`, the `activate_skill` core tool: substitutions, `!` neutralised, resources, refusals, already-active | done |
| 03b | catalog ([phase-03b-catalog.md](phase-03b-catalog.md)) — the `## Available Skills` block within `[skills] catalog_bytes`; active skills kept across compaction and restart | done |
| 04a | install-local ([phase-04a-install-local.md](phase-04a-install-local.md)) — the pipeline (quarantine, discover, validate, plan, commit), the local source, `daemoneye skill install / remove`; phase 02's lock carry-forwards | done |
| 04b | install-git ([phase-04b-install-git.md](phase-04b-install-git.md)) — the git source (shallow clone, hooks off, pinned commit, subpath), `daemoneye skill update` | done |
| 05a | install-archive ([phase-05a-install-archive.md](phase-05a-install-archive.md)) — hardened zip / tar.gz extraction, the local archive file source, the lock's `sha256`; the `zip`, `tar`, `flate2` dependencies | done |
| 05b | install-url ([phase-05b-install-url.md](phase-05b-install-url.md)) — archive and `SKILL.md` URLs: the `https`-only download, `[skills] max_download_bytes`, update from a URL | done |
| 06 | audit ([phase-06-audit.md](phase-06-audit.md)) — the rules, `dangerous` refuses, findings in the plan and in `skill check` | done |
| 07a | list-skills ([phase-07a-list-skills.md](phase-07a-list-skills.md)) — the `skills` group, `list_skills`, the catalog overflow line and cap search | done |
| 07b | skills-writers ([phase-07b-skills-writers.md](phase-07b-skills-writers.md)) — `install_skill`, `update_skill`, `remove_skill`, the always-asked panel | done |
| 08 | write-skill ([phase-08-write-skill.md](phase-08-write-skill.md)) — agent authoring: `write_skill`, the `authored` lock entry | done (escalated: review bounce [bug-08-1](bugs/bug-08-1.md), then takeover) |
| 09 | chat-slash ([phase-09-chat-slash.md](phase-09-chat-slash.md)) — `/skills`, `/skill <name> [args]` | done (escalated: review bounce [bug-09-1](bugs/bug-09-1.md), then takeover) |
| 10a | ghost-skills ([phase-10a-ghost-skills.md](phase-10a-ghost-skills.md)) — runbook/agent `skills`, the ghost catalog and `activate_skill`, workspace check, spawn narrowing | done        |
| 10b | ghost-skill-staging ([phase-10b-ghost-skill-staging.md](phase-10b-ghost-skill-staging.md)) — copy a sandboxed ghost's skills to `/de/skills/<name>/`, the in-VM skill directory | done (escalated: review bounce [bug-10b-1](bugs/bug-10b-1.md), then takeover; live sbx contract outstanding) |
| 11 | index-doctor ([phase-11-index-doctor.md](phase-11-index-doctor.md)) — `kind = "skill"` in the artifact corpus, `search_repository` `skills`, the doctor row | done (escalated: hard_fail NoProgressStall, then takeover; real-HOME index leak fixed) |
| 12 | skills-docs ([phase-12-skills-docs.md](phase-12-skills-docs.md)) — CLAUDE.md, README, `sre.toml`; the architecture § held for PE approval | done (architect takeover, docs-only; architecture § 2.8 PE-approved 2026-12-09) |
| 13 | skills-live-close ([phase-13-skills-live-close.md](phase-13-skills-live-close.md)) — real installs and chat on pinky | done (architect takeover; live sbx contract passed) |

Phases may split at drafting (as M46's did); the table is the plan, not
a commitment to thirteen.

## Notes

- Research for the design (agentskills.io spec and integration guide,
  Claude Code skills and plugin marketplaces, anthropics/skills, Hermes,
  OpenClaw/ClawHub, vercel-labs `skills`) was fetched 2026-12-07; the
  excerpts the executor will need are in the design doc, § 2 and § 4.1.

## Retrospective (2026-12-10)

**Exit criteria:**
- **Real sources.** `pdf` from `anthropics/skills`, Hermes's
  `sdlc-review` and OpenClaw's `github` installed from GitHub on the
  PE's daemon, with pinned commits in the lock. Each read ready and
  activated in chat from `~/.daemoneye/skills/<name>` (13). Hermes's
  `metadata.hermes.*` and OpenClaw's `install[]` read as ignored.
- **ClawHavoc.** The base64-piped-to-shell fixture was refused as
  `dangerous` from the CLI and from `install_skill`, with no prompt.
  Nothing was left under `skills/` or the quarantine (06, 13).
- **Nothing runs by itself.** `` !`cmd` `` comes back `[not run: …]`
  (03a); `install[]` is shown, never run; `allowed-tools` grants nothing
  (01). Live, every command in the chat went through
  `run_terminal_command`.
- **Ghosts.** A runbook's or agent's `skills` name what a ghost may
  activate; empty means none (10a). A sandboxed ghost's skill is staged
  at `/de/skills/<name>/` (10b). Live: the ghost activated `pdf` and
  was refused `github`. The live sbx contract passed, staging included.
- **Authoring.** `write_skill` wrote `disk-report` behind the
  always-asked panel; `skill check` reports 0 errors (08, 13).
- **Gates.** fmt, clippy, `cargo test` (lib 4182), hygiene, layering
  and doc_truth pass. doc_truth holds the 6 new tools (59: 32 core + 27
  deferred).

**What shipped:** `src/skills/` (parse, store, lock, readiness, audit,
catalog, activation, the install pipeline for local, git, archive and
URL sources, authoring, the index), the `daemoneye skill` CLI,
`activate_skill` and the deferred `skills` group (`list_skills`,
`install_skill`, `update_skill`, `write_skill`, `remove_skill`),
`/skills` and `/skill`, ghost skills and staging, `kind = "skill"` in
the index, the doctor row, and architecture § 2.8. Dependencies:
`serde-saphyr`, `sha2`, `zip`, `tar`, `flate2`.

**Phases (18):**
- 03b and 10a were approved first try.
- 01 was approved after one bounce, re-dispatched.
- 9 phases bounced, with 11 bug reports, and the architect took each
  bounce over: 02, 03a, 04a (its first bug by re-dispatch), 05b, 06,
  07a, 08, 09 and 10b.
- 4 ended in an executor stall with most of the work written, and the
  architect took them over: 04b (turn 883), 05a (141), 07b and 11
  (318). 02 and 06 also stalled once before their bounce.
- 12 and 13 were architect work.

**Lessons:**
- **Tests keep writing where they must not.** STANDARDS § 3.3 already
  says tests are hermetic, and it held in no milestone. M46: 06a
  overwrote the real `config.toml` on every `cargo test`; 10c leaked
  `[models.lit]` into it. M47: 11's tests wrote the real
  `var/index/memory.db`; 02, 04a and 04b left `de_skill_test_*` and
  other litter in `/tmp`. The architect's `find -newer` check caught
  each, but it lives in the architect's memory, not in WORKFLOW.md.
  Five occurrences: a fold (below).
- **Fake tests, three times in one milestone.** 04a (two tests that
  never reached the code), 04b (two that skipped the pipeline) and 07a
  (green with the fix reverted). STANDARDS' mutation rule caught all
  three at review, so the rule works; no fold.
- **The live close found a pre-M47 bug, not an M47 one.** Every M47
  behaviour held live. The one defect was `await_agent_result` on an
  agentless ghost (finding 1 below). The live close's value was again
  in what no test drives: a real model choosing (or not choosing) a
  skill.
- **Live preconditions belong at drafting.** 10b's live sbx step
  could not run on a locked keyring and waited for the live close,
  which then needed `sbx login` too. One occurrence; noted, not
  folded.

**Proposed fold (needs the PE's sign-off; WORKFLOW.md is a contract
doc):** in WORKFLOW.md's review discipline, "**Leak check at every
review.** Before dispatch, `touch` a marker. At review, `find ~ /tmp
-xdev -newer <marker> -type f`, excluding the repo's `target/`, caches
and the run's own telemetry. A file a test wrote under the real HOME,
or left in `/tmp`, is a bug against the phase, as a red gate is."

**Follow-ups (not in M47):**
- **An agentless ghost's result cannot be awaited.**
  `write_mailbox_on_exit` writes nothing for a ghost with no agent, so
  `await_agent_result` on its job waits out its timeout; the chat looks
  hung while `top` shows the ghost done (13 finding 1).
- **The catalog did not draw `pdf` for a plain PDF read** with
  deepseek-v4.1-flash; asked by name, it did (13 finding 2).
- **Hermes `requires_toolsets` is ignored**, so a skill whose toolset
  DaemonEye lacks reads ready (13 finding 3).
- **The doctor skills row warns on `github`'s `install[]`** while it
  stays installed. The PE accepted it on 2026-12-10.
- **The PE's install:** four skills stay installed, including the
  authored `disk-report`.
