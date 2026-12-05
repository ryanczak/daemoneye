# M45 — sbx support

**Goal:** `[sandbox] enabled = true` works again with the sbx CLI that
ships today. Sandboxes are defined by sbx kits (spec v3), and the AI can
author those kits. Each sandbox gets only the secrets it declares. Ghost
runs and scheduled jobs can run in Docker cloud sandboxes.

**Status:** done. Scoped 2026-12-03 against `22399359` (2.16.0); the
PE started it on 2026-12-03 with `/rexymcp:auto 25`; closed 2026-12-04 as
2.17.0 (PE sign-off 2026-12-04).

**Release:** 2.17.0

**Depends on:** M44 (released as 2.16.0).

**Sources:** the PE's goal (2026-12-03): "sbx support in daemoneye is
broken … fix sbx support … support the kits v3 spec for defining
sandboxes, sbx secrets management, sbx --cloud and other sbx features
too", starting with issue #21. The kit grammar is
`docker/sandbox-kit-spec` `docs/spec/SPEC-v3.md`. The CLI facts come from
docs.docker.com/ai/sandboxes and from live runs of sbx v0.54.1 on pinky
(2026-12-03).

## What is broken (live-verified on sbx v0.54.1, 2026-12-03)

The fixture tests passed for all five defects, because each one fed a
hand-written string instead of real sbx output. The real output is now in
[`tests/fixtures/sbx/v0.54.1/`](../../../../tests/fixtures/sbx/v0.54.1/README.md).

