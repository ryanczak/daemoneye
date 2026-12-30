# Phase 10c: The chat's factory tools

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-10b2
**Estimated diff:** ~1000 lines, a third tests
**Tags:** language=rust, kind=feature, size=m

## Goal

A person asks for software in the chat, and the chat agent sets the project up, starts the run and explains what it waits for. It never answers for the person (README behaviours 16 and 23).

## Behaviour

1. **`factory_status`** asks nothing. Without a project it lists every project with its run. With a project's name or a run's id it shows the newest five runs: the phases so far, and for a parked run the whole question and the command that the person answers with. A Ghost Shell may use it.
2. **`factory_setup`** does what `daemoneye factory new` and `add` do, through the same plan. The panel shows the plan. The directory is absolute or starts with `~/`, and is not inside `~/.daemoneye`. A project that is set up already is said to be so, with no question.
3. **`factory_start`** starts a run from a goal or for a milestone. The panel shows the goal or the milestone, each role's model and the cost cap. The models are tried after the yes, and a failed one starts nothing.
4. **What cannot be done is refused before the question,** a role with no usable model included.
5. **A gate of their own, `factory`,** asks for both by default. It takes no session grant, so each start is asked. With no person to answer, both are refused. Ghost Shells are refused both.
6. **No tool answers a park.** The tool descriptions, the status text and the base prompt say that only the person does, and not to use a shell for it.
7. **What the tools say is masked,** and its control characters are made visible: it can quote a repository or an agent.

The three are the deferred group `factory`.

## Scope

