# Phase 05b4: The executor in a sandbox

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-05b3
**Estimated diff:** ~1100 lines, half tests
**Tags:** language=rust, kind=feature, size=m

Architect-written: it is wiring between the pool, the dispatch step and the step's git (PE, 2026-12-28). The review is independent.

## Goal

With `[sandbox] enabled`, rexyMCP and all it runs work in a local sandbox. Neither the person's checkout nor the run's worktree is in it. What comes back is one commit's worth of files, checked like any other work.

## Measured (2026-12-29, sbx v0.57.0)

- The sandbox reaches a server on this host's loopback as `host.docker.internal:<port>`, once a rule allows `localhost:<port>`. A rule with the host's name is enough for one on the local network.
- When `sbx exec -i` is killed on the host, the process in the sandbox gets the end of its stdin.
- `sbx cp` keeps the mode of a file. Copying out brings a link or a pipe over as one.
- `sbx exec` works with the cleared environment of an MCP server.

## Behaviour

1. **Where.** With sandboxes on, a dispatch step runs rexyMCP in a local sandbox of the run, never in the cloud. With them off nothing changes.
2. **In.** The run's branch goes in as a git bundle, for a fresh checkout each time. This host's `rexymcp` and its configuration are copied in.
3. **The model.** The profile's network gets one more rule, for the host and port of the executor's `base_url`. A model on this host's loopback is reached under the sandbox's name for the host. A profile with `network = "none"` parks for a person.
4. **Out.** After the run its processes are ended. The files of the checkout, without what git ignores and without rexyMCP's log, come out as one commit in a bundle. Its own commits, index and branch do not count.
5. **Nothing that comes out is trusted.** Only plain files are taken. Git checks each object, and a git repository inside the work is refused. The files go into the run's worktree, and from there the step ends as on the host: one commit, the diff checks, the log kept in the step's directory.
6. **Work that does not come out** since its sandbox is gone or does not answer is an infra park, which tries again by itself. Work that git or the size limit refuses, or that cannot be kept, parks for a person, as on the host.
7. **One sandbox for the run**, from phase to phase, removed when the drive ends (decision 14). It counts against `[factory.sandboxes] local` and the memory budget.
8. **An executor's sandbox that no step works in gives way** to a step that would otherwise wait: the run's own first, then another run's. Without this a run whose machine has room for one sandbox would wait for itself for ever. Nothing is lost: its work is on the branch and its builds are in its cache.
9. **Its build cache** is its own (`…/executor`), apart from the one of the checks, so it cannot prepare a build result that the checks then use.
10. **Cost and progress** are read from the log in the sandbox at each poll, so the cost cap and the 40 minutes without progress hold as on the host.

## Scope

- `src/daemon/factory/executor_box.rs` (new), `pool.rs`, `cache.rs`, `sandbox.rs`, `sandbox_fake.rs`, `role_runner.rs`, `role_runner/dispatch.rs`, `role_runner/gates.rs`, and their tests
- `src/factory/step_git/take.rs` (new), `step_git.rs`, `executor.rs`, and their tests
- `src/config/factory.rs` and the generated reference (`cache_max` is per cache); `CLAUDE.md`; the README's decision 14

## Spec

1. **Places** — the executor's own, kept, and giving way.
2. **In and out** — the checkout, the program, the pack, the import.
3. **The step** — both sites behind one dispatch.
4. **Evidence** — tests, mutations, the live check, the four gates.

## Acceptance criteria

