# M49 — Sandbox fitting

**Goal:** The agent fits a sandbox to one scheduled script or one runbook.

**How a fit works:**
1. The agent reads the target.
2. It drafts a **kit** that grants exactly what the target needs:
   - network hosts, through `network-policy@2`;
   - files, through the profile's `mounts` (sbx workspaces, read-only unless a trial shows a write);
   - secrets, through `credential@1`.
3. It runs a **trial** of the target in a throwaway sandbox built from the draft.
4. It reads the trial report: exit, output, blocked hosts, hook failures and missing tools.
5. It revises the draft and runs another trial, until the target runs.
6. It binds the result: the kit, a profile that names it, and the job's `sandbox` or the runbook's `profile:`. This happens through always-asked writes.

sbx enforces every grant; DaemonEye only drafts, trials and binds.

**Status:** closed 2026-12-15 as 2.21.0. Scoped 2026-12-13 against `26ae3b2d` (2.20.0).

**Release:** 2.21.0

**Depends on:** M48 (released as 2.20.0). M48 phases 05–06 added the per-job `sandbox` field, which a fitted profile binds to.

**Sources:**
- The PE (2026-12-12, in the M48 README § Notes): "the agent fits an sbx profile (and kit) to a scheduled job or a runbook".
- The PE (2026-12-13): "we need to use sbx policy/kits to grant/deny access to network, file and secrets".
- The kit-spec research (2026-12-13), kept in [`kit-spec-research.md`](kit-spec-research.md) with the spec's field names verbatim.

## Decisions (PE)

**From 2026-12-12:**
- **One profile per target.**
- **Exact hosts.**
- **Secrets by reference only.** A value never reaches the model or a draft.
- **A plain-language always-asked panel** for the binding.
- **Ghosts are refused** the fitting tools.
- **Scripts carry no profile.** The binding belongs to whoever runs the script: the job's `sandbox` field, or the runbook's `profile:` key.

**From 2026-12-13:**
- **Grants are sbx's.**
  - Network, file and secret access are granted and denied by sbx policy and kit capabilities.
  - The fitted artifact is a mixin kit per target, plus a thin profile that names it.
  - This replaces the 2026-12-12 rule that a target needing host files gets `host`. A file need is now a `host-mount@1` grant, unless the path is refused (see Mounts below).
- **#27 and #29 are in M49.** #28, #30, #31 and #32 are not.
- **Trials are asked once per target.**
  - The first trial of a target in a session asks, naming the target and the draft's grants.
  - Later trials of the same target in that session run without asking, and each one is reported.
- **Full runbook fitting.** A runbook trial runs a ghost under the draft and reports what it needed. Runbooks gain a `profile:` frontmatter key.
- **sbx v0.56 is phase 01.** It lands before anything is built on it.

**From 2026-12-13 (the open decisions):**
- **Mounts.**
  - Read-only by default; read-write only when a trial shows the target writing there.
  - Never mountable: `~/.daemoneye`, its secrets directory, `/`, `$HOME` itself, and sbx's own state. Such a target gets `host`, with the reason.
- **Mounts are sbx workspaces** (PE, 2026-12-13, after the phase 04 review measured that a `host-mount@1` `--mount` is always read-write).
  - Each profile mount is a positional workspace on the local create: `HOST:SANDBOX_PATH:ro`, or `HOST:SANDBOX_PATH` when the mount is writable. No kit declares it, and `--mount` / `host-mount@1` are not used.
  - sbx needs a read-write primary workspace first. It is an empty per-sandbox scratch directory, `~/.daemoneye/var/run/sbx-workspaces/<sandbox>/`, created only for a profile with mounts and removed at teardown and by the startup sweep. It is the sandbox's working directory.
  - Measured in `tests/fixtures/sbx/v0.56.0/README.md`.
