# Phase 05b — workspace-check: dangling references in the files that name config

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-05
**Depends on:** 05a (done)
**Estimated diff:** about +350 / −10 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-05 — todo → in-progress (dispatched; hard_fail, a 60-turn read-only stall with no edit).
- 2026-12-05 — in-progress → done (escalated: session takeover).

## Goal

`check_config_text` checks `config.toml` alone. Other files name its
entities, and nothing checks them until the moment one is used:
- `agents/<name>/config.toml` names a model (`model`) and a sandbox
  profile (`sandbox`, phase 05a);
- a runbook's frontmatter names an agent (`agent:`) and hosts
  (`hosts: [...]`);
- `[ai] prompt` names a file in `etc/prompts/`. A missing one falls back
  silently to the built-in minimal prompt.

Design § 3.2 ("The workspace check") reports them:
- a dangling reference is an `Error`;
- a sandbox profile that no agent, no host and no `script_profile`
  names is a `Warning`.

**This phase reports. It does not gate.** Workspace diagnostics are
logged at daemon start, carried in the reload reply, and shown by
`doctor`. They do **not** refuse daemon start or a reload. Whether they
should is a decision left to the PE. Today an AI `delete_agent` can leave
a runbook naming a missing agent, so a gate on start could make the
daemon unstartable without hand-editing a file.

## Required behaviour

1. **`check_workspace(cfg: &Config) -> Vec<Diagnostic>`** in a new
   `src/daemon/workspace_check.rs`.
   - It is in the daemon layer because it reads `crate::agents` and
     `crate::runbook`. `config` sits below them in `tests/layering.rs`.
   - It reads the files under the current HOME through the existing
     loaders: `agents::list_agents` / `load_agent`, and
     `runbook::list_runbooks` / `load_runbook`.
   - Each `Diagnostic`'s file is the file the reference is in:
     `agents/<a>/config.toml`, `runbooks/<r>.md`, or `config.toml` for
     `[ai] prompt` and the unused-profile warning. Its `KeyPath` is the
     key: `model`, `sandbox`, `agent`, `hosts`, `ai.prompt` or
     `sandbox.profile.<p>`. A line is optional.
   - **Rules:**
     - **Agent `model`:** `Some(m)` with no `[models.<m>]` is an `Error`
       naming the agent and `m`.
     - **Agent `sandbox`:** `Some(p)` with no `[sandbox.profile.<p>]` is
       an `Error` naming the agent and `p`. This holds whether or not the
       sandbox is enabled.
     - **An agent or runbook file that does not load** is one `Error`
       naming the file and the loader's error. The walk carries on.
     - **Runbook `agent:`:** a name with no `agents/<name>/` agent is an
       `Error`.
     - **Runbook `hosts:`:** each entry that is not a configured
       `[hosts.<name>]` is an `Error`. Accept exactly the names the ghost
       host gate (`src/daemon/executor/host_gate.rs`) accepts; if that
       includes `local`, `local` is not an error.
     - **`[ai] prompt`:** `etc/prompts/<prompt>.toml` missing, or not
       parseable as a `PromptDef`, is an `Error`. Its message says the
       daemon falls back to the built-in minimal prompt.
     - **Unused profile:** only when `[sandbox] enabled`, each
       `[sandbox.profile.<p>]` that is named by no agent's `sandbox`, no
       `[hosts.<h>] sandbox_profile` and not `script_profile` is a
       `Warning`.
   - **Not checked:** kit names, because a bare kit name may be an sbx
     built-in and `doctor`'s kits row already validates through sbx.
     Also not checked: `ssh_target`, which is refused at run time.
