# Phase 10d3: Answering in `top`

**Milestone:** M54 Factory foundations
**Status:** done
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
- [x] bug-10d3-5 and 6: `grep -rhoE 'fn (a_command_with_arabic_is_whole_in_the_panel|every_row_is_drawn_whole|a_line_of_marks_is_broken_in_time)\b' src | sort -u | wc -l` prints 3 (0 at the second bounce), and all three pass. The red runs are in the Update Log.
- [x] The four gates pass after the fixes of bug-10d3-5 and 6.
- [x] bug-10d3-7: `grep -rhoE 'fn a_command_with_sound_marks_is_whole_in_the_panel\b' src | wc -l` prints 1 (0 at the third bounce), the test passes, and `every_row_is_drawn_whole` has a run of U+FF9E and passes. The red runs are in the Update Log.
- [x] The four gates pass after the fix of bug-10d3-7.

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

### Review verdict — 2026-12-30 (second review)

- **Verdict:** bounced
- **Bugs:** bug-10d3-5 (major) and bug-10d3-6 (minor), both from the fix of bug-10d3-3
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `b88582ad`, whose code is that of `dec3c594`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5731 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.
- **bug-10d3-1, 2 and 4 are fixed:** each definition of done is met. The red runs were read in the log and not repeated. bug-10d3-3 is fixed for emoji.
- **Trials:**
  - End to end in 80 columns: a refusal stays after a key for the page and goes with Esc. With a daemon that was held still, an answer is on its way in the footer, and is in the run's history once the daemon goes on. After `top` has left, the main screen, the cursor and the paste mode are back.
  - In a scratch worktree: `wrap_display` on 39000 random lines in 13 scripts and its cost (bugs 5 and 6); the panel with a command (bug 5); three refusals at once on small screens; a refusal while the filter is typed.
- **Read and found right:**
  - Every way out of `watch` goes through the same end: `q`, Ctrl-C, no more events, and a frame that cannot be drawn. The reader ends, then the screen is given back, then what was not seen is printed.
  - The loop did the same before it was moved, apart from the new branch for `Sending`.
  - A key never sends an answer without a box: the keys that close a refusal do nothing else, and in a box they are the box's.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. After `q` with an answer on its way, the shell's screen is empty for up to 5 s and nothing says what `top` waits for. A Ctrl-C there ends it, and nothing is said about the answer (tried). A line before the wait would tell the person.
  2. While the daemon does not reply at all, `top` takes no keys once a refresh is due, `q` neither (tried: 6.5 s). The refresh is awaited on the loop, as before this phase.
  3. On a very low screen, or with several refusals, the box shows the end of the words and not what they are about; at 20 columns and 5 rows only a part of the socket's path. A title that says that the answer was not taken would be enough.
  4. `last_columns` still adds up characters, so the end of a note with emoji can be out of sight in the box. What is sent is whole.
- **Calibration:** none

### Update — 2026-12-30 (bug-10d3-5 and 6 fixed; ready for review)

Commit: `7723d8bb`.

- **bug-10d3-5:** `drawn_graphemes` takes a text apart with ratatui's own segmentation and cell width, both public in the crate we have, and `wrap_display` breaks rows by it. The project's page, the approval panel and the viewer all go through it.
- **bug-10d3-6:** each piece is measured once.
- **Found while writing the test:** one grapheme can be wider than a row (a run of leading jamo, a chain of Devanagari conjuncts), and ratatui then draws nothing of it. Such a one is broken between its characters. So is an escape form wider than the row.
- **The verdict's notes:** 1, 3 and 4 are done: `top` says that it waits, the box's title says that the answer may not have been taken, and the end of a note is measured as drawn. Note 2 stays: a daemon that hangs holds the refresh, and with it the keys, as before this phase.

**Gates** at `7723d8bb`: format, build and clippy clean; every test binary passed, the library in 8 processes: 5734 passed, 0 failed, 12 ignored; `cargo test --doc` ok. Nothing under the real `~/.daemoneye/etc` changed.

