# Phase 06 — sbx-docs-live: user docs, the architecture text, the live close

**Milestone:** M45 — sbx support
**Status:** in-progress
**Drafted:** 2026-12-04
**Depends on:** phase 05b
**Estimated diff:** about +250 / −80 lines (docs only)
**Tags:** language=markdown, kind=docs, size=s

## Goal

Make the user-facing docs match what M45 built:
- kits (spec v3, `write_kit`);
- per-sandbox secrets;
- cloud sandboxes and their ledger;
- `--static-mcp none`;
- the doctor rows.

Then apply the PE-approved architecture text, and run the milestone's
live close on pinky.

The executor does the user docs (Part A). The architect applies the
approved architecture text (Part B) and runs the live close (Part C).

## Part A — user docs (the executor)

**Closed file list:**
- `README.md` § "🔒 Sandboxed Agents — Docker Sandboxes (opt-in)", the
  feature bullet near the top, the requirements row, and the
  `daemoneye sandbox status` command row;
- `docs/security.md` § "The agent sandbox (opt-in)";
- `assets/prompts/sre.toml`, its sandbox prose only. `tests/doc_truth.rs`
  holds the tool rows, so leave those alone;
- `docs/dev/milestones/M45-sbx/README.md`: only the exit criteria
  (Required behaviour 5), never the Phases table;
- this doc.

**Required behaviour.**
1. **README sandbox section** states, briefly and with no internal
   names:
   - **Profiles.** `[sandbox.profile.<name>]` with `kit` / `mixins` /
     `kit_args`.
   - **Kits.** A kit is a kit-spec v3 directory under
     `~/.daemoneye/kits/`, and `daemoneye` is the daemon's own mixin.
     The AI can write kits with `write_kit`, which sbx validates, and
     every write is asked.
   - **Secrets.** `[[sandbox.profile.<name>.secrets]]` with
     `service`/`host`/`env`/`from_env`. A value is never stored in
     `config.toml` or put on a command line, and a sandbox gets only
     its own profile's secrets. Global sbx secrets reach every sandbox,
     and doctor warns about them.
   - **Cloud.** `location = "cloud"`, `ttl`, `cloud_size`, and
     `[sandbox] script_profile`. A ghost run or a scheduled script can
     run in Docker's cloud with no local sbx daemon, and it bills. The
     ttl bounds a sandbox a crash leaves behind. Each daemon cleans up
     only the cloud sandboxes it created, never another machine's.
     Chat sandboxes stay local.
   - **MCP.** Local daemon sandboxes get no dynamically loaded MCP
     servers.
   - **Doctor.** The `sandbox`, `sbx diagnose`, `kits` and `secrets`
     rows.
   - **Requirements.** sbx v0.55.0 or later, signed in (`sbx login`).
     Local sandboxes need the sbx daemon (`sbx daemon start --detach`).
   - **Retired keys.** The docker-era keys (`runtime`, `image`,
     `proxy_image`, `workdir`, `run_as`, `docker_host`, `limits.pids`,
     `limits.scratch`, `[sandbox.ghost_defaults]`) were removed in
     2.17.0; a config holding one refuses to load and names it (phase
     05b). One sentence, no table.
2. **`docs/security.md`**: the same trust facts.
   - Secrets go through the sbx proxy, never into the VM's environment.
   - Global secrets reach every sandbox.
   - Cloud sandboxes run on Docker's infrastructure under the account's
     governance network policy.
   - Ledger-only cleanup.
   - `--static-mcp none`.
3. **`sre.toml`**: one or two sentences telling the AI two things.
   - Ghost and scheduled work may run in a cloud sandbox, where
     `exec` runs as user `agent`.
   - A secret is injected by the proxy on HTTPS requests to its host,
     so the AI should not look for it in `env`.
4. Run `cargo test --test doc_truth` once. It passes.
5. **Milestone README, exit criteria:**
   - Every `v0.54.1` that names the sbx the criteria run against becomes
     `v0.55.0`.
   - The `daemoneye` mixin criterion says `sbx kit validate` (online),
     not `--offline`. Measured: v3 source kits need the builder; see the
     Notes.

