# Phase 01c — sbx-live-contract: every sbx call against the installed sbx

**Milestone:** M45 — sbx support
**Status:** in-progress
**Drafted:** 2026-12-03
**Depends on:** phase 01b (done)
**Estimated diff:** about +220 lines
**Tags:** language=rust, kind=test, size=s

## Goal

#17, #21 and the four defects 01b fixed all shipped because every test fed
sbx output somebody wrote by hand. The captured fixtures
(`tests/fixtures/sbx/<version>/`) pin the parsers to one sbx version. They
cannot notice when a new sbx version changes its output.

This phase adds one live contract test. It drives DaemonEye's own sbx
calls (argv builders, parsers and lifecycle functions) through the
**installed** sbx:
- it runs on demand: at every review of a phase that touches sbx, at the
  milestone close, and after every sbx upgrade;
- it never runs in plain `cargo test` or CI.

## Facts (pre-verified 2026-12-03, do not re-derive)

0. **The installed sbx is v0.55.0** (upgraded by the PE on 2026-12-03).
   Its captured output is in `tests/fixtures/sbx/v0.55.0/`. Every shape
   DaemonEye parses is the same as v0.54.1. Only the version line
   differs: it ends ` (build 46441190749.1)`, and `classify_version`
   already reads `v0.55.0` from it.

1. **Public paths a `tests/` file can use:**
   - `daemoneye::shell::{real_runner, which_sbx, SbxRunner, VmRun}`;
   - `daemoneye::shell::sbx::*` (the argv builders, parsers, `sandbox_name`,
     `SandboxKind`, `STAGED_SCRIPTS_DIR`);
   - `daemoneye::daemon::executor::sbx_lifecycle::{preflight, create_sandbox, read_egress, teardown_sandbox, Teardown}`;
   - `daemoneye::daemon::executor::ghost_sandbox::stage_script`;
   - `daemoneye::config::{SandboxConfig, SandboxProfile}`. Build those
     with struct-update syntax from `Default::default()`; read the fields
     in `src/config/sandbox.rs`.
2. **None of those functions writes the event log**, so the test can run
   under the real `HOME`. It must: sbx keeps its state and its sign-in
   under `HOME`.
3. **`sbx exec <name> <argv…>`** returns the command's exit code
   (`exec_args(name, &["sh","-c","exit 7"])` → 7). A staged script runs as
   `exec_args(name, &[&staged_script_command(script, "")])`.
4. **Network, measured on v0.54.1:**
   - a request to a host the sandbox denies gets HTTP 403 from the proxy
     (curl exits 0 and prints `403`);
   - the denied host then appears in `sbx policy log <name> --json` under
     `blocked`, as `<host>:443`, within about a second.

   A `Proxy` profile with `proxy_deny = ["example.org"]` makes
   `create_sandbox` pass `--deny-network example.org`.
5. **`sbx daemon start` runs in the foreground** and never returns.
   `sbx daemon start --detach` starts it in the background (exit 0).
   Never run the bare form. **`sbx ls` also starts a stopped sbx daemon.** The test must leave the sbx
   daemon as it found it: read `sbx daemon status --json` first, and if it
   was `stopped`, run `sbx daemon stop` at the end.
6. A create takes about 5 s on pinky when the `shell` kit is cached, and
   up to a few minutes on a cold pull. Give every sbx step a timeout of
   at least 300 s.

## Required behaviour

1. **`tests/sbx_live.rs`** holds one test,
   `sbx_contract_holds_on_the_installed_sbx`.
   - It is `#[tokio::test]` and `#[ignore]`.
   - It also returns early, printing why, unless the environment has
     `DAEMONEYE_SBX_LIVE=1`.
   - It is one sequential test, so runs never create sandboxes in
     parallel.
2. **In order, it asserts:**
   1. `preflight(&runner)` is `Ok(version)`, and the version is printed.
   2. `create_sandbox` succeeds:
      - kind `SandboxKind::Ghost`, id `live-<pid>`;
      - the profile `live` = `Proxy` with `proxy_deny = ["example.org"]`;
      - limits `1g` memory, 1 CPU.
   3. `sbx ls --json` → `parse_ls_json` lists the name with status
      `running`.
   4. `stage_script` stages a temp script (mode 0700) that prints
      `staged-ok`. Running it gives exit 0 and stdout containing
      `staged-ok`.
   5. `exec … sh -c 'exit 7'` gives exit code 7.
   6. `exec … curl -sS -m 10 -o /dev/null -w '%{http_code}' https://example.org`
      prints `403`.
   7. `read_egress` is `Some`, and its `blocked` list holds an entry whose
      host starts with `example.org`. Retry the read for up to 10 s,
      because the log lags.
   8. `teardown_sandbox` is `Teardown::Removed`, and a fresh `ls` no
      longer lists the name.
