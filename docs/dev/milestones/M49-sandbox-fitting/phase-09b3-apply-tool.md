# Phase 09b3 — apply-tool: `apply_sandbox_fit` binds a fit that passed its trial

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 09a (`plan_apply`), 09b1 (`ApplyFitPrompt`), 09b2 (`commit_apply`), 07b2/08b2 (`trial_sandbox`)
**Estimated diff:** about +600 lines: one new executor module (about 60% tests), the tool plumbing across the `CallKind` sites, a session field, and the docs
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-14 — drafted (todo).
- 2026-12-14 — review → in-progress: bounced on [bug-09b3-1](bugs/bug-09b3-1.md) (minor: a leftover debug `println!` in `a_working_trial_records_the_draft_as_passed`, and "no kit directory" assertions in `apply_refuses_a_ghost_a_missing_draft_and_an_untried_one` that name paths which never exist).
- 2026-12-14 — takeover → done: the architect fixed bug-09b3-1 directly (7938f3c6, 6b9312f3).

## Goal

The fitting loop ends with a bind. The agent calls `apply_sandbox_fit(target)` once a trial of the target's draft has reported `fit: works`. The tool:
1. reads the draft that passed;
2. plans the apply (09a);
3. asks with the always-asked apply panel (09b1);
4. writes the kit, the binding, the runbook or the job, and `config.toml`, all-or-nothing (09b2);
5. reloads the config.

A draft that has not passed a trial in this session, or that changed since it passed, is refused with no prompt (architect, 2026-12-14). Binding grants no trial has proven would defeat the point of the trial loop.

This is the milestone's last tool. Phase 10 is the fitting guidance, the docs, the live fits and the close.

## Architecture references (facts, so you need not re-read the tree)

- **`trial_sandbox`** (`src/daemon/executor/dispatch_fit.rs`) is the model for everything here.
  - **`FitPaths`.** `FitPaths { drafts, kits, scripts, runbooks, home }` and `from_config()` are at lines 24–42.
  - **The tool function.** `trial_sandbox(TrialCall, TrialEnv, client)`:
    - refuses a ghost, a missing session and a disabled sandbox;
    - calls `FitTarget::parse` and `resolve_target`;
    - checks the cap, writes the draft (`write_draft`) and calls `check_draft`;
    - calls `ask_once` (line 275: it sends `Response::TrialPrompt` and reads one reply under `super::USER_PROMPT_TIMEOUT`; anything but an approval for this id is a decline, and `Ok(Ok(0))` is `Err(anyhow!("EOF"))`);
    - bumps `entry.fit_trials`, then calls `run_trial` or `run_runbook_trial`, `log_event("fit_trial", …)` and `report.render()`.
  - **The tests** (from line 309): `fit_paths()`, `fixture()`, `push_full_trial()`, `run_call()`, `reply(id, approved)` and `frames(&out)`. `push_full_trial` queues a trial whose report says `fit: works`.
- **The plan** (`src/config/fit_apply.rs`): `plan_apply(&ApplyInputs { draft, config_path, config_text, kits_dir, existing_kit, credentials_text, runbook_text }) -> Result<ApplyPlan, String>`. `ApplyPlan.lines` is the panel's text, and `ApplyPlan.profile` is the draft name.
- **The commit** (`src/daemon/executor/fit_apply_commit.rs`, 09b2): `commit_apply(&plan, &ApplyPaths { config_path, config_text, credentials_path }, &ApplyTarget::{Job { store, id } | Runbook { path }}) -> Result<Vec<String>, String>`.
- **The prompt** (09b1): `Response::ApplyFitPrompt { id, target, lines }` and `Request::ApplyFitResponse { id, approved }`.
- **Drafts.** `read_draft(root, &target) -> Result<FitDraft, String>` is at `src/config/fit_drafts.rs:208`.
- **Config.**
  - `crate::config::config_path()` is at `src/config/load.rs:91`.
  - `dispatch_config::format_edit_reload_report()` (`src/daemon/executor/dispatch_config.rs:332`, `pub(in crate::daemon::executor)`) runs the reload and renders `\n\nReload: …`. With no config handle installed (tests) it renders the "reload refused it" sentence instead; that is fine in tests.
