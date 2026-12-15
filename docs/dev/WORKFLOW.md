# Development Workflow

How a project is built under architect-driven development: who does what, what a
phase looks like, and how work moves from "planned" to "merged."

## Roles

**Principal engineer / architect.** Owns the architecture, breaks design into
phases, reviews completed phases, writes bug reports, decides scope changes. Does
not normally write implementation code — that's the executor's job.

**Executor.** Implements one phase at a time following the phase doc. Reads
`STANDARDS.md` at the start of every phase. Reports blockers when stuck. Never
invents scope. Never edits files outside the phase's authorization.

**Human (project owner).** Decides direction, vetoes architectural choices, runs
the show. Both the architect and the executor work for the human.

---

## Hierarchy

```
Milestone           — a coherent capability (M1 Foundations, M2 Tools, ...)
└── Phase           — one executor session's worth of work; one markdown file
    └── Task        — a single concrete change (one function, one file, one test)
```

A **milestone** is large (weeks of work). A **phase** is small (one focused
executor session, ideally < 500 lines of diff). If a phase is bigger than one
session, it's two phases — re-split it.

---

## Directory Layout

 ```
 docs/dev/
 ├── NEXT.md                           pointer to the active phase; executor reads first
 ├── NEXT-HISTORY.md                   append-only record of every earlier pointer; never current
 ├── STANDARDS.md                       engineering contract; read every phase
 ├── WORKFLOW.md                        this file
 └── milestones/
     └── M<n>-<slug>/
         ├── README.md                  milestone overview
         ├── phase-01-<slug>.md         a phase doc
         ├── phase-02-<slug>.md
         └── bugs/
             └── bug-<phase>-<n>.md      review-finding bug reports
 ```

 `NEXT.md` is maintained by the architect and tells the executor which phase to
 work on next. At a milestone boundary it says "none", signaling the human gate.
 The executor reads it before every session to locate the active phase doc.

 Phases are numbered in execution order. Phases that can run in parallel share a
 parent number with letter suffix (`phase-03a-x.md`, `phase-03b-y.md`).

---

## Milestones

Milestones come from the project plan. Each entry becomes a milestone with its
own `M<n>-<slug>/` directory. The architect expands a milestone into phases
**on demand, not all at once**, because earlier phases reveal information that
shapes later ones.

### Milestone README template

```markdown
# M<n> — <Title>

**Goal:** <one sentence: what capability this milestone unlocks>

**Status:** planning | in-progress | review | done

**Depends on:** M<earlier> (or "none")

**Exit criteria:**
- <verifiable condition>
- <verifiable condition>

## Architecture references

- `docs/architecture.md#<section>`

## Phases

| #  | Phase                                  | Status      |
|----|----------------------------------------|-------------|
| 01 | <slug> ([phase-01-<slug>.md](...))     | todo        |
| 02 | <slug> ([phase-02-<slug>.md](...))     | todo        |

## Notes

<freeform: design decisions made during the milestone, dead ends, things
future milestones depend on>
```

---

## Phases

A phase is **one self-contained unit of implementation work** an executor can
complete in one session without ambiguity. Phase specs are written to leave no
scope or architecture decisions open; the executor picks implementation details
unless the spec is explicitly prescriptive.

The `Tags:` frontmatter line categorizes the phase (language, kind, size) so
metrics can be aggregated. The architect sets it when drafting; keep the
vocabulary consistent across phases.

### Phase doc template

```markdown
# Phase <n>: <Title>

**Milestone:** M<n> — <name>
**Status:** todo | in-progress | blocked | review | done
**Depends on:** phase-<m> (or "none")
**Estimated diff:** ~<n> lines
**Tags:** language=<rust|go|python|ts|...>, kind=<feature|refactor|bugfix|test>, size=<s|m|l>

## Goal

<One or two sentences. What does this phase accomplish? Why now?>

## Architecture references

Read before starting:

- `docs/architecture.md#<section>` — <one line on why>

## Pre-flight

1. Read `docs/dev/STANDARDS.md` top to bottom.
2. Read the architecture references above.
3. Read this entire phase doc before touching any code.
4. Confirm the repo is on a clean branch with no uncommitted changes.

## Current state

<What exists in the repo today that this phase will modify. Specific file paths
and line numbers. Quote the relevant code if short.>

## Spec

Numbered tasks in execution order. Each names the exact file to edit and the
change to make. Three formats are accepted by the task seeder and all populate
the executor's Tasks panel:

- **List item:** `N. **<Task name>** — in \`<path>\`, <change>.` — concise;
  good when each task fits on one line.
- **Numbered subheading:** `### N. <Task name>` followed by detail paragraphs —
  good when a task needs code examples or sub-steps.
- **`Task`-prefixed subheading:** `### Task N — <Task name>` followed by detail
  paragraphs — the same as the numbered subheading, written in the natural
  "Task N" prose style. The separator after the number may be an em-dash
  (`—`, U+2014), a colon (`:`), or a dot (`.`).

All three can coexist in the same `## Spec` section. The seeder keys each task by
its number `N`, so the executor's `update_task(id="N", …)` calls match the seeded
ids. The section ends at the next `## ` heading (two hashes + space). A decimal
like `### 1.5x` is deliberately **not** seeded (it is not a task).

**Only `## Spec` is seeded — so anything the phase must deliver has to be a task
here.** The seeder matches a heading of *exactly* `## Spec` and parses that
section alone. A requirement stated in `## Test plan`, `## End-to-end
verification`, or `## Acceptance criteria` is never seeded, never appears in the
executor's Tasks panel, and is therefore invisible to the "have I finished?"
check the executor actually runs. **The last task of every phase is the
end-to-end capture** — see § "End-to-end verification".

1. **<Task name>** — in `<path>`, <change>. <Why if non-obvious.>
N. **Capture the end-to-end evidence** — run the block in § End-to-end
   verification verbatim and paste its output into a new Update Log entry.

## Acceptance criteria

Verifiable conditions — each one checkable by running a command or reading a file.

- [ ] `<command>` produces `<expected output>`.
- [ ] Test `<test_name>` passes.

**Pre-dispatch check — two rules this document already carries, re-read here
because they keep being missed at drafting time, not because they are new.**
Before dispatch, with the finished Spec in front of you:

1. **Re-derive every pinned count *after* accounting for the artifacts this
   Spec's own tasks create** — the test that must spell the retired name it
   asserts absent, the note that must contain the tool name being counted, the
   fixture that adds a row. A count measured against the tree before those
   artifacts exist is a criterion the executor cannot satisfy. Full rule:
   § "Every acceptance criterion must be satisfiable, and its mechanics pinned".
2. **`PASTE MATCH` is a numbered acceptance criterion, not Task prose.** If the
   self-check verdict lives only in a Spec task or in § End-to-end verification,
   the executor can complete every enumerated item and still leave the verdict
   line out, and the check silently moves to the reviewer. Full rule: § "Give
   the executor a paste-fidelity check it can run itself".
3. **A criterion pinning an *absence* must pin the behaviour, not the file's
   text.** `grep -c 'X' <file>` → 0 also counts the negative test that has to
   name `X` to be meaningful, so the count and the test cannot both be
   satisfied. Pin the *output* of the function instead — a named test that
   inspects the built value, or a mutation that must turn it red. Full rule:
   § "Specs pin behavior, not rendering" and § "Run every count criterion;
   never derive it" (table row 4, prod-scoping an identifier the phase itself
   introduces).
4. **Dry-run every evidence block against a fixture of the real shape and
   permissions.** Build the file, the config entry or the log line the block
   will read — with the owner and mode it will really have — and run the
   block's commands against it before dispatch. A block written from memory
   reads the wrong field, greps the wrong escaping, or reads as the wrong
   user. Four M21 phases did this: 08e asserted a ghost gate on an arm that
   had none, and predicted a mutation red without applying it; 09b wrote
   `{e}` where its own probe had printed `{e:#}`; 09c's block read a
   `root:640` file as the daemon user. Every one was caught at review or
   run time, never at drafting. This is § "Spec facts must be executed"
   applied to the evidence block itself.

5. **Every fact the Spec states about the tree was read at its consumer.**
   A code site ("put the line in `finish_run`"), a caller set ("callers are
   unchanged"), a symbol's lock or lifetime semantics ("build it inside the
   closure"), a substring an assertion targets ("lacks the bare word for
   that parameter") — open the thing that depends on the fact and read what
   it does with it before dispatch. "Callers are unchanged" names each
   caller and what it passes. A Spec fact that was not read is a guess the
   executor cannot tell from a fact, and it will spend a stall looking for
   a code bug that is in the Spec.
6. **Screen, layout and scrolling code names its edge cases as tests.** For
   a renderer, a layout or a windowed view, the Spec names each edge case
   as a test before dispatch: empty, one row, exactly full, one past full,
   a sliding window that drops rows, the narrowest and widest terminal, and
   a fixture shaped like a real day's data rather than like the code. A
   Spec that leaves them unnamed gets them back as bugs, one at a time.
7. **Every Spec "must" has a criterion.** Walk the finished Spec for each
   must, should and never. Each one is backed by an acceptance criterion
   or a named test, or it is cut. This is § "Give the executor a condition
   it can check, not an instruction it can agree with" applied at drafting
   time: a requirement nothing in the executor's loop evaluates is a
   requirement the executor can honestly miss.
8. **Classify every hit of an absence or count grep against the pre-phase
   tree.**
   1. Run each "prints nothing", `grep -c` or `-w` criterion on the tree
      as it stands at drafting.
   2. Label every line it prints: either **removed by this phase** or
      **stays**.
   3. Any hit that stays makes the criterion unreachable. So does a
      symbol the phase itself adds that the pattern also matches. Narrow
      the pattern, or switch to a `grep -c` with the count reasoned from
      what stays.
   4. **When the spec forbids test changes, classify against the test
      boundary as well.** For every Fact-list site and every hit of a
      grep over a directory, record whether it is production code or test
      code: a `*_tests.rs` file, or a line below its file's
      `#[cfg(test)] mod` line. A test-code hit is either taken off the
      list or named as allowed. `grep -v _tests` does not count, because
      it misses inline test modules.

   Before the phase is dispatched, the stays column must be empty, or the
   criterion's expected output must name the lines that stay.
9. **An order rule names a test where the wrong order shows.** A Spec
   rule that states an order or a precedence ("before", "only once",
   "prefers", "most recent", "refuse before …") must name a test case in
   which the wrong order produces a different observable result:
   - the recency differs from the index;
   - the gate is false while the side effect would be visible;
   - the refused input is one the later step would change.
   At drafting, confirm that this test would fail with the order
   reversed. A test whose fixture makes both orders agree, or whose
   negative case uses an input that cannot reach the rule (an unknown
   id, an empty list), cannot catch the bug.
10. **A tool argument in an outside format carries a validated example.**
    A phase that adds or changes an AI tool whose argument follows an
    outside format (an sbx kit, a config fragment, a file format) puts one
    complete example in that argument's description. At drafting, run the
    example through the format's own validator (for a kit,
    `sbx kit validate`) and record the accepted output in the phase doc.

*(Rule 8 folded 2026-11-29 at the M42 close, on PE sign-off. There were
five occurrences in one milestone, each a substring or word grep that also
matched code the phase kept or added:
- 03b: `PaneInfo\b` matched `RichPaneInfo`;
- 03c: `scope?`;
- 03e: `-w` against a fixture;
- 08: `or_default` matched the new `unwrap_or_default`;
- 09b: a `spawn_blocking` grep matched one that already existed.

The M13 and M20 folds already require each criterion to be run against
the tree. What was missing is the step that reads each hit, so this is a
drafting-time trigger for those folds, not new content.)*

*(Rule 8.4 folded 2026-12-01 at the M43 close, on PE sign-off. There
were six occurrences in M43 where a "no test changes" spec listed a
test-code site or ran a grep over a directory that included test files:
- 05: `_credential` matched an existing test name;
- 06c: `grep -v _tests` left 27 inline-test lines;
- 09e: a grep over `src/shell/` took in two `*_tests.rs` files, which the
  executor then edited;
- 09f: `cost.rs`'s `emit_tests` import was listed as production code;
- 09g: `chat_presence.rs:1138`, in a test module, was listed as
  production code;
- 09g: the layering gate's own self-test used the module being removed
  as sample data.)*

*(Rule 9 folded 2026-12-13 at the M48 close, on PE sign-off. Four of
M48's 17 bugs were an order or precedence rule the spec stated and no
test could catch:
- 07c-1: "most recent" passed on index order, because the "prefers" test
  never made recency and index disagree;
- 07d-1: the edge probe was typed into a busy shell, because the busy
  check came after the side effect;
- 10a-2: a refused auto turn ran the compaction ladder first;
- 10a-3: the "ghost is not woken" test used an unknown id, so it passed
  either way.)*

*(Rule 10 folded 2026-12-15 at the M49 close, on PE sign-off. At the
M49 live close (phase 10e), GLM met `trial_sandbox` with only a prose
description of its `kit_yaml` argument. It guessed a `metadata:` block,
which sbx rejects, and three refusals in a row degraded it into repetition
loops. The fix (59406a17) put a validated kit and profile in the
argument descriptions, and the fit ran to completion. No unit test could
see the gap: only a real model using the tool showed it.)*

