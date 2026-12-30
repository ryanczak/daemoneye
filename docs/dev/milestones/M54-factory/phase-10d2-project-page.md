# Phase 10d2: A project's page

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-10d1
**Estimated diff:** ~1300 lines, half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

A person whose answer a run waits for sees, in one place, what is asked, what is behind the question and what each answer will do (README behaviours 15 and 20). For any project they see its phases, its history and its cost.

## Behaviour

1. **Enter on a project in `top` opens its page;** Esc goes back. `daemoneye factory show <project or run>` prints the same page.
2. **The page has the project,** its repository, run, branch, milestone and goal; then the question; then the phases, each with its outcome, cost and doc; the evidence; the history; and the project's other runs.
3. **What each answer does is read from the state machine:** the answer is folded into a copy of the ledger's records, and the page says what the run would do next. It is never a text of its own per gate.
4. **The evidence is what the question is about:** the diff of a proposed change; the changed files of a finished milestone; the reviewer's commit after a bounce; the summary of failed gates; the executor's words on a failed run. Evidence that cannot be read says why.
5. **Everything is masked** and its control characters are visible. Evidence is cut to 400 lines and 64 KiB, and says how many lines were left out. A page has the newest 200 history entries and 20 other runs.
6. **The page follows the run.** `top` asks again when the project it knows differs from the page's, and its keys never wait for the answer.
7. **A run that is being driven asks nothing,** whatever its ledger says yet.

## Scope

`src/factory/{view,evidence}.rs` (new), `src/factory/{mod,run_facts}.rs`; `src/ipc.rs`, `src/ipc/factory.rs`, `src/ipc_types.rs`; `src/daemon/factory/{control,mod,role_runner}.rs`, `src/daemon/factory/role_runner/escalate.rs`, `src/daemon/server/{factory,mod}.rs`; `src/cli/commands/factory_page.rs` (new), `src/cli/commands/{factory,factory_overview,mod,top_factory,top_tui,top_tui_draw,top_tui_loop}.rs`; `README.md`, `CLAUDE.md`.

## Spec

1. **View** — phases, history and the effect of an answer, from the records.
2. **Evidence** — what is behind the question.
3. **Request** — `FactoryView`, answered off the runtime.
4. **Page** — one renderer, for `factory show` and for `top`.
5. **Evidence of done** — gates, mutations, end to end.

## Acceptance criteria

- [x] The four gates pass.
- [x] Behaviours 1 to 7 have a test that fails without them (6's keys: by the loop's structure).
- [x] End to end with the built binary, a temporary home and a provider double: `factory show` and Enter in `top` show a planned milestone's question, its diff and the three effects; after an approval the open page moves on by itself.
- [x] bug-10d2-1: `grep -rhoE 'fn (a_change_is_undone_once|an_undo_that_is_still_to_come_is_said)\b' src | sort -u | wc -l` prints 2 (0 at the bounce), and both pass. The red runs are in the Update Log.
- [x] bug-10d2-2 to 4: `grep -rhoE 'fn (a_live_runs_page_does_not_ask|a_huge_change_is_not_read_whole|a_page_has_the_goal_the_phases_and_the_executors_words|a_page_has_twenty_other_runs)\b' src | sort -u | wc -l` prints 4 (0 at the bounce), and all four pass. The red runs and the new measurement are in the Update Log.
- [x] The four gates pass again after the fixes.

## Out of scope

- Answering from the page (10d3).
- `/factory` in the chat keeps its shorter texts.

## Update Log

### Update — 2026-12-30 (implemented by the architect; ready for review)

Commits: `e2d7463b`, `8db79459`.