**Red runs**, with the `wrap_display` of `b88582ad` and characters added up in the note:

```
test cli::render_ratatui::tests::a_command_with_arabic_is_whole_in_the_panel ... FAILED
test cli::tests::every_row_is_drawn_whole ... FAILED
test cli::commands::top_tui::tests::the_end_of_a_long_note_stays_in_sight ... FAILED
test cli::tests::a_line_of_marks_is_broken_in_time ... FAILED
test result: FAILED. 0 passed; 4 failed; 0 ignored; 0 measured; 5742 filtered out; finished in 19.39s
```

**End to end:** both runs of the updates before were repeated, with the same outcomes. Left with an answer on its way:

```
waiting for the daemon to say that it took your answer…
"approve" to run r20261230-093634-25df was not answered, so it may not have been
 taken: Failed to connect to daemon at /tmp/claude-1000/s/814175498183/scratchpa
d/e2e/home.8oW9/.daemoneye/var/run/daemoneye.sock
bash-5.3$
```

### Review verdict — 2026-12-30 (third review)

- **Verdict:** bounced
- **Bugs:** bug-10d3-7 (major). It is older than the phase, but it breaks the rule of bug-10d3-5 in the function that was written anew for it.
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `c771319f`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5734 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.
- **bug-10d3-5 is fixed for Arabic, Lisu and Tifinagh, and bug-10d3-6 is fixed.** The red runs were read in the log and not repeated.
- **Trials:**
  - `wrap_display` in a scratch worktree, 162000 random lines in 18 kinds of text, each row drawn by ratatui. No text was lost or put in another order, and no row was empty. From 6 columns on, only text with half-width sound marks has a part that is not drawn (bug 7). Below 6 columns there is also the character that is wider than the row.
  - Cost of 64 KiB in one line, debug build, 13 kinds: 7 to 88 ms.
  - The approval panel, the transcript viewer and the project's page with Arabic, emoji, katakana, jamo and conjuncts: whole in the panel, in the viewer's tool output and on the page.
  - End to end in 80 columns: a refusal under the new title; `q` with the daemon held still says that it waits, and the answer is in the run's history once the daemon goes on; Ctrl-C in the wait. The main screen, the cursor and the paste mode are back each time.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. The answer's box and the box of a refusal break their text with `wrap_words` alone, which adds up characters: of an unbroken run of 120 warning signs with a selector, 71 are drawn at 100 columns. The page puts `wrap_display` after it. The words in these boxes are the daemon's own, so this was not seen with a real one.
  2. One grapheme of exactly 65536 cells (32768 leading jamo, 96 KiB) is not drawn: ratatui's width is a `u16` and comes to 0. The code before the phase drew it. What comes after it is drawn.
  3. Older than the phase, and not its files: `wrap_line`, which breaks the diff in the file-edit approval, still adds up characters. Of a line of 124 characters with 60 warning signs, 64 are drawn at 60 columns. The viewer's prose (`wrap_words`) has the same. The diff deserves a fix of its own.
  4. At 40 columns the new title is cut after "may not have been taken"; the part that matters is there.
- **Calibration:** none

### Update — 2026-12-30 (bug-10d3-7 fixed; ready for review)

Commits: `ef25f3ba`, `89da7129`.

- **bug-10d3-7:** `drawn_pieces` gives a text in pieces that a row can hold, a grapheme wider than the row as its characters, each with ratatui's own cell width. No other measure is left in `wrap_display`.
- **Note 1:** the answer's boxes put `wrap_display` after `wrap_words`, as the page does.
- **Note 3, outside this phase and older than it:** `wrap_line`, which breaks the diff in a file-edit approval and the markdown, goes by `drawn_pieces` too, in a commit of its own. It is the same fault with the same harm.
- **Left:** note 2 (a grapheme of 32768 jamo), and `wrap_words` alone in the viewer's prose and in `/help`.

