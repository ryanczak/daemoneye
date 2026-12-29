# Phase 09: Keys proven before a run

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-05b4
**Estimated diff:** ~700 lines, half tests
**Tags:** language=rust, kind=feature, size=m

Architect-written: it is wiring between the start of a run, IPC, the command line and doctor (PE, 2026-12-28). The review is independent.

## Goal

A run with a bad key, a model that does not exist or an executor that cannot be reached is refused before it starts, with the role and the provider's own words. The same check runs on demand.

## Behaviour

1. **What is proven.** For the architect, the reviewer and the executor: the role's model resolves to a `[models]` entry with a key, and one small call with a tool definition ends well. The call goes through the same client as the role's steps.
2. **The executor** also needs `rexymcp` on the daemon's PATH. Without `[factory.roles] executor_model`, the endpoint and model of the repository's `rexymcp.toml` are tried. The person's `OPENAI_API_KEY` is never sent there.
3. **Start.** `factory start` (command line and chat) checks the repository and the milestone first, then the roles, all at once. One that fails refuses the start and nothing is written. A run that resumes is not checked again.
4. **On demand.** `daemoneye factory check [repo]` and `/factory check [repo]` show one line per role. The command exits with 1 when one fails.
5. **A call has 120 seconds.** Past the daily spend cap no call is made, and that is the reason given. Each call that ends well has its cost record.
6. **Doctor's `factory` row** looks at what is there, with no call: OK with the roles' models, WARN naming what is missing when `[factory]` is configured, OK `not set up` when it is not. Never a FAIL.
7. An error text is masked: a provider can quote the key.

## Scope

- `src/daemon/factory/role_runner/probe.rs` (new), `role_runner.rs`, `role_runner/dispatch.rs`, `mod.rs`; `src/factory/driver.rs` (a default method of `StepRunner`)
- `src/ipc.rs`, `src/ipc_types.rs`, `src/daemon/server/`
- `src/cli/commands/factory.rs`, `factory_run.rs`, `slash_factory.rs`; `src/slash_commands.rs`
- `src/cli/doctor.rs`, `doctor_factory.rs` (new), `doctor_glyphs.rs` (new: a move that keeps `doctor.rs` within its cap)

## Spec

1. **The probes** — each role's model, and the call.
2. **The start** — refused when one fails.
3. **On demand** — the request, the command, the slash command.
4. **Doctor** — the row.
5. **Evidence** — tests, mutations, the four gates.

## Acceptance criteria

- [x] The four gates pass.
- [x] A start with a role that fails writes no ledger and no worktree, and names the role.
- [x] Mutations, each red: a failed probe does not refuse the start; a stream that breaks off counts as proven; an error text is not masked; the person's OpenAI key goes to a `rexymcp.toml` endpoint; the call has no time limit; doctor's row fails instead of warns.
- [x] No test calls a real provider.
- [x] bug-09-1 to 3: `grep -rhoE 'fn (a_rexymcp_toml_that_is_no_plain_file_is_refused|an_executor_without_a_key_is_named|a_start_request_with_a_bad_key_starts_nothing|each_role_is_tried_with_its_own_model)\b' src | sort -u | wc -l` prints 4 (0 at the bounce), and all four pass.
- [x] The Update Log pastes the red runs that the bug files ask for.
- [x] The four gates pass again after the fixes.

## Out of scope

- A check of the gates or of the sandbox; projects by name (10a).

## Update Log

### Update — 2026-12-29 (implemented by the architect; ready for review)

Commits: `265c2c26`, `6825eb22`, `9fd67a41`.

- **The call** is the role's own path: the same client, one tool definition and no other tool, nothing kept of the answer. A stream that breaks off or ends in an error is a failure.
- **What stands for the executor's model.** `[factory.roles] executor_model`, else the repository's `rexymcp.toml`. That one is tried as a local provider's, so that a missing key is never the person's `OPENAI_API_KEY`.
- **An error text** loses the key itself, then goes through the mask.
- **`doctor.rs`** gave its glyph row to `doctor_glyphs.rs`, and its allowlist line is gone.

**Gates:** format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5598 passed; 0 failed; 12 ignored`. The first full run had two failures in the help table (the `/factory` summary was too wide), fixed in `9fd67a41`. The masking test at first used a sample that the mask does not know; its mutation stayed green, and `6825eb22` corrects it.

**Mutations** (each alone, then undone):

```
failed probe does not refuse:
thread 'daemon::factory::tests::a_start_needs_every_roles_model' (2272056) panicked at src/daemon/factory/mod_tests.rs:259:27:
a bad key: Running(RunId("r20261229-182518-7c2b"))
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.09s
error: test failed, to rerun pass `--lib`