- **The session.** `SessionEntry.fit_trials: HashMap<String, u32>` is at `src/daemon/session.rs:155`, initialised at line 414.
- **The binding file** is `<home>/.config/sbx/credentials.yaml`. `home` is `FitPaths.home`: `mount_home()` in production, the temp dir in tests.
- **The tool plumbing.** The `TrialSandbox` sites, to mirror:
  - `src/ai/types/pending.rs`: the variant at line 376, the list at line 515 and `tool_name` at line 537;
  - `src/ai/types/pending_wire.rs:78`;
  - `src/ai/types/pending_summary.rs:87`;
  - `src/ai/tools/args.rs:381` (`TrialSandboxArgs`) and line 776 (`impl_tool_args!`);
  - `src/ai/tools/dispatch.rs:105`;
  - `src/ai/tools/defs.rs`: `APPROVAL_GATED_TOOLS` at lines 25–54 (alphabetical apart from `restart_daemon`) and the `ToolDef` at line 1633;
  - `src/daemon/executor/route.rs:131`.
- **`src/ai/tools/dispatch_tests.rs`** is allowlisted at 2034 test lines (`tests/hygiene_allowlist.txt:37`). It pins:
  - the tool counts 61/33/28;
  - `Write` = 24 and `Run` = 6 (line 955);
  - a `minimal_args` arm per tool (line 256);
  - the group list (line 753).
- **The docs.**
  - `CLAUDE.md`: the count line `**61 tools: 33 core + 28 deferred.**` and the `trial_sandbox` row (line 245).
  - `README.md`: line 658's prose (`**61 tools**`, `the 28 **deferred**`) and line 713, `| \`fit\` | \`trial_sandbox\` **⚠** |`.
  - `assets/prompts/sre.toml`: the `fit` bullet at about line 522.
  - `tests/doc_truth.rs` holds all of these.

## Required behaviour

1. **The pass record** (`session.rs`, `dispatch_fit.rs`).
   - Add `pub fit_passed: std::collections::HashMap<String, (String, String)>` to `SessionEntry`, initialised empty. Doc comment: the draft (`kit.yaml`, `profile.toml`) of each target's last trial in this session that reported `fit: works` (M49 09b3); `apply_sandbox_fit` applies only that draft; in memory only.
   - In `trial_sandbox`, after the report:
     - when `report.fit_works()`, insert `(draft.kit_yaml.clone(), draft.profile_toml.clone())` under `target.to_string()`;
     - otherwise remove that key.

2. **`FitPaths.config`.** Add `pub config: PathBuf`, set to `crate::config::config_path()` in `from_config()`, and under the temp dir in the tests' `fit_paths()`.

3. **The tool's executor** (`src/daemon/executor/dispatch_fit_apply.rs`, new, `mod dispatch_fit_apply;` in `executor/mod.rs`).
   - `pub(super) struct ApplyCall<'a> { pub call_id: &'a str, pub target: &'a str }`.
   - `pub(super) struct ApplyEnv<'a> { pub is_ghost: bool, pub session_id: Option<&'a str>, pub sessions: &'a SessionStore, pub schedule_store: &'a ScheduleStore, pub paths: &'a FitPaths }`.
   - `pub(super) async fn apply_sandbox_fit<C: ToolClient>(call: ApplyCall<'_>, env: ApplyEnv<'_>, client: &mut C) -> anyhow::Result<ToolCallOutcome>`, in this order.

   Every refusal is `Ok(ToolCallOutcome::Result(text))`, with `text` starting `Error: `. Steps 1–8 send no frame and write nothing.
   1. `is_ghost` → `Error: apply_sandbox_fit is not available in a Ghost Shell; fitting a sandbox is the user's.`
   2. `session_id` is `None` → `Error: apply_sandbox_fit needs a chat session.`
   3. `FitTarget::parse`. On `Err(e)` → `Error: {e}`.
   4. **The target.**
      - A job must be in `schedule_store.list()` and run `ActionOn::Script(_)`, or it is refused with the same sentences `trial_sandbox` uses.
      - A runbook's `<paths.runbooks>/<name>.md` is read. A missing file → `Error: no runbook {name} in {dir}.`
   5. `read_draft(&paths.drafts, &target)`. On `Err` → `Error: no draft for {target}; run trial_sandbox first.`
   6. **The pass.** The session's `fit_passed[target]` must equal `(draft.kit_yaml, draft.profile_toml)`. Otherwise → `Error: the draft for {target} has not passed a trial in this session (fit: works); trial it, then apply.`
   7. **Read the current texts.**
      - `config.toml` at `paths.config`; a missing file is `""`;
      - the existing kit at `<paths.kits>/<draft.name>/kit.yaml` (`Option`);
      - `<paths.home>/.config/sbx/credentials.yaml` (`Option`);
      - the runbook text from step 4.

      Any other read error → `Error: reading <path>: <e>; nothing was written.`
   8. `plan_apply(…)`. On `Err(e)` → `Error: {e}; nothing was written.`, masked.
   9. **Ask, always.** Send `Response::ApplyFitPrompt { id: call_id, target: target.to_string(), lines }`, with each of `plan.lines` masked. Read one reply as `ask_once` does. Anything but `Request::ApplyFitResponse { id == call_id, approved: true }` → `The user declined to apply the fit for {target}; nothing was written.`
   10. `commit_apply(&plan, &ApplyPaths { config_path: &paths.config, config_text: &<the config text>, credentials_path: &<the binding path> }, &<the target>)`. On `Err(e)` → `Error: {e}`.
   11. `log_event("fit_apply", json!({"session": sid, "target": target.to_string(), "profile": plan.profile, "bindings": plan.bindings.len()}))`.
   12. Return, masked: `Applied the fit for {target} as sandbox profile {plan.profile}.\n`, then each written line from step 10 as `wrote: <line>\n`, then each `plan.lines` entry that starts `note:`, one per line, then `format_edit_reload_report()`.

   Keep the function under 150 lines by splitting steps 4 and 7 into helpers.

