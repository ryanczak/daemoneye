# Phase 10 — docs, and the shipped example agents

**Status:** done
**Milestone:** M52 — UX and quality of life
**Executor:** Claude Code (direct) — a docs phase, taken over by standing practice (GLM stalls on docs-only phases)

## Goal

The README, `CLAUDE.md`, `docs/architecture.md` and `Cargo.toml` say what M52 shipped, in the wording the PE approved on 2026-12-24, and DaemonEye ships the example agents `architect` and `reviewer` in place of `researcher` and `sysadmin`.

## Architecture references

- `docs/architecture.md` § 1.2, § 2.6, § 2.7, § 4, § 5 (the roadmap).
- The milestone README § Decisions, § The `daemoneye` role, and § Notes (the reviewer agent's text).

## Pre-flight

- 09f2 is `done`; the tree is clean on master.
- The PE approved the wording (2026-12-24): `[ai] prompt` becomes `[ai] role`; every prompt is a built-in base plus a role; `daemoneye` is the default role; the conductor line is "AI agency, on your terms, at scale."
- The PE approved the agents (2026-12-24): `architect` unchanged, `reviewer` with the README's text, `researcher` and `sysadmin` dropped.

## Spec

1. **Break down** — list every stale statement in the four docs against what M52 shipped: roles and the base prompt (05–08), `/help` and completion (04), live output and background lines (03), tool awareness and `[CAPABILITIES]` (06), `list_sandboxes` / `stop_sandbox` / `remove_sandbox` and profile `memory` / `cpus` (07), the new `top` and `status` (09b–09e), the chat sandbox, its allow list, `[sandbox] max_memory` and the `<user>@sbx-<profile>:sN` labels (09f1–09f4).
2. **Implement** —
   - `docs/architecture.md`: the conductor line; base plus role in § 1.2 or § 2.7; `[ai] role` where `[ai] prompt` stands; the read-file guard naming `etc/secrets/` and not `etc/prompts/sre.toml`; § 2.6 saying that with `[sandbox] chat` on a chat's foreground and background commands run in its sandbox, the memory budget. The roadmap's M52 row moves into the release table at the release (phase 11).
   - README: the intro carries the conductor line; the `top` and `status` descriptions and CLI rows describe the shipped screens; the sandbox section covers the chat sandbox, its default allow list, the `sandbox_escape` gate, `max_memory` and `list_sandboxes`; the named-agents section names the shipped `architect` and `reviewer`; the `[ai]` example shows the `daemoneye` default.
   - `CLAUDE.md`: the "Not sandboxed" line no longer contradicts the chat sandbox.
   - `Cargo.toml`: `description` and `keywords` describe the conductor, not a tmux assistant.
   - Code: `assets/agents/reviewer/config.toml` with the README's text; the seed list and `daemoneye setup`'s list name `architect` and `reviewer` only; `assets/agents/researcher` and `assets/agents/sysadmin` removed.
3. **DoD** — the four gates, `tests/doc_truth.rs`, hygiene and layering pass.
4. **Evidence** — the gate tails and the criteria output in the Update Log.

## Acceptance criteria

- `grep -rn 'researcher\|sysadmin' assets src/config/seeds.rs src/cli/commands/setup.rs README.md` prints nothing.
- `grep -c 'AI agency, on your terms, at scale' README.md docs/architecture.md Cargo.toml` prints a nonzero count for each.
- `grep -n '\[ai\] prompt\|prompts/sre.toml' docs/architecture.md` prints nothing.
- `grep -n 'five sections\|five panels' README.md` prints nothing.
- A fresh-HOME `daemoneye setup` writes `agents/architect` and `agents/reviewer`, and no other agent.
- The four gates pass.

## Out of scope

- The prompt text itself (05c/05e, approved), and agent definitions beyond the two examples (the software-factory milestone).
- Historical docs under `docs/design/` and `docs/dev/`.

## Update Log

<!-- entries appended below this line -->

### Takeover — 2026-12-24 (Claude Code, direct)

- **Agents** (`feat` commit): `assets/agents/reviewer/config.toml` with the PE-approved text; `researcher` and `sysadmin` removed from `assets/agents/`, the seed list (`config/seeds.rs`) and `daemoneye setup`'s list. New test `ensure_dirs_seeds_the_architect_and_reviewer_agents`. `tests/doc_truth.rs`'s `e2e_seeded_asset_tool_hygiene` drops its `sysadmin` read (the retired-name scan over every asset still covers `watch_pane`) and pins 17 asset files (18 − 2 + 1).
- **Mutation:** seeding a third agent (`seed_agent("sysadmin", …)`) fails the new test: `left: ["architect", "reviewer", "sysadmin"]`, `right: ["architect", "reviewer"]`. Restored.
- **Docs** (`docs` commit): `docs/architecture.md` — the conductor line, base plus role in § 1.2 (with `[CAPABILITIES]`), `[ai] role`, the read-file guard, § 2.6's chat sandbox, profile `memory`/`cpus` and memory budget. README — the conductor intro, a Roles section, the two shipped agents and the agent-prompt rule, the new `top` and `status` text and CLI rows, the ghost-monitoring section, the chat sandbox and memory budget bullets, the `sandbox_escape` and `sandbox_changes` gate rows, `/shells` live only, the `bg:` lines, the `[ai]` example and the directory layout. `CLAUDE.md` — the "Not sandboxed" line. `Cargo.toml` — `description` and `keywords`. The roadmap's M52 row is left for the release.
- **Criteria:** the `researcher\|sysadmin` grep prints nothing; the conductor line counts 1 in each of README.md, docs/architecture.md and Cargo.toml; the `[ai] prompt` / `prompts/sre.toml` grep and the `five sections\|five panels` grep print nothing. A fresh-HOME `daemoneye setup` lists `agents/architect ✓` and `agents/reviewer ✓` and writes those two directories only.
- **Gates:** `cargo fmt --all -- --check` 0; clippy `-D warnings` clean; `cargo test`: lib `test result: ok. 5050 passed; 0 failed; 10 ignored`, every integration binary ok (doc_truth 14, hygiene 16, layering 13). No file under the real `~/.daemoneye` outside `var/` changed during the runs (marker check).

### Review verdict — 2026-12-24

- **Verdict:** escalated
- **Bounces:** none
- **Executor:** Claude Code (direct)
- **Scope deviations:** the agent change was added to the phase by the PE (2026-12-24); the roadmap's M52 row moves to the release (phase 11)
- **Calibration:** none
