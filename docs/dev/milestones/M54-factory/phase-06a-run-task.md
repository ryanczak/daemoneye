# Phase 06a: run-task

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 04, 05a
**Estimated diff:** ~600 lines, more than half tests
**Tags:** language=rust, kind=feature, size=l

## Goal

Make a factory run a background daemon task. A started run gets a worktree on its own branch and a ledger, and phase 04's `drive` runs it as a tokio task. When the run parks, finishes or fails, it says so on the notice bus.

These runs are restart-safe:
- a daemon restart resumes every run that is neither parked nor finished;
- a run past `[factory] max_concurrent_runs` waits its turn.

Factory notices get their own source, and a park reaches the chat by default (decision 9, behaviour 15). Factory notices never wake the chat.

No real role runner exists yet. The daemon's runner parks every step as `infra` with a plain message, so a started run parks at once. Phase 06b adds `daemoneye factory start|status|answer|stop`, and phases 07 and 08 add the real runners.

## Behaviour

### The notice source and routes

- **`Source::Factory`** serializes as `"factory"`. Add it wherever `Source` is matched exhaustively; the compiler names each site.
- **`default_routes`:** the `history` and `chat_notice` sinks each gain the filter `{ sources: [Factory], names: ["factory_park"] }`. No other factory notice reaches a sink by default. A `[[notifications.route]]` can still send one anywhere, through the existing mechanism.
- The `wake` sink is untouched. It reacts only to `Source::Background`, so a factory notice never wakes a chat.

### The notices (`src/daemon/factory/notices.rs`)

Pure builders, each a `Source::Factory` notice addressed to every session (`session: None`):

| Builder | Severity | Name | Notes |
|---|---|---|---|
| `park_notice(run, park, gate, detail)` | Warning | `factory_park` | `source_id` is the run, `fingerprint` is `<run>/<park>`. Title: `[Factory] <run> parked (<gate>): <detail's first line, cut to 120 chars>`. Labels: `run`, `park` and `gate`. |
| `started_notice(run, repo, milestone)` | Info | `factory_started` | |
| `finished_notice(run, reason)` | Info | `factory_finished` | |
| `error_notice(run, error)` | Error | `factory_error` | The error is masked and cut to 500 chars. |

### The run registry (`src/daemon/factory/mod.rs`)

**`FactoryRuns`** is a new `DaemonState` field, built inside `DaemonState::new` (no new constructor parameter). It holds:
- the **ledger root**: `factory_root()` in the daemon, a temp directory in tests;
- the **runner**, an `Arc<dyn StepRunner + Send + Sync>`. The daemon's is `UnavailableRunner`; tests inject their own;
- the **live runs**: a map from run id to its `Arc<DriveControl>` and `JoinHandle`.

**`start(state, repo: &Path, milestone: &str) -> Result<StartOutcome, String>`**, in this order. Each refusal writes nothing, and its message names what failed:
1. `load_factory_repo(repo)` succeeds. Its messages are joined. A missing file names `daemoneye factory init`, as 02d does.
2. `<repo>/<milestone>/README.md` exists. `milestone` is repo-relative and holds no `..` component.
3. No unfinished run already exists for this repo, live or not. Scan the ledgers' `run_started.repo` against the canonical repo path.
4. The base is `git -C <repo> rev-parse HEAD`.
5. Make the run id first, as `RunId::new(now, suffix)`, and the branch `factory/<run>`. Create the worktree at `run_worktree_path(workspace_root, repo, run)` through `create_run_worktree`. `workspace_root` is `config.factory.workspace_root_against(<home>)`.
6. Write the ledger with phase 04's `start_run_at`, using the same `now` and suffix so the id matches. If that fails, remove the worktree and return the error.
7. Publish `started_notice`.
8. If fewer than `max_concurrent_runs` runs are live, spawn the run's task and return `StartOutcome::Running(run)`. Otherwise return `StartOutcome::Queued(run)`, which starts later through `resume_eligible`.

**The run task:**
- It calls `drive(ledger, &limits, runner, &ctl)`, with `limits` taken from the running config (`[factory] max_assists`, `cost_cap_usd`) when the task starts.
- When `drive` returns, it publishes:
  - `Parked { park, gate }`: a `park_notice`, whose detail comes from the ledger's open park;
  - `Finished(reason)`: a `finished_notice`;
  - `Stopped`: nothing;
  - `Err(e)`: an `error_notice`.