cheap refusals first:
thread 'daemon::factory::tests::a_start_needs_every_roles_model' (2272387) panicked at src/daemon/factory/mod_tests.rs:255:5:
assertion failed: refused.expect_err("no README").contains("README")
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.02s
error: test failed, to rerun pass `--lib`

a broken-off stream is proven:
thread 'daemon::factory::role_runner::tests::keys::a_call_that_does_not_end_well_is_a_failure' (2272721) panicked at src/daemon/factory/role_runner/probe_tests.rs:98:13:
BreaksOff: 
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.13s
error: test failed, to rerun pass `--lib`

an error event is ignored:
thread 'daemon::factory::role_runner::tests::keys::a_call_that_does_not_end_well_is_a_failure' (2273074) panicked at src/daemon/factory/role_runner/probe_tests.rs:98:13:
EndsInError: the answer broke off before its end
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.16s
error: test failed, to rerun pass `--lib`

error not masked:
thread 'daemon::factory::role_runner::tests::keys::an_error_does_not_show_the_key' (2276271) panicked at src/daemon/factory/role_runner/probe_tests.rs:118:5:
bad key <SECRET>, and sk-ant-api03-aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3aB3
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.09s
error: test failed, to rerun pass `--lib`

the literal key is kept:
thread 'daemon::factory::role_runner::tests::keys::an_error_does_not_show_the_key' (2273782) panicked at src/daemon/factory/role_runner/probe_tests.rs:115:5:
bad key plain-word-key, and sk-ant-REDACTED
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.08s
error: test failed, to rerun pass `--lib`

own model as openai:
thread 'daemon::factory::role_runner::tests::keys::the_repositorys_own_executor_is_tried_and_gets_no_other_key' (2274113) panicked at src/daemon/factory/role_runner/probe_tests.rs:184:5:
assertion `left == right` failed: a missing key is never the person's OpenAI key
  left: [("http://localhost:7/v1", ""), ("http://localhost:7/v1", "theirs")]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.09s
error: test failed, to rerun pass `--lib`

no time limit:
thread 'daemon::factory::role_runner::tests::keys::a_call_that_does_not_end_well_is_a_failure' (2274460) panicked at src/daemon/factory/role_runner/probe_tests.rs:95:27:
a call has a limit: Elapsed(())
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.20s
error: test failed, to rerun pass `--lib`

no cap:
thread 'daemon::factory::role_runner::tests::keys::past_the_spend_cap_no_model_is_called' (2274847) panicked at src/daemon/factory/role_runner/probe_tests.rs:147:5:
[None, None, None]
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.09s
error: test failed, to rerun pass `--lib`

no cost record:
thread 'daemon::factory::role_runner::tests::keys::each_role_is_tried_once_with_a_tool_and_its_cost_counts' (2275178) panicked at src/daemon/factory/role_runner/probe_tests.rs:80:5:
one dollar a call: 0
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5609 filtered out; finished in 0.09s
error: test failed, to rerun pass `--lib`

doctor row level:
thread 'cli::doctor::doctor_factory::tests::doctor_factory_names_the_models_or_what_is_missing' (2276982) panicked at src/cli/doctor_factory.rs:75:9:
assertion `left == right` failed
  left: (Ok, "")
 right: (Warn, "reviewer: it has no API key")
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 5608 filtered out; finished in 0.00s
error: test failed, to rerun pass `--lib`

doctor warns without a factory:
thread 'cli::doctor::doctor_factory::tests::doctor_factory_leaves_those_without_a_factory_alone' (2275549) panicked at src/cli/doctor_factory.rs:86:13:
assertion `left == right` failed
  left: (Warn, "reviewer: no key")
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 5608 filtered out; finished in 0.00s
error: test failed, to rerun pass `--lib`

