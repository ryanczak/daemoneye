# Bug 2 on phase-05b: three tests assert parts of a value, not the whole value

**Severity:** minor
**Status:** fixed (e3456ab8, architect takeover)
**Filed:** 2026-12-16

## What's wrong

Fact 8 says: "Assert whole values with `assert_eq!`." Three of the new tests check only part of the value.

- `src/cli/commands/slash.rs`, `the_sandbox_list_shows_only_sandbox_shells`, lines 1014–1017:

  ```rust
        assert!(rows[0].starts_with("s1"), "{rows:?}");
        assert!(rows[1].starts_with("s2"), "{rows:?}");
        assert!(
            !rows.iter().any(|r| r.starts_with("s3")),
  ```

  Only the first two characters of each sandbox row are checked. A list that rendered the wrong columns for `s1` and `s2`, or that dropped phase 05a's `sandbox:<profile>` field, would still pass.
- `src/daemon/server/sandbox_open_tests.rs`, `a_sandbox_open_refuses_an_unknown_profile_with_no_sbx_call`, line 53: `assert!(msg.contains("nope"), …)`.
- The same file, `a_sandbox_open_refuses_a_cloud_profile`, line 92: `msg.contains("sandbox shells run locally")`.

  Any refusal that mentions the profile name passes the first. Any message that ends with that clause passes the second.

## What should happen

Each test pins the whole value it checks:

- The list test asserts `rows` equal to the two sandbox shells' rows exactly as `render_shell_list` renders `[s1, s2]` for the same session and `NOW`, followed by `"profiles: ci, dev"`. That is the whole `Vec`, in one `assert_eq!`.
- The two refusal tests `assert_eq!` the whole refusal sentence that `sandbox_shell_refusal` words for that config. Read against `src/daemon/executor/shell_sandbox.rs:183-231`, these are:
  - `sandbox unavailable: profile "nope" is not configured (configured profiles: dev), and a sandbox shell runs from a named profile`
  - `sandbox unavailable: profile "cloudy" is a cloud profile, and sandbox shells run locally`

  If a test shows a different sentence, check it against that function before pinning it. Don't copy the test's output into the assertion without reading it.

## Root cause

The tests were written to the spec's prose ("naming the profile", "the … sentence") rather than to fact 8's calibration rule.

## Definition of done

- [ ] `grep -cE 'starts_with\("s[123]"\)' src/cli/commands/slash.rs` prints `0`. Today it prints `3`.
- [ ] `grep -c 'msg.contains(' src/daemon/server/sandbox_open_tests.rs` prints `0`. Today it prints `2`.
- [ ] Mutation, run once after the fix: in `render_sandbox_list`, push the `profiles:` line **before** the shell rows instead of after them. `the_sandbox_list_shows_only_sandbox_shells` FAILS. Paste its FAILED `test result:` line, then restore with `git checkout -- src/cli/commands/slash_sandbox.rs`.
- [ ] `cargo test` passes, and so do the four gates.