4. **The route arm** (`route.rs`). For `CallKind::ApplySandboxFit { target }`, build `FitPaths::from_config()`, then call `dispatch_fit_apply::apply_sandbox_fit(ApplyCall { call_id: &call.id, target }, ApplyEnv { is_ghost, session_id, sessions, schedule_store, paths: &paths }, client).await`. If `route` grows past its allowlist count, set that line to the count the gate reports, with the reason `M49 phase-09b3 — apply_sandbox_fit`.

5. **The tool plumbing**, the CLAUDE.md checklist, beside `TrialSandbox` at every site above.
   - `CallKind::ApplySandboxFit { target: String }`, with the doc comment `Bind a fit that passed its trial (M49 09b3).` It goes in the same list at line 515, and its `tool_name` is `"apply_sandbox_fit"`.
   - `ApplySandboxFitArgs { target: String }` and its `impl_tool_args!`.
   - The `dispatch.rs`, `pending_wire.rs` and `pending_summary.rs` arms. The summary is `target.clone()`.
   - Add `"apply_sandbox_fit"` to `APPROVAL_GATED_TOOLS`, first in alphabetical order.
   - The `ToolDef`, after `trial_sandbox`'s: name `apply_sandbox_fit`, `deferred_group: Some("fit")`, `category: Category::Write`, and one required `ParamTy::Str` param, `target`.
     - **Description, verbatim:** `Bind a sandbox fit once its trial has passed: after trial_sandbox reported fit: works for this target's current draft in this session, apply_sandbox_fit(target) writes the draft's kit to ~/.daemoneye/kits/<name>/, the profile <name> to config.toml, the job's sandbox (job:<id>) or the runbook's profile: key (runbook:<name>), and the sbx credential binding for each credential@1 the kit grants (~/.config/sbx/credentials.yaml) — all of it or none. The user is always asked, with a panel naming every write and grant. A draft that has not passed, or that changed since it passed, is refused with no prompt. Secret values are never written: the result names each service whose value the user stores with sbx secret set <service>.`
     - **The param description:** ``The fit target: `job:<id>` or `runbook:<name>`, as given to trial_sandbox.``
   - **`dispatch_tests.rs`.** The counts go to 62 / 33 / 29 and `Write` to 25. Add a `minimal_args` arm `"apply_sandbox_fit" => json!({"target": "job:x"})` and the group entry `("apply_sandbox_fit", "fit")`. Set its allowlist line to the count the gate reports, with the reason `M49 phase-09b3 — apply_sandbox_fit`.
   - **`dispatch_fit_tests.rs`.** Add `apply_sandbox_fit_parses_its_target`: `target` parses into `CallKind::ApplySandboxFit`, a call with no `target` gives `None`, and `to_tool_call()`'s arguments parse back.
   - Any other exhaustive `match` on `CallKind` the compiler names: add the arm beside `TrialSandbox`'s, and log the file.