2. **Wiring. Reported everywhere, gating nothing.**
   - **Daemon start** (`src/daemon/startup.rs`, after the config is
     loaded and installed): log each workspace `Error` at `error` level
     and each `Warning` at `warn` level, in `Display` form. Start goes
     on.
   - **Reload** (`Request::Reload` in `src/daemon/server/mod.rs`): append
     each workspace diagnostic's `Display` text to the `warnings` of
     `Response::Reloaded`. The reload is never refused for one.
   - **`doctor`** (`src/cli/doctor.rs` `gather`): append workspace
     `Error`s to `config_errors` and `Warning`s to `config_warnings`, so
     the existing config row shows them.
     - **`doctor.rs` is at its 800-production-line cap.** Keep the
       change to `gather` to a line or two. If that is not enough, move
       an existing helper into `src/cli/doctor_config.rs` first.
     - Never add to `tests/hygiene_allowlist.txt` or
       `tests/layering_allowlist.txt`.
3. **No behaviour change at run time.** Ghost runs, the prompt fallback
   and the host gate work as before. This phase only reports.

## Tests (names; you write the bodies)

In `src/daemon/workspace_check.rs`'s tests. Each takes the HOME guard
`crate::test_home()` **once** (it is not re-entrant) and writes its
agents, runbooks and prompts under that HOME:

- `workspace_check_agent_dangling_model_and_profile`: an agent naming
  model `nope` and sandbox `gone` gives exactly two `Error`s. One is at
  `model` and one at `sandbox`, and both name the agent and the missing
  entity. An agent naming a configured model and profile gives none.
- `workspace_check_runbook_dangling_agent_and_host`: a runbook with
  `agent: ghost-agent` (no such agent) and `hosts: [web01]` (not
  configured) gives one `Error` for each. A runbook naming a real agent
  and a configured host gives none.
- `workspace_check_missing_prompt`: `[ai] prompt = "nope"` with no
  `etc/prompts/nope.toml` gives one `Error` at `ai.prompt`. The seeded
  `sre` prompt gives none.
- `workspace_check_unused_profile_warns`:
  - with the sandbox enabled, a profile `web` that nothing names gives one
    `Warning` at `sandbox.profile.web`;
  - once an agent names it, there is none;
  - with the sandbox disabled, there is none.
- `workspace_check_clean_workspace_is_silent`: a workspace whose every
  reference resolves gives an empty list.

**Existing tests:** none is deleted or weakened.

## Acceptance criteria

- **The four gates pass:**
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste the `test result:` lines into an `(evidence)` entry, never
  per-test `… ok` lines.
- `cargo test --lib -- workspace_check_` runs 5 tests, and all pass. It
  runs 0 today. Run it once.
- `grep -n "check_workspace" src/daemon/startup.rs src/daemon/server/mod.rs src/cli/doctor.rs`
  prints at least 3 lines, one per caller. It prints nothing today. Run
  it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md tests/doc_truth.rs`
  prints nothing. Run it once.
- `grep -c "test_home()" src/daemon/workspace_check.rs` prints `5` or
  more: every test writes only under the test HOME, never the real
  `~/.daemoneye`. Run it once.
- **Closed file list:**
  - `src/daemon/workspace_check.rs` (new), and `src/daemon/mod.rs` for
    its `mod` line;
  - `src/daemon/startup.rs`, `src/daemon/server/mod.rs`,
    `src/cli/doctor.rs` and, if needed, `src/cli/doctor_config.rs`;
  - this doc.

  Name any other file in the Update Log, with the reason.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** create `src/daemon/workspace_check.rs` with
    `check_workspace` returning an empty `Vec`, and its `mod` line.
  - **Then, in order:**
    1. the five tests, red;
    2. the rules until they pass;
    3. the three callers.
  - Make an edit at least every 8 turns. Work compiler-first. Do not
    survey callers or search git history.
  - **Never use `sed -i`.**
  - Gate test-only imports with `#[cfg(test)]`; the post-write lint hook
    strips them otherwise.
  - Keep every function under 150 lines.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1 and the tests. Done when
   `cargo test --lib -- workspace_check_` runs 5 tests, all passing.
3. **Wire.** Required behaviour 2. Done when `cargo build` passes and the
   `check_workspace` grep prints 3 or more lines.
4. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
5. **Capture the evidence.** Write the `(evidence)` entry, then set
   **Status** to `review`.

## Authorizations

- The workspace check, reporting dangling references as `Error` and an
  unused profile as `Warning`. The PE approved this on 2026-12-04:
  design § 3.2.
