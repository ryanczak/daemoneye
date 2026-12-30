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
4. **What the daemon says is in the footer** until the next key, a refusal too. The keys do not wait for it. A person who quits right after Enter has still answered.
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
