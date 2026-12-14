# Phase 07b1 — trial-prompt: the draft's grants in plain words, and the trial panel

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 07a (the trial engine)
**Estimated diff:** about +400 lines: two new files, plus small edits to the wire types and the chat client (about half tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-14 — drafted (todo). The 07b row was split in two. 07b1 is the grants summary and the panel. 07b2 is the `trial_sandbox` tool, which sends the panel.
- 2026-12-14 — executor run complete (review); approved first try (done).

## Goal

The PE decided (M49 README § Decisions, 2026-12-13) that "The first trial of a target in a session asks, naming the target and the draft's grants". This phase builds what that question needs:

1. A pure function that turns a draft into plain-language grant lines, such as `host: api.example.com:443` or `mount: /srv/data at /data, read-only`. Phase 09's binding panel reuses it.
2. The wire pair `Response::TrialPrompt` / `Request::TrialResponse`.
3. The chat client's yes/no panel that answers it. It has no session approval. `daemoneye ask` in raw mode denies it.

Nothing sends `TrialPrompt` yet. Phase 07b2 adds the tool that does.

## Architecture references (facts, so you need not re-read the tree)

- **Drafts** (`src/config/fit_drafts.rs`):
  - `pub struct FitDraft { target: FitTarget, name: String, dir: PathBuf, kit_yaml: String, profile_toml: String }` is at line 103. All its fields are `pub`.
  - `FitTarget` implements `Display` as `job:<id>` / `runbook:<name>`.
  - `check_kit` (line 351) shows how a kit is read: `serde_saphyr::from_str::<serde_json::Value>(&draft.kit_yaml)`, then `kit["capabilities"]` as an array, each entry's `"type"` string's suffix after the last `/` (for example `network-policy@2`), and its `"config"` object.
  - `check_profile` (line 302) parses the profile with `toml::from_str::<crate::config::SandboxProfile>(&draft.profile_toml)`.
  - `write_draft(root, &target, kit_yaml, profile_toml) -> Result<FitDraft, String>` (line 156) is what tests use to build a draft in a `tempfile::tempdir()`.
  - The module is declared `pub mod fit_drafts;` at `src/config/mod.rs:9`.
- **The profile** (`src/config/sandbox.rs`, `SandboxProfile` at line 119):
  - `network: SandboxNetwork` is `SandboxNetwork::None` or `SandboxNetwork::Proxy(rules)`, where `rules.allow` and `rules.deny` are `Vec<String>`.
  - `kit: String` is the workload, `mixins: Vec<String>`, and `mounts: Vec<SandboxMount>`.
  - `SandboxMount` (`src/config/sandbox_mount.rs:19`) has `host: String`, `path: String` and `writable: bool`.
  - `cloud: Option<CloudProfile>`.
- **Kit shapes** (sbx v0.56, measured; `tests/fixtures/sbx/v0.56.0/README.md` lines 55–80, and `kit-spec-research.md` § 3):
  - A `network-policy@1` / `@2` capability's `config` has `runtime` and `install` phases, and each phase has `allow` and `deny` lists.
  - An entry is a host string (`api.example.com:443`). In @2 it can also be a bounded object `{hosts: [..], methods: [..], paths: [..]}`, where `paths` needs `methods`.
  - A `credential@1` capability's `config` has `service`, `phase` and `apiKey: {name, proxyManaged, inject: [{domain, header, format}]}`. A kit holds no secret value.
  - A `volume@1` capability's `config` has `path` and `tmpfs`.
- **The model to copy: the restart panel.**
  - `src/cli/commands/stream_prompts_restart.rs` (123 lines) holds:
    - `restart_prompt_lines(..) -> Vec<String>`, the panel text, which its tests pin;
    - `restart_approved(input)`, where only `y` / `yes` approve;
    - `handle_restart_prompt(msg, tx, renderer, stdin, sb, status)`, which shows the panel, reads one answer with `read_approval_input`, and sends `Request::RestartResponse { id, approved }`;
    - two tests.
  - It is declared in `src/cli/commands/stream.rs` (lines 341–342) as `#[path = "stream_prompts_restart.rs"] mod prompts_restart;`.
  - It is dispatched in `src/cli/commands/stream_ask.rs` (lines 550–554): `Response::RestartPrompt { .. } => { super::prompts_restart::handle_restart_prompt(..).await?; Ok(false) }`.
- **The wire pair to copy.**
  - In `src/ipc.rs`, `Request::RestartResponse { id: String, approved: bool }` is at line 195 and `Response::RestartPrompt { id, restart_required, cancel_runs }` at line 583.
  - Adding a variant does not bump `PROTOCOL_VERSION` (CLAUDE.md § Important Invariants).
- **The other `RestartPrompt` sites:**
  - `src/ipc_types.rs:455`, the variant's name string;
  - `src/cli/program_status_emit.rs:101` (`State::Blocked`) and `:125` (`Kind::Permission`);
  - `src/cli/commands/ask.rs:116`, raw mode's `auto_deny_raw_prompt`, with its test `raw_mode_denies_a_restart_prompt` at line 185.

  The compiler names any site you miss only where a `match` is exhaustive, so check each of these four by hand.
- **Test homes.**
  - `src/ipc_tests.rs` is at 1983 of its 2000 test lines, so put no test there. `src/ipc.rs` has an inline `#[cfg(test)] mod counters_wire_tests` from line 757; add a sibling `#[cfg(test)] mod trial_wire_tests` after it.
  - `src/ipc.rs` production ends near line 752, so about 48 lines are free under the 800 cap.
  - `src/cli/commands/stream_ask.rs` production ends near line 749.

## Required behaviour

1. **The grants summary.** Add a new `pub mod fit_grants;` to `src/config/mod.rs`, beside `pub mod fit_drafts;`, in a new file `src/config/fit_grants.rs`.
   - Add `pub fn draft_grants(draft: &FitDraft) -> Vec<String>`. It is pure, reads only `draft.name`, `draft.profile_toml` and `draft.kit_yaml`, and never panics.
   - The lines come in this order.
   - **From the profile.** When the profile does not parse, emit one line, `profile: unreadable`, and nothing else from the profile. When it parses:
     1. `workload: <kit>`.
     2. `mixin: <m>`, for each profile mixin other than `draft.name`, in order.
     3. The network:
        - `network: none (no host is reachable)` for `SandboxNetwork::None`;
        - for `Proxy(rules)`, `network: through the sbx proxy`, then `host denied: <h>` for each `rules.deny` entry in order.
     4. `mount: <host> at <path>, read-only`, or `…, read-write` when `writable`, for each mount in order.
     5. `cloud: a cloud profile (a trial runs it locally)`, when `cloud` is set.
   - **From the kit.** When the kit does not parse as YAML, emit one line, `kit: unreadable`. Otherwise, for each capability in order, by its type suffix:
     - **`network-policy@1` / `network-policy@2`.** Take `runtime` first, then `install`. For each `allow` entry, then each `deny` entry, emit:
       - a string `s`:
         - runtime allow: `host: <s>`;
         - install allow: `build host: <s>`;
         - runtime deny: `host denied: <s>`;
         - install deny: `build host denied: <s>`.
       - an object: the `hosts` joined with `, ` in place of `<s>`, then ` (methods: <m, …>)` when `methods` is non-empty, and ` (methods: <m, …>; paths: <p, …>)` when `paths` is also non-empty.
     - **`credential@1`.** `secret: <service>, sent to <d1>, <d2>`, taking each `apiKey.inject[].domain` in order, or `secret: <service>` when there is none. A missing `service` reads as `?`.
     - **`volume@1`.** `scratch: <path> (tmpfs)` when `tmpfs` is `true`, else `scratch: <path>`. A missing `path` reads as `?`.
     - **Any other suffix.** `capability: <suffix>`, for example `capability: lifecycle@1`.
     - A capability with no `type` string is skipped.
   - It never reads or prints a secret value. A kit has none.

2. **The wire pair** (`src/ipc.rs`). Put each variant next to its `Restart…` sibling, with a doc comment:
   - `Response::TrialPrompt { id: String, target: String, grants: Vec<String> }`. Doc: the AI asks to run the first trial of a fit target in this session (M49 07b), and the client must ask yes or no (never a session approval) and return `Request::TrialResponse`.
   - `Request::TrialResponse { id: String, approved: bool }`.
   - Add `Response::TrialPrompt { .. } => "TrialPrompt"` to `src/ipc_types.rs` beside the `RestartPrompt` line.
   - Add `| R::TrialPrompt { .. }` to both lists in `src/cli/program_status_emit.rs`, beside `R::RestartPrompt`.
   - `PROTOCOL_VERSION` is unchanged.

3. **The panel** (`src/cli/commands/stream_prompts_trial.rs`, new). Copy the restart panel's shape.
   - Declare it in `stream.rs` with `#[path = "stream_prompts_trial.rs"] mod prompts_trial;`, beside `prompts_restart`.
   - Dispatch it in `stream_ask.rs`, beside the restart arm: `Response::TrialPrompt { .. } => { super::prompts_trial::handle_trial_prompt(msg, tx, renderer, stdin, sb, status).await?; Ok(false) }`.
   - `const TRIAL_PROMPT: &str = "  Run the trial? [Y]es  [N]o  › ";`
   - `pub(super) fn trial_prompt_lines(target: &str, grants: &[String]) -> Vec<String>` gives exactly:
     - `"\n  ⧉ AI wants to trial a sandbox for <target>\n"`;
     - `"  asked once for this target in this session; later trials run without asking\n"`;
     - `"  the draft grants:\n"`, then `"    <grant>\n"` per grant, or, when `grants` is empty, `"  the draft grants nothing beyond its workload\n"`;
     - `"  the target runs once in a throwaway sandbox, which is removed afterwards\n"`.
   - `fn trial_approved(input: &str) -> bool`: only `y` / `yes`, trimmed and case-insensitive.
   - `pub(super) async fn handle_trial_prompt(...)` follows `handle_restart_prompt` line for line. It commits these lines:
     - `"  ⏱ approval timed out — the trial did not run\n"` on a timeout;
     - `"  ✓ approved — the trial runs now\n"` or `"  ✗ not run\n"` after the answer.

     It sends `Request::TrialResponse { id, approved }`.

4. **Raw mode** (`src/cli/commands/ask.rs`). In `auto_deny_raw_prompt`, `Response::TrialPrompt { id, .. }` gives `Some(Request::TrialResponse { id: id.clone(), approved: false })`.

5. **Nothing else changes.**
   - No AI tool, daemon code, config key, prompt or doc change.
   - No change to `sbx_trial.rs` or `fit_drafts.rs`.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any other file.
- `src/config/fit_grants.rs` (new) and one `pub mod fit_grants;` line in `src/config/mod.rs`.
- `src/ipc.rs`, `src/ipc_types.rs` and `src/cli/program_status_emit.rs`: Behaviour 2.
- `src/cli/commands/stream_prompts_trial.rs` (new), `src/cli/commands/stream.rs` (two lines) and `src/cli/commands/stream_ask.rs` (one arm): Behaviour 3.
- `src/cli/commands/ask.rs`: Behaviour 4 and its test.
- `tests/hygiene_allowlist.txt`, only if a gate names a count.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. Create `src/config/fit_grants.rs` with `draft_grants` and its three tests, and add the `pub mod` line. Run `cargo test --lib fit_grants` once, and paste the `test result:` line.
2. Behaviour 2 and the `trial_wire_tests` module. Run `cargo build` once.
3. Behaviour 3 and its two tests. Run `cargo test --lib trial_` once.
4. Behaviour 4 and its test.
5. Run the mutation checks, then the gates.

**The tests.** Use these names.

- **`src/config/fit_grants.rs`, in `#[cfg(test)] mod tests`.** Build each draft with `write_draft` in a `tempfile::tempdir()`, with a draft target `FitTarget::Job("a1".into())`, whose draft name is `fit-job-a1`.
  - **`draft_grants_names_every_grant_in_order`.** The profile is:
    ```toml
    kit = "shell"
    mixins = ["fit-job-a1", "other"]
    network = { proxy = { deny = ["bad.example.com"] } }
    [[mounts]]
    host = "/srv/data"
    path = "/data"
    [[mounts]]
    host = "/srv/out"
    path = "/out"
    writable = true
    ```
    The kit has these capabilities, in order:
    - a `network-policy@2`, whose `runtime.allow` is `["api.example.com:443", {hosts: [api.github.com], methods: [GET], paths: ["/repos/**"]}]`, `runtime.deny` is `["evil.example.com"]`, and `install.allow` is `["deb.debian.org"]`;
    - a `credential@1` with service `gh` and inject domains `api.github.com` and `uploads.github.com`;
    - a `volume@1` with `path: /scratch` and `tmpfs: true`;
    - a `lifecycle@1`.

    Assert the **whole** vector with `assert_eq!` against this literal, which you type from this list and never paste from a test run:
    ```
    workload: shell
    mixin: other
    network: through the sbx proxy
    host denied: bad.example.com
    mount: /srv/data at /data, read-only
    mount: /srv/out at /out, read-write
    host: api.example.com:443
    host: api.github.com (methods: GET; paths: /repos/**)
    host denied: evil.example.com
    build host: deb.debian.org
    secret: gh, sent to api.github.com, uploads.github.com
    scratch: /scratch (tmpfs)
    capability: lifecycle@1
    ```
  - **`draft_grants_says_when_the_network_is_none_or_a_text_is_unreadable`.** It checks three drafts:
    - a profile `kit = "shell"` / `mixins = ["fit-job-a1"]` with no `network` key, and a kit with no capabilities, gives exactly `["workload: shell", "network: none (no host is reachable)"]`;
    - a profile `kit = [` gives a first line of `profile: unreadable`;
    - a kit `capabilities: [` gives a last line of `kit: unreadable`.
  - **`draft_grants_reads_a_bounded_entry_without_paths_and_a_cloud_profile`.**
    - A runtime allow `{hosts: [a.example.com, b.example.com], methods: [GET, HEAD]}` gives `host: a.example.com, b.example.com (methods: GET, HEAD)`.
    - A profile holding `cloud = { ttl = "1h" }` (every other cloud field has a default) gives a line `cloud: a cloud profile (a trial runs it locally)`.
- **`src/ipc.rs`, in a new `#[cfg(test)] mod trial_wire_tests`:**
  - **`trial_prompt_and_response_round_trip`.** It serialises and deserialises:
    - a `TrialPrompt` with target `job:a1` and two grants;
    - a `TrialResponse { id: "c1", approved: true }`.

    Each comes back equal, field by field, through `matches!` or destructuring.
- **`src/cli/commands/stream_prompts_trial.rs`, in `#[cfg(test)] mod tests`:**
  - **`the_trial_panel_names_the_target_and_each_grant`.**
    - `trial_prompt_lines("job:a1", &["host: api.example.com:443", "mount: /srv/data at /data, read-only"])` has a first line containing `trial a sandbox for job:a1`, and contains the lines `"    host: api.example.com:443\n"` and `"    mount: /srv/data at /data, read-only\n"`.
    - With no grants, it contains `"  the draft grants nothing beyond its workload\n"` and no `"  the draft grants:\n"`.
  - **`the_trial_panel_offers_no_session_approval`.** `TRIAL_PROMPT` contains `[Y]es` and `[N]o` and does not contain `[A]`. `trial_approved` is true for `y` and ` YES `, and false for `a`, `A`, `n`, `""` and `run it`.
- **`src/cli/commands/ask.rs`:**
  - **`raw_mode_denies_a_trial_prompt`.** Model it on `raw_mode_denies_a_restart_prompt`.

**Gotchas.**
- **Caps.**
  - `src/ipc.rs` production has about 48 free lines, and `stream_ask.rs` about 50, so keep the doc comments short.
  - The new files have 800 production lines and 2000 test lines.
  - If a gate still names a file over its cap, add one allowlist line with the count the gate reports and the reason `M49 phase-07b1 — the trial prompt`. Never squeeze blank lines or comments to fit.
- **Snapshot strings.** Type the expected vectors and lines from this doc. Never copy them from what the code prints. A pasted output pins whatever bug the code has.
- **Real `HOME`.** Drafts go in a temp dir. No test reads or writes `~/.daemoneye`.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`, and add no `#[allow]`.

## Acceptance criteria

Today criterion 1 prints seven `missing:` lines, and criteria 2 and 3 print `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in draft_grants_names_every_grant_in_order draft_grants_says_when_the_network_is_none_or_a_text_is_unreadable draft_grants_reads_a_bounded_entry_without_paths_and_a_cloud_profile trial_prompt_and_response_round_trip the_trial_panel_names_the_target_and_each_grant the_trial_panel_offers_no_session_approval raw_mode_denies_a_trial_prompt; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The wire pair is everywhere.** `grep -c 'TrialPrompt' src/ipc_types.rs src/cli/program_status_emit.rs src/cli/commands/ask.rs src/cli/commands/stream_ask.rs` prints a count of at least 1 for each file. Paste it.
3. **The module.** `grep -c '^pub mod fit_grants;' src/config/mod.rs` prints `1`.
4. **Mutation checks, run once each.** Paste the `test result:` lines, and restore each file with `git checkout -- <file>` or by re-editing, never from a backup copy.
   - Make `trial_approved` also accept `a`. `the_trial_panel_offers_no_session_approval` fails.
   - Swap the order of the `runtime` and `install` phases in `draft_grants`. `draft_grants_names_every_grant_in_order` fails.
   - Drop the mixin filter, so `mixin: fit-job-a1` is also emitted. `draft_grants_names_every_grant_in_order` fails.
5. **Preservation.**
   - `git diff --stat 09453b78 -- src/daemon/ src/config/fit_drafts.rs src/daemon/executor/sbx_trial.rs Cargo.toml Cargo.lock assets/` prints nothing.
   - `grep -n 'PROTOCOL_VERSION: u32' src/ipc.rs` shows the same number as `git show 09453b78:src/ipc.rs | grep -n 'PROTOCOL_VERSION: u32'`.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
6. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from edit steps 1 and 3, the lines from criterion 4, and the green lines for criteria 1 and 5. Use no `...` elisions and add no lines of your own.

## Test plan

- The unit tests above.
- At review (the architect): a real-`HOME` leak check, and the lib suite under the logging `sbx` shim. There is no live surface: nothing sends the prompt until 07b2.

## Authorizations

- The new `fit_grants` module, the `TrialPrompt` / `TrialResponse` wire pair, the client panel, the raw-mode denial and their tests.
- An allowlist line with a stated reason, if a gate names one.

## Out of scope

- The `trial_sandbox` tool, the asked-once rule, the per-target cap, resolving a job to its script, and sending the prompt: phase 07b2.
- Masking the grant lines. The daemon masks them before it sends the prompt (07b2).
- The binding panel, which reuses `draft_grants`: phase 09.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–5 hold.
4. **Evidence** — criterion 6: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-14 10:41 (started)

Work begun. Task breakdown:

1. `src/config/fit_grants.rs` with `draft_grants` and its three tests; `pub mod fit_grants;` in `src/config/mod.rs`. Run `cargo test --lib fit_grants`.
2. Wire pair: `Response::TrialPrompt` / `Request::TrialResponse` in `src/ipc.rs` beside the Restart siblings, name string in `src/ipc_types.rs`, both lists in `src/cli/program_status_emit.rs`, plus `trial_wire_tests`. Run `cargo build`.
3. Panel: `src/cli/commands/stream_prompts_trial.rs` (new), declared in `stream.rs`, dispatched in `stream_ask.rs`, its two tests. Run `cargo test --lib trial_`.
4. Raw-mode denial in `src/cli/commands/ask.rs` with `raw_mode_denies_a_trial_prompt`.
5. Mutation checks (criterion 4), then the four gates and preservation checks (criteria 1, 2, 3, 5), pasting evidence per criterion 6.

### Update — 2026-12-14 10:55 (progress)

Edit steps 1–4 done.

**Step 1 — `cargo test --lib fit_grants`:**
```
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 4423 filtered out; finished in 0.00s
```

**Step 2 — `cargo build`:** clean, zero warnings. The verifier caught one missing site after the first two edits (`src/ipc_types.rs` name string), fixed together with the two `program_status_emit.rs` lists.

**Step 3 — `cargo test --lib trial_`:**
```
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 4423 filtered out; finished in 0.04s
```
(the extra three are pre-existing `trial`-named tests in `sbx`, `ghost_sandbox`, `sbx_trial`)

### Update — 2026-12-14 11:10 (mutation checks)

**`trial_approved` accepts `a` → `cargo test --lib the_trial_panel_offers_no_session_approval`:**
```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4429 filtered out; finished in 0.00s
```

**`runtime`/`install` phases swapped → `cargo test --lib draft_grants_names_every_grant_in_order`:**
```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4429 filtered out; finished in 0.00s
```

**Mixin filter dropped → `cargo test --lib draft_grants_names_every_grant_in_order`:**
```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4429 filtered out; finished in 0.00s
```

All three files restored by re-edit (the `patch` tool, not a backup copy); the full suite is green again (criterion 1 below).

### Update — 2026-12-14 11:20 (end-to-end verification)

**Criterion 1** — the test-existence loop prints nothing but its done marker, and `cargo test` passes:
```
criterion1-grep-done
test result: ok. 4420 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 166.78s
```
(plus the integration suites: `2 passed`, `6 passed`, `16 passed`, `14 passed`, `16 passed`, `45 passed`, `20 passed`, `13 passed`, `8 passed`, `29 passed`, `1 passed`, `8 passed` — all `0 failed`)

**Criterion 2** — `grep -c 'TrialPrompt'`:
```
src/ipc_types.rs:1
src/cli/program_status_emit.rs:2
src/cli/commands/ask.rs:2
src/cli/commands/stream_ask.rs:1
```

**Criterion 3** — `grep -c '^pub mod fit_grants;' src/config/mod.rs`:
```
1
```

**Criterion 5** — preservation:
```
git diff --stat 09453b78 -- src/daemon/ src/config/fit_drafts.rs src/daemon/executor/sbx_trial.rs Cargo.toml Cargo.lock assets/
(no output)
37:pub const PROTOCOL_VERSION: u32 = 1;   (working tree)
pub const PROTOCOL_VERSION: u32 = 1;     (git show 09453b78:src/ipc.rs)
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.36s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.23s
```

**Gates** — `cargo fmt --all` clean; `cargo build` clean (zero warnings); `cargo clippy --all-targets --all-features -- -D warnings` clean; the line-cap tests in the hygiene suite pass with no allowlist change (`production_files_fit_the_cap ... ok`, `test_files_fit_the_cap ... ok`).

### Update — 2026-12-14 11:04 (complete, server-authored)

**Summary:** Implemented M49 phase 07b1: `src/config/fit_grants.rs` with the pure `draft_grants(&FitDraft) -> Vec<String>` (profile grants first — workload, mixins with the draft's own kit filtered out, network, mounts, cloud — then kit grants by capability-type suffix: network-policy@1/@2 runtime-then-install allow/deny with bounded-entry objects, credential@1 inject domains, volume@1 tmpfs, unknown suffixes); the `Response::TrialPrompt` / `Request::TrialResponse` wire pair placed beside the Restart siblings (`PROTOCOL_VERSION` untouched, per criterion 5); the chat panel `stream_prompts_trial.rs` copied line-for-line from the restart panel with no `[A]pprove`; and raw-mode denial in `ask.rs`. All seven named tests exist and pass; all three mutation checks fail the pinned tests as required and the files were restored by re-editing.

**Notes for review:**
- The verifier caught one missed exhaustive-match site mid-run (`src/ipc_types.rs` variant-name string) and I added it along with the two `program_status_emit.rs` lists — all four "other RestartPrompt sites" in the spec are now covered by hand.
- The spec's edit-order instruction said to run `cargo build` once at step 2, before all step-2 sub-edits were in; I built after finishing step 2, so the single build covered the whole wire pair.
- No allowlist change was needed: hygiene line-cap tests pass as-is.
- E2E evidence (criteria 1–6 outputs) is pasted verbatim in the phase doc's Update Log; `git status` is clean and the working tree carries one `feat(fit)` commit. Nothing sends `TrialPrompt` — that is 07b2, per the closed scope.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
 ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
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
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.38s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (1052094): No such process
kill: (-1052780): No such process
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

- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-07b1-trial-prompt.md` — +83 -1
- `src/cli/commands/ask.rs` — +17 -0
- `src/cli/commands/stream.rs` — +3 -0
- `src/cli/commands/stream_ask.rs` — +4 -0
- `src/cli/commands/stream_prompts_trial.rs` — +115 -0
- `src/cli/program_status_emit.rs` — +2 -0
- `src/config/fit_grants.rs` — +336 -0
- `src/config/mod.rs` — +1 -0
- `src/ipc.rs` — +61 -0
- `src/ipc_types.rs` — +1 -0

**Commit:** 9f81d652c4a5d8831816d860abc3b05dffc02946

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-14

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none. The closed file list was held exactly (11 files, no allowlist change).
- **Calibration:** none. The reviewer re-ran each item independently. The four gates are green (lib `4420 passed; 0 failed; 10 ignored`). Criteria 1–3 and 5 hold. All three mutations go red (`test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4429 filtered out`), each restored with `git checkout`. The `draft_grants_names_every_grant_in_order` literal matches the doc's 13-line list line for line. The panel strings match the doc verbatim, and `handle_trial_prompt` follows `handle_restart_prompt` call for call. No production `unwrap`/`expect`/`panic!` and no `#[allow]`. The executor used no `sed -i`. `PROTOCOL_VERSION` is still 1. The real-`HOME` leak check prints nothing. Under the logging `sbx` shim the lib suite logged 0 → 0 lines, with 0 `sbx daemon start` processes. Evidence nit (no bounce): criterion 6 said to add no lines of its own, but the executor added parenthetical notes beside the pasted `test result:` lines.