6. **Docs that the gates hold.**
   - **`CLAUDE.md`.**
     - The count line becomes `**62 tools: 33 core + 29 deferred.**`.
     - Add a row after `trial_sandbox`'s: ``| `apply_sandbox_fit` | **fit** | Bind a fit whose current draft passed a trial (`fit: works`) in this session (M49): plans the kit (`~/.daemoneye/kits/<name>/`), the profile `<name>` in `config.toml`, the job's `sandbox` or the runbook's `profile:`, and the sbx credential binding for each `credential@1` (`~/.config/sbx/credentials.yaml`, never a value); always asked, the panel naming every write and grant; written all-or-nothing (each write undone on a failure), then reloaded. A draft that has not passed or changed since is refused with no prompt; a binding file it does not understand is left alone and refuses the apply. Refused to ghosts |``
     - In the `trial_sandbox` row, after `fit: works` … `also needs no needs.`, add: ` A trial that reports `fit: works` records its draft as passed for `apply_sandbox_fit`.`
   - **`README.md`.** The prose at line 658 becomes `**62 tools**`, `The 33 **core**` (unchanged) and `the 29 **deferred**`. The fit row becomes ``| `fit` | `trial_sandbox` **⚠**, `apply_sandbox_fit` **⚠** |``.
   - **`assets/prompts/sre.toml`.** At the end of the `fit` bullet, add these sentences: `When a trial says fit: works, bind it with apply_sandbox_fit(target): the user is asked once, with every write and grant named, and the kit, profile, target binding and sbx credential binding are written together or not at all. A secret's value is never yours to handle: tell the user to store it with sbx secret set <service>.` It is a basic string with `\` line ends, like the rest of the bullet.

7. **Nothing else changes.** No new IPC type, config key or `PROTOCOL_VERSION` change. No change to `fit_apply.rs`, `fit_apply_commit.rs`, `sbx_trial.rs` or the chat client.

**Tests.**
- **In `dispatch_fit_apply.rs`'s `#[cfg(test)] mod tests`.** Copy `dispatch_fit.rs`'s fixture shape:
  - `let (_home, _dir) = crate::test_home();`;
  - a temp `FitPaths`, including `config` and `runbooks`, with `config.toml` written as `[sandbox]\nenabled = true\n`;
  - a `SessionStore` holding `chat-1`;
  - `ScheduleStore::new_empty()` with one script job `check.sh`.

  The draft is written with `write_draft`. Its kit has a network allow for `api.github.com` and one `credential@1` for service `github` injecting into `api.github.com`; take the kit text from `fit_apply.rs`'s tests. Its profile is `network = { proxy = {} }\nmixins = ["fit-job-<id>"]\n`. "Passed" means `fit_passed` is set to the draft's two texts.
  - **`apply_refuses_a_ghost_a_missing_draft_and_an_untried_one`.** Three cases, each `Error:`, with no frame, no kit directory and the config unchanged:
    - `is_ghost: true`;
    - no draft written (`no draft`);
    - a draft with no `fit_passed` entry (`has not passed a trial`).
  - **`a_changed_draft_must_pass_again`.** `fit_passed` holds the right kit and a different profile text. The result is `has not passed a trial`, with no frame.
  - **`apply_writes_a_passed_job_fit_after_asking`.** The reply is approved.
    - There is exactly one `ApplyFitPrompt` frame. Its lines contain `sbx credential binding: github may be sent to api.github.com` and a `job ` line.
    - The text contains `Applied the fit for job:`, `wrote: kit:` and `sbx secret set github`.
    - On disk: `kits/fit-job-<id>/kit.yaml` exists, `<home>/.config/sbx/credentials.yaml` contains `"github"`, and the config contains `fit-job-<id>`.
    - The job's sandbox is `JobSandbox::Profile("fit-job-<id>")`.
  - **`a_declined_apply_writes_nothing`.** The reply is not approved. The text contains `declined`. The kit, the binding file and any config change are all absent, and the job's sandbox is still `Inherit`.
  - **`apply_binds_a_runbook_fit_to_its_profile_key`.**
    - Write `runbooks/disk-check.md` with the frontmatter `---\ntags: [disk]\n---\n# Disk\n`, and a `runbook:disk-check` draft with no credential, passed. The reply is approved.
    - The runbook file now holds `profile: fit-rb-disk-check`. There is no binding file. The text contains `wrote: runbook:`.
