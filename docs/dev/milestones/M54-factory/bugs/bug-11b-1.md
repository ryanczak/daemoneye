# Bug 1 on phase-11b: in a cloud sandbox a takeover's changes never come back

**Severity:** major
**Status:** fixed
**Filed:** 2026-12-30

## What's wrong

`bring_out` (`src/daemon/factory/executor_box.rs:259`) builds its argv by hand: `let copy = ["cp", &from, &to.to_string_lossy()].map(String::from);`. For a sandbox `de-cloud-factory-*` that lacks the global `--cloud`, so `sbx` asks the local daemon for a sandbox that it does not have.

Until this phase only the executor used it, and that sandbox is always local. `FollowsWorktree::take_back` (`src/daemon/factory/work_box.rs`) now uses it for a takeover, which can be in the cloud (behaviour 1). There every change of every command is dropped, a formatter's or a generator's included.

Tried in a scratch worktree: the fixture of `work_box_tests.rs` with a cloud profile, over a fake `sbx` that refuses a call that names `de-cloud-*` without `--cloud`:

```
LOCAL CALL ON CLOUD NAME: ["cp", "de-cloud-factory-r1:/tmp/76bcf191-….bundle", "/tmp/.tmpAZWjlC/work/work.bundle"]
$ echo ONE > one
   -> Ok((Some(0), "\n[factory: what this command changed did not come back into the worktree, and is dropped before the next one: ERROR: no such sandbox]\n"))
one = Some("one\n")
```

The installed `sbx` (v0.57.0) says the same of such a call: `error: sandbox 'de-cloud-factory-nope' not found`, exit 1. No cloud sandbox was made for this review.

## What should happen

Behaviours 1 and 3: a takeover works in a local or a cloud sandbox, and what its commands change comes back. The README says it too: "The gates and the agents' commands can use cloud sandboxes".

## Root cause

Every other argv that names a sandbox comes from a builder in `src/shell/`, which puts `cloud_first` in front. This one does not. No test sees it: `FakeSbx` strips a leading `--cloud` and does not miss it, and `work_box_tests.rs` has only local sandboxes.

## Definition of done

- [x] A test runs a takeover's command in a sandbox `de-cloud-factory-*` over a fake `sbx` that refuses a call that names one without `--cloud`. The change is in the worktree afterwards. (At review it is not, as above.)
- [x] No call of a whole takeover step in a cloud sandbox names it without `--cloud`.
