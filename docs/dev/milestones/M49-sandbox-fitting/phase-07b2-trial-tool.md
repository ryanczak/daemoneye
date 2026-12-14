# Phase 07b2 — trial-tool: `trial_sandbox`, asked once per target, capped, reported

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 07a (the trial engine) and phase 07b1 (`draft_grants` and the trial panel)
**Estimated diff:** about +700 lines: one new executor file, the tool plumbing across the usual checklist files, a session field, and docs (about half tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-14 — drafted (todo).

## Goal

M49's step 3 is "It runs a **trial** of the target in a throwaway sandbox built from the draft". Step 5 is "It revises the draft and runs another trial, until the target runs" (README § "How a fit works"). This phase is the AI tool that does that: `trial_sandbox(target, kit_yaml, profile_toml)`.

It does these things in order:
1. It writes the draft.
2. It checks the draft.
3. It asks the user on the first trial of the target in this session, naming the target and the draft's grants. It never asks again for that target in that session (PE decision, 2026-12-13).
4. It runs phase 07a's `run_trial`.
5. It returns the rendered report.

Ghosts are refused (PE decision, 2026-12-12). There is a per-target trial cap per session.

This phase trials **script jobs** only. A runbook target is refused with a clear message; phase 08 adds the runbook trial. A trial never writes the credential binding: phase 09's `apply_sandbox_fit` does that, behind its own panel. A draft whose kit needs a credential trials without it, and the report carries sbx's `Note: no binding authorizes …` line.

## Architecture references (facts, so you need not re-read the tree)

- **The engine** (`src/daemon/executor/sbx_trial.rs`, phase 07a):
  - `pub struct TrialInput<'a> { draft: &FitDraft, trial_id: &str, script_name: &str, host_path: &str, kits_dir: &Path, home: &Path }` (line 24);
  - `pub async fn run_trial(run: &SbxRunner, cfg: &SandboxConfig, input: &TrialInput<'_>) -> TrialReport` (line 184);
  - `TrialReport` (line 35) with `pub` fields `sandbox`, `refused`, `exit_code`, `timed_out`, `blocked`, `missing_commands`, `missing_paths` and the rest;
  - `succeeded()` (line 56) and `render()` (line 61). `render`'s second line is the `result:` line.
  - **Live finding from the 07a review:** sbx's proxy answers a blocked HTTPS request with a body, and `curl -sS` exits 0, so `succeeded()` can be true while `blocked` is non-empty. Behaviour 1 adds the stricter test.
  - The tests there show how a full trial is canned. `write_good_draft`, `valid_json`, `write_kits` and `verbs` are at lines 359–405, and `a_trial_creates_stages_runs_reports_and_tears_down` follows them. The canned order is: kit validate, `push_ready`, create, cp, exec, cat, policy log, rm.
- **Drafts** (`src/config/fit_drafts.rs`):
  - `FitTarget::parse(&str) -> Result<FitTarget, String>` (line 27). Its `Err` text is already a full sentence.
  - `FitTarget` is `Job(String)` or `Runbook(String)` and `Display`s as `job:<id>` / `runbook:<name>`.
  - `write_draft(root, &target, kit_yaml, profile_toml) -> Result<FitDraft, String>` (line 156).
  - `check_draft(&draft, home) -> Vec<DraftProblem>` (line 414) is pure. A `DraftProblem` has `severity: DraftSeverity` (`Error` / `Warning`) and `message`.
- **Grants and the panel** (phase 07b1):
  - `crate::config::fit_grants::draft_grants(&FitDraft) -> Vec<String>`.
  - `Response::TrialPrompt { id, target, grants }` and `Request::TrialResponse { id, approved }` in `src/ipc.rs`. The chat client already answers the prompt.
- **The model for asking: `restart_daemon`** (`src/daemon/executor/dispatch_config_restart.rs`, `ask_and_record` at lines 61–110). It does:
  1. `client.send(Response::RestartPrompt { … })`;
  2. one `client.read_reply(&mut line)` under `tokio::time::timeout(USER_PROMPT_TIMEOUT, …)`;
  3. `Ok(Ok(0))` is `Err(anyhow!("EOF"))`;
  4. an approval only when `serde_json::from_slice::<Request>(&line)` is `Ok(Request::RestartResponse { id: reply_id, approved: true }) if reply_id == id`;
  5. anything else is a denial.

  `USER_PROMPT_TIMEOUT` is a private const in `src/daemon/executor/mod.rs:214`, reachable from a child module as `super::USER_PROMPT_TIMEOUT`.
- **Session state** (`src/daemon/session.rs`):
  - `SessionEntry` (line 131) holds the in-memory, not-persisted `pending_restart: Option<bool>` (line 147). Copy that style.
  - Its only struct literal is `new_interactive()` (around line 400). `new_ghost` and `from_disk` start from it.
  - `with_sessions(sessions, |store| …)` (line 552) is the only way in, and `store.get_mut(sid)` gives the entry.
- **Scheduled jobs** (`src/scheduler.rs`):
  - `ScheduleStore::list() -> Vec<ScheduledJob>` (line 561);
  - `ScheduledJob { id, name, action: ActionOn, … }`;
  - `ActionOn::Script(String)` holds a script name. `ActionOn::describe()` gives `script: x`, `ghost: y` and so on.
  - Tests build a store with `ScheduleStore::new_empty()`, `ScheduledJob::new(name, ScheduleKind::Once { at: chrono::Utc::now() }, ActionOn::Script("check.sh".into()), None)` and `store.add(job)`, which returns the id. See `src/daemon/executor/schedule.rs:1376`.
- **Paths:**
  - `crate::config::fit_drafts_dir()`, `crate::config::kits_dir()` and `crate::config::scripts_dir()`;
  - `crate::daemon::executor::sbx_lifecycle::mount_home()` (line 332), the `$HOME` that mount checks resolve against.
  - A scheduled run finds a script at `scripts_dir().join(name)` (`src/scripts.rs:86`, `resolve_script`).
- **The runner and the config inside `route`** (`src/daemon/executor/route.rs`, `route` at line 72):
  - `sandboxes.sbx_runner()` gives the `SbxRunner`, and the skills arm already destructures `sandboxes` from `ctx`;
  - `crate::config::current().sandbox` is the `SandboxConfig`;
  - `is_ghost` is `snap.ghost_policy.is_some()`;
  - `schedule_store: &Arc<ScheduleStore>` and `session_id: Option<&str>` are in scope.
- **Adding an AI tool:** see CLAUDE.md § "Adding a new AI tool (checklist)". For this tool:
  - **`src/ai/types/pending.rs`:**
    - a **top-level** `CallKind::TrialSandbox { target: String, kit_yaml: String, profile_toml: String }`, like `ActivateSkill` (line 370);
    - a `tool_name()` arm giving `"trial_sandbox"`;
    - an entry in the `should_emit_tool_feedback` `matches!` list (around line 480), since a trial runs for minutes and the spinner should show.
  - **`src/ai/types/pending_wire.rs`:** an arm giving `json!({"target": …, "kit_yaml": …, "profile_toml": …})`.
  - **`src/ai/types/pending_summary.rs`:** an arm giving the `target` alone.
  - **`src/ai/tools/args.rs`:**
    - `#[derive(Deserialize)] pub(super) struct TrialSandboxArgs { target: String, kit_yaml: String, profile_toml: String }`;
    - `impl_tool_args!(TrialSandboxArgs => TrialSandbox { target, kit_yaml, profile_toml });`, the non-family form at line 520.
    - Production ends near line 785, so about 15 lines are free.
  - **`src/ai/tools/dispatch.rs`:** an arm `"trial_sandbox" => dispatch::<TrialSandboxArgs>(id, args, ts),`. Put the parse test in a new `src/ai/tools/dispatch_fit_tests.rs`, declared like `dispatch_schedule_tests.rs` at the top of `dispatch.rs` (lines 7–9: `#[cfg(test)] #[path = "dispatch_fit_tests.rs"] mod fit_tests;`). `src/ai/tools/dispatch_tests.rs` is at its cap.
  - **`src/ai/tools/defs.rs`:** a `ToolDef` with `deferred_group: Some("fit")` and `category: Category::Run`, and `"trial_sandbox"` added to `APPROVAL_GATED_TOOLS` (line 28). The tool prompts on a target's first trial, and the per-target cap bounds the rest.
  - **The compiler names every other exhaustive `match` on `CallKind`.** Add an arm to each in the same style as `ActivateSkill`'s.
- **The executor's modules** are declared at the top of `src/daemon/executor/mod.rs` (`mod dispatch_config;` at line 6). That file is allowlisted at `file src/daemon/executor/mod.rs 802` (`tests/hygiene_allowlist.txt:42`), so one more `mod` line makes it 803.
- **Masking:** `crate::ai::filter::mask_sensitive(&str) -> String`.
- **Events:** `crate::daemon::utils::log_event(name, serde_json::json!({…}))` (as `src/daemon/executor/schedule.rs:2` imports it). `log_event` stamps `ts` and `pid` itself. A test that reaches `log_event` must first take `let (_home, _dir) = crate::test_home();`, or it panics.
- **Test client** (`src/daemon/executor/knowledge/kit_writes_tests.rs`, lines 49–85):
  - a reply line built with `serde_json::to_string(&Request::…)` plus `\n`;
  - `tokio::io::BufReader::new(std::io::Cursor::new(reply_bytes))`;
  - `crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader)`;
  - `frames(&out)` parses every sent `Response`.

  An **empty** reader makes `read_reply` return `Ok(0)`, so a prompt sent against it ends in the `EOF` error. That is how a test proves no prompt was sent.
- **Fakes:** `crate::daemon::executor::ghost_sandbox::test_support::{fake, run, ok_run, push_ready, sbx_config, enabled_sbx}`, which are `#[cfg(test)] pub(crate)`.

## Required behaviour

1. **The stricter verdict** (`sbx_trial.rs`).
   - Add `pub fn fit_works(&self) -> bool`. It is `self.succeeded() && self.blocked.is_empty() && self.missing_commands.is_empty() && self.missing_paths.is_empty()`.
   - In `render()`, right after the `result:` line, add one line: `fit: works` when `fit_works()`, else `fit: not yet`.

2. **The session's trial counts** (`session.rs`). Add `pub fit_trials: std::collections::HashMap<String, u32>` to `SessionEntry`, with a doc comment: trials run per fit target (`job:<id>` / `runbook:<name>`) in this session (M49 07b2); a target present here is not asked again; in memory only, not persisted. Initialise it empty in `new_interactive()`.

3. **The tool's executor** (`src/daemon/executor/dispatch_fit.rs`, new; `mod dispatch_fit;` in `executor/mod.rs`, in order among the `dispatch_*` lines).
   - `pub(super) const TRIAL_CAP_PER_TARGET: u32 = 10;`
   - `pub(super) struct FitPaths { pub drafts: PathBuf, pub kits: PathBuf, pub scripts: PathBuf, pub home: PathBuf }`, with `pub(super) fn from_config() -> Self` built from the four path functions above.
   - `pub(super) struct TrialCall<'a> { pub call_id: &'a str, pub target: &'a str, pub kit_yaml: &'a str, pub profile_toml: &'a str }`.
   - `pub(super) struct TrialEnv<'a> { pub is_ghost: bool, pub session_id: Option<&'a str>, pub sessions: &'a SessionStore, pub schedule_store: &'a ScheduleStore, pub run: &'a SbxRunner, pub cfg: &'a SandboxConfig, pub paths: &'a FitPaths }`.
   - `pub(super) async fn trial_sandbox<C: ToolClient>(call: TrialCall<'_>, env: TrialEnv<'_>, client: &mut C) -> anyhow::Result<ToolCallOutcome>`.

   It runs these steps in this order. Every refusal returns `Ok(ToolCallOutcome::Result(text))`, with text starting `Error: `. Steps 1–9 send no frame and make no sbx call.
   1. `is_ghost` → `Error: trial_sandbox is not available in a Ghost Shell; fitting a sandbox is the user's.`
   2. `session_id` is `None` → `Error: trial_sandbox needs a chat session.`
   3. `!cfg.enabled` → `Error: the sandbox is disabled ([sandbox] enabled = false); a trial needs it.`
   4. `FitTarget::parse(target)`. On `Err(e)` → `Error: {e}`.
   5. A `Runbook` target → `Error: trial_sandbox trials a scheduled script job (job:<id>); runbook trials are not available yet.`
   6. The job is the one in `schedule_store.list()` whose `id` equals the target's id.
      - None → `Error: no scheduled job {id}.`
      - Its action is not `ActionOn::Script(name)` → `Error: job {id} runs {action.describe()}; only a script job can be trialled.`
      - A `name` that contains `/`, or `paths.scripts.join(name)` that is not a file → `Error: script {name} not found in {paths.scripts.display()}.`
   7. **The cap.** If the session's `fit_trials` count for `target.to_string()` is `>= TRIAL_CAP_PER_TARGET` → `Error: {target} has had {TRIAL_CAP_PER_TARGET} trials in this session, the cap; no trial ran.`
   8. `write_draft(&paths.drafts, &target, kit_yaml, profile_toml)`. On `Err(e)` → `Error: the draft was not written: {e}`.
   9. `check_draft(&draft, &paths.home)`. If any problem has `DraftSeverity::Error`, return without asking and without counting:
      - `Error: the draft has problems; no trial ran.`
      - then one `problem: <message>` line per problem, every problem, warnings included.

      The whole text is masked.
   10. **Ask once.** When the count is 0:
       - send `Response::TrialPrompt { id: call_id, target: target.to_string(), grants }`, where `grants` is `draft_grants(&draft)` with each line masked;
       - read one reply exactly as `ask_and_record` does (`Ok(Ok(0))` is `Err(anyhow!("EOF"))`);
       - anything but `Request::TrialResponse { id == call_id, approved: true }` → `The user declined the trial of {target}; nothing ran.` The count is unchanged, so the next call asks again.

       When the count is above 0, send nothing.
   11. Add 1 to the count. Call the result `n`.
   12. `trial_id` is the first 12 characters of `uuid::Uuid::new_v4().simple().to_string()`. Then call `run_trial(env.run, env.cfg, &TrialInput { draft: &draft, trial_id, script_name: &name, host_path: <the script path as str>, kits_dir: &paths.kits, home: &paths.home })`.
   13. `log_event("fit_trial", json!({"session": sid, "target": target.to_string(), "sandbox": report.sandbox, "exit_code": report.exit_code, "timed_out": report.timed_out, "refused": report.refused.is_some(), "blocked": report.blocked.len(), "fit_works": report.fit_works()}))`. Log no stdout, stderr or draft text.
   14. Return `mask_sensitive(&format!("Trial {n} of {TRIAL_CAP_PER_TARGET} for {target} (draft {draft.name}).\n{}", report.render()))`.

4. **The route arm** (`route.rs`). For `CallKind::TrialSandbox { target, kit_yaml, profile_toml }`, build `FitPaths::from_config()`, the runner `sandboxes.sbx_runner()` and `crate::config::current().sandbox`. Then call `dispatch_fit::trial_sandbox(TrialCall { call_id: &call.id, … }, TrialEnv { is_ghost, session_id, sessions, schedule_store, run: &run, cfg: &cfg, paths: &paths }, client).await`.

5. **The tool definition** (`defs.rs`, after `restart_daemon`'s `ToolDef`):
   - name `trial_sandbox`, group `Some("fit")`, `Category::Run`, all three params `ParamTy::Str` and required.
   - Description, verbatim:
     > Run one trial of a sandbox fit for a scheduled script job. Pass the whole draft each time: `kit_yaml` is a kit-spec v3 mixin granting what the script needs (hosts through network-policy, secrets through credential@1), and `profile_toml` is the profile that names it (its `mixins` must include the draft's kit name `fit-job-<id>`; host directories go in `mounts`, read-only unless the script writes there). The draft is checked first: problems come back with no trial. The first trial of a target in a session asks the user, naming the draft's grants; later trials of that target run without asking, up to 10 per session. The script runs once in a throwaway sandbox that is removed afterwards. The report gives the exit code, the hosts sbx blocked, missing commands and paths, and `fit: works` only when the script exited 0 with nothing blocked or missing — revise the draft and trial again until it does.
   - Param descriptions:
     - `target`: ``The job to fit, as `job:<id>` (the full id from list_schedules).``
     - `kit_yaml`: `The draft kit's kit.yaml text (kind: mixin).`
     - `profile_toml`: `The draft profile's TOML text: kit, mixins, network, mounts.`

6. **Docs that the gates hold.**
   - **CLAUDE.md:**
     - The count line becomes `**61 tools: 33 core + 28 deferred.**`.
     - Add a row after `restart_daemon`'s: ``| `trial_sandbox` | **fit** | Run one trial of a sandbox fit for a scheduled script job (M49): the draft (`kit_yaml` + `profile_toml`) is written to `~/.daemoneye/var/fit-drafts/` and checked — problems come back with no prompt; the first trial of a target in a session asks (yes/no, naming the target and the draft's grants), later ones of that target do not, up to 10 per session; the script runs once in a throwaway `de-fit-*` sandbox that is torn down on every path; the masked report gives the exit, blocked hosts, missing commands and paths, and `fit: works` only when all are clean. Runbook targets are refused (phase 08). Refused to ghosts |``
   - **README.md:**
     - In the prose at line 658: `**61 tools**`, `The 33 **core**` (unchanged) and `the 28 **deferred**`.
     - Add a Deferred-table row after `skills`: ``| `fit` | `trial_sandbox` **⚠** |``.
   - **`assets/prompts/sre.toml`:** after the `skills` group bullet, add:
     > - The `fit` group holds `trial_sandbox(target, kit_yaml, profile_toml)`: it fits a sandbox to a scheduled script job. Read the script, draft a mixin kit that grants exactly the hosts (network-policy) and secrets (credential@1) it needs and a profile that names the kit (`mixins = ["fit-job-<id>"]`, `network = { proxy = {} }`, host directories as read-only `mounts`), then trial it. Read the report: a blocked host means the kit's allow list is missing it, a missing command means the workload lacks it, a missing path means a mount is missing. Revise and trial again until the report says `fit: works`. The user is asked once per target per session; the cap is 10 trials.

     Its TOML string is a basic `"""` string with `\` line ends, like the bullets around it. Keep the backticks.

7. **Nothing else changes.** No new IPC type, config key or `PROTOCOL_VERSION` change, and no change to `sbx_lifecycle.rs`, `fit_drafts.rs`, `fit_grants.rs` or the chat client.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any other file.
- `src/daemon/executor/sbx_trial.rs`: Behaviour 1 and its test.
- `src/daemon/session.rs`: Behaviour 2.
- `src/daemon/executor/dispatch_fit.rs` (new) and one `mod` line in `src/daemon/executor/mod.rs`: Behaviour 3.
- `src/daemon/executor/route.rs`: Behaviour 4.
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`, `src/ai/tools/args.rs`, `dispatch.rs`, `defs.rs` and `dispatch_fit_tests.rs` (new): the tool plumbing (Behaviour 5).
- Any other file holding an exhaustive `match` on `CallKind` that the compiler names. Log each one.
- `CLAUDE.md`, `README.md` and `assets/prompts/sre.toml`: Behaviour 6.
- `tests/hygiene_allowlist.txt`: `executor/mod.rs` to 803, plus any count a gate names, each with a reason.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. Behaviour 1 and `fit_works_needs_a_clean_exit_and_nothing_blocked_or_missing`. Run `cargo test --lib sbx_trial` once.
2. Behaviour 5's plumbing: `pending*`, `args.rs`, `dispatch.rs`, `defs.rs` and the parse test. Then Behaviour 2. Add a temporary route arm that returns `Ok(ToolCallOutcome::Result(String::new()))`, so it builds. Run `cargo build` once.
3. Behaviour 3 and its tests. Replace the temporary arm with Behaviour 4. Run `cargo test --lib dispatch_fit` once.
4. Behaviour 6. Run `cargo test --test doc_truth` once.
5. The allowlist. Run `cargo test --test hygiene` once.
6. Run the mutation checks, then the gates.

**The tests.** Use these names.

- **`src/daemon/executor/sbx_trial.rs`:**
  - **`fit_works_needs_a_clean_exit_and_nothing_blocked_or_missing`.** Take the report of a full canned trial, as in `a_trial_creates_stages_runs_reports_and_tears_down`, but with an exec answer of `run(Some(0), "ok\n", "")` and a policy log with no blocked entry.
    - `fit_works()` is true, and `render()` contains `fit: works`.
    - Push one blocked `EgressEntry` into `report.blocked`. `succeeded()` stays true, `fit_works()` is false, and `render()` contains `fit: not yet`.
    - Then clear `blocked` and set `missing_paths` to one line: `fit_works()` is false.
- **`src/ai/tools/dispatch_fit_tests.rs`:**
  - **`trial_sandbox_parses_its_arguments`.**
    - All three fields parse into `CallKind::TrialSandbox`, and `tool_name()` is `trial_sandbox`.
    - A call missing `profile_toml` gives `None`.
    - `to_tool_call()`'s arguments parse back to the same three values. Model it on `dispatch_schedule_tests.rs`.
- **`src/daemon/executor/dispatch_fit.rs`, in `#[cfg(test)] mod tests`.** Each test does the following:
  - takes `let (_home, _dir) = crate::test_home();` first;
  - builds a `FitPaths` whose four paths all sit under one `tempfile::tempdir()`, with `scripts/check.sh` written;
  - uses a `SessionStore` holding `"chat-1"` → `SessionEntry::new_interactive()`, and a `ScheduleStore::new_empty()` with one script job for `check.sh`;
  - uses a good draft: the 07a test kit, and the profile `network = { proxy = {} }` plus `mixins = ["fit-job-<id>"]`, where `<id>` is the job id (lowercase already). It has **no mounts**.

  The tests:
  - **`trial_sandbox_refuses_a_ghost_without_a_trace`.** `is_ghost: true` gives text starting `Error:` and no frame. The fake records no call, and `paths.drafts` does not exist afterwards.
  - **`trial_sandbox_refuses_a_disabled_sandbox_and_a_bad_target`.** Four cases, each `Error:` with no frame and no sbx call:
    - `sbx_config(false)`;
    - a `runbook:x` target, whose text contains `runbook trials are not available`;
    - a `job:` id no job has, whose text contains `no scheduled job`;
    - a job whose action is `ActionOn::Alert`, whose text contains `only a script job`.
  - **`a_draft_with_problems_is_refused_without_asking`.** A profile whose `mixins` omits the draft kit gives text containing `no trial ran` and a `problem:` line. There is no frame and no sbx call, and the session's `fit_trials` has no entry.
  - **`the_first_trial_asks_and_a_later_one_does_not`.**
    - The first call gets a reader holding `TrialResponse { id: "c1", approved: true }` and a full canned trial. The frames hold exactly one `Response::TrialPrompt`, with `target == "job:<id>"` and `grants` containing `"workload: shell"`. The text contains `Trial 1 of 10 for job:` and `Trial of job:`, and the recorded verbs contain `create` and `rm`.
    - The second call gets an **empty** reader and a second full canned trial. It returns `Ok`, with no `TrialPrompt` frame, and the text contains `Trial 2 of 10`.
  - **`a_declined_trial_runs_nothing_and_asks_next_time`.**
    - A reply of `approved: false` gives text containing `declined` and no sbx call. `fit_trials` has no entry.
    - A next call with an approving reply sends a `TrialPrompt` again.
  - **`the_cap_refuses_a_target_at_ten_trials`.** Set the session's `fit_trials["job:<id>"]` to 10 before the call. The text contains `the cap`, with no frame and no sbx call.

**Gotchas.**
- **Caps.**
  - `args.rs` production has about 15 free lines.
  - `executor/mod.rs` is allowlisted at 802. The `mod` line makes it 803; update that line.
  - The new files have 800 production lines and 2000 test lines.
  - If a gate names any other file over its cap, add one allowlist line with the count the gate reports and the reason `M49 phase-07b2 — trial_sandbox`. Never squeeze blank lines or comments to fit.
- **No `#[allow]`.** The two context structs exist so `trial_sandbox` takes three arguments. Keep it under 150 lines by splitting out `resolve_job` (steps 4–6) and `ask_once` (step 10) as helpers.
- **The FIFO is order-sensitive.** Push each full trial's answers in the exact order 07a's full-trial test uses. When two trials run in one test, push the second set after the first call returns.
- **Real `HOME` and real sbx.** Every path is under the temp dir, and the profile has no mounts. Never call `FitPaths::from_config()` in a test. Use only the fake runner. The architect runs a leak check and a shim check at review.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`.
- **`doc_truth`** checks the CLAUDE.md table, its count line, the README tables, the README prose numbers, and that `APPROVAL_GATED_TOOLS` matches the README's **⚠** marks. Run it once after Behaviour 6 and fix whatever it names.

## Acceptance criteria

Today criterion 1 prints eight `missing:` lines, and criteria 2 and 3 print `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in fit_works_needs_a_clean_exit_and_nothing_blocked_or_missing trial_sandbox_parses_its_arguments trial_sandbox_refuses_a_ghost_without_a_trace trial_sandbox_refuses_a_disabled_sandbox_and_a_bad_target a_draft_with_problems_is_refused_without_asking the_first_trial_asks_and_a_later_one_does_not a_declined_trial_runs_nothing_and_asks_next_time the_cap_refuses_a_target_at_ten_trials; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The tool is registered.** `grep -c '"trial_sandbox"' src/ai/tools/defs.rs` prints `2`: the `ToolDef` and the `APPROVAL_GATED_TOOLS` entry.
3. **The module.** `grep -c '^mod dispatch_fit;' src/daemon/executor/mod.rs` prints `1`.
4. **Mutation checks, run once each.** Paste the `test result:` lines, and restore each file with `git checkout -- <file>` or by re-editing, never from a backup copy.
   - Make step 10 ask on every call, not only when the count is 0. `the_first_trial_asks_and_a_later_one_does_not` fails.
   - Count a declined trial, by moving step 11 before step 10. `a_declined_trial_runs_nothing_and_asks_next_time` fails.
   - Make `fit_works()` return `succeeded()`. `fit_works_needs_a_clean_exit_and_nothing_blocked_or_missing` fails.
   - Change `>=` to `>` in the cap check. `the_cap_refuses_a_target_at_ten_trials` fails.
5. **Preservation.**
   - `git diff --stat 3e0537a7 -- src/ipc.rs src/ipc_types.rs src/cli/ src/config/ src/daemon/executor/sbx_lifecycle.rs Cargo.toml Cargo.lock` prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
6. **No silencer.** `git diff 3e0537a7 -- src/ | grep -c '^+.*#\[allow'` prints `0`.
7. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from edit steps 1, 3, 4 and 5, the lines from criterion 4, and the green lines for criteria 1 and 5. Use no `...` elisions and add no lines of your own.

## Test plan

- The unit tests above.
- At review (the architect):
  - a real-`HOME` leak check, and the lib suite under the logging `sbx` shim;
  - one live run: in a throwaway `HOME`, with the sbx daemon started for it and stopped after, a chat in a private tmux asks for a trial of a scheduled script that `curl`s a host the draft does not allow. The panel appears once. The report names the blocked host and says `fit: not yet`. A second trial of the revised draft does not ask, and `sbx ls` shows no `de-fit-*` afterwards.

## Authorizations

- The new `trial_sandbox` tool and its `fit` group, the `fit_trials` session field, the `fit_works` verdict, the new executor module, and the tests.
- The doc rows the gates require (CLAUDE.md, README) and the `sre.toml` bullet.
- `executor/mod.rs` to 803 in the allowlist, and any line a gate names, with a reason.

## Out of scope

- Runbook trials and the trial ghost: phase 08.
- Writing the kit, the profile or the binding into the config: phase 09.
- Script arguments: a trial runs the script with none, as 07a does.
- Persisting `fit_trials` across a restart. A restarted daemon asks again, which is safe.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–7, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–6 hold.
4. **Evidence** — criterion 7: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-14 11:20 (progress)

**Task breakdown for this dispatch:**

1. Behaviour 1 — `fit_works()` + the `fit:` render line in `sbx_trial.rs`, with `fit_works_needs_a_clean_exit_and_nothing_blocked_or_missing`.
2. Behaviour 5 — tool plumbing: `CallKind::TrialSandbox` in `pending.rs` / `pending_wire.rs` / `pending_summary.rs`, `TrialSandboxArgs` in `args.rs`, the `trial_sandbox` dispatch arm and `dispatch_fit_tests.rs`, the `ToolDef` and `APPROVAL_GATED_TOOLS` entry in `defs.rs`; compiler-named exhaustive-match arms as they surface.
3. Behaviour 2 — `SessionEntry::fit_trials` in `session.rs`.
4. Behaviour 3 — `dispatch_fit.rs` (executor) with its six tests; Behaviour 4 — the route arm replacing the temporary stub.
5. Behaviour 6 — CLAUDE.md, README.md, `assets/prompts/sre.toml` doc rows; `doc_truth` run.
6. Allowlist updates; `hygiene` run; mutation checks (criterion 4); the four gates.

### Takeover — 2026-12-14 (hard_fail fixed; done)

The executor's run ended `hard_fail` at turn 312 (100 read-only calls in a row). It had written every
behaviour except the docs, then re-ran `a_declined_trial_runs_nothing_and_asks_next_time` about
twenty times under `timeout`, reading the hang as a slow pipe. The architect took the phase over
(b72147a5):

- **The hang.** The test `push_full_trial` held the canned queue's `std::sync::Mutex` while it called
  `test_support::push_ready(&self.canned)`, which locks the same mutex, so the test deadlocked. It
  now pushes the kit-validate answer, releases the lock, calls `push_ready`, then pushes the rest.
- **A fake that recorded nothing.** The test module's own `fake_runner` never pushed an argv, so
  every "no sbx call" assertion was vacuous. The tests use `test_support::fake()`.
- **A decline as an error.** `ask_once` returned `Err(TrialDeclined)`, so a decline ended the tool
  call as an error, not the result text. It now returns `Ok(bool)`, and `trial_sandbox` returns
  `The user declined the trial of {target}; nothing ran.`
- **The draft.** The tests' profile named `kit = "daemoneye"` with an invented kit dir. It is now
  the spec's profile with no `kit` line, so the grants carry `workload: shell`. The bad-target
  test gained the spec's fourth case, an `ActionOn::Alert` job (`only a script job`).
- **Docs and counts.** CLAUDE.md, README.md and `assets/prompts/sre.toml` as behaviour 6. The
  `dispatch_tests.rs` count tests (61 total, 28 deferred, 6 Run, the `fit` group, a
  `minimal_args` arm) were missed by the spec. That file sits at its test-line cap, so the
  duplicate total-count assertion in `e2e_shell_context_tool_surface` went
  (`tool_table_counts_are_current` holds it).
- **Allowlist.** `file src/daemon/executor/mod.rs 803`, and two new `fn` lines with the reason
  `M49 phase-07b2 — trial_sandbox`: `PendingCall::arguments_value 156` and `route 174`. The new
  tool's arm took each per-tool match past 150.

Evidence (b72147a5):

```
cargo test --lib dispatch_fit
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 4432 filtered out; finished in 0.08s
cargo test --lib ai::tools
test result: ok. 67 passed; 0 failed; 0 ignored; 0 measured; 4371 filtered out; finished in 0.04s
cargo test (shim PATH): 16 suites, test result: ok on each; lib:
test result: ok. 4428 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 167.53s
criterion 4, mutation 1 (ask every call):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4437 filtered out; finished in 0.05s
criterion 4, mutation 2 (count a decline):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4437 filtered out; finished in 0.05s
criterion 4, mutation 3 (fit_works = succeeded):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4437 filtered out; finished in 0.04s
criterion 4, mutation 4 (>= to >):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4437 filtered out; finished in 0.05s
criterion 5, cargo test --test hygiene --test layering --test doc_truth:
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.31s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.22s
```

Criterion 1 printed nothing, 2 printed `2`, 3 printed `1`, the criterion 5 `git diff --stat`
printed nothing, and 6 printed `0`. fmt and clippy are clean. The leak check against the
pre-dispatch marker printed nothing. Under the sbx shim `cargo test --lib` logged 0 calls, and
`pgrep -fc '^/usr/bin/sbx daemon start'` printed 0. The full suite under the shim logged two
refused preflight probes (`version`, `daemon status --json`), both from `tests/isolation.rs`, which
predates M49. They are not this phase's.
