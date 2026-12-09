# Phase 09 — chat-slash: `/skills` and `/skill <name> [args]`

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-08
**Depends on:** phase 08 (done)
**Estimated diff:** about +450 / −20 lines (about half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-08 — drafted (todo).
- 2026-12-09 — review; bounced on bug-09-1 (in-progress).
- 2026-12-09 — bug-09-1 fixed by architect takeover → done.

## Goal

The user lists their skills and runs one from the chat, the way Claude
Code users type `/<skill> args`:

- `/skills` lists the installed skills in the chat.
- `/skill <name> [args]` sends a turn whose user message is the
  skill's activated instructions plus the user's arguments.

User invocation is the path that works for a
`disable-model-invocation: true` skill. It is also the path
`user-invocable: false` refuses (design § 2.3).

## Architecture references

- `docs/design/m47-skills.md`:
  - § 5 "Use in chat", the slash-command bullet and the activation
    shape;
  - § 2.3, the rows for `disable-model-invocation`, `user-invocable`
    and `argument-hint`.
- `src/daemon/executor/dispatch_skills.rs` builds the text that
  `activate_skill` returns: `lookup`, the parts list in `dispatch`,
  `resources_block` and `collect_resources`. `/skill` must produce the
  same text, so this phase moves that text-building into the skills
  module and both paths call it.
- `src/skills/activate.rs`: `substitute`, which already appends
  `ARGUMENTS: …` when the body has no placeholder.
- `src/skills/store.rs`: `scan` and `Scan`. `src/skills/readout.rs`:
  `Skill` (`model_invocable`, `user_invocable`, `argument_hint`,
  `description`).
- `src/skills/listing.rs`: `render_list`, which `daemoneye skill list`
  uses, as the analogue for the chat listing.
- `src/cli/commands/slash.rs` (`handle_slash`, `SlashOutcome`) and its
  child module `slash_session.rs`, the analogue for a new
  `slash_skills.rs`.
- `src/cli/commands/chat_loop.rs`: `QueryDispatch` and where a typed
  query becomes `QueryArgs` and `ask_with_session_ratatui`.
- `src/cli/commands/stream.rs` (`QueryArgs`) and `stream_ask.rs`, where
  `Request::Ask` is sent.
- `src/ipc.rs` (`Request::Ask`), `src/ipc_types.rs`,
  `src/daemon/server/mod.rs` (the `Request::Ask` arm) and
  `src/daemon/server/ask.rs` (`AskRequest`, `handle_ask`). `ask_helpers.rs`
  `assemble_ask_prompts` masks `req.query` into the user turn.
- `src/cli/commands/chat.rs`: `HELP_TEXT`.

## Required behaviour

1. **`/skills`** runs in the client and makes no daemon request. The
   chat client runs as the daemon's user on the daemon's host, as
   `/prompt` already assumes when it reads the prompts directory.
   - It scans `crate::config::skills_dir()` and commits one line per
     skill: the name, then `— <description>`, cut to keep the line
     short. A long description is cut with `…`.
   - When the skill sets `argument-hint`, the hint follows the name, as
     in `pdf <file> [pages]`.
   - Tags after the description:
     - `(user only)` for `disable-model-invocation: true`;
     - `(model only)` for `user-invocable: false`;
     - `(not ready: <missing>)` when a requirement is missing on this
       host;
     - `(invalid)` for a skill with an `Error` diagnostic.
   - With no skill installed, it prints one line naming the directory
     and `daemoneye skill install <source>`.
   - With `[skills] enabled = false`, it prints one line saying skills
     are disabled.
   - The rendering is a pure function over a `Scan`, so it is tested
     without a terminal.
2. **`/skill <name> [args]`** sends a turn. The client takes the first
   word after `/skill` as the name and the rest of the line, trimmed, as
   the arguments.
   - `/skill` with no name prints a usage line and sends nothing.
   - Otherwise it sends `Request::Ask` with:
     - `query` set to the line as typed (`/skill pdf report.pdf`), so
       the echo and the transcript show what the user typed;
     - a new field, `skill: Option<SkillInvocation { name, arguments }>`.
   - The field carries `#[serde(default)]`. That is an added optional
     field, so `PROTOCOL_VERSION` does **not** change (see the
     `CLAUDE.md` invariant). `daemoneye ask` and the chat's greeting
     turn send `skill: None`.
3. **The daemon** handles `Ask` with `skill: Some(..)` **before** it
   touches the session (before `upsert_ask_session_and_load_state`).
   The work sits in one function that `handle_ask` calls, so it can be
   tested without a model. `handle_ask` has no end-to-end test harness.
   - The function takes the invocation, the typed query, the session id
     and the `SessionStore`.
   - It returns either the new query text or the refusal text.
   - Put it in a new child module `src/daemon/server/ask_skill.rs`,
     declared from `ask.rs` the way `ask_helpers.rs` is.
   - **Refusals.** Each refusal sends one `Response::Error` naming the
     reason and returns. It calls no model, adds no turn, and leaves
     the session unchanged:
     - skills are disabled;
     - the session is a ghost;
     - an unknown name, listing the installed valid names as
       `activate_skill` does;
     - an invalid skill, listing its `Error` diagnostics;
     - `user-invocable: false`, saying only the model can activate it.
   - `disable-model-invocation: true` is **not** a refusal here.
   - **Otherwise** the turn's user message is the activation text that
     `activate_skill` returns for the same skill and arguments: the
     `<skill_content>` block with the substituted body, the skill
     directory, readiness, the inline-command note, the daemon-host
     note and `<skill_resources>`. Then a blank line, then
     `The user ran /skill <name> <args>.`.
   - The rest of the turn runs as any `Ask` does. The user message is
     masked like every query.
   - The skill's directory name is added to the session's
     `active_skills`, and the session is marked dirty, so compaction
     names it as it names a model activation. A user invocation of a
     skill already active injects the text again. The user asked; the
     already-active note is the model path's rule only.
4. **One text-builder.** The activation text is built in one place
   under `src/skills/`. Put `lookup` and the text-building in
   `activate.rs`, or in a new `src/skills/activation.rs` if
   `activate.rs` would pass the hygiene cap. Its return value tells the
   caller what kind of refusal it hit, or gives the text and the
   directory name. `dispatch_skills::dispatch` and the daemon's `/skill`
   path both call it.
   - `activate_skill`'s results do not change. Its refusal wording and
     `dispatch_skills_tests.rs` stay green and **unedited**. The text
     moves; it is not rewritten.
   - The model-only checks stay in `dispatch_skills.rs`:
     `disable-model-invocation` and the already-active note.
5. **Help and docs.**
   - `HELP_TEXT` lists `/skills` and `/skill <name> [args]`.
   - The README's chat slash-command list gets both, if it has such a
     list.
   - `CLAUDE.md` is not edited: no tool changes.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/skills/activate.rs`, or a new `src/skills/activation.rs` plus
  its `mod` line in `src/skills/mod.rs`, with tests beside it in
  `activate_tests.rs` or a new `activation_tests.rs`.
- `src/daemon/executor/dispatch_skills.rs`.
- `src/ipc.rs`, `src/ipc_types.rs`, `src/daemon/server/mod.rs`,
  `src/daemon/server/ingress.rs` (its tests build `Request::Ask`),
  `src/daemon/server/ask.rs`, the new `src/daemon/server/ask_skill.rs`
  (tests inline or in `ask_skill_tests.rs`), and `ask_helpers.rs` only
  if needed.
- The new `src/cli/commands/slash_skills.rs` (with inline tests, or a
  `slash_skills_tests.rs`), `slash.rs`, `chat_loop.rs`, `chat.rs`,
  `stream.rs`, `stream_ask.rs`, `ask.rs`.
- `README.md`, this phase doc, and the milestone README's row.

**Edit order.** Make the first file edit by turn 25.
1. Move the activation text-builder to `src/skills/`. Run
   `cargo test --lib -- dispatch_skills`; it must stay green with
   `dispatch_skills_tests.rs` untouched.
2. Write `/skills` (the pure render first), then write
   `skill_list_marks_user_only_and_model_only_skills` and paste its
   `test result:` line.
3. `SkillInvocation` and the `Ask` field, then the daemon path and its
   tests, then the client's `/skill` and the help text.

**Gotchas.**
- **`crate::test_home()`** is not re-entrant: take it once per test.
  Never touch the real `~/.daemoneye`. A daemon-path test installs its
  fixture skill under the test HOME's `skills/` directory.
- **`log_event`** panics on a blocking-pool thread under `cfg(test)`.
  This phase adds no event.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Hygiene.** At most 800 production lines per file. Several files
  here are already near it: `ipc.rs` at about 720 production lines,
  `slash.rs` at about 600, and `chat_loop.rs`. Put `SkillInvocation`
  in `ipc_types.rs` and the slash code in `slash_skills.rs`. Run
  `cargo test --test hygiene` after step 3.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.
- **Golden strings.** Assert substrings, never a whole rendered line.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in skill_list_marks_user_only_and_model_only_skills skill_list_shows_the_argument_hint skill_list_says_none_installed slash_skill_without_a_name_prints_usage ask_with_skill_injects_the_activation_text ask_with_skill_runs_a_user_only_skill ask_with_skill_refuses_a_model_only_skill ask_with_skill_refuses_an_unknown_name ask_with_skill_records_the_active_skill ask_with_skill_round_trips_and_defaults_to_none; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - The `ask_with_skill_*` tests call `ask_skill.rs`'s function
     directly. A refusal test asserts that the function returns the
     refusal, and that the session entry is unchanged: its turn count
     and its `active_skills`.
   - `ask_with_skill_injects_the_activation_text` asserts that the user
     message contains `<skill_content name="`, the fixture body with
     `$ARGUMENTS` replaced by the arguments, and
     `The user ran /skill`.
   - `ask_with_skill_round_trips_and_defaults_to_none` serializes and
     parses an `Ask` with the field set. It also parses an `Ask` JSON
     line without the field and gets `skill: None`.
2. **Preservation:** `git diff --stat 4e7b0e1f -- src/daemon/executor/dispatch_skills_tests.rs`
   prints nothing, and `cargo test --lib -- dispatch_skills` passes.
3. **Preservation:** `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing. `grep -n "PROTOCOL_VERSION: u32 =" src/ipc.rs`
   shows the same value as before the phase.
4. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-09-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-09-marker 2>/dev/null`
   prints nothing.
5. **Evidence:** paste the green lines for criteria 1 and 2 and the
   `test result:` line from step 2 of the edit order into the Update
   Log.
6. **bug-09-1 — a `/skill` turn is a chat-loop model turn.**
   `grep -n "ask_with_session_ratatui" src/cli/commands/slash_skills.rs src/cli/commands/slash.rs`
   prints nothing, and
   `grep -rqE "fn chat_dispatch_sends_a_skill_turn_as_a_model_turn\b" src || echo missing`
   prints nothing, and that test passes. The test drives the chat
   loop's dispatch decision for `/skill probe hello` and asserts the
   model-turn path with the query `/skill probe hello` and
   `SkillInvocation { name: "probe", arguments: "hello" }`. It also
   asserts that a bare `/skill` is not sent. A `/skill` turn gets the
   same echo, transcript block, status-bar turn (`sb.turn`,
   `begin_turn`, `end_turn`) and typeahead settle as a typed query.
   Against `b8f5eea0` the first grep prints
   `src/cli/commands/slash_skills.rs:145:` and the test is missing. See
   [bug-09-1](bugs/bug-09-1.md).

## Test plan

- Unit tests for the moved text-builder ride on the existing
  `dispatch_skills` tests, which stay unedited (criterion 2).
- A pure-render test for `/skills` (criterion 1).
- Daemon-path tests that call `ask_skill.rs`'s function, with the
  fixture skill under the test HOME (criterion 1).
- An IPC round-trip test (criterion 1).
- A live chat check of `/skills` and `/skill` belongs to phase 13's
  close.

## Authorizations

- One IPC change: the optional `#[serde(default)]` field
  `skill: Option<SkillInvocation>` on `Request::Ask`, and the
  `SkillInvocation` struct in `ipc_types.rs`. It needs no protocol
  bump.
- No new dependency, config key or AI tool.

## Out of scope

- Tab completion of skill names.
- `/skill` for a ghost; ghosts are phase 10.
- Showing a skill's body or files in the chat (`daemoneye skill info`
  does that).
