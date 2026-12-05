# Bug 1 on phase-02b: a removed key is still reported twice

**Severity:** major
**Status:** closed (2026-12-05, architect takeover)
**Filed:** 2026-12-05

## What's wrong

1. **Every removed key gives two `Error` diagnostics, not one.** Required
   behaviour 1 says "Each is reported once", asks the executor to check
   the whole-table case, and to make the duplicate drop work if it does
   not. The Update Log says it works ("both collapse to the one
   removed-key diagnostic"). It does not. On `9c101da7`, `daemoneye
   doctor` run against a temp `HOME` whose `config.toml` is a valid
   `[models.default]` plus one removed key reports `config: 2 errors`
   for each of these keys:
   - `[execution]\nbackend = "pty"`:
     `config.toml:1:2: error: unknown field `execution`, expected one of
     `ai`, `models`, …` and then `error: execution: [execution] was
     removed in 2.18.0. …`
   - `[daemon]\ntmux_session = "x"`:
     `config.toml:2:1: error: unknown field `tmux_session`, there are no
     fields` and then `error: daemon.tmux_session: [daemon] tmux_session
     was removed in 2.18.0. …`
   - `[sandbox]\nruntime = "docker"` (a 2.17.0 key): the same pair. So
     the shared mechanism from phase 02a has the same fault.

   The tests did not catch it. `execution_table_is_a_removed_key` and
   `tmux_session_is_a_removed_key` (`src/config/load.rs`), and 02a's
   `removed_key_is_reported_once` (`src/config/unknown_key.rs`), count
   only the diagnostics whose **path** matches the removed key. The
   duplicate has an empty path, so they never see it.

2. **Minor: a wrong comment** (`src/config/handle.rs`, above
   `RESTART_ONLY_SECTIONS`). It reads "binding, sandbox creation and the
   shells substrate all latch at startup". `shells` is not a restart-only
   section; the list is `daemon`, `webhook`, `sandbox`.

3. **Minor: a vacuous assertion** (`reload_carries_the_reports_warnings`,
   `src/config/handle.rs`). The old assertion checked the warning's
   Display text (`tmux.contains("tmux_session is ignored")`). The
   replacement is `assert!(!pricing.is_empty(), …)` on a string that was
   just found by `w.contains("pricing")`, so it cannot fail. It should
   check the pricing warning's own wording, as the old one did.

## What should happen

1. A config holding one removed key yields exactly **one** diagnostic for
   it: the removed-key `Error`, with its key path and its `was removed
   in` message. This holds for a whole table (`execution`), a key
   (`daemon.tmux_session`) and the 2.17.0 keys. Serde's unknown-field
   error for the same key is not reported in any form, with a path or
   without one. Phase spec, Required behaviour 1; design
   `docs/design/m46-config.md` § 3.1. The load is still refused with a
   `RemovedKeysError`.
   - A key that is unknown and **not** removed still gets its
     unknown-key diagnostic with its did-you-mean. That is the 02a
     behaviour, and it must not change.
   - Any other serde error still gets its pathless error. Only a
     removed key's duplicate is dropped.
2. The comment names only the restart-only sections that exist.
3. The reload test asserts something about the pricing warning's text
   that would fail if the wrong warning were reported.

## Root cause

1. `check_config_text` (`src/config/load.rs`, the `Err(err)` arm, about
   lines 333–355) filters the unknown-key diagnostic through
   `removed_key_covers`. When that filter drops it, `unknown` becomes
   `None`. The `None` arm is meant for errors the unknown-key parser
   cannot read, and it builds a new pathless `Error` from serde's raw
   message, which is then pushed. So the duplicate drop swaps the
   duplicate's form; it does not remove it. The tests filter by path,
   so the pathless copy passes them.
2. – 3. Edits made while rewording, with nothing to check them.

## Definition of done

- [x] The doctor probe prints `config: 1 error` three times and never
      prints `unknown field`. It prints `config: 2 errors` and
      `unknown field` three times each today (checked on `b5d8d510`).
      Run once from the repo root, after `cargo build`:
      `H=$(mktemp -d) && for k in '[execution]\nbackend = "pty"' '[daemon]\ntmux_session = "x"' '[sandbox]\nruntime = "docker"'; do mkdir -p $H/.daemoneye/etc && printf "$k"'\n\n[models.default]\nprovider = "anthropic"\nmodel = "claude-sonnet-4-6"\napi_key = "k"\n' > $H/.daemoneye/etc/config.toml && HOME=$H ./target/debug/daemoneye doctor 2>&1 | grep -oE 'config: [0-9]+ errors?|unknown field'; done; rm -rf $H`
- [x] `execution_table_is_a_removed_key`, `tmux_session_is_a_removed_key`
      and `removed_key_is_reported_once` each assert that the check's
      diagnostics hold exactly one `Error` **in total**, counted over
      every diagnostic and not filtered by path. Each would fail on
      today's code, so name the red run in the Update Log.
- [x] The 02a unknown-key tests (`src/config/unknown_key.rs`) pass
      unchanged.
- [x] `grep -c "shells substrate" src/config/handle.rs` prints `0`. It
      prints `1` today.
- [x] `grep -c '!pricing.is_empty()' src/config/handle.rs` prints `0`. It
      prints `1` today.
- [x] The four gates pass.