**Acceptance (Part A):**
- `cargo test --test doc_truth` passes.
- The four gates pass. Paste them into an `(evidence)` entry.
- `git diff --stat -- src/ tests/` prints nothing.
- `git diff --stat -- docs/architecture.md` prints nothing: Part B is the
  architect's.
- The phrase `--offline` appears in the README exit criteria only inside
  the measured note, not as a criterion.
- **Never run sbx.** Use the edit tools; no `sed -i`.
- **Budget:** 1200 turns. Make an edit by turn 5 (README first) and
  every 8 turns after.

## Part B — the architecture text (the PE approves, the architect applies)

**Approved by the PE on 2026-12-04, as written.** § 2.6 was applied to
`docs/architecture.md` that day. The § 5 lines go in at the release.

> ### 2.6 Agent sandboxes (sbx)
>
> With `[sandbox] enabled = true`, agent work runs in Docker Sandboxes
> microVMs through the `sbx` CLI. A ghost run gets its own sandbox; a
> chat session's `wait: false` commands share the session's sandbox; a
> scheduled script runs in its job's. Foreground commands, `[hosts.*]`
> commands and MCP servers are not sandboxed.
>
> - **One module knows the CLI.** `shell::sbx` builds every argv and
>   parses every answer, and is pure. The executor's lifecycle code runs
>   those argvs through an injected runner. The parsers are pinned to
>   output captured from a named sbx version
>   (`tests/fixtures/sbx/<version>/`). An opt-in live contract, local
>   and cloud, re-measures them at every sbx upgrade.
> - **Fails closed.** A preflight gates every sandboxed command. A
>   sandbox that cannot be made refuses the command with the reason; it
>   never runs on the host.
> - **Profiles are kits.** A sandbox profile names sbx kits (spec v3).
>   Each sandbox gets the workload kit and its mixins, with the
>   daemon's own `daemoneye` mixin first. Kits live in
>   `~/.daemoneye/kits/`. The AI may write them: sbx validates a kit
>   before the operator is asked, and every write is asked.
> - **Secrets are per sandbox.** A profile declares its secrets. Each is
>   set on sbx's proxy, scoped to the one sandbox, before that sandbox
>   is created. A value comes from the daemon's environment on stdin,
>   never from `config.toml` and never in an argv or a log, and it is
>   removed at teardown. Global sbx secrets reach every sandbox, so
>   doctor warns about them.
> - **Network.** A profile denies all egress or narrows the operator's
>   sbx policy. Each sandbox's egress log is read before teardown.
>   Daemon sandboxes take no dynamically loaded MCP servers.
> - **Cloud.** A ghost or scheduled profile may set `location =
>   "cloud"`. Its sandbox runs in Docker's cloud with no local sbx
>   daemon, under a mandatory ttl that deletes it if the daemon dies.
>   Cloud names are account-wide, so each daemon keeps a ledger of the
>   cloud sandboxes it created. Its startup sweep and its status touch
>   only those, and clean up the secrets cloud removal leaves behind.
>   Chat sandboxes are always local.
> - **Lifecycle.** Sandboxes are created on first use and torn down on
>   every exit path. A chat sandbox idle for 600 s is reaped. At
>   startup the daemon adopts sandbox shells that are still alive and
>   sweeps the `de-*` sandboxes, and the secret scopes, that no live
>   record owns.

And in § 5 "Since 2.0", at the release:
- the table gains `| 2.17.0 | <date> | M45 sbx support |`;
- **Next** becomes **Knowledge (M46)**. It currently says M45, which is
  stale.

## Part C — the live close (the architect, on pinky)

The milestone README's live exit criteria, run with a throwaway HOME and
a private tmux. Read the `live-close-harness` notes first.
- A ghost run in a local sandbox, using a kit the AI wrote with
  `write_kit`.
- A scheduled script job in its sandbox (exit 0).
- A profile secret reaching its service through the proxy, absent from
  `env`, and gone after teardown.
- A ghost run and a scheduled script on a cloud profile. Afterwards
  `sbx --cloud ls` shows no DaemonEye sandbox.
- The local and cloud live contracts pass.

Leave everything as found: the local daemon stopped, no `de-*` sandbox,
no secret scope.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry
   (Part A only).
2. **Implement.** Part A, in its file order. Done when `doc_truth`
   passes.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is written.