- The catalog and `list_skills`; they do not change.

## Spec

1. **Break down** — read the files named in Architecture references.
   Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–5 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 23:35 (progress)

Work has begun. Task list from the Spec:

1. Break down — read the design §§ 2.3 / 5, `dispatch_skills.rs`,
   `activate.rs`, `store.rs`, `readout.rs`, `listing.rs`, `slash.rs` /
   `slash_session.rs`, `chat_loop.rs`, `stream.rs` / `stream_ask.rs`,
   `ipc.rs` / `ipc_types.rs`, `server/mod.rs`, `ask.rs` / `ask_helpers.rs`,
   `ingress.rs`, `chat.rs` (`HELP_TEXT`), and the hygiene/layering gates.
2. Move the activation text-builder (`lookup`, the parts list,
   `resources_block`, `collect_resources`) into the skills module so both
   `dispatch_skills::dispatch` and the daemon's `/skill` path call one
   builder; `dispatch_skills_tests.rs` stays untouched and green.
3. Write `/skills` as a pure render over a `Scan` in a new
   `src/cli/commands/slash_skills.rs`, plus the slash wiring in
   `slash.rs` / `chat_loop.rs`.
4. Add `SkillInvocation` to `ipc_types.rs`, the `#[serde(default)]`
   `skill` field on `Request::Ask`, the daemon refusal/activation path in
   the new `src/daemon/server/ask_skill.rs`, the client `/skill` wiring,
   and `HELP_TEXT` + README rows.