- It then removes itself from the live map and calls `resume_eligible`.
- **Never publish while holding the registry lock.**

**`resume_eligible(state)`** scans the ledger root:
- A run is eligible when its ledger reads and folds, it is not finished, it has no open park, and it is not live. A directory whose ledger cannot be read or folded is skipped, and logged once at `warn`.
- Eligible runs start oldest first (run ids sort by time) until `max_concurrent_runs` runs are live.
- It is called at daemon startup, after the state is built, and after each run task ends.

**`stop_all()`** sets every live run's stop flag. The daemon's shutdown path calls it before the MCP shutdown. A step in flight is not awaited; the next startup reconciles it.

### The daemon's runner (`src/daemon/factory/runner.rs`)

`UnavailableRunner` implements `StepRunner`. Every `run` returns `OutcomeResult::Park { gate: Infra, detail: "no factory role runner is installed in this build yet" }` at no cost. `reconcile` keeps the default, `None`.

## Scope

**Scoping hints.** The closed file list is:
- `src/daemon/factory/mod.rs`, `notices.rs` and `runner.rs` (new), with sibling `_tests.rs` files;
- `src/daemon/mod.rs`: `pub mod factory;`;
- `src/daemon/state.rs`: the field;
- `src/daemon/startup.rs`: the `resume_eligible` call after the state is built, and `stop_all` on shutdown;
- `src/bus/notice.rs`: `Source::Factory`;
- `src/daemon/notice_sinks.rs`: the default routes;
- any file the compiler names for a non-exhaustive `match` on `Source`;
- this phase doc.

**File caps.**
- `src/daemon/startup.rs` and `src/daemon/state.rs` may be on `tests/hygiene_allowlist.txt`. An allowlisted file's count must never grow. If an edit would grow one, keep it within the count (move a helper out, or tighten a comment), and never raise the number.
- A new file stays under 800 production lines.

Make your first edit by turn 10, then work in this order:
1. `Source::Factory`, the default route, and `factory_parks_route_to_the_chat_by_default`;
2. `notices.rs`;
3. `runner.rs`;
4. `mod.rs`;
5. the state field and the startup wiring.

You have 1200 turns.

**Facts, so you need not look them up.**
- **Phase 04:**
  - `crate::factory::driver::{drive, DriveControl, DriveEnd, StepRunner, StepReport, start_run_at, RunFacts}`. `DriveControl::new(clock)` takes a clock and has `stop()`. `DriveEnd` is `Parked { park, gate }`, `Finished(FinishReason)` or `Stopped`.
  - `crate::factory::{RunId, ledger_path, read_ledger, factory_root, OutcomeResult, ParkGate, Limits}`, and `crate::factory::state::fold`.
  - `RunState.open_park` (with `park`, `gate` and `detail`), `RunState.finished`, and `RunState.facts` (`repo`, …).
- **Phase 05a:** `crate::factory::workspace::{run_worktree_path, create_run_worktree, remove_worktree}`.
- **Configuration:**
  - `crate::config::load_factory_repo(&Path) -> Result<RepoConfig, Vec<String>>`;
  - `config.factory` (`max_concurrent_runs: u32`, `max_assists: u32`, `cost_cap_usd: Option<f64>`, `workspace_root_against(&Path)`);
  - daemon code reads the config through `crate::config::current()`.
- **The bus:** `Notice::new(severity, source, name, title)` has builder methods (`.status(…)`, and others; read `src/bus/notice.rs`). The daemon's bus is `state.bus`. `Filter { min_severity, sources, names, statuses }`.
- **Tests:**
  - A test that publishes on the bus or logs an event holds `crate::test_home_guard()`, once per test and never twice.
  - Use `#[tokio::test]` with the default current-thread runtime, so spawned tasks run on the guarded thread. A multi-thread runtime panics in `log_event`.
  - Build the state with `DaemonState::new_for_test(config)`, then give its `FactoryRuns` a temp ledger root and a test runner, through a test-only setter or constructor.
  - The test repo is a temp dir:
    - `git init -q -b main` and one commit (`GIT_AUTHOR_*` and `GIT_COMMITTER_*` env vars);
    - a `.daemoneye/factory.toml` with `preset = "custom"` and four `true` gates;
    - `milestones/M1/README.md`;
    - the config's `[factory] workspace_root` set to another temp dir.
  - Wait for a task to end by polling the live map, at most 5 s in 20 ms steps. Never sleep longer.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.
