# Bug 2 on phase-10a: a refusal prints a repository's directory names raw to the terminal

**Severity:** minor
**Status:** fixed (f7bc1557, takeover)
**Filed:** 2026-12-29

## What's wrong

When a milestone word can be several directories, `milestone_called` (`src/daemon/factory/mod.rs:262`) joins their names into the refusal as they are on the disk. `factory_request` (`src/cli/commands/factory.rs`) prints the refusal with `eprintln!`, and `factory_reply_line` (`src/cli/commands/slash_factory.rs`) hands it to the chat's renderer. No step takes the control characters out.

With the built binary and a repository that has `M3-a` and `M3-` followed by ESC `[31mred`, seen through `cat -v`:

```
$ daemoneye factory start shop M3
factory start refused: the milestone "M3" can be any of docs/dev/milestones/M3-^[[31mred, docs/dev/milestones/M3-a
```

The names come from the repository, and git can hold such a name, so a cloned repository can send any escape sequence to the person's terminal.

## What should happen

Text from a repository is shown as the overview and the run list show it: through `safe` (masked, control characters escaped). The check for control characters in `startable` does not help here: it comes after the refusal.

## Root cause

Before this phase a refusal of a start had the person's own words and paths in it. Now it also has names read from the repository, and they take the way that has no escape.

## Definition of done

- [x] `a_refusal_shows_no_control_characters` passes: a refusal that names a milestone directory with an ESC in its name has no control character in what is printed. It goes through the function that production prints with, or through the daemon's answer if the escape is put there; both the command line and the chat are covered by where the escape stands. It fails on the code of `5588ff96`, and the red run is in the Update Log.
