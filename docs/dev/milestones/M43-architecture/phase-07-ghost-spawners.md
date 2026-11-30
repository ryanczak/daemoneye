# Phase 07 — ghost-spawners: every ghost spawn path goes through one spawner; each path keeps its own lifecycle notices

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-30
**Depends on:** phase 06c (done)
**Estimated diff:** about +300 / −250 lines
**Tags:** language=rust, kind=refactor, size=m

## Goal

This is ledger row A4b, first half. **PE decision 2026-11-30:** 07 is a
pure refactor that preserves behaviour. Phase 07b makes the paths publish
one set of events and fixes the resume slot leak.

**Today** four production paths spawn a Ghost Shell. Each one writes out
the same sequence by hand:
1. reserve a concurrency slot;
2. start the session;
3. publish Started;
4. run the turn;
5. publish Completed or Failed.

The four paths are:
- `spawn_webhook_ghost` (`src/webhook/process.rs`);
- `run_scheduled_ghost_job` (`src/daemon/scheduled.rs`);
- `handle_resume_run` (`src/daemon/server/handlers.rs`);
- the `spawn_ghost_shell` tool: `spawn_ghost` / `start_spawn_session` in
  `src/daemon/executor/knowledge/ghost.rs`. It starts the session and
  publishes Started. Its two consumers run the turn: the chat
  (`spawn_chat_ghost_session`, `src/daemon/stream/conversation_helpers.rs`)
  and a ghost calling a ghost (`execute_ghost_tool_batch`,
  `src/daemon/ghost/turn_helpers.rs`).

The paths differ in which notices they publish and with what text.

**After this phase:**
- **A new module, `src/daemon/ghost/spawn.rs`,** owns the sequence, and
  every path calls it.
- **A `SpawnNotices` trait** carries what differs. Each path has one impl
  that publishes, and logs, exactly what that path does today.
- **The notice impls all live in `spawn.rs`.** So 07b replaces them in
  one file.

**Behaviour is unchanged:**
- every notice keeps its kind, name, text and bus;
- every log line and `log_event` stays;
- every IPC reply, every tool result and every `mark_done` stays;
- the spawn-vs-await choice at each path stays.

## Facts (pre-verified 2026-11-30; do not re-derive)

- **Primitives**, all in `src/daemon/ghost.rs`:
  - `reserve_ghost_slot(&Config) -> Option<GhostSlot>`. `GhostSlot` is
    RAII: dropping it releases the slot.
  - `GhostManager::start_session_with_config(sessions, &Runbook,
    &GhostConfig, message, GhostTrigger, ghost_commands_default, slot) ->
    Result<String>`. **Its body has no `?` and no `Err`, so it always
    returns `Ok`.** Every caller's `Err` arm is unreachable, including the
    scheduler's "could not start" Failed notice.
  - `trigger_ghost_turn(sid, &SessionStore, &Config, &Arc<ScheduleStore>)
    -> Result<()>`. It takes the slot back and releases it.
  - The session log path is
    `crate::daemon::session::session_file(&sid).display().to_string()`.
- **`GhostManager::start_session`** (`ghost.rs`) is called only from
  `ghost.rs`'s own `#[cfg(test)] mod tests`. It is the "fifth site" the
  ledger counted.
- **Notices** go through
  `crate::webhook::publish_ghost_event(&Bus, GhostEvent, name, content)`.
- **The bus each path publishes on today:**
  - webhook: `state.bus` (`Arc<Bus>`);
  - scheduler: its `bus: &Bus` parameter;
  - tool, chat consumer and nested consumer: `crate::bus::global()`.

  **Keep each one.**
