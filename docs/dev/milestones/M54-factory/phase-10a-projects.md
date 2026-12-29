# Phase 10a: Projects

**Milestone:** M54 Factory foundations
**Status:** review
**Depends on:** phase-09
**Estimated diff:** ~1000 lines, half tests
**Tags:** language=rust, kind=feature, size=l

Architect-written: it is wiring between the registry, the run control, IPC and two front ends (PE, 2026-12-28). The review is independent.

## Goal

A person works with a project by its name, and one view shows every project by what it needs. Behaviours 21 and 24 of the milestone.

## Behaviour

1. **The registry** is `var/factory/projects.json`: a name, the repository's real path and when it was added. A repository is in it once and a name is in it once.
2. **A name** is 1 to 40 characters of `a-z 0-9 . _ -` and starts with a letter or a digit. It is never a `/factory` subcommand's word nor the shape of a run id. The default comes from the directory's name, with a number after it when that is taken.
3. **A repository is registered** by `factory init` (`--name` chooses the name) and by its first run.
4. **Two processes can write the registry at once** and lose nothing. A registry that cannot be read is an error that names the file, and is never written over.
5. **Every factory command takes the project's name** where it took a path or a run id, which still work: `start`, `check`, `status`, `answer`, `stop`. For `answer` and `stop` the name means the project's unfinished run. A path that looks like a project's name is written `./name`.
6. **A milestone** can be its directory's name, or the name's part before the first `-` (`M2` for `M2-chat`) when only one has it.
7. **The overview**, the same in `/factory` and `daemoneye factory status`, has each registered project under one of four headings:
   - NEEDS YOU: a park that only a person ends, with its detail and how to answer;
   - WORKING: milestone, phase, step, how long the step has run, cost;
   - WAITING: queued for a slot, or a park that resumes itself, with when;
   - IDLE: no run, or how the last one ended. A repository that is gone says so.
8. **A run's summary** has the project, the step and when it began.
9. **A notice names the project** in place of the run id. The run id stays in the labels.
10. **Two starts at one instant** for a repository: one is refused.
11. **A start whose client has gone** before its models have answered starts nothing.

## Scope

- `src/factory/projects.rs` (new), `src/factory/state.rs` (two times in the fold)
- `src/daemon/factory/mod.rs`, `control.rs`, `notices.rs`; `src/daemon/server/factory.rs`, `mod.rs`
- `src/ipc.rs`, `src/ipc_types.rs`
- `src/cli/commands/factory.rs`, `factory_run.rs`, `factory_overview.rs` (new), `slash_factory.rs`; `src/slash_commands.rs`

## Spec

1. **The registry** — names, registration, the lock.
2. **The run control** — names for runs, milestones, the start's lock, a client that has gone.
3. **The overview** — the request, the groups, the render.
4. **The commands** — command line and chat.
5. **Evidence** — tests, mutations, the four gates.

## Acceptance criteria

- [ ] The four gates pass.
- [ ] Each behaviour above has a test that fails without it.
- [ ] End to end with the built binary, a temporary home and a provider double: init, start by name, overview, answer by name.

## Out of scope

- `factory new` and `factory add`, seeding docs, a run from a goal (10b); removing or renaming a project; `top` and the detail views (10d).

## Update Log

### Update — 2026-12-29 (implemented by the architect; ready for review)

Commits: `97dd0452`, `823f204a`, `bfb00873`.

- **`src/factory/projects.rs`** holds the registry. `register` reads, changes and replaces the file under a `flock` on `projects.lock`; `project_for` says what it would do, so `factory init` refuses a bad name before it writes anything.
- **`control.rs`** finds the run or the repository behind a word. A run's id wins over a project's name, and a name can never look like a run's id.
- **The overview** counts a project's unfinished run, else its newest. A repository with runs that is not registered, which can only be older than this phase, goes by its newest run's id.
- **`start`** holds a lock from its last check to its record. **`handle_factory`** drops the work when the client closes its side, so nothing starts for one who has gone.
- **Beside the plan:** the factory's IPC types moved to `src/ipc/factory.rs`, and the fold's step arm became a function, both for the hygiene caps. An answered stop no longer says "the run is running".

**Gates:** format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5621 passed; 0 failed; 12 ignored`.

**Mutations** (each alone, then undone; without the shared lock the second start goes on and fails in the test's own thread guard):

```
no lock between writers:
thread '<unnamed>' (3036495) panicked at src/factory/projects_tests.rs:91:60:
registered: "cannot write /tmp/.tmpaebaDJ/factory/projects.json: No such file or directory (os error 2)"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 4 passed; 1 failed; 0 ignored; 0 measured; 5627 filtered out; finished in 0.00s
error: test failed, to rerun pass `--lib`

