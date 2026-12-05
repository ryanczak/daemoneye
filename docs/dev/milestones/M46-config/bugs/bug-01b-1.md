# Bug 1 on phase-01b: doctor's WARN detail does not start with the count; dead index in `format_reload`

**Severity:** minor
**Status:** closed (2026-12-05, architect takeover)
**Filed:** 2026-12-05

## What's wrong

1. **The doctor `config` row's WARN detail does not start with the
   warning count.** Required behaviour 4 says: "**WARN** when there are
   only warnings. The detail starts with the warning count and names
   every warning's text." `config_check` in `src/cli/doctor_config.rs`
   builds the WARN detail as
   `format!("loaded with {} warning{}: {}", …)`, so it reads
   `loaded with 2 warnings: …`. The FAIL detail does follow the rule
   (`2 errors: …`). The test `config_row_warns_naming_every_warning`
   pins the wrong wording:
   `check.detail.starts_with("loaded with 2 warnings:")`.
   - `grep -c 'loaded with' src/cli/doctor_config.rs` prints `2`.
   - `grep -c 'starts_with("2 warnings:")' src/cli/doctor_config.rs`
     prints `0`.

2. **Dead code in `format_reload`** (`src/config/handle.rs`, the warning
   block). The loop is `for (i, line) in w.lines().enumerate()`, and its
   body opens with `let _ = i;`. The index is never used, and the
   `let _` only hides the unused-variable warning.
   - `grep -c "let _ = i;" src/config/handle.rs` prints `1`.
   - `grep -c "lines().enumerate()" src/config/handle.rs` prints `1`.

## What should happen

1. The WARN detail starts with the count: `1 warning: <text>` or
   `2 warnings: <text>; <text>`. It still names every warning's text,
   and the fix stays `fix config.toml in ~/.daemoneye/etc/`. The test
   asserts that start. FAIL and OK are unchanged.
2. The warning block iterates `w.lines()` with no index and no `let _`.
   Its output stays byte-for-byte the same, so
   `format_reload_lists_warnings` passes unchanged.

## Root cause

1. The executor kept today's `loaded` wording as a prefix and wrote the
   test against its own output, not against the spec sentence.
2. An `enumerate()` left over from an earlier draft, silenced rather than
   removed.

## Definition of done

- [x] `grep -c 'loaded with' src/cli/doctor_config.rs` prints `0`
      (prints `2` today).
- [x] `grep -c 'starts_with("2 warnings:")' src/cli/doctor_config.rs`
      prints `1` (prints `0` today).
- [x] `grep -c "let _ = i;" src/config/handle.rs` prints `0` (prints `1`
      today).
- [x] `grep -c "lines().enumerate()" src/config/handle.rs` prints `0`
      (prints `1` today).
- [x] `cargo test --lib -- config_row_ format_reload_lists_warnings` runs
      4 tests, and all pass.
- [x] No other test is changed, deleted or weakened.
- [x] The four gates pass.
