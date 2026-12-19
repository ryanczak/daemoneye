# Phase 10 — live-findings: the status bar's command grant and YOLO badge, the YOLO notice, the no-human hint

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** phase 09 (the live session that found F1–F4)
**Estimated diff:** about +200 lines, most of them tests.
**Tags:** language=rust, kind=fix, size=s

## Status history

- 2026-12-19 — drafted (todo), on the PE's go-ahead to fix phase 09's F1–F4 in M51.

## Goal

Fix the four findings of the phase 09 live session.

1. **F1: the status bar shows a command `allow`, and hides `safe` and `ask`.** Today `GrantSummary::from_state` (`src/cli/status_grants.rs`) maps `commands` `allow` *and* `safe` to the hidden `CmdGrant::Auto`, and every other mode to `CmdGrant::Gated`, which counts as a grant. So a session `[A]` on a command, which auto-approves every command, shows nothing, and `commands = "ask"` shows `🔒 grants 1` with nothing granted. The new rule:
   - `CmdGrant` becomes `None` (the default, hidden), `Cmds`, `Sudo`, `All`. `Gated` and `Auto` go.
   - `Cmds` when the `commands` gate reads `allow` with source `session` or `config`; `Sudo` when the `sudo` gate does; `All` when both do. A mode of `safe`, `ask` or `deny`, or an `allow` whose source is `yolo`, is not a grant: YOLO has its own badge.
   - `Cmds` and `All` add a detail part: a new `GlyphSet` slot `grant_cmds` (emoji `💻`, symbols `▸`, ascii `x`; add it to `glyph_sample`), wide word `cmds` (a new `word::CMDS`), compact form the glyph alone, as the `sudo` part. `Sudo` and `All` keep the `sudo` part.
   - `Cmds`, `Sudo` and `All` each count as one active kind and make the lead colour red. `None` counts nothing.
2. **F2: the YOLO badge reads `YOLO` once, with no empty core.** Today the badge's glyph and its word are both `YOLO`, so the bar reads `YOLO YOLO 🔒 grants 0`. The badge must render `YOLO` exactly once, wide and compact. When YOLO is on and no kind is active, the grants segment is the badge alone: no core, no `grants 0`. With an active kind the core shows after the badge as today. The fit still drops the badge last.
3. **F3: the one-line YOLO notice fits.** `yolo_notice` (`src/cli/commands/chat_loop.rs`) commits `⚠ ` + `YOLO_WARNING` (`src/daemon/approval/command.rs`), which is cut at the chat width, losing the `deny` clause. Add a short `YOLO_NOTICE` const beside `YOLO_WARNING` and commit it instead: at most 80 characters with the `⚠ ` prefix, and it names YOLO, the floor, `deny`, and `/approvals` (where the full list is). For example `YOLO on — the floor still asks, "deny" still refuses; /approvals lists it all`. `YOLO_WARNING` stays as it is for the `/approvals` panel.
4. **F4: the no-human refusal names the chat override only when there is a chat.** `no_human_text` (`src/daemon/approval/ask.rs`) always says "Allow it with `/approvals {key} on` in a chat, or set [approvals] {key} = \"allow\" in the config." A one-shot `daemoneye ask` has no session (`GateCall.session_id` is `None`), and a chat's `/approvals` cannot reach it. With `session_id: None` the text names only the config setting; with a session it stays as today. The floor text is unchanged.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 5:** the F4 change in `no_human_text`. Edit order: F4 (`ask.rs` and `ask_tests.rs`) → F3 (`command.rs`, `chat_loop.rs`) → F1 (`glyphs.rs`, `status_words.rs`, `status_grants.rs`, then every `CmdGrant::Gated` / `CmdGrant::Auto` use) → F2 (`grants_parts`). Run `cargo build` after each.

## Facts (checked at drafting against `9ccfe108`)

1. **What the daemon pushes.** `ApprovalState.gates` holds one `GateState { gate, mode, source, scopes }` per gate. A session `[A]` on a command reads `mode "allow"`, `source "session"`, `scopes ["*"]`; `commands = "allow"` in the config reads `source "config"`; YOLO makes every grantable gate read `mode "allow"`, `source "yolo"`; the default reads `mode "safe"`. `status_grants_tests.rs` builds states from a real `SessionGrants` through `approval_state` (see `yolo_summary`); copy that.
2. **Users of the variants.** `rg -n 'CmdGrant::' src` lists them: `status_grants.rs`, `status_bar_tests.rs`, and possibly others. A test that used `Auto` uses `None`. A test that used `Gated` meant "a grant that counts but is not risky", which no longer exists: give it the variant that keeps what the test is about, and change only the assertions the new rule changes (a count, a colour), saying which in the Update Log.
3. **The bar's text in tests.** `the_yolo_badge_shows_at_every_width` (`status_grants_tests.rs`) renders the bar at several widths; the new F2 tests do the same.
4. **`GateCall` in tests.** `ask_tests.rs` builds `GateCall`s (see `no_human_turns_ask_into_a_refusal`). `no_human_text` is private to `ask.rs`; its test module is a child module, so it can call it.
5. **Cap headroom.** `src/cli/status_bar_tests.rs` is at its allowlisted 2008 lines and may **not** grow: renaming variants there is fine, new tests go in `status_grants_tests.rs` (100 lines). `chat_loop.rs` has about 746 production lines (cap 800). Over a cap → a `tests/hygiene_allowlist.txt` line with its count and a one-line reason; do not squeeze blank lines or comments.
6. **Lint fix.** The hook deletes imports only tests use. Import test-only items inside the test module.
7. **Timing.** `cargo build` takes about 40 s; the full suite takes about 4 minutes.