3. **Cleanup always happens.** A guard value created right after create
   runs `sbx rm -f <name>` with `std::process::Command` in its `Drop`, so a
   failed assertion leaves no sandbox behind. Disarm it after step 8. The
   daemon-state restore (Fact 5) also runs on every path.
4. **The daemon hint.** `describe_unavailable`'s `DaemonNotRunning`
   text (`src/shell/sbx.rs`) tells the operator to run
   `` `sbx daemon start --detach` ``. The bare form blocks the terminal.
   - Test: `describe_unavailable_tells_how_to_start_the_daemon_detached`,
     beside the existing `describe_unavailable` tests in
     `src/daemon/executor/sbx_tests.rs`.
   - Add `classify_preflight_accepts_the_captured_v0_55_0_outputs`: the
     v0.55.0 `version.txt` and `daemon-status-running.json` give
     `Ok("v0.55.0")`.
5. **Docs.**
   - `CLAUDE.md` § Build & Test and the M45 README's exit criteria name
     the command:
     `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`.
   - `tests/fixtures/sbx/v0.54.1/README.md` says the live test is how a
     new sbx version is checked before its fixture directory is captured.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `tests/sbx_live.rs` (new)
- `src/shell/sbx.rs` (the `DaemonNotRunning` hint only),
  `src/daemon/executor/sbx_tests.rs` (the two tests in behaviour 4)
- `CLAUDE.md` (one sentence under Build & Test)
- `tests/fixtures/sbx/v0.54.1/README.md` and `tests/fixtures/sbx/v0.55.0/README.md` (one sentence each)
- this doc, the milestone README (the 01c row and the exit-criteria
  command), and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** create `tests/sbx_live.rs` with the gated,
  ignored test body that only runs `preflight`, then run
  `cargo test --test sbx_live` once (it reports 1 ignored).
- Then add steps 2.2–2.8 one at a time. After each, run it live **once**:
  `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`,
  with `timeout_secs: 900`.
- If a live step fails, read the sbx output it printed. The tool's real
  behaviour is the contract here: an assertion that disagrees with sbx is
  wrong. But if sbx contradicts a Fact above, write that in the Update Log
  and stop changing the assertion. The architect decides.
- **Make a file edit at least every 8 turns.**
- Never run `sbx rm` on a sandbox whose name does not start with
  `de-ghost-live-`. Never run `sbx reset`, `sbx logout` or
  `sbx policy reset`.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `cargo test --test sbx_live` reports `1 ignored` and passes,
      without touching sbx.
- [ ] `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`
      passes on pinky. Paste its `test result:` line and the printed sbx
      version, which must be `v0.55.0`.
- [ ] `grep -rn 'sbx daemon start' src/shell/sbx.rs` shows only the
      `--detach` form.
- [ ] After that run: `sbx ls --json` lists no `de-ghost-live-` sandbox,
      and `sbx daemon status --json` shows the same `status` as before the
      run. Paste both.
- [ ] Mutation: change step 5's expected code to 8. The live run goes
      red, and afterwards `sbx ls --json` still lists no `de-ghost-live-`
      sandbox, so the guard worked. Paste both, then restore.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste them into an `### Update — <date> (evidence)` entry.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the live run
   passes.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is written.

## Authorizations

- `#[ignore]` on `sbx_contract_holds_on_the_installed_sbx`. It is an
  opt-in live test, not a silenced diagnostic.
- Creating and removing `de-ghost-live-*` sandboxes on pinky's real sbx.

## Out of scope

- Cloud (`sbx --cloud`). Phase 04 extends this test.
- Upgrading sbx. The PE decides when to move to v0.55.0.

## Update Log

### Update — 2026-12-04 00:30 (started)

Work on the live contract test has begun. Task list:

1. **Break down** — this entry: read the public surfaces (`real_runner`,
   `sbx::*` argv builders/parsers, `sbx_lifecycle::{preflight,
   create_sandbox, read_egress, teardown_sandbox, Teardown}`,
   `ghost_sandbox::stage_script`, `config::{SandboxConfig, SandboxProfile}`),
   confirm the installed sbx is v0.55.0, and plan the test body.