- **What each path does today.** This is the behaviour to preserve. Read
  each function once, in full, and carry every string over verbatim.

  | Path | Slot full | Started | Completed | Failed (turn error) | Turn |
  |---|---|---|---|---|---|
  | Webhook | `log::warn!` + Skipped (name = alert name) | yes (name = runbook) | yes | `log::error!` + Failed | spawned (the whole sequence runs in one `tokio::spawn`) |
  | Scheduler | `log::warn!` + Skipped (name = job name) + `mark_done(false, …)` | yes (job name) | yes, then `mark_done(true)` | `log::error!` + Failed, then `mark_done(false, …)` | awaited |
  | Resume | `Response::Error`, no notice | none | none | `log::error!` only | spawned |
  | Tool | tool `Result` text, no notice | yes, with `(job_id: …)` | none: its consumer publishes | none: its consumer publishes | in its consumer |
  | Tool → chat | – | – | yes | `log::error!` + Failed | spawned |
  | Tool → nested ghost | – | – | none | `log::error!` + `log_event("ghost_error", …)` | awaited |

  A runbook that fails to load after the slot is reserved drops the slot.
  No notice is published on that path today. Keep that.

## Required behaviour

1. **`start_session_with_config` returns `String`, not `Result<String>`.**
   Its doc comment says it cannot fail. Every caller's unreachable `Err`
   arm goes, including the scheduler's "could not start" Failed notice and
   its `mark_done`.
2. **`src/daemon/ghost/spawn.rs`**, a child module of `ghost.rs`, holds
   the following.
   - **`pub(crate) trait SpawnNotices`.** It has one method per lifecycle
     moment, and each method's default does nothing:
     - `skipped(&self, max: usize)`;
     - `started(&self, session_id: &str, session_log: &str)`;
     - `completed(&self, session_id: &str, session_log: &str)`;
     - `failed(&self, session_id: &str, session_log: &str, error: &anyhow::Error)`.

     Adjust the parameters if a path needs more. Note it in the Update Log.
   - **`reserve(config, &impl SpawnNotices) -> Option<GhostSlot>`.** It
     calls `reserve_ghost_slot` and, on `None`, calls `skipped` with the
     cap.
   - **`start(slot, …, &impl SpawnNotices) -> StartedGhost`.** It calls
     `start_session_with_config` with the same arguments the path passes
     today, then calls `started`. `StartedGhost` carries `session_id` and
     `session_log`.
   - **`run_turn(session_id, sessions, config, schedule_store, &impl
     SpawnNotices) -> anyhow::Result<()>`.** It calls `trigger_ghost_turn`,
     then calls `completed` or `failed`, and returns the turn's result so
     the path can do its own bookkeeping (`mark_done`).
   - **The six impls,** one per row of the Facts table:
     - `WebhookNotices`;
     - `ScheduledNotices`;
     - `ResumeNotices`;
     - `ToolNotices`;
     - `ChatSpawnNotices`;
     - `NestedSpawnNotices`.

     Each one carries the names and bus its row needs. It publishes and
     logs exactly what that row does today, with the same text, the same
     `GhostEvent` kind, the same notice name and the same bus.
     `log::warn!`/`log::error!` lines move into the impl. `mark_done`
     stays at the scheduler site.
3. **Every path calls the spawner.** Calls to `reserve_ghost_slot`,
   `start_session_with_config` and `trigger_ghost_turn` outside
   `ghost.rs` and `ghost/spawn.rs` become `spawn::reserve`,
   `spawn::start` and `spawn::run_turn`. Where a path runs the turn
   today (spawned or awaited) does not change.
4. **`GhostManager::start_session`** gets `#[cfg(test)]`, on the line
   directly above `pub async fn start_session(`, after its doc comment.
   The doc comment says it is a test helper.
