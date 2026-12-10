# M47 — Knowledge: Agent Skills

**Goal:** DaemonEye uses Agent Skills written for Claude Code, Hermes,
OpenClaw and other harnesses. A user (or the agent, on request) installs
a skill from a git repository, a local directory or an archive URL,
behind an always-asked approval and a static audit; the model sees a
catalog of installed skills and activates one when a task fits it; the
agent can write its own skills in the same portable format.

**Status:** in-progress. Scoped 2026-12-07 against `d6afe996` (2.18.1).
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
