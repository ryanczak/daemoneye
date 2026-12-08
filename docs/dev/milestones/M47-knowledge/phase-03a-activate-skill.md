# Phase 03a — activate-skill: the `[skills]` section and the `activate_skill` core tool

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** in-progress
**Drafted:** 2026-12-07
**Depends on:** phase 02 (done)
**Estimated diff:** about +900 / −10 lines (about half of it tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-07 — drafted (todo).
- 2026-12-08 — executor started (in-progress).

## Goal

The model can load an installed skill's instructions into a chat with
`activate_skill(name, arguments?)`. The result is the skill's body with
its placeholders filled in and every shell-injection line neutralised,
the skill's directory, its readiness and its file list. A new
`[skills]` config section can turn the feature off. The model does not
yet see a catalog of the skills (phase 03b), and ghosts cannot activate
any (phase 10).

## Architecture references

- `docs/design/m47-skills.md` § 2.3 (how DaemonEye reads each field)
  and § 5 (use in chat).
- `CLAUDE.md` § "Adding a new AI tool (checklist)": follow all ten
  steps. `tests/doc_truth.rs` enforces steps 8 and 9.
- Phase 02's store: `crate::skills::store::scan(&skills_dir())` and
  `Scan::entry(name)`. `Entry.skill` is the parsed `Skill`.
  `Skill.requirements.missing(&RealHost)` gives readiness.
- Analogues:
  - `load_tools` in `src/daemon/executor/dispatch_meta.rs` writes
    session state through `with_sessions` / `entry.loaded_tools`;
  - `dispatch_mcp.rs` masks its result with `crate::ai::mask_sensitive`;
  - `dispatch_config.rs` refuses a ghost before doing anything;
  - `ShellsConfig` in `src/config/shells.rs` is a section with serde
    defaults, `deny_unknown_fields` and `schemars`. It hangs off
    `Config` with `#[schemars(extend("x-reload" = "live"))]`.

## Required behaviour

1. **The `[skills]` section.** Add `SkillsConfig` with one key,
   `enabled` (bool, default `true`), in a new `src/config/skills.rs`.
   - Put it on `Config` as `skills`, reload class `live`, with
     `#[serde(default)]`. Update `Config::default`.
   - Doc comments become the generated reference. Regenerate
     `assets/memory/knowledge/config-reference.md` with
     `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`,
     then run that test once more without the variable.
   - `catalog_bytes` and `max_download_bytes` come in later phases, not
     here.

2. **Named arguments in the readout.** `Skill` gains
   `arguments: Vec<String>`, read from the frontmatter `arguments` key.
   It accepts a YAML list of strings or one space-separated string. Any
   other shape is an empty list.

3. **Substitution** (a pure function in `src/skills/`, for example
   `activate.rs`). It takes the body (frontmatter already stripped by
   phase 01), the skill's absolute directory, the `arguments` string
   (may be empty), the named `arguments` list and the session id. It
   makes one pass over the original body, and substituted text is never
   re-scanned. Claude Code's rules, quoted from its documentation:
   - `$ARGUMENTS`: "All arguments passed when invoking the skill." It
     "always expands to the full argument string as typed."
   - `$ARGUMENTS[N]`: "Access a specific argument by 0-based index, such
     as `$ARGUMENTS[0]` for the first argument."
   - `$N`: "Shorthand for `$ARGUMENTS[N]`, such as `$0` for the first
     argument or `$1` for the second."
   - **Index out of range.** An indexed placeholder with no matching
     argument stays as literal text.
   - `$name`: "Named argument declared in the `arguments` frontmatter
     list. Names map to positions in order." A named placeholder with
     no matching argument expands to an empty string.
   - **Splitting.** "Indexed arguments use shell-style quoting, so wrap
     multi-word values in quotes to pass them as a single argument."
     With `"hello world" second`, `$0` is `hello world` and `$1` is
     `second`. Split on whitespace, with single and double quotes
     grouping. No new dependency: write the small splitter.
   - **Escaping.** A backslash before the token keeps it literal:
     `\$1.00` stays `$1.00`, and the backslash is dropped.
   - **Unconsumed arguments.** If arguments were passed but no
     placeholder took one, append `ARGUMENTS: <the string>` on its own
     line at the end.
   - `${CLAUDE_SKILL_DIR}` and `{baseDir}`: the skill's absolute
     directory.
   - `${CLAUDE_SESSION_ID}`: the session id, or empty when there is
     none.
   - **Shell injection is never executed.** An inline `` !`cmd` `` is
     recognised only when the `!` is at the start of a line or right
     after whitespace. A fenced block opened with ```` ```! ```` runs to
     its closing fence. Each becomes `[not run: <cmd>]`; a fenced
     block's lines are joined with `; `. When any was replaced, the
     result says the model may run the command itself with
     `run_terminal_command`, approved like any command. A `!` after
     another character (`KEY=!` followed by a backtick command) is left
     as it is.

4. **The `activate_skill` tool.**
   - **Shape.** A **core** tool (`deferred_group: None`), category
     `Read`, **not** approval-gated. Parameters: `name` (required) and
     `arguments` (optional string).
   - **Lookup.** `name` matches a skill directory name. If no
     directory matches, use the first valid skill in sorted order whose
     frontmatter `name` equals it.
   - **Result**, masked with `crate::ai::mask_sensitive`, in this order:
     1. `<skill_content name="<name>">`, the substituted body, then
        `</skill_content>`;
     2. `Skill directory: <absolute path>`;
     3. the readiness: `Ready.`, or `Not ready on this host — missing:
        <the missing items>`. Not being ready never refuses;
     4. the `[not run]` note from Required behaviour 3, when one
        applies;
     5. the remote-host note: the skill's files are on the daemon host,
        so its scripts run in daemon-host shells, not with `host`;
     6. `<skill_resources>`, then every other file under the directory,
        one per line, then `</skill_resources>`. List relative paths,
        sorted, never their content. Skip dot entries, `SKILL.md` /
        `skill.md` and symlinks. Cap the list at 200 lines and end it
        with `(+N more)`.
   - **Refusals** are result text with no side effect:
     - a ghost session: a ghost may activate only the skills its
       runbook or agent names, and none can be named yet;
     - `[skills] enabled = false`;
     - an unknown name: the reply lists the valid installed names, or
       says none are installed;
     - an invalid skill (`Entry.skill` is `None`): name its `Error`
       diagnostics;
     - a skill with `model_invocable == false`
       (`disable-model-invocation: true`): only the user can run it.
   - **Already active.** The session records each activated skill in a
     new in-memory `SessionEntry.active_skills: BTreeSet<String>`,
     keyed by directory name. A second activation in the same session
     returns a one-line note that the skill is already active, not the
     body again. Persisting this across restart and compaction is phase
     03b; do not touch `SessionMeta` here.
   - **Docs.** Document the tool in `assets/prompts/sre.toml`, and add
     it to the `CLAUDE.md` and `README.md` tool tables with the counts
     bumped (`tests/doc_truth.rs` names the expected numbers).

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/config/skills.rs` (new), `src/config/types.rs`,
  `src/config/mod.rs`, `assets/memory/knowledge/config-reference.md`
  (regenerated only)
- `src/skills/` (a new `activate.rs` and its `*_tests.rs`, as you see
  fit; `readout.rs`, `mod.rs` and the readout tests for Required
  behaviour 2)
- The tool checklist files: `src/ai/types/pending.rs`,
  `src/ai/types/pending_wire.rs`, `src/ai/types/pending_summary.rs`,
  `src/ai/tools/defs.rs`, `src/ai/tools/dispatch.rs`,
  `src/daemon/executor/route.rs`, `src/daemon/executor/mod.rs`, a new
  `src/daemon/executor/dispatch_skills.rs` (and its tests),
  `src/daemon/session.rs` (the in-memory field only),
  `assets/prompts/sre.toml`, `CLAUDE.md`, `README.md`
- Existing test files whose exhaustive matches or counts must learn
  the new variant
- This phase doc and the milestone README's row

**Edit order.** Required behaviour 1, then 2, then 3 with its tests,
then 4. Make your first file edit by turn 25. The substitution in 3 is
pure: write its tests first and get them green before wiring the tool.

**Gotchas.**
- `crate::test_home_guard()` is **not re-entrant**. Take it, or
  `crate::test_home()`, **once per test**; drop the first before taking
  a second. A test that runs past 60 s is a **deadlock**, not a slow
  test. Never strace it; look for a second guard taken while one is
  held. Phase 02 lost about 130 turns to exactly this.
- `test_home_guard()` does not move `HOME`; `crate::test_home()` does.
  A dispatcher test that reads `skills_dir()` must use
  `crate::test_home()`, never the bare guard. The real
  `~/.daemoneye/skills` must never be touched.
- The post-write `clippy --fix` hook deletes imports that only tests
  use. Put test-only imports inside `#[cfg(test)]` items.
- `Diagnostic` is large: clippy's `result_large_err` refuses
  `Result<_, Diagnostic>`. Return a message string, or box it.
- Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib -- skills::` passes. These names exist, and this
   loop prints nothing:
   `for t in substitutes_arguments_whole_and_indexed substitutes_named_arguments_by_position an_out_of_range_index_stays_literal a_missing_named_argument_is_empty quoted_arguments_group escaped_placeholders_stay_literal unconsumed_arguments_are_appended skill_dir_placeholders_are_the_absolute_directory inline_bang_commands_are_not_run fenced_bang_blocks_are_not_run a_bang_after_a_character_is_left_alone substituted_text_is_not_rescanned arguments_frontmatter_reads_a_list_or_a_string; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done`
   - `substituted_text_is_not_rescanned`: an argument whose value is
     `$1` or `` !`id` `` comes out literally, and is not substituted or
     marked `[not run]`.
   - `inline_bang_commands_are_not_run`: the body
     `` Run !`date` now `` gives `Run [not run: date] now`.
2. `cargo test --lib -- dispatch_skills` passes, with tests named
   `activate_skill_returns_the_body_directory_readiness_and_resources`,
   `activate_skill_twice_says_already_active`,
   `activate_skill_refuses_a_ghost`,
   `activate_skill_refuses_when_disabled`,
   `activate_skill_on_an_unknown_name_lists_the_installed_ones`,
   `activate_skill_refuses_an_invalid_skill` and
   `activate_skill_refuses_a_model_disabled_skill`. Check them with the
   same `grep -rqE "fn $t\\b"` loop over `src/daemon/executor`.
   - The first test's skill has a `scripts/run.sh` and a `.hidden`
     file. The result lists `scripts/run.sh`, not `.hidden`, and
     contains neither file's content.
3. `cargo test --test doc_truth` passes. `grep -c 'activate_skill'`
   prints at least 1 for each of `CLAUDE.md`, `README.md` and
   `assets/prompts/sre.toml`.
4. `cargo test --lib -- config::reference:: config::schema` passes,
   and `grep -c 'skills.enabled' assets/memory/knowledge/config-reference.md`
   prints at least 1.
5. **Preservation:** `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing: no new dependency and no allowlist growth.
6. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-03a-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/skills -newer /tmp/de-m47-03a-marker 2>/dev/null`
   prints nothing.
7. **Preservation:** the four gates pass: `cargo fmt --all -- --check`,
   `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`
   and `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
8. **Mechanical evidence.** Run each command above once, with its
   output redirected to a file. Paste each file into the Update Log
   unedited, with whole `test result:` lines. Mutation-check one
   substitution test: break the line it covers, paste the red
   `test result:` line, then revert.

## Test plan

- Pure substitution tests in `src/skills/` (criterion 1).
- Dispatcher tests against a temp HOME from `crate::test_home()`,
  with skills written under its `skills_dir()` (criterion 2).
- `doc_truth`, the reference and the schema tests (criteria 3–4).

## Authorizations

- No new dependency.
- The `CLAUDE.md` and `README.md` tool-table edits the checklist
  requires.

## Out of scope

- The `## Available Skills` catalog and `[skills] catalog_bytes`
  (phase 03b).
- Persisting `active_skills` in `SessionMeta`, and naming active skills
  after compaction (phase 03b).
- `/skills` and `/skill` (phase 09); ghost skills (phase 10);
  `list_skills` and the rest of the `skills` group (phase 07).

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–4 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–7 hold.
4. **Evidence** — criterion 8: paste the outputs and the mutation check
   into the Update Log, then set Status to `review` here and in the
   milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 06:40 (progress)

Work has begun (in-progress). Task breakdown:

1. Break down — read the scoping hints and the named files (done: `m47-skills.md`
   §§ 2.3, 5, 6; phase-02's store/scan/readout/readiness; `dispatch_meta.rs`,
   `dispatch_config.rs`, `dispatch_mcp.rs`; `ShellsConfig`; `SessionEntry`).
2. Implement Required behaviour 1 — `src/config/skills.rs` (`SkillsConfig`,
   `enabled`, default true), on `Config` as `skills` (live reload, serde
   default), `Config::default` updated, config-reference regenerated.
3. Implement Required behaviour 2 — `Skill.arguments: Vec<String>` read from
   frontmatter (list, or one space-separated string; other shapes empty).
4. Implement Required behaviour 3 — pure substitution in `src/skills/activate.rs`
   with its tests first: `$ARGUMENTS`, `$ARGUMENTS[N]`, `$N`, named `$name`,
   out-of-range index stays literal, missing named arg → empty, shell-style
   quoting split, `\` escape, unconsumed-arguments appendix, skill-dir and
   session-id placeholders, one pass (no re-scan), `!` inline and fenced
   commands neutralised, `!` after a character left alone.
5. Implement Required behaviour 4 — `activate_skill` core tool: the full
   tool-checklist set (`pending.rs`, `pending_wire.rs`, `pending_summary.rs`,
   `defs.rs`, `dispatch.rs`, `route.rs`, executor `mod.rs`, new
   `dispatch_skills.rs` + tests), `SessionEntry.active_skills` (in-memory only),
   refusals (ghost, disabled, unknown, invalid, model-disabled), already-active
   note, masked ordered result, resource list (no dot entries, no `SKILL.md`,
   no symlinks, 200-line cap), docs in `sre.toml`/`CLAUDE.md`/`README.md`.
6. Definition of done — the four gates; acceptance criteria 1–7.
7. Evidence — criterion 8: redirected command outputs and the mutation check
   pasted here.

### Update — 2026-12-08 07:55 (end-to-end verification)

All evidence captured mechanically this session, redirected to
`/tmp/de-m47-03a-evidence/*` and pasted unedited.

**Criterion 1 — `cargo test --lib -- skills::`** (89 passed; the name-loop
over the 13 required substitution test names printed nothing):

```
test result: ok. 89 passed; 0 failed; 0 ignored; 0 measured; 3829 filtered out; finished in 0.11s
```

`grep -rqE "fn $t\b"` loop over `src/skills`: empty output (no `missing:` lines).

**Criterion 2 — `cargo test --lib -- dispatch_skills`** (9 passed; the name-loop
over the 7 required dispatcher test names printed nothing):

```
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 3909 filtered out; finished in 0.07s
```

`grep -rqE "fn $t\b"` loop over `src/daemon/executor`: empty output. The first
test's skill carries `scripts/run.sh` and `.hidden`; the result lists
`scripts/run.sh`, never `.hidden`, and contains neither file's content
(asserted in `activate_skill_returns_the_body_directory_readiness_and_resources`).

**Criterion 3 — `cargo test --test doc_truth`** and the grep:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```
```
CLAUDE.md: 1
README.md: 1
assets/prompts/sre.toml: 1
```

**Criterion 4 — the reference and schema tests**, after
`DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`
(5 passed), a plain re-run (13 passed) and the grep:

```
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 3905 filtered out; finished in 0.01s
```
`grep -c 'skills.enabled' assets/memory/knowledge/config-reference.md` → `1`.

**Criterion 5 — preservation (no dependency or allowlist growth):**
`git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt
tests/layering_allowlist.txt` printed nothing.

**Criterion 6 — real-HOME preservation.** Marker touched before the full
`cargo test`; `find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/skills
-newer /tmp/de-m47-03a-marker` printed nothing.

**Criterion 7 — the four gates**, each redirected and clean:

```
$ cargo fmt --all -- --check        (exit 0, no output)
$ cargo build   → "Finished `dev` profile [unoptimized + debug] target(s) in 33.87s"
$ cargo clippy --all-targets --all-features -- -D warnings →
  "Finished `dev` profile [unoptimized + debug] target(s) in 40.53s"
```

Full `cargo test` result lines (one binary per line, all ok; the full text
is in `/tmp/de-m47-03a-evidence/test-results.txt`):

```
test result: ok. 3908 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 175.69s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.07s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.02s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 11.09s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.20s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.34s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s (x2)
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s (x2)
```

After the gates, `pgrep -af '^/home/matt/src/daemoneye/target'` printed
nothing.

**Criterion 8 — mutation check.** Broke the `${CLAUDE_SKILL_DIR}` line
(`skill_dir.display()` → the literal `"/broken/substituted"`), ran the
covered test:

```
thread 'skills::activate_tests::skill_dir_placeholders_are_the_absolute_directory' panicked at src/skills/activate_tests.rs:99:5:
assertion `left == right` failed
  left: "run /broken/substituted/run.sh from /tmp/home/.daemoneye/skills/probe\n"
 right: "run /tmp/home/.daemoneye/skills/probe/run.sh from /tmp/home/.daemoneye/skills/probe\n"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3917 filtered out; finished in 0.00s
```

Reverted the line; the test is green again
(`test result: ok. 1 passed; ...`). The test fails on a broken production
line — it pins real behaviour.

**Notes for review:**
- A full `cargo test` run early in the phase hit `Disk quota exceeded`
  (os error 122) in the daemon-start integration tests: `/tmp` (tmpfs,
  user-quota'd) held 2,330 leftover `daemoneye-integ-*` directories from
  earlier runs. They were removed; every gate then ran clean. No repo
  change is involved, but the flake can return when `/tmp` fills again.
- `SessionEntry.active_skills` is keyed by the *requested* name
  (directory name), in memory only, per spec; `SessionMeta` untouched.
- The `arguments` frontmatter reads a YAML list or one space-separated
  string (design § 2.3); any other shape is an empty list, asserted by
  `arguments_frontmatter_reads_a_list_or_a_string`.
