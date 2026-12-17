# Bug 2 on phase-11a: `a_bad_template_profile_is_a_config_error` picks each diagnostic with `find` instead of comparing the whole list

**Severity:** minor
**Status:** fixed (1d6c0733, architect takeover)
**Filed:** 2026-12-17

## What's wrong

Named test 10 says the profile `template = "Bad Tag"`, `pull = "always"`
"gives **exactly** `[(Error, …template, …), (Warning, …pull, …)]`, whole", and
the phase's calibration section asks for every `(severity, path, message)`
list to be compared whole with `assert_eq!`.

The test (`src/config/sandbox.rs:1314`) instead looks each diagnostic up by
path and asserts it alone:

```rust
    let template = got
        .iter()
        .find(|d| d.path.to_string() == "sandbox.profile.p.template")   // line 1327
    ...
    let pull = got
        .iter()
        .find(|d| d.path.to_string() == "sandbox.profile.p.pull")       // line 1350
```

It would still pass if `diagnostics()` reported either problem twice, reported
an extra problem, or reported them in the other order.

Measured at review with a probe printing `cfg.diagnostics("config.toml")` for
this config: the list is exactly the two entries, in this order, so a
whole-list comparison holds today:

```
PROBE diag Error sandbox.profile.p.template [sandbox] profile.p template "Bad Tag": an image tag, such as my-env:v1
PROBE diag Warning sandbox.profile.p.pull [sandbox] profile.p pull "always": sbx reaches the registry on every create, which fails while the OS keychain is locked
```

## What should happen

The test compares the whole `(severity, path, message)` list `diagnostics()`
returns for this config with `assert_eq!` against the two-entry vec.

## Root cause

The test copied the find-then-assert pattern of a neighbouring test instead
of the whole-value form the spec named.

## Definition of done

- [ ] `bash -c "sed -n '/fn a_bad_template_profile_is_a_config_error/,/^}/p' src/config/sandbox.rs | grep -c '\\.find('"` prints `0` (prints `2` today).
- [ ] `a_bad_template_profile_is_a_config_error` passes.
- [ ] Mutation check 3 (classify the `pull "always"` problem as an Error) still fails `a_bad_template_profile_is_a_config_error`; paste its `FAILED` line and `test result:` line.