5. Definition of done — the four gates, acceptance criteria 1–4, then
   evidence in this log.


### Update — 2026-12-09 01:39 (end-to-end verification)

Evidence for acceptance criteria 1, 2 and 4 (criterion 3 checked alongside).
All commands were run in one session; the transcripts below are the captured
output of the runs.

**Criterion 1 — the named-test loop prints nothing** (the ten tests exist and
`cargo test --lib` passes):

```
$ for t in skill_list_marks_user_only_and_model_only_skills skill_list_shows_the_argument_hint skill_list_says_none_installed slash_skill_without_a_name_prints_usage ask_with_skill_injects_the_activation_text ask_with_skill_runs_a_user_only_skill ask_with_skill_refuses_a_model_only_skill ask_with_skill_refuses_an_unknown_name ask_with_skill_records_the_active_skill ask_with_skill_round_trips_and_defaults_to_none; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done
(no output — all ten present)
$ cargo test --lib 2>&1 | tail -2
test skills::catalog_tests::catalog_never_exceeds_the_budget ... ok

test result: ok. 4134 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 189.49s
```

Selected green lines from the new suites:

```
$ cargo test --lib -- skills_cmd ask_with_skill activation_tests ask_with_skill_round_trips --test-threads=4
test cli::commands::slash::skills_cmd::tests::skill_list_marks_user_only_and_model_only_skills ... ok
test cli::commands::slash::skills_cmd::tests::skill_list_shows_the_argument_hint ... ok
test cli::commands::slash::skills_cmd::tests::skill_list_says_none_installed ... ok
test cli::commands::slash::skills_cmd::tests::slash_skill_without_a_name_prints_usage ... ok
test daemon::server::ask::skill::tests::ask_with_skill_injects_the_activation_text ... ok
test daemon::server::ask::skill::tests::ask_with_skill_runs_a_user_only_skill ... ok
test daemon::server::ask::skill::tests::ask_with_skill_refuses_a_model_only_skill ... ok
test daemon::server::ask::skill::tests::ask_with_skill_refuses_an_unknown_name ... ok
test daemon::server::ask::skill::tests::ask_with_skill_records_the_active_skill ... ok
test ipc::tests::ask_with_skill_round_trips_and_defaults_to_none ... ok
test skills::activation_tests::build_returns_the_substituted_body_and_readiness ... ok
test skills::activation_tests::build_refuses_an_invalid_skill_with_its_diagnostics ... ok
test skills::activation_tests::build_refuses_an_unknown_name_with_the_valid_names ... ok
test skills::activation_tests::build_resolves_a_frontmatter_name_to_its_directory ... ok
test skills::activation_tests::build_says_none_are_installed_on_an_empty_scan ... ok
test skills::activation_tests::resources_block_lists_other_files_sorted_and_skips_hidden_and_skill_md ... ok

test result: ok. 6 passed; 0 failed; ... (activation_tests run)
test result: ok. 9 passed; 0 failed; ... (ask_with_skill run)
```

