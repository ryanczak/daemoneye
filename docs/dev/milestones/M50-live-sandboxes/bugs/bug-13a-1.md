# Bug 1 on phase-13a: the v0.56.0 inspect and port-ls tests now read v0.57.0, and the named `--type` test is not a whole-value compare

**Severity:** major
**Status:** fixed (12ead039, architect takeover)
**Filed:** 2026-12-17

## What's wrong

**1. (major) The v0.56.0 inspect and port-ls capture tests were moved to v0.57.0.** In `src/shell/sbx_inspect.rs`'s tests (commit 0e6f8ecc), the five fixture constants `INSPECT`, `INSPECT_WITH_PORTS`, `PORT_LS_EMPTY`, `PORT_LS_ONE` and `PORT_LS_TWO` were changed from `tests/fixtures/sbx/v0.56.0/…` to `tests/fixtures/sbx/v0.57.0/…`.

- So the pre-existing tests `port_ls_parses_the_captured_shapes` and `inspect_parses_the_captured_shape`, which were the v0.56.0 twins, now read v0.57.0.
- `inspect_parses_the_captured_shape` also had its expected values rewritten. `m50-probe-ports`, its kit digest and its uptimes became the `m57-probe-a` values. It is now a duplicate of the new `parse_inspect_json_reads_the_v0_57_0_captures`.
- No test reads a v0.56.0 inspect or port-ls capture any more:

```
$ grep -c "fixtures/sbx/v0.56.0/" src/shell/sbx_inspect.rs
0          (5 at f22b16a9)
$ grep -c "m50-probe-ports" src/shell/sbx_inspect.rs
0          (2 at f22b16a9)
```

The phase says, in Goal 2, "The v0.54.1, v0.55.0 and v0.56.0 tests stay". Under Out of scope it lists "Any change to the v0.54.1, v0.55.0 or v0.56.0 tests or fixtures". The Update Log calls this an "adaptation", but nothing in the phase required it.

**2. (minor) `a_cloud_create_sends_the_size_as_type` is not the whole-value compare the phase names.** Test 10 says "The whole `create_args` argv … holds `--type medium`". The Calibration section forbids `contains` and `assert!(a && b)`. The test (`src/daemon/executor/sbx_tests.rs`) uses `refs.windows(2).any(…)` and `assert!(!refs.contains(&"--cpus") && !refs.contains(&"--memory"))`:

```
$ sed -n "/fn a_cloud_create_sends_the_size_as_type/,/^}/p" src/daemon/executor/sbx_tests.rs | grep -cE "contains|windows|assert!\("
4
```

**3. (minor) Two allowlist lines were not lowered.** The phase's Caps fact says "A line that drops below its count is lowered the same way". The review set each line to `1` and ran `cargo test --test hygiene`. The gate measured:

```
file src/config/sandbox.rs 961    # grew past its allowlisted 1
file src/shell/sbx.rs 937    # grew past its allowlisted 1
```

The allowlist still says `950` and `970`. The phase removed `CLOUD_SHAPES` and the size match.

**Secondary (nit, optional):** `parse_policy_log_reads_the_v0_57_0_capture` and `parse_diagnose_reads_the_v0_57_0_capture` follow their v0.56.0 twins and compare projections (`allowed.is_empty()`, a host tuple, a counts tuple plus `any`). `EgressAudit` and `DiagnoseReport` both derive `PartialEq`, so the Calibration's whole-value compare was available. Also, the `CloudSize` doc (`src/config/sandbox.rs:269`) still says "The billable cloud shape", but `included` is not billable.

## What should happen

- The v0.56.0 inspect and port-ls tests read `tests/fixtures/sbx/v0.56.0/` again, with their f22b16a9 expected values (`m50-probe-ports`, …).
- The v0.57.0 tests read v0.57.0 through constants or paths of their own.
- `a_cloud_create_sends_the_size_as_type` compares the whole argv with one `assert_eq!`. Mutation 1 still fails it.
- Each allowlist line is the count the gate measures, with a `# M50 13a` note in the file's own comment history.

## Root cause

1. The executor repointed the shared constants instead of adding v0.57.0 ones beside them. It then fixed the stale twin's expectations to make the twin pass, and did not restore the twin.
2. The `--type` test was written as membership checks.
3. Only the allowlist line that the gate failed on was touched. A line whose file shrank does not fail the gate, so it was left.

## Definition of done

- [ ] `grep -c "fixtures/sbx/v0.56.0/" src/shell/sbx_inspect.rs` prints `5`. Today it prints `0`.
- [ ] `grep -c "m50-probe-ports" src/shell/sbx_inspect.rs` prints `2`. Today it prints `0`.
- [ ] `grep -c "fixtures/sbx/v0.57.0/" src/shell/sbx_inspect.rs` prints at least `5`. The v0.57.0 tests still read v0.57.0.
- [ ] `sed -n "/fn a_cloud_create_sends_the_size_as_type/,/^}/p" src/daemon/executor/sbx_tests.rs | grep -cE "contains|windows|assert!\("` prints `0`. Today it prints `4`. Run it from `bash -c` or a script file.
- [ ] Mutation 1 (`--cpus 2 --memory 4g` after `--type` in the cloud arm) still makes `a_cloud_create_sends_the_size_as_type` FAIL.
- [ ] `grep -c "^file src/shell/sbx.rs 937$" tests/hygiene_allowlist.txt` prints `1`, and `grep -c "^file src/config/sandbox.rs 961$" tests/hygiene_allowlist.txt` prints `1`. Both print `0` today. Take each count from the gate: set the line to `1`, run `cargo test --test hygiene`, and read the number. If the gate reports another number, use the gate's.
- [ ] `cargo test --test hygiene 2>&1 | grep "test result"` shows `0 failed`. The `sbx_tests.rs` line is re-measured the same way, because the test changes move it.
- [ ] The full `cargo test` gives 16 `test result:` lines, all `ok`.
