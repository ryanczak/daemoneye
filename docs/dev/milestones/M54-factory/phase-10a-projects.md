# Phase 10a: Projects

**Milestone:** M54 Factory foundations
**Status:** done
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

- [x] The four gates pass.
- [x] Each behaviour above has a test that fails without it.
- [x] End to end with the built binary, a temporary home and a provider double: init, start by name, overview, answer by name.
- [x] bug-10a-1 to 3: `grep -rhoE 'fn (a_milestones_number_ends_at_the_first_dash|a_refusal_shows_no_control_characters|factory_init_registers_the_project|a_name_reaches_only_its_own_projects_run|the_time_shown_is_the_newest_steps|a_projects_name_wins_over_a_directory)\b' src tests | sort -u | wc -l` prints 6 (0 at the bounce), and all six pass.
- [x] The Update Log pastes the red runs that the bug files ask for.
- [x] The four gates pass again after the fixes.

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

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-10a-1 (major), bug-10a-2 and -3 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `5588ff96`, each run once (lib `5621 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye` outside `var/`, there is no `var/factory` in it, and its `config.toml` is unchanged.
- **Mutations, in a scratch worktree, each alone:** 10 that the log does not list. Four made a named test fail: a park's time taken from the step, a repository that is gone shown as there, a relative path taken by the daemon, a queued run shown as idle. Six did not: four are bug-10a-3, two are note 1.
- **End to end, the built binary with a temporary home and a provider double on loopback:** `factory init --name status` is refused and writes nothing; two projects registered, one under a chosen name; a start whose client was killed after 0.7 s left no run; a second start for one repository was refused; the overview had one project under NEEDS YOU and one under WORKING; an answer and a stop by name each ended the right run; a torn `projects.json` was named in the refusal and not written over. No `sbx` call was made.
- **Read and found right:** the registry's read, change and replace are under one `flock`, and a symlinked repository is found by its real path; an answer, a stop and a status have no wait in them, so a client that goes away cannot leave one half done; the `starting` lock is taken by nothing that its holder waits for; a run's id finds its run without the registry; the new fields of `FactoryRunSummary` have defaults, and the new request and response are additions; the fold's step arm and the moved IPC types are the same as before.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds that bytes from a client which stays are not taken for its going, or that a milestone directory without a README does not count as a match.
  2. `start` says that each refusal writes nothing, but a start that fails after the registration (the worktree or the ledger cannot be made) leaves the project registered.
  3. `factory init` writes `factory.toml` before it registers. If the name is taken while the question is open, the command fails, and a second `init` is refused because the file is there. The first run then registers the project under its directory's name.
  4. A start holds the `starting` lock through `git worktree add`, on a thread of the async runtime, so a start in another repository waits for a slow one on such a thread too.
  5. Each notice reads the run's whole ledger to find the project. The first record would do.
  6. With a registry that cannot be read, `factory status <run id>` is refused too, and so are `start` and `check` with a plain path. `answer` and `stop` by a run's id still work.
  7. A milestone directory that is a link out of the repository is found by its number, as its path was taken before this phase.
- **Calibration:** none

### Update — 2026-12-29 (bug-10a-1 to 3 fixed by the architect; ready for review)

Commit: `f7bc1557`.

- **bug-10a-1:** `milestone_called` compares the word with the whole part before the first `-`.
- **bug-10a-2:** `handle_factory` masks and escapes each refusal, so the command line and the chat both get it clean. The directory names in the refusal are quoted too, since `escape_controls` keeps a line break.
- **bug-10a-3:** four tests, with no change of code.
- **Notes 1 and 2:** two more rules have a test, and `start`'s comment says what a late failure leaves. Notes 3 to 7 stay.

**Red before the fixes** (the tests on the code of `5588ff96`):

```
thread 'daemon::server::factory::tests::a_refusal_shows_no_control_characters' (3792852) panicked at src/daemon/server/factory_tests.rs:186:5:
"the milestone \"M3\" can be any of docs/dev/milestones/M3-\u{1b}[31mred\nfactory: all is well, docs/dev/milestones/M3-a"
thread 'daemon::factory::tests::a_milestones_number_ends_at_the_first_dash' (3792850) panicked at src/daemon/factory/mod_tests.rs:618:54:
no such milestone: Running(RunId("r20261229-212918-5cc3"))
test result: FAILED. 3 passed; 2 failed; 0 ignored; 0 measured; 5633 filtered out; finished in 0.47s
```

**Mutations** (each alone, then undone):

```
the name takes any project's unfinished run (bug 3.2):
thread 'daemon::factory::control::tests::a_name_reaches_only_its_own_projects_run' (3794397) panicked at src/daemon/factory/control_tests.rs:670:5:
park park-1 of run r20261229-213130-aaaa approved; the run is running
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5637 filtered out; finished in 0.01s
error: test failed, to rerun pass `--lib`

the first step's time is kept (bug 3.3):
thread 'factory::state::tests::the_time_shown_is_the_newest_steps' (3794721) panicked at src/factory/state_tests.rs:1636:5:
assertion `left == right` failed
  left: Some(2026-01-02T03:04:05Z)
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5637 filtered out; finished in 0.00s
error: test failed, to rerun pass `--lib`

bytes from the client count as its going (note 1):
thread 'daemon::server::factory::tests::a_client_that_only_says_more_still_gets_its_start' (3795030) panicked at src/daemon/server/factory_tests.rs:216:56:
one response: Error("EOF while parsing a value", line: 1, column: 0)
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5637 filtered out; finished in 0.02s
error: test failed, to rerun pass `--lib`

a milestone without a README counts (note 1):
thread 'daemon::factory::tests::a_milestones_number_ends_at_the_first_dash' (3795360) panicked at src/daemon/factory/mod_tests.rs:621:53:
the one with the number: "the milestone \"M2\" can be any of \"docs/dev/milestones/M2-chat-old\", \"docs/dev/milestones/M2-notes\""
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5637 filtered out; finished in 0.02s
error: test failed, to rerun pass `--lib`

a refusal is sent as it is:
thread 'daemon::server::factory::tests::a_refusal_shows_no_control_characters' (3795695) panicked at src/daemon/server/factory_tests.rs:195:5:
"TOML parse error at line 1, column 11\n  |\n1 | preset = \u{1b}[31mred\n  |           ^\nunexpected key or value, expected newline, `#`\n"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5637 filtered out; finished in 0.02s
error: test failed, to rerun pass `--lib`

init registers nothing (bug 3.1):
thread 'factory_init_registers_the_project' (3796239) panicked at tests/factory_cli.rs:113:55:
the registry: Os { code: 2, kind: NotFound, message: "No such file or directory" }
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.03s
error: test failed, to rerun pass `--test factory_cli`

a directory wins over the project (bug 3.4):
thread 'a_projects_name_wins_over_a_directory' (3796805) panicked at tests/factory_cli.rs:88:5:
{"FactoryStart":{"repo":"/tmp/.tmphX0za4/shop","milestone":"M1"}}

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.01s
error: test failed, to rerun pass `--test factory_cli`
```

**Gates:** format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5626 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 571.22s`.

### Review verdict — 2026-12-29 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-10a-1 major, -2 and -3 minor). The architect wrote the phase and fixed the bugs in `f7bc1557`. This second review filed none.
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `bb1d6e9d`, each run once (lib `5626 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye` outside `var/`, there is no `var/factory` in it, and its `config.toml` is unchanged.
- **End to end, the built binary with a temporary home and a provider double on loopback:** with `M2-chat-old` in the repository, `factory start api M2-chat` is refused and leaves no run, and `M2` starts on it. A refusal that names a directory with an ESC in its name shows it as `\u{1b}`. No `sbx` call was made.
- **Mutations, in a scratch worktree, each alone:** 8. The four of bug-10a-3 each make the test that the bug names fail. Of four on the changed lines, three make a test fail (the word as a plain prefix, the names not quoted, a refusal not escaped) and one does not: note 1.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds that a refusal is masked; without `mask_sensitive` in `handle_factory` the tests stay green.
  2. A refusal keeps its line breaks, so the text of a broken `factory.toml` can still take several lines on the terminal. The parser's message has several by itself.
  3. The refusal of a milestone word that nothing matches names only `<repo>/<word>/README.md`, not the milestones directory that was searched too.
  4. Notes 3 to 7 of the first review stand.
- **Calibration:** none