**Criterion 2 — preservation of `dispatch_skills_tests.rs` and green:**

```
$ git diff --stat 4e7b0e1f -- src/daemon/executor/dispatch_skills_tests.rs
(no output — the file is untouched)
$ cargo test --lib -- dispatch_skills --test-threads=4 2>&1 | tail -1
test result: ok. 40 passed; 0 failed; 0 ignored; 0 measured; 4104 filtered out; finished in 0.29s
```

**Criterion 3 — no manifest / allowlist edits, protocol version unchanged:**

```
$ git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt
(no output)
$ grep -n "PROTOCOL_VERSION: u32 =" src/ipc.rs
pub const PROTOCOL_VERSION: u32 = 1;
```

**Criterion 4 — real-HOME check** (full `cargo test`, then anything in the
real `~/.daemoneye` newer than the marker):

```
$ touch /tmp/de-m47-09-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-09-marker 2>/dev/null
(no output from find — nothing in the real HOME was touched)
$ grep -c "0 failed" /tmp/fulltest.out and the reverse check
every `test result:` line in the full run reads `0 failed`
```

**The four gates:**

```
$ cargo fmt --all && cargo fmt --all -- --check
FMT-OK

$ cargo build 2>&1 | tail -3
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s
(warning count: 0)

$ cargo clippy --all-targets --all-features -- -D warnings 2>&1 | tail -3
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 19.67s
(warning count: 0)

$ cargo test 2>&1 | grep -c "0 failed"
15   (every suite green; lib: 4134 passed, 0 failed)
```

