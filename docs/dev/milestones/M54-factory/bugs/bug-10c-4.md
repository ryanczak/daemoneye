# Bug 4 on phase-10c: a start with no model for the executor is asked, and then fails

**Severity:** major
**Status:** fixed (22dabbbc, takeover)
**Filed:** 2026-12-29

## What's wrong

With no `[factory.roles] executor_model`, which is the default, and no `rexymcp.toml` in the repository, the executor has no model. `factory_start` asks all the same, and the panel says something that is not so. Tried at review on the phase's own fixture:

```
milestone: milestones/M1
architect: m
reviewer: m
executor: as the repository's rexymcp.toml says
cost: up to $12.50, then it asks
```

There is no `rexymcp.toml` in that repository. After the yes, the probe of the real runner refuses with `NO_EXECUTOR_MODEL`. A project made by `factory_setup` with `new: true` never has the file, so with the default configuration each start from the chat goes this way. A `rexymcp` that is not on the daemon's PATH is not found before the question either: the call passes `true` for it.

## What should happen

Behaviour 4: what cannot be done is refused before the question, a role with no usable model included. Behaviour 3: the panel shows each role's model, so for a repository with a `rexymcp.toml` it names the model in it.

## Root cause

`roles_present(&config, true)` (`src/daemon/executor/dispatch_factory.rs:344`) was made for doctor, which has no repository to look at. It takes a missing name for the repository's own, and is told that rexyMCP is there. `RoleRunner::executor_role` and `own_model` (`src/daemon/factory/role_runner/probe.rs`) know better, and are asked only after the yes.

## Definition of done

- [x] `an_executor_without_a_model_is_refused_without_a_question` in `src/daemon/executor/dispatch_factory_tests.rs` passes: with no `executor_model` and no `rexymcp.toml` there is no panel and the answer names what to set. (Tried at review: it fails.)
- [x] `the_panel_names_the_executors_own_model` passes: with a `rexymcp.toml` that names a model, the panel shows it.
- [x] Without `rexymcp` on the PATH there is no panel either, with a test.
- [x] The red runs are in the Update Log.
