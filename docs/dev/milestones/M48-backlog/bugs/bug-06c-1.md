# Bug 1 on phase-06c: a `Response::ScheduleSetSandbox` variant nothing sends

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

Commit `2e093fb7` adds `ScheduleSetSandbox` to **both** wire enums in
`src/ipc.rs`:

- `Request::ScheduleSetSandbox { job_id, sandbox }` at `src/ipc.rs:169`,
  which the phase asked for;
- `Response::ScheduleSetSandbox { job_id: String, sandbox: String }` at
  `src/ipc.rs:556`, which it did not. Its doc comment is a copy of the
  Request's ("The daemon … answers `Response::Ok` or `Response::Error`"),
  which makes no sense on a Response.

Nothing constructs, sends or matches the Response variant. The only other
reference is the kind-name arm that the compiler then demanded:

```
$ grep -rn "Response::ScheduleSetSandbox" src
src/ipc_types.rs:453:            Response::ScheduleSetSandbox { .. } => "ScheduleSetSandbox",
```

The handler (`src/daemon/server/schedules.rs:12-41`) answers with
`Response::Ok` or `Response::Error`, as the spec requires. So the Response
variant is dead wire surface. The `src/ipc_types.rs` edit, logged as a
scope deviation, exists only because of it.

## What should happen

The phase authorizes one new IPC variant: "A new IPC request variant,
`ScheduleSetSandbox`". Its scope for `src/ipc.rs` says "(the variant
only)". Once 2.20.0 ships, every wire variant is protocol surface that
peers can rely on (see the `PROTOCOL_VERSION` invariant in `CLAUDE.md`).
An unused, misdocumented Response variant should not ship.

## Root cause

The variant was added to the `Response` enum as well as the `Request`
enum, at `src/ipc.rs:552-556`. The exhaustive kind-name match in
`src/ipc_types.rs:453` then needed an arm.

## Definition of done

- [x] `grep -cE '^\s+ScheduleSetSandbox' src/ipc.rs` prints `1` (it prints
      `2` against `2e093fb7`).
- [x] `grep -rn "Response::ScheduleSetSandbox" src` prints nothing (it
      prints the `src/ipc_types.rs:453` line against `2e093fb7`).
- [x] `git diff f2ec3826 -- src/ipc_types.rs` prints nothing.
- [x] `cargo test --lib set_sandbox_reply` passes, with 6 tests.
- [x] The four gates pass.

## Also noted (nit, optional)

`set_sandbox_reply_refuses_an_unknown_job`
(`src/daemon/server/schedules.rs:102-113`) seeds a `nightly` job but does
not assert that its sandbox is unchanged. Criterion 1 says each refusal
test asserts an unchanged stored sandbox. Adding the assertion is cheap
but optional.