- **Secrets: kit credentials plus a binding** (PE, 2026-12-13, revised after the v0.56 measurements).
  - A fitted kit grants a secret with `credential@1` (service, `phase: runtime`, `apiKey{name, proxyManaged: true, inject[{domain, header, format}]}`). The value is stored with `sbx secret set <service>`, by reference.
  - sbx injects nothing until a **binding** authorizes the service (`~/.config/sbx/credentials.yaml`). `apply_sandbox_fit` writes that binding behind its always-asked panel, so unattended runs work.
  - The earlier env-secret fallback is dropped. Local `set-custom` injection still fails on v0.56.0 (`tests/fixtures/sbx/v0.56.0/README.md`), and the profile's env secrets use that same mechanism.
  - The binding file's format, and whether injection then works locally, are measured at the phase 01 review with dummy values. Until then this is the plan, not a measured fact.
- **Binding.**
  - One always-asked tool, `apply_sandbox_fit`, writes the kit, the profile and the binding, all-or-nothing.
  - Its plain-language panel names every grant.
- **The runbook-trial ghost is sandbox only.**
  - Its commands run in the draft sandbox.
  - Refused and recorded as needs: `[hosts.*]` commands, MCP calls, broker-native tools, every approval-gated write, and nested spawns.
  - Turns are capped.
  - Trials are always local, never cloud; a cloud draft is trialled locally, with a note.
  - There is a per-target trial cap per session.

**From 2026-12-14:**
- **A trial only reports a missing binding.** sbx's `Note: no binding authorizes <service>` shows in the trial report's notes. The trial never writes `~/.config/sbx/credentials.yaml`: phase 09's `apply_sandbox_fit` writes the binding, together with the kit and the profile.
- **`profile: host` means an unsandboxed ghost.** A runbook whose frontmatter says `profile: host` runs its ghost on the host even when `[sandbox] enabled`, as a job's `sandbox = "host"` does. sbx on remote hosts is a future improvement. (Phase 10b.)
- **Fix the startup sweep race.** The startup sweep must not remove a sandbox, secret scope or scratch workspace that a run created after the sweep's snapshot. (Phase 10c.)
- **The isolation tests' sbx preflight probes may run under a temp HOME.**
- **Apply needs a passed trial of the unchanged draft in the same session.** This confirms phase 09b3 as built.
- **Secrets are global.** The user stores a fitted kit's secret with `sbx secret set <service>`, without `--sandbox`. doctor must not warn about a global secret that a fitted kit's binding names. (Phase 10d.)
- **Writable mounts stay workspaces.** Read-only and writable mounts are both sbx workspaces, as phase 04 built them. A `--mount` is never used. It cannot be read-only, and moving only the writable mounts to it would leave two mechanisms and a mount declared in two places.
- **A trial blocked only by an unbound credential can be applied.** It reports `fit: works once bound (<service>)`, and `apply_sandbox_fit` accepts it. The apply's panel says the credential is unproven until the first run after the apply, and that run proves it. A trial that exits 0 with an unbound credential gets the same verdict. (Phase 10e § 0, option A; built in phase 10e0.)

## Findings at scoping (2026-12-13)

From [`kit-spec-research.md`](kit-spec-research.md):

- **Kit rules and sbx policy combine.** A host is allowed if any rule allows it, and a deny from any source wins.
  - DaemonEye's `network = "none"` emits `--deny-network '**'`, which defeats every kit allow. So a fitted profile is `proxy` with no allow list of its own: the kit carries the allows.
  - `network-policy@2` can bound an allow by method and path (`{hosts, methods, paths}`). A bounded entry must name its hosts literally.
- **Mounts are split between the kit and the create command.** (Superseded by the workspace ruling above: a `--mount` cannot be read-only.)
  - `host-mount@1` names the sandbox path and `mode` only: "There is no host-path field."
  - The host side is `sbx create --mount HOST:SANDBOX_PATH`, so DaemonEye must carry the host path (in the profile) and pass `--mount` at create.
  - `volume@1` gives scratch space, optionally `tmpfs`.
  - On v0.56, a non-tmpfs `volume@1` survives `sbx rm`, so per-run sandboxes would leak volumes.