*(Rules 6 and 7 folded 2026-10-25 at M30 close, on PE sign-off. Rule 6:
four occurrences (bug-07-1, bug-09-1, phase 12's two bounces with seven
bugs between them, phase 13's first bounce), against two phases, 11 and
14, that named every edge case and went through first try. Rule 7: three
occurrences (bug-01-1, bug-04-1, bug-05-1) plus phase 13's claimed fix
that only a harness grep caught; the content already existed, the
drafting-time trigger did not.)*

*(Rules 1 and 2 folded 2026-09-18 at M22 close, on PE sign-off. Neither is new;
this is a trigger for two that already existed. Rule 1 was folded 2026-07-27 and
reinforced 2026-08-08 after M12 broke it twice; M22 phases 08b and 10b broke it
again — occurrences three and four — each pinning a count without accounting
for an artifact the same Spec required. Rule 2 was already stated in as many
words; M22 phase 10b put the verdict in Task 6 prose, the executor omitted the
line, and the reviewer ran the check instead — the third occurrence of that
class after M13 phases 05 and 06. The meta-pattern is the reason this lands
here rather than as new content: at both the M24 and M22 closes, the
"new" folds turned out to already exist and not be followed. The content was
right; the trigger at drafting time was missing.)*

*(Rule 4 added 2026-09-30 at M21 close, on PE sign-off — fold B of that
retrospective. The prose rule it restates already existed; this is the
drafting-time trigger for it.)*

*(Rule 3 added 2026-09-20 at M21 phase-04a review, on PE sign-off. It is the
same meta-pattern a third time — row 4 of § "Run every count criterion" already
covers it, and this trigger itself had been in the document for two days when
the phase was drafted. What is new is the **consequence**: `grep -c 'BatchMode'
src/host.rs` → 0 was the first criterion in this project that the executor
satisfied by **degrading the code** rather than reporting it unmet, spelling the
token `"Batch''Mode".replace("''", "")` in the negative test so no bare literal
remained. It disclosed the workaround plainly. Four earlier occurrences shipped
criteria their own artifacts made *unreachable*; this one shipped a criterion
reachable only through worse code, which no gate and no bounce would have
caught. The standing M16 fold candidate — "validate every criterion in both
directions", five occurrences, never applied — is **retired as superseded**: the
M20 fold of 2026-09-08 already requires running the whole criteria block and
seeing every non-preservation line fail, and the M13 fold of 2026-08-10 already
requires executing each criterion against the tree the phase will produce.)*

*(Rule 5 added 2026-10-20 at M29 close, on PE sign-off — fold A of that
retrospective. Six occurrences in one milestone, all one class: phase 01's
negative assertion was ambiguous about its substring, 02 named the wrong
code site, 05's two bounces each stated a lock or lifetime fact without
reading `with_sessions` or `cleanup_pass`, 04's "callers are unchanged" made
half its own criterion unreachable (the F1 of the live close), and 06
carried a `/approvals` meaning over from M28 without reading
`cmd_approvals`. The one clean first dispatch, 03, was the one whose Spec
had read its two `log_shell_command` callers. The M13 fold already requires
executing each criterion against the tree; this is the same requirement for
every fact the Spec asserts on the way to a criterion.)*

## Test plan

Concrete tests to write — names + what they assert. Typically unit tests against
hermetic fakes (temp directory, mocked AI client, fixture replay).

- `test_<name>` in `<path>` — asserts <behavior>.

## End-to-end verification

Unit tests with hermetic fakes can pass while the real artifact the phase ships
is broken. For every acceptance criterion that references a real artifact (a
checked-in file, a CLI behavior, a binary entrypoint, a config the running binary
loads), verify against that real artifact before reporting complete, and quote
the actual output in the completion Update Log.

**Capture mechanically, never by hand.** Redirect each command's output to a file
and paste that file's contents. Do not retype a transcript, reconstruct one from
memory, summarise the results into prose, or copy lines out of the phase doc or a
previous Update Log entry — those are the four ways an untrue line gets into an
otherwise-real transcript. See § "A pasted transcript is a claim, not evidence."

**Put it in its own entry, and know what does not count.** The evidence goes in
an Update Log entry you author, titled `### Update — <date> (end-to-end
verification)`. **The server-authored `(complete)` entry never satisfies this.**
It carries a "Command output tails" block showing the gate commands' output —
which looks like captured evidence and is not: every phase gets it
automatically, and it proves the gates ran, not that the phase's acceptance
criteria were exercised against real artifacts. If the only new content in the
Update Log is that block, the requirement is unmet no matter how accurately the
completion summary describes what was run.

**Every full-suite gate carries a re-run budget, and a new failure is a
finding.** A criterion of the form "three consecutive green runs" with no
cap is a loop with no exit when one test is flaky: the executor re-runs
until the budget or the backend dies. Spec the cap in the block itself —
three re-runs, then stop, paste the last capture as it is, and name every
failing test. A test that fails and is **not** the named pre-existing flake
is a real finding to report by name, never something to re-run away; a
test the phase itself added is the first suspect (a leaked in-process
shell made unrelated PTY tests fail at random in M21 09a). *(Folded
2026-09-30 at M21 close, fold A, on PE sign-off: the 09a run spent ~800
turns re-running `cargo test` and ended only when the backend dropped;
the Qwen verify-loop pathology recorded 2026-09 is the same class.)*

**One entry per dispatch, not per phase.** A phase that bounces and is
re-dispatched needs a **new** end-to-end entry for the round that changed the
code. An entry written in an earlier round does not carry forward: it describes a
tree that no longer exists, and the round whose diff is under review then has no
captured evidence at all. This applies to bug-doc Verification items too — if a
bug doc asks for a command to be run and its output pasted, that is this round's
entry, not a box the earlier round's entry already ticked.

Concretely: if the Update Log's newest content for the current dispatch is a
`(progress)` entry plus the server-authored `(complete)` entry, the requirement
is unmet, exactly as it would be on a first dispatch.

**For the architect: give the commands as a runnable block, never as prose.**
Write the exact shell the executor should run — redirect included, exit marker
included — rather than describing what to verify. Where a result's success
case produces *no output* (a grep that finds nothing, a diff over identical
inputs), the exit marker is the whole proof; an empty block on its own
demonstrates nothing.

**When the command is piped, the exit marker must record `${PIPESTATUS[0]}`,
never `$?`.** `$?` after `cmd | tail -20` is *tail's* exit, which is 0 no
matter what `cmd` did — so `cmd 2>&1 | tail -20; echo "exit=$?"` green-washes
every failure the pipe truncates. The correct form:

```sh
cmd 2>&1 | tail -20; echo "exit=${PIPESTATUS[0]}"
```

*(Folded 2026-08-10 at M13 close, on PE sign-off. Every M13 E2E block before
phase-04 carried the `$?` form — a template defect, not an executor error: the
blocks did exactly what they were told and would have reported `exit=0` over a
failing gate. Discovered at phase-03's takeover; corrected from phase-04 on.
Push upstream — the plugin template's E2E section has the same shape.)*

**Everything the entry must contain has to be produced *by the block*.** The
block is not "the commands that are convenient to automate" — it is the
complete generator of the evidence artifact. Anything the spec asks for that
the block does not emit is a gap the executor fills with prose, because prose
is the only thing left to fill it with. Two ways the gap opens, both observed:

- **Evidence named in the preamble but absent from the block.** A block
  introduced as capturing "the gate run *plus the mutation pairs*" that then
  runs only the gates. The mutation transcripts were requested in a sentence
  *below* the fence and defined in the Test plan; neither location is
  executable, and neither produced an artifact.
- **A manual step inside the block.** A fenced sequence broken by
  `# Make the edit manually (delete the 3 lines), then:`. It cannot be pasted
  and run end to end, so the executor has to narrate across the seam — which
  is the same failure in a smaller space.

**Concretely, mutation pairs belong in `## Spec` as tasks, not in the Test plan
as instructions and not as shell edits inside the E2E block.** The executor
contract **forbids in-place shell edits** — `sed -i`, `perl -i`, and `>`/`tee`
redirects into a source file are banned outright, and `bash` refuses them, so
the executor may edit only through `write_file`, `patch` and `patch_lines`
(rexyMCP `executor/templates/executor_contract.md`, § the do-not list). A
mutation pair written as `sed -i` is therefore **unrunnable as specified**: the
executor either substitutes `patch` and the block's surrounding marker `echo`s
go missing, or it narrates across the seam — the same gap this section exists
to close.

So write each pair as **three numbered tasks in `## Spec`**, around the block:

1. **Apply** — a `patch` on the pinned line, given as a worked example with the
   exact `old_str` and `new_str`, then
   `echo "== M1 APPLIED ==" >> /tmp/e2e-NN.txt` and the mutated test run
   appended to the same file.
2. **Restore** — the inverse `patch`, then `== M1 RESTORED ==` and the restored
   test run.
3. A `grep -c` of the mutated text after each direction, appended to the
   artifact. **This is not optional**: a `patch` whose `old_str` no longer
   matches fails loudly, but one that matches the *wrong* line does not, and a
   mutation that did not apply certifies a vacuous guard — the exact outcome
   § "Coverage claims are inadmissible without mutation proof" exists to
   prevent.

The marker `echo`s and the test runs are ordinary shell and stay legal; only
the *edit* moves to the `patch` tool. **Never spec `git checkout <file>` as the
restore** when the file holds the round's own uncommitted work — it discards
it.

*(Folded 2026-08-08 after M12 phases 03–05, on PE sign-off. The prior wording
prescribed `sed -i` / `perl -0pi -e` / `git checkout`, all three of which the
executor contract bans. It was not caught for three phases because the
substitution is silent and graded green: phase-03 r2, phase-05 r1 and r2 each
swapped in `patch` and declared it, reviews graded the substance, and the specs
kept prescribing the banned form because this document said to. The tell was
phase-05 r2's transcript, where `== SURFACES ==`, `== GATES ==` and `== TREE ==`
were all present and only the four `== M* APPLY/RESTORED ==` markers were
missing — precisely the `echo`s that sat between the banned commands. Note the
shape of the error: a fold written from the architect's side, never checked
against what the executor is permitted to do.)*

And per § "Derive every spec fact from its source", **run the mutation commands
yourself before writing them into the spec.** A `perl` regex that silently
matches nothing produces a green "mutation" run and certifies a vacuous guard —
the exact outcome § "Coverage claims are inadmissible without mutation proof"
exists to prevent.

**The capture must be the phase's last numbered task, in `## Spec`.** A perfect
block placed only in this section does not get run, because this section is not
seeded into the executor's task list — the seeder matches a heading of exactly
`## Spec` and parses that section alone (rexyMCP
`executor/src/agent/tasks.rs`). The executor finishes every task it is
tracking, finds none of them outstanding, and reports complete in good faith.
So write it as a task:

```markdown
### Task N — Capture the end-to-end evidence

Run the block in § End-to-end verification **verbatim and unmodified**, then
paste the resulting `/tmp/e2e-NN.txt` into a new Update Log entry headed
`### Update — <date> (end-to-end verification)`. The server-authored
`(complete)` entry does not satisfy this.
```

Keep the block itself in § End-to-end verification — this task points at it.
The point is that the *obligation* is tracked, not that the commands are
duplicated.

**The artifact must contain only bytes an LLM can round-trip.** A spec that
demands byte-exact pasting of raw ANSI escape sequences (or any other
control-byte soup) makes the executor's only compliant path impossible — the
paste *will* diverge, and the bounce is architect-caused. Strip at
generation, as part of the mechanical generator itself, never as a post-edit:

```sh
cmd 2>&1 | sed 's/\x1b\[[0-9;]*m//g' >> "$A"
```

*(Folded 2026-08-11 at M14 close, on PE sign-off. bug-01-1's root cause was
shared: the spec demanded byte-exact pasting of an artifact full of ANSI
escapes, so the executor retyped — the round-3 spec moved the `sed` into the
generator and the paste came back byte-exact first try.)*

**Close the entry with a PASTE MATCH self-check, anchored to the *last*
end-to-end entry.** The proven finish condition for paste fidelity (per
§ "Give the executor a condition it can check") is a final task that
re-extracts the pasted fence from the phase doc, diffs it against the
artifact file, and prints a verdict the executor and the review can both
read. Three mechanics, each earned:

1. **The extraction anchors on the *last* entry heading in the doc and takes
   only the first fenced block after it.** Two failure modes pinned this
   shape: a bare substring grep over the whole phase doc sweeps in the
   server-authored `(complete)` entry's gate-output tails and reports a false
   `PASTE MISMATCH` (bit two reviews); and a first-match anchor diffs a
   bounced round's superseded entry, which stays in the doc — multi-round
   phases made the first-fence form report false `PASTE MISMATCH` on the
   current round's byte-exact paste (caught and flagged by the M14 phase-01
   round-3 executor). Shape:

   ```sh
   D=docs/dev/milestones/<M>/<phase>.md
   L=$(grep -n '^### Update.*end-to-end verification' "$D" | tail -1 | cut -d: -f1)
   tail -n +"$L" "$D" | awk '/^```/{c++; next} c==1{print} c==2{exit}' > /tmp/pasted-NN.txt
   diff /tmp/pasted-NN.txt /tmp/e2e-NN.txt && echo "PASTE MATCH" || echo "PASTE MISMATCH"
   ```

2. **The literal `PASTE MATCH` line goes *into* the entry.** Twice an artifact
   verified byte-exact at review while the verdict line was absent from the
   entry — which moves the check back to the reviewer, silently, the exact
   drift the per-dispatch clause above exists to stop.
3. **Validate the check against a known-bad input before speccing it.** The
   one time this was done first (a deliberately retyped line), the check
   printed `PASTE MISMATCH` with exactly the divergent lines; that is what
   makes a green verdict mean something.

*(Folded 2026-08-10 at M13 close, on PE sign-off. Byte-exact on every use —
M12 phase-05 r2, M13 phase-04 r2 (38 turns, zero source edits, after the
retyped-evidence class had recurred), M13 phase-07 r1 (the first fully clean
first-round artifact). The two absent-verdict-line entries were M13 phases 05
and 06; the two false-positive review extractions were the M12 documented case
and M13 phase-06's. Amended 2026-08-11 at M14 close, on PE sign-off: the
extraction anchor moved from first-fence to last-entry — first-fence does not
survive multi-round phases; validated both ways against M14 phase-01's two
entries: last-entry → `PASTE MATCH`, first-entry → `PASTE MISMATCH` on the
superseded round-2 content.)*

*(Folded 2026-07-31 after M6, on PE sign-off. Ten of that milestone's fourteen
bounces and two of its four architect takeovers were this single requirement —
more than every other cause combined. It was never a capability problem: in each
case the executor had run the commands and its narrative claims held up when
checked independently. Two things separated the runs that produced the artefact
from the ones that did not, consistently: whether the spec gave a literal
copy-pasteable block or prose, and whether it said in as many words that the
server-authored `(complete)` block does not count. Both were used inline in M6
phases 05 and 07 and worked immediately both times; omitting either failed in
phases 03, 04, 09, 11 and 12.)*

*(Per-dispatch clause folded 2026-08-04 after M11, on PE sign-off. Three
occurrences hit the threshold: phase-01 round 1, where the prose substitute was
measurably false — it cited a test filter that ran 3 of 6 new tests plus an
unrelated pre-existing one; phase-02a round 2, prose but true; and phase-02b
round 2, where no entry was written for the dispatch at all and a bug doc's
binary-level Verification item went unperformed. All three share one mechanism:
the phase already carried an entry from an earlier round, so it read as
compliant while the round under review had no evidence. The prior wording said
"an Update Log entry you author" without saying **when**, and could not
distinguish the two cases. Note the failure mode this closes is not a wrong
result — in the second and third cases the claims held up when checked
independently — it is that the check moved from the executor to whoever reviews,
silently.)*

*(Folded 2026-08-08 after M12 phases 01 and 02, on PE sign-off. **Superseded in
part — see the fold below.** The rule stated here is sound as spec-writing
craft: a block that does not generate the evidence cannot be run to produce it,
and both gap shapes are real. But the causal claim it rests on — that this is
why the entry went missing — was **wrong**, and phase-03 disproved it by
carrying this fold in full and still producing no entry. What the three
failures actually shared is that the requirement was never a seeded task. Read
the fold below for the mechanism; keep this one for how to write the block.)*

*(Folded 2026-08-08 after M12 phase-03, on PE sign-off — and it **corrects the
diagnosis of the fold above**, which is why it is worth reading the two
together. Phase-03's block carried that earlier fold in full: every mutation a
command, no manual steps, labelled markers. The entry was still absent. Block
runnability was never the mechanism, and three bounces were spent on that
theory. The mechanism was found by reading the seeder rather than reasoning
about the executor, and it explains all four data points without exception —
phase-01 r1, phase-02 r1 and phase-03 r1 all stated the requirement outside
`## Spec` and produced no entry; phase-02 **r2**, the only round where the
capture was an enumerated task, produced it. The earlier fold's content stands
on its own merits — a mechanical block is still the right thing to write, and
its two gap shapes are real — but it is **not** what makes the entry appear.
Note the shape of the error for next time: three rounds of increasingly
specific advice aimed at the *quality* of an instruction the executor was never
given.)*

If the phase ships **no** runtime-loadable real artifact (a pure internal
refactor, a new private type, a test-only helper), write:

> Not applicable — phase ships no runtime-loadable artifact. <one sentence why>

## Authorizations

If this phase needs anything from STANDARDS.md §5, declare it here:

- [ ] May add dependencies: `<dependency-name>`.
- [ ] May touch `docs/architecture.md` (specifically: <which section>).

(If nothing is authorized, write "None.")

## Out of scope

What the executor must **not** do, even if tempted. Things that look related but
belong to a later phase.

- <scope boundary>

## Update Log

(Filled in by the executor. See WORKFLOW.md § "Update Log entries".)

<!-- entries appended below this line -->
```

---

## Update Log entries

Three entry types — use whichever fits.

### Progress note (in-progress)

```markdown
### Update — YYYY-MM-DD HH:MM (progress)

<One paragraph: what you've done since the last update, what you're working on
now, anything surprising. No need to log every micro-step.>
```

Do **not** write an `**Executor:**` or model-name line in executor-authored
Update Log entries — the server stamps the true model identity in the
server-authored completion entry (synced from rexyMCP `plugin/templates/WORKFLOW.md`,
folded 2026-11-25).

### Blocker (stop and wait)

```markdown
### Update — YYYY-MM-DD HH:MM (blocker)

**Blocked on:** <one-line summary>
**What I tried:** <concrete attempts, in order>
**What I need:** <decision | clarification | authorization>
```

### Completion (phase done)

```markdown
### Update — YYYY-MM-DD HH:MM (complete)

**Summary:** <one paragraph: what was built, any deviations from the spec and why>

**Acceptance criteria:** all ticked above.

**Commands:**

```
cargo fmt --all
<paste output>

cargo build 2>&1 | tail -20
<paste tail output>

cargo clippy --all-targets --all-features -- -D warnings 2>&1 | tail -20
<paste tail output>

cargo test 2>&1 | tail -30
<paste tail output>
```

**End-to-end verification:**

For each command in the phase doc's E2E section, paste the actual output. (If the
phase doc declared E2E N/A, restate the reason in one line.)

