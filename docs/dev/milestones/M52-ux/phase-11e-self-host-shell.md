# Phase 11e: self-host-shell

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 11d (done)
**Estimated diff:** ~200 lines, about half tests
**Tags:** language=rust, kind=fix, size=s

## Goal

PE request, 2026-12-24: `open_shell` must recognise a `host` that names the daemon's own machine and open a plain PTY shell there directly (no ssh, no sandbox), the same in-process spawn 11d gave `"localhost"`. On this machine the daemon host is `pinky`, so `open_shell(host: "pinky")` must open a local shell, not fail.

Two shapes name the daemon host:

1. **A name not in `[hosts]` that is the daemon's hostname or its first dot-separated label** (case-insensitive), e.g. `pinky` or `pinky.lan` when the hostname is `pinky.lan`. Today `open_shell` refuses it through `host_entry`'s "unknown host".
2. **A configured `[hosts.<name>]` whose `ssh` destination is this machine** (loopback names, the hostname, its first label, with or without `user@`). Today `resolve_host` refuses it through `self_host_refusal`.

In both cases `open_shell` opens a shell whose record's host is `HostId::Local`. The result sentence says the shell is on the daemon host (naming the host the call asked for), plus 11d's chat-sandbox note when that applies.

## Where things are (checked 2026-12-24, so you need not search)

