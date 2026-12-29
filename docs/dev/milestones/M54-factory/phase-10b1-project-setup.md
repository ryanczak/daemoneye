# Phase 10b1: Project setup

**Milestone:** M54 Factory foundations
**Status:** in-progress (bounced: bug-10b1-1 to 4)
**Depends on:** phase-10a
**Estimated diff:** ~900 lines, half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

One command makes a new project, or makes an existing repository one, with everything a run needs in place and committed (README behaviours 1 and 22).

Phase 10b was split: 10b2 starts a run from a goal.

## Behaviour

1. **`daemoneye factory new <directory> [--name] [--preset] [--yes]`** takes a directory that is not there or is empty. It makes the git repository, `.daemoneye/factory.toml`, a `.gitignore` for the toolchain and the workflow docs, commits them, and registers the project. The preset is Rust unless `--preset` names another. `custom` has no gates of its own, so it is refused.
2. **`daemoneye factory add <repository>`**, with the same options, does this for a git repository. It makes no `.gitignore`. `factory init` is another name for it.
3. **Nothing that is there is overwritten.** A `factory.toml` that is there is kept, and must load; `--preset` is then refused. A file that is there, a link included, is not a missing one.
4. **The workflow docs** are `STANDARDS.md`, `WORKFLOW.md`, `NEXT.md` and `milestones/` under the docs root. The texts fit any toolchain and name the gates by `.daemoneye/factory.toml`. The phase doc layout in them is the one the executor reads its tasks from.
5. **What a run needs is committed,** since it works from the newest commit. Of the files above, each one that the newest commit does not have goes into one commit, on the branch that is checked out. Nothing else goes in, staged or not. The driver's rules for git hold: no hooks, no signing.
6. **One plan is shown first:** the place, the project's name, the `factory.toml` text or that it is kept, the files to be written, and those to be committed. Off a terminal it needs `--yes`. A refusal comes before anything is written: a bad or taken name, an unknown toolchain, a file that git ignores, a directory on the way that is a link.
7. **A setup that breaks off can be finished** with `factory add`: it writes what is missing and commits what is not committed. The error says so.
8. **A start refuses a milestone whose README is not in the newest commit,** and says to commit it.
9. **The hints name the two commands:** the empty overview, and a repository without a configuration.

## Scope