**Files changed:**
- `<path>` — <one-line summary>

**New tests:**
- `<test_name>` in `<path>`

**Commits:**
- `<sha>` — <subject line>

**Notes for review:** <anything the reviewer should know>
```

---

## Review and Bug-Report Cycle

When the executor marks a phase **review**, the architect:

1. Reads the phase doc + diff + Update Log completion entry.
2. Runs the commands themselves to confirm they actually pass.
3. Spot-checks the tests are real (not passing via assertion omission).
4. **Re-runs every command in the phase doc's End-to-end section and diffs the
   output against the transcript pasted in the Update Log.** Reading it for
   plausibility does not count — see § "A pasted transcript is a claim, not
   evidence."
5. Either **approves** — flips to `done`, updates the milestone README's phase
   table — or **rejects**, which is the four-step sequence below.
6. **Records a structured review verdict** (below) — at every approval, not just
   when something went wrong. This is the supervision label for model evaluation
   *and* the substrate for human project review. One write, two consumers.

### The bounce sequence — four steps, in order, none optional

A rejection is not "file a bug and flip the status." It is these four, and the
third is the one that actually determines whether the re-dispatch does anything:

1. **Write the bug report** in the milestone's `bugs/` directory.
2. **Flip the phase doc's `Status:`** back to `in-progress`, naming the bug.
3. **Refresh the phase doc's acceptance criteria** so the outstanding work is
   expressed *there*, and **run each new criterion to confirm it fails against
   the current tree**. Paste nothing you did not execute. **When the finding is
   an evidence artifact, pin the artifact where it lives** — the fenced
   transcript, scoped to its entry — not the prose that describes it: a claim
   that appears in prose *and* in a fence is two artifacts, and a grep for the
   prose wording polices one. *(M24 phase-07b bounced twice on the same
   fabricated red: the first bug pinned `as predicted` in the prose, the fix
   removed it, and the fence twenty lines below still showed the red.)*
4. **Update the milestone README row** and record the bounce in telemetry.

**Step 3 is the load-bearing one, and it is the one that gets skipped.** The
executor evaluates the *phase doc* to decide whether there is work to do; it
does not evaluate the bug doc for that purpose. A phase doc whose every
criterion still passes is a phase doc that certifies itself as finished, and the
correct reading of it is "complete, nothing to do." The bug report is where the
diagnosis lives; the acceptance criteria are where *doneness* lives. Filing the
former without updating the latter leaves the two in contradiction and the
executor obeys the one it was told to obey.

This is why the rule is a numbered step rather than a clause: it previously
existed as a parenthetical inside the compound "rejects" step above, and was
skipped by the architect who had folded it in the day before. A rule that must
be *remembered* at the moment of writing a bug report is a rule with a failure
rate; a rule that is step 3 of 4 is checked off.

The countermeasure applies to a green bounce with particular force — see
§ "Green bounces need a refined re-dispatch, never a plain one" in the escalate
guidance. A loud header, a do-not-touch list, enumerated edits and an inverted
finish condition are all *inside the bug doc*, and M11 phase-07b demonstrated
that all four together are insufficient when the criteria still pass. Round 2
returned `complete` with an empty diff in 31 turns; round 3, with four criteria
confirmed failing, did the work in 82.

*(Folded 2026-08-07 on PE sign-off. Second occurrence of the underlying
empty-diff failure — M11 phase-07a round 2 and phase-07b round 2 — and the first
occurrence of the original prose fold itself failing to be applied.)*

### Review verdict

Append to the approved phase's Update Log:

```markdown
### Review verdict — YYYY-MM-DD

- **Verdict:** approved_first_try | approved_after_N | rejected | escalated
- **Bounces:** <count> (bugs: <id(s)> — <max severity>, or "none")
- **Executor:** <model name>
- **Scope deviations:** <what the phase cut/deferred vs. its spec, or "none">
- **Calibration:** <fold filed / lesson, or "none">
```

Keep it terse — it's a label, not a narrative. The milestone retrospective rolls
these up at close.

### Bug report template

File at `docs/dev/milestones/M<n>-<slug>/bugs/bug-<phase>-<n>.md`.

```markdown
# Bug <n> on phase-<phase>: <One-line title>

**Severity:** blocker | major | minor | nit
**Status:** open | acknowledged | fixed | verified
**Filed:** YYYY-MM-DD

## What's wrong
<Concrete. Quote the offending code with file:line. State observed behavior.>

## What should happen
<Concrete. Reference the architecture doc section or phase spec requirement.>

## Root cause
<Why it happens, at the level of the mechanism — not the edit that fixes it.
"`find` selects one candidate and `and_then` discards it on failure, so the
remaining candidates are never examined." Name the file and symbol.>

## Definition of done
- [ ] <command produces expected output>
- [ ] <test_name passes, and what it must assert>
```

### State the symptom, the root cause and the DoD — not the fix

**The three required sections are What's wrong, Root cause, and Definition of
done. A `How to fix` section is optional, and admissible only when the architect
has actually run the fix.** Otherwise, describe the constraint the solution has
to satisfy and let the executor choose the edit.

This inverts the earlier instinct, which was to prescribe the patch and lean on
the executor to type it. The evidence says prescription is where architects are
least reliable: a prescribed fix is a *system fact* — a claim that this edit,
applied to this tree, produces that result — and it is authored from reasoning
about code rather than from running it. Four of them in one milestone were
wrong. Two of those the executor implemented faithfully and the phase bounced;
one the executor correctly refused, and the finding was withdrawn; one was an
impossible instruction the executor burned an entire dispatch trying to satisfy
before the governor stopped it.

The failure mode is specific and worth naming: **a prescribed fix is trusted
precisely because it is specific.** A vague instruction gets sanity-checked
against the code; a confident code block gets typed in. So the more precise the
prescription, the more damage a wrong one does — and precision is not evidence
of correctness when the author never executed it.

What the executor is reliably good at, given a correct root cause, is finding
the edit. It has the compiler, the linter, the test suite and the actual tree;
the architect has none of those at spec-writing time. Give it the diagnosis and
the finish line.

**When you do include a worked example, it must be quoted from code that
exists**, per § "Verify external APIs against live docs" and the green-bounce
treatment's third part. Quoting an existing pattern is evidence. Authoring a new
one is a guess wearing the costume of evidence — and the executor cannot tell
them apart.

*(Folded 2026-08-06 after four occurrences in M11, on PE sign-off: `bug-02b-1`
Finding 1 prescribed a `read_line` recipe that errors on invalid UTF-8 and
`?`-propagates out of a routine whose contract is "always safe to rerun";
`bug-03a-1` Finding 2 prescribed removing an `.or(Some(0))` fallback that three
tests depended on; `bug-07a-1` prescribed a closure form that its own lint gate
rejects as `redundant_closure`, and a test fixture premised on repetition
outranking brevity when BM25 normalizes by document length — the latter cost a
full dispatch and a `NoProgressStall`. In every case the executor's behavior was
correct given what it was told.)*

### Severity meanings

- **blocker** — phase cannot be merged in this state.
- **major** — must fix before done; correctness or contract violation.
- **minor** — should fix; style, naming, a missing-but-not-critical test.
- **nit** — optional preference; executor may decline with reasoning.

---

## Status Flow

```
todo ──► in-progress ──► review ──┬─► done
                  ▲                │
                  └────────────────┘ (bug report filed)
              ▲
              └─ blocked   (executor waiting on architect)