| # | Where | Expected | sbx prints | Effect |
|---|---|---|---|---|
| 1 | `classify_daemon` (#21) | exactly `Status: running` | `  Status:  ● running` | preflight always fails, and every sandboxed path refuses. With sandboxes on, **every scheduled script job exits 1**. |
| 2 | `create_args` | `create … -q …` | `Error: unknown shorthand flag: 'q' in -q` | every sandbox create fails. Today #1 hides it, because preflight fails first. |
| 3 | `parse_ls_json` | `{"sandboxes":[…]}` | a bare array `[…]` | `None`: the startup sweep and `sandbox status` see no sandboxes. |
| 4 | `parse_policy_log` | `allowed_hosts` / `blocked_hosts`, `vm_name`, `count_since` | `allowed` / `blocked`, `sandbox_id`, `count` | the egress audit is always empty, and nothing says so. |
| 5 | `classify_preflight` | `Not authenticated to Docker` on stderr | `error: not signed in to Docker` — and only from verbs that need auth; `version` and `daemon status` succeed signed out | preflight passes while signed out, then every create fails with the raw sbx error. |

The rest of the path works on v0.54.1: `exec -u root` prep, `cp`, a
staged script, a real exit code (`exec … sh -c 'exit 7'` gives 7),
`--deny-network '**'` (curl gets 403), `policy allow network --sandbox`,
`exec -it -e DE_SHELL=…` and `rm -f`. Also observed:
- sbx says "shell — now ships as a kit" (`docker.io/sbx/shell:latest`);
- `sbx daemon status` exits 0 when the daemon is stopped;
- `sbx ls` starts a stopped daemon.

## Decisions (PE, 2026-12-03)

1. **Numbering.** This is M45, released as 2.17.0. Knowledge moves to
   M46, and DaemonEye as an MCP server follows it.
2. **The sbx contract is measured, never assumed.**
   - Every parser reads real captured output, kept per sbx version under
     `tests/fixtures/sbx/<version>/`.
   - A live contract test (`#[ignore]`, opt-in by an env var) runs every
     argv builder against the installed sbx. It runs at every phase
     review that touches sbx and at the milestone close.
   - The daemon probe reads `sbx daemon status --json`, so DaemonEye no
     longer parses the decorated text line. Output DaemonEye cannot read
     is its own reason, never "daemon not running" (#21's second ask).
3. **Kits are config references *and* AI artifacts.**
   - A sandbox profile names a workload kit (default: `shell`), mixin
     kits and kit args. Each kit is a local directory, a git URL or an
     OCI reference.
   - DaemonEye seeds one v3 mixin, `daemoneye`, under
     `~/.daemoneye/kits/`.
   - Kits become a knowledge artifact like runbooks:
     - the write side is core and approval-gated with a diff
       (`write_kit`, `delete_kit`);
     - the read side is the deferred group `kits` (`read_kit`,
       `list_kits`);
     - a write is checked with `sbx kit validate --offline`;
     - `doctor` validates every kit a profile names.
   - v3 only: sbx refuses to mix v3 kits with v1/v2 kits.
4. **Secrets are declared per sandbox.**
   - A profile declares the secrets its sandboxes need: a service secret
     (`github`, `anthropic`, …) or a custom secret (host, header, env,
     placeholder).
   - The value comes from an env var, a command or a `--ref`
     (1Password, AWS). A value never appears in an argv or a log: it
     goes in on stdin, or sbx resolves the command or ref itself.
   - DaemonEye scopes each secret with `--sandbox <name>` and removes it
     at teardown.
   - `sandbox status` lists secret names and scopes, never values.
   - `doctor` warns about global service secrets, because every sandbox,
     ghosts included, inherits them through the proxy.
5. **Cloud covers ghost runs and scheduled jobs. The PE has a
   subscription, so it is live-checked at the close.**
   - A profile chooses `location = "cloud"`.
   - Every cloud create carries `--ttl` and `--on-timeout delete`, so a
     daemon that dies cannot leave a sandbox billing.
   - Cloud egress rules go on `create` (`--allow-network` /
     `--deny-network`): cloud refuses per-sandbox policy edits after
     create.
   - Cloud secrets are set before create.
   - The sweep lists `sbx --cloud ls` as well as `sbx ls`.
   - Chat `wait: false` stays local.

**Exit criteria:**
- With sbx v0.55.0 running and `[sandbox] enabled = true`:
  - `daemoneye doctor` reports `OK sandbox`;
  - `daemoneye sandbox status` lists the daemon's sandboxes;
  - a scheduled script job runs in its sandbox and exits 0.
  - Issue #21 is closed with the commit.
- A stopped sbx daemon, and output DaemonEye cannot read, give two
  different reasons. With sandboxes on, a failed preflight at daemon
  startup logs a warning.
- `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`
  passes on pinky. It covers preflight, create, prep, cp, exec exit code,
  policy deny, egress log, ls and rm.
- A profile naming a workload kit and a mixin creates its sandbox from
  them. The seeded `daemoneye` mixin passes `sbx kit validate` (online:
  `--offline` refuses v3 source kits — they need the builder; measured,
  see the Notes). In chat, the AI writes a kit with `write_kit`
  (approval, diff, validation) and a ghost run uses it.
- A profile secret reaches its sandbox through the proxy (live: a request
  to the service carries it; `env` inside the VM does not show it). It is
  gone after teardown.
  *Met in cloud. Not met locally, because of sbx itself: on v0.55.0 a
  local sandbox's service gets the placeholder, whatever the secret's
  scope, the rule type or the keyring (see the fixture notes). The PE accepted it as
  a documented limit on 2026-12-04; see the Retrospective.*
- Live: a scheduled job and a ghost run on a `location = "cloud"`
  profile both complete. After the run, `sbx --cloud ls` shows no
  DaemonEye sandbox.
- `cargo test`, `tests/hygiene.rs`, `tests/layering.rs` and
  `tests/doc_truth.rs` pass. `2.17.0` is released per `REXYMCP.md`
  § Versioning.

## Architecture references

- `docs/architecture.md` § 5 "Agent sandbox (M26)" and the "Sandbox" section
  of `CLAUDE.md`. The milestone revises both at its docs phase; the PE
  approves the architecture text.
- [`M26-sbx-isolation/README.md`](../M26-sbx-isolation/README.md): the
  original sbx measurements (v0.46.0). Several of them no longer hold.
- `docker/sandbox-kit-spec` `docs/spec/SPEC-v3.md` (a copy for drafting is
  in the architect's scratchpad). The phase docs quote the parts they
  need.

## Phases

| #  | Phase | Ledger | Status |
|----|-------|--------|--------|
| 01a | [sbx-preflight](phase-01a-sbx-preflight.md) — the daemon probe reads `sbx daemon status --json`; an unreadable probe gets its own reason; preflight fixtures come from the captured v0.54.1 output; a startup preflight warning | #21 | done                    |
| 01b | [sbx-cli-drift](phase-01b-sbx-cli-drift.md) — `create` without `-q`; `ls --json` reads a bare array; the policy log's renamed fields; preflight gains an auth probe (`ls --json`) and reads the signed-out marker; `ensure_sandbox` runs end to end on the captured outputs | [bug-01b-1](bugs/bug-01b-1.md) | done |
| 01c | [sbx-live-contract](phase-01c-sbx-live-contract.md) — `tests/sbx_live.rs`, `#[ignore]` + `DAEMONEYE_SBX_LIVE`: every argv builder against the installed sbx | [bug-01c-1](bugs/bug-01c-1.md) | done |
| 02a | [kit-profiles](phase-02a-kit-profiles.md) — `[sandbox.profile.<name>]` `kit` / `mixins` / `kit_args`; `create` builds from them; the seeded `daemoneye` mixin (its install hook replaces the root `exec` prep); create's 600 s bound | — | done (escalated) |
| 02b | [kit-validation](phase-02b-kit-validation.md) — `sbx kit validate --json` (online: `--offline` refuses v3 source kits) read into `Valid` / `Invalid` / `Unchecked`; doctor's `kits` row validates each local kit a profile names, with its args; live-checked | — | done (escalated) |
| 02c | [kit-store](phase-02c-kit-store.md) — `config/kits.rs` lists and reads `~/.daemoneye/kits/`; `read_kit` / `list_kits` (deferred group `kits`) | [bug-02c-1](bugs/bug-02c-1.md) | done (escalated) |
| 02d | [kit-writes](phase-02d-kit-writes.md) — `write_kit` / `delete_kit` (core, approval-gated through `EditFilePrompt` with `always_asked`, validated by sbx before the prompt; a required-arg kit is accepted with a note); `daemoneye` is daemon-owned and refused | — | done (escalated) |
| 03a | [secret-profiles](phase-03a-secret-profiles.md) — `[[sandbox.profile.<name>.secrets]]` (service / custom; `from_env` / `command` / `ref`), set with `--sandbox <name>` before create (a `from_env` value on stdin, never in argv); a failed set or create removes the scope's secrets and refuses | — | done (escalated) |
| 03b | [secret-status](phase-03b-secret-status.md) — `sandbox status` lists secret names and scopes; doctor warns about global secrets and unset `from_env` vars; the sweep removes orphaned `de-*` secret scopes; live contract checks | — | done (escalated) |
| 04a | [cloud-argv](phase-04a-cloud-argv.md) — `location = "cloud"` / `ttl` / `cloud_size` profile keys and `CloudPlan`; `de-cloud-` names; `--cloud` first on every sandbox-naming argv; cloud create with `--ttl … --on-timeout delete`, a billable shape and create-time allow; the cloud secret listing and removal by name | — | done (architect fix) |
| 04b | [cloud-run](phase-04b-cloud-run.md) — `ensure_sandbox` names a cloud profile's ghost `de-cloud-*` (chat refused), cloud preflight with no local daemon, no post-create allow in cloud; teardown removes cloud secrets; one name per run for teardown and egress; chmod after a cloud `cp`; egress filtered by the `sbx_…` id; the dash-safe signal script (pause never reached the foreground job); `[sandbox] script_profile` | — | done (escalated) |
| 04c | [cloud-sweep](phase-04c-cloud-sweep.md) — a ledger of the cloud sandboxes this daemon minted (cloud names are account-wide, so other machines' daemons mint them too); the startup sweep removes ledger sandboxes no shell owns and the secrets of ttl-deleted ones, never a foreign `de-cloud-*`; `sandbox status` shows the ledger's cloud sandboxes, their secrets and a `cloud` line | — | done (escalated) |
| 04d | [cloud-live](phase-04d-cloud-live.md) — the live cloud contract (`DAEMONEYE_SBX_CLOUD_LIVE`): a real cloud ghost sandbox through `ensure_sandbox` (secret, kits), staging, a run, egress, teardown, the sweep; nothing left billing | — | done (architect fix) |
| 05 | [sbx-extras](phase-05-sbx-extras.md) — `--static-mcp none` on every local daemon sandbox (no dynamic MCP load; measured `mcp_mode` dynamic → static); a doctor `sbx diagnose` row (never FAIL). Deferred: templates (multi-GB cloud snapshots); retiring the docker-era `[sandbox]` keys (changes config loading: the PE's call) | — | done (architect touch-ups) |
| 05b | [retire-docker-keys](phase-05b-retire-docker-keys.md) — the docker-era `[sandbox]` keys (`runtime`, `image`, `proxy_image`, `workdir`, `run_as`, `docker_host`, `limits.pids`, `limits.scratch`, `ghost_defaults`) leave `SandboxConfig`; a config holding one refuses to load, naming each (the 2.10.0 `RemovedKeysError` precedent; PE decision 2026-12-04) | — | done (architect touch-up) |
| 06 | [sbx-docs-live](phase-06-sbx-docs-live.md) — sre.toml, README, CLAUDE.md, architecture.md (PE-approved text); the live close on pinky (local and cloud) | — | done (architect live close) |

Phases are drafted one at a time. 02b, 03 and 04 are likely to split.

## Notes

- **Probe choice.** #21 proposed matching tokens of the text line. JSON
  was chosen over that because `sbx daemon status --json` exists on
  v0.54.1, and its `status` field is a plain word (`running` /
  `stopped`). The commenter's negative cases still apply to that field:
  only `running` passes.
- **sbx v0.55.0 (PE upgrade, 2026-12-03).** Fixtures are in
  `tests/fixtures/sbx/v0.55.0/`. Every parsed shape is unchanged from
  v0.54.1. What did change:
  - the version line gains ` (build <n>)`;
  - `sbx daemon start` runs in the foreground and never returns, so
    DaemonEye's hint must say `--detach` (01c);
  - `sbx rm` refuses a running sandbox without `-f` (DaemonEye passes
    `-f`);
  - `sbx exec --no-progress` exists, but not with `--cloud`;
  - custom secrets go only into explicitly bound headers, must be at
    least 8 characters, and host credentials are only injected over
    HTTPS (03).
- **Cloud policy moved to Docker governance in v0.55.0.**
  - The migration left the account default at `allow-all`. The PE
    restored `deny-all` on 2026-12-03 (`sbx --cloud policy init deny-all`).
  - That governance policy also applies to local sandboxes.
  - Measured afterwards: a local per-sandbox allow still opens a host
    (403 → 200).
  - The local policy also carries a `local-policy` set of **194 allow
    rules**, the "balanced" list. So a `network = "proxy"` profile with
    no allow list still reaches those hosts. 02a must decide whether kit
    network rules narrow that.
- **Live harness gotcha.** A long throwaway HOME pushes sbx's socket
  path past the 108-byte unix-socket limit. sbx then quietly uses an
  empty daemon under `$HOME/.sbx`, which reports stopped while the real
  one runs. Keep harness HOMEs short.
- **Sandbox create has a 10 s bound (found at the 01c review).**
  `ensure_ghost_sandbox` and `ensure_chat_sandbox` create sandboxes
  through `real_runner`, which gives up after 10 s, but a cold kit pull
  or a v3 kit build takes minutes. 02a gives create its own bound.
- **v3 source kits need the builder.** `sbx kit validate --offline`
  refuses a v3 kit given as source ("no kit builder configured"). Source
  kits are built in a shared builder sandbox, `sbx-kit-builder`, which
  needs the sbx daemon. So Decision 3's "validate with `--offline`" does
  not work for v3 source kits; 02a/02b measure the online validate and
  use what works. The sweep must never touch `sbx-kit-builder`; it only
  takes `de-*` names.
- **To research when each phase is drafted:**
  - 02a: whether the `shell` kit is v3. If it is not, a v3 mixin cannot
    compose onto it.
  - 03: whether `sbx rm` removes sandbox-scoped secrets, and whether a
    sandbox can opt out of global ones.
- **Cloud, measured live 2026-12-03** (sbx v0.54.1; the fixtures are
  `tests/fixtures/sbx/v0.54.1/cloud-*`). These are the facts phase 04
  builds on.
  - **Fast and cheap to probe.** `create` took 6 s, and stdout is just
    the `sbx_…` id.
  - **Names.** `ls --json` is a bare array, like local; cloud rows add
    `id`, `image` and `expires_at`. The policy log's `sandbox_id` is the
    `sbx_…` id, not the name, so the egress filter must match the id for
    cloud sandboxes.
  - **`exec`.** Exit codes pass through (`exit 7` gives 7), and `-e` and
    `-w` work.
  - **No root exec.** `-u root` is refused (exit 125, fixture), so the
    root prep step (`stage_prep_args`) cannot run in cloud. Two ways
    round it, both verified:
    - the `agent` user has passwordless `sudo`;
    - `cp` creates missing parent directories (`/de/scripts`).
  - **`cp` drops modes.** A staged script arrives `0644` and fails with
    126, so staging must `chmod +x` it, or run it as `sh <path>`.
  - **No real terminal in `exec -it`.** It runs an interactive bash with
    job control, and the exit code passes through. But `tty` prints
    `not a tty` and `stty size` gives `0 0`. So in a cloud shell:
    - full-screen programs (TUIs) and terminal resizes will not work;
    - the in-VM signal script, which keys on session leader and
      `tpgid`, needs re-checking.

    The `shell` kit also prints a large banner when an interactive
    session starts.
  - **Network.** `--deny-network '**'` fails DNS lookups (curl exit 6)
    rather than returning 403.
  - **Policy edits after create work**, contrary to the docs.
    `sbx --cloud policy allow network --sandbox <name> <host>` succeeded,
    and the account-level policy stayed unchanged
    (`Default: deny-all`, no rules).
  - **`shell` is now a kit.** It resolves to
    `oci://docker.io/sbx/shell:latest` (DHI "shell 1.1.0"). Its spec
    version is not yet checked: confirm at 02a that it composes with a v3
    mixin.

## Retrospective (2026-12-04)

**Exit criteria:**
- **#21 is fixed.** Preflight reads `sbx daemon status --json`. A
  stopped daemon and unreadable output give two different reasons, and
  startup logs a warning (live). Doctor reports `OK sandbox` and
  `sandbox status` lists the daemon's sandboxes. A scheduled script runs
  in its sandbox as `agent` and exits 0 (live, phase 06 Part C).
- **Both live contracts pass on v0.55.0.** `sbx_live` (preflight,
  create, prep, cp, exec exit code, policy deny, egress, ls, rm) and
  `sbx_cloud_live`.
- **Kits.** A profile builds its sandbox from a workload kit plus
  mixins. The seeded `daemoneye` mixin validates online. Live: the AI
  wrote a kit with `write_kit` (validation, diff, approval), and a ghost
  run used it.
- **Secrets: met in cloud, not locally.** A cloud sandbox's secret
  reached httpbin and was not in `env`. A local sandbox sent the
  placeholder. That reproduces with plain sbx, from the PE's own
  terminal, with a keyring running, with an HTTP-level rule (the proxy
  decrypted the request) and with a global secret. The PE
  accepted it as a documented limit (README, `docs/security.md`,
  `sre.toml`). Secret-dependent work belongs on cloud profiles until sbx
  fixes it. No value leaks either way.
- **Cloud.** A ghost run and a scheduled script on cloud profiles both
  completed live. Neither left a `de-*` sandbox, secret scope or ledger
  line behind.
- **Every gate passes.** fmt, clippy, `cargo test` (lib 3515), hygiene,
  layering and doc_truth. The docker-era keys are retired (05b).

**Phases:**
- 01a, 01b and 01c bounced once each. The executor fixed each bounce
  (01a on re-dispatch).
- 02a–02d, 03a, 03b, 04b and 04c were escalated.
- The architect fixed or touched up 04a, 04d, 05 and 05b at review.
- Part A of 06 was approved after architect fixes. The architect ran
  Part C (the live close) and applied the PE-approved § 2.6 (with one
  approved Network amendment).

**Lessons:**
- **sbx moves under us.** v0.54.1 broke four parsers while every test
  stayed green. v0.55.0 then changed `daemon start`, `rm` and the cloud
  policy. Pinning measured fixtures per version, plus a live contract at
  each review, is what caught it.
- **"Measured" has to mean end to end.** The secret phases measured
  argv, scoping and teardown, but not a request carrying the value
  locally. Only the live close found that the value never arrives.
- **A local `sbx ls` restarts a stopped sbx daemon.** Leftover checks
  must re-stop the daemon and check its status last.

**Follow-ups (not in M45):**
- Re-measure local secret injection on each sbx upgrade, then drop the
  known-limit notes once it works.
- The warning for a cloud profile with `network = "proxy"` mentions the
  "global sbx network policy". Cloud uses account governance instead.
- Doctor's kits row reported "1 valid" for a profile that named a
  missing local kit. It should warn.