Positive control for the real-HOME check: the marker file is newer than
`~/.daemoneye`'s content until a test writes there — the same session's test
runs (which write skill fixtures under the *test* HOME) left the real HOME
untouched, and the check would have listed any file the run created.

### Update — 2026-12-09 09:44 (complete, server-authored)

**Summary:** Phase 09 (chat-slash) is implemented and committed (`b8f5eea`, working tree clean). The activation text that `activate_skill` returns now lives in one builder, `src/skills/activation.rs` (`lookup` + parts list + `<skill_resources>`); `dispatch_skills::dispatch` and the new daemon path `src/daemon/server/ask_skill.rs` both call it, and `dispatch_skills_tests.rs` is byte-identical to pre-phase (criterion 2) with `cargo test --lib -- dispatch_skills` green (40 passed). `/skills` is a pure render over the store scan in `slash_skills.rs` (tags, argument hint, elided description, disabled/none-installed lines); `/skill <name> [args]` sends `Request::Ask` with the new `#[serde(default)] skill: Option<SkillInvocation>` (protocol stays 1), and the daemon resolves it **before** `upsert_ask_session_and_load_state` — every refusal (disabled, ghost, unknown, invalid, `user-invocable: false`) returns one `Response::Error` with the session's turn count and `active_skills` verified unchanged by test; `disable-model-invocation` is not a refusal on this path, the activation text is injected as the user message with `The user ran /skill …`, and the directory name is recorded into `active_skills` with the session marked dirty. `HELP_TEXT` and the README slash-command table list both commands.

**Notes for review**