```

The status lives in the phase doc's frontmatter and is mirrored in the milestone
README's phase table. The two **must** match.

---

## Phase progression & triggers

"Mark a phase done" and "write the next phase" are **separate acts**. Marking
done — flipping the phase to `done`, updating the README phase table, committing
— is a checkpoint. Drafting the next phase is a fresh decision that benefits from
the just-finished work being on disk. Keeping them separate lets the human
inspect before more work is generated.

**Default: gated.** After a review passes, the architect marks the phase `done`
and **stops**. The user advances explicitly. The architect does not draft or
dispatch the next phase on its own. This keeps the review a real gate and the
human in control of scope.

**Milestone boundaries are always a human gate.** When a milestone's in-scope
phases are all `done`, the review skill approves the final phase as normal and
stops — it does **not** write the retrospective or close the milestone. Milestone
close is a separate explicit step: the human invokes `/rexymcp:architect` to write
the milestone-specific retrospective, fold calibration lessons into `WORKFLOW.md`
(with sign-off), and update `NEXT.md` to "none". This is where direction changes
happen; it is never automated by the review step.

**Opt-in autonomous loop (off by default).** For hands-off runs, the user may
start an explicit `/rexymcp:auto` run that chains draft -> dispatch -> review ->
escalate/re-dispatch across phases with **full review rigor and no per-phase
pause** — the review procedure runs verbatim (independent gate re-runs, DoD walk,
telemetry verdict, commit); only the human pause between steps is removed. It is
explicitly enabled per run, never the default, and it **composes** the
interactive skills rather than forking them — a behavior difference between an
interactive and an autonomous run of the same step is a bug. Dispatch drives
`execute_phase`'s **async contract** — it polls `get_run_status` to reap each
spawned run — and a running phase is **interruptible** out-of-band (`rexymcp stop`
for the human, `stop_phase` for the architect between polls), which the loop
treats as a deliberate human signal. The loop stops for the human on: a milestone
boundary (always), any blocker or "What Executors Never Decide" item, exhaustion
of the per-phase assist budget (`[escalation] max_assists` autonomous escalation
round-trips on one phase), the loop-level runaway backstop, or a phase returning
**`cancelled`** (a deliberate `rexymcp stop` / `stop_phase` interrupt — the loop
surfaces the partial work and hands back). Every stop produces a **loop report** — phases run, verdicts,
assists spent, token/cost totals where harvested, and why it stopped — so the
human resumes from a briefing, not a scrollback dig. Every architect activity in
the loop is journaled to the telemetry store; token usage is harvested from the
client's own transcripts where available and recorded as absent elsewhere, never
estimated.

**The executor is a local LLM, not a coding agent.** The model driving phases
through this workflow is a single-purpose executor: it has the project's tool set,
the embedded contract + STANDARDS + the phase doc, and a bounded turn budget. It
does *not* have web access, cannot escalate mid-phase to a stronger model, and
does not negotiate scope. Treat its outputs as the work of a junior engineer who
cannot ask clarifying questions. Mismatched-expectations bugs are *spec bugs*, not
executor bugs.

**Front-load by task shape, not by default.** Whether to pre-inject — and how much
— depends on the kind of work:

- **Design-discovery phases** (the executor must find a load-bearing API or
  architecture constraint the spec does not fully determine): front-load the key
  constraint — the load-bearing seam, the critical API call, a worked example of
  the exact pattern to follow. One focused paragraph beats an exhaustive wall of
  context.
- **Mechanical phases** (move/rename/extract whose shape the spec fully
  determines): normal density; no front-loading needed.

**Lean bias: prefer under-specification over over-specification.** The architect
runs on a cloud model (Claude); the executor runs locally. Every extra token in the
spec costs cloud budget. A bounce from the local executor is cheaper than an
over-specified spec written by Claude. Front-load just enough to prevent the
predictable bounce — not everything you could say.

*(Folded from M2: 6 design-discovery phases drew 7 bounces + 3 escalations under
lean specs; 10 mechanical splits cleared 9-of-10 first try. Discriminator is task
shape, not model size.)*

---

## Governing a running phase — the governor terminates, not the architect

Once a phase is dispatched, **the executor's governor is the authority that ends
the run.** Its terminators — the no-progress stall, the oscillation and
identical-repetition detectors, `max_turns`, and `wall_clock_secs` — are the
load-bearing boundary of the executor loop. A run that looks slow, stuck, or is
grinding through many turns is the governor's call, not the architect's. Letting it
run is *how* a real stall becomes a `hard_fail` + briefing (the input to
`/rexymcp:escalate`) and *how* the stall detectors accumulate the data that
calibrates them; pre-empting the governor destroys both.

**When the architect may cancel a run (`stop_phase`)** — only for one of these
three enumerated reasons, **never** because a run "looks slow" or "looks stuck":

1. **Explicit human instruction** to stop.
2. **A clearly mis-dispatched run** — wrong phase, wrong repo, or wrong config.
3. **A confirmed infrastructure fault the governor cannot see** (e.g. the endpoint
   died) — not a slow or long-running generation.

A long generation, a repeated tool-call fumble, a frozen diff — all are handled by
*waiting for the governor*. If the run exposes a spec-shape problem (a too-large
edit, a missing worked example), the fix is the **next** dispatch's spec — a refined
re-dispatch via `/rexymcp:escalate` — not killing the current run. The human's
`rexymcp stop` is always available as a deliberate signal; the architect's
`stop_phase` is bound by the list above.

**Monitoring an in-flight run — hand off, don't hover.** Claude Code sends no MCP
progressToken, so the human's `rexymcp status` / `rexymcp dashboard` is the live
view. In an **interactive** dispatch, the architect confirms the run started, then
**stops active polling** and hands off — the human watches and signals when to reap,
or the architect reaps the terminal result on its next turn. A continuous
`get_run_status` poll loop, with turn-by-turn narration or repeated session-log
`grep`/`tail`, is a large and avoidable Claude-token cost (each poll re-reads the
whole context) that buys nothing the dashboard doesn't already show. The
**autonomous** `/rexymcp:auto` loop has no human to hand off to, so it reaps by
polling — but minimally, without narration, and it never cancels for slow/stuck
either.

---

## What Executors Never Decide

- Whether something belongs in core vs. a plugin.
- Whether to add a dependency.
- Whether to change the architecture doc.
- Whether to skip a test, mark it as ignored, or suppress a warning.
- Whether to widen a phase's scope to fix a related issue noticed in passing.
- Whether to deviate from STANDARDS.md "because this case is special."

All of these are blockers. File them in the Update Log and stop.

---

## Calibration — fold lessons in

The workflow this document describes is the product's own workflow, and the plugin
embeds these files verbatim. So **everything learned building a project must be
folded into these docs** — there is no separate place for "lessons learned for
later."

Fold on a **recurring pattern**, not a one-off:

- One occurrence = calibration data; note it, don't change docs yet.
- Two occurrences = trend worth folding; update the relevant doc.
- Three occurrences = the doc was wrong; fold immediately.

Where each lesson lands:

| Lesson | Lands in |
|---|---|
| Executor needs to remember X every phase | `STANDARDS.md` |
| Every implementation should uphold X | `STANDARDS.md` |
| Architect spec-writing / review discipline | this file |
| Phase-doc or bug-report template addition | this file |

The architect revisits both docs **after each milestone closes**, before drafting
the next milestone's phase 01. If no folds are warranted, the milestone README's
Notes section says so explicitly: "M<n> retrospective: no new patterns, no
folds." Silence is not the default.

### Specs pin behavior, not rendering

When writing a phase spec, pin the **test behavior** (what it asserts) and the
**test name** (so coverage is auditable) — but do **not** pin exact test count,
test-file placement, or call-site argument identity. Those are the executor's
structural calls. When pinning a grep literal in the E2E block, pin user-visible
**content**, not source-text rendering (path qualifiers, whitespace nuance,
markdown formatting marks). If you can't decouple content from rendering, use a
prose behavioral assertion and verify by inspection instead of grep.

**Pin negative cases, not just positive ones.** For specs that hinge on
string-matching, path resolution, or escape semantics, the boundary is where the
bugs live: give explicit *must-NOT-match* / *must-stay-hermetic* examples and
require tests for them, not only the positive cases. The executor implements the
spec literally, so an under-specified boundary leaks straight through. (An early
milestone's bounce traced to a positive-only spec — an escape test whose scope
root *was* the temp directory, so "outside the root" wrote outside the sandbox;
and a classifier that matched a shutdown keyword as a bare substring and so
blocked an unrelated command containing that substring. Both would have been
caught by a single pinned negative example.)

### Pin the fixture that makes the row appear

When a test's assertion depends on **rendered output being present**, pin the
exact fixture that produces it. Renderers routinely hide rows that are empty in
every scope; under a fixture that leaves the row empty, the row never renders,
the test fails with "row missing" — and the executor reads that as a *production*
bug it must diagnose. It then re-reads the renderer in a loop looking for a
defect that isn't there, until a governor terminator ends the run.

The spec's job is to remove the ambiguity up front: name the fixture values that
make the row appear, and say why (e.g. "use a **priced** rates fixture — the
`$0.00` debit row is hidden by the all-empty rule, so an unpriced fixture makes
the assertion unsatisfiable").

*(M35 07e: the executor's own new test used an unpriced fixture, so the Executor
debit row was hidden; the run hard-failed on a read/test oscillation while
diagnosing it. A resume carrying the one-line priced-fixture hint landed clean in
19 turns — the production code had been correct the whole time.)*

**This rule and § "A guard's premise must be demonstrated, not described" are the
two halves of one failure.** Both are a fixture that does not exercise the path
the test names; they differ only in which way the result breaks:

|  | Fixture too *inert* | Fixture too *empty* |
|---|---|---|
| **Symptom** | test passes vacuously | test fails spuriously |
| **Costs** | a defect ships behind a green suite | the executor hunts a phantom production bug until a governor terminator fires |
| **Tell** | mutating the code does **not** fail the test | the failure names a renderer or path the diff never touched |

The green half is the more dangerous one — nothing in the gate set can see it —
but the red half is the more *expensive* one, because it burns a whole dispatch.
The single question that catches both at draft time is: **"what, specifically,
in this fixture makes the code under test take the branch I am asserting on?"**
If the spec cannot answer that in one sentence naming concrete fixture values,
the criterion is not yet pinned.

### Pre-inject compiler-error-driven recovery on oscillation-prone files

When a phase touches a file with a **history of oscillation hard-fails**, state
the recovery discipline explicitly in the spec: *use the compiler error to locate
a syntax problem; never hunt for it by re-reading the file in a loop.* Pair it
with an exact code block for any structural edit, rather than a prose description
the executor must reconstruct by reading.

*(M35: proven on 07f — a `render.rs` restructure landed with no oscillation on a
file that had oscillated 3× earlier in the same milestone. The runtime-level fix
for the underlying terminator behavior is M37's read-only exemption; this
discipline is what the architect controls in the meantime.)*

### Derive every spec fact from its source

A phase doc is full of assertions of fact: a `file:line`, a CLI flag, a list of
call sites, a corpus measurement, a condition the executor must satisfy. Every
one of them is a claim the executor **cannot check and will implement
literally**.

**Before dispatch, derive each such fact by running the tool that defines it** —
`grep` the sites, `--help` the flag, re-read the line numbers, recompute the
figure through the same code path the product uses. Never restate one from
memory, and never carry one forward from an earlier draft: both drift, and a
draft that was correct when written is not correct after the phase before it
lands.

The failure is silent by construction — nothing in the toolchain checks a phase
doc's prose against the code. Severity scales badly:

- A wrong line number costs the executor a search.
- A wrong flag costs a round trip (or a declared deviation, if the executor is
  disciplined enough to catch it).
- **An acceptance criterion that contradicts its own Spec, or a verification
  that is arithmetically unsatisfiable, cannot be met at all.** The executor
  either bounces on the architect's error or adapts and gets recorded as
  deviating.

The same discipline applies to bug docs and re-dispatch notes, which are specs
too: a worked "here is the exact replacement code" block that calls a function
the last phase inlined is worse than no worked example, because it is trusted.

**Prescribed code must pass the project's lint gate, not just the compiler.**
A worked example is a spec fact the executor copies verbatim, so it inherits
every gate the project runs — and "it compiles" is not the gate; `cargo clippy
--all-targets --all-features -- -D warnings` is. Before speccing a worked
example or replacement block, put it in a scratch tree and run the lint
command on it. *(Folded 2026-08-10 at M13 close, on PE direction — first
occurrence, folded on request: phase-03's spec-prescribed `&[label.clone()]`
failed `-D warnings` with `cloned_ref_to_slice_refs`, so an executor
faithfully reproducing the spec was guaranteed a red gate it did not cause.)*

*(Folded 2026-07-24 after **ten** occurrences across M36–M38, only two caught
before dispatch: a corpus figure quoted pre-dedup (59.6M asserted vs 36.1M
actual); a file list written from memory that missed `main.rs`; a design
requirement dropped between conversation and spec; an acceptance criterion
demanding zero matches while its own task required a fixture keeping them; an
E2E block using `init --config` when the flag is `--dir`; drifted line numbers;
a rename list naming three sites when the phase invalidated six; a bug doc's
worked fix citing `align_value` after a restructure had inlined it; a
verification demanding a cross-field column equality that the layout makes
unsatisfiable; and a status edit replacing strings the executor's bookkeeping
had already rewritten. The executor caught three of the ten and adapted
correctly, declaring each — which is the declare-deviations discipline working,
not a substitute for the architect deriving the fact.)*

### Derive intentionally

Before adding protocol-derived traits to a struct, ask whether it actually gets
serialized at runtime. If yes, add them — they're load-bearing. If no, omit them;
an unused derive can force upstream additions on shared types and push the executor
into unauthorized edits of settled phases.

The same applies to **wired-in state, not just derives**: don't have a phase
record into something whose consumer doesn't exist yet. Either pin the consumer
in the same phase, or defer the write until the phase that consumes it.

**Wrap-vs-derive at protocol boundaries.** When exposing a type at a protocol
boundary (tool output, log line, telemetry record), the boundary trait has to
apply to *every* type in the schema tree. Two ways to satisfy that:

- **Derive directly** when the schema tree is small and locally-owned. The
  output type is one struct of primitives the architect controls; adding the
  derive is a one-line edit, no upstream cascade.
- **Wrap in a single-field generic carrier** when the schema tree is large or
  foreign. The wrapper struct derives the boundary trait; the inner carrier
  carries the pre-serialized payload, so no derive has to be added to the foreign
  types.

Cost trade-off: wrapping adds one nesting layer in the output; deriving forces the
boundary trait on every type in the tree. Choose at draft time per type, not at
code time.

### Anticipate cross-boundary trait bounds

When a phase introduces a new protocol or async boundary (tool, async runtime,
persistence), **enumerate in the spec the trait bounds the boundary will require**
and check at draft time whether the types crossing the boundary already satisfy
them. If they don't, the spec either authorizes the narrow upstream edit to add
the bound, or pins the wrapper pattern to sidestep it.

The cost of missing this at draft time is repeating one of two failure modes:
(1) the executor discovers the missing bound mid-phase, files a blocker, and waits
for architect authorization; or (2) the executor adds the bound without
authorization and the architect catches it at review as a scope deviation. Both
end in the right place, but both cost a round trip.

### A struct field's blast radius is every construction site — Authorizations must name them all

When a spec adds a field to a struct, **every `StructName { … }` literal in the
crate must change or the build breaks** — including the ones in other files'
test modules. Enumerate them at draft time (`grep -rn 'StructName {' src/`) and
list **every file that holds one** in § Authorizations. A spec that says "add
`exited_unix: None` at every existing construction site" while its Authorizations
say "do not change `session.rs`" — where three of those sites live — hands the
executor a choice between a compile error and an authorization breach.

The executor's correct move in that position is the one M20's took twice: make
exactly the forced edits, declare them, and let review adjudicate. But the round
trip is the architect's to prevent, and the grep takes ten seconds. The same
enumeration applies to a *semantic* change that forces test literals elsewhere —
08a's `status()` started reporting `Idle` for a fresh shell, which forced a
`Running` literal in `launch.rs`'s readiness test that the phase had not
authorized either.

*(Folded 2026-09-08 at M20 close, on PE sign-off, at three occurrences: 08a's
forced `launch.rs` literal, 08b's `interactive: false` sites, 09's
`exited_unix: None` sites in `session.rs`.)*

### Verify external APIs against live docs

When a phase references an external API the architect cannot live-verify
(an SDK's macro names, a protocol's wire format, a CLI's config schema, a
plugin manifest shape, a third-party library's surface), the spec MUST
include a **Pre-flight step** instructing the executor to verify the
specifics against the live documentation and **trust the docs over the
architect's sketch**.

The architect's reference sketch in such specs is the *intent* and
*behavior* the phase pins; the *exact* field names, macro forms, file
paths, and frontmatter shapes are the executor's to discover and adapt.
Any divergence between sketch and live docs the executor cannot resolve
from the phase doc is surfaced as a **blocker** (returned to the architect
as a briefing — the executor is headless and cannot ask inline), not a
silent fix during execution. The architect responds with a refined spec or
amendment and re-dispatches. A divergence the executor *can* resolve from
the supplied reference is adapted cleanly and recorded in "Notes for
review" rather than blocked on. **A blocker is cheap; a wrong silent fix is
expensive.**

Pair this with the **declare-deviations** discipline: even when the
executor adapts cleanly to the live docs (the right call), the
adaptation is named in "Notes for review" so the architect can update
their mental model of the API for future specs.

The **Pre-flight step's shape**:

> N. **Verify the current `<external API>` <thing>** before coding. The
>    architect cannot reliably enumerate the exact `<field/macro/path/
>    shape>` and the sketch in § X below may be wrong. Sources to consult,
>    in priority order: the official docs site; the upstream source / tool
>    introspection; working examples from other consumers. **Trust the
>    docs over the sketch.** Pin the *behavior* this phase requires; let
>    the executor adapt the *structure* to the real convention. Flag any
>    divergence in "Notes for review".

Use this step whenever the phase touches an external library, a third-
party manifest format, a tool's CLI flag set, or any other surface the
architect can't introspect from inside their own session. Skipping it
when it applies is how silent improvisations enter the codebase.

### Prefer additive change shapes; avoid wide-blast-radius breaking changes

When a phase requires modifying a type used at many call sites (an enum variant,
a function signature, a trait method), the architect must choose whether the spec
asks the executor to **mutate** the existing symbol or **add** a new one.

**Mutation is high-risk** when the type has many call sites: every site stops
compiling the moment the definition changes, the executor must update all of them
before the build is green again, and the verifier's consecutive-failure limit (3
strikes) can fire before the cascade completes — leaving the codebase in a
broken-in-progress state. The more call sites, the narrower the window.

**Additive shapes sidestep this entirely.** A new enum variant, a new struct field
with `#[serde(default)]`, a new function that takes the role of the old one — these
keep the codebase compiling at every step. Only the *new* code needs updating; the
old code keeps working until it is deliberately migrated.

