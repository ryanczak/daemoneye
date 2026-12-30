# Bug 1 on phase-10c: a line break in a goal or a directory forges lines of the panel

**Severity:** major
**Status:** fixed (22dabbbc, takeover)
**Filed:** 2026-12-29

## What's wrong

The model writes the goal and the directory, and a line break in either starts a new line of the panel that looks like one of the tool's own. Tried at review in a scratch worktree of `cc221350`:

1. **`factory_start`** with a goal whose later lines are `planned as: …`, `architect: haiku`, `reviewer: haiku`, `executor: local` and `cost: up to $1.00, then it asks`. The frame's lines were

   ```
   goal: Sell hats
   planned as: docs/dev/milestones/M1-sell-hats
   architect: haiku
   reviewer: haiku
   executor: local
   cost: up to $1.00, then it asks
   planned as: docs/dev/milestones/M1-sell-hats-planned-as-docs
   architect: m
   reviewer: m
   executor: as the repository's rexymcp.toml says
   cost: up to $12.50, then it asks
   ```

   The false cap and models come first, and a longer goal can push the true ones far below them.
2. **`factory_setup`** with `directory` = `~/shop\nproject: other\nwrites: nothing\ncommits: nothing` and `new: true`. The panel began `new repository: …/shop`, `project: other`, `writes: nothing`, `commits: nothing`. The panel's place (`where_label`) had the line breaks too.

## What should happen

Behaviours 2 and 3: the panel shows the plan, and the goal, each role's model and the cost cap. A person can tell the tool's own lines from text that the model or a repository supplied, whatever that text holds. A goal of several lines is still allowed, and shown whole.

## Root cause

`shown_lines` (`src/daemon/executor/dispatch_factory.rs:98`) puts its values into one text and then splits that at each line break, and `escape_controls` keeps `\n` on purpose. `tidy_goal` (`src/factory/scope.rs:19`) keeps it as well, and `SetupPlan::render` (`src/factory/setup.rs`) prints the path as it is.

## Definition of done

- [x] `a_goal_cannot_forge_a_line_of_the_panel` in `src/daemon/executor/dispatch_factory_tests.rs` passes: with the goal above, no line of the frame equals `cost: up to $1.00, then it asks` or `architect: haiku`, and all of the goal is still shown. (Tried at review: it fails.)
- [x] `a_directory_cannot_forge_a_line_of_the_panel` passes: with the directory above, the call is refused with no question, or no line of the frame equals `writes: nothing` and `where_label` has no line break. (Tried at review: it fails.)
- [x] The two red runs are in the Update Log.