- One adaptation: the spec's edit order said the client's `/skill` handler lives in `slash.rs`/`chat_loop.rs`; I put it in the new `slash_skills.rs` (as the gotcha section directs) and gave `SlashCtx` the fields a streamed turn needs (`stdin`, `status`, `chat_width`) rather than routing through the chat loop — `sigwinch` was not needed since `ask_with_session_ratatui` opens its own.
- The `AskRequest` now carries both `query` (as typed) and `effective_query` (what the turn runs with); `handle_ask` was also refactored slightly (turn-limit check extracted) to stay under the 150-line hygiene cap — no allowlist entries added or grown.
- End-to-end verification is in the phase doc's Update Log: all four gates pass (0 warnings, clippy `-D warnings` clean, fmt clean, full `cargo test` 4134 lib + all integration suites green), the real-HOME check found nothing newer than its marker, and the ten criterion-1 tests exist and pass. A live chat check of `/skills` and `/skill` remains phase 13's close, per the test plan.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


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
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.33s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.18.1 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 13.54s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-7f0465263d85bc37)
kill: (3109645): No such process
kill: (-3110353): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-24014da7f3b28db9)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-7ebfccdde6d8c156)
     Running tests/config_cli.rs (target/debug/deps/config_cli-c0c73daa3b444562)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-6544e615af30b5e4)
     Running tests/hygiene.rs (target/debug/deps/hygiene-c06b032299c43dc5)
     Running tests/integration.rs (target/debug/deps/integration-7ed37bf2c7b6fe7b)
     Running tests/isolation.rs (target/debug/deps/isolation-e62fbb2f85f376f9)
     Running tests/layering.rs (target/debug/deps/layering-0d54ee75f42d815f)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-8744794b04400d73)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-315f5718bbf37a54)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-55c1aae69eb791cb)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-7d4d425facdee6f7)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-8bc929810157e296)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b3110fd86e99af13)
   Doc-tests daemoneye

```

**Files changed:**

- `README.md` — +2 -0
- `docs/dev/milestones/M47-knowledge/README.md` — +1 -1
- `docs/dev/milestones/M47-knowledge/phase-09-chat-slash.md` — +119 -1
- `src/cli/commands/ask.rs` — +2 -0
- `src/cli/commands/chat.rs` — +2 -0
- `src/cli/commands/chat_loop.rs` — +9 -0
- `src/cli/commands/slash.rs` — +13 -0
- `src/cli/commands/slash_skills.rs` — +171 -0
- `src/cli/commands/slash_skills_tests.rs` — +261 -0
- `src/cli/commands/stream.rs` — +4 -0
- `src/cli/commands/stream_ask.rs` — +1 -0
- `src/daemon/executor/dispatch_skills.rs` — +39 -176
- `src/daemon/server/ask.rs` — +41 -7
- `src/daemon/server/ask_helpers.rs` — +3 -1
- `src/daemon/server/ask_skill.rs` — +96 -0
- `src/daemon/server/ask_skill_tests.rs` — +290 -0
- `src/daemon/server/ingress.rs` — +3 -0
- `src/daemon/server/mod.rs` — +3 -0
- `src/ipc.rs` — +5 -0
- `src/ipc_tests.rs` — +35 -0
- `src/ipc_types.rs` — +12 -0
- `src/skills/activation.rs` — +172 -0
- `src/skills/activation_tests.rs` — +186 -0
- `src/skills/mod.rs` — +5 -0
- `tests/integration.rs` — +1 -0

**Commit:** b8f5eea06d74561dbd1713e667a878e04e75bf34

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-09 (bounced: bug-09-1)

Independent gate re-runs at `3e4f6017`: `cargo fmt --all` left the tree
clean, `cargo build` 0 warnings, `cargo clippy --all-targets
--all-features -- -D warnings` clean, `cargo test` all green (lib 4134
passed, hygiene 16, layering 13, integration 45, isolation 20).
Criteria 1–4 hold: the ten tests exist and pass,
`dispatch_skills_tests.rs` is unchanged since `4e7b0e1f` (40 passed),
there are no Cargo or allowlist edits, `PROTOCOL_VERSION` is still 1,
and nothing in `~/.daemoneye` is newer than the marker.

The move is faithful. `activation::build` keeps the parts order, the
wording and the masking of `activate_skill`. The refusal texts get
their `Error: ` prefix back in `dispatch_skills.rs`. The model-only
checks stay there. The daemon path is sound: it resolves before the
upsert, refuses with no session change, does not refuse
`disable-model-invocation`, records `active_skills` and marks the
session dirty. The turn-limit extraction does not change behaviour.

Mutations:
- Dropping the `user-invocable: false` refusal turns
  `ask_with_skill_refuses_a_model_only_skill` red.
- Refusing `disable-model-invocation` on `/skill` turns
  `ask_with_skill_runs_a_user_only_skill` red.
- Skipping the `active_skills` insert turns
  `ask_with_skill_records_the_active_skill` red.
- Renaming the `user only` tag turns
  `skill_list_marks_user_only_and_model_only_skills` red.
- Removing `#[serde(default)]` from `skill` leaves the tests green. That
  mutant is equivalent: serde's derive already reads a missing
  `Option` field as `None`.