- **Split:** answering from the page is phase 10d3.
- **`top` asks beside its loop** (`ProjectPages`), since the daemon runs git for a page.
- **A repository that is not registered** goes by its newest run's id, so the other runs are found by the repository and not by the name.
- **The parts of a line are joined with ` · `,** because breaking a line to a width drops double spaces.
- **With any detail open, `top`'s footer** now reads `esc back · ↑↓ scroll`; it offered `select` and `open`, which do nothing there.
- **From the 10d1 review:** its note 1 (a line break in a repository's path) is fixed.
- **Not tested on its own:** that the keys do not wait for a page. It follows from the spawned task.

**Gates** at `8db79459`: format, build and clippy clean; every test binary passed, the library's tests in 8 processes: 5710 passed, 0 failed, 12 ignored; `cargo test --doc` ok at `e2d7463b` (only a test was added since). Nothing under the real `~/.daemoneye/etc` changed.

**Mutations** (one build, each switched on alone; with none on, all pass):

```
a phase gets every step's cost:
  factory::view::tests::a_phase_has_the_cost_of_its_own_steps
no step's time:
  factory::view::tests::the_history_has_every_step_and_what_the_person_said
the undo is not said:
  factory::view::tests::a_proposed_change_stays_or_is_undone
the cost cap is not raised:
  factory::view::tests::an_approved_cost_cap_says_the_next_one
the effect without the answer:
  daemon::factory::control::tests::a_projects_page_has_its_question_and_its_other_runs
a kept change is not said:
  factory::view::tests::a_proposed_change_stays_or_is_undone
evidence not masked:
  factory::evidence::tests::a_proposed_change_is_shown_masked
no cap on lines:
  factory::evidence::tests::a_long_change_says_how_much_is_left_out
no cap on bytes:
  factory::evidence::tests::a_long_change_says_how_much_is_left_out
a revision that reads as an option:
  factory::evidence::tests::a_lost_repository_or_commit_is_said
evidence without a question:
  factory::evidence::tests::no_question_has_no_evidence
a live run asks:
  daemon::factory::control::tests::a_live_runs_page_asks_nothing
other repositories' runs:
  daemon::factory::control::tests::a_projects_page_has_its_question_and_its_other_runs
the name's case counts:
  daemon::factory::control::tests::a_projects_page_has_its_question_and_its_other_runs
control characters in the evidence:
  cli::commands::factory_page::tests::the_page_has_the_question_before_the_history
the page is never read again:
  cli::commands::top_tui::tests::enter_on_a_project_opens_its_page
another project's answer is shown:
  cli::commands::top_tui::tests::enter_on_a_project_opens_its_page
not broken again to a new width:
  cli::commands::top_tui::tests::enter_on_a_project_opens_its_page
a line break in a path:
  cli::commands::top::factory::tests::a_path_with_a_line_break_stays_on_its_row
headings without a run:
  cli::commands::factory_page::tests::a_project_without_a_run_has_a_short_page
no cap on the history:
  daemon::factory::control::tests::a_page_has_the_newest_steps_of_a_long_run (added after this mutation survived)
```

**End to end** (the built binary, a temporary home, a provider double; `top` in a private tmux). This is the run before the footer was changed; a second run at `8db79459` gave the same pages with `esc back · ↑↓ scroll` below them:

```
== page
╭ Project shop ──────────────────────────────────────────────────────────────────────────────────────────────╮
│shop · M1-a-page-that-says-hello · phase 1 · boundary 7s · $0.00                                            │
│  repository  …/home.kSjL/shop                                 │
│  run         r20261230-075325-6325                                                                         │
│  branch      factory/r20261230-075325-6325                                                                 │
│  milestone   docs/dev/milestones/M1-a-page-that-says-hello                                                 │
│  goal        a page that says hello                                                                        │
│IT ASKS                                                                                                     │
│  approve the scope in docs/dev/milestones/M1-a-page-that-says-hello/README.md                              │
│  read it: git -C …/home.kSjL/shop show                        │
│  factory/r20261230-075325-6325:docs/dev/milestones/M1-a-page-that-says-hello/README.md                     │
│  approve  the change stays; the architect writes phase 1                                                   │
│  reject   the change is undone, and kept as a patch in the run's record; the architect plans the milestone │
│           again, with your note                                                                            │
│  stop     the run ends; its work is on the branch factory/r20261230-075325-6325                            │
│  daemoneye factory answer shop approve|reject|stop [--note <text>]                                         │
│THE CHANGE                                                                                                  │
│  diff --git a/docs/dev/milestones/M1-a-page-that-says-hello/README.md b/docs/dev/milestones/M1-a-page-that-│
│  new file mode 100644                                                                                      │
│  index 0000000..df3966d                                                                                    │
│  --- /dev/null                                                                                             │
│  +++ b/docs/dev/milestones/M1-a-page-that-says-hello/README.md                                             │
│  @@ -0,0 +1,3 @@                                                                                           │
│  +# M1: a page                                                                                             │
│  +                                                                                                         │
│  +plan: first try                                                                                          │
│HISTORY                                                                                                     │
│  12-29 23:53  the run · started                                                                            │
│  12-29 23:53  the plan · proposed: boundary · 1s · $0.00                                                   │
│  12-29 23:53  the run · asks: boundary                                                                     │
╰────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
q quit · ↑↓ select · enter open · / filter

$ daemoneye factory answer shop approve
park park-1 of run r20261230-075325-6325 approved; the run is running
(exit 0)
== page after the answer
╭ Project shop ──────────────────────────────────────────────────────────────────────────────────────────────╮
│shop · M1-a-page-that-says-hello · phase 1 · blocker 3s · $0.00                                             │
│  repository  …/home.kSjL/shop                                 │
│  run         r20261230-075325-6325                                                                         │
│  branch      factory/r20261230-075325-6325                                                                 │
│  milestone   docs/dev/milestones/M1-a-page-that-says-hello                                                 │
│  goal        a page that says hello                                                                        │
│IT ASKS                                                                                                     │
│  README in the brief: False, earlier messages: 5                                                           │
│  approve  the architect writes phase 1                                                                     │
│  reject   the architect writes phase 1 again, with your note                                               │
│  stop     the run ends; its work is on the branch factory/r20261230-075325-6325                            │
│  daemoneye factory answer shop approve|reject|stop [--note <text>]                                         │
│HISTORY                                                                                                     │
│  12-29 23:53  the run · started                                                                            │
│  12-29 23:53  the plan · proposed: boundary · 1s · $0.00                                                   │
│  12-29 23:53  the run · asks: boundary                                                                     │
│  12-29 23:53  your answer · approve                                                                        │
│  12-29 23:53  phase 1, draft · stopped: blocker · 1s · $0.00                                               │
│  12-29 23:53  the run · asks: blocker                                                                      │
q quit · ↑↓ select · enter open · / filter
```

### Review verdict — 2026-12-30

- **Verdict:** bounced
- **Bugs:** bug-10d2-1 (major), bug-10d2-2 to 4 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `f3ebfb2d`, whose code is that of `8db79459`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5710 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed. The end-to-end run was repeated with the built binary: the same pages, and the open page moved on after the approval.
- **Trials, in a scratch worktree:** the effects after a reject (bug 1); the page of a live run with an open park (bug 2); `evidence` on changes of 1 to 300 MB (bug 3); six mutations of `view` and `effect` (bug 4); a page with 400 long lines and 200 steps renders in 40 ms in a debug build.
- **Read and found right:**
  - Apart from the undo, `effect` uses the functions the driver uses, with the limits the drive gets.
  - Git runs nothing that the repository names. Tried with git itself, the arguments of `diff` and a repository whose config and attributes name an external diff, a diff command, a textconv and filters: none ran, and the diff command did run in the control with `--ext-diff`. A revision cannot be an option.
  - A private key in a diff is masked although each of its lines begins with `+`.
  - `top` asks one question at a time, and an answer for a project that is no longer open is dropped.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. Phase 1's cost has the milestone's plan in it: a `scope` step is recorded under phase 1 (tried: a plan and a draft at $1 each give `phase-01` $2.00).
  2. A park's detail is a model's text at the same indent as the effects and above them. A detail with the line `approve  nothing changes` prints one that looks like the page's own, and the real three follow (tried). The effects could come first, or the detail could be marked.
  3. In `top` a line of a diff that is wider than the screen is cut with no mark (from the end-to-end run), so its end can go unseen by the person who approves it. `factory show` has all of it.
  4. From reading: the goal, the notes and the park's detail are not masked by the daemon's page; the client masks them with the built-in patterns only, not with the user's `[masking]` ones. The other factory texts do the same.
  5. From reading: while an answer is an error, `top` asks again every two seconds. The same goes for the page of a repository that is not registered once it has a newer run, since its name in the snapshot changes.
- **Calibration:** none

### Update — 2026-12-30 (bug-10d2-1 to 4 fixed; ready for review)

Commits: `10131b13`, `7245d87b`.

- **bug-10d2-1:** `RunState::undo_due` says whether an undo is still to come, from the ledger and `undone.json`. The runner's `undo_rejected` goes by it too, so there is one rule. The page names the undo for every answer after which the next step is a plan or a draft, says when a change stays on the branch for now, and says it at a stop. When `undone.json` cannot be read it says that the run asks again, which is what the runner does.
- **bug-10d2-2:** the page asks only when the daemon gives it a question.
- **bug-10d2-3:** no more than 256 KiB of git's output is read. Of a text that goes on, the last 64 KiB are not shown, and nothing from the point where a secret begins that ends in them. The page says `… and more, too long to be read here`, since nobody counted the lines.
- **bug-10d2-4:** two tests through `control::view`, and `a_page_knows_which_changes_are_undone` for bug 1.
- **The verdict's notes:** 1 (the plan's cost is in no phase), 2 (a park's detail has a `|` before every row) and, of 4, the goal and the notes (masked in the daemon, with the person's own patterns) are done. 3 and 5 stay.