5. **New preservation test, in `spawn.rs`'s tests:
   `each_paths_notices_keep_their_kind_name_and_text`.**
   - It builds a `crate::bus::Bus::new()` and subscribes one inline
     subscriber (`subscribe_inline` with `Filter::default()`) that pushes
     every notice into an `Arc<Mutex<Vec<…>>>`. It holds `crate::test_home()`
     once, because `publish` journals.
   - It calls each impl's hooks with fixed arguments: session id `"g-1"`,
     session log `"/tmp/s.jsonl"`, error `anyhow::anyhow!("exit 1")`, cap
     `3`, alert `"disk-full"`, runbook `"rotate-logs"`, job `"nightly"`,
     job id `"j-1"`.
   - It asserts each notice's title and its `kind` label.
   - **A hook that publishes nothing today must publish nothing,** so
     assert the vector did not grow. This covers resume (every hook),
     the tool's skipped/completed/failed, and nested-spawn.
   - **The expected titles are copied from the drafting commit's format
     strings.** Each must start with its `[Ghost Shell …]` tag and contain
     its fixed words:
     - `"Concurrency limit reached for alert: disk-full"`;
     - `"Autonomous remediation triggered for alert: rotate-logs — session log: /tmp/s.jsonl"`;
     - `"Scheduled job 'nightly' skipped — concurrency limit reached"`;
     - `"AI-requested ghost shell started for runbook: rotate-logs (job_id: j-1)"`;
     - `"AI-requested ghost shell error for runbook: rotate-logs — exit 1 — session log: /tmp/s.jsonl"`;
     - and so on, for every notice in the Facts table.

     **Do not paste a test run's output in as the expected value.** Write
     each expected title from the `format!` string at the drafting commit
     (`git show <drafting commit>:<path>`).
   - **Write it as soon as the impls exist, before any path is switched
     over.** It must pass then, and again after every path is switched.

## Statement of work

**Closed file list.** If the compiler names another file, write down why
in the Update Log before you edit it.
- `src/daemon/ghost.rs`, `src/daemon/ghost/spawn.rs` (new),
  `src/daemon/ghost/turn_helpers.rs`
- `src/webhook/process.rs`, `src/daemon/scheduled.rs`,
  `src/daemon/server/handlers.rs`
- `src/daemon/executor/knowledge/ghost.rs`,
  `src/daemon/stream/conversation_helpers.rs`
- `CLAUDE.md`: one new Key-files row for `spawn.rs`, and the "Ghost Shell
  conventions" bullets that name `reserve_ghost_slot` /
  `start_session_with_config` as each spawner's own steps. Edit only
  those.
- This doc, the milestone README's row 07, and `docs/dev/NEXT.md`.

**How to work.**
- **Your first edit, by turn 10,** is rule 1, followed by
  `cargo test --no-run` and fixing every `Err` arm it names. Read only
  `start_session_with_config` first.
- **Then `spawn.rs`:** the trait, the three functions and the six impls,
  then rule 5's test. Run the test by exact name, and paste the pass.
- **Then one path per step**, each followed by `cargo test --no-run`:
  1. resume;
  2. scheduler;
  3. webhook;
  4. tool + chat consumer;
  5. nested consumer.

  After each, re-run rule 5's test once.
- **Then rule 4 and CLAUDE.md.**
- **The verifier stops a run after 6 consecutive edits that leave one file
  with compile errors.** Convert a function's signature and body in one
  patch. Never remove an import while anything in the file still uses it.
- **Do not read:** `src/daemon/executor/*` other than
  `knowledge/ghost.rs`, `src/daemon/stream/conversation.rs`,
  `src/bus/*` beyond `Bus::new` / `subscribe_inline`, or `src/shell/*`.
- Make a file edit at least every 10 turns.

