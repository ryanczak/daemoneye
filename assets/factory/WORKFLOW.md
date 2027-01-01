# Development workflow

Work is planned in milestones and done in phases. The architect writes a phase's doc, the executor does the work, the gates run, and a reviewer judges it. A person approves each milestone's scope and merges its result.

## Layout

```
NEXT.md                       what comes next
STANDARDS.md                  what every phase is held to
WORKFLOW.md                   this file
milestones/
  M1-<name>/
    README.md                 the milestone's goal, scope and phases
    phase-01-<name>.md        one phase
```

A milestone is one capability that a person can use when it is done. A phase is a part of it that fits one session of the executor, some hundreds of changed lines, and that leaves the project building and tested. Phases are drafted one at a time, since each one shows something about the next.

## The milestone's README

```markdown
# M1: <title>

**Goal:** <what a person can do when this is done>

**Status:** planned | in progress | done

## Scope

<what is in, as behaviour that can be checked>

## Out of scope

<what is left for later>

## Phases

| Phase | Scope | Status |
|---|---|---|
| 01 | <name>: <one line> | todo |

## Exit criteria

- <a condition that can be checked>
```

## A phase doc

It says what must be true, not how to write the code. Name real files and real functions, and check each fact against the code.

```markdown
# Phase 01: <title>

**Milestone:** M1 <title>
**Status:** todo
**Depends on:** none

## Goal

<one or two sentences>

## Spec

1. **<task>** — in `<file>`, <the change>.
2. **<task>** — in `<file>`, <the change>.

## Acceptance criteria

- [ ] <what must be true>. Check: test `<name>`
- [ ] <what must be true>. Check: run `<command>`
- [ ] <what only a reader can judge>. Check: reviewer

## Out of scope

- <what must not be done here>

## Update Log
```

- The `## Spec` heading and its numbered items with a bold name are what the executor makes its task list from. Keep that form.
- An acceptance criterion does not hold yet when the phase starts. It ends with its check: a test by its name, a command that ends with 0 only when the criterion holds, or the reviewer. The executor's work is accepted only when the tests and commands pass. The gates always have to, so they need no criterion.
- A new dependency needs a person. Name it in the phase doc, with the reason.
- `## Update Log` stays last. The driver writes the executor's and the reviewer's entries at its end, and nothing in it is rewritten.

## A phase's life

1. **Draft.** The architect writes the doc.
2. **Work.** The executor does what `## Spec` says, and reports what was done and the output that shows it. The driver writes that into the Update Log and makes the commit.
3. **Gates.** The commands in `.daemoneye/factory.toml` run on a clean checkout of the commit.
4. **Review.** The work is approved, or it goes back with the defects named.
5. **Escalation.** When it comes back, the architect changes the plan or finishes the phase.

The milestone is done when its exit criteria hold. A person then looks at the branch and merges it.