`src/factory/setup.rs` (the plan and its execution; 10c's tools use it too), `src/factory/projects.rs`, `assets/factory/`, `src/cli/commands/factory.rs`, `src/daemon/factory/mod.rs` (behaviour 8), the hints' texts.

## Spec

1. **Plan and execution** — `src/factory/setup.rs`, with the texts under `assets/factory/`.
2. **Commands** — `new` and `add` in place of `init`.
3. **Start** — the milestone must be committed.
4. **Evidence** — gates, mutations, end to end.

## Acceptance criteria

- [x] The four gates pass.
- [ ] Each behaviour above has a test that fails without it (not yet: bug-10b1-4).
- [x] End to end with the built binary and a temporary home: `new`, `add`, and a start in the new project that gets as far as the architect's step.
- [ ] bug-10b1-1 to 4: `grep -rhoE 'fn (a_new_project_that_git_ignores_is_refused_before_writing|a_repository_on_no_branch_or_in_a_merge_is_left_alone|the_advice_after_a_broken_off_setup_works|a_link_in_a_files_place_is_kept|a_milestone_that_is_only_staged_is_refused|a_preset_given_wins_over_the_toolchain_found|a_new_project_ignores_its_build_output)\b' src tests | sort -u | wc -l` prints 7 (0 at the bounce), and all seven pass.
- [ ] The Update Log pastes the red runs that the bug files ask for.
- [ ] The four gates pass again after the fixes.

## Out of scope

- Starting from a goal (10b2).
- Trying the gates in a throwaway sandbox at setup (README behaviour 1): the first run does that, and `trial_sandbox` is for jobs and runbooks.
- Setup from the chat (10c, as always-asked tools).
- An architecture doc: the architect and the person write it when there is a design.

## Update Log

### Update — 2026-12-29 (implemented by the architect; ready for review)

Commits: `a5249c4f`, `a019a471`.

- **`src/factory/setup.rs`** makes the plan (`plan_new`, `plan_add`) and carries it out (`carry_out`). It replaces `plan_init` and `commit_init` of the command line, so 10c's tools can use the same code.
- **The project is registered before the files are written.** A name that was taken while the person was asked so stops the setup before it writes one (note 3 of 10a's first review).
- **`factory add` finishes a broken-off `factory new`.** In a repository with no commit yet, a `.gitignore` that is there goes into the first one too.

**Gates:** format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5629 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 570.04s`.

**Mutations** (each alone, then undone; the first was green until `a_file_that_came_after_the_plan_is_kept` was added):

```
a kept file is written over:
thread 'factory::setup::tests::a_file_that_came_after_the_plan_is_kept' (4033396) panicked at src/factory/setup_tests.rs:284:50:
it is there: Project { name: "app", repo: "/tmp/.tmpditGZl/app", added: 2026-12-29T22:23:14.470370774Z }
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 9 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 1.33s
error: test failed, to rerun pass `--lib`

what is there counts as missing:
thread 'factory::setup::tests::a_setup_that_broke_off_is_finished_by_add' (4027880) panicked at src/factory/setup_tests.rs:244:36:
the rest: "cannot write /tmp/.tmpD3gLtI/shop/docs/dev/STANDARDS.md: File exists (os error 17)\nThe setup is not complete: `daemoneye factory add /tmp/.tmpD3gLtI/shop` does the rest"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 7 passed; 2 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 1.01s
error: test failed, to rerun pass `--lib`

everything staged goes in:
thread 'factory::setup::tests::an_existing_repository_gets_only_what_it_lacks' (4028499) panicked at src/factory/setup_tests.rs:145:5:
assertion `left == right` failed
  left: [".daemoneye/factory.toml", "docs/dev/NEXT.md", "docs/dev/WORKFLOW.md", "staged"]
test result: FAILED. 8 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 1.08s
error: test failed, to rerun pass `--lib`

only written files are committed:
thread 'factory::setup::tests::an_existing_repository_gets_only_what_it_lacks' (4029129) panicked at src/factory/setup_tests.rs:145:5:
assertion `left == right` failed
  left: [".daemoneye/factory.toml", "docs/dev/WORKFLOW.md"]
test result: FAILED. 7 passed; 2 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 0.96s
error: test failed, to rerun pass `--lib`

an ignored file is no refusal:
thread 'factory::setup::tests::a_repository_that_cannot_be_set_up_is_left_alone' (4029720) panicked at src/factory/setup_tests.rs:213:5:
git add failed: The following paths are ignored by one of your .gitignore files:
docs
test result: FAILED. 8 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 1.15s
error: test failed, to rerun pass `--lib`

a link on the way is followed:
thread 'factory::setup::tests::a_repository_that_cannot_be_set_up_is_left_alone' (4030358) panicked at src/factory/setup_tests.rs:220:5:
git add failed: fatal: pathspec 'docs/dev/STANDARDS.md' is beyond a symbolic link
The setup is not complete: `daemoneye factory add /tmp/.tmpGVeB7p/linked` does the rest
test result: FAILED. 8 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 1.28s
error: test failed, to rerun pass `--lib`

a full directory is taken:
thread 'factory::setup::tests::a_new_project_needs_an_empty_place_and_a_toolchain' (4031035) panicked at src/factory/setup_tests.rs:105:56:
empty: SetupPlan { repo: "/tmp/.tmpPmtbR1/empty", name: "tool", new: true, files: [(".daemoneye/factory.toml", "# .daemoneye/factory.toml — written by `daemoneye factory`.\n# What is left out has the 
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 8 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 1.18s
error: test failed, to rerun pass `--lib`

the directory is not looked at again:
thread 'factory::setup::tests::a_new_project_needs_an_empty_place_and_a_toolchain' (4031706) panicked at src/factory/setup_tests.rs:109:40:
filled since the plan: Project { name: "tool", repo: "/tmp/.tmpX28KuU/empty", added: 2026-12-29T22:21:07.022140349Z }
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 8 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 1.22s
error: test failed, to rerun pass `--lib`

a preset beside a kept file:
thread 'factory::setup::tests::a_configuration_that_is_there_is_kept_and_must_load' (4032378) panicked at src/factory/setup_tests.rs:172:58:
a preset: SetupPlan { repo: "/tmp/.tmp8dBfBW/app", name: "app", new: false, files: [("plans/STANDARDS.md", "# Engineering standards\n\nWhat every phase is held to, whoever writes it. The reviewer chec
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 8 passed; 1 failed; 0 ignored; 0 measured; 5631 filtered out; finished in 1.17s
error: test failed, to rerun pass `--lib`

a start takes a milestone in no commit:
thread 'daemon::factory::tests::a_milestone_in_no_commit_is_refused' (4033019) panicked at src/daemon/factory/mod_tests.rs:643:60:
no commit has it: Running(RunId("r20261229-222219-f615"))
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5639 filtered out; finished in 0.10s
error: test failed, to rerun pass `--lib`
```

**(end-to-end verification)** The built binary, a daemon in a temporary home and a provider double on loopback that answers without calling a tool; cut to the lines that matter:

```
$ daemoneye factory new shop
Error: nothing written: off a terminal, --yes is needed
$ daemoneye factory new shop --yes
writes: .daemoneye/factory.toml, .gitignore, docs/dev/STANDARDS.md, docs/dev/WORKFLOW.md, docs/dev/NEXT.md, docs/dev/milestones/.gitkeep
commits: .daemoneye/factory.toml, .gitignore, docs/dev/STANDARDS.md, docs/dev/WORKFLOW.md, docs/dev/NEXT.md, docs/dev/milestones/.gitkeep
The project shop is ready: `daemoneye factory start shop <milestone>` starts a run
$ daemoneye factory add api --yes
writes: .daemoneye/factory.toml, docs/dev/WORKFLOW.md, docs/dev/NEXT.md, docs/dev/milestones/.gitkeep
commits: .daemoneye/factory.toml, docs/dev/STANDARDS.md, docs/dev/WORKFLOW.md, docs/dev/NEXT.md, docs/dev/milestones/.gitkeep
$ daemoneye factory add api --yes
writes: nothing
commits: nothing
$ daemoneye factory start shop M1
factory start refused: docs/dev/milestones/M1-first/README.md is not in the newest commit, which is what a run works from: commit it first
$ daemoneye factory start shop M1
started r20261229-222332-b3e1
$ daemoneye factory status
NEEDS YOU
  shop  M1-first  phase 1  blocker 1s  $0.00
```

**Known limits:** a new Rust project has no `Cargo.toml`, so its first phase makes one, and that parks as a dependency change; a tracked file with changes is not committed, and the run sees its committed text; the commit goes on whatever branch is checked out; the gates are not tried at setup.

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-10b1-1 and -2 (major), bug-10b1-3 and -4 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `fab4c647`, each run once (lib `5629 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye` outside `var/`, there is no `var/factory` in it, and its `config.toml` is unchanged.
- **Mutations, in a scratch worktree, each alone:** 13 that the log does not list. Five made a named test fail: the chosen name dropped, a placeholder beside existing milestones, writing off a terminal without `--yes`, no `init` alias, registering after the files are written. Eight did not: four are bug-10b1-4, four are note 1.
- **End to end, the built binary with a temporary home:** `new` and `add` in a linked worktree, a submodule, a bare repository (refused), a repository inside another, paths with a space, a leading dash and an ESC (shown escaped), a detached HEAD, an open merge, a stopped rebase, a sparse checkout, a repository with a filter of its own, and a name taken at the prompt. No daemon was started, so the start in a new project rests on the log's transcript and the unit test. No `sbx` call was made.
- **Read and found right:** the person's staged and changed files stay out of the commit; hooks and signing are off; a file that comes after the plan is not written over; the registry is read before anything is made; the seeded phase doc's `## Spec` and `**Status:** todo` are what rexyMCP reads, and the seeded texts agree with the factory's prompts and name no toolchain.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds that the plan is escaped before it is printed, that the way to a file is looked at again when it is written, that paths are taken literally by git, or that a broken `rexymcp.toml` is refused.
  2. A tracked file that the person deleted counts as missing: `add` writes the seeded text in its place and does not commit it, since the newest commit has the old one. A deleted `factory.toml` comes back with a new project id.
  3. In a sparse checkout without `docs/`, `add` writes the files and then fails at `git add`, with git's own advice.
  4. The path in the advice after a failure is not quoted, so one with a space cannot be copied as it stands.
  5. A milestone below a committed link in the repository is refused as not in the newest commit, though it is: git does not follow the link.
  6. The seeded `WORKFLOW.md` does not say who changes a phase's `**Status:**` or its row in the README.
- **Calibration:** none
