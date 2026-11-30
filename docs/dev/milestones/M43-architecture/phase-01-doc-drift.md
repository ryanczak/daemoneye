# Phase 01 — doc-drift: `AGENTS.md` and `docs/architecture.md` describe the 2.14.0 tree

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-29
**Executor:** Claude Code (architect, direct). This is M43 decision 3: the
executor has stalled on docs-only phases.
**Tags:** language=markdown, kind=docs, size=s

## Goal

This is ledger row A8. `AGENTS.md` and `docs/architecture.md` must describe
the tree as it stands at 2.14.0. The M43 refresh (2026-11-29) found drift in
both.

- **`AGENTS.md`** had all of the following wrong or stale:
  - the socket path, `~/.daemoneye/run/`;
  - `src/tmux/`, its 2 s poll cache, tmux window naming,
    `[OTHER_SESSIONS]` and `idx:K`;
  - three removed globals: `BG_DONE_TX`, `FG_HOOK_COUNTER` and
    `BUFFER_COUNTER`;
  - a `notify` client;
  - a pinned test count of 619;
  - `src/config.rs` and `src/webhook.rs`;
  - `session_exists()` before the ghost loop, which is never called;
  - the old `read_file` and `edit_file` blocks;
  - a five-step tool checklist that misses `deferred_group` and
    `category`.
- **`docs/architecture.md`** had these:
  - § 1 listed a `notify` command;
  - § 5 still titled M11 "Active milestone … none dispatched yet";
  - the 2.0 note said the rest of 2.0 was "not yet scoped";
  - the roadmap stopped before 2.1.0;
  - the shell-engine section said an attach UI had not shipped.

**The tmux-only-caller invariant holds, so no caller moves.** § 1.4 says
`src/cli/tmux_client.rs` holds the client's only tmux calls, and it does.
Outside test modules, every `Command::new("tmux")` in `src/` is in that
file. `doctor.rs` only checks `PATH` for the binary.

## Spec

1. **Rewrite `AGENTS.md`.** Every claim in it must have been checked
   against the tree. It points at `CLAUDE.md` as the full reference.
   It keeps no pinned count and no removed name.
2. **Fix `docs/architecture.md`:**
   - § 1's command list;
   - § 5's M11 heading;
   - the 2.0 note;
   - the shell engine's "not delivered" line;
   - a new "Since 2.0" release table (2.1.0–2.14.0, from `CHANGELOG.md`)
     and a "Next" pointer.
3. **Out of this phase:** CLAUDE.md's `src/shell/status.rs` row describes
   the classifier phase 02 deletes, so phase 02 updates it. `doctor`'s
   tmux row says "read-only pane context available". That is a code
   string, so it goes to phase 02 too.

## Acceptance criteria

- [x] `grep -nE 'daemoneye/run/|src/tmux|BG_DONE_TX|FG_HOOK_COUNTER|BUFFER_COUNTER|OTHER_SESSIONS|notify' AGENTS.md`
      prints nothing.
- [x] `grep -nE 'src/tmux|BG_DONE_TX|FG_HOOK_COUNTER|BUFFER_COUNTER|OTHER_SESSIONS|PANE MAP|SessionCache|cache poller|daemoneye/run/|notify|Active milestone — M11|not yet scoped here' docs/architecture.md AGENTS.md`
      prints nothing.
- [x] Every `daemoneye <subcommand>` named in either doc is a subcommand
      in `daemoneye --help`. This was checked with `comm` against the
      help list.
- [x] Every path in `AGENTS.md`'s table and its Config & paths list
      exists in the tree, or is a runtime path built in
      `src/config/load.rs`.
- [x] `cargo test --test doc_truth --test hygiene` passes.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-29 (architect, direct)

**AGENTS.md rewrite.** Each line was checked against the tree before it
went in:
- **CI:** `.github/workflows/ci.yml` runs `build --locked`,
  `test --locked`, `fmt --check` and
  `clippy -- -D warnings -A clippy::too_many_arguments`.