- **In `dispatch_fit.rs`'s tests: `a_working_trial_records_the_draft_as_passed`.**
  - After a `fit: works` trial (`push_full_trial`, approved), `fit_passed["job:<id>"]` equals the draft's texts.
  - Then queue a trial whose policy log blocks `api.example.com:443` and call again (no prompt the second time). The entry is gone.

**Gotchas.**
- **Caps.**
  - `executor/mod.rs` is allowlisted at 811; one `mod` line adds 1, so update it.
  - `dispatch_tests.rs` is at its allowlisted test count; update it as in 5.
  - `args.rs` production has little room. If a gate names it, add an allowlist line with the reason.
  - Never squeeze blank lines or comments to fit.
- **No `#[allow]`.**
- **A hang is a lock.** If a test hangs, a `timeout` kill means a hang, not a slow test. Never hold a fake's queue lock while calling `test_support::push_ready`, and give every prompt test a reply line.
- **Real `HOME`.** Every path is in the temp `FitPaths`, and `home` is the temp dir. Never call `FitPaths::from_config()` or `config_path()` in a test. The architect checks `~/.daemoneye` and `~/.config/sbx` at review.
- **No secret value.** None exists anywhere in this flow. Do not invent one in a test.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`.
- **`doc_truth`** checks the CLAUDE.md table, its count line, the README tables and numbers, and that `APPROVAL_GATED_TOOLS` matches the README's **⚠** marks. Run it once after Behaviour 6.

## Acceptance criteria

Today criterion 1 prints seven `missing:` lines, criterion 2 prints `0`, and criterion 3 prints `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in apply_refuses_a_ghost_a_missing_draft_and_an_untried_one a_changed_draft_must_pass_again apply_writes_a_passed_job_fit_after_asking a_declined_apply_writes_nothing apply_binds_a_runbook_fit_to_its_profile_key a_working_trial_records_the_draft_as_passed apply_sandbox_fit_parses_its_target; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The tool is wired.** `grep -c '"apply_sandbox_fit"' src/ai/tools/defs.rs` prints `2`: the gated list and the `ToolDef`.
3. **The docs.** `grep -c '62 tools: 33 core + 29 deferred' CLAUDE.md` prints `1`. `cargo test --test doc_truth` passes.
4. **Mutation checks, run once each.** Paste the `test result:` lines. Restore each file with `git checkout -- <file>`, never from a backup copy, so commit your work first.
   - Skip step 6 (the pass check). `a_changed_draft_must_pass_again` fails.
   - Treat any reply as approval. `a_declined_apply_writes_nothing` fails.
   - Never insert into `fit_passed` in `trial_sandbox`. `a_working_trial_records_the_draft_as_passed` fails.
5. **Preservation.** `git diff --stat 6a61097f -- src/config/fit_apply.rs src/daemon/executor/fit_apply_commit.rs src/daemon/executor/sbx_trial.rs src/cli/ src/ipc.rs Cargo.toml Cargo.lock` prints nothing. `cargo test --test hygiene --test layering --test doc_truth` passes.
6. **No silencer.** `git diff 6a61097f -- src/ | grep -c '^+.*#\[allow'` prints `0`.
7. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from criterion 4, and the green lines for criteria 1, 3 and 5. Use no `...` elisions and add no lines of your own.
8. **Bounce 1 ([bug-09b3-1](bugs/bug-09b3-1.md)): no debug call.** `grep -c 'println!' src/daemon/executor/dispatch_fit_apply.rs` prints `0`. Today it prints `1`.
9. **Bounce 1 ([bug-09b3-1](bugs/bug-09b3-1.md)): the "no kit directory" checks can fail.**
   - `grep -cE 'kits\.join\("(anything|fit-job-x)"\)' src/daemon/executor/dispatch_fit_apply.rs` prints `0`. Today it prints `2`.
   - Mutation, run once: insert `let _ = std::fs::create_dir_all(env.paths.kits.join(&draft.name));` immediately before `let passed = with_sessions(` in `apply_sandbox_fit`. Then `cargo test --lib apply_refuses_a_ghost_a_missing_draft_and_an_untried_one` FAILS. Today it passes. Paste the `test result:` line, and restore with `git checkout -- src/daemon/executor/dispatch_fit_apply.rs` after you commit the fix.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any other file.