a torn registry reads as empty:
thread 'factory::projects::tests::a_registry_that_cannot_be_read_is_not_written_over' (3036839) panicked at src/factory/projects_tests.rs:78:72:
torn: Project { name: "app", repo: "/tmp/.tmpBnyIsA/app", added: 2026-12-29T20:21:30.010462697Z }
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 4 passed; 1 failed; 0 ignored; 0 measured; 5627 filtered out; finished in 0.00s
error: test failed, to rerun pass `--lib`

the two starts share no lock:
thread '<unnamed>' (3037193) panicked at src/events.rs:31:5:
log_event("notice") from a test that does not hold the HOME lock: take crate::test_home() first, or the event lands in another test's HOME (M32 #11)
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 0.32s
error: test failed, to rerun pass `--lib`

a client that has gone still starts:
thread 'daemon::server::factory::tests::a_client_that_has_gone_starts_nothing' (3037535) panicked at src/daemon/server/factory_tests.rs:128:9:
assertion `left == right` failed: an answer for one who hears it
  left: true
test result: FAILED. 3 passed; 1 failed; 0 ignored; 0 measured; 5628 filtered out; finished in 0.43s
error: test failed, to rerun pass `--lib`

a start registers nothing:
thread 'daemon::factory::tests::a_start_registers_the_project_and_its_notices_name_it' (3037878) panicked at src/daemon/factory/mod_tests.rs:539:24:
index out of bounds: the len is 0 but the index is 0
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 0.09s
error: test failed, to rerun pass `--lib`

the newest run, finished or not:
thread 'daemon::factory::control::tests::the_overview_has_every_project_and_the_run_that_counts' (3038216) panicked at src/daemon/factory/control_tests.rs:627:5:
assertion `left == right` failed
  left: "r20261229-202438-cccc"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 0.05s
error: test failed, to rerun pass `--lib`

a name takes a finished run:
thread 'daemon::factory::control::tests::a_projects_name_stands_for_its_unfinished_run' (3038539) panicked at src/daemon/factory/control_tests.rs:591:74:
answered: "run r20261229-202516-aaaa has no open park"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 5630 filtered out; finished in 0.07s
error: test failed, to rerun pass `--lib`

any milestone that begins so:
thread 'daemon::factory::tests::a_milestone_goes_by_its_directory_or_its_number' (3038874) panicked at src/daemon/factory/mod_tests.rs:570:57:
M2: "the milestone \"M2\" can be any of docs/dev/milestones/M2-chat, docs/dev/milestones/M20-top"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 0.10s
error: test failed, to rerun pass `--lib`

self-resuming parks need a person:
thread 'cli::commands::factory_overview::tests::each_project_is_under_what_it_needs' (3039209) panicked at src/cli/commands/factory_overview_tests.rs:72:5:
assertion `left == right` failed
  left: "NEEDS YOU\n  limits  M2-chat  phase 3  quota 12m  $1.50\n    what \\x1b[31mhappened\n    answer: daemoneye factory answer limits approve|reject|stop [--note <text>]\n  app  M2-chat  phase 3  
test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 5629 filtered out; finished in 0.04s
error: test failed, to rerun pass `--lib`

notices keep the run id:
thread 'daemon::factory::tests::a_start_registers_the_project_and_its_notices_name_it' (3039526) panicked at src/daemon/factory/mod_tests.rs:544:9:
[Factory] r20261229-202656-455c started on milestones/M1
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 0.12s
error: test failed, to rerun pass `--lib`
```

**(end-to-end verification)** The built binary, a daemon in a temporary home and a provider double on loopback that answers without calling a tool:

```
$ daemoneye factory init . --name shop --yes
Registered the project shop
$ daemoneye factory start nope M1
Error: no project is called nope, and repo …/nope does not exist …
-- a start whose client is killed after 1 s, the models taking 4 s
$ daemoneye factory status
IDLE
  shop  no run yet
-- two starts at once
started r20261229-202946-2ef7
factory start refused: …/src/web already has an unfinished run: r20261229-202946-2ef7
$ daemoneye factory status
NEEDS YOU
  shop  M1-first  phase 1  blocker 0s  $0.00
    the step made two replies in a row without calling its result tool
    answer: daemoneye factory answer shop approve|reject|stop [--note <text>]
$ daemoneye factory answer shop stop
$ daemoneye factory status
IDLE
  shop  last run: M1-first, finished, $0.00
```

**Known limits:** a project cannot be renamed or removed; a repository that was moved gets a new name; a run ended by a person reads `finished` too; the chat takes no input while a start's models are tried.