- Reporting without gating start or reload. This is an architect
  decision pending the PE (see Goal).

## Out of scope

- Gating daemon start or reload on a workspace `Error`. This waits on the
  PE.
- `daemoneye config check` (phase 08a), and `edit_file`'s reload report
  (phase 08c moves `edit_file` off config.toml).
- Kit names and `ssh_target`.
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-05 (escalation)

**Chosen lever:** session takeover
**Rationale:** the dispatch hard-failed after 60 read-only turns with no
edit (`NoProgressStall`). This is the GLM read-paralysis pattern, and for
new code of this size a takeover is quicker and more certain than a
refined re-dispatch.

### Update — 2026-12-05 (review: takeover, done)

**Executor:** Claude (direct); the GLM run made no change.
**Verdict:** escalated.

- **`src/daemon/workspace_check.rs`** (new) holds
  `check_workspace(cfg) -> Vec<Diagnostic>`, with four rule groups: the
  agents, the runbooks, the prompt and the unused profiles. Each
  diagnostic names the file the reference is in and its key.
- **Deviation from the doc: severity follows what the run time does.**
  The doc made every dangling reference an `Error`. Running the check on
  a fresh test HOME showed that the three **seeded** agents (architect,
  researcher, sysadmin) name models (`opus`, `gemini-pro`, `lmstudio`)
  that the starter config does not define. `doctor` fails its config
  row on any `Error`, so every fresh install would have exited 1. The
  split is now:
  - **`Error`**, for what the run time refuses: an agent's `sandbox`
    profile (the ghost is refused, 05a) and a runbook `hosts:` entry
    (the host gate refuses it).
  - **`Warning`**, naming the fallback, for what the run time silently
    falls back from:
    - an agent's `model` (the default model);
    - a runbook's `agent:` (the runbook's own settings,
      `merge_runbook_ghost_config_from`);
    - `[ai] prompt` (the built-in minimal prompt);
    - and, as the doc says, an unused profile.

  This is flagged for the PE beside the start/reload gate question. The
  seeded agents' model names belong to phase 07b's starter config.
- **Wiring:**
  - `validate_and_init_config` (`src/daemon/startup.rs`) logs each
    diagnostic at `error` or `warn`;
  - the `Request::Reload` arm (`src/daemon/server/mod.rs`) appends each
    one to `Response::Reloaded.warnings`;
  - `doctor`'s `gather` calls `doctor_config::add_workspace`, which adds
    them to `config_errors` / `config_warnings`.

  Nothing refuses start or reload.
- **`src/cli/doctor.rs`** sits at its 800-line cap. The new call took it
  to 801, so `binary_present` moved to `src/cli/doctor_config.rs`, which
  `doctor.rs` imports. The allowlists are untouched.
- **Tests:**
  - five `workspace_check_` tests, each taking `crate::test_home()` once
    and clearing the seeded agents first;
  - the real `~/.daemoneye/agents/researcher/config.toml` still has its
    2026-10-12 mtime, so no test wrote to the real HOME.

Evidence:
- `cargo test --lib -- workspace_check_` →
  `test result: ok. 5 passed; 0 failed`.
- `grep -n "check_workspace" src/daemon/startup.rs src/daemon/server/mod.rs src/cli/doctor_config.rs`
  → 3 lines. `doctor.rs` reaches it through `doctor_config::add_workspace`.
- `grep -c "test_home()" src/daemon/workspace_check.rs` → `5`.
- The protected-files diff → nothing.
- **Gates:**
  - `cargo fmt --all -- --check` exit 0
  - `cargo build` exit 0
  - `cargo clippy --all-targets --all-features -- -D warnings` exit 0
  - `cargo test`: lib `test result: ok. 3595 passed; 0 failed; 10 ignored`,
    hygiene `16 passed`, and every integration binary is ok.

### Update — 2026-12-05 (PE decision)

The PE agreed that the workspace check reports and never gates daemon
start or reload, and kept the severity split: `Error` where the run time
refuses the reference, `Warning` where it falls back. Phase 09 brings
design § 3.2 into line.
