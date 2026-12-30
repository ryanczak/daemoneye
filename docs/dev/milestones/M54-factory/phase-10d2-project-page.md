# Phase 10d2: A project's page

**Milestone:** M54 Factory foundations
**Status:** review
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
