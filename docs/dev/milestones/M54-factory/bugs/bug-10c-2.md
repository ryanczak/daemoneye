# Bug 2 on phase-10c: a yes for one repository can start the run in another

**Severity:** major
**Status:** fixed (22dabbbc, takeover)
**Filed:** 2026-12-29

## What's wrong

`start` (`src/daemon/executor/dispatch_factory.rs:325`) shows the repository's real path, `planned.repo`, and after the yes starts from the path that the model gave, `&repo`. When that is a link, it is followed again. Tried at review with a client that points the link elsewhere while the question is open:

```
asked for Some("/tmp/.tmpdcwyXw/app")
The run r20261230-035316-959d has started. …
ran in ["/tmp/.tmpdcwyXw/bank"]
```

The panel can stay open for minutes, and a command that was started earlier can still be running. The rest of what was shown is worked out again too: the planned milestone, each role's model and the cost cap are read anew after the yes, with nothing said when they differ.

## What should happen

The yes covers what the panel showed. The run starts in the repository shown, or the call is refused. The same holds for the milestone, the models and the cap: when one of them is no longer what was shown, nothing starts and the answer says what changed.

## Root cause

`start_proven(state, &repo, aim)` gets the call's own words and not the `Startable` that the panel was made from. `factory_setup` does not have this fault: it carries out the plan it showed.

## Definition of done

- [x] `a_yes_holds_for_the_repository_that_was_shown` in `src/daemon/executor/dispatch_factory_tests.rs` passes: a link is moved to a second repository while the question is open, and no run is in the second one. (Tried at review: it fails.)
- [x] `a_start_that_changed_since_the_question_is_refused` passes: with another cost cap or another model for a role after the question than in it, there is no run and the answer names the change.
- [x] The two red runs are in the Update Log.
