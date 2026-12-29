# Phase 09: Keys proven before a run

**Milestone:** M54 Factory foundations
**Status:** review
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

- [ ] The four gates pass.
- [ ] A start with a role that fails writes no ledger and no worktree, and names the role.
- [ ] Mutations, each red: a failed probe does not refuse the start; a stream that breaks off counts as proven; an error text is not masked; the person's OpenAI key goes to a `rexymcp.toml` endpoint; the call has no time limit; doctor's row fails instead of warns.
- [ ] No test calls a real provider.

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
