# Phase 03b2 — config-units-rest: the retention durations and the byte sizes

**Milestone:** M46 — Configuration management
**Status:** todo
**Drafted:** 2026-12-05
**Depends on:** 03b1 (done)
**Estimated diff:** about +350 / −150 lines
**Tags:** language=rust, kind=refactor, size=m

## Status history

## Goal

Phase 03b1 added `ConfigDuration` (`src/config/units.rs`) and the renamed-key
refusals (`RENAMED_KEYS` in `src/config/load.rs`), and converted nine keys.
This phase converts the rest the same way. It also adds a byte-size type,
`ByteSize`.

| Old key | New key | Type | Default |
|---|---|---|---|
| `sessions.archive_retention_days` | `sessions.archive_retention` | duration | `"0s"` (keep forever) |
| `sessions.log_retention_days` | `sessions.log_retention` | duration | `"0s"` |
| `events.retention_days` | `events.retention` | duration | `"90d"` |
| `retention.pane_log_retention_days` | `retention.pane_log_retention` | duration | `"7d"` |
| `retention.mailbox_retention_days` | `retention.mailbox_retention` | duration | `"7d"` |
| `webhook.dedup_window_secs` | `webhook.dedup_window` | duration | `"5m"` |
| `logging.log_max_bytes` | `logging.log_max_size` | size | `"5MiB"` |
| `sandbox.limits.memory` | (same name) | size | `"1GiB"` (today `"1g"`) |

Every default keeps today's value. Every old name is refused at load,
and the refusal names its new spelling (README decision 3).
`sandbox.limits.memory` keeps its name. Its old sbx-style values (`"1g"`,
`"512m"`) become a load `Error` that shows the new form.

Design: `docs/design/m46-config.md` § 3.1, "Units are types".

## Required behaviour

1. **`ByteSize`** goes in `src/config/units.rs`, beside `ConfigDuration`,
   and is re-exported from `mod.rs`. No new dependency.
   - **It holds a `u64` byte count.** `get()` returns it, and
     `ByteSize::from_bytes(n)` builds one.
   - **`FromStr` parses `<digits><unit>`, with no spaces.**
     - The units are `B`, `KiB`, `MiB`, `GiB` and `TiB`, case-sensitive
       (powers of 1024).
     - `0B` is valid.
   - **Anything else is an error:**
     - a bare number;
     - a decimal;
     - `kb` / `MB` / `g`, or another unit;
     - overflow.

     The message is
     ``invalid size `…`: expected a number and a unit, such as "512MiB" or "1GiB"``.
   - **`Display`** writes the largest unit that divides the value
     exactly: 5 MiB is `"5MiB"`, 1536 KiB is `"1536KiB"`, and 0 is `"0B"`.
   - **Serde** works like `ConfigDuration`.
     - It accepts only a TOML string. An integer is refused with
       ``a size is a string with a unit, such as "5MiB"``.
     - The custom message reaches the 03a value-error path with the key's
       path.
2. **The six durations take `ConfigDuration`** under their new names.
   **Every consumer works on the duration itself.** That covers
   `sweep_event_segments`, `sweep_session_archives`, `sweep_session_logs`,
   `sweep_pane_logs`, `sweep_agent_mailboxes` (`src/daemon/utils/`), the
   webhook dedup checks (`src/daemon/webhook/process.rs`, `trigger.rs`)
   and `retention_warnings` (`src/daemon/utils/warnings.rs`).
   - **A sweep takes a `std::time::Duration`** instead of `retention_days:
     u32`. Zero means keep forever, as today. A non-zero value **must
     never round to zero, or to whole days.**
     - This is bug-03b1-1, which turned `"12h"` into "keep forever".
       `sweep_shell_logs` (`src/daemon/utils/mod.rs`) is the model: an
       `is_zero()` early return, then a cutoff of
       `now.checked_sub(retention)`.
   - **`sweep_event_segments` works on dated (daily) segment files.** A
     segment is deleted when its day is older than the date of
     `now − retention`, the same rule as today for whole days. A sub-day
     retention keeps today's and yesterday's segments at most. It never
     deletes today's segment and never keeps everything.
   - **`retention_warnings`** still warns when `sessions.archive_retention`
     is zero. Its `config_key` is the new name.
