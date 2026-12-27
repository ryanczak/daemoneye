# Bug 1 on phase-05a: the throwaway-HOME assertion is vacuous — a gate that sees the real HOME passes

**Severity:** major
**Status:** fixed
**Filed:** 2026-12-27

## What's wrong

`a_gate_sees_a_throwaway_home_and_no_secrets` (`src/factory/gates_tests.rs`) checks the throwaway `HOME` with the build gate `test "$HOME" != "$REAL_HOME"`, and passes `REAL_HOME` in `GateOptions.base_env`. `REAL_HOME` is not on the gate environment's allow-list, so `gate_env` drops it and the gate runs `test "$HOME" != ""`, which is true for any `HOME`. The assertion never compares the gate's `HOME` with the stand-in for the real home.

Observed at review: with `gate_env` (`src/factory/gates.rs`) changed to push the **base** environment's `HOME` instead of the throwaway one —

```
env.push(("HOME".to_string(), get("HOME").unwrap_or_default()));
```

— `cargo test --lib factory::gates::tests` still reports `test result: ok. 5 passed; 0 failed`. The rule this phase exists for — a gate never sees the real `HOME` — has no test that fails when it is broken.

## What should happen

The phase doc's Spec names the check as `test "$HOME" != "<that temp dir>"`: the gate compares its `HOME` with the temp directory standing for the real home, by its literal path. With `HOME` taken from the base environment, `a_gate_sees_a_throwaway_home_and_no_secrets` must fail.

## Root cause

The comparison value travels to the gate through an environment variable, and the code under test clears every variable outside its allow-list — so the value the test relies on is removed by the very rule it is testing. `src/factory/gates_tests.rs`, the `config(...)` call and the `REAL_HOME` entry in `base_env` in `a_gate_sees_a_throwaway_home_and_no_secrets`.

## Definition of done

- [ ] `grep -c 'REAL_HOME' src/factory/gates_tests.rs` prints 0 (prints 2 on the current tree).
- [ ] With `gate_env`'s `HOME` entry taken from the base environment instead of the throwaway `HOME`, `cargo test --lib a_gate_sees_a_throwaway_home_and_no_secrets` fails; restored, it passes. Both `test result:` lines are pinned in a new Update Log entry (on the current tree the mutated run passes).
- [ ] `a_gate_sees_a_throwaway_home_and_no_secrets` still checks `OPENAI_API_KEY` is absent and `HOME` is a directory, and `GateReport.passed` is true on the restored code.
- [ ] All four gates pass.