- **`<home>`** is `std::env::var_os("HOME")` as a `PathBuf` (empty if unset). Tests set `[factory] workspace_root` to an absolute temp path, so the home is never used there.
- **The `Source` sites, all of them:**
  - `src/bus/notice.rs`: the enum, and `as_str`.
  - `src/cli/commands/notices.rs`: `SOURCE_NAMES`, and `parse_source`'s match.
  - There are no others; `cargo build` would name one. Do not search for more.
- **Layering:** `src/daemon/factory/` is in the daemon layer, which may use `crate::factory`, `crate::bus` and `crate::config`. Every edge points down; do not read `tests/layering*`.

## Spec

1. **Break down** the work: the source and routes, the notices, the runner, `FactoryRuns` (`start`, the task, `resume_eligible`, `stop_all`), the wiring, the tests.
2. **Implement** it. Tests have fixed names:
   - `factory_parks_route_to_the_chat_by_default`: under `default_routes`:
     - a `factory_park` notice matches a `history` filter and a `chat_notice` filter;
     - a `factory_finished` notice matches no sink;
     - a `Source::Factory` notice serializes `"source":"factory"`.
   - `a_park_notice_names_the_run_and_the_gate`: the title, severity, name, labels and fingerprint follow the table. A 500-character detail is cut to 120 in the title.
   - `a_started_run_parks_and_says_so`: `start` returns `Running`. After the task ends:
     - the ledger holds, in order, `run_started`, the `p01-draft-1` intent, a `park` outcome and `parked` with an `infra` gate;
     - the worktree exists, on `factory/<run>`;
     - a `factory_park` notice was published (a queued subscriber registered before `start`, or the journal).
   - `start_refuses_what_it_cannot_run`. Each of these is refused, and the ledger root stays empty:
     - a repo with no `factory.toml`, whose message names `daemoneye factory init`;
     - a milestone with no README;
     - a milestone containing `..`.
   - `a_second_run_on_the_same_repo_is_refused`: with a test runner whose `run` never returns, a second `start` on the same repo is refused.
   - `runs_past_the_cap_queue_and_start_when_a_slot_frees`: with `max_concurrent_runs = 1` and two repos:
     - the second `start` returns `Queued`;
     - once the first run's task ends (a runner that parks), the second run's ledger gains its first intent.
   - `an_unfinished_run_resumes_at_startup_and_a_parked_one_does_not`: three hand-written ledgers in the root:
     - an open intent, which `resume_eligible` drives, reconciling with no second intent and writing one outcome;
     - one with an open park, which stays untouched byte for byte;
     - one finished, which stays untouched.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the default `factory_park` route removed, which fails `factory_parks_route_to_the_chat_by_default`;
   - `resume_eligible` resuming a parked run, which fails `an_unfinished_run_resumes_at_startup_and_a_parked_one_does_not`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/daemon/factory/mod.rs && test -f src/daemon/factory/notices.rs && test -f src/daemon/factory/runner.rs` succeeds.
- [ ] `grep -rhoE 'fn (factory_parks_route_to_the_chat_by_default|a_park_notice_names_the_run_and_the_gate|a_started_run_parks_and_says_so|start_refuses_what_it_cannot_run|a_second_run_on_the_same_repo_is_refused|runs_past_the_cap_queue_and_start_when_a_slot_frees|an_unfinished_run_resumes_at_startup_and_a_parked_one_does_not)\b' src | sort -u | wc -l` prints 7.
- [ ] `grep -c 'Factory' src/bus/notice.rs` prints at least 2.
- [ ] `git diff --stat` shows no `tests/hygiene_allowlist.txt` change that raises a number.
- [ ] All four gates pass.

## Out of scope

- `daemoneye factory start|status|answer|stop`, the IPC requests, and `/factory` (phase 06b).
- The self-resuming quota and infra parks (phase 06b).
- Real runners (phases 07 and 08).
- `top` (phase 10).

## Update Log

<!-- entries appended below this line -->

### Notes for executor — re-dispatch 1 (2026-12-27)

The first run stopped at turn 100 with `NoProgressStall`: 100 read-only calls and no edit. It went looking for where `<home>` comes from and for every `Source` match. Facts now answers both. On this run:

1. **Make your first edit by turn 5, before reading anything other than `src/bus/notice.rs`:**
   - add `Factory` to `Source`, and `Source::Factory => "factory"` in `as_str`;
   - in `src/cli/commands/notices.rs`, add `"factory"` to `SOURCE_NAMES` and a `"factory" => Source::Factory` arm to `parse_source`;
   - run `cargo build`.
2. Then follow the edit order in Scope. Read only the file you are about to edit, plus the symbols Facts names. Do not read other phase docs, `docs/architecture.md` or the allowlists.
3. Build after each file. A compiler error is the cheapest way to learn a signature.

### Executor runs — 2026-12-27

- **Run 1:** `hard_fail` (`NoProgressStall`) at turn 100, with 100 read-only calls and no edit. It was hunting for where `<home>` comes from and for every `Source` match; Facts now answers both.
- **Run 2** (re-dispatch with a first edit fixed by turn 5): `hard_fail` (`VerifierFailurePersistent`) at turn 142. By then it had written the `Source` sites, the default route and its test, `notices.rs` and its tests, `runner.rs`, the state field, and a `mod.rs` that stayed stuck on four borrow errors (E0521, E0382). The core problem was that `spawn` took `&DaemonState` where the task needs an owned `Arc`.

### Takeover — 2026-12-27

The architect took the phase over from run 2's tree (commit 11192bd1).

`src/daemon/factory/mod.rs` was rewritten:
- `start`, `resume_eligible` and the spawn are free functions over `&Arc<DaemonState>`.
- One `scan` reads every ledger. A missing root holds no runs, and an unreadable or unfoldable ledger is skipped with a `warn`.
- The live lock is held across `tokio::spawn` and the insert, so a fast task cannot remove its entry before the entry exists.
- A notice is published only after the task's entry is removed, never under the lock.
- `git rev-parse` runs bounded, with `GIT_TERMINAL_PROMPT=0`.
- An absolute milestone path is refused, as well as `..`.
- **A parked run counts as unfinished** for the one-run-per-repo rule (run 2 skipped parked runs). Only a finished run frees the repo.
- `stop_all` is a method; startup calls `resume_eligible` after the MCP reconcile and `stop_all` before the MCP shutdown.

Smaller fixes:
- `notices.rs` masks before it cuts, so a cut cannot split a secret past the masker. The unused `park_from_outcome` is dropped.
- `runner.rs` loses a reference to a missing test file.
- The driver re-export run 2 added to `src/factory/mod.rs` is dropped.
- The status handler test's `DaemonState` literal gains `factory`.
- `assets/memory/knowledge/config-reference.md` is re-blessed: `notifications.route[].sources` now lists `factory`.

`src/daemon/factory/mod_tests.rs` holds the five registry tests. They use a parking runner (each call counted) and a hanging runner, `crate::test_home()` (the bus journals each notice), an inline bus subscriber, and a 5 s / 20 ms poll on the live map.

Mutations, each restored afterwards:

```
the factory_park filter removed from the history defaults:
  factory_parks_route_to_the_chat_by_default                        test result: FAILED. 0 passed; 1 failed
  restored                                                           test result: ok. 1 passed; 0 failed
