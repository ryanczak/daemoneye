# Bug 1 on phase-06b: a multibyte job id panics the workspace check, and so the daemon's start

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

### 1. The short id is a byte slice of a string read from the file

`src/daemon/workspace_check.rs:332`:

```rust
let id8 = &job.id[..8.min(job.id.len())];
```

`job.id` comes from `schedules.json`, which the user can edit, so it
can hold any string. When byte 8 falls inside a multibyte character,
the slice panics. The reviewer ran the same expression on the id
`aéééé` (9 bytes; `é` is 2) in a scratch program:

```
thread 'main' (944629) panicked at slice.rs:1:58:
end byte index 8 is not a char boundary; it is inside 'é' (bytes 7..9 of string)
```

`check_workspace` runs in `validate_and_init_config`
(`src/daemon/startup.rs:149`), at reload (`src/daemon/server/mod.rs:155`),
in `doctor` (`src/cli/doctor_config.rs:13`) and in `config check`. So a
script job with such an id, with the sandbox enabled and a no-network
profile, stops the daemon from starting. The workspace check must never
refuse the start (M46 05b, PE 2026-12-05).

The repo fixed this exact mistake once already (bug-10-1). See
`loaded_zero_interval_job_with_a_short_id_does_not_panic` in
`src/scheduler.rs:1628`, whose comment reads: "A hand-edited store can
hold any id: the load-time warning must not byte-slice it." No new test
covers it here.

### 2. Minor (fix in the same pass)

- **The parse-failure path has no test.** Required behaviour 1 says a
  `schedules.json` that does not parse gives one `Warning` naming the
  file, and the rest of the check carries on. No test writes a bad file.
- **The default profile is looked up under a display string.**
  `src/daemon/workspace_check.rs:326` sets `profile_name` to
  `"the default sandbox"` when the placement is `Sandbox(None)`, and
  line 329 then calls `profile_for(&cfg.sandbox, Some(&profile_name))`.
  That works only because no profile has that name. A quoted
  `[sandbox.profile."the default sandbox"]` would be picked instead of
  the default. The phase's Facts say to call
  `profile_for(&cfg.sandbox, name.as_deref())` with the placement's own
  name.

## What should happen

The warning names the job by the first 8 **characters** of its id
(Required behaviour 1). Any id is safe, including one shorter than 8
characters or one holding multibyte characters. No input file can make
the check panic. The profile lookup uses the placement's name (`None`
for the default), and the display string is used only in the message.

## Root cause

The id is cut by byte index, not by character. The display name and the
lookup key share one variable.

## Definition of done

- [x] A test `workspace_survives_a_multibyte_job_id` in
      `workspace_check.rs`'s `mod tests`. It writes to
      `Config::schedules_path()` a store holding one pending, `inherit`
      script job whose `id` is `aéééé`. `ScheduledJob` is `Serialize`:
      build it with `ScheduledJob::new`, set `id`, and write
      `serde_json::to_string(&vec![job])`; create the parent directory
      first. With `sandbox_cfg()` it asserts exactly one schedules-file
      `Warning`, whose message contains `aéééé`. With the byte slice
      restored, it must fail. Its red line goes in the Update Log.
- [x] `grep -c '\[\.\.8\.min' src/daemon/workspace_check.rs` prints `0`
      (today `1`).
- [x] A test `workspace_warns_once_on_an_unparseable_schedules_file`
      writes text that is not JSON to `Config::schedules_path()`. With
      `sandbox_cfg()` it asserts exactly one schedules-file `Warning`.
      It also asserts that the other rules still reported: the `web`
      profile's unused-profile `Warning` (`is named by no agent`) is
      present.
- [x] `grep -c 'Some(&profile_name)' src/daemon/workspace_check.rs`
      prints `0` (today `1`).
- [x] The four gates pass.