- **Fork:** `libc::fork()` is in `src/main.rs`.
- **Paths:**
  - `var/run/shells` and `var/log/shells` come from `config/load.rs`.
  - `events_dir()` is `var/log/events`, and its segments are
    `events-<day>.jsonl`.
- **Defaults:** `default_webhook_port` is 9393, `default_max_ghost_turns`
  is 20 and `default_max_concurrent_ghosts` is 3.
- **`max_ghost_turns`:** a runbook's value is
  `gc.max_ghost_turns.min(daemon_ceiling)`, and 0 means the ceiling
  (`ghost/prompt.rs`).
- **`ApprovalsConfig`:** its fields are `commands`, `sudo`, `scripts`,
  `runbooks`, `file_edits` and `ghost_commands`.
- **`/approvals`:** `revoke` and `reset` are both handled
  (`cli/commands/approval.rs`).
- **The fresh per-turn channel:** `spawn_ghost_chat` is in
  `ghost/turn_helpers.rs`.
- **Prompt labels:** `[SHELLS]` and `[DEFAULT SHELL]` are both produced
  (`shell/registry.rs`, `executor/knowledge/shell.rs`).
- **Removed globals:** `BG_DONE_TX`, `FG_HOOK_COUNTER` and
  `BUFFER_COUNTER` match no `static` in `src/`. `DAEMON_START` is in
  `daemon/mod.rs`. The globals section was dropped. `CLAUDE.md` keeps
  the one remaining global, and phase 08 moves the rest into
  `DaemonState`.
- **`session_exists`:** its only production caller is the saved-session
  check in `server/sessions.rs`, so that line was dropped.

**`docs/architecture.md`:**
- the § 1 command list;
- the M11 heading, since `M11-knowledge-index/README.md` says done;
- the 2.0 note, with `2.0.0` dated 2026-10-12 per the CHANGELOG;
- the shell engine's attach line, since `/attach` is in
  `cli/commands/chat.rs`;
- the "Since 2.0" table, copied from the CHANGELOG headings, with M34's
  withdrawal per its README;
- the "Next" pointer.

**Checks run:**
- The subcommand check: `daemoneye --help` against every
  `` `daemoneye <x> `` in both docs, with `comm -13`. It printed nothing.
- The socket-path grep printed nothing.
- `cargo test --test doc_truth --test hygiene` gave
  `19 passed; 0 failed` and `16 passed; 0 failed`.

### Update — 2026-11-29 (architect, bounce 1)

The first review found [bug-01-1](bugs/bug-01-1.md):
- two wrong approval claims carried over from the old AGENTS.md;
- `BUFFER_COUNTER`, the wrong `run_daemon` file and a "cache poller"
  surviving in § 1.1;
- an "M21–M27" range that includes M25, which never ran;
- two nits.

**Fixed, each re-read at its source:**
- **The revoke arm:** `SessionApproval { regular: false, ..default() }`.
- **The approvals doc comment:** "revoke always gates everything".
- **`SessionApproval`'s per-artifact sets:** `approval.rs` lines 33–36.
- **The supervised tasks:** `startup_tasks.rs:17/80/159` and
  `program_notices.rs:218`.
- **`run_daemon`:** it is in `startup.rs`.
- **The milestone range:** the CHANGELOG reads "M20–M24 and M26–M27".
- **Ghost sudo:** `GhostPolicy::is_safe` handles the `ssh_target` branch.

**Criterion 2 widened.** It now greps both docs for every removed name,
and printed nothing on the fixed tree.

### Review verdict — 2026-11-29

- **Verdict:** approved_after_1
- **Bounces:** 1 ([bug-01-1](bugs/bug-01-1.md): two wrong approval claims, the stale § 1.1 bullet naming `BUFFER_COUNTER`, the `run_daemon` file and a cache poller, and the M21–M27 range; plus two nits)
- **Executor:** Claude Code (direct)
- **Scope deviations:** none
- **Calibration:** an "every claim checked" Update Log line must name what was checked (the verb's effect, not that the verb parses); the removed-names grep must cover every doc the phase touches, not only the rewritten one.