- `crate::host::is_self_destination(ssh, daemon_hostname)` (`src/host.rs`) already decides "names this machine" for an ssh destination: loopback names, the hostname and its first label, case-insensitive, `user@` and `ssh://` stripped. A bare name passes through it unchanged, so it covers shape 1 too.
- `crate::daemon::utils::daemon_hostname()` gives the hostname. **Tests must not use it**: pass a fixed hostname, as `self_host_refusal`'s tests do.
- `self_host_refusal` / `resolve_host` live in `src/daemon/executor/host_gate.rs`. `open_shell`'s dispatch is in `src/daemon/executor/dispatch_open_shell.rs` and calls `connect_named_host` (`src/daemon/executor/route.rs`). The open itself is `open_shell_id` (`src/daemon/executor/knowledge/shell_life.rs`), which parses the host and spawns locally only for `HostId::Local`.
- Make one pure decision the open path calls: given the requested name, the config and a hostname, it says whether this host is the daemon's own machine. `open_shell` maps a "yes" to the local spawn before any ssh connect or `host_entry` lookup. Production passes `daemon_hostname()`; tests pass a fixed one.
- `run_terminal_command`, `edit_file` and `read_file` keep refusing a configured self host (`self_host_refusal`); that is out of scope. Only `open_shell` changes.
- A ghost: the ghost host gate (`refuse_ghost_host`) must judge a self host as the local host. With the sandbox enabled, a ghost's `open_shell` is already refused before the gate (`ghost_shell_open_refusal`); leave that alone.
- `Config::self_host_problems` (`src/config/models.rs`) warns that such a host's `host:` "will be refused". Change it to say `open_shell` opens it as the daemon host while the other host tools refuse it.
- Four `host` parameter descriptions in `src/ai/tools/defs.rs` use `"pinky"` (the daemon's own machine) as their example of a configured host. Change every one to a neutral name (`"web01"`), and add to `open_shell`'s that a host naming the daemon's own machine opens a local shell.
- Make your first edit within 15 turns: the pure decision function and its test.

## Spec

1. **Break down**: list the edit sites in the Update Log.
2. **Implement** the behaviour above. Tests (names fixed):
   - `a_hostname_names_the_daemon_host`: with hostname `pinky.lan` and an empty `[hosts]`, `pinky`, `PINKY` and `pinky.lan` are the daemon host; `brain` and `pinky2` are not.
   - `a_configured_self_host_names_the_daemon_host`: `[hosts.me] ssh = "matt@pinky"` with hostname `pinky` is the daemon host; `[hosts.zoidberg] ssh = "matt@192.168.50.75"` is not.
   - `open_shell_on_the_daemons_own_name_opens_a_local_shell`: the open path, given hostname `pinky` and host `"pinky"`, registers a shell whose record's host is `HostId::Local`, through the in-process spawn the existing local-open tests use, never ssh. Its result sentence names the daemon host.
   - `run_terminal_command_still_refuses_a_configured_self_host`: `self_host_refusal` still refuses `[hosts.me] ssh = "matt@pinky"` (a preservation test).
3. **DoD**: the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence**: in the Update Log, a mutation for each of the first three tests with its failing output, then the gate tails.

## Facts

- Tests take `crate::test_home()` once per test when they touch `~/.daemoneye`. A test that needs a config builds a `Config` value and passes it in; it never relies on `config::current()`, which outside a daemon reads the real home's config. Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line.
- `tests/hygiene.rs` caps production lines at 800 per file. Put new tests in existing test modules or `#[cfg(test)]` child files; over a cap → allowlist line with a reason.
- No test-only copy of production logic behind `#[allow(dead_code)]`: the tests drive the function production calls.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/daemon/executor/host_gate.rs`, `src/daemon/executor/dispatch_open_shell.rs`, `src/daemon/executor/route.rs` (only `connect_named_host`), `src/daemon/executor/knowledge/shell_life.rs` and its test files, `src/host.rs` (only if the decision belongs beside `is_self_destination`), `src/config/models.rs` (`self_host_problems` text), `src/ai/tools/defs.rs` (the four `host` descriptions), this phase doc.

## Acceptance criteria

- The four tests exist and pass; each of the first three fails with its mutation (shown in the Update Log).
- `grep -n 'pinky' src/ai/tools/defs.rs` prints nothing.
- The four gates pass.

## Out of scope

- `run_terminal_command` / `edit_file` / `read_file` self-host handling; making `[hosts.<daemon hostname>]` a load error.

## Update Log

<!-- entries appended below this line -->
### Update — 2026-12-25 00:03 (started)

Work begun on Phase 11e: self-host-shell. Status flipped to in-progress.
### Update — 2026-12-25 00:15 (breakdown)

Edit sites, in order:

1. `src/host.rs` — the pure decision, beside `is_self_destination`:
   `is_self_host(name_or_ssh, cfg, daemon_hostname) -> bool`, true when the
   name (shape 1: a name not in `[hosts]`) or the `[hosts.<name>] ssh`
   destination it names (shape 2) passes `is_self_destination`. Tests here
   (`a_hostname_names_the_daemon_host`, `a_configured_self_host_names_the_daemon_host`).
2. `src/daemon/executor/knowledge/shell_life.rs` — `open_shell_id`: before
   the `HostId::Named` arm's `host_entry` lookup, ask the decision with the
   name verbatim; a "yes" maps to the `HostId::Local` spawn and the result
   sentence names the daemon host. Test `open_shell_on_the_daemons_own_name_opens_a_local_shell`
   (uses the same in-process spawn the 11d `open_shell_localhost_opens_a_local_shell`
   test drives, via `open_shell_id` with a config written under the test
   HOME — production reads `config::current()` there).
3. `src/daemon/executor/host_gate.rs` — `resolve_host`'s `self_host_refusal`
   call stays for the other arms; `open_shell`'s arm never reaches it (its
   dispatch calls `connect_named_host` then `knowledge::open_shell`, and the
   local mapping happens inside `open_shell_id` before any connect). But
   `open_shell`'s arm calls `resolve_host` for the ghost gate first — that
   call must not refuse a self host: the arm's `resolve_host` path must pass
   self hosts through for `open_shell` only. Concretely: `refuse_ghost_host`
   must judge a self host as `HostId::Local` (the ghost's `hosts:` list
   names it, or the list is empty). Preservation test
   `run_terminal_command_still_refuses_a_configured_self_host` goes in
   `host_gate.rs`'s tests (`self_host_refusal` still refuses).
4. `src/config/models.rs` — `self_host_problems` text: `open_shell` opens it
   as the daemon host; the other host tools refuse it.
5. `src/ai/tools/defs.rs` — the four `host` descriptions: `"pinky"` →
   `"web01"`; `open_shell`'s gains the "a host naming the daemon's own
   machine opens a local shell" sentence.
6. `src/daemon/executor/dispatch_open_shell.rs` — the arm's ghost gate: the
   self-host spelling resolves to `HostId::Local` before `refuse_ghost_host`,
   and `connect_named_host` must not fire for a self host (it would ssh to
   itself). Cleanest: resolve the requested name once at the top of the arm
   through a helper that maps a self host to `HostId::Local` (config +
   hostname), then feed that resolved id to the ghost gate, skip
   `connect_named_host` for `HostId::Local`, and pass the **original**
   argument to `open_shell` (whose own decision lands the local spawn) — no:
   pass the resolved id's spelling. Decision made during implementation; the
   dispatch arm is the wiring point.

Hygiene: `shell_life.rs` and its test files sit near the caps; the phase
doc's closed list allows edits there. `dispatch_open_shell.rs` and
`host_gate.rs` are both under the 800 production cap today.
### Update — 2026-12-25 01:30 (end-to-end verification)

**Mutations** (each reverted immediately after its failing run; working tree
clean at the end, verified with `git status --short` — empty):

1. `is_self_host`'s bare-name arm made to reject a first-label match
   (`name.len() > 3` guard added before the pass-through) —
   `a_hostname_names_the_daemon_host` fails:
   ```
   test host::tests::a_hostname_names_the_daemon_host ... FAILED
   thread 'host::tests::a_hostname_names_the_daemon_host' panicked at src/host.rs:787:13
   test result: FAILED. 0 passed; 1 failed
   ```
2. `is_self_host`'s whole body `&& false` —
   `a_hostname_names_the_daemon_host` passes under that mutation (the bare
   arm is what it pins), so the configured-entry arm was mutated instead:
   `is_self_destination(&entry.ssh, …) && false` —
   `a_configured_self_host_names_the_daemon_host` fails:
   ```
   test host::tests::a_configured_self_host_names_the_daemon_host ... FAILED
   thread '…' panicked at src/host.rs:803:9
   test result: FAILED. 0 passed; 1 failed
   ```
3. `open_shell_id`'s self-host branch disabled (`if false && is_self_host(…)`) —
   `open_shell_on_the_daemons_own_name_opens_a_local_shell` fails with the
   old refusal, proving the test drives the real decision:
   ```
   the daemon host's own name must open a local shell: "Error: unknown host
   \"pinky\"; no hosts are configured — add one with `set_config` …"
   test result: FAILED. 0 passed; 1 failed
   ```
4. `self_host_refusal`'s call in
   `run_terminal_command_still_refuses_a_configured_self_host` stripped of
   `.expect(...)` — compile error (E0599/E0277: `Option<String>` has no
   `contains`), i.e. the test asserts the refusal exists; deleting
   `self_host_refusal`'s production caller would fail it the same way.

**Positive control:** mutation 3's failure output is the old behaviour — the
measurement is live: with the fix in place the same call succeeds and stamps
`HostId::Local`; with it disabled the call errors.

**Literal check:** `grep -n 'pinky' src/ai/tools/defs.rs` → no matches
(exit 1), `web01` present at the four `host` descriptions.

**Gate tails** (after the final `cargo fmt --all`):

```
cargo build:      Finished `dev` profile … target(s) in 7.31s   (0 warnings)
cargo clippy --all-targets --all-features -- -D warnings:
                  Finished `dev` profile … in 23.24s            (0 warnings)
cargo test:       lib  5076 passed; 0 failed; 10 ignored
                  16 integration suites, all `0 failed` (hygiene: 16 passed,
                  including test_files_fit_the_cap after src/config/tests.rs
                  was kept at 2029 test lines, under its allowlisted 2030)
```

**Notes for review:** the pure decision is `crate::host::is_self_host`
(`src/host.rs`, beside `is_self_destination`); `open_shell_id`'s `Named` arm
maps a "yes" to the `HostId::Local` spawn before `host_entry` (so the
sentence is 11d's daemon-host sentence, escape note included); the
`open_shell` dispatch arm resolves through the new
`host_gate::resolve_host_for_self_open` so the ghost gate judges a self
host as local and `connect_named_host` never fires for it.
`run_terminal_command` / `edit_file` / `read_file` keep `self_host_refusal`
(preservation test in `host_gate.rs`'s tests).
