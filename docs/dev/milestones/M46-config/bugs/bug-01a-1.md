# Bug 1 on phase-01a: the daemon no longer logs any config warning at start

**Severity:** major
**Status:** closed (2026-12-05, architect takeover)
**Filed:** 2026-12-05

## What's wrong

Required behaviour 5 says startup "loads through `Config::check_file`,
logging each `Warning` diagnostic once at warn level, in its `Display`
form". The phase removed every old warning site but never added the new
one:

- `src/daemon/startup.rs:70` `load_startup_config` still calls
  `crate::config::Config::load()`, which returns only a `Config`.
- `grep -c check_file src/daemon/startup.rs` prints `0`. Nothing in
  `src/daemon/` reads a `ConfigCheck` or a `Diagnostic`.
- `validate_and_init_config` (`startup.rs:132`) dropped the five
  `validate()` calls, and `warn_host_problems` (`startup.rs:28`) dropped
  `validate_hosts` / `validate_mcp`. `Config::load` logs nothing, as the
  spec asks.

So no config warning reaches `daemon.log` at start any more: unknown
pricing, compaction and budget corrections, `[hosts.*]`, `[mcp.servers.*]`,
`[sandbox]`, `[limits] per_tool`, `[execution] backend`, `[chat] glyphs`
and `[daemon] tmux_session`. Before this phase each one was logged. The
completion entry says "`startup.rs` logs each `Warning` once at start".
That claim is false.

Smaller findings in the same phase:

1. **Required behaviour 4, second half.** "`Config::load()` keeps its
   signature and is built on `check_file`." `Config::load`
   (`src/config/load.rs:604-612`) still reads the file itself and calls
   `parse_config_text`. As a result `load` and `check_file` each carry
   their own missing-file and read-error handling.
2. **Acceptance grep 2 prints a line.**
   `grep -nE "\.validate\(\)|validate_hosts|validate_mcp" src/daemon/startup.rs`
   prints `26:/// (\`validate_hosts\` and \`validate_mcp\` problems now
   arrive in the startup`. The evidence entry ran a different pattern
   (`validate_hosts\(`), so it did not show this. Only the doc comment
   matches.
3. **The route rules exist twice.** `route_diagnostics`
   (`load.rs` ~470) copies `Config::validate_routes` (`load.rs:643`)
   message for message. `validate_routes` now has no caller in `src/`.
   `grep -c 'requires a non-empty command key' src/config/load.rs`
   prints `2`.
4. **`locate_finds_the_key_line` has no dotted key.** The spec lists "a
   nested table key, a dotted key, an inline-table key and an `[[array]]`
   index". The case labelled `dotted` (`diagnostic.rs`, `"top = 1\n[a]\nb
   = 2\n"`) is a plain key under a table header. No `a.b = 1` key/value
   line is tested.
5. **Nit.** `check_collects_every_problem`'s first assertion message
   contains a run of spaces (`"...dangling              script_profile
   warn"`), left by a broken line continuation. The `parse_config_text`
   doc comment still says the error "carries the same `parsing <path>`
   context", which is no longer true.

## What should happen

Phase 01a Required behaviour 4 and 5. Design `docs/design/m46-config.md`
§ 3.2: "A `Warning` is logged at start". The phase's Goal: "Daemon startup
logs the report's warnings once."

The refusal behaviour stays unchanged:
- a removed key still refuses the start with the `RemovedKeysError` text;
- any other `Error` still falls back to defaults with
  `set_startup_error`.

## Root cause

The executor converted the warning sources and removed the old logging
sites, but it never replaced `Config::load()` in `load_startup_config`
with the report. Its own grep was loosened to `validate_hosts\(`, so it
did not catch the leftover comment. No test covers the start path's
logging, so the gates stayed green.

## Definition of done

- [x] `grep -c check_file src/daemon/startup.rs` prints a number ≥ 1
      (prints `0` today).
- [x] A test named `startup_config_reports_each_warning` in
      `src/daemon/startup.rs`'s own `#[cfg(test)]` module passes. It
      holds the crate HOME test guard, writes an `etc/config.toml` that
      has one warning (for example `[daemon] tmux_session = "x"` beside a
      model), and drives the start path's load. It asserts that the
      warning lines the start path logs contain that diagnostic's
      `Display` text exactly once. The test calls the function
      production calls. `cargo test --lib startup_config_reports_each_warning`
      runs 0 tests today.
- [x] `grep -nE "\.validate\(\)|validate_hosts|validate_mcp" src/daemon/startup.rs`
      prints nothing. Use this exact pattern; it prints line 26 today.
- [x] `grep -n "pub fn load() " -A9 src/config/load.rs | grep -c check_file`
      prints a number ≥ 1 (prints `0` today).
- [x] `grep -c 'requires a non-empty command key' src/config/load.rs`
      prints `1` (prints `2` today). The route rules have one
      implementation.
- [x] `grep -cE '"[a-z_]+\.[a-z_]+ = ' src/config/diagnostic.rs` prints a
      number ≥ 1 (prints `0` today). `locate_finds_the_key_line` has a
      real dotted-key case.
- [x] The existing `RemovedKeysError` tests and the startup
      removed-keys refusal still pass, unchanged.
- [x] The four gates pass.
