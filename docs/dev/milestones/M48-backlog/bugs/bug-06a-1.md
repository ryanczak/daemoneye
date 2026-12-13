# Bug 1 on phase-06a: `update_schedule`'s history call names `id`, so it never re-dispatches

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

### 1. The history call does not match the tool's schema

`update_schedule` takes `job_id` (Required behaviour 2; the `ToolDef`
at `src/ai/tools/defs.rs:246` and `UpdateScheduleArgs` at
`src/ai/tools/args.rs:164` both say `job_id`). But
`PendingCall::to_tool_call` writes its arguments as `id`
(`src/ai/types/pending_wire.rs:112`):

```rust
CallKind::Schedule(ScheduleCall::UpdateSchedule { job_id, sandbox }) => {
    json!({ "id": job_id, "sandbox": sandbox })
}
```

The arm was copied from `cancel_schedule` / `delete_schedule`, whose
schema parameter really is `id`. `to_tool_call` builds the assistant's
`tool_calls` in the history every later request sends
(`src/daemon/stream/conversation_helpers.rs:659`,
`src/daemon/ghost/turn_helpers.rs:586`). So after one
`update_schedule`, the model is shown a call it made with arguments
its own schema does not accept. If it copies that shape, the next
`update_schedule` fails to parse.

A reviewer probe, a temporary test in
`src/ai/tools/dispatch_schedule_tests.rs` (since removed), parsed
`{"job_id": "…01", "sandbox": "host"}` with `dispatch_tool_event`,
took `to_tool_call()` and dispatched its arguments again. It printed:

```
HISTORY ARGS: {"id":"00000000-0000-0000-0000-000000000001","sandbox":"host"}
thread 'ai::tools::dispatch::schedule_tests::reviewer_probe_history_round_trip' (839537) panicked at src/ai/tools/dispatch_schedule_tests.rs:51:5:
history call does not re-dispatch: None
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4265 filtered out; finished in 0.00s
```

No existing test catches this. `dispatch_roundtrip_all_tools` and
`every_tool_dispatches_under_its_own_name` parse from `minimal_args`
and never serialize back.

### 2. Minor (fix in the same pass)

- `src/scheduler.rs:167`: `pub fn ActionOn::eq_describe` is new
  production surface that only tests call (`scheduler.rs:940`,
  `schedule.rs:1406`). Compare the `describe()` strings in the tests.
  Do not add a production helper for a test's comparison.
- Criterion 1 says "each refusal test asserts an empty client output
  (no prompt) and an unchanged store". Three refusal tests don't check
  the stored job: `update_schedule_refuses_a_non_script_job` and
  `update_schedule_refuses_a_ghost_job` check nothing in the store, and
  `update_schedule_refuses_from_a_ghost_session` checks only
  `store.list().len()`.
- `src/ai/tools/args.rs` was edited outside the closed file list, and
  no Update Log reason was logged. The edit itself is right: `dispatch::<T>`
  needs an args struct, and that is where they live. Log the reason.

## What should happen

The history call carries the arguments exactly as the tool's schema
names them (`job_id`, `sandbox`), so it round-trips through
`dispatch_tool_event` to the same `UpdateSchedule` call. This is the
same contract `invalid_args_pending_call_keeps_the_raw_call`
(`src/ai/types/pending.rs`) holds for a bad call: history shows the
call as the model made it.

## Root cause

The `pending_wire.rs` arm was written beside `CancelSchedule`'s and
took its `"id"` key. The parse side used the new `job_id` name. No
test serializes an `update_schedule` call back to the wire.

## Definition of done

- [x] A test `update_schedule_history_round_trips` in
      `src/ai/tools/dispatch_schedule_tests.rs`. It parses an
      `update_schedule` call, takes `to_tool_call()`, dispatches those
      arguments again, and asserts the same `job_id` and `sandbox`
      come back. With the `"id"` key restored, it must fail, and the
      red line goes in the Update Log as the run printed it.
- [x] `grep -c '"id": job_id, "sandbox"' src/ai/types/pending_wire.rs`
      prints `0` (today `1`).
- [x] `grep -rn eq_describe src` prints nothing (today 3 lines).
- [x] Each of `update_schedule_refuses_a_non_script_job`,
      `update_schedule_refuses_a_ghost_job` and
      `update_schedule_refuses_from_a_ghost_session` asserts the stored
      job's `sandbox` is unchanged (criterion 6 in the phase doc).
- [x] An Update Log line gives the reason for the `args.rs` edit.
- [x] The four gates pass, and `src/ai/tools/dispatch_tests.rs` stays
      at its allowlisted 2034 test lines.