**Running commands:**
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it.
- **`cargo build` does not compile tests.** Use `cargo test --no-run`.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` and no `sed -i`. Use the edit tools.
- **Never run `git stash`, `git checkout` or `git reset`.** To undo a
  broken file, run `git show HEAD:<path>`, write that content back with
  the whole-file write tool, and redo your edits.
- **Before you finish,** check that
  `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
  phase 06c's final value **plus 1**.
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside a `#[cfg(test)]` item.
- **A test killed by a timeout is a hang, not a slow test.**
- **Run every acceptance command on the final tree.**

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -rn 'reserve_ghost_slot(\|start_session_with_config(\|trigger_ghost_turn(' src --include=*.rs | grep -v '^src/daemon/ghost.rs:\|^src/daemon/ghost/spawn.rs:'`
      prints nothing.
- [ ] `grep -rln 'publish_ghost_event(' src --include=*.rs` prints exactly
      `src/webhook/process.rs` (the definition and its own tests) and
      `src/daemon/ghost/spawn.rs`.
- [ ] `grep -rn '\[Ghost Shell' src --include=*.rs | grep -v '^src/daemon/ghost/spawn.rs:\|^src/webhook/process.rs:\|^src/webhook/trigger.rs:\|^src/config/path_audit.rs:\|^src/daemon/server/catchup.rs:\|^src/daemon/executor/knowledge/ghost.rs:.*inject \[Ghost\|^src/daemon/executor/knowledge/ghost.rs:.*let prefix'`
      *(Amended at the bounce-1 takeover: bug-07-1's required test
      `tool_path_publishes_one_started_notice` matches on a `let prefix =
      "[Ghost Shell Started] …"` literal in its test module; that line is
      excluded.)*
      prints nothing. Every lifecycle title now lives in `spawn.rs`.
      The one exception is `knowledge/ghost.rs`'s tool-result text
      ("… and inject [Ghost Shell Completed] or …"), which stays.
- [ ] `sed -n '1,/#\[cfg(test)\]/p' src/webhook/process.rs | grep -c '\[Ghost Shell'`
      prints `0`. The webhook's production titles have moved too; its test
      module keeps its own.
- [ ] `each_paths_notices_keep_their_kind_name_and_text` passes. Paste the
      run.
- [ ] `grep -n 'cfg(test)' -A1 src/daemon/ghost.rs | grep -c 'start_session('`
      prints `1`.
- [ ] **Bounce 1 ([bug-07-1](bugs/bug-07-1.md)): the tool path publishes
      exactly one Started notice.** A new lib test,
      `tool_path_publishes_one_started_notice`, in
      `src/daemon/executor/knowledge/ghost.rs`'s tests, drives `spawn_ghost`
      to a `SpawnGhostSession` outcome in a test HOME. Seed it as
      `spawn_ghost_lets_a_host_override_replace_the_runbook_ssh_target`
      does. It then asserts that the notices journaled in that HOME
      (`event: "notice"` records; the `ghost_lifecycle` mirror is not a
      notice) hold exactly **one** title starting
      `[Ghost Shell Started] AI-requested ghost shell started for runbook:`,
      and that this title ends `(job_id: <the outcome's job_id>)`. Write it
      first and run it on the unfixed tree. It must fail there with two
      Started titles, one ending `(job_id: )`; paste that red run. Then
      `cargo test --lib tool_path_publishes_one_started_notice` prints
      `test result: ok. 1 passed`. It prints `0 passed` today, because the
      test does not exist yet. Paste that run as well.
- [ ] **Bounce 1: the preservation test exercises every hook.**
      `grep -c 'ChatSpawnNotices {' src/daemon/ghost/spawn.rs` prints `4`
      or more. It prints `2` today: those are the test's two existing calls,
      `completed` and `failed`. The test must add calls to `skipped` and
      `started`.
      The test asserts that those two calls leave the vector unchanged, and
      `each_paths_notices_keep_their_kind_name_and_text` still passes.
- [ ] **Lib count is phase 06c's final count + 2.**
      `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
      `3298` (06c: 3296). Paste both numbers.
- [ ] **Bounce 1: an evidence entry exists.** Your round must append an
      Update Log entry headed `### Update — <date> (bounce-1 evidence)`,
      below the existing entries and above nothing. It pastes, from runs
      you made in this round: the four gates, the red and green runs of
      `tool_path_publishes_one_started_notice`, the preservation test's
      pass, and the lib count. The check is
      `sed -n '/^### Update.*(bounce-1 evidence)/,/^### Update.*server-authored/p' <this doc> | grep -c 'test result: ok\. 3288 passed'`,
      which must print `1` or more. The server-authored `(complete)` block
      does not count.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above, plus the files you wrote down.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`**
      in production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A `panicked` line
      that ends in `... ok` is a test name, not a failure. If the only
      failure is `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the nested
   consumer compiles through `spawn::run_turn` and rule 5's test passes.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- `ghost/spawn.rs`, `SpawnNotices` and its six impls, and the new test
  (ledger A4b, PE decision 2026-11-30: split 07 / 07b).
- `start_session_with_config` becoming infallible, which removes the
  unreachable arms.
- `#[cfg(test)]` on `GhostManager::start_session`.

## Out of scope (phase 07b)

- Any notice that a path does not publish today: resume's events, the
  tool's Skipped, the nested Completed/Failed, and a runbook-load
  failure.
- The resume slot leak when a reply send fails.
- The `GhostSlot` drop counting as `Failed`.
- Changing any notice text, kind, name or bus.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 15:05 (progress)

All five paths are switched over and rule 5's test passes after every
switch. Notes written down per the closed-file-list requirement:

- **`CLAUDE.md` edits** stayed inside the authorized bullets: the
  "Concurrency cap" bullet (now names `spawn::reserve` /
  `spawn::start` / `spawn::run_turn` as each spawner's steps), a new
  "One spawner" bullet on the same conventions list, the "Scheduled
  ghost jobs" bullet (it named `GhostManager::start_session()` +
  `trigger_ghost_turn()` as the scheduled path, which no longer exist
  as call sites), and one new Key-files row for `spawn.rs`.
- **`docs/dev/NEXT.md`**: only the active-phase status word, `todo` →
  `in-progress`.
- **`src/daemon/ghost/spawn.rs` adaptation (not a blocker):** `start`
  takes the session arguments as a `StartArgs` struct rather than eight
  loose parameters — clippy's `too_many_arguments` (8/7) fails the
  `-D warnings` gate on the loose form, and the spec's "adjust the
  parameters if a path needs more" clause covers it. The struct is
  `pub(crate)` with `pub` fields, constructed at each call site.
- **`ToolNotices` / `ChatSpawnNotices` carry `bus: &Bus`** instead of
  hard-coding `crate::bus::global()` — the tool path publishes before
  the job id exists (an empty-job-id Started notice would contradict
  the Facts table), so the tool site publishes Started explicitly after
  deriving the job id, and the test needs a private bus (the global bus
  is a `OnceLock` with no reset, so capturing it would leak subscribers
  across tests). Production passes `crate::bus::global()` at both
  sites, so the published bus is unchanged.

The preservation test was re-run by exact name after each path
switchover; every run passed.

### Update — 2026-11-30 14:12 (started)

Work has begun on phase 07. Task breakdown:

1. **Rule 1 first:** change `start_session_with_config` to return
   `String` (infallible), run `cargo test --no-run`, and delete every
   unreachable `Err` arm the compiler names (incl. the scheduler's
   "could not start" Failed notice and its `mark_done`).
2. **Create `src/daemon/ghost/spawn.rs`:** `SpawnNotices` trait (four
   hooks, each defaulting to no-op), `reserve`, `start`
   (`StartedGhost`), `run_turn`, plus the six impls
   (`WebhookNotices`, `ScheduledNotices`, `ResumeNotices`,
   `ToolNotices`, `ChatSpawnNotices`, `NestedSpawnNotices`), each
   preserving its row's text/kind/name/bus from the Facts table.
3. **Rule 5's preservation test** `each_paths_notices_keep_their_kind_name_and_text`
   in `spawn.rs`'s tests, written immediately after the impls, expected
   titles copied from the drafting commit's `format!` strings; run it by
   exact name before any path is switched over.
4. **Switch paths one at a time** (each followed by `cargo test --no-run`
   and a re-run of the preservation test): resume; scheduler; webhook;
   tool + chat consumer; nested consumer.
5. **Rule 4:** `#[cfg(test)]` on `GhostManager::start_session` (test
   helper doc comment).
6. **CLAUDE.md:** new Key-files row for `spawn.rs` and the Ghost Shell
   conventions bullets that name `reserve_ghost_slot` /
   `start_session_with_config` — edit only those.
7. **This doc, milestone README row 07, `docs/dev/NEXT.md`.**
8. **Acceptance criteria + four gates** on the final tree, evidence
   captured in an end-to-end verification entry, commit.

First edit will be rule 1 (`start_session_with_config` returning
`String`), reading only that function first.

### Update — 2026-11-30 14:54 (complete, server-authored)

**Summary:** Phase 07 is complete and committed (`08c37299`). All five production spawn paths (webhook, scheduled, resume, the `spawn_ghost_shell` tool, and its chat + nested consumers) now go through `spawn::reserve` / `spawn::start` / `spawn::run_turn` in the new `src/daemon/ghost/spawn.rs`, each with its own `SpawnNotices` impl carrying exactly its row's notice kinds, names, texts and bus from the Facts table. `start_session_with_config` is now infallible (`String`), which removed every unreachable `Err` arm including the scheduler's "could not start" Failed notice; `GhostManager::start_session` is `#[cfg(test)]`; the webhook/scheduler/tool sites were also moved to `spawn::reserve` so no call to the three primitives remains outside `ghost.rs`/`spawn.rs`. End-to-end verification on the final tree: all acceptance greps pass (0 off-list primitive calls; `publish_ghost_event` only in `process.rs` definition/tests + `spawn.rs`; 0 off-list `[Ghost Shell` titles; 0 in webhook's production section), the preservation test passes by exact name, lib count is 3297 = 06c's 3296 + 1, and all four gates ran clean (`fmt --check`, `build` zero warnings, `clippy -D warnings`, `cargo test` 3287 lib tests + all suites, no failures).

**Notes for review:**
- **Adaptation 1:** `spawn::start` takes a `StartArgs` struct rather than eight loose parameters — clippy's `too_many_arguments` (8/7) fails the `-D warnings` gate on the loose form. The struct is `pub(crate)` with public fields; the spec's "adjust the parameters if a path needs more" clause covers this.
- **Adaptation 2:** `ToolNotices`/`ChatSpawnNotices` carry `bus: &Bus` (production passes `crate::bus::global()`) rather than hard-coding the global. Two reasons: the tool path must publish Started *after* the job id is derived (a zero-job-id Started would contradict the Facts table), and the preservation test needs a private bus — the global bus is a `OnceLock` with no reset, so capturing it would leak subscribers across tests.
- **Closed-file-list exceptions, written down per spec:** the scheduler bullet in CLAUDE.md's Ghost Shell conventions ("Scheduled ghost jobs") named `GhostManager::start_session()` + `trigger_ghost_turn()` as the scheduled path — those call sites no longer exist, so that bullet was updated alongside the two authorized bullets and the new Key-files row. `docs/dev/NEXT.md` got only the active-phase status word (`todo` → `in-progress`).
- **Prior-run residue handled:** the session resumed mid-phase with rule 1 already applied and compile errors in the four paths; those were repaired in place and the four sites converted to the spawner in order (resume → scheduler → webhook → tool → nested), with the preservation test re-run after each.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
nl_round_trip ... ok
test g4_briefing_injects_on_next_run ... ok
test g6_agent_config_roundtrip ... ok
test g4_briefing_read_and_clear ... ok
test g6_agent_namespace_field_persisted ... ok
test presence_attach_sends_ok_before_alert_state ... ok
test window_switch_does_not_corrupt_chat ... ignored
test session_index_persistence ... ok
test session_jsonl_round_trip ... ok
test presence_attach_sends_alert_state_when_alerts_are_active ... ok
test g5_mailbox_write_and_read ... ok
test webhook_alert_at_threshold_is_injected ... ok
test webhook_alert_below_threshold_discarded ... ok
test webhook_alert_below_threshold_is_not_injected ... ok
test webhook_alert_below_threshold_is_recorded_active ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_e2e_deterministic ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test daemon_boots_in_throwaway_root ... ok
test daemon_webhook_returns_200 ... ok
test default_server_unchanged ... ok
test daemon_installs_no_tmux_hooks ... ok
test an_empty_session_starts_no_tmux_server ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_start_replays_active_alerts ... ok
test notices_follow_streams_a_webhook_alert ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_chained_write ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
kill: (2515828): No such process
kill: (-2516507): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-8bd32caba60da064)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-689d3f60bb713f9e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f11e8c67dace52d2)
     Running tests/hygiene.rs (target/debug/deps/hygiene-e4c491d9b34c284f)
     Running tests/integration.rs (target/debug/deps/integration-4b8140497747dc3e)
     Running tests/isolation.rs (target/debug/deps/isolation-edbbbe1c5ec17f64)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-62448b67354428c3)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-aeb2d69deed5a09b)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +4 -2
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M43-architecture/README.md` — +1 -1
- `docs/dev/milestones/M43-architecture/phase-07-ghost-spawners.md` — +67 -1
- `src/daemon/executor/knowledge/ghost.rs` — +49 -50
- `src/daemon/ghost/spawn.rs` — +552 -0
- `src/daemon/ghost/turn_helpers.rs` — +7 -14
- `src/daemon/ghost.rs` — +14 -10
- `src/daemon/scheduled.rs` — +23 -76
- `src/daemon/server/handlers.rs` — +41 -43
- `src/daemon/stream/conversation_helpers.rs` — +8 -30
- `src/webhook/process.rs` — +29 -73

**Commit:** 08c3729998cbc14a20ff9d8e80755873a51e21fe

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-11-30 (bounced: bug-07-1)

- **Verdict:** bounced. See [bug-07-1](bugs/bug-07-1.md).
- **Major: the tool path publishes `[Ghost Shell Started]` twice.**
  `start_spawn_session` hands `spawn::start` a `ToolNotices` with an empty
  `job_id`. `start` calls `started` unconditionally, so a notice titled
  `… (job_id: )` goes out on the global bus before the real one. A
  reviewer probe confirmed this: one `spawn_ghost` journaled two Started
  notices. Every other path matches the drafting commit: notice kinds,
  names, texts and buses, log lines and `log_event` payloads, IPC replies,
  tool results, `mark_done` order, spawn vs await, config snapshots, the
  `task_message` assignment and slot drops.
- **Minor:** no executor evidence entry was written. The gates, the test
  runs and the lib counts were run (session `6b0d8442`, turns 169-227) but
  not pasted. Also, the preservation test skips `ChatSpawnNotices::skipped`
  and `::started`.
- **Reviewer gates (final tree `75dfc262`):** fmt `--check` exit 0;
  build exit 0; clippy `-D warnings` exit 0; `cargo test`: lib
  `ok. 3287 passed; 0 failed; 10 ignored`, every suite ok; lib `--list`
  3297. All the original acceptance greps pass.
- **Accepted deviations:** `StartArgs` (clippy `too_many_arguments`),
  `bus` fields on `ToolNotices` / `ChatSpawnNotices`, the "Scheduled
  ghost jobs" CLAUDE.md bullet, which was written down, and a new "One
  spawner" bullet, which is accurate.
- **Session audit:** no python/perl/awk/`sed -i` rewrites. No `git
  stash`/`checkout`/`reset`. The test's expected titles came from `git
  show cdb50cc3` (turns 60-61), not from pasted output.

### Update — 2026-11-30 (bounce-1 evidence)

**Architect takeover of bug-07-1.** The executor was not re-dispatched for
a fix this size; the architect made the round directly.

**The fix** (bug item 1):
- `spawn.rs` gains `SilentNotices`, an impl whose every hook is a no-op.
- `start_spawn_session` (`knowledge/ghost.rs`) now passes
  `&spawn::SilentNotices` to `spawn::start`, in place of the
  empty-job-id `ToolNotices`.
- It still publishes its one Started notice itself, after the
  `task_message` assignment and with the real job id, as at `cdb50cc3`.

**The tests:**
- **Bug items 1 and 3:**
  - new `tool_path_publishes_one_started_notice`, next to
    `spawn_ghost_lets_a_host_override_replace_the_runbook_ssh_target`;
  - `each_paths_notices_keep_their_kind_name_and_text` now calls
    `ChatSpawnNotices::skipped` and `::started`, and all four
    `SilentNotices` hooks, and asserts that the capture vector stays at 11.
- **Red, on the tree before the fix:**

  ```
  $ cargo test --lib tool_path_publishes_one_started_notice
  test daemon::executor::knowledge::ghost::ghost_host_tests::tool_path_publishes_one_started_notice ... FAILED
  assertion `left == right` failed: exactly one Started notice: ["[Ghost Shell Started] AI-requested ghost shell started for runbook: rb07-one (job_id: )", "[Ghost Shell Started] AI-requested ghost shell started for runbook: rb07-one (job_id: ghost-rb07-one-c310a7b9126349628957a612f3b052d8)"]
    left: 2
   right: 1
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3297 filtered out; finished in 0.05s
  ```

- **Green, after the fix:**

  ```
  $ cargo test --lib tool_path_publishes_one_started_notice
  test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3297 filtered out; finished in 0.05s
  $ cargo test --lib each_paths_notices_keep_their_kind_name_and_text
  test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3297 filtered out; finished in 0.09s
  ```

**Acceptance** (final tree):
- A1 prints nothing.
- A2 prints `src/webhook/process.rs` and `src/daemon/ghost/spawn.rs`.
- A3 prints nothing with the amendment above. Without it, it prints only
  the new test's `let prefix` line, `knowledge/ghost.rs:852`.
- The webhook's production `[Ghost Shell` count is `0`.
- `cfg(test)` → `start_session(` gives `1`.
- `grep -c 'ChatSpawnNotices {' src/daemon/ghost/spawn.rs` gives `4`.
- `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` gives
  **3298** (06c: 3296).

**Gates** (four separate calls, final tree):

```
$ cargo fmt --all -- --check
fmt rc=0
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 11.82s
build rc=0
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.13s
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3288 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.72s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.41s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Awaiting re-review.

### Review verdict — 2026-11-30

- **Verdict:** escalated
- **Bounces:** 1 ([bug-07-1](bugs/bug-07-1.md), major: the tool path
  published `[Ghost Shell Started]` twice, the first with an empty job id),
  closed by architect takeover (`2875acb6`).
- **Executor:** GLM-5.3-Flash. The bug-07-1 fix is by Claude (direct).
- **Scope deviations:** accepted at the first review: `StartArgs`, the `bus`
  fields on `ToolNotices` / `ChatSpawnNotices`, the "Scheduled ghost jobs"
  and "One spawner" CLAUDE.md bullets. This round adds `SilentNotices` in
  `spawn.rs` (the no-op impl the tool path hands `spawn::start`) and amends
  A3 to exclude the new test's `let prefix` literal, which sits in
  `knowledge/ghost.rs`'s `#[cfg(test)] mod ghost_host_tests` (line 852,
  module from 553); production titles still live only in `spawn.rs`.
- **Re-review (independent):**
  - **Fix:** `start_spawn_session` passes `&spawn::SilentNotices` to
    `spawn::start` and publishes one Started via `ToolNotices` on
    `crate::bus::global()`, after the `task_message` assignment, with the
    real job id; the title is `cdb50cc3`'s `format!` verbatim. Against
    `cdb50cc3` the function's only differences are the spawner call and
    the infallible start (rule 1); against `0b7a3095` only the notices
    argument changed.
  - **Red reproduced:** scratch worktree at `0b7a3095` with only the new
    test spliced in: `FAILED`, `left: 2 right: 1`, titles `… (job_id: )`
    and `… (job_id: ghost-rb07-one-ee21c0a8…)`. Green on HEAD:
    `ok. 1 passed`. Worktree removed.
  - **Test:** drives `spawn_ghost` to `SpawnGhostSession`, reads the
    journal through `bus::for_each_notice_between` (`notice_from_record`
    filters to `event: "notice"`), asserts `len == 1` (so an empty journal
    fails too) and the `(job_id: <outcome job_id>)` suffix. The
    preservation test's `last(&seen, n, …)` asserts `len == n`; the new
    ChatSpawn skipped/started and four `SilentNotices` calls hold it at 11.
  - **Criteria:** A1 empty; A2 `process.rs` + `spawn.rs`; A3 empty
    (unamended: only `knowledge/ghost.rs:852`); A4 `0`; A6 `1`;
    `ChatSpawnNotices {` `4`; evidence grep `1`; lib `--list` **3298**
    (06c 3296); closed file list holds; new `expect`/`panic!` are test-only.
  - **Gates:** fmt `--check` rc 0; build rc 0; clippy `-D warnings` rc 0;
    `cargo test`: lib `ok. 3288 passed; 0 failed; 10 ignored`, every suite
    ok.
- **Calibration:** a spawner hook that needs a value only the spawn
  produces (here the job id) cannot be reported through that spawn's own
  hook; a spec that moves such a notice behind a trait should name the
  silent-impl pattern and require an end-to-end count of the path's
  notices, not only per-impl text pins.