- [x] The four gates pass.
- [x] The live check passes: the installed `rexymcp` runs a phase twice in one real sandbox against a scripted model (`the_real_rexymcp_runs_a_phase_in_a_sandbox`), and the host's still passes.
- [x] Mutations, each red: an executor that rests does not give way; one that is busy does; the pack does not end what still runs; a link that comes out is taken; the git objects are not checked; a repository in the work is not refused; the executor gets the cache of the checks; the model's rule is left out.
- [x] No test calls the real `sbx` unless `DAEMONEYE_SBX_LIVE=1` is set.
- [x] bug-05b4-1 to 4: `grep -rhoE 'fn (a_link_in_the_work_leads_no_write_outside|a_run_that_comes_back_while_its_sandbox_gives_way_loses_nothing|work_that_git_cannot_add_waits_for_a_person|its_own_executor_gives_way_before_anothers|a_sandboxed_executor_is_held_to_its_limits)\b' src | sort -u | wc -l` prints 5 (0 at the bounce), and all five pass.
- [x] The Update Log pastes the red run that each bug file asks for.
- [x] The four gates pass again after the fixes.

## Out of scope

- An executor in the cloud (M55). A person's stop of a step in flight (10a). `top`'s view of who waits (10d).

## Update Log

### Update — 2026-12-29 (architect, implementation)

- The dispatch step has two sites, the host and a sandbox, behind one path: connect, drive, close, bring the work in, commit, check.
- The fake `sbx` runs the real scripts over directories on this host, so the tests go through the same bundle, clone and pack as a real sandbox.
- **Mutations**, each red: an executor that rests does not give way (`an_executor_that_rests_gives_way`, `memory_makes_an_executor_that_rests_give_way`; before their time limit was added, the first one hung, which is the deadlock itself); one in use gives way; the pack leaves processes running (`what_the_executor_left_running_is_ended`); a link is taken (`only_a_plain_file_comes_out`); git does not check the objects (`work_that_would_write_into_the_git_directory_is_refused`; `read-tree` still refuses it, with another message); a repository in the work is taken (`a_repository_in_the_work_is_refused`); the cache of the checks; no network rule for the model.
- `tests/hygiene.rs` failed in the full run, since `src/shell/sbx.rs` had grown: the two argv builders moved to `executor_box.rs`, their only user. The full run was not repeated after that move; clippy, the hygiene, layering, doc and lock gates and the 1263 `executor` and `pool::` tests were.

**Known limits**

- A daemon that ends in the middle of a dispatch loses the work that is still in the sandbox; the step runs again from its start.
- What git ignores does not come back, nor does a change of the executor's own git configuration.
- A repository's build tools come from the profile's kit. The built-in one has Rust only.
- When cloud sandboxes are allowed too, an idle executor's sandbox can give way to a step whose local profile is too large for the memory budget anyway.

**Verification**

- `cargo fmt --all --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo test --no-fail-fast`: lib `test result: ok. 5580 passed; 0 failed; 12 ignored`; every other binary ok but the hygiene test above, which passes since.

### Update — 2026-12-29 (end-to-end verification)

`DAEMONEYE_SBX_LIVE=1 cargo test --lib -- --ignored the_real_rexymcp_runs_a_phase` with sbx v0.57.0 and rexymcp 0.9.1: both tests pass. In the sandbox one, the installed `rexymcp` worked in `/home/agent/work`, reached a scripted model on this host's loopback, and its file, its phase doc entry and its token totals came back as one commit; the second dispatch reused the sandbox. Both together took 47.4 s. No sandbox was left. It billed nothing.

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-05b4-1 (blocker), -2 and -3 (major), -4 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `189ede5e`, each run once (lib `5580 passed; 0 failed; 12 ignored`, every other binary ok, hygiene too, in one `--no-fail-fast` run). So the suite has now run after the move of the two argv builders. No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged. The live check was not run again; its result is the architect's.
- **Mutations, in a scratch worktree:** 9. Seven made a named test fail: the check of the git objects (`read-tree` then refuses with another message, as the log says), the end of what still runs, the plain-file check, the cache of the checks, a repository in the work, an executor in use that gives way, and the model's rule. Two did not: bug-05b4-4. Not run again: an executor that rests and does not give way.
- **Read and found right:** the host's way of a dispatch is the same as before; a set-up that fails, a profile with no network and an executor that does not start leave no key file and no home; the take keeps its refs in the step's own git directory and the person's repository gets objects only; a take that fails half way is put back by `restore`; places are taken under one lock and nothing is awaited under it.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. `config_for_sandbox` does not know `localhost.` (with a dot) or `::ffff:127.0.0.1` as this host. A password in a url goes on as it is, and the error text quotes the whole url; the park masks it.
  2. `kept_executor` compares the profile's name, not what is in it. After a reload that takes a host from the profile, the executor keeps its old network rules until the drive ends. The comment says "as a new one would be".
  3. The size limit counts packed bytes, so a bundle under 1 GiB can unpack to far more in the worktree, and the size of what `sbx cp` brings is only looked at once it is on the disk.
  4. A process that clears its environment is not ended by the pack.
  5. `/tmp/<tag>.*` stays in the sandbox after each pack, and `executor.log` in the step's directory after a take that fails.
  6. The log of this phase gives its red runs and the live run as prose, where `STANDARDS.md` § 1 asks for captured output.
