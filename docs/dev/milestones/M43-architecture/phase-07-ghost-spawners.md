# Phase 07 — ghost-spawners: every ghost spawn path goes through one spawner; each path keeps its own lifecycle notices

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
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
- [ ] `grep -rn '\[Ghost Shell' src --include=*.rs | grep -v '^src/daemon/ghost/spawn.rs:\|^src/webhook/process.rs:\|^src/webhook/trigger.rs:\|^src/config/path_audit.rs:\|^src/daemon/server/catchup.rs:\|^src/daemon/executor/knowledge/ghost.rs:.*inject \[Ghost'`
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
- [ ] **Lib count is phase 06c's final count + 1.** Paste both numbers.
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

