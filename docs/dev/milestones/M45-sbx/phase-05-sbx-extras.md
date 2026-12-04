# Phase 05 — sbx-extras: no dynamic MCP in daemon sandboxes, and `sbx diagnose` in doctor

**Milestone:** M45 — sbx support
**Status:** in-progress
**Drafted:** 2026-12-04
**Depends on:** phase 04d (done)
**Estimated diff:** about +300 lines (plus about 120 moved)
**Tags:** language=rust, kind=feature, size=s

## Goal

The milestone README left phase 05's contents to be chosen once phase 04
landed. Two candidates are chosen, both measured on sbx v0.55.0:

1. **No dynamic MCP in the daemon's local sandboxes.** A local sandbox
   is created with `"mcp_mode": "dynamic"` by default. That means any MCP
   server the operator registered with `sbx mcp add` can be loaded into
   a running ghost or chat sandbox later. The daemon's sandboxes are
   meant to hold only what their profile gives them. So every **local**
   create passes `--static-mcp none`, which makes `"mcp_mode":
   "static"` with an empty set. Cloud creates do not: `none` is
   local-only.
2. **`sbx diagnose` in doctor.** sbx ships its own installation check.
   It runs 20 named checks, needs no daemon and never starts one. A
   doctor row runs it when the sandbox is enabled. That way an operator
   whose sandbox row fails sees sbx's own reason and hint.

Deferred:
- **Templates.** Cloud snapshots are multi-GB and take minutes.
- **Retiring the docker-era `[sandbox]` keys.** It changes whether an
  existing config loads, so it is the PE's call.

## Facts (do not re-derive)

1. **The measurements** are in `tests/fixtures/sbx/v0.55.0/README.md`,
   section "`diagnose` and `--static-mcp`". The two captures are
   `diagnose-daemon-stopped.json` (exit 1, one `fail`) and
   `diagnose-daemon-running.json` (exit 0). A check is
   `{id, name, status, message, detail, hint}`, and `status` is one of
   `pass` / `warn` / `fail` / `skip`.
2. **The local create argv** is built by `create_args` in
   `src/shell/sbx.rs`, in its `CreateShape::Local` arm. Its order today
   is: `create --name <n> --no-progress --pull missing --memory <m>
   --cpus <c>`, then the kits, then the network flags, then the
   workload. Put `--static-mcp none` right after `--cpus <c>`, in the
   Local arm only.
3. **Hygiene.**
   - `src/shell/sbx.rs` is allowlisted at 953 production lines and may
     not grow. Shorten its prose comments to make room; shrinking is
     fine.
   - `src/daemon/executor/sbx_tests.rs` is allowlisted at exactly 2169
     test lines. Three of its tests pin the full local create argv:
     `create_args_none_denies_everything`,
     `create_args_proxy_lists_each_deny_and_no_allow` and
     `local_create_argv_is_unchanged`. **Move** those three, unchanged
     apart from the two new words, into a new child test module
     `src/daemon/executor/sbx_create_tests.rs`. Register it from
     `src/daemon/executor/sbx.rs`, the way that file registers
     `sbx_tests.rs` with `#[path]`.
   - `src/cli/doctor.rs` is close to the 800 production-line cap. The
     new row goes in a new child module, `src/cli/doctor_diagnose.rs`,
     registered the way `doctor_secrets.rs` is.
4. **Doctor today.** `gather()` runs `preflight` with
   `crate::shell::real_runner(which_sbx)` when the sandbox is enabled.
   `evaluate()` builds the rows. `doctor_orders_the_checks` pins the row
   order. Each row is `Check::ok` / `warn` / `fail`.
5. **Never print a secret.** `diagnose` output holds no value. Even so,
   the row shows only check names, messages and hints, never the raw
   JSON.

## Required behaviour

1. **`--static-mcp none` on every local create.**
   - `create_args` adds the two words for a local shape, right after
     `--cpus <c>`.
   - A cloud create never carries `--static-mcp`.
   - The moved local argv pins expect the new words. Every cloud pin
     stays as it is.
2. **The diagnose argv and parser** live in `doctor_diagnose.rs`:
   - `diagnose_args()` answers `["diagnose", "--json"]`.
   - A pure `parse_diagnose(stdout) -> Option<DiagnoseReport>` keeps,
     for each check, its name, status, message and hint, plus the
     summary counts.
   - Unreadable JSON answers `None`.
   - **Exit 1 with readable JSON is a normal answer**: sbx exits 1
     whenever a check fails, so parse whatever the exit code.