- **Credentials are proxy-injected.**
  - `credential@1` (`service`, `apiKey{name, proxyManaged, inject[]{domain, header, …}}`) injects the secret into requests to its domain. The domain must also be in the kit's runtime allow list.
  - An unattended run needs the credential binding approved ahead of time (`~/.config/sbx/credentials.yaml`).
  - Not confirmed: whether it resolves DaemonEye's sandbox-scoped `sbx secret set --sandbox` secrets.
  - Known problem: on v0.55, local custom-secret injection failed for DaemonEye while cloud worked (M45). It must be re-measured on v0.56.
- **Packages install offline.** Package installs belong in the kit's Dockerfile recipe, which builds with the builder's network and needs no rule in the descriptor.
- **Validate is not enough.** `sbx kit validate --json` reports `{reference, kind, valid, error?, warnings}` with dotted paths. It passes some kits that fail at create (an unbound required credential, `resources@1` on a mixin), so only a trial proves a draft.
- **What a trial can see.**
  - Blocked egress: `sbx policy log --json`, which gives the host, rule and count.
  - Hook failures: the create output, and `/var/log/sbx-kit-startup.log` in the VM.
  - The command's exit code and stderr.
  - There is **no** file-access audit, so a missing path shows up only as the command's own error.
- **Resource limits stay in the profile.** `resources@1` on a mixin is ignored by sbx, so the profile's `limits` stay the only lever.
- **Other v0.56 changes.**
  - `sbx kit add` is deprecated. DaemonEye does not use it.
  - A failing startup hook now fails the start with HTTP 422.
  - sandboxes set `SANDBOX_NAME`, `SANDBOX_ID`, `IS_SANDBOX` and `WORKSPACE_DIR` themselves.
- **pinky is mid-upgrade.** The client was upgraded to v0.56.0 by `apt-get dist-upgrade` on 2026-12-13, and the sbx daemon is still v0.55.0. Daemon-backed commands now ask for a daemon restart (`needs to restart; all running sandboxes will be stopped`). The PE restarts it; phase 01 starts there.

## Exit criteria

- **sbx v0.56.**
  - DaemonEye runs on sbx v0.56.0.
  - Fixtures are captured under `tests/fixtures/sbx/v0.56.0/`.
  - Both live contracts pass.
  - Per-run sandboxes leave no volumes.
- **#27.** A completed `wait: false` run on the host closes its dedicated shell, and a closed shell frees its cap slot at once.
- **#29.** A job refused because its sandbox is unavailable is recorded `not_started`.
- **A script fit, live.** The agent fits a sandbox to a script that needs one API host, one read-only host directory and one secret:
  - the first trial fails, and the report names the blocked host or missing path;
  - the revised draft runs;
  - the binding lands behind one always-asked panel;
  - the next scheduled run succeeds inside the fitted sandbox.
- **A runbook fit, live.**
  - A trial ghost runs under a draft.
  - Its report names the hosts it was blocked from, and any host/MCP needs it could not meet.
  - The fitted `profile:` is honoured by the runbook's next ghost run.
- **A refused fit.** A target that needs a refused path (see Mounts) is answered `host`, with the reason.
- **Gates.** All four gates pass, and `doc_truth` holds the new tools.

## Architecture references

- `docs/architecture.md`: the sandbox section, and § 2.7 (configuration).
- CLAUDE.md § "Sandbox (Docker Sandboxes / sbx)".
- The M45 sbx milestone: `docs/dev/milestones/M45-sbx/` (kits, profiles, secrets, cloud).
- `src/shell/sbx.rs` (`create_args`, `network_plan`), `src/shell/sbx_kit.rs` (validate), `src/daemon/executor/sbx_lifecycle.rs`, `ghost_sandbox.rs`, `sbx_secrets.rs`, `src/config/sandbox.rs`.

## Phases

