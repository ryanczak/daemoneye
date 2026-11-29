# tmux in DaemonEye 2.x — re-evaluation and proposal

**Status:** decided. The PE accepted every recommendation on 2026-11-29 (option A; keep and move F8, drop F7; replace M42 03/03b; warn-and-ignore for one release; minor release 2.14.0).
**Drafted:** 2026-11-29, against `3a09d4fd`
**Prompted by:** the PE, 2026-11-29: "in 1.x tmux was the dataplane; in 2.x
the PTY is. We need to re-evaluate how daemoneye integrates with tmux, and
not carry code for tmux features that will not be used."
**Holds:** M42 phases 03 (tmux-cache-offload) and 03b (bounded-output-wait).

## 1. Where tmux stands today

No command runs through tmux any more. In 2.x every remaining tmux use is
one of three kinds:

1. **An observer.** The daemon polls the user's tmux session every 2 s
   and shows the model the user's panes.
2. **Client conveniences.** `daemoneye chat` behaves better when it
   runs inside tmux.
3. **1.x residue.** These are code paths with no producer, or ones that
   select things nothing uses any more.

`src/tmux/` is 3,471 lines, about 1,330 of them in `cache_tests.rs`.
Every finding below was checked against the tree, with `file:line`
evidence in the inventory behind this doc.

## 2. Inventory

| # | Feature | State | Prod / test lines | Lost if removed |
|---|---|---|---|---|
| F1 | Pane context block (`[SESSION TOPOLOGY]`, `[ACTIVE PANE]`, `[PANE MAP]`, `[OTHER SESSIONS]`, …) in the prompt and in `get_shell_context` scope `session`/`all` | live, **but reads the wrong session** (below) | ~520 / ~1,500 | In-tmux users get the `[SHELLS]` context everyone else gets |
| F2 | 2 s `SessionCache` poller and the startup session pick (`resolve_initial_tmux_session`, `[daemon] tmux_session`, `daemon --session`) | live task | ~650 / ~150 | No more 4+N tmux subprocesses every 2 s; two config inputs become no-ops |
| F3 | tmux hooks to `Notify*` IPC | **dead**: nothing calls `set-hook`, and the variants are gone; only comments remain | ~15 / 30 | nothing |
| F4 | Target pane: the startup "Which should I use for foreground commands?" prompt, `pane_prefs.json`, `Request::SetPane`, `ListPanesForSession`, `/pane`, `/panes` | live, **but vestigial**: commands no longer run in a pane, and the pin only feeds F1 and F6 | ~560 / ~600 | the prompt, `/pane` and the prefs file |
| F5 | `PaneSelectPrompt` / `PaneSelectResponse` | **dead**: the daemon never sends it | ~80 / 70 | nothing |
| F6 | "User's terminal pane: REMOTE — via ssh" prompt line (`get_pane_remote_host`, with no timeout) | live, tmux only | ~20 / 0 | the line always reads LOCAL |
| F7 | Alert overlay: `tmux display-message` on chat panes, beside the presence push | live, redundant | ~40 / 40 | no status-line flash; the alert still arrives in chat |
| F8 | Client extras: OSC 7501 passthrough, pane width and SIGWINCH settle, truecolor detection, attach wait, the viewer's `y` copy to the tmux buffer | live | ~260 / ~350 | see § 4: these stay |
| F9 | Legacy `de-*` windows, `daemoneye schedule windows`, the `var/log/panes` sweep | vestigial: they only find 1.x leftovers | ~120 / 60 | listing 1.x leftovers |
| F10 | Ghost "session validation", and the ghost prompt's "Tmux Session:" line | **dead**: the line always prints empty | 1 / 0 | nothing |
| F11 | `[execution] backend = "tmux"` warning | live, config compat | 15 / 15 | an old config loses its warning |
| F12 | Unused helpers (`shell_escape_arg`, `sanitize_cmd_for_window`, `extract_command_output`, `SessionCtx.session_name`) | **dead** | ~60 / 120 | nothing |
| — | `tmux/ansi.rs`, `shell/status.rs` | live, **not tmux-specific** (they serve PTY output) | 130 / 90 | must be moved, not deleted |

