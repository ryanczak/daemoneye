# M49 — Sandbox fitting

**Goal:** The agent fits a sandbox to one scheduled script or one runbook.

**How a fit works:**
1. The agent reads the target.
2. It drafts a **kit** that grants exactly what the target needs:
   - network hosts, through `network-policy@2`;
   - files, through `host-mount@1` / `volume@1`;
   - secrets, through `credential@1`.
3. It runs a **trial** of the target in a throwaway sandbox built from the draft.
4. It reads the trial report: exit, output, blocked hosts, hook failures and missing tools.
5. It revises the draft and runs another trial, until the target runs.
6. It binds the result: the kit, a profile that names it, and the job's `sandbox` or the runbook's `profile:`. This happens through always-asked writes.

sbx enforces every grant; DaemonEye only drafts, trials and binds.

**Status:** planning. Scoped 2026-12-13 against `26ae3b2d` (2.20.0).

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
  - This replaces the 2026-12-12 rule that a target needing host files gets `host`. A file need is now a `host-mount@1` grant, unless the path is refused (see Open decisions).
- **#27 and #29 are in M49.** #28, #30, #31 and #32 are not.
- **Trials are asked once per target.**
  - The first trial of a target in a session asks, naming the target and the draft's grants.
  - Later trials of the same target in that session run without asking, and each one is reported.
- **Full runbook fitting.** A runbook trial runs a ghost under the draft and reports what it needed. Runbooks gain a `profile:` frontmatter key.
- **sbx v0.56 is phase 01.** It lands before anything is built on it.

## Findings at scoping (2026-12-13)

From [`kit-spec-research.md`](kit-spec-research.md):

- **Kit rules and sbx policy combine.** A host is allowed if any rule allows it, and a deny from any source wins.
  - DaemonEye's `network = "none"` emits `--deny-network '**'`, which defeats every kit allow. So a fitted profile is `proxy` with no allow list of its own: the kit carries the allows.
  - `network-policy@2` can bound an allow by method and path (`{hosts, methods, paths}`). A bounded entry must name its hosts literally.
- **Mounts are split between the kit and the create command.**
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

## Open decisions (for the PE)

1. **Which paths can a fit mount, and how?** Recommended:
   - Read-only by default; read-write only when a trial shows the target writing there.
   - Never mountable: `~/.daemoneye`, its secrets directory, `/`, the home directory itself, and sbx's own state. The target then gets `host`, with the reason.
2. **What if credential injection still fails locally on v0.56?** Options:
   - fit secrets only for cloud profiles;
   - fall back to the profile's existing env-var secrets (`[[sandbox.profile.<name>.secrets]]`);
   - wait for sbx to fix it.
3. **How does the binding land?** Options:
   - One composite always-asked tool, `apply_sandbox_fit`. It writes the kit, the profile and the binding, with one plain-language panel, all-or-nothing. *(Recommended.)*
   - The model sequences the existing `write_kit`, `set_config` and `update_schedule` / `write_runbook`, with three panels.
4. **What can a runbook-trial ghost do?** Recommended:
   - Commands run in the draft sandbox.
   - Refused and recorded as a need, never run: `[hosts.*]` commands, MCP calls, broker-native tools, approval-gated writes (scripts, runbooks, memory, schedules, config, kits) and nested spawns.
   - Turns are capped at the smaller of the runbook's `max_ghost_turns` and a trial cap.
5. **Where do trials run, and how many?** Recommended:
   - Always local, never cloud; a cloud draft is trialled locally, with a note.
   - A per-target trial cap per session.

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
- **A refused fit.** A target that needs a refused path (Open decision 1) is answered `host`, with the reason.
- **Gates.** All four gates pass, and `doc_truth` holds the new tools.

## Architecture references

- `docs/architecture.md`: the sandbox section, and § 2.7 (configuration).
- CLAUDE.md § "Sandbox (Docker Sandboxes / sbx)".
- The M45 sbx milestone: `docs/dev/milestones/M45-sbx/` (kits, profiles, secrets, cloud).
- `src/shell/sbx.rs` (`create_args`, `network_plan`), `src/shell/sbx_kit.rs` (validate), `src/daemon/executor/sbx_lifecycle.rs`, `ghost_sandbox.rs`, `sbx_secrets.rs`, `src/config/sandbox.rs`.

## Phases (proposed; final after the open decisions)

| #  | Phase | Status |
|----|-------|--------|
| 01 | sbx-056 — the v0.56 upgrade: fixtures, parsers, volume teardown; measure the unconfirmed items (credential injection, install allows under a deny) | todo |
| 02 | bg-shell-close — #27: close a host `wait: false` shell after its completion; the cap counts live shells only | todo |
| 03 | sandbox-not-started — #29 | todo |
| 04 | profile-mounts — a profile's host mounts passed as `--mount` at create; the refused paths | todo |
| 05 | runbook-profile — the `profile:` frontmatter key, its precedence over the agent's `sandbox`, the workspace check | todo |
| 06 | fit-drafts — the per-target draft store (kit dir + profile fragment) outside the config; validate | todo |
| 07a | trial-engine — a throwaway `de-fit-*` sandbox from a draft; stage, run, report, teardown | todo |
| 07b | trial-tool — `trial_sandbox` (asked once per target; ghosts refused) and its report | todo |
| 08 | runbook-trial — the trial ghost under a draft, with its refused tools recorded as needs | todo |
| 09 | apply-fit — the binding (per Open decision 3) | todo |
| 10 | fit-docs-live-close — `sre.toml` fitting guidance, CLAUDE.md, README, architecture; the live fits | todo |

## Notes

- **DaemonEye as an MCP server** follows M49.
