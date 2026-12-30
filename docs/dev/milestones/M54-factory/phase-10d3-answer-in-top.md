# Phase 10d3: Answering in `top`

**Milestone:** M54 Factory foundations
**Status:** review
**Depends on:** phase-10d2
**Estimated diff:** ~450 lines, half tests
**Tags:** language=rust, kind=feature, size=s

## Goal

A person who reads a run's question on the project's page in `top` answers it there.

## Behaviour

1. **`a`, `r` and `s` on a page that asks** open a box for approve, reject or stop. The box says what the answer does, in the page's words, and takes an optional note. One key alone never sends anything. On a page that asks nothing, the keys do nothing and the footer does not name them.
2. **Enter sends, Esc leaves.** Every other printable key is text of the note, `q` too. A note has at most 2000 characters, the daemon's limit.
3. **The answer names the run and the park that the page showed.** If another park is open by then, the daemon refuses it.
4. **What became of an answer is always said,** in a box over the page, broken to its width. That it was taken goes with the next key; anything else stays until Esc or Enter. The keys do not wait for it. To a person who quits before they saw it, the terminal says it once `top` has left.
5. **Pasted text is never keys.** It goes into the note or the filter, or nowhere; a line break in it sends nothing.
6. **No line of the evidence is out of sight:** in `top`, a line wider than the page goes on in rows marked `↪` (note 3 of 10d2's review).

## Scope

`src/cli/commands/top_tui_answer.rs` (new), `src/cli/commands/{top_tui,top_tui_draw,top_tui_loop,factory,factory_page,factory_run}.rs`; `README.md`, `CLAUDE.md`.

## Spec

1. **Keys** — the box, its note, the request.
2. **Loop** — sending, the daemon's words, pasted text.
3. **Page** — the hint, the long lines.
4. **Evidence** — gates, mutations, end to end.

## Acceptance criteria

- [x] The four gates pass.
- [x] Behaviours 1, 2, 3, 5 and 6 have a test that fails without them; 4 is held by the end-to-end run.
- [x] End to end with the built binary, a temporary home and a provider double, in a real terminal: an approval with a note, a reject with a pasted note of two lines, and a stop followed at once by `q` are each in the run's history.
- [x] bug-10d3-1 and 3: `grep -rhoE 'fn (a_refusal_is_in_the_footer_at_any_width|a_reply_that_comes_while_a_box_is_open_is_not_lost|a_row_with_emoji_is_whole)\b' src | sort -u | wc -l` prints 3 (0 at the bounce), and all three pass. The red runs are in the Update Log.
- [x] bug-10d3-1 and 2, end to end with the daemon stopped before Enter: in 80 columns the screen says that the run was not answered, and after Enter and `q` at once the terminal says it once `top` has left (at the bounce neither says anything).
- [x] bug-10d3-2: a test holds that every answer on its way is waited for and what was said to it comes back.
- [x] bug-10d3-4: `grep -c 'The screen is read-only: stopping' README.md` prints 0 (1 at the bounce).
- [x] The four gates pass again after the fixes.

## Out of scope

- Answering from `/factory`'s panel in the chat, which has `/factory answer`.

## Update Log

### Update — 2026-12-30 (implemented by the architect; ready for review)

Commits: `af7290f0`, `4b56b70b`.

- **The box is over the end of the page,** so the evidence above it can still be read. While it is open the page does not scroll.
- **`top` asks the terminal for bracketed paste** and gives it back when it ends. In a terminal without it a paste is keys, as everywhere.
- **A person who quits right after Enter:** `top` waits up to 5 s for the answer to be sent. A refusal is not shown then.
- **The other note of 10d2's review** stays: `top` asks every two seconds while a page's answer is an error.

**Gates** at `4b56b70b`: format, build and clippy clean; every test binary passed, the library in 8 processes: 5725 passed, 0 failed, 12 ignored; `cargo test --doc` ok at `af7290f0` (only a test was added since). Nothing under the real `~/.daemoneye/etc` changed.

**Mutations** (one build, each switched on alone; with none on, 51 pass):

```
the answer without its park:
  cli::commands::top_tui::tests::an_answer_is_sent_only_after_its_effect_was_shown
every answer approves:
  cli::commands::top_tui::tests::an_answer_is_sent_only_after_its_effect_was_shown
an empty note is sent:
  cli::commands::top_tui::tests::an_answer_that_is_left_is_not_sent
reject shows another effect:
  cli::commands::top_tui::tests::an_answer_is_sent_only_after_its_effect_was_shown
one key sends:
  cli::commands::top_tui::tests::an_answer_is_sent_only_after_its_effect_was_shown
  cli::commands::top_tui::tests::an_answer_that_is_left_is_not_sent
  cli::commands::top_tui::tests::pasted_text_is_no_key
Esc sends:
  cli::commands::top_tui::tests::an_answer_that_is_left_is_not_sent
a line break stays in the note:
  cli::commands::top_tui::tests::pasted_text_is_no_key
no cap on the note:
  cli::commands::top_tui::tests::pasted_text_is_no_key
a page that asks nothing takes an answer:
  cli::commands::top_tui::tests::a_page_that_asks_nothing_takes_no_answer
pasted text is keys:
  cli::commands::top_tui::tests::pasted_text_is_no_key
the footer always names the keys:
  cli::commands::top_tui::tests::a_page_that_asks_nothing_takes_no_answer
  cli::commands::top_tui::tests::enter_on_a_project_opens_its_page
a broken line has no mark:
  cli::commands::factory_page::tests::a_long_line_is_broken_to_the_width
a long line is not broken:
  cli::commands::factory_page::tests::a_long_line_is_broken_to_the_width
the end of a long note is out of sight:
  cli::commands::top_tui::tests::the_end_of_a_long_note_stays_in_sight (added after this mutation survived)
```

**End to end** (the built binary at `af7290f0`, a temporary home, a provider double, `top` in a private tmux; the pasted text had a line break after `use std`):

```
╭ approve? ────────────────────────────────────────────────────────────────────────────────────────╮
│the change stays; the architect writes phase 1                                                    │
│note (optional): quite good█                                                                      │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
enter send · esc cancel
== footer
q quit · park park-1 of run r20261230-085102-0a31 approved; the run is running
╭ reject? ─────────────────────────────────────────────────────────────────────────────────────────╮
│the architect writes phase 1 again, with your note                                                │
│note (optional): use std not serde█                                                               │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
enter send · esc cancel
== left
HISTORY
  12-30 00:51  the run · started
  12-30 00:51  the plan · proposed: boundary · 1s · $0.00
  12-30 00:51  the run · asks: boundary
  12-30 00:51  your answer · approve: quite good
  12-30 00:51  phase 1, draft · stopped: blocker · 1s · $0.00
  12-30 00:51  the run · asks: blocker
  12-30 00:51  your answer · reject: use std not serde
  12-30 00:51  phase 1, draft · stopped: blocker · 0s · $0.00
  12-30 00:51  the run · asks: blocker
  12-30 00:51  your answer · stop
  12-30 00:51  the run · stopped
(exit 0)
```

### Review verdict — 2026-12-30

- **Verdict:** bounced
- **Bugs:** bug-10d3-1 and 2 (major), bug-10d3-3 and 4 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `a51fbccc`, whose code is that of `4b56b70b`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5725 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed. The mutations were read in the log and not repeated.
- **Trials:**
  - End to end with the built binary, in 80 and 100 columns: a paste with line breaks on the page, with no box open, did nothing; a question answered from another terminal while the box was open was refused, and the run's history has the other answer only; an Enter with the daemon stopped, and one followed at once by `q` (bugs 1 and 2). After `top` left, the alternate screen was gone and the cursor was back.
  - In a scratch worktree: the footer with the daemon's own messages at 80 and 100 columns, with and without a filter, and a reply with a box open (bug 1); evidence of emoji, Japanese text and joined emoji (bug 3).
- **Read and found right:**
  - The answer has the run and the park from the page at the moment the box opened. A page that is replaced behind the box does not change it, and the daemon refuses a park that is not the open one. When the daemon's page mixes two reads, the park is the older one, so the answer is refused.
  - Only Enter in the box makes a request. Ctrl-C in the box quits and sends nothing.
  - Bracketed paste is given back by the guard, and by the panic hook.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. The box says what the answer does and not what it answers. If the page moves on to a new question just before the key, the box is for the new one. The gate or the park in its title would show that.
  2. A pasted note of over 2000 characters loses its end without a word (`pasted_text_is_no_key` holds the cut). The box shows the end of what was kept. `factory answer` refuses such a note.
  3. From reading: when the daemon takes the answer and goes away before it replies, `top` says `not answered`, which it cannot know.
  4. On a screen too low for the box, its first rows go first, which are what the answer does.
- **Calibration:** none

### Update — 2026-12-30 (bug-10d3-1 to 4 fixed; ready for review)

Commit: `dec3c594`.

- **bug-10d3-1:** what became of an answer has a box of its own over the page (behaviour 4 is written anew), so it is never dropped for want of room. The test keeps the name that the bug doc gave it. A box that is being filled in comes first, and what arrived meanwhile is shown after it.
- **bug-10d3-2:** `top` keeps every answer on its way (`Sending`), gives the terminal back, then waits up to 5 s for all of them and prints what was said, or that nothing was. The loop is a function of its own (`watch`), so a frame that cannot be drawn goes the same way out.
- **bug-10d3-3:** `wrap_display` measures the whole row, and a mark stays with its character. The chat's approval panel and the viewer use it too, and get the same. A question's rows are measured again by it.
- **bug-10d3-4:** the README's paragraph.
- **The verdict's notes:** the box names the gate and the park, a note that was cut says so, and a failed send says that the answer may not have been taken. On a very low screen the box still shows its last rows only.

**Gates** at `dec3c594`: format, build and clippy clean; every test binary passed, the library in 8 processes: 5731 passed, 0 failed, 12 ignored; `cargo test --doc` ok. Nothing under the real `~/.daemoneye/etc` changed.

**Red runs** (one build, each switched on alone; with none on, 60 pass):

```
what became of an answer is not drawn:
  cli::commands::top_tui::tests::a_refusal_is_in_the_footer_at_any_width
  cli::commands::top_tui::tests::a_reply_that_comes_while_a_box_is_open_is_not_lost
any key clears it, in a box too (as at the bounce):
  cli::commands::top_tui::tests::a_refusal_is_in_the_footer_at_any_width
  cli::commands::top_tui::tests::a_reply_that_comes_while_a_box_is_open_is_not_lost
a refusal goes with any key:
  cli::commands::top_tui::tests::a_refusal_is_in_the_footer_at_any_width
  cli::commands::top_tui::tests::a_reply_that_comes_while_a_box_is_open_is_not_lost
only the first answer is waited for:
  cli::commands::top_tui::tests::every_answer_on_its_way_is_waited_for
a late answer says nothing:
  cli::commands::top_tui::tests::every_answer_on_its_way_is_waited_for
a refusal counts as taken:
  cli::commands::top_tui::tests::every_answer_on_its_way_is_waited_for
a row's width is the sum of its characters' (as at the bounce):
  cli::commands::top_tui::tests::a_row_with_emoji_is_whole
  cli::tests::wrap_display_counts_a_mark_with_its_character
a mark goes to the next row alone:
  cli::tests::wrap_display_counts_a_mark_with_its_character
a cut note does not say so:
  cli::commands::top_tui::tests::the_box_names_the_question_and_a_note_that_was_cut
thread 'cli::commands::top_tui::tests::a_row_with_emoji_is_whole' (581792) panicked at src/cli/commands/top_tui_tests.rs:1409:5:
assertion `left == right` failed
  left: 47
 right: 60
```

**End to end** in 80 columns (the built binary, a temporary home, a provider double, `top` in a shell in a private tmux). The run of the last update was repeated as well, with the same history:

```
│  12-30 01:15  your answer · approve: elsewhere                               │
│  12-30 01:15  phase 1, draft · stopped: blocker · 1s · $0.00                 │
│  12-30 01:15  the run · asks: blocker                                        │
╭ your answer · esc closes ────────────────────────────────────────────────────╮
│"approve" to run r20261230-091457-4aef was refused: run r20261230-091457-4aef │
│is live; wait for it to park                                                  │
╰──────────────────────────────────────────────────────────────────────────────╯
q quit · esc back · ↑↓ scroll · a approve · r reject · s stop
== left after Esc
== answered elsewhere, then Enter and q at once
"approve" to run r20261230-091457-4aef was refused: run r20261230-091457-4aef is
 live; wait for it to park
bash-5.3$
│the daemon does not answer                                                    │
╭ your answer · esc closes ────────────────────────────────────────────────────╮
│"approve" to run r20261230-091457-4aef was not answered, so it may not have   │
│been taken: Failed to connect to daemon at                                    │
│…/home.ZBkG/.daemoneye/var/run/da│
│emoneye.sock                                                                  │
╰──────────────────────────────────────────────────────────────────────────────╯
q quit · esc back · ↑↓ scroll
== the daemon is stopped, then Enter and q at once
"approve" to run r20261230-091457-4aef was not answered, so it may not have been
 taken: Failed to connect to daemon at /tmp/claude-1000/s/814175498183/scratchpa
d/e2e/home.ZBkG/.daemoneye/var/run/daemoneye.sock
bash-5.3$
alternate screen: 0, cursor: 1
```