| #  | Phase | Status |
|----|-------|--------|
| 01 | sbx-056 — the v0.56 upgrade: fixtures, parsers, volume teardown; measure the unconfirmed items (credential injection, install allows under a deny) | done |
| 02 | bg-shell-close — #27: close a host `wait: false` shell after its completion; the cap counts live shells only | done |
| 03 | sandbox-not-started — #29 | done |
| 04 | profile-mounts — a profile's host mounts passed as sbx workspaces (`HOST:PATH[:ro]`) after a scratch primary; the refused paths | done |
| 05 | runbook-profile — the `profile:` frontmatter key, its precedence over the agent's `sandbox`, the workspace check | done |
| 06 | fit-drafts ([phase-06-fit-drafts.md](phase-06-fit-drafts.md)) — the per-target draft store (kit dir + profile fragment) outside the config; validate | done |
| 07a | trial-engine ([phase-07a-trial-engine.md](phase-07a-trial-engine.md)) — a throwaway `de-fit-*` sandbox from a draft; stage, run, report, teardown | done |
| 07b1 | trial-prompt ([phase-07b1-trial-prompt.md](phase-07b1-trial-prompt.md)) — the draft's grants in plain words (`draft_grants`), the `TrialPrompt` wire pair and its yes/no panel | done        |
| 07b2 | trial-tool ([phase-07b2-trial-tool.md](phase-07b2-trial-tool.md)) — `trial_sandbox` (asked once per target; ghosts refused; a per-target cap) and its report | done |
| 08a | trial-ghost ([phase-08a-trial-ghost.md](phase-08a-trial-ghost.md)) — a registered ghost runs in the trial sandbox; calls outside it are refused and recorded as needs | done |
| 08b1 | runbook-engine ([phase-08b1-runbook-engine.md](phase-08b1-runbook-engine.md)) — `needs` in the trial report; `run_runbook_trial` runs a turn-capped trial ghost in the trial sandbox through the daemon's installed runner | done |
| 08b2 | runbook-tool ([phase-08b2-runbook-tool.md](phase-08b2-runbook-tool.md)) — `trial_sandbox` on a `runbook:<name>` target, through `run_runbook_trial` | done |
| 09a | apply-plan ([phase-09a-apply-plan.md](phase-09a-apply-plan.md)) — the pure plan: the kit, the profile edits, the target's binding, the merged sbx credential binding and the panel's lines | done |
| 09b1 | apply-prompt ([phase-09b1-apply-prompt.md](phase-09b1-apply-prompt.md)) — `ApplyFitPrompt` / `ApplyFitResponse` and the yes/no chat panel | done |
| 09b2 | apply-commit ([phase-09b2-apply-commit.md](phase-09b2-apply-commit.md)) — write the plan all-or-nothing: each write undone in reverse on the first failure | done |
| 09b3 | apply-tool ([phase-09b3-apply-tool.md](phase-09b3-apply-tool.md)) — `apply_sandbox_fit`: a passed trial required, the plan, the panel, the commit and the reload; its docs | done |
| 10a | fit-docs ([phase-10a-fit-docs.md](phase-10a-fit-docs.md)) — `sre.toml` fitting guidance, CLAUDE.md and README: mounts, fitting, the binding | done |
| 10b | runbook-host-profile ([phase-10b-runbook-host-profile.md](phase-10b-runbook-host-profile.md)) — a runbook's `profile: host` runs its ghost unsandboxed | done |
| 10c | startup-sweep-race ([phase-10c-startup-sweep-race.md](phase-10c-startup-sweep-race.md)) — no sandbox is made until the startup sweep has run | done |
| 10d | doctor-fitted-secrets ([phase-10d-doctor-fitted-secrets.md](phase-10d-doctor-fitted-secrets.md)) — doctor's secrets row accepts a global secret a fitted kit's binding names | done        |
| 10e0 | works-once-bound ([phase-10e0-works-once-bound.md](phase-10e0-works-once-bound.md)) — `fit: works once bound (<service>)`: a trial blocked only by an unbound credential can be applied; the first run proves it | done        |
| 10e | fit-live-close ([phase-10e-fit-live-close.md](phase-10e-fit-live-close.md)) — the architecture § 2.6 update (done, 96ff5509), the live script and runbook fits, the milestone close (PE gates) | done |

