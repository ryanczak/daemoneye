# Bug 4 on phase-02b: a multi-line command runs its lines together in the live row

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-20)
**Filed:** 2026-12-20

## What's wrong

`src/cli/commands/running_tool.rs:113` takes the subject from `self.lines.first()`. For a command, the daemon sends the whole text as the first element, newlines included (`command_panel` in `src/daemon/executor/command_gate.rs`: `let mut lines = vec![req.cmd.to_string()];`). A probe test with `ToolApproved` lines `["sleep 5\necho hi"]` drew:

```
(─) shell sleep 5echo hi · 0s
```

The committed panel is right: it shows the lines on their own rows.

## What should happen

Statement of work 6: the subject is the first approval line. The row must not show a command the tool is not running.

## Root cause

An element of `lines` may hold several display lines. The panel path splits them (`wrap_display`); the live row draws the element as one span, and ratatui drops the newline.

## Definition of done

- [ ] `a_multi_line_command_shows_its_first_line` exists and passes: for the frame above, the live region's row holds `sleep 5` and not `echo hi`. The same holds for a `summary` with a newline and no approval lines.
- [ ] The four gates pass.