## Closed file list

`src/daemon/approval/ask.rs`, `src/daemon/approval/ask_tests.rs`, `src/daemon/approval/command.rs`, `src/cli/commands/chat_loop.rs`, `src/config/glyphs.rs`, `src/cli/status_words.rs`, `src/cli/status_grants.rs`, `src/cli/status_grants_tests.rs`, `src/cli/status_bar_tests.rs`, `src/cli/status_bar_snapshot_tests.rs`, any other file `rg 'CmdGrant::' src` names, `tests/hygiene_allowlist.txt` (only per Fact 5), and this phase doc.

## Tests (named; none exists today)

- `a_session_command_allow_shows_as_a_red_cmds_grant`. A session grant on `commands` gives `CmdGrant::Cmds`, one active kind, a red lead colour, and a wide bar containing `cmds`. A config `commands = "allow"` also gives `Cmds`.
- `ask_and_safe_commands_hide_the_segment`. The default (`safe`) and `commands = "ask"`, with nothing else granted, give `CmdGrant::None`, `is_default()` true and an empty `grants_parts`.
- `a_yolo_command_allow_is_not_a_cmds_grant`. YOLO on with nothing granted gives `CmdGrant::None`.
- `the_yolo_badge_renders_once_with_no_empty_core`. YOLO on with nothing granted: at every width the test renders, the bar holds `YOLO` exactly once (count the matches) and no `grants` and no `0` grants count.
- `yolo_with_a_grant_shows_the_badge_and_the_core`. YOLO on plus one named scripts grant: a wide bar holds `YOLO` once and `grants 1`.
- `the_yolo_notice_fits_80_columns`. `yolo_notice(false, on)` is at most 80 `chars()` and contains `YOLO`, `floor`, `deny` and `/approvals`.
- `no_human_without_a_session_names_only_the_config`. `session_id: None` gives a text containing `[approvals] file_edits = "allow"` and not `/approvals`.
- `no_human_in_a_session_names_the_chat_override`. `session_id: Some(..)` gives a text containing `/approvals file_edits on`.

Update `yolo_notice_fires_only_when_yolo_turns_on` if it pins `YOLO_WARNING`; keep its on/off checks.

## Mutation checks (run each once under `timeout 180`; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `from_state` treats a `commands` `allow` as `None` again → `a_session_command_allow_shows_as_a_red_cmds_grant` fails.
2. `from_state` counts a `yolo`-source `allow` as `Cmds` → `a_yolo_command_allow_is_not_a_cmds_grant` fails.
3. The badge passes `YOLO` as both glyph and word again → `the_yolo_badge_renders_once_with_no_empty_core` fails.
4. `grants_parts` pushes the core when no kind is active → `the_yolo_badge_renders_once_with_no_empty_core` fails.
5. `yolo_notice` commits `YOLO_WARNING` again → `the_yolo_notice_fits_80_columns` fails.
6. `no_human_text` ignores `session_id` (always the chat text) → `no_human_without_a_session_names_only_the_config` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make the first edit by turn 5, then seed tasks per the edit order.
2. **Implement** the four fixes and the eight tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_session_command_allow_shows_as_a_red_cmds_grant ask_and_safe_commands_hide_the_segment a_yolo_command_allow_is_not_a_cmds_grant the_yolo_badge_renders_once_with_no_empty_core yolo_with_a_grant_shows_the_badge_and_the_core the_yolo_notice_fits_80_columns no_human_without_a_session_names_only_the_config no_human_in_a_session_names_the_chat_override; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `rg -c 'CmdGrant::(Gated|Auto)' src` prints nothing.
3. `grep -c 'YOLO_NOTICE' src/cli/commands/chat_loop.rs` prints at least `1`.
4. `grep -c 'grant_cmds' src/config/glyphs.rs` prints at least `5` (the field, three dialects, the sample).
5. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- The `grant_cmds` glyph slot and the `word::CMDS` word.
- A hygiene allowlist line, only per Fact 5.
- No new dependency. No IPC change.

## Out of scope

- The `/approvals` panel text and `YOLO_WARNING`.
- The README, CLAUDE.md and CHANGELOG: the architect does them at the close.
- The phase 09 observations (relative hunk numbers, the no-op compaction notice, a local `ssh` under YOLO).