## Notes

- **DaemonEye as an MCP server** follows M49.

## Retrospective (2026-12-15)

**Exit criteria:**
- **sbx v0.56.**
  - DaemonEye runs on sbx v0.56.0, with fixtures in `tests/fixtures/sbx/v0.56.0/` (01).
  - **Both live contracts pass:**
    - local and cloud at the 01 review (cloud 168 s, with the PE's go-ahead);
    - again at the close (10e § 3): local `1 passed` in 19 s; cloud `1 passed` in 174 s, with the PE's go-ahead, leaving no cloud sandbox or secret.
  - **No leaked volumes:**
    - DaemonEye creates none itself;
    - the draft check refuses a `volume@1` without `tmpfs: true`, which would survive `sbx rm` (06, rule K3);
    - `sbx volume ls` reads `[]` after every 04 and 10e live run.
- **#27.**
  - A host `wait: false` shell closes once its outcome is known.
  - An exited shell frees its cap slot (02).
- **#29.** A script job whose sandbox cannot be had is recorded `not_started` (03).
- **A script fit, live** (10e § 2.1, `job:f25437de-…`).
  - Trial 2 named `blocked hosts: httpbin.org:443`, and trial 1 the missing file once F3 was fixed.
  - The revised draft reached `fit: works once bound (livefit)`.
  - One always-asked panel wrote the kit, the profile, the job's `sandbox` and the binding (`bindings: 1`, no value).
  - The next scheduled run succeeded in the fitted sandbox with the secret injected (`livefit ok for pinky`).
- **A runbook fit, live** (10e § 2.2, `runbook:livefit-probe`).
  - The trial ghost ran under the draft. Its report named the need it could not meet: a `read_file` on the daemon host.
  - After the runbook was changed, `fit: works`, and the apply set `profile:`.
  - The next ghost run used the fitted sandbox: `sandbox_egress` allowed `httpbin.org:443`, which the global policy denies.
- **A refused fit** (10e § 2.3).
  - The agent answered `host`, with the reason that the daemon's own state is never mounted.
  - A draft mounting inside `~/.daemoneye` was refused at the draft check, with no panel and no sandbox.
- **Gates.**
  - fmt, clippy and `cargo test` pass (lib 4501), with hygiene, layering and doc_truth.
  - doc_truth holds `trial_sandbox` and `apply_sandbox_fit`: 62 tools, 33 core + 29 deferred.

**What shipped:**
- **The `fit` group.**
  - `trial_sandbox` drafts a kit and a profile, checks them, and runs one throwaway `de-fit-*` trial for a script job or a runbook. A runbook's ghost runs sandbox only, with its other needs refused and reported.
  - The verdicts are `fit: works`, `fit: works once bound (<service>)` and `fit: not yet`.
  - `apply_sandbox_fit` binds a passed draft: the kit, the profile, the job's `sandbox` or the runbook's `profile:`, and the sbx credential binding, all-or-nothing behind one always-asked panel.
- **Profile mounts** as sbx workspaces after a scratch primary, with the refused paths.
- **The runbook `profile:` key**, which wins over the agent's `sandbox`; `profile: host` runs the ghost unsandboxed.
- **The startup gate:** no sandbox, secret scope, workspace or trial is made before the startup sweep has run.
- **doctor's secrets row** reports a global secret a fitted binding names as fitted.
- **Fixes:** #27, #29, and the seven live findings F1–F7. F5 and F6 are #33 and #34.
- **Architecture § 2.6** (fitting, mounts, `profile: host`, the gate, works once bound) and the roadmap.
- No new dependencies.

**Phases (22):**
- **The executor ran 21 of them:** 22 runs, 4,046 turns, 18.7 hours of wall clock.
- **Approved first try:** 01, 07b1, 08b2, 09b1, 10b, 10c, 10d and 10e0. 02 was too, after one resume of a hard_fail.
- **Bounced (8 phases, 15 bug reports):**
  - 04 was approved after a re-dispatch.
  - The architect took over the bounces of 05, 06, 07a, 08b1, 09a, 09b2 and 09b3.
- **Executor hard_fail, finished by the architect:**
  - 03, at 606 turns, looping with correct code on disk;
  - 07b2, at 312 turns, reading a hanging test as slow;
  - 08a.
- **Architect work:** 10a (docs; GLM stalls on docs phases) and 10e (the live close, with the PE).
- **The `/rexymcp:auto` loop** ran 10b–10d and 10e0 without an assist.

**Lessons:**
- **A real model finds what unit tests can't.**
  - F1, F2 and F3 showed only when GLM used the fit tools live:
    - a refusal that dropped sbx's reason;
    - no example of a v3 kit, so the model guessed a `metadata:` block;
    - dash's wording of a missing file.
  - Each one sent GLM into retries, and three refusals in a row degraded it into repetition loops.
  - A tool whose argument follows an outside format should carry one example that the format's own validator accepts. Proposed as a fold below.
- **Walk the live exit criterion against the design at scoping.**
  - "the next scheduled run succeeds" with a secret could never be proved by a trial: sbx injects nothing until a binding exists, and a trial never writes one.
  - That surfaced only when 10e was drafted, and cost a phase (10e0) and a PE decision.
- **The sbx contract stays measured.**
  - v0.56 changed the credential model, and the workspace ruling replaced `--mount` after the 04 review measured it read-write.
  - Both came from captured fixtures and live probes, not the docs.
  - Under a temp `HOME`, `sbx rm`/`stop` started a per-HOME daemon. A scheduled-job test leaked 52 of them (fixed 76a95f08), and since then every review runs the sbx shim check.
- **Startup races need a reviewer who thinks about time.** The sweep race (10c) was found at a review, not by a test. Its review then found the panic path that left the gate shut, fixed in 85650e2c.
- **The known GLM failure modes recurred:**
  - 03 looped with correct code on disk;
  - 07b2 read a hanging test as slow;
  - 03 also spent about 300 turns squeezing blank lines to stay under the line cap.
  - The remedies already exist (stall thresholds, cap headroom in specs); they were not always applied at drafting.
- **Review failure classes.** Reviewers invented failure classes. They now use the canonical list only, and the gap is filed with rexyMCP (#22).

**Fold (PE sign-off 2026-12-15):** WORKFLOW.md § "Acceptance criteria", pre-dispatch rule 10. A phase that adds or changes an AI tool whose argument follows an outside format (an sbx kit, a config fragment, a file format) puts one complete example in that argument's description. The example must be one the format's own validator accepts (for a kit, `sbx kit validate`), checked when the phase is drafted.

**Follow-ups (filed 2026-12-15 on the PE's decision; not in M49):** #35 is the 10c keepalive, alone. #36 holds the 10c, 10d, 10b and 10e0 nits together.
- **10c:**
  - the up-to-120 s startup-gate wait sends no keepalive, so a chat client can give up before the refusal arrives;
  - nit: the trial arm waits before its cheap refusals.
- **10d:** the binding parser's "does not understand … so it was left alone" message exists twice, and "left alone" reads oddly in `doctor`.
- **10b nits:**
  - `dispatch_skills.rs` calls `ghost_config_for` twice;
  - a test carries an unused `[hosts.db01]`;
  - one `sre.toml` line runs past the wrap width.
- **10e0 nits:**
  - the apply's refusal text names only `fit: works`;
  - `fit_works()`'s doc comment reads as if a works-once-bound draft is not applied.
- **GLM-5.3 mangles UUIDs when it copies them.** That is model behaviour, not a DaemonEye bug, so it is noted, not filed.

**Issues:** the closing comments for #27, #29, #33 and #34 are drafted in `issue-close-comments.md` and held until 2.21.0 is pushed.