doctor fails:
thread 'cli::doctor::tests::doctor_passes_on_a_host_without_tmux' (2276659) panicked at src/cli/doctor.rs:850:9:
no check may fail on a healthy tmux-less host: [Check { name: "config", level: Ok, detail: "loaded", fix: None }, Check { name: "api key", level: Ok, detail: "set (anthropic)", fix: None }, Check { na
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

test result: FAILED. 59 passed; 5 failed; 0 ignored; 0 measured; 5546 filtered out; finished in 0.30s
error: test failed, to rerun pass `--lib`
```

**(end-to-end verification)** The built binary, a daemon in a temporary home and a provider double on loopback that refuses the reviewer's model with a 401 quoting the key:

```
$ factory check
ok    architect  opus
FAIL  reviewer   openai: API error 401 Unauthorized: {"error": {"message": "Incorrect API key provided: Bearer <SECRET>", "code": "invalid_api_key"}}
ok    executor   glm
exit 1
$ factory start . docs/dev/milestones/M1
factory start refused: a role's model cannot be used, so no run was started: reviewer (openai): API error 401 Unauthorized: {"error": {"message": "Incorrect API key provided: Bearer <SECRET>", "code": "invalid_api_key"}}
exit 1
$ factory status
no factory runs
(the model corrected, daemoneye reload)
$ factory check
ok    architect  opus
ok    reviewer   openai
ok    executor   glm
exit 0
$ doctor
OK   factory: architect opus, reviewer openai, executor glm
```

Each call had the one tool `submit_phase_doc`, and the key was in no log.

**Known limits:** two roles with one model make two calls; the executor is tried from the daemon host, also when it will run in a sandbox; `REXYMCP_*` variables are not considered; a key only in the daemon's environment looks missing to doctor.

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-09-1 and -2 (major), -3 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `94850ad1`, each run once (lib `5598 passed; 0 failed; 12 ignored`, every other binary ok, hygiene and layering too, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye` outside `var/`, and its `config.toml` is unchanged.
- **Mutations, in a scratch worktree:** 11 that the log does not list. Eight at once changed no result: bug-09-3. Of three more at once, the key check of `agent_model` left out and the repository's model put before the configured one made tests fail; `roles_present` without its look at `rexymcp` did not show a failure of its own.
- **End to end, the built binary with a temporary home and a provider double on loopback:** `factory check` exits with 1 when a role fails and with 0 when none does; a repository's own model with no key got `Bearer local` while the daemon had an `OPENAI_API_KEY`; no key was in the daemon's log or in a file of its home other than `config.toml`.
- **Read and found right:** a failed probe returns before anything is written; a call that is cut off at 120 s is dropped with its client; an error loses the key and is masked before it is in a frame, and `rexymcp.toml`'s text is in no error; an executor model of a provider that rexyMCP cannot speak to is refused when the configuration loads; doctor's row makes no call and has no FAIL; the glyph row moved without a change, and the `DoctorInputs` fields now taken from the default have the same values.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. A `factory start` whose client is ended during the check still starts the run once the check is done (tried: the client was killed after 2 s, the run was there after 9 s). Before this phase the wait was too short to matter; now it can be 120 s.
  2. The chat waits for the check's whole time and takes no input.
  3. A reload during the check: the roles are proven with the old configuration and the run starts with the new one. Each step takes the configuration of its own time anyway.
  4. Two starts for one repository at the same instant both start. This is older than the phase: at `1d2a148b` it happened in four tries of four. `startable` and the ledger's first record are not under one lock.
  5. A daemon that ends during the check makes the command say "daemon not running — start it", since every connection error reads so.
  6. A key shorter than 8 characters is not taken out of an error text.
  7. `README.md` and `CLAUDE.md` list doctor's rows without `factory`.
- **Calibration:** none

### Update — 2026-12-29 (bugs 1 to 3 fixed by the architect; ready for review)

Commit `daa1f853`.

- **Bug 1:** `rexymcp.toml` is read with `read_checkout_file`, on a blocking thread: a regular file inside the repository and under 8 MiB, looked at before it is opened. The sandboxed dispatch reads it the same way. The refusal leaves out the advice that is meant for a model.
- **Bug 2:** `executor_model` refuses an entry with no key, so the check, doctor and a dispatch agree.
- **Bug 3:** tests through `handle_factory` (`server/factory_tests.rs`), with a reviewer's model of its own, and of the built command against a socket (`tests/factory_cli.rs`).
- The doctor lists in `README.md` and `CLAUDE.md` have the `factory` row (note 7).

**Red runs before the fix**, the tests of bugs 1 and 2 on the code of `94850ad1`:

```
a_rexymcp_toml_that_is_no_plain_file_is_refused:
the probe ends: Timeout
an_executor_without_a_key_is_named:
the key is missing
```

**Mutations** (each alone, then undone; the numbers are bug 3's):

```
a plain read:
thread 'daemon::factory::role_runner::tests::keys::a_rexymcp_toml_that_is_no_plain_file_is_refused' (2695222) panicked at src/daemon/factory/role_runner/probe_tests.rs:290:10:
the probe ends: Timeout
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 17 passed; 1 failed; 0 ignored; 0 measured; 5598 filtered out; finished in 11.66s
error: test failed, to rerun pass `--lib`

the executor needs no key:
thread 'daemon::factory::role_runner::tests::keys::an_executor_without_a_key_is_named' (2694661) panicked at src/daemon/factory/role_runner/probe_tests.rs:259:27:
the key is missing
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 17 passed; 1 failed; 0 ignored; 0 measured; 5598 filtered out; finished in 0.67s
error: test failed, to rerun pass `--lib`

1 the start is not checked:
thread 'daemon::server::factory::tests::a_start_request_with_a_bad_key_starts_nothing' (2693098) panicked at src/daemon/server/factory_tests.rs:67:9:
a bad key starts nothing
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 5614 filtered out; finished in 0.10s
error: test failed, to rerun pass `--lib`

2 the architect twice:
thread 'daemon::factory::role_runner::tests::keys::each_role_is_tried_with_its_own_model' (2693444) panicked at src/daemon/factory/role_runner/probe_tests.rs:242:5:
assertion `left == right` failed: [FactoryKeyProbe { role: "architect", model: "opus", error: None }, FactoryKeyProbe { role: "reviewer", model: "opus", error: None }, FactoryKeyProbe { role: "executor", model: "glm", er
  left: [false, false, false]
test result: FAILED. 17 passed; 1 failed; 0 ignored; 0 measured; 5598 filtered out; finished in 0.67s
error: test failed, to rerun pass `--lib`

3 the command exits with 0:
thread 'factory_check_exits_with_1_when_a_role_fails' (2696013) panicked at tests/factory_cli.rs:43:5:
assertion `left == right` failed: FAIL  reviewer   openai: 401

  left: Some(0)
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
error: test failed, to rerun pass `--test factory_cli`

4 the handler drops the repository:
thread 'daemon::server::factory::tests::a_check_request_is_about_the_repository_it_names' (2694017) panicked at src/daemon/server/factory_tests.rs:88:5:
assertion `left == right` failed
  left: [None, None]
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 5614 filtered out; finished in 0.02s
error: test failed, to rerun pass `--lib`

6 always configured:
thread 'cli::doctor::doctor_factory::tests::doctor_factory_knows_whether_there_is_a_factory' (2694332) panicked at src/cli/doctor_factory.rs:85:9:
assertion failed: !FactoryForCheck::of(&Config::default()).configured
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 5613 filtered out; finished in 0.01s
error: test failed, to rerun pass `--lib`
```

**Gates:** format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5604 passed; 0 failed; 12 ignored`.

**Left as they are:** a start whose client is gone still starts, and two starts at the same instant (notes 1 and 4) go to 10a, which changes how runs are started.

### Review verdict — 2026-12-29 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-09-1 and -2 major, -3 minor). The architect wrote the phase and fixed the bugs in `daa1f853`. This second review filed none.
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `0d83c684`, each run once (lib `5604 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye` outside `var/`, and its `config.toml` is unchanged.
- **End to end, the built binary with a temporary home and a provider double on loopback:** with a `rexymcp.toml` that is a FIFO, a sparse file of 700 MB or a link to `/dev/zero`, `factory check` ends in about 0.3 s with a reason, and the daemon's peak memory stays under 62 MB; a start is refused for the FIFO. An `openai` executor model with no key is named by doctor (WARN), the check and a start, and is not called; a `lmstudio` one is tried. A reviewer whose key is refused starts nothing and leaves no ledger and no worktree, and the quoted key is masked. The repository's own model got `Bearer local` while the daemon had an `OPENAI_API_KEY`.
- **Mutations, in a scratch worktree, several at once:** 9. Three made a named test fail: the advice for a model kept in the refusal, a relative path accepted, and the executor's model under another name. Six did not: note 1.
- **Read and found right:** the sandboxed dispatch gets the same text as before for a plain file, and a refusal there parks the step before anything starts; a dispatch whose executor has no key parks as a blocker before the worktree is touched; the role's own `read_file` keeps its advice.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds that the sandboxed dispatch reads `rexymcp.toml` with the checked read, that the probe's read is on a blocking thread, that a missing `rexymcp.toml` gets the advice on `executor_model`, or changes 5, 7 and 8 of bug-09-3 (optional there).
  2. An `openai` executor model for an endpoint that asks for no key is now refused at the check and at a dispatch, also in a run that began before this change. It needs any non-empty `api_key`, or the provider `lmstudio`. The text says only that there is no key.
  3. A `rexymcp.toml` that links out of the repository is refused by the check, while a dispatch on the host still takes it. The check is the stricter one.
  4. `load_factory_repo` reads `.daemoneye/factory.toml` with a plain read, so a FIFO or an endless link there has the trouble of bug-09-1 at a start. That code is older than the phase.
  5. Notes 1 to 6 of the first review stand; the log leaves 1 and 4 to 10a.
- **Calibration:** none
