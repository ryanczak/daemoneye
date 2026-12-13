# Bug 1 on phase-10b: an auto turn never begins on the status bar

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-13)
**Filed:** 2026-12-13

## What's wrong

`run_chat_turn` (`src/cli/commands/chat_loop.rs:526-530`) shows the
auto-turn line *instead of* calling `echo_user_turn`:

```rust
    if is_auto {
        let _ = renderer.commit(&format!("\n⚙ auto-turn — {query}\n"));
    } else {
        echo_user_turn(query, user_host, context_window, renderer, transcript, sb);
    }
```

`echo_user_turn` does more than echo, though (`chat_loop.rs:344-345`):

```rust
    sb.turn += 1;
    sb.begin_turn(std::time::Instant::now());
```

It is the only production caller of `StatusModel::begin_turn`
(`src/cli/status_bar.rs:220`). So an auto turn skips all of this:
- The bar is never set `Working`. The state segment
  (`status_bar.rs:340`) reads `idle` for the whole streamed turn. The
  1 s redraw tick (`is_time_based`, `status_bar.rs:198`) stays off, so
  `thinking Ns` never shows.
  - If the turn opens an approval prompt, `prompt_answered` sets
    `Working` with `turn_started_at = None`, so the bar reads
    `thinking 0s` until the turn ends.
- `turn_started_at` is never set. After the turn, `end_turn` leaves
  `last_turn_duration = None`.
- `previous_prompt_tokens` is not rolled forward, so the token delta
  for the turn is wrong.
- `session_dirty` is not set. The named session gained messages, but its
  unsaved marker does not show.
- `sb.turn` is not incremented. The daemon counts the auto turn, so from
  then on, every typed turn's budget label (`turn_budget_label(sb.turn, …)`)
  is one behind.

The auto turn also pushes nothing to the transcript. The Ctrl-O viewer
shows the model's answer with no turn before it.

## What should happen

The phase Goal says the auto turn "runs through the same path as a typed
one, so approvals, rendering and Ctrl-C work unchanged". Only the echo
changes, from the user panel to the one `⚙ auto-turn — <query>` line.
The turn's status-bar lifecycle must match a typed turn's:
- the turn counter is incremented;
- `begin_turn` runs before the ask;
- `end_turn` runs after it.

The transcript should also record the auto turn's line, so the viewer
shows what the answer was answering.

## Root cause

This was spec-induced. Required behaviour 2 said to show the auto line
"in place of `echo_user_turn`". The spec did not say that
`echo_user_turn` also opens the status-bar turn. The executor took the
wording literally.

## Definition of done

- [x] This prints nothing. Today it prints `missing: auto_turn_begins_the_status_bar_turn`:
      `for t in auto_turn_begins_the_status_bar_turn; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
- [x] The test exercises the code the auto path itself runs before the
      ask, not a helper that only the typed path calls. Starting from a
      fresh `StatusModel`, it asserts all of these:
      - `sb.turn` went up by one;
      - `sb.state == ChatState::Working`;
      - `sb.turn_started_at.is_some()`;
      - the transcript holds one block for the auto turn.
- [x] **Mutation:** delete the status-bar begin from the auto-turn path
      only, and `auto_turn_begins_the_status_bar_turn` fails. Restore it,
      and paste both `test result:` lines as your tool printed them.