3. **The two sizes take `ByteSize`.**
   - **`logging.log_max_size`.**
     - `rotate_log_file` receives `.get()`, the same byte count as
       today.
   - **`sandbox.limits.memory`** (`src/config/sandbox.rs`).
     - The sbx argv (`CreateShape::from_profile` and the `--memory`
       argument in `src/shell/sbx.rs`) renders the size in sbx's syntax:
       whole GiB → `"<n>g"`, otherwise whole MiB → `"<n>m"`.
     - Today's default, `"1g"`, still reaches sbx as `"1g"`.
     - A memory size that is not a whole number of MiB, or is zero, is an
       `Error` diagnostic at `sandbox.limits.memory`. Its message is
       ``sandbox.limits.memory must be a whole number of MiB, at least
       1MiB``. Put it with the other `[sandbox]` diagnostics.
4. **The renames go into `RENAMED_KEYS`** (`src/config/load.rs`).
   - There are seven rows: the six durations and `log_max_bytes`.
   - Each entry names its value kind, so the message says either
     ``which takes a duration such as "7d"`` or
     ``which takes a size such as "5MiB"``.
   - Every refusal still contains `was renamed in`, so it is a
     `RemovedKeysError`, and it is reported once.
5. **Docs, seeds and strings follow the new names and types:**
   - `assets/etc/config.toml`;
   - `assets/memory/knowledge/config-reference.md` (each row's name, its
     type, `duration` or `size`, and its default);
   - the `README.md` configuration tables;
   - the `config_key` and `note` strings in `src/config/lifecycle.rs`;
   - the `sessions.archive_retention_days` comment in `src/config/load.rs`;
   - test fixtures that write an old name.

   `tests/doc_truth.rs` cross-checks the config reference.
   **Do not edit `docs/architecture.md`**; it is fixed at the milestone
   close.

## Tests (names; you write the bodies)

In `src/config/units.rs`'s `#[cfg(test)]` module:

- `size_parses_every_unit`:
  - `"0B"`, `"512B"`, `"4KiB"`, `"5MiB"`, `"1GiB"` and `"2TiB"` each give
    the exact byte count.
- `size_refuses_malformed_values`:
  - `"5"`, `""`, `"5MB"`, `"5mib"`, `"1g"`, `"1.5GiB"`, `"5 MiB"`, `"-1B"`
    and an overflow are each refused;
  - each `Err` message contains `invalid size`.
- `size_displays_with_the_largest_exact_unit`:
  - 0 → `0B`;
  - 5 MiB → `5MiB`;
  - 1536 KiB → `1536KiB`;
  - 1 GiB → `1GiB`;
  - parsing the `Display` form gives back the same value.

In `src/config/sandbox.rs`'s tests:

- `sandbox_memory_renders_in_sbx_syntax`:
  - `"1GiB"` → `"1g"`;
  - `"512MiB"` → `"512m"`;
  - `"1536MiB"` → `"1536m"`.
- `sandbox_memory_must_be_whole_mib`:
  - `memory = "1536KiB"` gives an `Error` at `sandbox.limits.memory`;
  - `memory = "1g"` gives an `Error` whose message contains
    `invalid size`.

In `src/daemon/utils/sweep_tests.rs`, using the HOME and backdating
pattern of `shell_log_retention_under_a_day_sweeps`:

- `pane_log_retention_under_a_day_sweeps`:
  - a 13 h old pane log, with `"12h"`, is removed.
- `mailbox_retention_keeps_partial_days`:
  - with `"36h"`, a 30 h entry is kept and a 40 h entry is removed.
- `session_log_retention_under_a_day_sweeps`:
  - an inactive session log 13 h old, with `"12h"`, is removed.

In `src/config/load.rs`'s renamed-key tests:

- `every_renamed_key_is_refused` keeps passing over the larger table,
  with no new test needed.
- `renamed_size_key_names_its_unit`:
  - `[logging] log_max_bytes = 5242880` gives one `Error` in total;
  - its message contains `renamed in 2.18.0 to log_max_size` and
    `a size such as`.

