# Bug 1 on phase-09c: `log_event` never reads the installed index sink, so no process indexes its events

**Severity:** blocker
**Status:** fixed
**Filed:** 2026-12-01

## What's wrong

`install_index_sink` stores the sink in `INDEX_SINK`
(`src/events.rs:130-135`), but nothing ever reads that slot:

```
$ grep -n 'INDEX_SINK' -r src
src/events.rs:130:static INDEX_SINK: std::sync::OnceLock<fn(EventIndexEntry)> = std::sync::OnceLock::new();
src/events.rs:134:    let _ = INDEX_SINK.set(sink);
```

`log_event` (`src/events.rs:14-16`) passes `default_sink()` to
`log_event_via`. Outside tests, `default_sink()` is the
`#[cfg(not(test))]` twin (`src/events.rs:146-149`), which returns
`None`. So in the daemon and in every CLI process, `log_event_via` gets
`None` and runs no index step. `main`'s
`install_index_sink(cli::index_event_sink)` (`src/main.rs:332`) has no
effect.

Unit tests still pass because the `#[cfg(test)]` `default_sink()`
indexes inline. No test covers the non-test path.

The review reproduced it end to end. A probe test in
`tests/` booted the real daemon binary in an `IsolatedEnv`, posted one
webhook alert, stopped the daemon, and then read
`var/index/memory.db`:
- at `2e93d001` (this phase): `PROBE webhook_alert lines=1 indexed_rows=-1 events_map_total=-1`.
  The index tables were never created, so the daemon indexed nothing.
- at `70e0fee0` (before the phase): `events_map_total=5`.

## What should happen

Phase doc, Required behaviour 1: "Every event is written, masked and
indexed as today. That holds in the daemon, in a CLI process (through
`main`'s sink) and in unit tests (through the `#[cfg(test)]`
fallback)." Facts §3: "`log_event` uses the installed sink", and the
`#[cfg(test)]` fallback applies only "when no sink is installed".

## Root cause

The `fn(EventIndexEntry)` in `INDEX_SINK` is the only route from
`log_event` to the index outside tests, and `log_event` never consults
it. The `cfg(not(test))` `default_sink()` returns `None`
unconditionally, instead of the installed sink.

## Minor findings (fix in the same pass)

- `src/config/load.rs` adds a new `///` comment above the
  `pub use crate::paths::{…}` re-export. Required behaviour 4 allows no
  new comments there. Remove it.
- The moved inline comment in `log_event_via` (`src/events.rs:102-104`)
  says "inline (CLI, tests) it indexes on this thread". Once the sink
  is read, make it describe what the code does. Change only that
  comment.
- `CLAUDE.md`'s `src/daemon/utils/` row names the sink as
  `memory::index::index_event`. `main` installs `cli::index_event_sink`,
  which calls `memory::index::index_event_entry`. Name the real items.

## Definition of done

- [ ] A new test, `a_daemon_indexes_the_events_it_logs`, in
      `tests/isolation.rs`:
      1. starts the daemon in an `IsolatedEnv`, with the same
         stub-and-start steps as `daemon_webhook_returns_200`;
      2. posts one webhook alert;
      3. calls `env.stop_daemon()`;
      4. opens `<root>/.daemoneye/var/index/memory.db` with `rusqlite`;
      5. asserts that `SELECT count(*) FROM events_map` succeeds and is
         at least 1.

      Run once:
      `cargo test --test isolation a_daemon_indexes_the_events_it_logs 2>&1 | grep -E '^test result:'`.
      Before the fix it must print `FAILED. 0 passed; 1 failed`. After
      the fix it must print `ok. 1 passed`. (Reviewer probe of the same
      shape: no tables at `2e93d001`, 5 rows at `70e0fee0`.)
- [ ] `log_event` uses the installed sink when there is one. The
      `#[cfg(test)]` fallback applies only when none is installed.
- [ ] All four gates pass. Lib stays **3299**; isolation goes from 13
      to **14**; integration 45; layering 10.

## Fix — 2026-12-01 (architect takeover)

- `log_event` now reads `INDEX_SINK` first and falls back to
  `default_sink()` only when nothing is installed:
  `INDEX_SINK.get().map(|sink| sink as &dyn Fn(EventIndexEntry))`, then
  `.or_else(default_sink)`.
- The new test `a_daemon_indexes_the_events_it_logs` in `tests/isolation.rs`:
  - **Red**, before the fix:
    `panicked at tests/isolation.rs:313:10` ("events_map exists: the
    daemon indexed its events"), with
    `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 14 filtered out`.
  - **Green**, after it:
    `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 14 filtered out`.
- The three minor findings are fixed:
  - the new `///` comment above `config/load.rs`'s re-export is removed;
  - `log_event_via`'s moved inline comment now describes the sink, the
    writer and the inline fallback;
  - CLAUDE.md and `events.rs`'s `//!` header name the real sink,
    `cli::index_event_sink`, which calls `memory::index::index_event_entry`.