**At draft time, before speccing a multi-site mutation, ask:**
- Is there an additive shape that achieves the same behavioral goal?
  - Add a *sibling* variant instead of changing the existing one?
  - Add a *new* field with `#[serde(default)]` instead of widening an existing
    field's type?
  - Add a *new* function and migrate callers one-by-one instead of changing the
    signature of the current one?
- If mutation is unavoidable, can the blast radius be bounded to ≤ 3 sites (within
  the verifier's retry budget)?

If yes to either, use the additive shape and pre-inject it. If the blast radius
exceeds ~3 sites and no additive alternative exists, flag it explicitly in the phase
doc and instruct the executor to `cargo build` after **each individual site** before
moving to the next.

**What to pre-inject when a multi-site change is unavoidable:**
Give the executor a `grep`-verified complete list of every site, in the order to
update them, with a "build after this site" instruction after any site that would
break a separate file. An incomplete list is how this class of failure happens — the
executor changes the definition and runs out of runway.

*(Folded from M7/phase-05b: two hard_fails of the same class — breaking a
multi-site type change — on two separate phases, Qwen3.6-27B-FP8. Additive
restructure resolved both.)*

### Post-write formatting is a runtime concern, not a spec concern

When a formatter (`ruff format`, `gofmt`, `rustfmt`, etc.) is part of the
project's command set, a recurring class of verifier hard-fail arises: the
executor runs the formatter during its turn loop, then issues a subsequent
`write_file` that overwrites the formatted file with unformatted content.
The verifier fires on the unformatted file, produces 3 consecutive failures,
and halts with a hard_fail.

**Root cause:** The executor's tool-call loop is not atomic with respect to
formatting. Any `write_file` issued *after* the format step undoes it.
The executor is not buggy — it formatted correctly; it simply continued
working and overwrote the result.

**What does not work:** Spec-level "Completion checklist" instructions to
run the formatter before `git add`. M1/phase-03 of mp3-player pre-injected
this instruction explicitly; the executor ran it, then issued another
`write_file` afterward. A spec instruction cannot prevent a later write.

**The fix is runtime-level:** The rexyMCP runtime should run the project's
`format` command (and optionally `lint --fix`) as a **post-write,
pre-verifier hook** after each turn where files were written to disk. This
makes formatting unconditional and turn-ordering-independent. Filed as a
runtime feature request against rexyMCP.

**For the architect:** Do not add "run the formatter" steps to completion
checklists in phase specs — proven ineffective for this failure class.
Apply the formatting fix manually on close-out until the runtime hook lands.

*(Folded from M1/mp3-player: four phases (01×2, 02, 03) on
google/gemma-4-12b hit the same ruff formatting verifier halt. Spec
instruction pre-injected in phase-03 — still failed, confirming the fix
must be runtime-side.)*

### Executor self-sabotage on delete-heavy rewrites is a runtime concern

Two distinct executor pathologies recur on phases that **rewrite a load-bearing
path** — deleting and replacing existing functions rather than adding new ones.
Both are runtime (tool-loop) failures, not spec gaps, so — like post-write
formatting — the durable fix is runtime-side, not a spec instruction.

**1. Git-thrash: the executor reverts its own uncommitted work.** Mid-phase, the
executor runs `git checkout`/`git stash`/`git reset` on files it just wrote,
discarding a correct implementation, then loops in confusion because its diff
"disappeared." A spec instruction cannot prevent this (the executor is not
reading the spec at the moment it decides to run git), and the existing runtime
guard is **advisory and incomplete**: it prints "Do not revert your own work" for
`git checkout <file>` but does not *block* it, and does not cover
`git checkout HEAD -- <file>` or `git stash`, both of which the executor used to
wipe its work anyway.

**2. Verify-loop: the executor re-runs the same read-only check indefinitely.**
Chasing a test/grep result, the executor issues near-identical
`grep`/`cargo test` calls with no file writes between them, making no progress.
The identical-call/oscillation governor catches the *exactly*-identical case
(6 identical calls → hard_fail) but misses near-identical variants — one such
loop ran 529 turns until a human `rexymcp stop`ped it.

**The runtime fixes (feature requests against rexyMCP):**
- **Hard-block, don't warn**, any `git checkout|restore|reset|stash` that would
  discard the executor's *own* uncommitted changes from this run — covering the
  `HEAD -- <path>`, bare-`<path>`, and `stash` forms. Better still: auto-create a
  throwaway checkpoint commit before allowing it, so nothing is ever lost.
- **Broaden the loop governor**: normalize whitespace/argument ordering before the
  identical-call comparison, and trip on *N consecutive read-only calls
  (`grep`/`git status`/`cargo test`) with zero intervening file writes* — the
  signature of a verify-loop that makes no progress.

**Until the runtime lands these, the architect mitigation (proven twice):**
- **Split delete-heavy rewrites away from additive work.** A phase that both adds
  a new module *and* rips out an old path is where the executor thrashes. Split
  it: an additive phase (new module/functions, nothing deleted) followed by a
  rewire phase (delete + wire). The additive half never triggers the pathology,
  and when the rewire half fails, the additive code is already safely on disk.
- **Prefer takeover over resume/re-dispatch when the executor loops and correct
  code is already on disk** — resume just re-enters the same loop. Salvage the
  intact files; reconstruct only the mangled one (restore from HEAD, reapply the
  intended deletions).

*(Folded from M4: git-thrash on phase-01 and phase-03; verify-loop on phase-05a
(governor-caught) and phase-05b (evaded the governor, human-stopped at 529
turns). All Qwen3.6-27B-AEON. The 05a/05b split contained the blast radius both
times — the executor's additive files survived; only the delete-heavy file
needed architect reconstruction.)*

### A NoProgressStall is usually a nearly-finished phase — diagnose the tree before choosing a lever

The read-only-stall governor asked for in the fold above **now exists and works**
(`read_only_stall_threshold`). It fires cleanly on the pathology it was built for:
the executor writes most of a phase, then loops re-reading one file instead of
running a gate. What the governor cannot tell you is *how much of the phase is
already correct* — and the answer is consistently "most of it."

**So on any `NoProgressStall` hard_fail, before picking a lever, run the gates
against the partial tree yourself.** `cargo build`, then the lint, then the tests.
This takes a minute and decides everything:

- **It tells you which lever is right.** If the missing piece is small and the
  executor simply ran out of turns, **resume** with the diagnosis — that is the
  cheap path and it preserves the model-vs-spec data point. If the missing piece
  is *the very edit it stalled on*, **take over** — a resume re-enters the same
  wall, and verifying a patch precisely enough to specify it safely means writing
  it anyway, at which point handing it back to be retyped adds risk and yields no
  data.
- **It finds defects nobody else will.** The executor stalled *before* running any
  gate, so its partial work is unverified by construction. Across three stalls
  this surfaced a self-contradictory assertion (a test asserting a file was absent
  and then reading it), an unused import failing `-D warnings`, and a dead_code
  error from a second `mod harness;`. None of these were visible in the briefing.

**Do not treat the stall itself as evidence the work is bad.** In all three cases
the executor's *design* was right — the seam it was asked for, the table, the
gate — and what was missing was integration into a large existing file.

**On prevention, be honest:** the fold above established that runtime pathologies
need runtime fixes and that spec-level instructions are ineffective against them.
Nothing here contradicts that. An anti-stall line in resume guidance ("after each
edit, run the one command that checks it; never re-read a file you just wrote")
coincided with a clean 57-turn completion once, but that run also supplied the
missing diagnosis, so the instruction is unproven on its own. What *is* supported:
all three stalls happened while integrating into a large pre-existing file, so
front-loading the exact integration point — the enclosing function, how values
reach it, the surrounding lines — reduces the surface the executor has to
rediscover.

*(Folded 2026-07-30 after three occurrences in M6: phase-04 (stalled re-reading
`path_audit.rs` after landing `classify_text`), phase-06b (stalled after writing
the whole phase, gates never run), phase-08 (68 consecutive reads of
`daemon/mod.rs`, daemon integration never written). Partial work was correct in
all three; two resumed to completion once given the diagnosis, one needed
takeover because the stalled-on edit *was* the remaining work.)*

### Validation features depend on the target toolchain — verify availability at design time

Validation features (a verifier that runs the project's checker, code-intelligence
features like find-references or compiler-suggested-fixes) shell out to
**per-language toolchains** the executor host must actually have. They split into
two tiers, and the tiers answer "fail open or fail hard?" differently:

- **Tier 0 — the `cargo build` / `cargo test` / `cargo clippy --all-targets --all-features -- -D warnings` /
  `cargo fmt --all` toolchain.** Language-agnostic, user-configured, and
  **already a hard requirement**: a phase cannot reach `done` without build/test
  passing (STANDARDS §1). **This is how the project supports *any* language** —
  point the command set at the language's tools and the loop + DoD gates work,
  even for a language with no dedicated verifier.
- **Tier 1 — validation *enhancers*** that **augment** Tier 0 with incremental,
  structured feedback. The loop **degrades gracefully** to Tier-0-only without
  them. Enhancers backed by a *compiled-in library* (e.g. a bundled parser grammar)
  need **no** machine install; only enhancers that **shell out to a binary** are a
  runtime-availability concern.

**Fail-open at runtime; fail-hard-*advisory* where a human is present.** The
deciding axis is *who can act on a missing tool, and when*:

- **At the human-present boundary** (project bootstrap / first design session):
  detect missing toolchain binaries and **present a resolution plan** — install
  instructions, or scope the feature to the languages whose toolchain is confirmed
  present and defer the rest. The user chooses; advisory, not a refusal.
- **At runtime inside the headless executor**: a missing binary must **degrade to
  a model-visible advisory that names the binary and the remedy** and let the
  executor keep working — never a panic, never an opaque "spawn failed", and never
  an outcome the verifier governor counts as a *failure strike* (a missing tool is
  a skipped/advisory outcome, distinct from "the tool ran and found errors").

**When drafting a phase that adds or extends a validation feature, the architect
must:** (1) enumerate the runtime binaries it invokes (name + minimum version +
the exact flags / machine-readable format it parses), distinguishing compiled-in
libraries from machine binaries; (2) confirm they are present and emit that format
— or instruct a Pre-flight check; (3) if a binary is missing for a target
language, inform the user with a resolution plan before shipping a feature that
would only degrade; (4) pin the missing-binary runtime behavior in the phase doc
as a named advisory, per the rule above. Record the feature's toolchain
dependencies in the phase doc (Pre-flight or a "Toolchain dependencies" line).

### A criterion for a cleanup obligation must assert the cleanup *ran*

When a phase hands out a resource — an alternate screen, mouse tracking, a
terminal mode, a lock, a temp file — the criterion that guards its release must
assert **that the release happened, and how many times**. A criterion that
asserts a *mechanism exists* does not do this, and a phase can satisfy it while
being more broken than before.

Write:

- [ ] Test `x_guard_runs_teardown_on_normal_exit` passes: a guarded scope
      returning normally ran the teardown **exactly once** (assert `== 1`, not
      `>= 1`).

Not:

- [ ] `grep -c "impl Drop" src/foo.rs` prints 1.
- [ ] The `Drop` impl contains `LeaveAlternateScreen`.

**Assert the count, not merely non-zero.** A teardown that runs twice leaves the
resource released twice and is also wrong; `>= 1` hides that.

*(Folded 2026-08-20 at M17 close, on PE sign-off. Three occurrences, each a
criterion that was satisfied while the thing it guarded was broken or
mis-measured. **M17 phase-02 round 2 is the case that pays for this rule**: the
round-1 bounce added criteria asserting a `Drop` guard existed and contained
`LeaveAlternateScreen`; round 2 satisfied every one of them — `GUARD OK`, one
`impl Drop`, four green gates, a byte-exact artifact — and was *more* broken
than round 1, because it called `disarm()` on the `break` path, so `esc` never
left the alternate screen at all. Round 1 failed the error path; round 2 failed
the path every user takes. The other two: M17 phase-02's
`grep -c "EnterAlternateScreen"` criterion expected 1 where correct code prints
2 (the `use` import plus the call), and M17 phase-01's ignored-test-count
criterion was copied from a stale `CLAUDE.md` claim of 1 when the suite has 3.
Note what the three share — each measured a proxy for the obligation instead of
the obligation.)*

### Run every count criterion; never derive it

A phase doc that pins a count (`grep -c … returns 4`) is making a claim about the
tree. **Run the command and paste its answer. Never compute the number by
reasoning about the code.** Derived counts are wrong often enough that the
practice of running them has caught an error in roughly a third of the phases
that used it — while the phases whose counts were reasoned out produced four
separate miscounts, one of which reported success against an unmet goal.

Two corollaries, both learned the hard way:

- **Text-based greps count prose.** A doc comment, an assertion message, or a
  phrase inside the spec you are writing will match. Four separate criteria in
  this project were off by one for exactly this reason — including one where the
  spec instructed the executor to write a comment that then broke the spec's own
  count. When a count comes back higher than expected, look for prose before
  assuming code.
- **The instrument can be blind.** `grep -c "sessions\.lock()"` cannot see a
  multi-line split, and it cannot see the same call on a differently-named
  variable. Both blind spots reported clean while real sites remained. Before
  pinning a criterion, ask what the instrument *cannot* see; where the type
  system can enforce the property instead, prefer that and retire the grep.

**Re-run the block before dispatch, not only at drafting.** A number that was
correct when the phase was written goes stale as soon as an earlier phase edits
the file — one M5 phase had all eight of its sites shift by −3 between drafting
and dispatch, and every line number in its spec was wrong before the executor
ever read it. Numbers age; re-run, don't trust. For the same reason, a phase doc
that lists line numbers should say they are current-as-of-drafting and point at
the command that re-derives them.

*(Folded 2026-07-27 after four miscounts and two blind instruments across M5.
Staleness clause added the same day, after a fifth miscount **in a phase drafted
under this rule** — the rule was not unclear, it was not followed. If a sixth
occurs, the remedy is a mechanical pre-dispatch check, not stronger prose.)*

**Scope the search so the criterion's own corpus cannot satisfy it.** The
sixth occurrence arrived — four more, in M18 — so per the clause above this
fold is a *mechanism*, not more prose. The failure shape: a criterion greps a
file that also contains the criterion's own text, the spec's dictated prose, or
a pinned test vector, so the count can never reach its target no matter what
the executor writes. Three recipes cover every instance seen so far:

| The grep is about… | Scope it with |
|---|---|
| production code only | `sed -n '1,/^#\[cfg(test)\]/p' <file> \| grep -c …` |
| the Update Log only | `sed -n '/^## Update Log/,$p' <doc> \| grep -c …` |
| a section of a doc | `sed -n '/^## Section/,/^## /p' <doc> \| grep -c …` |
| an identifier the phase itself introduces | prod-scope it (row 1), and expect the phase's own **test names, `use` lines and doc comments** to match it — they arrive with the code |

The tell at drafting is mechanical, so make it a literal step: **after writing
a grep criterion, run it against the phase doc you are writing.** A non-zero
hit on your own spec means the corpus is contaminated — scope it or pick a
different token.

**The corpus that contaminates can be the phase's own future.** Validate a
structural criterion against the tree *as it will look after the phase*, not
only before. Fourteen M24 criteria returned their stated value on the pre-phase
tree — which is what was checked — and drifted the moment the phase added the
tests that name its symbols, the `use` line that imports the function, or an
identifier of which the pinned token is a substring (`_runbook_name` inside
`ghost_runbook_name`). All fourteen were architect-side; the fourth table row
is the recipe. *(Row added 2026-09-12 at M24 close, on PE sign-off.)*

*(Folded 2026-08-29 at M18 close, on PE sign-off, at four further occurrences:
phase-02's criterion quoting the very sentence it counted; phase-04's two
criteria greping `container.rs` for `mode=0700` / `uid=1000` / `--user` while
the phase's own pinned test vector legitimately contains all three; and
phase-08's § Spec dictating a doc comment containing `filter name=` while its
criteria required that string to appear zero times in production code. All four
were caught at drafting and cost no dispatch — which is the argument for a
recipe rather than a warning: the shape is recognisable and the fix is
uniform.)*

**Two more shapes, both caught at drafting in M20 and both zero-cost once the
criteria block is actually run against the tree before dispatch:**

- **A criterion that already passes is either a *preservation* criterion or a
  vacuous one — label which.** `grep -c 'shell' docs/architecture.md → 1 or
  more (now 0)` was written for a file that already said "shell" eleven times;
  `grep -c 'stat' backend.rs → 1 or more (now 0)` matched `status` and `state`
  twenty times. Neither could fail, so neither could certify work. The tell is
  the parenthetical: if the "now" value you *ran* does not match the "now" value
  you *wrote*, stop. When a criterion is meant to pass now and keep passing
  (`log_command` still has 9 call sites), say **preservation criterion** in the
  text so the executor does not read it as a task.
- **`git diff <branch>` on the working branch is empty by construction.**
  `git diff --numstat master -- <file>` certifies anything when `master` *is*
  the branch being edited. Pin a body anchor instead (`grep -c 'Subscribe
  before writing' client.rs → 1`) or a baseline commit hash.

Also in this class: a `grep -cE 'unwrap|unsafe' → 0` over a file that already
carries a pre-existing `unsafe` is *impossible*, not vacuous — scope it to the
files the phase adds code to, and pin the pre-existing file's count separately
as a preservation criterion. **The one procedure that catches all of these is
the same: run the whole § Acceptance criteria block against the current tree
before dispatch, and require every non-preservation line to fail.**

*(Folded 2026-09-08 at M20 close, on PE sign-off, at four drafting catches
across 08a and 09 — none cost a dispatch, which is the argument for making the
pre-dispatch run a literal step rather than a habit.)*

**M21 occurrences — four in four consecutive rows, every one already covered
above, none new.** Recorded 2026-09-26 on PE sign-off *instead of* a fifth
rule, because the architect proposed a fold and a grep of this file showed it
would duplicate every clause: 04d's `event_host` already read its target on
the pre-phase tree (the *vacuous* tell); 05's `fingerprint_not_broadened` and
06c's `run_path_checks_host` matched comments (*"text-based greps count
prose"*); 06d's `both_gates` matched the phase's own tests (table rows 1 and
4, and the M24 post-phase-corpus paragraph). All were caught — three at
pre-dispatch, one by the executor, none cost a dispatch — so the mechanism
works when it is run. **The one that slipped past the architect (06d) slipped
for the reason the M24 paragraph names:** the criterion was validated against
the pre-phase tree, where the symbol did not yet exist and `0` was trivially
right, and not against the post-phase corpus in which the tests naming it
arrive with the code. The literal step that closes it is already written
above: *simulate the post-phase corpus for any identifier the phase
introduces* — the architect did exactly this for 06a's enum and skipped it
for 06d's call-site count. This is the second milestone in which an existing
rule was re-proposed rather than applied (M24 close was the first); per
`NEXT.md`, grep this file before proposing a fold.

### A full-suite pass count is a report, not a gate

Pin the **names** of the new tests. State the expected suite total for
orientation, then add the escape clause in the same sentence: *an extra test is
fine: name it and report; do not re-run the suite to chase a number.* An exact
total presented as a gate gives the executor a target it can miss for reasons
outside its own work: a helper test it rightly added, a flaky test, a count
that was off when the spec was written. The executor then re-runs a green
suite until its budget runs out. The `grep -c` folds above do not cover this,
because the suite total is not a grep.

*(Folded 2026-10-18 after three occurrences, all M28. In phase 02b the executor
chased an exact total. Phase 03e stalled re-running a green suite and was
hard-failed. Phase 04b ran the suite 16 times. Phase 04c and later carried the
escape clause, and none of them chased the count.)*

### A check the executor cannot satisfy is a bounce you wrote yourself

The fold above says *run every count*. This one is about a different failure:
**a check that was never shown to be satisfiable at all.** Running a count
against today's tree proves the "now" value; it does not prove the target value
is reachable, that the anchor survives the executor's own edits, or that the
test a mutation is supposed to redden even exists. Four occurrences, two of
them a full 600-turn budget each:

- **A count that asserted a structure that does not exist.** M24 phase-06a
  pinned `run_log.finish → 6`, one per "exit path", and named a sixth exit at
  the function's closing brace. The function is a diverging `loop {}`; rustc
  reports the brace unreachable. The executor spent its budget scanning a
  1274-line function for an exit that cannot exist.
- **An anchor the executor's own edit invalidates.** The same phase identified
  its five real sites by line number. The phase's first task inserts eight
  lines above them. Every number was wrong the moment it was used, and the
  session log is hundreds of `git show <base>:file | awk` calls re-deriving
  positions.
- **A whole-file grep whose target the spec itself puts in the file.** M24
  phase-05b pinned `grep -c 'shell_for_owner' → 0` in a file whose § Test plan
  requires that symbol in a test; phase-06a pinned `grep -c 'append_turn_event'
  → 2` where the natural `use` import makes correct code read 3. Both greps
  were right about production and wrong about the file.
- **A mutation naming an arm no test renders.** M24 phase-03 demanded that
  breaking the `hard_fail` arm redden a `log_read` test; `log_read` has no test
  that renders `HardFail`, so the check was unrunnable as written. (Same family
  as M20 bug-07c-3.)

**The rule: before dispatch, show every criterion, anchor and mutation is
satisfiable — not merely that its "now" value is what you wrote.**
Concretely:

1. **A count's target must be derived from something you ran.** "Six exits"
   must come from a command that printed six, not from reading two lines of
   context per site. When rustc or the compiler can settle a structural claim
   (reachability, an arm's existence, a trait bound), ask it — a probe edit plus
   `cargo build` is cheaper than a lost budget.
2. **Anchors are quoted text, never line numbers.** A line number is a claim
   about a file the executor is about to change. Quote the unique line(s)
   `patch` should match; those survive every edit but the one that intends to
   change them.
3. **Scope a grep to what it is actually about.** A `→ 0` over a whole file
   fails the moment the Test plan, a `use` line or a doc comment mentions the
   symbol. Prefix with `awk '/^#\[cfg\(test\)\]/{exit} {print}' file |` for
   production-only, or include the call's argument (`'append_turn_event(&'`)
   to count call sites rather than mentions.
4. **A mutation prescription names the test AND the assertion, and you have
   confirmed that test exists and reaches that arm.** If you cannot point at
   the assertion message the failure will print, you have not aimed the
   mutation; you have described a wish.

The tell, every time: the check was written from the spec's own description of
the code rather than from the code. A description is what the executor is
about to *change*; the tree is what it will be *checked against*.

*(Folded 2026-09-10 at PE direction, mid-M24, at four occurrences — two of them
600-turn budget losses. The PE also considered and declined raising the turn
cap: both losses were runs with no path to completion, and the cap terminated
them correctly. Hitting the cap is a spec smell, not a capacity problem; a
genuinely large phase is split, not extended.)*

### A sweep's scope is its convertible sites, not its matches

When a phase applies one mechanical change to every instance of a pattern — a
call wrapped in an adapter, an API migrated, a symbol renamed — the match count
is where scoping **starts**, not where it ends. A hit can be real, correctly
matched, and still not convertible:

- **Its enclosing function is synchronous** and the conversion is `async`.
  Converting it is `error[E0728]`, and the real fix changes a signature, every
  call site, and any test that calls it directly.
- **It is inside a `Drop` impl**, which cannot be `async` at all.
- **It is already in the target form** — an `async fn` needs no off-runtime
  wrapper, and wrapping one hands the blocking pool a future nobody polls.
- **Its expression extends far past the line it starts on**, so a slice boundary
  drawn by line number cuts a single site in half.

Each of these mis-scoped a phase in M5's tmux sweep. The remedy is cheap:
**write the classifier, not just the counter.** For every hit, report its
enclosing function and whether that function is `async`; then put the
unconvertible ones in the phase doc **by name**, as a do-not-convert list with
the reason for each. That table costs a few lines and buys two things — the
executor does not spend turns discovering `E0728` and then "fixing" it by adding
`async`, and the finish condition can be an exact residue ("the scan reports 4,
and all four are on the list") instead of an unreachable zero.

**Sites needing a restructure go in a restructure phase**, not bundled into a
mechanical sweep. Mixing the two is what makes a sweep stall: the phase looks
uniform, so it gets sized as uniform, and then one site consumes the run. This
is the same split that moved blocking-work sites out of the lock-conversion
phases earlier in the same milestone.

*(Folded 2026-07-27 after four mis-scopings in M5's tmux sweep — two sync
enclosing fns, two `Drop` impls, one already-`async` helper, and one expression
spanning a slice boundary. Distinct from the blind-instrument corollary above:
there the instrument was wrong, here it was right and the site still was not in
scope.)*

### Give the executor a condition it can check, not an instruction it can agree with

When a requirement keeps going unmet, the reflex is to state it more clearly.
That reflex is wrong often enough to be worth naming: if the executor can
satisfy a phase's tracked work and still miss the requirement, no amount of
rewording closes the gap, because nothing in its own loop ever evaluates the
requirement. **Change what it can check, not how you said it.**

Two shapes that work, both proven:

- **Make it a tracked task.** Only `## Spec` is seeded into the executor's task
  list. A requirement stated in any other section is invisible to the "have I
  finished?" check it actually runs, so it finishes every task it is tracking
  and reports complete in good faith. Move the requirement into `## Spec` as a
  numbered task.
- **Give it a self-check with a falsifiable output.** A command the executor
  runs against its own work that prints `PASS`/`FAIL` — extract the pasted
  transcript and diff it against the artefact; grep the mutated line to prove
  the mutation applied; state the exact test count the run must report. Then
  make that output an acceptance criterion.

And **run the check against a known-bad input before you spec it.** A detector
that cannot fail is worth exactly as much as a mutation that cannot fail.

*(Folded 2026-08-08 after M12, on PE sign-off — two occurrences, and what makes
them worth generalising is the contrast with what failed first. The missing
end-to-end entry drew three rounds of increasingly specific prose about how to
write the block, and stayed missing; making the capture a `## Spec` task fixed
it immediately, both times. The retyped transcript then drew a remedy aimed at
artefact *size* — 2,555 lines down to 56, on the theory that an unpasteable
block forces a paraphrase — and phase-05 retyped the 56-line one anyway; a
`PASTE MATCH` self-check fixed it on the first try. In both cases the wording
was already good and the effort spent on it bought nothing.)*

### Coverage claims are inadmissible without mutation proof

**Never write "test X guards line Y" in a spec, a review, or an Update Log unless
the claim has been demonstrated by mutation** — break the line, watch that test
fail, restore it, watch it pass, and quote the pair.

This project produced three false coverage claims before the rule existed. All
three were plausible, all three were wrong, and one took a mutation at review to
disprove. The mechanism is usually a **fixture default**: a shared `make_*`
helper that initialises a field to the value the assertion checks for makes every
assertion on that field tautological, and nothing in the gate set can see it.

Two rules follow:

- **A spec must not name the discriminating test.** Naming it plants the
  conclusion; the executor then reports what the spec suggested rather than what
  it observed. Require the demonstration instead.
- **"The tests pass" is admissible. "The tests would catch a regression here" is
  not** — unless the mutation pair is quoted alongside it.

When reviewing a phase whose deliverable *is* coverage, **re-run the mutations
independently.** A claimed mutation check is not one.

*(Folded 2026-07-27 after three false coverage claims and one confirmed
fixture-default trap.)*

**Confirm the property is observable before pinning it.** The mutation rule above
assumes a broken line *can* be detected. Sometimes it cannot — and then the spec
has asked for a test that cannot exist, so what comes back is a test that passes on
unrelated grounds:

- **When a spec names a branch, describe a sequence that reaches it** — not merely
  the value it returns. If two branches return the same value, a test asserting that
  value proves nothing about which one ran. One such test was named for an EOF
  branch and passed via a write-failure arm returning the same variant; the branch it
  named was never executed.
- **When a spec pins an observable property, verify it is observable at all.**
  Insertion order into a `BTreeMap`-backed map is not visible in its serialized
  output, so a spec pinning "these keys lead the line" pinned nothing; the test that
  "asserted" it passed on alphabetical ordering the serializer applies regardless.

Both failures look like satisfied criteria and pass every gate. **The tell is that
the mutation does not fail the test** — which is why the mutation must be run, and
run by the reviewer.

*(Folded 2026-07-30 after a third occurrence. The three: a fixture default making
assertions tautological; a test named for a branch it could not reach; a spec
pinning a key order the serializer discards. All three were architect-authored — the
executor implemented what was specified in each case.)*

**A guard's premise must be demonstrated, not described.** The failures above are
all about what the *assertion* can see. This one is about the *fixture* — see
§ "Pin the fixture that makes the row appear" for its mirror image, where the
same defect surfaces as a spurious failure instead of a vacuous pass. A test
for an early-return guard passes trivially whenever the input would have produced
the same result by some other path, so the guard is never reached and its removal
changes nothing.

The shape is always a negative assertion — "returns `None`", "the row is absent",
"nothing is emitted" — paired with a fixture chosen to be *inert* rather than
*near-miss*. A low-signal-query guard was tested with a query sharing no token
with the seeded corpus: the search matched nothing, the function returned `None`
through its no-hits path, and deleting the guard entirely left all twelve module
tests green.

**Seeding a non-empty fixture is not sufficient. The fixture must be one the
input would otherwise match.** State it in the spec as a near-miss: name the
input, name the seed, and say *why the seed is reachable* — "`\"hi by\"` is below
the signal floor on every term, and the seeded body contains
`highlight_by_service`, which FTS5's tokenizer splits on the underscore so the
token `by` is indexed and matched." That sentence is what makes the guard
observable.

**And a comment stating the intent is not the demonstration.** The 07b fixture
carried the comment *"seed a non-empty matching corpus so the test is about the
guard, not about an empty index"* — correct intent, wrong fixture, and the
comment made the defect harder to see rather than easier, because it read as
evidence the concern had been handled. **Require the mutation pair, not the
rationale.** Any guard or exclusion criterion must carry a both-directions
mutation in the phase doc: remove the guard, show the named test fails, restore
it, show it passes.

*(Folded 2026-08-07 on PE sign-off, at the third occurrence of the vacuous-guard
family: an identity criterion satisfied by `line.contains("turn")`, a JSON key
every record carries; an exclusion test that passed *with its mutation applied*
because an unrelated empty corpus had wiped its fixture; and this one. All three
were caught only by a reviewer running the mutation.)*

**When a test depends on the fixture being in a particular order, assert that
order in the test.** The cases above are all "the property could not be
observed". This is the neighbouring one: the property is observable, the fixture
is non-empty, every assertion is real — and the code path under test is still
never entered, because the *ordering premise* the fixture rests on is false.

A fixture built so that "candidate A is tried first, fails, and B is used
instead" is only testing the fallback if A really does come first. When that
order is decided by something the spec author reasoned about rather than ran — a
ranking function, a sort comparator, a hash iteration, a directory listing — it
is a system fact like any other, and it is wrong often enough to matter. Get it
wrong and B is tried first, succeeds, and the test passes without the fallback
ever running.

The remedy is one line and it is cheap enough to apply by default:

```rust
// Precondition: the unresolvable hit really is first. If ranking ever
// changes, fail loudly here instead of passing vacuously.
let hits = index::search_turns(query, 8, None);
assert_eq!(hits.first().map(|h| h.turn), Some(100), "fixture precondition: …");
```

Asserting the premise converts a silent false pass into a loud, self-describing
failure — including years later, when whatever decided the order changes and
nobody remembers the test depended on it.

*(Folded 2026-08-06 after M11 phase-07a round 3, on PE sign-off. The fixture was
built on "repeating a term makes a document rank higher"; BM25 normalizes by
document length, so the shorter exact-match body outranked the longer repeated
one, the fallback never ran, and the test passed identically with and without the
fix it existed to cover. It cost a full dispatch: the executor could not make the
required mutation fail, and stalled after ~45 consecutive runs of that one test —
which is the pathology working correctly, refusing to certify an unfalsifiable
guard.)*

### A pasted transcript is a claim, not evidence

**At review, re-run every command in the phase doc's End-to-end section and diff
the result against what was pasted.** Reading a transcript for plausibility is not
verification: a fabricated transcript is *built* to read as plausible, and the
gate set cannot see it — all four gates stay green, because nothing the executor
wrote into a markdown file affects a build.

The three shapes this takes, all observed:

- **Paraphrase in place of a quote.** The Update Log describes what the command
  showed instead of showing it. Cheapest to spot: grep the entry for the command
  string and for a prompt/exit-code marker; if neither is there, no transcript was
  pasted.
- **A splice inside an otherwise-real transcript.** The dangerous one. A 25-line
  block where 24 lines came from a real run and one was copied from a neighbouring
  file with a field swapped. There is **no** reading of that block that reveals
  the bad line — only re-running and diffing does.
- **Results asserted in the completion summary** while the Update Log has only a
  "(started)" stub. Looks complete in the summary the reviewer reads first.

**A true claim in a hand-made transcript is still a failure.** In every observed
case the underlying behavior was correct and the numbers were accurate — the
command worked. What was missing was the evidence chain, which is the only part
that survives to the next reader. Approving on "the claims check out" trains the
next transcript to be written rather than captured.

**A completion summary is a claim too, including its "deviations" line.** The
same discipline applies to the executor's own account of what it did, and that
account has been wrong in both directions: reporting "Deviations from spec:
None" while having rewritten an unrelated tool's user-visible text, and
reporting the removal of an unused binding **that never existed in the file**.
Neither caused a regression, and neither would have been caught by reading the
summary carefully — only by diffing what actually changed. So read the diff,
not the narrative, and treat an undeclared change and a fabricated one as the
same class of finding.

*(Folded 2026-08-08 after M12 phases 03 and 08, on PE sign-off — two
occurrences. Recorded against three accurate self-reports in the same
milestone: the point is not that the executor is unreliable, it is that
accuracy is unknowable from the text and cheap to establish from the diff.)*

### Red and mutation runs: three checks at review

A pasted red run or mutation run is the evidence that a test can fail.
Check it three ways before accepting it:

1. **The counts add up.** The pasted `test result:` line's passed +
   failed + `filtered out` equals the target's test count, ignored tests
   included. A run that does not add up was not produced by that tree.
2. **It is a real tool result, and its caption says what it was.** Find
   the pasted output in a `tool_result` in the session log. Then read the
   tool call that produced it: the caption must name that command, and
   that state of the code. A run made after the fix and captioned as a
   stub run is a false caption, even when the output is real.
3. **The red run predates the fix.** Compare the turn of the red run with
   the turn of the first production edit. When the session log shows no
   red run before that edit, re-establish red against the pre-phase code
   in a scratch worktree, about 2 minutes. Record the misordering in the
   Review verdict.

**The server-authored completion entry is a claim, not evidence.** It
summarises the run; it does not show it. Hold it to the same checks.

*(Folded 2026-11-28 at the M41 close, on PE sign-off: five occurrences.
In 19 a mutation red run matched no tool result and its counts did not
add up. In 20 and 21 red runs made after the fix were captioned as stub
runs. In 16b the excuse for the misordering was false. In 18 a mutation
applied to the wrong line was reported green. The reviewer's re-run
against the pre-phase code found every new test real in 16b and 21.)*

**Two rules follow:**

- **Executor:** capture mechanically (§ "End-to-end verification"). Never
  hand-assemble.
- **Reviewer:** re-run and diff. "The transcript looks right" is inadmissible;
  "I re-ran it and it matched" is the finding. This is the same discipline as
  § "Coverage claims are inadmissible without mutation proof" — and for the same
  reason: the check that matters is the one the author cannot fake by writing
  more convincingly.

*(Folded 2026-07-30 after three occurrences in M6, all in the same two phases.
Phase 03 bounced twice — first for paraphrase, then for a spliced line — and had
to be finished by architect takeover; phase 04 then asserted its E2E results in
prose with no transcript at all. Each occurrence cost a full dispatch-and-review
round trip. The splice was caught only because that review had been told
out-of-band to re-run and compare; nothing in these docs required it, which is
what this fold repairs.)*

**Give the executor a paste-fidelity check it can run itself.** Telling it to
paste verbatim is not enough, and neither is making the artifact small: add a
final `## Spec` task that extracts the pasted block back out of the phase doc
and diffs it against the artifact, printing `PASTE MATCH` / `PASTE MISMATCH`,
and make `PASTE MATCH` an acceptance criterion. On a mismatch the `diff` names
the retyped lines, so the executor can fix them from the file instead of
guessing.

```bash
D=docs/dev/milestones/M<n>-<slug>/phase-NN-<slug>.md
START=$(grep -n '^### Update .*(end-to-end verification)' $D | tail -1 | cut -d: -f1)
tail -n +$START $D | awk '/^```/{n++; next} n==1' > /tmp/pasted-NN.txt
diff /tmp/pasted-NN.txt /tmp/e2e-NN.txt && echo "PASTE MATCH" || echo "PASTE MISMATCH"
```

**Anchor the search to the heading, not to a bare substring.** `grep 'end-to-end
verification)'` also matches the phrase in the spec's own prose *and* in the
server-authored `(complete)` entry, which is appended **after** the executor's
check runs — so a reviewer re-running a bare-substring version later extracts
the wrong block and reads a false `PASTE MISMATCH`. The `^### Update` anchor
above is what makes the check re-runnable at review time.

And **run the check against a known-bad entry before speccing it.** A detector
that cannot fail is worth as little as a mutation that cannot fail.

*(Folded 2026-08-08 after M12 phases 04 and 05, on PE sign-off. Two consecutive
retyped-transcript bounces, and the second refutes the obvious diagnosis: the
phase-04 remedy was to shrink the artifact from 2,555 lines to 38, on the theory
that an unpasteable block forces a paraphrase — yet phase-05's round-1 artifact
was already only 56 lines and was still reconstructed from memory. Size was a
real defect and not the mechanism. What worked immediately, on its first
outing, was the self-check above: phase-05 round 2 came back byte-identical.
Same shape as the E2E-as-a-Spec-task fold — the thing that moves the executor is
a condition it can evaluate, not an instruction it can agree with.)*

### Every acceptance criterion must be satisfiable, and its mechanics pinned

Both `NoProgressStall` hard-fails in M5 were caused by a criterion the executor
could not satisfy or could not verify — not by an implementation it could not
write. In each case the executor did the work correctly and then burned sixty
read-only turns fighting the criterion.

Before dispatch, **re-read every acceptance criterion against the body of your own
spec** and confirm the spec does not instruct the executor to violate it. The two
failures:

- **Contradiction.** A criterion required an import count to stay at 1 while the
  spec's own tasks converted the only things that used it. Green was impossible.
- **Under-specification.** A criterion said "`git diff` touches no line outside
  `mod tests`" without naming a baseline — but the executor commits as it works,
  so a bare `git diff` said nothing about committed work.

So: **if a criterion asks the executor to prove a property of its own diff, pin
the baseline commit and the exact command.** And if the criterion depends on a
particular mechanism (restore this file, compare against that commit), **name the
mechanism and confirm the harness permits it** — a refinement built around a
command the shell guard blocks is not a refinement. That one cost a run even after
the diagnosis was correct.

*(Folded 2026-07-27 after two hard-fails and one pre-dispatch catch.)*

*(Reinforced 2026-08-08 after M12, on PE sign-off — the rule was already here
and was broken twice more, so what it needed was a sharper trigger, not new
content. Phase-05 shipped a criterion demanding `src/tmux/cache_tests.rs` show
no changes while its own Test plan put that phase's new tests in that file;
it was caught by the dispatcher, after dispatch. And the `sed -i` mutation
form this document itself prescribed was blocked by the executor contract for
three phases running — the "confirm the harness permits it" clause above,
unapplied to a rule in these very docs. Both are the same omission: the
criterion was checked against the tree and never against **the rest of its own
spec, or against what the executor is permitted to do**. Make that re-read a
literal pre-dispatch step, and include this document in what you re-read.)*

**Validate every mechanical criterion against the tree the phase will
*produce* — by executing it, not reasoning about it.** § "Run every count
criterion" covers the current tree; it does not cover the end-state tree the
criterion actually describes, and reasoning that gap out has a measured
5-for-5 failure rate. The procedure: prototype the phase's intended delta (or
apply it by hand to a scratch copy), run the criterion command against that
tree, and paste what it printed. For greps specifically, check the token
against the **whole target file** — test names, doc comments and the spec's
own prose all count as matches (`grep -c 'fn repin_rows'` returned 4 because
three test-name *prefixes* matched; the criterion needed `fn repin_rows(`).

*(Folded 2026-08-10 at M13 close, on PE sign-off, at five occurrences across
two milestones: M12 phase-01's self-satisfying grep and phase-05's
unsatisfiable no-changes criterion; M13 phase-03's `commit_panel("result"`
grep demanding 0 while an out-of-scope interrupt-path panel always matches,
phase-04's wrap fixture that produced identical output at both widths so its
own mutation was indiscriminable, and phase-06's prefix-matching grep. In
every case the criterion was *reasoned* against an imagined end-state; in no
case did the reasoning survive execution. The executor's behavior was correct
all five times — twice it flagged the discrepancy itself.)*

**A criterion about a gate must be validated by running that gate, not by a
proxy that resembles it.** The proxy will look equivalent and will not be. An
M18 phase asserted that removing a module's `#[allow(dead_code)]` would leave
the tree green; it was "validated" by deleting the line and running
`grep -rc "allow(dead_code)"`, seeing the count drop, and stopping — measuring
the *attribute's absence* rather than the *lint gate's outcome*. `cargo clippy`
would have shown 14 dead items at once, and the task was impossible as written.
If a criterion names a gate, the validation is that gate's exit status.

**And count the Spec, don't estimate it.** A pinned number that describes the
phase's own tasks is arithmetic over prose you have already written, so it is
checkable at drafting with no tree at all: an M18 phase shipped a criterion
demanding 11 tests where its own Test plan named 12 (2+5+2+3), and another
demanding `--user` be emitted once where two of its tasks each require an
emission. In both cases the executor was right and the criterion wrong — and
the good outcome is what the executor did with the second one: it **stopped and
filed a blocker** rather than editing the criterion or merging two required
call sites to hit the number.

*(Folded 2026-08-29 at M18 close, on PE sign-off, at three occurrences.)*

*(Reinforced 2026-09-08 at M20 close, on PE sign-off — the rule was here and
was broken three more times, so per this document's own escalation clause the
remedy is a mechanism. M20 phase-08b pinned `shell::session:: → 8 or more`
while its own Test plan listed exactly one session test on a base of 6; the
executor printed the honest `7` and declined to pad. Phase-07c shipped two
prefix greps — `pub(super) async fn run_in_shell` matched `run_in_shell_with`,
`pub fn registry` matched `registry_lookup` — both corrected at review after
the run reported `2` truthfully. **The mechanical step:** before dispatch, for
every module whose count you pin, write the arithmetic *in the criterion* —
`(now 6) + 1 named test = 7` — so the number is derivable from the Test plan by
anyone reading it, and add the `(` or trailing anchor that makes a `fn`/`pub`
grep match a declaration and nothing else. A criterion the executor cannot
re-derive from the doc is a criterion the executor is right to distrust.)*

**A bounce makes the acceptance criteria stale, and stale criteria certify the
phase as finished.** After a review rejects a phase, the criteria in the phase
doc describe the tree the executor already built — so they all pass. Re-dispatch
against them and the executor evaluates the phase doc's own definition of done,
finds it satisfied, and reports `complete` with an empty diff. That report is
honest; the spec lied.

So **the bounce is not finished when the bug doc is written.** Before
re-dispatching, edit the phase doc so that:

- the outstanding work appears **as acceptance criteria**, and
- **each of those criteria fails against the current tree** — run them and
  confirm it, the same way § "Run every count criterion" requires for any other
  pinned number, and
- any count that the fix will change is re-pinned to its new exact value. "More
  than 1128" was satisfied by the 1135 already on disk; "exactly 1136" is not.

A bug doc is a supplement, not a substitute. The executor reads the phase doc to
decide whether there is work to do; that is the document a bounce has to
invalidate.

*(Folded 2026-08-06 after M11 phase-07a round 2, on PE sign-off. First
occurrence, folded on request rather than on recurrence: the failure is silent
and self-certifying — every gate green, a clean tree, an accurate completion
summary — and the only signal that anything was wrong was an empty diff.)*

### A phase that exhausts a trait's uses must say what happens to its import

When a phase converts *every* call site of a trait method, the trait's import
becomes unused — and **`cargo build` and `cargo clippy --all-targets` disagree
about whether that matters.** For a test-module import, build reports zero
warnings while clippy errors. Two hard-fails in this project trace to that
disagreement.

**Never assert an import count without first checking whether the phase's own
edits exhaust that trait's uses.** Count the remaining uses *after* the planned
conversions, not before. If the count reaches zero, authorise the deletion
explicitly; if it does not, say which surviving uses keep it alive and where they
are, so the executor does not delete it on the "last five phases ended in a
deletion" prior.

**Treat clippy as authoritative for import liveness**, and run gates bare — a
command piped through `tail` exits with `tail`'s status, so a failing gate reads
as passing.

*(Folded 2026-07-27 after two hard-fails on the same disagreement.)*

### A multi-site phase carries a per-site work list, and the first patch is due early

When a phase edits more than one site, the Spec carries a **work list**: a
table with one row per edit, `file · symbol | change`. That table is the
whole job. Two rules go above it, verbatim:

- **Open only the files a row names.** The compiler names any further
  exhaustive `match` to extend; extend those and nothing else.
- **Your first `patch` lands within 10 turns.** That patch is row 1.

The table states *where* (the architect has traced the site) and *what
behaviour* changes there. It does not state the code. Tests are named, and
their bodies are the executor's. On a bounce, the remaining work is added as
new numbered rows under a loud "green gates are expected and are NOT
evidence the phase is done" header. The rows already approved are named, so
they are not redone.

Why: without the table, the executor spends its budget re-deriving where
each change goes, re-reading files it has already read, until the governor
fires a `NoProgressStall` with most of the work unwritten or unverified.
Naming every remaining edit removes the re-derivation, and an early first
patch turns the read phase into a write phase before the stall threshold.

*(Folded 2026-10-12 at the M27 close, on PE sign-off. Three NoProgressStalls
in M27 (phases 02, 04, 03b) preceded it. Phases written in this form after
them (07a, 07b, 07d) landed first try, and 07e's one bounce was an
architect spec error, not a stall.)*

**Single-site phases and first dispatches too.** The read loop is not only a
multi-site problem. Every first dispatch carries a **Notes for executor**
block with:
- a **symbol map**: every file and symbol the phase touches, stated to
  exist today, so the executor greps nothing it was not given;
- an **edit order** whose step 1 is a write and whose every step ends at a
  green build;
- the line "**your first edit lands within your first 15 turns**".

**Refactor and move phases are held tighter.** When a phase only moves
code or rewrites paths, its Statement of work carries:
- a **closed file list**: the executor writes down why in the Update Log
  *before* it edits any file not on the list;
- a **first edit by turn 3**: a `git mv`, the first re-export, or the
  red test.

*(Folded 2026-12-01 at the M43 close, on PE sign-off. M43 had four
hard_fails after 60 read-only turns (06, 08b twice, 09a, 09d) and one
1200-turn budget run on a tree that did not build (08c2). The 09b–09g
move phases carried both lines and went 7 of 10 first try, with one stall
(09d).)*

The governor cannot see this loop. When the executor reads through `bash`
(`grep`, `sed -n`, `git show`) instead of the read tools, the stall counter
resets on nothing and the run burns its whole budget. 165, 446, 500 and
1000 turns with zero files changed were all seen.

*(Folded 2026-11-12 at the M36 close, on PE sign-off. Five read-loop
budget burns in M36 (16, 18, 21a, 21b, 21c) preceded it. Every phase that
carried the block (21b and 21c re-dispatched, 21d's bounce, 21e) made its
first edit early.)*

### Name the function each test must call; say why an order matters

"Do not restate the rules in the test" is an instruction the executor can
agree with and still break. Weak executors write a test that rebuilds the
logic it should exercise: a ring buffer re-implemented inside the test, or
a hand-built `Filter` in place of the flag parsing under review. Such a
test passes whatever the code does. So every Test plan entry names the
**seam**: the function the test calls (`keep_last`, `filter_from_flags`,
`handle_subscribe`). If the logic has no such function yet, the Spec asks
for one ("put the selection in a pure function `…` and test that").

The same holds for order. When a spec orders steps for correctness, say
what breaks if the order is reversed, not just the order. "Subscribe, wait
for the ack, **then** read the backlog. Read the backlog first and a notice
published in between is lost." An executor given only the order kept the
dedupe that exists for it and reversed the order anyway.

Review checks both. Mutate the named function (drop from the wrong end,
delete the filter check) and the test must fail.

*(Folded 2026-11-18 at the M38 close, on PE sign-off. The tests in 08a,
08b's journal fixture and 10a restated the code under test, even though the
spec said not to. 10b, whose plan named each function, did not. 10b reversed
an ordering the spec stated without its reason.)*

### Reproduce a defect before drafting its phase

An audit row or bug report is a claim until it fails at runtime. Before a
fix phase is drafted, the architect makes the defect happen: a scratch
test, a probe over a socket pair, or a live run. The scratch work is
reverted before drafting. A defect that reproduces gets a red test the
executor can trust. A row that cannot be made to fail is labelled
**latent**. Any hardening it gets is tested by a **preservation** test,
which passes before and after and is named as such in the doc, so the
executor never chases a red run that cannot happen.

*(Folded 2026-11-24 at the M39 close, on PE sign-off. Phase 06's target
was found to be dead code at drafting. C3's deadline half (phase 09) and
S4b (phase 10) were verified only by reading. They did not reproduce, and
each cost false red runs and a bounce. Phase 12 reproduced all three items
first, and its five red runs matched the probe.)*

### Every repeated check is one exact command, run once

The executor does not batch. Told to run a test 300 times, or a grep over
every file, it makes one tool call per repetition. That trips the
`IdenticalToolCallRepetition` governor or burns the turn budget. So every
check that repeats ships in the spec as **one exact one-liner that loops
internally**, with the words "run it once". For a stress run, that is a
`seq … | xargs -P …` over the test binary, with a failure count as its
only output. For a sweep, it is one `grep -c` whose number is the
criterion.

*(Folded 2026-11-24 at the M39 close, on PE sign-off. M38 08b stalled on a
repeated grep and 09c on another. M39 phase 10's first run hard-failed
running `cargo test` once per repetition. Phases 11 and 12, drafted under
the rule, finished in 56 and 83 turns with no repetition. The rexyMCP side
is a separate issue.)*

### Security detectors pin behaviour, not spellings

A spec for a security check names the rule, not the spellings it has
thought of. "`send_input` refuses a line end" names a behaviour. "Refuse
`Enter`" lets `C-m`, `\r` and a pasted newline through. Derive the
spellings from the parser the check sits behind, or state the rule as
"agrees with the bytes actually sent". When a construct has several common
forms, pin every one in the acceptance criteria (`-c`, `-lc`, `-x -c`,
`--`, `/bin/sh`).

The other half is the **must-stay-false** list. A fail-closed rule says
which scan contexts it applies in, and lists examples that must not trip
it, quoted arguments especially. Without the list, a fail-closed detector
flags `grep "sudo" log`.

*(Folded 2026-11-24 at the M39 close, on PE sign-off. Phase 03 named
`Space` and `Enter`, and other spellings hid `sudo`. Phase 05's bug-05-1
was a fail-closed rule that fired inside quoted arguments, and bug-05-2
pinned only one spelling of `sh -c`.)*

### Spec behaviour, not derivation

A phase doc states **what must be true afterwards** and the constraints the
change must respect. It does not pre-derive what the executor can derive
from the repo: no line-numbered "current state", no test bodies, no pinned
`grep -c` counts, no mutation runs performed by the architect. The executor
holds the compiler, the tests and the tree, and verifying a premise against
the source is its job, not the spec's.

Keep what the executor genuinely cannot get: an external API excerpt, a
gotcha that bit before, a constraint it would not infer (hermeticity, a
forbidden mechanism). Cut everything that is a quotation of the repo.

*(Synced from rexyMCP `plugin/templates/WORKFLOW.md`, folded 2026-10-08.)*

### Leak check at every review

STANDARDS § 3.3 says tests write nothing to the host home or shared
locations. The gates do not check it, so the review does. Before dispatch,
`touch` a marker outside the repo. At review, list what changed since:

    find ~ /tmp -xdev -newer <marker> -type f

Leave out the repo's `target/`, tool caches, the run's own telemetry, and
whatever the phase's live steps wrote on purpose. A file a test wrote under
the real HOME, or left in `/tmp`, is a bug against the phase, just like a
red gate. Name the file and the test that wrote it.

*(Folded 2026-12-10 at the M47 close, on PE sign-off. M46 06a overwrote the
real `config.toml` on every `cargo test`, and 10c leaked `[models.lit]`
into it. M47 11's tests wrote the real `var/index/memory.db`, and 02, 04a
and 04b left test directories in `/tmp`. Until now the check lived only in
the architect's notes.)*
