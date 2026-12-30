# Bug 3 on phase-10c: before the question, a repository's link shows a secret to the model and a pipe stops the runtime

**Severity:** major
**Status:** fixed (22dabbbc, takeover)
**Filed:** 2026-12-29

## What's wrong

Both tools read `.daemoneye/factory.toml` before anyone is asked, and `factory_setup` reads `rexymcp.toml` too. They follow links and open whatever is there. Git keeps links, so a cloned repository can bring one. Tried at review in a scratch worktree of `cc221350`:

1. **A secret goes to the model.** `~/.daemoneye/etc/secrets/mcp.token` holds `Zq7v-plain-Token-93`, and the repository's `rexymcp.toml` is a link to it. `factory_setup` answers, with no panel:

   ```
   Error: rexymcp.toml is not valid TOML: TOML parse error at line 1, column 20
     |
   1 | Zq7v-plain-Token-93
   ```

   With `.daemoneye/factory.toml` as the link, `factory_setup` and `factory_start` both do the same. The filter knows only keys of a known shape. `read_file` refuses that directory, links included.
2. **A pipe stops the runtime.** With a FIFO as `.daemoneye/factory.toml`, `factory_start` waited until something wrote to it (5.0 s in the trial, for ever without a writer). A task that was to tick each 50 ms on the same runtime ticked 0 times. No keepalive goes out and no cancel is heard. `start` calls `startable` directly on the runtime's thread, with its git command (up to 30 s) and its read of every ledger. In `factory_setup` the read is off the runtime, and the call still never ends.

A link to an endless file such as `/dev/zero` would be read into memory without a limit. That was not tried.

## What should happen

What runs before the yes reads only plain files of the repository, up to a size, and what it says about one that does not parse quotes nothing from outside the repository. Neither tool holds up the runtime: the work before the question is off it and under the keepalive, as `set_up` does it. `read_checkout_file` (`src/factory/checkout_file.rs`) has the rules for the file, and the executor's probe already reads `rexymcp.toml` through it.

## Root cause

`load_factory_repo` (`src/config/factory_repo.rs:335`) and `proposed_config` (`src/factory/setup.rs`) use `std::fs::read_to_string`, and pass on the TOML error, which quotes the line. Until this phase only a person's own command reached them. `start` (`src/daemon/executor/dispatch_factory.rs:334`) calls `startable` outside `off_runtime`.

## Definition of done

- [x] `a_link_in_a_repository_shows_no_secret` in `src/daemon/executor/dispatch_factory_tests.rs` passes for both files and both tools. (Tried at review: it fails for all three cases above.)
- [x] `a_pipe_in_a_repository_holds_nothing_up` passes: with a FIFO as `.daemoneye/factory.toml`, both tools answer with an error within a few seconds. (Tried at review for `factory_start`: it fails.)
- [x] `startable` before the question runs off the runtime's threads and under the keepalive.
- [x] The two red runs are in the Update Log.
