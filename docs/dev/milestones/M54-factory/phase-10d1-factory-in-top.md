# Phase 10d1: The factory in `top`, `daemoneye status` and the status bar

**Milestone:** M54 Factory foundations
**Status:** in-progress
**Depends on:** phase-10c
**Estimated diff:** ~900 lines, half tests
**Tags:** language=rust, kind=feature, size=s

## Goal

A person who looks at `daemoneye top` or `daemoneye status` sees every factory project, how it stands, and first of all the ones that wait for them (README behaviours 15, 20 and 24). A chat's status bar counts them.

## Behaviour

1. **A project whose run waits for the person's answer is under `NEEDS YOU`,** after the firing alerts and before the shells and the failures. The row has the milestone, the phase, the gate and since when, the cost, and the question's first line, cut to the room there is.
2. **Every other project is under `FACTORY`,** after `CHATS` in `top` and after `NOW` in `status`: those at work (step and time), those that wait (with what for), then the idle ones, dim. Without a project there is no section. No project is shown twice.
3. **The words and the groups are the overview's,** the same as in `daemoneye factory status` and `/factory`.
4. **A step that waits for a sandbox says so,** and its project counts as waiting, in all of them.
5. **What a repository or a model wrote is masked,** and its control characters are made visible. A narrow row keeps the project's name and its state longest.
6. **`top` follows the daemon:** the projects are read again with the shells.
7. **The chat's status bar counts the unfinished runs,** and beside them, in yellow, those that wait for the person's answer. Both are hidden at zero. In a narrow bar the second goes after the first.
8. **The counts reach a chat when it attaches and when they change,** also during a turn. A ledger is read again only when its file changed.

## Scope

`src/cli/commands/top_factory.rs` (new); `src/cli/commands/{factory_overview,top,top_load,top_page,top_screen,mod}.rs`, `src/cli/status_page.rs`; `src/daemon/factory/{pool,role_runner,mod,control}.rs`, `src/factory/driver.rs` and `src/ipc/factory.rs` (who waits for a sandbox); `src/daemon/factory/counts.rs` (new), `src/daemon/{startup_tasks,server/chat_presence}.rs`, `src/ipc.rs`, `src/cli/status_{bar,bar_fit,words}.rs`, `src/config/glyphs.rs`, `src/cli/commands/chat_{presence,loop}.rs` (the count); `README.md`, `CLAUDE.md`.

## Spec

1. **Wait** — the run summary says what a step waits for.
2. **Words** — the overview's groups and words, for all of its places.
3. **Sections** — the rows in `top` and `status`.
4. **Count** — the counts in the daemon, their push, the bar.
5. **Evidence** — gates, mutations, end to end.

## Acceptance criteria

- [ ] The four gates pass.
- [ ] Behaviours 1 to 8 have a test that fails without them.
- [ ] End to end with the built binary, a temporary home and a provider double: a parked run in `top --once`, `status` and a chat's status bar, and gone from the bar after a stop.

## Out of scope

- Opening a project in `top`, its phases and its park, and answering there (10d2). Until then Enter on a project does nothing.

## Update Log