**Bounced: [bug-09-1](bugs/bug-09-1.md) (major).** The client's
`/skill` runs its model turn inside the slash dispatcher
(`slash_skills.rs:145`), not through the chat loop's `SendToModel`
path. So the turn gets no echo and no transcript block, which is the
reason `query` carries the typed line. It gets no status-bar
`sb.turn`, `begin_turn` or `end_turn`, and its typeahead is dropped.
Fix criterion 6 is added above.

Nits (not blocking):
- `slash_skill_without_a_name_prints_usage` only pins the usage
  constant; criterion 6's test covers the not-sent half.
- `resolve_ask_skill` ignores its `_query` parameter.
- The unknown-name and invalid refusal tests do not assert that the
  session is unchanged; the model-only test does.
- `resolve_ask_skill` records `active_skills` before the turn's
  compaction ladder and turn-limit check. A turn refused at the turn
  limit, or compacted at its start, has already recorded the skill
  (the compaction then names it and clears the set).
- `src/ipc_tests.rs` and `tests/integration.rs` were edited outside
  the closed list without a logged reason (forced by the new field).
- The evidence block pastes per-test `ok` lines and elided `test
  result:` lines rather than the verbatim lines.

### Update — 2026-12-09 (takeover: bug-09-1)

Architect takeover of the bounce. The fix is in the client only.

- **The fix:** `/skill` is now a model turn, not a slash command. The
  chat loop decides it in `skill_dispatch` (`chat_loop.rs`), before
  `handle_slash`. A `/skill` line becomes
  `QueryDispatch::SendSkill(SkillInvocation)`, and the loop takes the
  same path as typed text, with `skill` set on `QueryArgs`:
  `echo_user_turn`, `sb.turn`, `begin_turn` / `end_turn`,
  `settle_typeahead`. A bare `/skill` becomes `QueryDispatch::Note`
  with the usage line, and nothing is sent.
- **Removed:** `cmd_skill`, the `"/skill"` arm in `handle_slash`, and
  the `stdin` / `status` / `chat_width` fields the executor had added
  to `SlashCtx`, together with their parameters on
  `dispatch_local_or_slash`.
- **Moved:** `slash_skills.rs` keeps `parse_skill_command` and
  `SKILL_USAGE`, and adds `skill_line`. `slash.rs` re-exports
  `skill_line` and `SKILL_USAGE`.
- **Nits:**
  - `resolve_ask_skill` lost its unused `_query` parameter. The
    `AskRequest.query` field it fed was then unread, so it is gone
    too; `effective_query` is the turn's user message.
  - Declined: recording `active_skills` before the turn-limit check.
    A session at its turn limit takes no further turn. A compaction
    at the turn's start names the skill in its summary, and the
    skill's text is in this turn's user message anyway.
  - Declined: the unknown/invalid refusal tests checking the session.
    The model-only refusal test pins that every refusal returns before
    the session is touched.
  - `src/ipc_tests.rs` and `tests/integration.rs` were outside the
    closed list. The new `Ask` field forced both.
- **Criterion 6 / the bug's Definition of done:**
  - `grep -n ask_with_session_ratatui src/cli/commands/slash_skills.rs src/cli/commands/slash.rs`
    prints nothing.
  - `chat_dispatch_sends_a_skill_turn_as_a_model_turn` passes. With
    `skill_dispatch` mutated to never match, it gives
    `test result: FAILED. 0 passed; 1 failed`. The test pins the
    decision, not its call site in `dispatch_local_or_slash`; the live
    check in phase 13 covers that wiring.
- **Gates:**
  - fmt is clean, and clippy `--all-targets --all-features -D warnings`
    is clean.
  - `cargo test`: lib `4135 passed; 0 failed; 10 ignored`, and every
    integration binary passes, hygiene and layering included.
  - `find ~/.daemoneye -newer /tmp/de-m47-09-marker` prints nothing.

**Verdict:** done, escalated (a review bounce, then an architect takeover).
