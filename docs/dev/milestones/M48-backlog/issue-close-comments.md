# M48 issue-closing comments

Approved wording, to be posted after 2.20.0 is pushed (PE, 2026-12-13): each comment is posted on its issue, which is then closed.

## #14
Fixed in M48 (phases 09, 10a and 10b), shipping in 2.20.0.

- **Background reads.** `watch_shell` and `read_shell_screen` take `background: true`. The call returns at once, and the wait runs in a background task. The result reaches only the asking session, as a `[Background Watch Completed]` notice. A shell that goes away gives an `Error` notice. A session that is gone gets nothing. Ghosts are refused.
- **Auto-turns.** A background notice for a session (a `wait: false` completion or a background watch) wakes that session's idle chat. The chat submits an ordinary turn, so every budget and approval still applies.
  - `[chat] max_auto_turns` (default 5, 0 = off) caps consecutive auto turns. At the cap the chat prints one pause line, and a typed turn resets the count.
  - A chat where the user is mid-typing skips the wake and says so.
- **Checked live:** a chain of background commands woke the chat twice, paused at the cap, and resumed after a typed turn.

## #19
Fixed in M48 (phase 11), shipping in 2.20.0. Chat turns stream model text through the Markdown/ANSI pipeline, and this is now pinned by tests on the chat path:

- SGR codes become cell attributes: 16, 256 and 24-bit colour, bold, italic and underline.
- Every other escape is inert, with no residue and no effect on the text after it. This covers OSC (title, clipboard OSC 52), non-SGR CSI (clear, cursor moves) and other ESC sequences such as RIS.
- **Checked live in a real terminal** with a stub model streaming those sequences: colour rendered, the title and clipboard were untouched, and the screen was not cleared.

## #20
Fixed in M48 (phases 07a, 07b and 08), shipping in 2.20.0.

- **Unmodified copies follow releases.** The seeded `etc/prompts/sre.toml` records the text it was written from (`.sre.toml.seed`). An unmodified copy upgrades itself at daemon start.
- **Modified copies are kept and flagged.** `doctor`, `config check` and the start log warn about them.
- **New commands.**
  - `daemoneye prompts diff` shows the difference and exits non-zero when they diverge.
  - `daemoneye prompts export` writes out the built-in prompt.
  - `setup --overwrite-all` shows the diff first.
- **Discipline wording.** The `### Discipline` text no longer suppresses narration; a narration block says what to report and when.
- **Checked live:** a 2.19.0 copy upgraded itself, and an edited copy survived a restart and was reported.

## #22
Fixed in M48 (phases 03 and 04), shipping in 2.20.0.

- **Shell hosts.** They are spawned from `/proc/self/exe`, so a binary replaced under a running daemon no longer breaks new shells or scheduled jobs.
- **Warnings.** The daemon logs a replaced binary once, and `doctor` warns `running a replaced binary` (fix: `daemoneye restart`).
- **Failure classes.** `RefusedBeforeWrite` is split into busy, cap and spawn failure. A job that could not start is recorded `not_started` (a `Warning`), with the error chain in its notice.
- **Checked live:** with the binary swapped under the daemon, jobs kept succeeding and `doctor` warned.

## #23
Fixed in M48 (phase 01), shipping in 2.20.0.

- `write_script` now logs a `script_write` event (session, script, `run_with_sudo`).
- `create_agent` logs `agent_write`.
- A table test holds every artifact mutation to its event.
- **Checked live:** both events were logged from a chat.

## #24
Fixed in M48 (phase 02), shipping in 2.20.0.

- `create_agent` on an existing agent now merges: an omitted field keeps its value.
- `read_namespaces`, `skills` and `tools` are tool arguments.
- The file is edited with `toml_edit`, so comments and key order survive.
- **Checked live:** an update of one field showed a one-line diff, kept the file's comment and its other fields, and the result named only the changed field.

## #25
Fixed in M48 (phases 05 and 06a–06d), shipping in 2.20.0.

- **Per-job sandbox.** Each scheduled job has a `sandbox` field: `inherit` (the default; older stores load as this), `host`, or a profile name. `schedule_command` takes it as an argument.
- **Changing it later.** Use the approval-gated `update_schedule` tool, or `daemoneye schedule set <id> --sandbox host|inherit|<profile>`. The latter works against a running daemon or on the file when the daemon is stopped.
- **Warnings.** Start, reload and `doctor` warn about a job that would run in a no-network sandbox, and the hint names the `schedule set` command.
- **Checked live:** with the sandbox enabled, a `host` job ran on the host, `doctor` named the no-network job, and `schedule set` and `update_schedule` both changed a job. After `sbx login`, an `inherit` job ran inside a sandbox (it could not see the host), and a `host` job ran on the host in the same minute.

## #26
Fixed in M48 (phases 07c and 07d), shipping in 2.20.0.

- **Routing.** A shell where sudo was authenticated carries a sudo record. A sudo command with no `shell` named goes to the shell that holds a live sudo session, for the `[shells]` window.
- **Probe.** `sudo -n true` checks the session at the window's edge.
- **Visibility.** `list_shells` and `[SHELLS]` show the live-sudo shell.
- **Checked live:** after the password was entered once in s3, a sudo command with no shell named ran in s3 (not the default s2) with no second prompt.