**The measurement again** (debug build, one proposed text file of 100 MB; peak is `VmHWM` before and after):

```
100 MB, plain rows:           0.25 s, 119540 kB -> 119540 kB, answer 15904 bytes  (was 2.4 s, 119 -> 230 MB)
100 MB, a database URL each:  0.36 s, 119020 kB -> 119020 kB, answer 4084 bytes   (was 29 s, 119 -> 222 MB)
```

**Red runs** (one build of the fixed code, each old behaviour switched on alone; with none on, 38 pass):

```
undo_to is taken for the undo (bug 1, first ledger):
  daemon::factory::control::tests::a_page_knows_which_changes_are_undone
  factory::view::tests::a_change_is_undone_once
the undo is never named (bug 1, second ledger):
  daemon::factory::control::tests::a_page_knows_which_changes_are_undone
  factory::view::tests::a_change_is_undone_once
  factory::view::tests::a_proposed_change_stays_or_is_undone
  factory::view::tests::an_undo_that_is_still_to_come_is_said
a change that stays for now is not said:
  factory::view::tests::an_undo_that_is_still_to_come_is_said
an unreadable undone.json is passed over:
  daemon::factory::control::tests::a_page_knows_which_changes_are_undone
  factory::view::tests::a_change_is_undone_once
a page without a question asks (bug 2):
  cli::commands::factory_page::tests::a_live_runs_page_does_not_ask
git's output is read whole (bug 3):
  factory::evidence::tests::a_huge_change_is_not_read_whole
the executor's words are not passed on (bug 4):
  daemon::factory::control::tests::a_page_has_the_goal_the_phases_and_the_executors_words
no cap on the other runs (bug 4):
  daemon::factory::control::tests::a_page_has_twenty_other_runs
no goal (bug 4):
  daemon::factory::control::tests::a_page_has_the_goal_the_phases_and_the_executors_words
no phases (bug 4):
  daemon::factory::control::tests::a_page_has_the_goal_the_phases_and_the_executors_words
the goal is not masked:
  daemon::factory::control::tests::a_page_has_the_goal_the_phases_and_the_executors_words
the plan's cost is phase 1's:
  factory::view::tests::a_phase_has_the_cost_of_its_own_steps
a detail without its bar:
  cli::commands::factory_page::tests::a_question_cannot_pass_for_the_pages_words
  cli::commands::factory_page::tests::the_page_has_the_question_before_the_history
a stop does not say that the change stays:
  factory::view::tests::a_proposed_change_stays_or_is_undone
  factory::view::tests::an_undo_that_is_still_to_come_is_said
the unsure part is shown, or is not left out (two mutations, at 7245d87b):
  factory::evidence::tests::a_secret_cut_by_the_reading_is_not_shown
```

