# Phase 05b4: The executor in a sandbox

**Milestone:** M54 Factory foundations
**Status:** in-progress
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
6. **Work that does not come out** is an infra park, which tries again by itself. Work that cannot be kept is undone and parks for a person, as on the host.
7. **One sandbox for the run**, from phase to phase, removed when the drive ends (decision 14). It counts against `[factory.sandboxes] local` and the memory budget.
8. **An executor's sandbox that no step works in gives way** to a step that would otherwise wait: the run's own first, then another run's. Without this a run whose machine has room for one sandbox would wait for itself for ever. Nothing is lost: its work is on the branch and its builds are in its cache.
9. **Its build cache** is its own (`…/executor`), apart from the one of the checks, so it cannot prepare a build result that the checks then use.
10. **Cost and progress** are read from the log in the sandbox at each poll, so the cost cap and the 40 minutes without progress hold as on the host.

## Scope

- `src/daemon/factory/executor_box.rs` (new), `pool.rs`, `cache.rs`, `sandbox.rs`, `sandbox_fake.rs`, `role_runner.rs`, `role_runner/dispatch.rs`, `role_runner/gates.rs`, and their tests
- `src/factory/step_git/take.rs` (new), `step_git.rs`, `executor.rs`, and their tests
- `src/shell/sbx.rs`: two argv builders
- `src/config/factory.rs` and the generated reference (`cache_max` is per cache); `CLAUDE.md`; the README's decision 14

## Spec

1. **Places** — the executor's own, kept, and giving way.
2. **In and out** — the checkout, the program, the pack, the import.
3. **The step** — both sites behind one dispatch.
4. **Evidence** — tests, mutations, the live check, the four gates.

## Acceptance criteria

- [ ] The four gates pass.
- [ ] The live check passes: the installed `rexymcp` runs a phase twice in one real sandbox against a scripted model (`the_real_rexymcp_runs_a_phase_in_a_sandbox`), and the host's still passes.
- [ ] Mutations, each red: an executor that rests does not give way; one that is busy does; the pack does not end what still runs; a link that comes out is taken; the git objects are not checked; a repository in the work is not refused; the executor gets the cache of the checks; the model's rule is left out.
- [ ] No test calls the real `sbx` unless `DAEMONEYE_SBX_LIVE=1` is set.

## Out of scope

- An executor in the cloud (M55). A person's stop of a step in flight (10a). `top`'s view of who waits (10d).

## Update Log