2. **Implement** —
   a. `tests/sbx_live.rs`: gated (`DAEMONEYE_SBX_LIVE=1`), `#[ignore]`,
      `#[tokio::test]` live contract, steps 2.1–2.8 in order, with a
      `Drop` guard (`sbx rm -f de-ghost-live-<pid>`) and the daemon-state
      restore on every path.
   b. `src/shell/sbx.rs`: `DaemonNotRunning` hint says
      `` `sbx daemon start --detach` ``.
   c. `src/daemon/executor/sbx_tests.rs`: the hint test plus
      `classify_preflight_accepts_the_captured_v0_55_0_outputs`.
   d. Docs: `CLAUDE.md` Build & Test, M45 README exit criteria,
      `tests/fixtures/sbx/v0.54.1/README.md`, `tests/fixtures/sbx/v0.55.0/README.md`.
3. **Meet the acceptance criteria** — gates, live run, post-run `sbx ls`
   / daemon-status checks, the mutation run.
4. **Capture the evidence** — the `(evidence)` Update Log entry.

### Update — 2026-12-04 00:45 (closed-file-list note: `src/daemon/executor/mod.rs`)

Spec Fact 1 says a `tests/` file can use
`daemoneye::daemon::executor::ghost_sandbox::stage_script`. It cannot: the
module is `pub(crate) mod ghost_sandbox` (`src/daemon/executor/mod.rs:20`),
and `stage_script` has no public re-export, so the path does not resolve
from the separate `tests/` crate (verified: `E0603 module ghost_sandbox is
private` on the first `cargo test --test sbx_live` compile).

**Why I am editing `src/daemon/executor/mod.rs`** (outside the closed file
list, recorded here first per the phase doc's rule): the alternative —
re-implementing `stage_script`'s prep/cp/exec sequence inside the test from
the public argv builders — is exactly the copied-production-logic fake test
STANDARDS §3.3 forbids; the test must call the function production calls.
The change is one word: `pub(crate) mod ghost_sandbox;` → `pub mod
ghost_sandbox;`. It widens no behaviour, adds no dependency, and touches no
layering edge (`tests/layering.rs` reads production `crate::` references,
not module visibility). Every other path in Fact 1
(`shell::{real_runner, which_sbx, SbxRunner, VmRun}`, `shell::sbx::*`,
`sbx_lifecycle::*`, `config::*`) resolves publicly and is used as written.

If the architect prefers a narrower re-export (`pub use
ghost_sandbox::stage_script;` in the same file) that is an equally small
follow-up at review.



### Update — 2026-12-04 01:20 (end-to-end verification)

**Live contract run (final tree):**
`DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`

```
running 1 test
sbx version: v0.55.0
test sbx_contract_holds_on_the_installed_sbx ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 5.42s
```

Printed sbx version: `v0.55.0` — the installed version, as pinned.

**After the run (no sandbox left, daemon state as found):**
- `sbx ls --json` → `[]` (no `de-ghost-live-` sandbox listed)
- `sbx daemon status --json` → `"status": "running"` — the same status the
  test read at start (the daemon had been started manually with
  `sbx daemon start --detach` before the first live run, after preflight
  correctly refused a stopped daemon with `DaemonNotRunning`).

**Mutation (positive control):** step 2.5's expected exit code changed
7 → 8; the live run went red exactly there —

```
thread 'sbx_contract_holds_on_the_installed_sbx' panicked at tests/sbx_live.rs:242:5:
assertion `left == right` failed: `sbx exec` must pass the command's exit code through:  /
  left: Some(7)
 right: Some(8)
test sbx_contract_holds_on_the_installed_sbx ... FAILED

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 6.20s
```

— and afterwards `sbx ls --json` → `[]`: the `Drop` guard removed the
sandbox the failing run created. Restored to 7; the final run above is green.

**Gates (each run once, final tree):**
- `cargo fmt --all -- --check` → clean (no output)
- `cargo build` → `Finished \`dev\` profile [unoptimized + debuginfo] target(s)`
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished \`dev\` profile`
- `cargo test 2>&1 | grep -E '…'` → every line `test result: ok. … 0 failed`,
  including `3390 passed; 0 failed; 10 ignored` (lib) and
  `0 passed; 0 failed; 1 ignored` (`sbx_live`, which does not touch sbx)