- **Calibration:** none

### Update — 2026-12-29 (architect, bugs 1 to 4)

- **Bug 1:** the log goes into the step's directory by itself, before the work is in the worktree. After that nothing is written through a path of the worktree, and a `.rexymcp` that a bundle has is removed, not followed.
- **Bug 2:** a place whose sandbox is being removed is marked, and is taken until that is done. Its run waits for it (`release` too), so nobody removes a place that is not theirs. Also `a_release_waits_for_a_sandbox_that_gives_way`.
- **Bug 3:** the pack ends with an exit code of its own when the work is the cause. Measured on sbx v0.57.0: `sbx exec` gives a command's 0, 3 and 124 back as they are, and 125 for a sandbox that is gone. A checkout that the executor removed is now a person's too. `work_that_does_not_come_out_is_an_infra_park` therefore removes the whole sandbox.
- **Bug 4:** the two tests, which also hold the cost cap in a sandbox.
- From the review's notes: `localhost.` and `::ffff:127.0.0.1` are this host; a kept sandbox is replaced when its profile changed in any way (`a_changed_profile_is_another_sandbox`); the pack's files are removed from the sandbox; `executor.log` no longer stays behind.

The red runs on the code of `189ede5e`:

```
---- daemon::factory::pool::tests::a_release_waits_for_a_sandbox_that_gives_way stdout ----

thread 'daemon::factory::pool::tests::a_release_waits_for_a_sandbox_that_gives_way' (1917270) panicked at src/daemon/factory/pool_tests.rs:683:9:
assertion failed: !fx.fake.sandboxes().contains(&old.name().to_string())

---- daemon::factory::pool::tests::a_run_that_comes_back_while_its_sandbox_gives_way_loses_nothing stdout ----

thread 'daemon::factory::pool::tests::a_run_that_comes_back_while_its_sandbox_gives_way_loses_nothing' (1917271) panicked at src/daemon/factory/pool_tests.rs:655:13:
assertion failed: !fx.fake.sandboxes().contains(&old.name().to_string())

---- daemon::factory::role_runner::tests::executor::a_link_in_the_work_leads_no_write_outside stdout ----

thread 'daemon::factory::role_runner::tests::executor::a_link_in_the_work_leads_no_write_outside' (1917481) panicked at src/daemon/factory/role_runner/dispatch_tests.rs:1233:5:
written outside through [".rexymcp/sessions/session.jsonl", ".rexymcp/sessions", ".rexymcp"]

---- daemon::factory::role_runner::tests::executor::work_that_git_cannot_add_waits_for_a_person stdout ----

thread 'daemon::factory::role_runner::tests::executor::work_that_git_cannot_add_waits_for_a_person' (1917521) panicked at src/daemon/factory/role_runner/dispatch_tests.rs:1272:5:
[
    "inner/: Park { gate: Infra, detail: \"the executor's work did not come out of its sandbox: error: 'inner/' does not have a commit checked out\\nerror: unable to index file 'inner/'\\nfatal: adding files failed\" }",
    "closed: Park { gate: Infra, detail: \"the executor's work did not come out of its sandbox: error: open(\\\"closed\\\"): Permission denied\\nerror: unable to index file 'closed'\\nfatal: adding files failed\" }",
    "too large: Park { gate: Infra, detail: \"the executor's work did not come out of its sandbox: the work is too large to bring back\" }",
]
```