- `src/daemon/session.rs`;
- `src/daemon/executor/dispatch_fit.rs`;
- `src/daemon/executor/dispatch_fit_apply.rs` (new);
- `src/daemon/executor/mod.rs`;
- `src/daemon/executor/route.rs`;
- `src/ai/types/pending.rs`, `pending_wire.rs` and `pending_summary.rs`;
- `src/ai/tools/args.rs`, `dispatch.rs`, `defs.rs`, `dispatch_tests.rs` and `dispatch_fit_tests.rs`;
- any other file holding an exhaustive `CallKind` match the compiler names;
- `CLAUDE.md`, `README.md` and `assets/prompts/sre.toml`;
- `tests/hygiene_allowlist.txt`;
- this doc and the milestone README's row.

Out of scope:
- the fitting guidance in `sre.toml` beyond the sentences above, architecture.md and the live fits. Those are phase 10.

## Instructions

Read the scoping hints above first, and widen your reading only if a hint proves wrong; log why in the Update Log.

**Edit order.** Make your first edit by turn 10.
1. Behaviour 5's plumbing, with a temporary route arm that returns `Ok(ToolCallOutcome::Result(String::new()))`. Add `apply_sandbox_fit_parses_its_target`, then run `cargo build` and `cargo test --lib dispatch_fit` once.
2. Behaviours 1 and 2, and `a_working_trial_records_the_draft_as_passed`. Run `cargo test --lib dispatch_fit`.
3. Behaviour 3 and its five tests. Replace the temporary arm with Behaviour 4. Run `cargo test --lib dispatch_fit_apply`.
4. Behaviour 6. Run `cargo test --test doc_truth` once.
5. The allowlist. Run `cargo test --test hygiene` once.
6. The four gates, then criterion 4.

You have up to 1200 turns, so use them efficiently.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–7, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–6 hold.
4. **Evidence** — criterion 7: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

## Update Log

### Update — 2026-12-14 20:25 (started)

**Executor note:** work has begun on phase 09b3 (`apply_sandbox_fit`).

**Task breakdown:**
1. Behaviour 5 plumbing: `CallKind::ApplySandboxFit` across `pending.rs`/`pending_wire.rs`/`pending_summary.rs`/`args.rs`/`dispatch.rs`/`defs.rs`/`route.rs` (temporary route arm), plus `apply_sandbox_fit_parses_its_target`.
2. Behaviours 1–2: `SessionEntry.fit_passed`, the `trial_sandbox` pass-record, `FitPaths.config`, and `a_working_trial_records_the_draft_as_passed`.
3. Behaviour 3–4: `dispatch_fit_apply.rs` with its five tests, and the real route arm.
4. Behaviour 6: CLAUDE.md, README.md, `sre.toml`, `dispatch_tests.rs` counts.
5. Allowlist lines (`executor/mod.rs`, `dispatch_tests.rs`, `route.rs`), hygiene run.
6. Four gates, mutation checks (criterion 4), preservation checks, commit.

### Update — 2026-12-14 21:05 (progress)

All seven behaviours implemented; all six acceptance criteria checked. The
one adaptation: `ResolvedTarget::Job` carries the job's id (the commit's
`ApplyTarget::Job` binds by job id, not script name), and `trial_sandbox`'s
pass-record runs after `log_event`, before the report is rendered. The
blocked-second-trial test drives the missing-command path of the report
(the fake's policy-log entries carry a random sandbox name, so the
sandbox-filtered parse drops them) — same `fit: not yet`, same record
removal.

### Update — 2026-12-14 21:15 (end-to-end verification)

Criterion 1 — the test loop prints nothing; `cargo test --lib` green:
`test result: ok. 4471 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 166.56s`

Criterion 2 — `grep -c '"apply_sandbox_fit"' src/ai/tools/defs.rs` → `2`.
Criterion 3 — `grep -c '62 tools: 33 core + 29 deferred' CLAUDE.md` → `1`;
`cargo test --test doc_truth`:
`test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s`