The last one survived at first: the test's key was never cut by the reading. `7245d87b` is the repaired test.

From the red run of the first:

```
assertion `left == right` failed
  left: "the rejected change is undone, and kept as a patch in the run's record; the architect writes phase 1"
 right: "the architect writes phase 1"


```

**Gates** at `7245d87b`: format, build and clippy clean; every test binary passed, the library in 8 processes: 5719 passed, 0 failed, 12 ignored; `cargo test --doc` ok. The end-to-end run was repeated at `10131b13`: the same pages, with the new wording. Nothing under the real `~/.daemoneye/etc` changed.

### Review verdict — 2026-12-30 (second review)

- **Verdict:** escalated
- **Bounces:** 1 (bug-10d2-1 to 4, fixed by the architect in `10131b13` and `7245d87b`)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `212175d7`, whose code is that of `7245d87b`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5719 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed. The end-to-end run was repeated with the built binary: the same pages, with the new wording and the `|`.
- **Each bug's definition of done is met.** The red runs and the new measurement were read in the log and not repeated.
- **Trials, in a scratch worktree:**
  - The ledgers of bug 1 driven through the real `RoleRunner` with a scripted model, and the branch looked at after every answer: a rejected proposal, then a `blocker`, a person's commit and a second reject; the same change at the cost cap, then an approval and, in a second run, a stop; and an `undone.json` that does not parse, then taken away. Every sentence about the change, the next step and the next question was what the run then did.
  - `masked_head` on six kinds of secret (a database URL, a `password =`, a GitHub token, a JWT, an AWS key, a GCP key of 2 KB), cut at up to 60 places each, by the end of what is read and by that of the sure part: 504 cuts, no part of a secret shown.
  - `run_head` at its limit: one byte less is whole, exactly the limit is not. `bounded_output_head` ends an endless writer in 10 ms and still has its stderr.
- **Read and found right:**
  - `undo_rejected` does what it did: without an `undo_to` it reads nothing, and the set, the subset rule, the errors and what it writes are the same.
  - `bounded_output_with` is `bounded_output_head` without a limit; its other callers get what they got.
  - What `masked_head` shows is never longer than the sure part, so a secret of up to 64 KiB that begins in it is read whole and masked.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. With an `undone.json` that cannot be read, two true things are left out: that approving a cost cap raises it, and that a stop leaves the rejected change on the branch (both tried). Nothing false is said, and the question itself names the file once the run has gone on.
  2. A diff whose first long line is longer than what is read, such as a minified file, shows its header and `… and more` only (tried).
  3. Notes 3 and 5 of the first review stay: a wide diff line is cut in `top` without a mark, which matters more once a person can answer there (10d3), and `top` asks every two seconds while the answer is an error.
- **Calibration:** none
