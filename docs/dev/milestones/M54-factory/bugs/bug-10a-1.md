# Bug 1 on phase-10a: a milestone word starts a run on a milestone it does not name

**Severity:** major
**Status:** fixed (f7bc1557, takeover)
**Filed:** 2026-12-29

## What's wrong

`milestone_called` (`src/daemon/factory/mod.rs:248`) takes every directory whose name begins with the word and a `-`. A word that has a `-` itself is so taken for a longer name.

With the built binary, a temporary home and a provider double, in a repository whose only milestones are `M1-first` and `M2-chat-old`:

```
$ daemoneye factory start api M2-chat
queued r20261229-205543-5079 (waits for a free slot)
$ daemoneye factory status
WORKING
  api  M2-chat-old  phase 1  draft 3s  $0.00
```

The person named the directory `M2-chat`, which is not there. The run works on another milestone and spends money on it. The answer to the start does not say which milestone was taken.

## What should happen

Behaviour 6: a milestone can be its directory's name, or the name's part before the **first** `-`. `M2-chat` is neither for `M2-chat-old`, so the start is refused with the message that the milestone has no README, and nothing is written. `M2` still finds it.

## Root cause

The match is a prefix match (`starts_with("{word}-")`), where the rule compares the word with the whole part before the first `-`.

## Definition of done

- [x] `a_milestones_number_ends_at_the_first_dash` in `src/daemon/factory/mod_tests.rs` passes: with `M2-chat-old` as the only match, `M2-chat` is refused and leaves no run, and `M2` starts on `M2-chat-old`. It fails on the code of `5588ff96`, and the red run is in the Update Log.
