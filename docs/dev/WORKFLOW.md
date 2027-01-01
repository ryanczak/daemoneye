# Development workflow

Work is planned in milestones and done in phases. The architect writes a phase's doc, the executor writes the code, the driver runs the gates and commits, and a reviewer judges the commit. A person approves the milestone's plan and its result. `FACTORY.md` says how a run is started and released.

## Layout

```
docs/dev/
  NEXT.md                       what is active
  NEXT-HISTORY.md               what was active before
  STANDARDS.md                  what every phase is held to
  WORKFLOW.md                   this file
  FACTORY.md                    how DaemonEye is built and released
  milestones/
    M55-<name>/
      README.md                 the milestone's goal, scope and phases
      phase-01-<name>.md        one phase
```

A milestone is one capability that a person can use when it is done. A phase is a part of it that fits one session of the executor, ideally below 500 changed lines, and that leaves the tree building and tested. Phases are drafted one at a time, since each one shows something about the next. A letter splits a phase (`phase-03a`, `phase-03b`).

Older milestones have other layouts, a `bugs/` directory and rules of the tool that built them. They are history: copy none of it.

## The milestone's README

```markdown
# M<n>: <title>

**Goal:** <what a person can do when this is done>

**Status:** todo | in-progress | done

**Release:** <version>

**Depends on:** <milestone, or none>

## Scope

<what is in, as behaviour that can be checked>

## Out of scope

<what is left for later>

## Phases

| # | Phase | Status |
|---|---|---|
| 01 | <name>: <one line> | todo |

## Exit criteria

- <a condition that can be checked>

## Notes

<decisions, dead ends, and what later milestones depend on>
```

The architect keeps the table and the phases' `Status` lines true: it brings them up to date when it writes the next doc.

## A phase doc

```markdown
# Phase <n>: <title>

**Milestone:** M<n> <title>
**Status:** todo | in-progress | done
**Depends on:** <phase, or none>
**Tags:** language=rust, kind=<feature|refactor|bugfix|test|docs>, size=<s|m|l>

## Goal

<one or two sentences>

## Spec

1. **<task>** — in `<file>`, <what must be true afterwards>.
2. **<task>** — in `<file>`, <what must be true afterwards>.

## Acceptance criteria

- [ ] <what must be true>. Check: test `<name>`
- [ ] <what must be true>. Check: run `<command>`
- [ ] <what only a reader can judge>. Check: reviewer

## Out of scope

- <what must not be done here>

## Update Log
```

- The `## Spec` heading and its numbered items with a bold name are what the executor's task list is made from. A requirement that stands anywhere else can be missed.
- The executor's work is accepted only when the named tests and commands pass. The gates always have to, so they need no criterion.
- A new dependency and a change to a protected path need a person. Name them in the doc, with the reason.
- `## Update Log` stays last. The driver writes the executor's and the reviewer's entries at its end, and nothing in it is rewritten.

## A phase's life

1. **Draft.** The architect writes the doc.
2. **Work.** The executor does what `## Spec` says, and reports with `submit_work`. The driver checks that, and commits.
3. **Gates.** They run on a clean checkout of the commit.
4. **Review.** The work is approved, or it goes back with its defects named.
5. **Escalation.** When it comes back, the architect changes the doc or finishes the phase itself.

## Writing a phase doc

Each of these has cost this project runs when it was missed.

**What it says**

- Say what must be true afterwards, and not how to write the code. Give what the executor cannot find out: an outside format, a known trap, a constraint that is not visible in the code. Leave out what the repository already says.
- Look up each fact that you state: open the code that a file, a function, a flag or "its callers stay as they are" is about. The executor takes the doc literally.
- Name places by quoted text or by symbol, never by line number. The first edit moves the lines.
- Make a defect happen before you write its phase. Say so in the doc when it cannot be made to fail.
- Every "must" and "never" in the doc has an acceptance criterion or a named test. Otherwise it is cut.
- When an order matters, say what goes wrong in the other order, and name a test in which that shows.
- For a security rule, name the behaviour and not the spellings of it that you thought of. List what must still be allowed.
- For an outside format or API, give an example that its own tool has accepted.

**What it asks the executor to touch**

- Name the files. For a change in many places, give a table with one row for each: `file · symbol | change`.
- A new field in a struct changes every place that builds one, tests included. Count them first. Prefer a new item beside the old one when there are many.
- Keep moves and deletions apart from new behaviour, in phases of their own.
- Know the limits of `tests/hygiene.rs` for the files that grow: 800 production lines for a file, 150 for a function.

**Its acceptance criteria**

- Run each command before the phase starts. It has to fail now, and it has to be able to pass later: a `grep` for something that must be gone also finds it in a test, a comment or a longer name that stays.
- Prefer a named test to a count of text. Never make the number of tests a criterion.
- For something that has to be released or cleaned up, check that it happened, and how often. That the code for it exists shows nothing.
- For a screen, name the edge cases as tests: empty, one row, exactly full, one too many, the narrowest and the widest.

## Reviewing

- The diff and the code are the evidence. A summary, a pasted output and a claim that a test covers something are not.
- Break the line that a new test is about, and see the test fail. Look at the fixture when it does not: it often never reaches that line.
- A test that rebuilds the logic it should call tests nothing.
- Look for the case that nobody wrote a test for, and for changes that the doc did not ask for.
- Tests write nothing outside their temporary directories. A file of theirs in the real `HOME` is a defect as serious as a red gate.

## When a milestone ends

The milestone is done when its exit criteria hold. A person looks at the branch and the live contracts, and merges. Then the README gets its retrospective: what was learned, and which lesson goes into `STANDARDS.md` or into this file. One occurrence is a note. Two are a reason for a rule. Look first whether the rule is already here: then it was not followed, and needs a check and not more words.
