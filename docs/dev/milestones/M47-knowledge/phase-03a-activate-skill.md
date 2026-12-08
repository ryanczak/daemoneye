# Phase 03a — activate-skill: the `[skills]` section and the `activate_skill` core tool

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-07
**Depends on:** phase 02 (done)
**Estimated diff:** about +900 / −10 lines (about half of it tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-07 — drafted (todo).
- 2026-12-08 — executor started (in-progress).
- 2026-12-08 — executor finished (review).
- 2026-12-08 — review bounced: [bug-03a-1](bugs/bug-03a-1.md) (in-progress).
- 2026-12-08 — bug-03a-1 taken over by the architect; done (escalated).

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

9. **Bug-03a-1** ([bugs/bug-03a-1.md](bugs/bug-03a-1.md)) is fixed.
   This loop prints nothing (it printed three `missing:` lines at the
   bounce):
   `for t in the_session_id_does_not_consume_the_arguments an_indented_bang_fence_closes_at_its_indented_fence; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done; grep -rqE "fn activate_skill_by_frontmatter_name_records_the_directory_name\\b" src/daemon/executor || echo "missing: activate_skill_by_frontmatter_name_records_the_directory_name"`
   - `the_session_id_does_not_consume_the_arguments`:
     `${CLAUDE_SESSION_ID}` with arguments `alpha` and a session id gives
     the session id **and** an `ARGUMENTS: alpha` line. Only argument
     placeholders (`$ARGUMENTS`, an in-range `$ARGUMENTS[N]` / `$N`, a
     matched named argument) take the arguments.
   - `an_indented_bang_fence_closes_at_its_indented_fence`: the body
     `"  ```!\n  uname\n  ```\nafter $0\n"` with arguments `z` gives
     `"[not run: uname]\nafter z\n"`.
   - `activate_skill_by_frontmatter_name_records_the_directory_name`:
     activating a skill by its frontmatter name, then by its directory
     name, in one session, returns the already-active note the second
     time. `SessionEntry.active_skills` holds the directory name.
   - `cargo test --lib -- skills:: dispatch_skills` passes, and
     criteria 5–7 still hold.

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
   criteria 1–7 and 9 hold.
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

### Update — 2026-12-08 07:57 (complete, server-authored)

**Summary:** Phase 03a is implemented, verified and committed (`feat(skills): activate_skill…` + the evidence `docs:` commit). Required behaviours 1–4 are all in: the `[skills]` section (`SkillsConfig.enabled`, default true, live-reload, on `Config`, reference regenerated and blessed); `Skill.arguments` read from frontmatter (list or space-separated string, other shapes empty); the pure substitution core `src/skills/activate.rs` — `$ARGUMENTS`, `$ARGUMENTS[N]`, `$N`, named arguments from a shell-style quoted split, out-of-range indexes and escaped placeholders literal, missing named args empty, unconsumed arguments appended as `ARGUMENTS: …`, `${CLAUDE_SKILL_DIR}`/`{baseDir}`/`${CLAUDE_SESSION_ID}` filled, one pass (substituted text never re-scanned), and every inline `` !`cmd` `` / ```` ```! ```` block replaced by `[not run: …]` with the run-it-yourself flag, a `!` after a character left alone; and the `activate_skill` core tool — full tool-checklist wiring (`CallKind::ActivateSkill`, args, wire, summary, defs, dispatch, route, new `dispatch_skills.rs`), masked ordered result with resources (no dot entries/`SKILL.md`/symlinks, 200-line cap), all five refusals with no side effect, and the in-memory `SessionEntry.active_skills` already-active note (no `SessionMeta` change). All four gates pass; full `cargo test` is green (3908 lib + all integration binaries), `doc_truth` passes with `activate_skill` present in CLAUDE.md, README.md and sre.toml, both name-loop greps print nothing, and the dependency/allowlist and real-HOME preservation checks are clean.

**Notes for review**

- Mutation check performed on the `${CLAUDE_SKILL_DIR}` line: the production change turned `skill_dir_placeholders_are_the_absolute_directory` red (output pasted in the Update Log), then reverted green.
- Environment note: an early full `cargo test` hit `Disk quota exceeded` from ~2,330 leftover `daemoneye-integ-*` temp dirs in the user-quota'd tmpfs `/tmp`; after removing them every gate ran clean. No repo change — but this can recur when `/tmp` fills.
- Adaptations made within spec: the disabled-skill test drives the real config file (`[skills] enabled = false` written to the temp HOME) since no config-handle test seam exists; tool-count test fixtures in `dispatch_tests.rs` were bumped 53→54/31→32/Read 24→25 as the checklist's "existing test files whose counts must learn the new variant" allows.
- `entry.active_skills` is keyed by the requested (directory) name and inserted only after a successful activation, exactly per spec; persisting it is phase 03b.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Checking daemoneye v2.18.1 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 17.89s


TEST
 a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.18s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.18.1 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-a9269f52b02217f5)
kill: (1524582): No such process
kill: (-1525321): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-1bb8aa10414576e6)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-f8d1441a5f6daebf)
     Running tests/config_cli.rs (target/debug/deps/config_cli-79226bee93d2e084)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f5869de5a946ecd7)
     Running tests/hygiene.rs (target/debug/deps/hygiene-8d049e53f942d374)
     Running tests/integration.rs (target/debug/deps/integration-362a0e2b64e0c47c)
     Running tests/isolation.rs (target/debug/deps/isolation-fd922fdf1580db38)
     Running tests/layering.rs (target/debug/deps/layering-aab4b56bd8b8bae9)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-542382a3c927d66a)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-da122d7558deb7aa)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-bea3da642f473763)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-9c9765125cba6e6e)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-7c71708987e1aaa7)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-425eb6c19bee78ce)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +2 -1
- `README.md` — +2 -1
- `assets/memory/knowledge/config-reference.md` — +10 -0
- `assets/prompts/sre.toml` — +15 -0
- `docs/dev/milestones/M47-knowledge/README.md` — +1 -1
- `docs/dev/milestones/M47-knowledge/phase-03a-activate-skill.md` — +146 -1
- `src/ai/tools/args.rs` — +27 -0
- `src/ai/tools/defs.rs` — +31 -0
- `src/ai/tools/dispatch.rs` — +1 -0
- `src/ai/tools/dispatch_tests.rs` — +8 -7
- `src/ai/types/pending.rs` — +7 -0
- `src/ai/types/pending_summary.rs` — +7 -0
- `src/ai/types/pending_wire.rs` — +4 -0
- `src/config/mod.rs` — +2 -0
- `src/config/skills.rs` — +27 -0
- `src/config/types.rs` — +5 -0
- `src/daemon/executor/dispatch_skills.rs` — +230 -0
- `src/daemon/executor/dispatch_skills_tests.rs` — +171 -0
- `src/daemon/executor/mod.rs` — +1 -0
- `src/daemon/executor/route.rs` — +12 -0
- `src/daemon/session.rs` — +5 -0
- `src/skills/activate.rs` — +256 -0
- `src/skills/activate_tests.rs` — +181 -0
- `src/skills/mod.rs` — +5 -0
- `src/skills/readout.rs` — +19 -0

**Commit:** ed8a70c89528e6ca255bb53942d672cc7602da6f

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-08 (bounced)

Bounced with [bug-03a-1](bugs/bug-03a-1.md) (major): `${CLAUDE_SESSION_ID}`
marks the arguments as taken, so a body that uses it and no argument
placeholder drops the arguments (`src/skills/activate.rs:182`); an
indented ```` ```! ```` fence never closes and swallows the rest of the
body (`src/skills/activate.rs:31` vs `:44`); `active_skills` is keyed by
the requested name, not the directory name
(`src/daemon/executor/dispatch_skills.rs:65`, `:120`). Acceptance
criterion 9 holds the fix. Everything else checked out: the four gates
pass on the reviewer's re-run, the 20 named tests exist, the reviewer's
mutation (out-of-range `$N` → empty) turned
`an_out_of_range_index_stays_literal` red, no dependency or allowlist
growth, and the counts read 54 / 32 / 22.

Pre-existing, not this phase's: `find ~/.daemoneye -newer /tmp/de-m47-03a-marker`
showed `var/log/sessions/resident-1.archive.jsonl` (23:56, during the
executor's full `cargo test`, with no daemon running). It holds 67
`[Webhook Alert] disk usage at 95%` lines written by
`daemon::webhook::process::tests::inject_into_sessions_updates_resident_history`,
which takes no HOME guard (`src/daemon/webhook/process.rs:833`). The
reviewer's own full `cargo test` wrote nothing under `~/.daemoneye`.

### Update — 2026-12-08 (takeover: bug-03a-1)

The architect fixed bug-03a-1 directly. The three defects were small
and local, so a re-dispatch round-trip cost more than the fix.

- `src/skills/activate.rs`: `${CLAUDE_SESSION_ID}` no longer sets the
  took-an-argument flag. A ```` ```! ```` block now closes at a line
  whose only non-whitespace content is ```` ``` ````, so it closes when
  indented too, the same way its opening fence is recognised.
- `src/daemon/executor/dispatch_skills.rs`: `active_skills` is checked
  and recorded under `entry.name`, the directory name. The already-active
  note no longer offers a refresh it cannot give.
- Tests: `the_session_id_does_not_consume_the_arguments`,
  `an_indented_bang_fence_closes_at_its_indented_fence` and
  `activate_skill_by_frontmatter_name_records_the_directory_name`.

Red against the original code: all three fail with the pre-fix
production files spliced back in and the new tests kept.

```
test result: FAILED. 0 passed; 3 failed; 0 ignored; 0 measured; 3918 filtered out; finished in 0.04s
```

Green, the four gates: `cargo fmt --all -- --check` exits 0; build and
clippy finish clean; `cargo test`:

```
test result: ok. 3911 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 176.11s
```

Every integration binary is also ok. Acceptance criterion 9 prints
nothing. `find ~/.daemoneye -newer /tmp/de-m47-03a-tk-marker` and
`pgrep -af '^/home/matt/src/daemoneye/target'` both print nothing.

### Review verdict — 2026-12-08

- **Verdict:** escalated
- **Bounces:** 1 ([bug-03a-1](bugs/bug-03a-1.md), major — closed)
- **Executor:** GLM-5.3-Flash (implementation, first try complete),
  then Claude (direct) for bug-03a-1
- **Assists:** the bug-03a-1 takeover.
- **Scope deviations:** `src/ai/tools/args.rs`, outside the closed list,
  holds the args struct; it is the natural place for it (reviewer-noted,
  accepted).
- **Calibration:** the spec named the session-id placeholder and the
  fenced form but gave no negative case for either. The two substitution
  defects sat exactly where the spec had no must-not example. Specs for
  text-rewriting code need one must-not case per rule.

Carried forward (nits, not fixed): a backslash is dropped before any `$`
or `{`, not only before a placeholder (`grep 'foo\$'` loses it); the
`[skills]` struct doc comment reads oddly in the generated reference.
The pre-existing real-HOME leak in
`inject_into_sessions_updates_resident_history`
(`src/daemon/webhook/process.rs`) needs its own fix; it is raised in
the loop report.