**Gates** at `89da7129`: format, build and clippy clean; every test binary passed, the library in 8 processes: 5736 passed, 0 failed, 12 ignored; `cargo test --doc` ok; both end-to-end runs repeated with the same outcomes. Nothing under the real `~/.daemoneye/etc` changed.

**Red runs**, the new tests on the code of `7723d8bb`, then `every_row_is_drawn_whole` with `wrap_line` in it on `ef25f3ba`:

```
test cli::render_ratatui::tests::a_command_with_sound_marks_is_whole_in_the_panel ... FAILED
test cli::tests::every_row_is_drawn_whole ... FAILED
thread 'cli::render_ratatui::tests::a_command_with_sound_marks_is_whole_in_the_panel' (844539) panicked at src/cli/render_ratatui_tests.rs:1264:9:
assertion `left == right` failed
  left: 19
thread 'cli::tests::every_row_is_drawn_whole' (844540) panicked at src/cli/tests.rs:370:17:
assertion `left == right` failed: at 16
  left: ""

test cli::tests::every_row_is_drawn_whole ... FAILED
thread 'cli::tests::every_row_is_drawn_whole' (848875) panicked at src/cli/tests.rs:377:17:
assertion `left == right` failed: at 17
  left: "⚠\u{fe0f}1\u{fe0f}\u{20e3}👍🏽a⚠\u{fe0f}1\u{fe0f}\u{20e3}👍🏽a"
```

### Review verdict — 2026-12-30 (fourth review)

- **Verdict:** escalated
- **Bounces:** 3 (bug-10d3-1 to 7, fixed by the architect in `dec3c594`, `7723d8bb` and `ef25f3ba`)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `59cbc42e`, whose code is that of `89da7129`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5736 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.
- **bug-10d3-7's definition of done is met.** The red runs were read in the log and not repeated.
- **Trials, in a scratch worktree:**
  - `wrap_display` and `wrap_line` on 126000 random lines in 21 kinds of text, sound marks beside escape forms among them, at widths 0 to 69, each row drawn by ratatui. No panic, no text lost or put in another order, no empty row, and every character kept its style in `wrap_line`. From 2 columns on no ASCII character was out of sight. What was: see note 1, and at 1 column the characters that are wider.
  - `drawn_pieces` with tabs, escapes, `\r\n` and C1 characters at the start, in the middle and at the end: its pieces joined are the text.
  - `wrap_line` against the one before on 20000 lines of ordinary code, prose, Japanese and tabs in up to five styles: the same number of rows and the same cells and colours drawn, from 2 columns on. Markdown with a heading, a list, a table and code: each row fits by the old measure too.
  - The diff of a file-edit approval with `; rm -rf ~/work; echo done` after 1 to 140 of seven kinds of text, at 80 columns: always whole.
  - The box of a refusal with six kinds of text at 100, 40 and 20 columns: whole. The box of an answer at sizes down to one cell: no panic.
  - Cost of 1 MiB in one line, debug build, 12 kinds: `wrap_display` 0.14 to 1.6 s, `wrap_line` 0.12 to 0.5 s (before: 0.02 to 0.06 s). It grows with the length.
  - The end-to-end run in 80 columns again: the same outcomes.
- **`89da7129` by itself:** right, and older than M54 as a fault. It belongs in the changelog of the release, as the approval's diff could hide a part of a line.
- **Scope deviations:** `89da7129` is outside the phase; it is in a commit of its own and was named as such.
- **Notes, none blocking:**
  1. A grapheme wider than the row is measured by its characters, and an emoji with a selector is one cell more than those. A warning sign with 38 sound marks or more after it, in one grapheme, at 76 columns: the sign and 35 of the marks are not drawn. The words before and after it are. Older than the phase.
  2. The comment about lam and alef in `src/cli/render_ratatui_tests.rs` now stands over the test of the sound marks, not over its own.
  3. At 20 columns the lead `note (optional): ` leaves no room for the note, so it is typed unseen.
  4. A tab in a diff is not drawn by ratatui and is not escaped, as before.
- **Calibration:** none