**Existing tests.**
- Fixtures move to the new names.
- The sweep tests take a `Duration` where they passed days (`days(7)`;
  `Duration::ZERO` for keep-forever), with their assertions unchanged.
- No test is deleted or weakened.

## Acceptance criteria

- The four gates pass:
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste their `test result:` lines into an `(evidence)` entry. Never
  paste per-test `… ok` lines.
- `cargo test --lib -- size_ sandbox_memory_ pane_log_retention_under_a_day_sweeps mailbox_retention_keeps_partial_days session_log_retention_under_a_day_sweeps renamed_size_key_names_its_unit`
  runs 9 tests, and all pass. It runs 0 today. Run it once.
- **Red evidence:** temporarily truncate the retention to whole days
  inside `sweep_pane_logs`, run
  `cargo test --lib -- pane_log_retention_under_a_day_sweeps` once, paste
  its failure line, and then restore the code.
- `grep -rnE "pub (archive_retention_days|log_retention_days|retention_days|pane_log_retention_days|mailbox_retention_days|dedup_window_secs|log_max_bytes):|pub memory: String" src/config/`
  prints nothing. Run it once.
- `grep -rnE "retention_days: u32" src/daemon/utils/` prints nothing.
  Run it once.
- `grep -rnE "86_?400\)? as u32|/ 86_?400" src/daemon/utils/ src/daemon/startup_tasks.rs`
  prints nothing. Run it once. (The `age_secs / 86_400` in
  `knowledge/shell.rs` formats an age and is not a retention.)
- `grep -cE "_retention_days|dedup_window_secs|log_max_bytes" assets/etc/config.toml assets/memory/knowledge/config-reference.md`
  prints `0` for both. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md`
  prints nothing. Run it once.
- **Closed file list:**
  - `src/config/units.rs`, `mod.rs`, `types.rs`, `sandbox.rs`, `load.rs`
    and `lifecycle.rs`;
  - `src/daemon/utils/mod.rs`, `event_log.rs`, `warnings.rs` and
    `sweep_tests.rs`, and `src/daemon/startup_tasks.rs`;
  - `src/daemon/webhook/process.rs` and `trigger.rs`;
  - `src/shell/sbx.rs` and `src/daemon/executor/sbx_lifecycle.rs`;
  - any other file the compiler names, and test fixtures that write an
    old name (name each in the Update Log);
  - `assets/etc/config.toml`,
    `assets/memory/knowledge/config-reference.md` and `README.md`;
  - this doc.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** add `ByteSize` to `src/config/units.rs`.
  - **Edit order:**
    1. `ByteSize` and its tests;
    2. one key at a time: change the field, run `cargo build`, and fix
       every line the compiler names before the next key;
    3. the `RENAMED_KEYS` rows;
    4. the sweep tests;
    5. the fixtures (`cargo test --lib` finds them);
    6. the docs.
  - Then an edit at least every 8 turns.
  - Work compiler-first. Do not survey callers or search git history.
  - Never use `sed -i`; use the edit tools.
  - The post-write lint hook strips imports that only tests use, so
    gate test-only imports with `#[cfg(test)]`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–4 and the tests. Done when
   `cargo build` passes and the acceptance criterion's `cargo test --lib`
   command runs 9 tests, all passing.
3. **Docs and fixtures.** Required behaviour 5. Done when
   `cargo test --test doc_truth` and `cargo test --lib` pass.
4. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree, and capture the red evidence.
5. **Capture the evidence.** Done when the `(evidence)` entry is
   written.

## Authorizations

- Renaming the seven keys, retyping `sandbox.limits.memory`, and refusing
  the old names and values. The PE approved the design ("Units are
  types") and README decision 3 on 2026-12-04.
- Changing the sweep functions' signatures to take a `Duration`.
- Editing `README.md` for these keys.

## Out of scope

- The sandbox profile's `ttl` (phase 04a moves it into `cloud`).
- Tool-call arguments with unit suffixes. They are AI tool parameters,
  not config.
- `docs/architecture.md` (the milestone close, with the PE's approval).
- New dependencies.

## Update Log

<!-- entries appended below this line -->