`src/daemon/executor/dispatch_factory.rs` and `src/ai/types/factory_call.rs` (new); the tool table, schema and dispatch in `src/ai/`; `src/config/approvals.rs`, `src/daemon/approval/gate.rs`; `src/daemon/executor/{mod,route}.rs`, `src/daemon/{stream,ghost/turn_helpers}.rs` (a tool call reaches the daemon's state); `src/daemon/factory/{mod,control}.rs`; `assets/prompts/base.md`, `README.md`, `CLAUDE.md`, the generated config reference.

## Spec

1. **Gate** — the `factory` approval gate.
2. **Tools** — the three definitions, their arguments and their group.
3. **Executor** — what each does, its refusals and its panel.
4. **Evidence** — gates, mutations, end to end.

## Acceptance criteria

- [x] The four gates pass.
- [x] Behaviours 1 to 5 and 7 have a test that fails without them; for 6, a test holds the group's tools to the three.
- [x] End to end with the built binary, a temporary home and a provider double: a chat request, both panels, a no, an unattended turn, a run that starts, and its question in `factory_status`.
- [x] bug-10c-1 to 5: `grep -rhoE 'fn (a_goal_cannot_forge_a_line_of_the_panel|a_directory_cannot_forge_a_line_of_the_panel|a_yes_holds_for_the_repository_that_was_shown|a_start_that_changed_since_the_question_is_refused|a_link_in_a_repository_shows_no_secret|a_pipe_in_a_repository_holds_nothing_up|an_executor_without_a_model_is_refused_without_a_question|the_panel_names_the_executors_own_model|with_nobody_to_ask_both_are_refused|a_project_shows_its_newest_five_runs_and_their_phases|refusals_and_panels_are_masked_and_escaped|the_look_for_a_milestone_fetches_nothing)\b' src tests | sort -u | wc -l` prints 12 (0 at the bounce), and all twelve pass.
- [x] The Update Log pastes the red runs that the bug files ask for.
- [x] The four gates pass again after the fixes.

## Out of scope

- `top`, the status bar and `daemoneye status` (10d).
- The rest of the factory's documentation (11).

## Update Log

### Update — 2026-12-30 (implemented by the architect; ready for review)

Commit: `cc221350`.

- **A tool call now reaches the daemon's state:** `SessionCtx.daemon`, set for a chat turn and a ghost's turn.
- **`Aim::of`** is the one place that says a run starts from a milestone or a goal and not both. The request handler uses it too.
- **The check for a milestone in the newest commit fetches nothing now** (`GIT_NO_LAZY_FETCH`): it runs before the person is asked, and a fetch would run what the repository's own configuration names.

**Gates** at `cc221350`: format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5658 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 573.10s`.

**Mutations** (each alone, then undone; lines cut at 240 characters):

```
ghost gate:
thread 'daemon::executor::dispatch_factory::tests::a_ghost_reads_and_changes_nothing' (2099779) panicked at src/daemon/executor/dispatch_factory_tests.rs:310:9:
The project shop is ready in /tmp/.tmprFypIw/shop. factory_start with a goal, or with a milestone that is committed there, starts a run.
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 1.19s

own dir:
thread 'daemon::executor::dispatch_factory::tests::what_cannot_be_done_is_refused_without_a_question' (2100397) panicked at src/daemon/executor/dispatch_factory_tests.rs:261:9:
Setup { directory: "~/.daemoneye/shop", new: true, name: None, preset: None }: The project shop is ready in /tmp/.tmpqVKWrg/.daemoneye/shop. factory_start with a goal, or with a milestone that is committed there, starts a run.
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 1.01s

relative:
thread 'daemon::executor::dispatch_factory::tests::what_cannot_be_done_is_refused_without_a_question' (2100965) panicked at src/daemon/executor/dispatch_factory_tests.rs:261:9:
Setup { directory: "shop", new: true, name: None, preset: None }: The project shop is ready in /home/matt/src/daemoneye/shop. factory_start with a goal, or with a milestone that is committed there, starts a run.
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 1.01s

known:
thread 'daemon::executor::dispatch_factory::tests::a_chat_goes_from_a_request_to_a_parked_run' (2101587) panicked at src/daemon/executor/dispatch_factory_tests.rs:111:10:
the call returns: client closed while the approval prompt was open
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.80s

mask:
thread 'daemon::executor::dispatch_factory::tests::a_chat_goes_from_a_request_to_a_parked_run' (2102111) panicked at src/daemon/executor/dispatch_factory_tests.rs:208:5:
the password is masked: run r20261230-033105-caea
  repository: /tmp/.tmpS2ZjAb/shop
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.83s

escape:
thread 'daemon::executor::dispatch_factory::tests::a_chat_goes_from_a_request_to_a_parked_run' (2102637) panicked at src/daemon/executor/dispatch_factory_tests.rs:212:5:
no raw escape: "run r20261230-033122-9859\n  repository: /tmp/.tmph7Kkha/shop\n  branch: factory/r20261230-033122-9859\n  parked (docs/dev/milestones/M1-sell-hats) · waits at the gate infra for 0s · goes on by itself in 1m · $1.50 · assists
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.87s

proven:
thread 'daemon::executor::dispatch_factory::tests::a_key_that_fails_starts_nothing' (2103183) panicked at src/daemon/executor/dispatch_factory_tests.rs:290:5:
The run r20261230-033214-5a92 has started. The chat is told when it stops for the user, so do not wait for it. factory_status shows how it stands.
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.90s

startable first:
thread 'daemon::executor::dispatch_factory::tests::what_cannot_be_done_is_refused_without_a_question' (2103737) panicked at src/daemon/executor/dispatch_factory_tests.rs:265:9:
Start { project: "/tmp/.tmpRaN7h8/app", milestone: Some("M9"), goal: None }: [ApprovalPromptFrame { id: "t-1", gate: "factory", tool: "factory_start", title: "Start factory run", where_label: Some("/tmp/.tmpRaN7h8/app"), lines: ["milestone:
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.85s

role model:
thread 'daemon::executor::dispatch_factory::tests::what_cannot_be_done_is_refused_without_a_question' (2104269) panicked at src/daemon/executor/dispatch_factory_tests.rs:275:5:
The run r20261230-033352-207c has started. The chat is told when it stops for the user, so do not wait for it. factory_status shows how it stands.
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.92s

cap:
thread 'daemon::executor::dispatch_factory::tests::a_chat_goes_from_a_request_to_a_parked_run' (2104814) panicked at src/daemon/executor/dispatch_factory_tests.rs:193:9:
no "$12.50": goal: Sell hats
planned as: docs/dev/milestones/M1-sell-hats
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.84s

grantable:
thread 'daemon::approval::gate::tests::every_gate_is_named_by_its_config_key' (2033086) panicked at src/daemon/approval/gate_tests.rs:73:5:
assertion `left == right` failed
  left: ["user_shell", "new_hosts", "sudo_file_edits", "sandbox_runs", "sandbox_changes", "fit", "skills", "kits", "config", "restart", "prompts"]
test result: FAILED. 194 passed; 1 failed; 0 ignored; 0 measured; 5475 filtered out; finished in 8.89s

status hint:
thread 'daemon::executor::dispatch_factory::tests::a_chat_goes_from_a_request_to_a_parked_run' (2105355) panicked at src/daemon/executor/dispatch_factory_tests.rs:205:9:
no "Approve M1?": run r20261230-033530-7c43
  repository: /tmp/.tmpq7uTOq/shop
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.86s

both aims:
thread 'daemon::executor::dispatch_factory::tests::what_cannot_be_done_is_refused_without_a_question' (2105910) panicked at src/daemon/executor/dispatch_factory_tests.rs:261:9:
Start { project: "/tmp/.tmpyv1D8T/app", milestone: Some("M1"), goal: Some("Sell") }: Error: the milestone has no README: /tmp/.tmpyv1D8T/app/M1/README.md
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 0.85s
```

### Update — 2026-12-30 (end-to-end verification)

The built binary with a temporary home, a provider double and a client that answers the panels.

- **Unattended:** `factory_setup is refused because the factory gate asks and nobody is there to answer`. No directory was made.
- **A no:** `factory_setup was denied by the user`, and no directory was made. The model's `factory_start` after it was refused with no question: `"shop" is neither a factory project nor an absolute path`.
- **A yes to both:** the second panel read

```
PANEL factory | Start factory run | <home>/shop | offer None
   goal: a page that says hello
   planned as: docs/dev/milestones/M1-a-page-that-says-hello
   architect: opus
   reviewer: openai
   executor: glm
   cost: no cap is set (factory.cost_cap_usd)
```

- **The run** started after three model probes, planned its milestone and stopped. `factory_status` for the project then gave the model

```
  parked (docs/dev/milestones/M1-a-page-that-says-hello) · waits at the gate boundary for 0s · $0.00 · assists 0
It asks:
approve the scope in docs/dev/milestones/M1-a-page-that-says-hello/README.md
read it: git -C <home>/shop show factory/<run>:docs/dev/milestones/M1-a-page-that-says-hello/README.md
Only the user can answer, with /factory answer shop approve|reject|stop [note]. Explain the question; do not answer it for them, in a shell or otherwise.
```

**Known limits**

- `daemoneye factory answer` in a shell answers a park. The `commands` gate asks for it, unless the person has YOLO on or `commands = "allow"`; then only the prompt keeps the model from it.
- YOLO and `factory = "allow"` let both tools go without a question, as they do for the other gates that are not floors.
- The chat is told when a run stops for the person, not when it finishes.

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-10c-1 to 4 (major), bug-10c-5 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates, each run once at `7239eb6a`, whose code is that of `cc221350` (lib `5658 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No file under the real `~/.daemoneye` changed during the run, and its `config.toml` is the same.
- **Mutations, in a scratch worktree, each alone:** nine that the log does not list. One made a named test fail (`factory_start` asked through the `commands` gate). Eight did not: bug-10c-5.
- **Trials, as tests in the scratch worktree:** a line break in a goal and in a directory (bug 1), a link moved while the question is open (bug 2), a link to a secret and a pipe as the repository's files (bug 3), an executor with no model (bug 4), a turn with no person (refused, right).
- **Read and found right:** a Ghost Shell is refused before anything is looked at; the gate takes no session grant; `factory_setup` carries out the plan it showed and looks at the place again; setup's git runs no hook, no fsmonitor and no fetch; a queued run, a run with no project and a park that ends by itself read right.
- **Not checked:** the end-to-end run of the log was read and not repeated.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. `factory_status` for a project that has no run yet answers `Error: the project shop has no run yet`. That is the state right after `factory_setup`, and no error.
  2. For a repository whose `factory.toml` is there and not committed, the setup panel says that it is kept and commits it, without its gates. A change to it while the question is open is committed too. The command line does the same.
  3. Some refusals give the model advice for the command line: `daemoneye factory add`, `--goal`, `--preset`. The tools' own words are `new`, `goal` and `preset`.
  4. An empty `goal` beside a milestone is refused as "not both", though an empty `milestone` beside a goal is taken as left out. Models do send empty strings for what they leave out.
- **Calibration:** none

### Update — 2026-12-30 (bug-10c-1 to 5 fixed, by takeover; ready for review again)

Commit: `22dabbbc`.

- **bug-10c-1:** the panel's own lines (milestone, models, cap) come first, each one line. The goal and a configuration's text follow with a bar (`  | `) before each line, and nothing else begins with one. A directory with a control character is refused, and every path, name and place is escaped to one line.
- **bug-10c-2:** after the yes, the start works on the repository that was shown, by its real path. The look is repeated after the models are tried, and anything that differs from the panel (repository, milestone, goal, a role's model, the cap) refuses the start and is named. `start_shown` compares once more under the lock.
- **bug-10c-3:** `util::read_inside` reads a regular file inside a directory, up to a cap, and never waits for a pipe. `load_factory_repo` and the import of `rexymcp.toml` use it; `read_checkout_file` is built on it. The look before the question runs off the runtime's threads and under the keepalive.
- **bug-10c-4:** `StepRunner::roles` says each role's model in this repository, or what is missing for it, with no call. A role with an error is refused with no question; the panel names the model of the repository's own `rexymcp.toml`.
- **bug-10c-5:** the four tests, with the absent repository in the second.
- **The verdict's notes:** 1 (a project with no run yet is no error), 2's first half (the panel shows a configuration that it commits) and 4 (an empty word is left out) are done. Note 3, and a change to an uncommitted configuration while the question is open, stay as they are.

**Gates** at `22dabbbc`: format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5671 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 588.75s`. The real `config.toml` is unchanged.

**Red runs** (each change alone, then undone; lines cut at 240 characters). The first six put the fault of bugs 1 to 4 back:

```
a_goal: goal lines unbarred:
thread 'daemon::executor::dispatch_factory::tests::a_goal_cannot_forge_a_line_of_the_panel' (3008415) panicked at src/daemon/executor/dispatch_factory_tests.rs:412:9:
["milestone: docs/dev/milestones/M1-sell-hats-planned-as-x, planned from the goal", "architect: m", "reviewer: m", "executor: glm", "cost: up to $12.50, then it asks", "goal:", "Sell hats", "planned as: x", "architect: haiku", "cost: up to 
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5682 filtered out; finished in 0.06s

a_yes_holds: started from the path again:
thread 'daemon::executor::dispatch_factory::tests::a_yes_holds_for_the_repository_that_was_shown' (3008741) panicked at src/daemon/executor/dispatch_factory_tests.rs:478:5:
assertion `left == right` failed: only where the person said yes
  left: ["/tmp/.tmpdIdHQK/bank"]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5682 filtered out; finished in 0.13s

a_link: startable config read plainly:
thread 'daemon::executor::dispatch_factory::tests::a_link_in_a_repository_shows_no_secret' (3009090) panicked at src/daemon/executor/dispatch_factory_tests.rs:538:9:
Setup { directory: "/tmp/.tmpDMja1y/ours", new: false, name: None, preset: None }: Error: TOML parse error at line 1, column 20
  |
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5682 filtered out; finished in 0.08s

a_pipe: config read plainly:
thread 'daemon::executor::dispatch_factory::tests::a_pipe_in_a_repository_holds_nothing_up' (3009431) panicked at src/daemon/executor/dispatch_factory_tests.rs:567:9:
Error: preset is required — name one of rust, go, python, typescript or custom
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5682 filtered out; finished in 5.06s

an_executor: role errors ignored:
thread 'daemon::executor::dispatch_factory::tests::an_executor_without_a_model_is_refused_without_a_question' (3009768) panicked at src/daemon/executor/dispatch_factory_tests.rs:583:5:
The run r20261230-050716-a9a4 has started. The chat is told when it stops for the user, so do not wait for it. factory_status shows how it stands.
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5682 filtered out; finished in 0.13s

without_the_executor: role errors ignored:
thread 'daemon::executor::dispatch_factory::tests::without_the_executor_on_the_path_there_is_no_question' (3010108) panicked at src/daemon/executor/dispatch_factory_tests.rs:610:5:
The run r20261230-050733-3702 has started. The chat is told when it stops for the user, so do not wait for it. factory_status shows how it stands.
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5682 filtered out; finished in 0.13s

refusals: only escape kept, no mask in error:
thread 'daemon::executor::dispatch_factory::tests::refusals_and_panels_are_masked_and_escaped' (3010462) panicked at src/daemon/executor/dispatch_factory_tests.rs:714:5:
"Error: TOML parse error at line 1, column 10\n  |\n1 | preset = \"\u{202e}rust\"\n  |          ^^^^^^^^^\nunknown variant `\u{202e}rust`, expected one of `rust`, `go`, `python`, `typescript`, `custom`\n"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5682 filtered out; finished in 0.06s

setup: kept text not shown:
thread 'factory::setup::tests::a_configuration_that_is_there_is_kept_and_must_load' (3010784) panicked at src/factory/setup_tests.rs:177:5:
it is committed too: repository: /tmp/.tmpfbLDrp/app
project: app
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5682 filtered out; finished in 0.19s

b1-dir-control:
thread 'daemon::executor::dispatch_factory::tests::a_directory_cannot_forge_a_line_of_the_panel' (2911369) panicked at src/daemon/executor/dispatch_factory_tests.rs:183:10:
the call returns: client closed while the approval prompt was open
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.71s

b1-paths-raw:
thread 'daemon::executor::dispatch_factory::tests::a_directory_cannot_forge_a_line_of_the_panel' (2912164) panicked at src/daemon/executor/dispatch_factory_tests.rs:451:9:
["repository: /tmp/.tmp7lDObk/shop", "project: other", "writes: nothing", "project: plain", ".daemoneye/factory.toml is there and is kept:", "  | preset = \"rust\"", "  | [docs]", "  | root = \"docs\\ncommits: nothing\"", "writes: docs\\nco
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.71s

b1-listed-raw:
thread 'daemon::executor::dispatch_factory::tests::a_directory_cannot_forge_a_line_of_the_panel' (2912950) panicked at src/daemon/executor/dispatch_factory_tests.rs:451:9:
["repository: /tmp/.tmpfuMMeD/shop\\nproject: other\\nwrites: nothing", "project: plain", ".daemoneye/factory.toml is there and is kept:", "  | preset = \"rust\"", "  | [docs]", "  | root = \"docs\\ncommits: nothing\"", "writes: docs", "com
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.75s

b2-look-at-word:
thread 'daemon::executor::dispatch_factory::tests::a_start_that_changed_since_the_question_is_refused' (2914532) panicked at src/daemon/executor/dispatch_factory_tests.rs:494:5:
The run r20261230-044207-86c8 has started. The chat is told when it stops for the user, so do not wait for it. factory_status shows how it stands.
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.77s

b3-import-plain-read:
thread 'daemon::executor::dispatch_factory::tests::a_link_in_a_repository_shows_no_secret' (2916142) panicked at src/daemon/executor/dispatch_factory_tests.rs:538:9:
Setup { directory: "/tmp/.tmphvBOa6/theirs", new: false, name: None, preset: None }: Error: rexymcp.toml is not valid TOML: TOML parse error at line 1, column 20
  |
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.75s

b4-own-model-unnamed:
thread 'daemon::executor::dispatch_factory::tests::the_panel_names_the_executors_own_model' (2917802) panicked at src/daemon/executor/dispatch_factory_tests.rs:598:5:
["milestone: milestones/M1", "architect: m", "reviewer: m", "executor: rexymcp.toml", "cost: no cap is set (factory.cost_cap_usd)"]
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.74s

b5-human:
thread 'daemon::executor::dispatch_factory::tests::with_nobody_to_ask_both_are_refused' (2918644) panicked at src/daemon/executor/dispatch_factory_tests.rs:628:9:
The project shop is ready in /tmp/.tmp09zIli/shop. factory_start with a goal, or with a milestone that is committed there, starts a run.
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.91s

b5-one-run:
thread 'daemon::executor::dispatch_factory::tests::a_project_shows_its_newest_five_runs_and_their_phases' (2919427) panicked at src/daemon/executor/dispatch_factory_tests.rs:684:5:
assertion `left == right` failed
  left: ["run r20260102-030407-ab12"]
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.74s

b5-no-older-line:
thread 'daemon::executor::dispatch_factory::tests::a_project_shows_its_newest_five_runs_and_their_phases' (2920216) panicked at src/daemon/executor/dispatch_factory_tests.rs:689:5:
run r20260102-030407-ab12
  repository: /tmp/.tmpNzAO40/app
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.72s

b5-no-phases:
thread 'daemon::executor::dispatch_factory::tests::a_project_shows_its_newest_five_runs_and_their_phases' (2921011) panicked at src/daemon/executor/dispatch_factory_tests.rs:685:5:
run r20260102-030407-ab12
  repository: /tmp/.tmp66sx3q/app
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.74s

b5-not-there:
thread 'daemon::executor::dispatch_factory::tests::a_project_shows_its_newest_five_runs_and_their_phases' (2921807) panicked at src/daemon/executor/dispatch_factory_tests.rs:693:5:
app — /tmp/.tmpjUnQ6z/app
  queued (milestones/M1) · 07-hats · $0.00 · assists 0
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.75s

b5-error-unmasked:
thread 'daemon::executor::dispatch_factory::tests::refusals_and_panels_are_masked_and_escaped' (2922600) panicked at src/daemon/executor/dispatch_factory_tests.rs:704:5:
Error: no factory run or project "postgres://bob:hunter2pw@db/x \u{202e}x" exists
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.56s

b5-panel-unmasked:
thread 'daemon::executor::dispatch_factory::tests::refusals_and_panels_are_masked_and_escaped' (2923350) panicked at src/daemon/executor/dispatch_factory_tests.rs:727:9:
/tmp/.tmpFs2YM2/AKIAIOSFODNN7EXAMPLE ‮x/app
test result: FAILED. 17 passed; 2 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.73s

b5-fetch:
thread 'daemon::executor::dispatch_factory::tests::the_look_for_a_milestone_fetches_nothing' (2924154) panicked at src/daemon/executor/dispatch_factory_tests.rs:765:5:
nothing was fetched
test result: FAILED. 18 passed; 1 failed; 0 ignored; 0 measured; 5664 filtered out; finished in 6.74s
```

**End to end**, with the setup of the first entry, the second panel now reads

```
PANEL factory | Start factory run | <home>/shop | offer None
   milestone: docs/dev/milestones/M1-a-page-that-says-hello, planned from the goal
   architect: opus
   reviewer: openai
   executor: glm
   cost: no cap is set (factory.cost_cap_usd)
   goal:
     | a page that says hello
```

### Review verdict — 2026-12-29 (second review)

- **Verdict:** escalated
- **Bounces:** 1 (bug-10c-1 to 5, fixed by the architect in `22dabbbc`)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `06330261`, whose code is that of `22dabbbc`, each run once (lib `5671 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No file under the real `~/.daemoneye` changed during the tests, and its `config.toml` is the same.
- **The first review's trials again, in a scratch worktree, all right now:**
  - The false lines of a goal stand behind the bar and after the true ones. A directory with a line break is refused with no panel.
  - Another executor model after the question, none any more, and the shown directory replaced by a link to another repository each start nothing. The first and the last name what it is now.
  - No secret comes out through a link as `factory.toml`, as `rexymcp.toml` or as the whole `.daemoneye` directory. A link to `/dev/zero` and a pipe as `rexymcp.toml` are refused at once.
- **Mutations, each alone:** 19.
  - The eight that no test noticed in the first review each make a named test fail now, at its own assertion.
  - Four more on the fixes do too: an executor with no model is asked about, a directory may break lines, the regular-file checks go, the yes is used on the typed path.
  - Of the last seven, three made a test fail: the second look never differs, `read_inside` lets a link out, the bar goes. Four did not: note 3.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. The bar is on the frame's line and not on the rows it wraps to. In a pane of known width a goal padded with spaces puts `cost: up to $1.00, then it asks` on a row of its own with no bar. It comes after the true lines, and every tool's panel wraps this way.
  2. The panel names the model of a repository's `rexymcp.toml` and not its `base_url`, which is where the code goes. A change of only the `base_url` while the question is open is not noticed, and the run starts. From reading: a change inside a `[models]` entry whose name stays is not noticed either.
  3. No test in the modules tried holds the comparison under the lock (`start_alone`), the cap of `read_inside`, a blank goal beside a milestone, or that the look runs off the runtime. From reading, the code is right in all four.
  4. A configuration that is not committed and changes while the setup's question is open is committed as it then is, though the panel now shows its text (tried: `rust` shown, `go` committed). The log names this.
  5. From reading, not tried: `setup`'s panel is masked line by line, so a secret of several lines in a configuration, such as a PEM key, is not masked in it.
  6. The `factory_start` row of `CLAUDE.md` still names `start_proven`; the tool uses `prove` and `start_shown` now.
  7. From reading: after the yes, `start_shown` makes the worktree on the runtime's thread, as the command line's start does.
- **Calibration:** none