`its_own_executor_gives_way_before_anothers` and `a_sandboxed_executor_is_held_to_its_limits` pass there, since those two rules had no test but were kept. With the changes of the bug file:

```
own always false:
test daemon::factory::pool::tests::its_own_executor_gives_way_before_anothers ... FAILED
test result: FAILED. 23 passed; 1 failed; 0 ignored; 0 measured; 5575 filtered out
size of the log always 0:
test daemon::factory::role_runner::tests::executor::a_sandboxed_executor_is_held_to_its_limits ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5598 filtered out
token totals not read:
test daemon::factory::role_runner::tests::executor::a_sandboxed_executor_is_held_to_its_limits ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5598 filtered out
```

**Known limits** beside those above: a process in the sandbox that clears its environment outlives the pack; the size limit counts packed bytes; when git refuses the work, no patch of it is kept, and it stays in the sandbox only until the next dispatch.

**Verification** at `776678b9`: `cargo fmt --all --check`, `cargo build` and clippy are clean; `cargo test --no-fail-fast` exits 0:

```
test result: ok. 5587 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 571.92s
```

### Update — 2026-12-29 (end-to-end verification, again)

```
$ DAEMONEYE_SBX_LIVE=1 cargo test --lib -- --ignored --nocapture --test-threads=1 the_real_rexymcp_runs_a_phase
both dispatches in 48.48427512s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 5597 filtered out; finished in 50.44s
```

### Review verdict — 2026-12-29 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-05b4-1 blocker, -2 and -3 major, -4 minor). The architect wrote the phase and fixed the bugs in `776678b9`. This second review filed none.
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `e6eff754`, each run once (lib `5587 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged. The live check was not run again; its result is the architect's.
- **Mutations, in a scratch worktree, several at once:** 10. Seven made a named test fail: the two of bug-05b4-4, the exit code of the pack left out, a place on its way out taken again, no wait for it in `release_executor`, a lost sandbox taken for refused work, and the profile's content left out of `made_with`. Three did not: notes 1 to 3. The 60 tests of the pool and the dispatch pass on the code as it is.
- **Read and found right:**
  - Bug 1: the log is in the step's directory before the work is in the worktree. After that the driver uses a path of the worktree only through git, through the checks of `checkout_file.rs` that let no link through, or to rename or remove `.rexymcp` itself. Its parent is the worktree, removing it follows no link, and a step does not start when git has a `.rexymcp`, so nothing of the person's is there.
  - Bug 2: only the holder of a `Leaving` removes a place, a second one is not given out, and it is never dropped under the lock. A wait has registered before it looks, and looks again after 5 s.
  - Bug 3: with the script's own trap under `timeout`, on this host, a TERM or a KILL from outside gives 143 or 137 and not 3, so a sandbox that is stopped is an infra park.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds that a pack which runs out of time (124) is a person's.
  2. No test holds that the pack's files are removed from the sandbox.
  3. A `.rexymcp` that is a link and is not removed by `take_in` changes no result, since `set_log_aside` then moves the link itself. The removal is a second guard.
  4. A wait that is dropped while it removes a sandbox gives the place free and leaves the sandbox (tried). A drive is not aborted, so this is only at the daemon's end, and the next startup sweep removes it.
  5. A program in the work that kills the pack makes it an infra park each time. That takes intent; the cost cap and the hourly delay bound it.
- **Calibration:** none