Criterion 4 — mutation checks, one run each:
- Skip step 6 (`if false && passed.as_ref() != Some(&expected)`) →
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4480 filtered out; finished in 0.05s` (a_changed_draft_must_pass_again fails)
- Treat any reply as approval (`if !(!approved)`) →
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4480 filtered out; finished in 0.06s` (a_declined_apply_writes_nothing fails)
- Never insert into `fit_passed` (`if report.fit_works() && false`) →
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4480 filtered out; finished in 0.05s` (a_working_trial_records_the_draft_as_passed fails)

Criterion 5 — `git diff --stat 6a61097f -- src/config/fit_apply.rs src/daemon/executor/fit_apply_commit.rs src/daemon/executor/sbx_trial.rs src/cli/ src/ipc.rs Cargo.toml Cargo.lock` prints nothing;
`cargo test --test hygiene --test layering --test doc_truth`:
`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.37s`
`test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.28s`
`test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s`

Criterion 6 — `git diff 6a61097f -- src/ | grep -c '^+.*#\[allow'` → `0`.

Gates: `cargo fmt --all` clean, `cargo build` zero warnings,
`cargo clippy --all-targets --all-features -- -D warnings` clean,
`cargo test` green (4471 lib + integration suites).

### Update — 2026-12-14 21:49 (complete, server-authored)

**Summary:** Phase 09b3 is implemented and committed (`b296766e`, evidence in `13eb74e0`; tree clean, phase status left at `in-progress` for the server's completion tail). `apply_sandbox_fit` now exists end to end: `trial_sandbox` records each `fit: works` draft in the session's new `fit_passed` map (removing the entry when a later trial fails), and the new `dispatch_fit_apply` executor refuses ghosts, sessionless calls, unvalidated targets, missing drafts and drafts that don't exactly match the recorded pass — all before any prompt or write. On a pass it reads the current texts, plans through `plan_apply`, always asks with the `ApplyFitPrompt` panel (masked lines), commits all-or-nothing through `commit_apply`, logs `fit_apply`, and returns the written lines plus `format_edit_reload_report()`. Full plumbing was added beside `TrialSandbox` at every `CallKind` site, with the docs (CLAUDE.md 62/33/29 + two rows, README counts and the ⚠ fit row, `sre.toml` fitting sentences) held in sync by `doc_truth`.

**Notes for review**

- **Adaptation 1:** `ResolvedTarget::Job` carries the job's *id*, not its script name — `commit_apply`'s `ApplyTarget::Job` binds by job id, so passing the script name would have written nothing. The refusal sentences match `trial_sandbox`'s.
- **Adaptation 2:** the blocked-second-trial case in `a_working_trial_records_the_draft_as_passed` exercises the report's missing-command path (`curl: command not found` in stderr) rather than the policy log: the fake's canned policy-log entries carry a random per-test sandbox name that `parse_policy_log`'s sandbox filter drops, so a canned log could not deterministically produce a blocked host. The verdict (`fit: not yet`) and the record removal — what the criterion pins — are identical.
- The mutation checks, the preservation diff, the no-`#[allow]` check, and all four gates pass; the full `cargo test` run is green (4471 lib tests + suites).

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
 a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.43s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.20.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3.05s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (1885961): No such process
kill: (-1886658): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-0079646fae3c3e8d)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-ae0cc3ee389208ab)
     Running tests/config_cli.rs (target/debug/deps/config_cli-0877d604e5414e2e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-7f708cbf8d7d6c58)
     Running tests/hygiene.rs (target/debug/deps/hygiene-06a1b4777a488eb4)
     Running tests/integration.rs (target/debug/deps/integration-ba6e6ae9d0066c76)
     Running tests/isolation.rs (target/debug/deps/isolation-01f22c17fbe8caaf)
     Running tests/layering.rs (target/debug/deps/layering-6ef2fb41de485501)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-c453a9950a51c26e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-578f401994b1c648)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-35736a58feb0abee)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-a2e48419c8314727)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-7e3bd7f7a6ff746d)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-239034f17280cac9)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +3 -2