resume_eligible resumes a parked run (the open_park check removed):
  an_unfinished_run_resumes_at_startup_and_a_parked_one_does_not    test result: FAILED. 0 passed; 1 failed
  restored                                                           test result: ok. 1 passed; 0 failed
```

Gates:
- `cargo fmt --all -- --check`: clean.
- `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo test`: 17 suites ok, lib `test result: ok. 5226 passed; 0 failed; 10 ignored`.

Acceptance (all pass):
- The three files exist.
- The test-name grep prints 7.
- `grep -c Factory src/bus/notice.rs` prints 2.
- `tests/` is unchanged.
- Leak check: `find ~/.daemoneye -newer m54-06a.marker -not -path '*/var/*'` printed nothing. No `~/.daemoneye/var/factory` exists, and no `factory/*` branch is in the real repo.

### Review verdict — 2026-12-27

- **Verdict:** escalated
- **Bounces:** none; two executor runs (a read stall, then borrow errors), then a takeover
- **Executor:** GLM-5.3-Flash (runs 1 and 2); Claude Code (direct) for the registry and its tests
- **Scope deviations:** none
- **Calibration:**
  - A spec that sends a value through the daemon state into a spawned task must say the state is an `Arc<DaemonState>` and that the task takes a clone. GLM cannot get out of E0521 by patching.
  - Every `<placeholder>` in a phase doc needs its source named. An unnamed `<home>` cost run 1 its whole budget.