**F1 is mostly broken today:**
- **No session switch.** `SessionCache::set_session` has no caller, so
  the cache watches the session the daemon picked at startup, whichever
  session the user chats from.
- **A daemon started outside tmux sees nothing.** One started by a
  systemd user service, with no session named `daemoneye`, adopts none,
  so a user chatting inside tmux gets `(no terminal context available)`.
  A user in a different session sees that other session's panes.
- **The client viewport is never refreshed.** `[CLIENT VIEWPORT]` is
  filled once at startup.
- **The idle times are wrong.** On tmux 3.6, `#{pane_activity}` prints
  nothing, so every idle pane reports `Idle(0)`.

**The docs are stale too.**
- `docs/architecture.md`:
  - § 1.4 says `src/tmux/` is the only code that runs tmux; six other
    call sites do.
  - § 2.1 describes a "target pane".
  - § 2.2 describes "tmux hooks → IPC".
  - § 4 says "Everything visual is a tmux pane".
  - It still calls `"tmux"` the default backend.
- `CLAUDE.md` § "Session context format" ties catch-up to a tmux
  re-attach. Presence drives it now.
- `README.md` describes tmux in about a dozen places.
- `assets/prompts/sre.toml` sends pane-map guidance to the model on
  every turn.

## 3. Options for the daemon side (F1, F2, F4, F6, F7)

**A. Remove the observer (recommended).** The model's world is the
daemon's own shells: it runs commands there and reads output there.
Everyone gets the same context, whether inside tmux or not. That
includes ghosts, schedules and webhooks, which already get the
shells-only context.
- **Deleted:**
  - the poller;
  - `SessionCache` and `cache_format.rs`;
  - the startup session pick;
  - the target-pane machinery and `/pane`;
  - the remote-host line;
  - the overlay.
- **Effect on M42:** the poller goes away, which meets the milestone's
  tmux exit criterion ("no tmux subprocess from a Tokio worker"). It
  also removes the last caller that needs 03b's thread-free
  `bounded_output`.
- **Rough size:**
  - about 1,900 production lines and 2,300 test lines removed;
  - `get_shell_context` loses scopes `session` and `all`, keeping
    `shells`;
  - `[daemon] tmux_session` and `daemon --session` become
    warn-and-ignore for one release, like `backend = "tmux"` today.

**B. Rebuild a small, correct observer.** If the PE wants the model to
see the user's own panes:
- drop the poller and the cached state;
- on an `Ask` that carries `tmux_session`, read **that** session's
  panes on demand, off the runtime, bounded by the existing
  `off_runtime`;
- render a compact pane map: id, command, cwd, a one-line status, and
  the active pane's tail.

Target pinning, foreign-session scope, `[OTHER SESSIONS]`, bells and the
overlay still go. This is about 300 lines of new code on top of A's
deletions. It is also a new feature, so it would be scoped as a phase
of its own, and it is read-only by construction (the existing
`tests/tmux_read_only.rs` gate holds).

**C. Keep it and fix it** (what phases 03 and 03b were doing, plus a
`set_session` fix). This is **not recommended**: it spends the
milestone optimizing and repairing a feature most installs cannot reach.

## 4. The client side (F8): keep, move out of `src/tmux/`

These make `daemoneye chat` work well inside tmux. They are integration
with tmux **as a terminal**, not as a dataplane or a data source:
- OSC 7501 passthrough, so a program status reaches the outer terminal;
- the pane width and its resize settle;
- truecolor detection;
- the viewer's `y` copy into the tmux buffer.

Recommendation: keep them, and move them to `src/cli/tmux_client.rs`.
`ansi.rs` goes to `src/shell/` (or `src/process/`), next to
`shell/status.rs`, so `src/tmux/` ends up empty and is deleted.
`daemoneye doctor` keeps its tmux row (optional, never a FAIL), and
`daemoneye setup` keeps the key binding, minus its claim that the daemon
creates a session.

## 5. Always, whichever option is chosen

