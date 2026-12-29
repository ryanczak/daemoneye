# Bug 2 on phase-08a: the API key stays on disk when a cut-off dispatch cannot start again

**Severity:** major
**Status:** fixed (07d099ac, takeover)
**Filed:** 2026-12-28

## What's wrong

`<step dir>/rexymcp.toml` holds the model's API key. Only `end_dispatch` removes it (`src/daemon/factory/role_runner/dispatch.rs`), and a step that ends in its setup or at the daily cap never gets there. After a daemon that died during a dispatch, the file of the cut-off try is still there. When the rerun then parks, the step has ended, the next try has another directory, and no code looks at the old file again.

Measured, with `p01-dispatch-1/rexymcp.toml` left by the crash, for a rerun stopped by the daily cap and for one that finds no `rexymcp` on the `PATH`:

```
key file left: true
next: Dispatched { status: Complete }
key file left after: true
```

The mode is 0600 and the directory's is 0700, so other users cannot read it. But the key stays for as long as the run's record does, also after it is changed in `config.toml` or the run is finished, and each later executor runs as the same user.

By reading only: a `write_private` that fails half way, on a full disk, leaves what it wrote in the same way. So does a rerun after `executor_model` was taken out of the config, because `own_config` is then `None`.

## What should happen

"The file is removed when the step ends."

## Root cause

The removal hangs on a dispatch that got through its setup, and on that setup having written the file itself.

## Definition of done

- [x] `a_dispatch_that_cannot_start_leaves_no_key` in `src/daemon/factory/role_runner/dispatch_tests.rs` passes: with a `rexymcp.toml` left in the step's directory, a rerun stopped by the daily cap, one that finds no `rexymcp`, and one without `executor_model` each leave no such file. It fails on `3aca8a4f`.
- [x] The repository's own `rexymcp.toml` is still left where it is.