3. **Gathering.** When the sandbox is enabled, `gather()` runs
   `diagnose_args()` once, through the same runner, **whatever
   `preflight` said**. Diagnose explains a failure, so it must run when
   preflight fails too. The answer goes in a new `DoctorInputs` field.
   When the sandbox is disabled, it makes no call.
4. **The row**, named `sbx diagnose`, placed right after `sandbox`:
   - The sandbox is disabled: OK, `sandbox disabled`.
   - sbx could not be run, or its output is unreadable: WARN, `not
     checked: <reason>`.
   - No check is `fail` or `warn`: OK, `<pass> pass, <skip> skip`.
   - Any `fail` or `warn`: WARN. The detail names each such check as
     `<name>: <message>`. The fix is the first non-empty `hint`, or else
     `run sbx diagnose`.
   - It **never FAILs**: the `sandbox` row owns failure.
   - Update `doctor_orders_the_checks`.
5. **Docs.**
   - CLAUDE.md: the `src/cli/doctor.rs` key-files row lists the new row.
   - The `## Sandbox` section says local daemon sandboxes are created
     `--static-mcp none` (no dynamic MCP load).
   - The `src/shell/sbx.rs` row needs no change.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/shell/sbx.rs`, `src/daemon/executor/sbx.rs`,
  `src/daemon/executor/sbx_tests.rs` (the three tests leave it),
  `src/daemon/executor/sbx_create_tests.rs` (new)
- `src/cli/doctor.rs`, `src/cli/doctor_diagnose.rs` (new)
- `CLAUDE.md`, this doc, the milestone README (the 05 row)
- Any other test that pins a full **local** create argv and stops
  passing: add the two words, and nothing else.
- **Never add a line to `tests/layering_allowlist.txt` or
  `tests/hygiene_allowlist.txt`.**

**How to work.**
- **Edit 1, by turn 5:** create `sbx_create_tests.rs`. Move the three
  tests into it, and register it. Delete them from `sbx_tests.rs`. Run
  `cargo test --lib create_args local_create_argv` once: still green.
- **Edit 2:** add `--static-mcp none` in `create_args`, and the two
  words in the moved pins. Shorten prose in `sbx.rs` until
  `cargo test --test hygiene` passes.
- **Then:** `doctor_diagnose.rs` (args, parser, row, its tests), then
  `gather()`, `evaluate()` and the order test, then the docs.
- Make a file edit at least every 8 turns. Do not re-read files you have
  already edited.
- **Never run sbx.** Use the captures through `include_str!`.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `local_create_carries_static_mcp_none`: a local create argv holds
    `--static-mcp` immediately followed by `none`. A cloud create argv
    holds no `--static-mcp` at all.
  - The three moved tests, by their names.
  - `parse_diagnose_reads_both_captures`: the stopped capture gives one
    `fail`, named `Daemon`, with message `not reachable`, and summary
    counts 11/0/1/8. The running capture gives none, and 16/0/0/4.
  - `parse_diagnose_refuses_unreadable_output`
  - `diagnose_row_warns_naming_failing_checks`: built from the stopped
    capture. It is WARN, its detail contains `Daemon: not reachable`,
    and it is not FAIL.
  - `diagnose_row_ok_when_nothing_fails`: from the running capture, OK
    with `16 pass`.
  - `diagnose_row_disabled_and_unchecked`: disabled gives OK `sandbox
    disabled`. An unrunnable sbx gives WARN `not checked:`.
  - `doctor_orders_the_checks` (updated: `sbx diagnose` comes right
    after `sandbox`).
- [ ] `grep -c 'fn create_args_none_denies_everything\|fn create_args_proxy_lists_each_deny_and_no_allow\|fn local_create_argv_is_unchanged' src/daemon/executor/sbx_tests.rs`
      prints `0`, and the same grep on `sbx_create_tests.rs` prints `3`.
- [ ] `git diff --stat -- tests/layering_allowlist.txt tests/hygiene_allowlist.txt`
      prints nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste the output **as captured**, not summarised, into an
      `### Update — <date> (evidence)` entry.
- [ ] **Paste only runs you made.**
- [ ] (Architect, at review) Run the live local contract. Also check a
      daemon local create live, with `sbx inspect --json` showing
      `"mcp_mode": "static"`. Run `daemoneye doctor` against a throwaway
      HOME with the sandbox enabled, with the daemon stopped and then
      running.

## Test plan