These can go regardless of A, B or C:
- the dead code: F3 comments, F5, F10, F12;
- the vestigial `de-*` / `schedule windows` / pane-log sweep (F9). The
  `var/log/pipe` and `var/log/panes` sweeps can stay one more release, to
  clean up old installs;
- the stale docs, for the chosen option:
  - `architecture.md` §§ 1.4, 2.1, 2.2 and 4;
  - CLAUDE.md;
  - README;
  - `sre.toml`;
  - the `get_shell_context` description in `ai/tools/defs.rs`.

## 6. Proposed scheduling

Replace M42 phases 03 and 03b with removal phases. Each states its
measurement, per M42 decision 1:

1. **03 tmux-dead-code.** § 5's dead and vestigial items. The
   measurement is that the named symbols are gone, and
   `tests/tmux_read_only.rs` and `tests/doc_truth.rs` pass.
2. **03b tmux-observer-removal** (option A) **or tmux-on-demand**
   (option B).
   - **A:** the poller is not spawned, and no `tmux` subprocess is
     started by the daemon in a chat turn (a counted seam).
   - **B:** the pane map comes from the asking client's session, read
     off the runtime, and none is read without a `tmux_session`.
   - The config keys become warn-and-ignore.
3. **03c tmux-client-move.** F8 and `ansi.rs` move out, `src/tmux/` is
   deleted, and the docs are rewritten.

The stashed phase 03 partial (`git stash@{0}`) is dropped under A. Under B
its offload marker and `window_activity` parse may be reused. Phase 03's
doc and 03b's README row are superseded.

**Alternative placement:** do the removal as M43's first phases
(Architecture), and amend M42's exit criteria to drop the tmux-worker
item. That keeps M42 purely about performance, but leaves the poller
running through the 2.14.0 release.

## 7. Decisions for the PE

1. **Daemon side:** A (remove the observer), B (a small on-demand
   observer), or C (keep and fix). *Recommended: A.*
2. **Client extras (F8):** keep and move, or drop. *Recommended: keep
   and move. Drop only the alert overlay (F7).*
3. **Placement:** replace M42 03/03b, or put it first in M43.
   *Recommended: replace M42 03/03b.*
4. **Config compatibility:** `[daemon] tmux_session` and
   `daemon --session` become warn-and-ignore for one release, then are
   removed. *Recommended: yes.*
5. **Version:** removing the pane context changes what in-tmux users
   see. Per `REXYMCP.md` the milestone still closes as a minor
   (2.14.0) unless the PE calls it a major.

## 8. Decision (PE, 2026-11-29)

All five recommendations were accepted:
1. **Option A.** The observer is removed.
2. **F8 is kept** and moved out of `src/tmux/`. **F7 is dropped.**
3. **The work replaces M42 phases 03/03b**, as four phases:
   - 03 tmux-dead-code;
   - 03b tmux-target-pane (F4, F6, F7);
   - 03c tmux-observer (F1, F2, the config warn-and-ignore);
   - 03d tmux-client-move (F8, `ansi.rs`, deleting `src/tmux/`, the
     docs).

   § 6's three phases became four, because F4, F6 and F7 are one
   removal of their own.
4. `[daemon] tmux_session` and `daemon --session` become
   **warn-and-ignore** for one release.
5. M42 still closes as **2.14.0**.

**Addendum (architect, 2026-11-29).** Phase 03c (tmux-observer) is now two phases: 03c tmux-context (what the model sees) and 03d tmux-poller (the cache, its threading, the startup pick and the config warn-and-ignore). The client move becomes 03e. The reason is scope: `SessionCache` is threaded through about 28 files. Phase 03d was split again for the same reason: 03d tmux-poller, then 03e tmux-session-fields (`Ask`'s and the session entry's pane/session fields and `SessionCtx`), so the client move becomes 03f. The architect writes the docs rewrite (`architecture.md`, README's tmux prose, the setup text) as phase 03g.

**Done (2026-11-29).** Phases 03–03g are complete. `src/tmux/` is deleted, every production `Command::new("tmux")` lives in `src/cli/tmux_client.rs`, and the daemon runs no tmux. The lib suite went from 3366 to 3264 (all removals were tests of deleted code, plus four new compat and warning tests).