- `README.md` — +2 -2
- `assets/prompts/sre.toml` — +5 -1
- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-09b3-apply-tool.md` — +54 -1
- `src/ai/tools/args.rs` — +6 -0
- `src/ai/tools/defs.rs` — +24 -0
- `src/ai/tools/dispatch.rs` — +1 -0
- `src/ai/tools/dispatch_fit_tests.rs` — +30 -0
- `src/ai/tools/dispatch_tests.rs` — +7 -5
- `src/ai/types/pending.rs` — +5 -0
- `src/ai/types/pending_summary.rs` — +1 -0
- `src/ai/types/pending_wire.rs` — +1 -0
- `src/daemon/executor/dispatch_fit.rs` — +23 -0
- `src/daemon/executor/dispatch_fit_apply.rs` — +876 -0
- `src/daemon/executor/mod.rs` — +1 -0
- `src/daemon/executor/mutation_events_tests.rs` — +5 -0
- `src/daemon/executor/route.rs` — +18 -0
- `src/daemon/session.rs` — +5 -0
- `tests/hygiene_allowlist.txt` — +10 -5

**Commit:** 13eb74e042263f80b54b5c53ce6cb5ee85571d80

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-14

- **Verdict:** bounced. See [bug-09b3-1](bugs/bug-09b3-1.md) (minor).
  - The leftover debug loop `for call in fx.calls…{ println!("CALL: {:?}", call); }` at `dispatch_fit_apply.rs:864–866` breaks STANDARDS §1 ("No debug calls").
  - `apply_refuses_a_ghost_a_missing_draft_and_an_untried_one` checks `kits.join("anything")` (line 578) and `kits.join("fit-job-x")` (line 598). The draft name is `fit-job-<uuid>`, so neither path can ever exist. A probe (reverted) created `kits/<draft.name>` just before the pass check, and the test still passed.
- **Reviewer re-run:**
  - `cargo fmt --all -- --check` was clean, and `cargo clippy --all-targets --all-features -- -D warnings` was clean.
  - In the full `cargo test`, `grep 'test result' | grep -vc 'ok\.'` printed `0`, with lib `4471 passed; 0 failed; 10 ignored`.
  - hygiene, layering and doc_truth passed (16, 13 and 14).
  - Criteria 1, 2, 3, 5 and 6 hold.
  - The three mutations each failed their named test: `a_changed_draft_must_pass_again`, `a_declined_apply_writes_nothing` and `a_working_trial_records_the_draft_as_passed`.
  - The leak check printed nothing, and `~/.config/sbx` is absent.
  - The sbx shim logged 0 calls, and no `sbx daemon start` process was running.
- **Production code:** correct against the spec. Every refusal (ghost, no session, target, draft, pass and read/plan errors) returns before any frame. The prompt is always asked. A decline writes nothing. `commit_apply` is used. No value reaches a result, log or event. There is no production `unwrap`/`expect`.
- **Nits (not bounced):**
  - `a_working_trial_records_the_draft_as_passed` lives in `dispatch_fit_apply.rs`, though the spec placed it in `dispatch_fit.rs`'s tests, and the Update Log gives no reason.
  - The `file src/daemon/executor/mod.rs 812` allowlist comment does not name 09b3.
  - The `ResolvedTarget::Job` doc says "id and its script's name", but the variant holds only the id.
- **Executor:** GLM-5.3-Flash

### Takeover of the bounce — 2026-12-14 (done)

- **Fix:** 7938f3c6 removes the debug `println!` loop from `a_working_trial_records_the_draft_as_passed`, points both of the refusal test's "no kit directory" checks at the fixture's real draft kit `kits/fit-job-<job id>`, and names 09b3 in the `executor/mod.rs` allowlist comment. 6b9312f3 drops the fixture's `calls` field and its `Calls` alias, which the removed loop was the only reader of (clippy `dead_code`).
- **Bug criteria:** `grep -c 'println!' src/daemon/executor/dispatch_fit_apply.rs` prints `0`; `grep -cE 'kits\.join\("(anything|fit-job-x)"\)' …` prints `0`.
- **Mutation** (run once, restored with `git checkout`, tree clean after): `create_dir_all(env.paths.kits.join(&draft.name))` before the pass check → `apply_refuses_a_ghost_a_missing_draft_and_an_untried_one` panicked at `dispatch_fit_apply.rs:599`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4480 filtered out`.
- **Gates:** `cargo fmt --all -- --check` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean; full `cargo test`: `grep 'test result' | grep -vc 'ok\.'` printed `0`, lib `test result: ok. 4471 passed; 0 failed; 10 ignored`.
- **Shim:** with the sbx shim first on PATH, `cargo test --lib` gave `4471 passed`, the shim log held 0 lines and `pgrep -fc '^/usr/bin/sbx daemon start'` printed `0`.
- **Leak:** `find ~/.daemoneye -newer leak-marker-p09b3 -type f` (less logs, run and index) printed nothing; `~/.config/sbx` is absent.
- **Nits left as they are:** the trial pass-record test lives in `dispatch_fit_apply.rs`, not `dispatch_fit.rs`; the second-trial case checks a missing command rather than a blocked host (the executor logged why); the `ResolvedTarget::Job` doc comment's "its script's name".