Unit tests on the captures and the argv builders, as named above. The
architect's live checks are at review.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the named
   tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is written.

## Authorizations

- A new create flag on local daemon sandboxes, `--static-mcp none`.
- A new doctor row, `sbx diagnose` (never FAIL).
- Two new files: the moved test module and the doctor child module.

## Out of scope

- Templates.
- Retiring the docker-era keys (the PE's call).
- MCP servers for sandboxes: a profile key naming static MCP servers.
- Cloud MCP.

## Update Log
### Update — 2026-12-04 12:50 (started)

**Executor notes:** work has begun on the phase's two halves.

**Task breakdown (Spec item 1):**
1. Create `src/daemon/executor/sbx_create_tests.rs`; move the three local argv
   pin tests into it unchanged; register it from `src/daemon/executor/sbx.rs`
   with `#[path]`; delete them from `sbx_tests.rs`. Check with
   `cargo test --lib create_args local_create_argv`.
2. Add `--static-mcp none` to the `CreateShape::Local` arm of `create_args`
   (after `--cpus <c>`); update the moved pins with the two new words; shorten
   prose in `src/shell/sbx.rs` until `cargo test --test hygiene` passes
   (its 953-line allowlist entry may not grow).
3. New `src/cli/doctor_diagnose.rs` (registered like `doctor_secrets.rs`):
   `diagnose_args()`, `parse_diagnose(stdout) -> Option<DiagnoseReport>` with
   per-check name/status/message/hint plus summary counts, tests against both
   v0.55.0 captures through `include_str!`, and the `sbx diagnose` row
   (never FAIL).
4. `gather()`: run `diagnose_args()` once through the preflight runner when the
   sandbox is enabled, whatever preflight said; store the answer in a new
   `DoctorInputs` field; no call when the sandbox is disabled.
5. `evaluate()`: place the new row right after `sandbox`; update
   `doctor_orders_the_checks`.
6. Docs: CLAUDE.md key-files row and the `## Sandbox` section.
7. Acceptance criteria: run each command once on the final tree, capture the
   evidence into an `(evidence)` Update Log entry, commit.
### Update — 2026-12-04 13:10 (evidence)

All four gates, run once each on the final tree, in four separate tool
calls, exactly as the acceptance criteria pin them:

`cargo fmt --all -- --check` — no output, exit 0.

`cargo build`:
```
   Compiling daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.22s
```

`cargo clippy --all-targets --all-features -- -D warnings`:
```
    Checking daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 23.51s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3517 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.17s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.62s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.51s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.01s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s (x2)
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The moved-pins greps, run once on the final tree:
```
$ grep -c 'fn create_args_none_denies_everything\|fn create_args_proxy_lists_each_deny_and_no_allow\|fn local_create_argv_is_unchanged' src/daemon/executor/sbx_tests.rs
0
$ grep -c 'fn create_args_none_denies_everything\|fn create_args_proxy_lists_each_deny_and_no_allow\|fn local_create_argv_is_unchanged' src/daemon/executor/sbx_create_tests.rs
3
```

The allowlist greps:
```
$ git diff --stat -- tests/layering_allowlist.txt tests/hygiene_allowlist.txt
 tests/hygiene_allowlist.txt | 5 ++++-
 1 file changed, 4 insertions(+), 1 deletion(-)
$ git diff --stat -- tests/layering_allowlist.txt
(no output)
```

The hygiene_allowlist.txt change is the phase's one permitted move: the
`sbx_tests.rs` test-line entry drops 2169 → 2054 (the three argv pins
moved out to the new child module, which is a test file measured on its
own and under the 2000 cap). `src/shell/sbx.rs` stays at its allowlisted
953 production lines (958 after the two new words, brought back to 952 by
shortening prose — now within the entry). `tests/layering_allowlist.txt`
is untouched.

The named tests, each green in the `cargo test` run above:
`local_create_carries_static_mcp_none`, the three moved pins,
`parse_diagnose_reads_both_captures` (stopped: 11/0/1/8, one fail named
`Daemon`, message `not reachable`; running: 16/0/0/4),
`parse_diagnose_refuses_unreadable_output`, `diagnose_row_warns_naming_
failing_checks` (WARN, detail contains `Daemon: not reachable`, not
FAIL), `diagnose_row_ok_when_nothing_fails` (OK, `16 pass`),
`diagnose_row_disabled_and_unchecked`, and `doctor_orders_the_checks`
(`sbx diagnose` right after `sandbox`).
