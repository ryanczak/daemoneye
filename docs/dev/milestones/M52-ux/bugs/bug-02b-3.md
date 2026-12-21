# Bug 3 on phase-02b: a cut live line loses its elapsed time

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-20)
**Filed:** 2026-12-20

## What's wrong

`src/cli/commands/stream_ask.rs:43` gives the live line `renderer.width().saturating_sub(2)` columns. `draw_spinner` (`src/cli/render_ratatui_draw.rs:131`) puts `(◉)` and a space before it, which is 4 columns. A line that fills its width runs 2 columns past the row, and the row's last 2 columns are the age.

In a real chat 120 columns wide, a long auto-approved command showed no age for the whole run:

```
(*) run_terminal_command sleep 6; echo aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb… ·
```

The live region's row in a probe test, through `draw_spinner_tick`, was the same at widths 20, 40, 80 and 120, with ASCII and with CJK text:

```
w=20: "(─) shell xxxxxx… · "
w=40: "(─) shell xxxxxxxxxxxxxxxxxxxxxxxxxx… · "
```

## What should happen

Statement of work 6: the row is cut by display width with `…`, "and the elapsed time is never the part that is cut".

## Root cause

The width handed to `live_line` does not match the columns left after the spinner prefix. `the_running_line_fits_every_width` calls `live_line` directly and compares it with the width it passed in, so it never sees the drawn row.

## Definition of done

- [ ] `the_live_row_keeps_its_age_when_cut` exists and passes. It draws through `draw_spinner_tick` and reads the row with `live_rows`, on a new renderer for each case: widths 20, 40, 80, 120 and 200, a 300-character command and a 150-character CJK one, and a two-character and a three-character age. Every row holds `…` and ends with the whole age.
- [ ] Mutation check 8 of the phase doc fails that test.
- [ ] The four gates pass.
