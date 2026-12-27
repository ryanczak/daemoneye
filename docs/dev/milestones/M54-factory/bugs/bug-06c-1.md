# Bug 1 on phase-06c: `/factory` hides every daemon refusal behind "unexpected reply"

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-27)
**Filed:** 2026-12-27

## What's wrong

1. **The chat drops the daemon's refusal.** `cmd_factory` (`src/cli/commands/slash_factory.rs:121-140`) matches `Ok(Response::FactoryRuns { .. })`, then `Ok(reply)` with arms for `FactoryStarted` and `FactoryDone` and a catch-all:

   ```
   other => format!("✗ unexpected reply from daemon ({})", other.kind()),
   ```

   `Response::Error(message)` falls into that catch-all. So `/factory nope` shows `✗ unexpected reply from daemon (Error)` where the CLI shows `factory status refused: no factory run "nope" exists` (the executor's own live check). The same happens for a refused `/factory start` (no `factory.toml`, unknown milestone), a `/factory stop` of a finished run, and a `/factory answer` with no open park. The person never sees why their command was refused.

2. **The CLI ignores an unexpected reply.** `factory_request` (`src/cli/commands/factory.rs:93`) hands any non-`Error` reply to the subcommand's closure, and each closure prints only when the reply is the variant it expects (`if let Response::FactoryDone { .. }`, `:164`, `:180`, and the `start` / `status` closures). Any other reply prints nothing and exits 0.

## What should happen

- The phase doc: `cmd_factory` shows `render_runs` in a panel and "any other reply as a note line". A daemon refusal is a reply, and its note line carries the daemon's message, as `render_error` / `error_line` (`src/cli/commands/slash.rs:47-56`) give it for every other slash command — the analogue `cmd_shells` the phase doc names uses `render_error`.
- The CLI: the analogue the phase doc names, `run_mcp_list` (`src/cli/commands/mcp.rs:21-24`), prints `unexpected reply from daemon (<kind>)` on stderr and exits 1 for a reply it did not expect.

## Root cause

`cmd_factory` built its own reply match instead of routing the non-success replies through the shared error line, and its catch-all treats `Response::Error` as an unexpected variant. `factory_request` splits the reply handling between itself (`Error`, unreachable) and per-subcommand `if let` closures that have no else branch.

## Definition of done

- [ ] A test named `factory_reply_shows_a_daemon_refusal` exists and passes: the `/factory` reply line for `Response::Error("no factory run \"nope\" exists".into())` contains `no factory run "nope" exists` and does not contain `unexpected reply`. `grep -rhoE 'fn factory_reply_shows_a_daemon_refusal\b' src | wc -l` prints 1 (prints 0 on the current tree).
- [ ] With the `/factory` reply handling's `Response::Error` case removed (so the error falls to the unexpected-reply line again), `cargo test --lib factory_reply_shows_a_daemon_refusal` fails; restored, it passes. Both `test result:` lines are pinned in a new Update Log entry.
- [ ] In the CLI, a reply that is neither `Error` nor the subcommand's expected variant prints `unexpected reply from daemon (<kind>)` on stderr and exits 1. `grep -c 'unexpected reply from daemon' src/cli/commands/factory.rs` prints at least 1 (prints 0 on the current tree).
- [ ] All four gates pass.
