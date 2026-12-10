# Phase 12 — skills-docs: the user and contributor docs for Agent Skills

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-09
**Depends on:** phase 11 (done)
**Estimated diff:** about +120 / −10 lines, docs only

## Status history

- 2026-12-09 — drafted (todo).
- 2026-12-09 — architect takeover (docs-only phase, taken directly); done. The architecture section is held for the PE.

## Goal

M47 built skills end to end (phases 01–11), and the tool tables already
name every skill tool. What is missing is the prose a user and a
contributor read:

1. **README.md:** a Key Features section on Agent Skills; the
   `daemoneye skill` subcommands in the CLI table; the doctor row's
   `skills` check; `reindex` rebuilding more than memories; the `skills/`
   and `var/skills-quarantine/` entries in the directory layout; a
   `[skills]` config section; `search_repository`'s row naming skills.
2. **`assets/prompts/sre.toml`:** the **Search** paragraph's `kind` list
   names `skills`.
3. **CLAUDE.md:** Key files rows for `src/skills/`, the skill CLI and
   slash commands, the skill executor arms and ghost staging, and
   `src/config/skills.rs`.

## Architecture references

- `docs/design/m47-skills.md`, the approved design.
- The module docs (`//!`) of every file under `src/skills/`, the skill
  CLI and slash modules, `dispatch_skills*.rs`,
  `ghost_skill_staging.rs` and `src/config/skills.rs`.

## Out of scope — held for the PE

- **The `docs/architecture.md` section.** The milestone README plans one
  for this phase, but a change to `architecture.md` is the PE's to
  approve (as § 2.5 MCP was at M44). The loop report carries a proposed
  text. Once the PE approves the text, it goes in as its own commit.

## Acceptance criteria

1. `cargo test --test doc_truth` passes.
2. `grep -c "daemoneye skill" README.md` is at least 6. The new
   subcommand rows (`list`, `info`, `check`, `install`, `update`,
   `remove`) make that true, and the current tree has 0.
3. `grep -n "### \`\[skills\]\` section" README.md` prints one line.
4. `grep -n "\`skills\`" assets/prompts/sre.toml | grep -c "kind\|runbooks"`
   is at least 1, from the Search paragraph.
5. `grep -c "src/skills/" CLAUDE.md` is at least 2. The current tree has 0
   outside the `skills/` path text.
6. The four gates pass.

## Spec

1. **Break down:** read the references and record the task list.
2. **Implement:** the README, `sre.toml` and CLAUDE.md text in Goal 1–3.
   State only what the code does, and take each claim from a module doc
   or the design.
3. **Definition of done:** the gates and acceptance criteria 1–6.
4. **Evidence:** paste the outputs into the Update Log.

## Update Log

### Update — 2026-12-09 (architect takeover; docs-only)

Taken directly rather than dispatched: docs-only phases have repeatedly
stalled the executor on reading (see the M36–M40 history).

**Changes:**
- README.md:
  - the `🧩 Agent Skills` Key Features section;
  - six `daemoneye skill` CLI rows;
  - `reindex` rebuilds every corpus, not just memories;
  - doctor's `skills` row in the CLI table;
  - `search_repository` names skills;
  - `skills/`, `skills/.lock.json` and `var/skills-quarantine/` in the
    directory layout;
  - a `[skills]` config section.
- `assets/prompts/sre.toml`: the Search paragraph's `kind` list names
  `skills`.
- CLAUDE.md: Key files rows for `src/skills/`, the install pipeline, the
  skill CLI and slash commands, the skill executor arms and ghost staging,
  and `src/config/skills.rs`.

Each claim was checked against the code:
- the clap flags are `--name`, `--ref`, `--force` and `--yes`, with no
  short forms;
- `[skills] enabled = false` refuses `activate_skill` and the writers
  (`dispatch_skills_write::refuse`), but not the CLI;
- `write_skill` refuses installed and untracked skills
  (`author::check_authored`).

**Evidence:**
- Criterion 1, `cargo test --test doc_truth`: `test result: ok. 14
  passed`.
- Criterion 2, `grep -c "daemoneye skill" README.md`: 8.
- Criterion 3, `grep -n '### \`[skills]\` section' README.md`: one line
  (1277).
- Criterion 4: the sre.toml grep counts 1.
- Criterion 5, `grep -c "src/skills/" CLAUDE.md`: 2.
- Criterion 6: fmt and clippy are clean, and `cargo test` gives `test
  result: ok. 4182 passed; 0 failed; 10 ignored`, with every integration
  binary green.
- `find ~/.daemoneye -newer /tmp/de-m47-12-marker` printed nothing.

**Held for the PE:** the `docs/architecture.md` § 2.8 Agent Skills text
(proposed in the loop report).

- 2026-12-09 — PE approved § 2.8; applied as its own commit, the loop
  report's text set in § 2.5's bulleted style.