## Update Log

### Update — 2026-12-19 10:52 (started)

Work has begun: F4 is in (`no_human_text` branches on `session_id`, both new
tests pass). Next: F3, F1, F2, then the mutation checks.

### Update — 2026-12-19 12:15 (progress)

All four fixes are in and the full suite is green. Notes:

- **F1:** `CmdGrant` is now `None | Cmds | Sudo | All`; `from_state` counts an
  `allow` with source `session` or `config` as a grant and YOLO's `yolo`
  source as none. `grants_parts` pushes the `grant_cmds` (💻) detail for
  `Cmds`/`All` before the `sudo` detail, and `grants_lead_colour` speaks red
  for any command grant. Test changes forced by the new rule (Fact 2):
  `grants_lead_colour_follows_the_riskiest_grant`'s green "gated-only" case
  became a red `Cmds` case (the assertion the rule changed is the colour;
  the test still shows the drawn lead follows the riskiest grant), and
  `the_bar_shows_sandboxes_wide_and_compact`'s whole-class grants model moved
  from `Cmds` to `All` so its pinned bar strings (which name `🔑 sudo`)
  still hold; its expected strings gained the `💻 cmds` part.
- **F2:** the badge passes `word = None`, so it renders `YOLO` once; the core
  only shows when `active_kinds() > 0`, and the fit drops the badge last
  (`RANK_YOLO` unchanged).
- **F4:** the config-gate unattended refusals in
  `dispatch_config_tests.rs` and `kit_writes_tests.rs` asserted the old
  `/approvals` hint with `session_id: None`; they now assert
  `[approvals] <key> = "allow"` (the same one-line assertion change, nothing
  else).
- Hygiene: `status_bar_tests.rs` is at 2006 test lines (allowlist 2008, no
  new allowlist entry needed); `chat_loop.rs` production is unchanged at
  746 + one test, within its cap.

Mutation checks (each once, then restored from a copy and confirmed with
`cmp`):

1. `cmds_on = false` → `a_session_command_allow_shows_as_a_red_cmds_grant`
   FAILED, `test result: FAILED. 0 passed; 1 failed`.
2. `granted` drops `source != "yolo"` →
   `a_yolo_command_allow_is_not_a_cmds_grant` FAILED,
   `test result: FAILED. 0 passed; 1 failed`.
3. Badge passes `YOLO` as both glyph and word again →
   `the_yolo_badge_renders_once_with_no_empty_core` FAILED,
   `test result: FAILED. 0 passed; 1 failed`.
4. `grants_parts` pushes the core unconditionally →
   `the_yolo_badge_renders_once_with_no_empty_core` FAILED,
   `test result: FAILED. 0 passed; 1 failed`.
5. `yolo_notice` commits `YOLO_WARNING` → `the_yolo_notice_fits_80_columns`
   FAILED, `test result: FAILED. 0 passed; 1 failed`.
6. `no_human_text` ignores `session_id` →
   `no_human_without_a_session_names_only_the_config` FAILED,
   `test result: FAILED. 0 passed; 1 failed`.

Gates: `cargo fmt --all -- --check` clean, `cargo clippy --all-targets
--all-features -- -D warnings` clean, `cargo build` clean (zero new
warnings), full `cargo test` green (4812 lib tests + the integration and
hygiene suites; `grep 'test result' | grep -vc 'ok\.'` = 0).

### Update — 2026-12-19 12:20 (end-to-end verification)

Run from `bash -c`, once each, output captured to files:

- AC1 (`grep -rqE "fn $t\b" src` over the eight named tests): printed
  nothing — `/tmp/ac1.txt` is empty.
- AC2 (`rg -c 'CmdGrant::(Gated|Auto)' src`): no matches, exit 1.
- AC3 (`grep -c 'YOLO_NOTICE' src/cli/commands/chat_loop.rs`): `1`.
- AC4 (`grep -c 'grant_cmds' src/config/glyphs.rs`): `5` (field, three
  dialects, the sample).
- AC5 (`cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'`): `0`
  (grep's exit 1 — no failing `test result:` line).
- Named tests, from `cargo test --lib grants::tests` and
  `cargo test --lib no_human`: `a_session_command_allow_shows_as_a_red_cmds_grant`,
  `ask_and_safe_commands_hide_the_segment`,
  `a_yolo_command_allow_is_not_a_cmds_grant`,
  `the_yolo_badge_renders_once_with_no_empty_core`,
  `yolo_with_a_grant_shows_the_badge_and_the_core` — all `... ok` in the
  grants module's `test result: ok. 11 passed`;
  `no_human_without_a_session_names_only_the_config`,
  `no_human_in_a_session_names_the_chat_override` — `... ok` in
  `test result: ok. 3 passed`; `the_yolo_notice_fits_80_columns` — `... ok`
  in `test result: ok. 1 passed`.