## Authorizations

- Docs only in Part A.
- Part B: approved by the PE on 2026-12-04.
- Part C creates short-lived local and cloud sandboxes. The cloud ones
  are micro, with a 10-minute ttl.

## Out of scope

- The release itself (the milestone close, after the PE signs off).
- Retiring the docker-era keys: phase 05b (PE decision 2026-12-04).

## Update Log


### Update — 2026-12-04 17:22 (started, Part A)

Part A begins: the user-facing docs for what M45 built, then the
milestone README's exit criteria.

1. Update the milestone README's exit criteria: every `v0.54.1` that
   names the sbx the criteria run against becomes `v0.55.0`; the
   `daemoneye` mixin criterion says `sbx kit validate` (online), with the
   `--offline` fact kept only inside a measured note.
2. Rewrite the README's feature bullet (line 19) and the `🔒 Sandboxed
   Agents` section: profiles (`[sandbox.profile.<name>]` with `kit` /
   `mixins` / `kit_args`), kits (spec v3 under `~/.daemoneye/kits/`,
   `daemoneye` mixin, `write_kit` asked-and-validated), per-profile
   secrets (`[[sandbox.profile.<name>.secrets]]`, no value in
   `config.toml` or an argv, per-profile scoping, global secrets reach
   every sandbox and doctor warns), cloud (`location = "cloud"`, `ttl`,
   `cloud_size`, `[sandbox] script_profile`, ledger-only cleanup, chat
   stays local), no dynamically loaded MCP servers, doctor rows,
   requirements (sbx ≥ 0.55.0, signed in, local `sbx daemon start
   --detach`), and the retired docker-era keys in one sentence. Also the
   requirements-table row and the `daemoneye sandbox status` command row.
3. Rewrite `docs/security.md` § "The agent sandbox (opt-in)" with the
   same trust facts: proxy-only secrets, global-secret blast radius,
   cloud governance, ledger-only cleanup, `--static-mcp none`.
4. Add the two sandbox sentences to `assets/prompts/sre.toml` (cloud
   runs as user `agent`; a secret arrives via the proxy on HTTPS to its
   host, not in `env`). Tool rows untouched — `tests/doc_truth.rs` owns
   those.
5. Run `cargo test --test doc_truth` once; it must pass.
6. Meet the acceptance criteria on the final tree and write the
   `(evidence)` entry.

Part B (architecture text) and Part C (live close) belong to the
architect; this run touches neither `docs/architecture.md` nor `src/`.

### Update — 2026-12-04 17:35 (evidence)

Acceptance criteria, each command run once on the final tree.

- `cargo test --test doc_truth` — passes:
  `19 passed; 0 failed; 0 ignored` (doc_truth).
- Four gates:
  - `cargo fmt --all` — clean (no output, exit 0).
  - `cargo build` — `Finished \`dev\` profile [unoptimized + debuginfo]
    target(s)`; zero warnings.
  - `cargo clippy --all-targets --all-features -- -D warnings` —
    `Finished \`dev\` profile`; zero warnings.
  - `cargo test` — full suite: `3515 passed; 0 failed; 10 ignored`
    (unit) plus every integration target green, including doc_truth
    `19 passed` and hygiene/layering.
- `git diff --stat -- src/ tests/` — prints nothing (docs only).
- `git diff --stat -- docs/architecture.md` — prints nothing (Part B is
  the architect's).
- `grep -c offline README.md` — 0. In the milestone README the phrase
  `--offline` appears only in the exit criteria's measured note (line
  110) and in the historical phase-table/Notes lines, never as a bare
  criterion; the criterion itself says `sbx kit validate` (online).
- `grep v0.54.1 README.md docs/security.md assets/prompts/sre.toml` —
  no matches in any user-facing doc; the milestone README's exit
  criterion now reads `With sbx v0.55.0 running`.
- sbx was never run; every edit went through `patch`/`write_file` (no
  `sed -i`).

Part A scope covered: README (feature bullet, requirements row, the
sandbox section, the `daemoneye sandbox status` row), docs/security.md,
sre.toml sandbox prose (tool rows untouched), milestone README exit
criteria. Part B and Part C are left to the architect.
