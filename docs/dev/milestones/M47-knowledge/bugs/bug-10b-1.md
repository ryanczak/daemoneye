# Bug 1 on phase-10b: a sandboxed ghost's activation is built in host mode — it stages the skill, then names the host path

**Severity:** major
**Status:** open
**Filed:** 2026-12-09

## What's wrong

All four gates pass at `3023f579`, and the pieces are sound on their
own: `stage_skill` (`src/daemon/executor/ghost_skill_staging.rs`) and
`activation::build_with(…, Location::Sandbox)` (`src/skills/activation.rs`)
both do what the spec asks, and the five reviewer mutations on them all
go red. The `activate_skill` arm does not join them.

`activate` (`src/daemon/executor/dispatch_skills.rs:348-349` at
`3023f579`) always builds the activation with the host-mode builder:

```rust
let activation =
    crate::skills::activation::build(scan, lookup_name, arguments.unwrap_or(""), session_id);
```

`build` is `build_with(…, Location::Host)`. A sandboxed ghost's `stage`
plan (`StagePlan`, built at `dispatch_skills.rs:158-168`) is run at
`dispatch_skills.rs:374-380` to stage the files, but the text it then
returns is the host text built before the staging. So a sandboxed ghost
that activates a skill:

1. gets `${CLAUDE_SKILL_DIR}` / `{baseDir}` filled with the **host** path
   (`~/.daemoneye/skills/<name>`), which does not exist in its VM;
2. gets `Skill directory: <host path>`, not `/de/skills/<name>`;
3. gets the daemon host's readiness (`Ready.` / `Not ready on this host
   — missing: …`), probed on the host — the spec says the host is not
   probed;
4. gets the daemon-host note, which tells it the skill's scripts run in
   daemon-host shells, when its commands run in the sandbox.

`grep -c 'Location::Sandbox' src/daemon/executor/dispatch_skills.rs`
prints `0`; outside `activation.rs` itself, `Location::Sandbox` is used
only in `src/skills/activation_tests.rs`. The skill is staged at
`/de/skills/<name>`, and nothing tells the model so.

No test catches it. The three arm tests stop before any `sbx` call (the
allow-list refusal, the already-active note, `list_skills`), and the
activation tests call `build_with` directly, so no test drives the arm's
staged path at all — including the spec's "a sandbox or staging failure
leaves `active_skills` unchanged".

## What should happen

Required behaviour 4: "Then the arm calls `ensure_ghost_sandbox` …, then
`stage_skill`, then **builds the activation in sandbox mode** and records
`active_skills`." Required behaviour 3 gives the sandbox-mode text: the
in-VM `/de/skills/<name>` for `${CLAUDE_SKILL_DIR}`, `{baseDir}` and the
`Skill directory:` line, `Readiness not checked: this Ghost Shell runs
its commands in a sandbox.` with no host probe, and the staged-location
sentence in place of the daemon-host note. Chat and an unsandboxed ghost
keep the host text, byte for byte.

## Root cause

`build_with` and `Location` were added to `activation.rs`, and a
`stage: Option<StagePlan>` was threaded into `ActivationRequest`, but the
one production builder call in `activate` was not switched to pick the
location from `stage`. The arm tests were scoped to what returns before
`sbx`, so the staged path's text was never asserted through the arm.

## Constraints on the fix

- The lookup, the allow-list, the `disable-model-invocation` refusal and
  the already-active note still run before any `sbx` call; a sandbox or
  staging failure still leaves `active_skills` unchanged.
- The host-mode text for chat and an unsandboxed ghost stays byte for
  byte as it is.
- The new tests drive the production arm (`dispatch` or `activate`),
  not `build_with` directly, and never run a real `sbx`: they record argv
  through `ghost_sandbox::test_support`'s fake runner (a test seam the
  production path also goes through, not a test copy of the arm). Take
  `crate::test_home()` once per test.

## Definition of done

- [ ] `grep -c 'Location::Sandbox' src/daemon/executor/dispatch_skills.rs`
      prints at least `1` (prints `0` at `3023f579` — confirmed).
- [ ] A new test `activate_skill_in_a_sandboxed_ghost_names_the_staged_directory`
      drives the `activate_skill` arm for a sandboxed ghost over the fake
      runner, with a skill whose body holds `${CLAUDE_SKILL_DIR}/scripts/run.sh`.
      It asserts the result holds `/de/skills/<name>/scripts/run.sh`,
      `Skill directory: /de/skills/<name>` and `Readiness not checked`,
      does not hold the host skill directory's path, that the fake runner
      recorded the skill's `mkdir -p` and `cp` calls, and that
      `active_skills` now holds the skill. Paste its red `test result:`
      line against the unfixed arm.
- [ ] A new test `activate_skill_in_a_sandboxed_ghost_staging_failure_leaves_no_active_skill`
      queues a non-zero `sbx` answer on the fake runner, and asserts the
      result starts `Error:`, carries the reason, and `active_skills` is
      still empty.
- [ ] All four gates pass; `cargo test --test hygiene` passes with no
      allowlist change.
