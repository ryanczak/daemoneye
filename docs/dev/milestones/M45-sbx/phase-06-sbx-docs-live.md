# Phase 06 — sbx-docs-live: user docs, the architecture text, the live close

**Milestone:** M45 — sbx support
**Status:** done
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

### Update — 2026-12-04 17:35 (complete, server-authored)

**Summary:** **Summary + Notes for review**

Part A of phase 06 is complete and committed (`054dc48c`, 5 files, +154/−39). The README's sandbox section was rewritten around what M45 built — profiles (`[sandbox.profile.<name>]` with `kit`/`mixins`/`kit_args`), spec-v3 kits under `~/.daemoneye/kits/` with the `daemoneye` mixin and asked-and-validated `write_kit`, per-profile secrets that never touch `config.toml` or an argv, cloud sandboxes (`location = "cloud"`, mandatory `ttl`, ledger-only cleanup, chat stays local), `--static-mcp none`, the four doctor rows, sbx ≥ 0.55.0 signed-in requirements, and one sentence on the retired docker-era keys; the feature bullet, requirements row, and `sandbox status` command row were updated to match. `docs/security.md` now carries the same trust facts (proxy-only secrets, global-secret blast radius, cloud governance, ledger-only cleanup, `--static-mcp none`), and `sre.toml` gained the two sandbox sentences (cloud runs as user `agent`; a secret arrives via the proxy on HTTPS, not in `env`) without touching the doc_truth-owned tool rows.

Verification: `cargo test --test doc_truth` passes (19/0); all four gates run clean on the final tree (`fmt`, `build` zero warnings, `clippy -D warnings`, full `cargo test` 3515 passed / 0 failed); `git diff --stat -- src/ tests/` and `-- docs/architecture.md` both print nothing; the evidence entry is in the phase doc's Update Log. Milestone README exit criteria now say sbx v0.55.0, and the kit criterion measures `sbx kit validate` online with `--offline` only inside the measured note. sbx itself was never run. Part B (architecture text) and Part C (live close on pinky) remain the architect's, as the spec assigns them; the phase doc's status is left at `in-progress`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
_and_trait_fns ... ok
test the_gate_ignores_plain_comment_lines ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.99s

test connects_and_lists_every_tool_across_pages ... ok
test echo_round_trips_text ... ok
test a_tool_error_is_is_error_not_a_failure ... ok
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


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.18s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-dc490892eb92d5f9)
kill: (1452532): No such process
kill: (-1453228): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96d707f5d3f8bb6b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-41ec706d213539e4)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-838f18fcd473bd94)
     Running tests/hygiene.rs (target/debug/deps/hygiene-eca31f1ebff2f6b3)
     Running tests/integration.rs (target/debug/deps/integration-3743a730da989c5b)
     Running tests/isolation.rs (target/debug/deps/isolation-7dfe5c9da22a3412)
     Running tests/layering.rs (target/debug/deps/layering-d721dfcb6f558b3f)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-b38aa839a803faed)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-86db8020daf2b809)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b8d0911c6e429df6)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-105596a27d3aac73)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-2ba2559a858c818f)
   Doc-tests daemoneye

```

**Files changed:**

- `README.md` — +47 -26
- `assets/prompts/sre.toml` — +6 -0
- `docs/dev/milestones/M45-sbx/README.md` — +5 -4
- `docs/dev/milestones/M45-sbx/phase-06-sbx-docs-live.md` — +70 -1
- `docs/security.md` — +26 -8

**Commit:** 054dc48c8d747294c54cf6c2ddd7fd2062427c41

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### 2026-12-04 — Part A review (architect): accepted with fixes

The executor's Part A is complete: `cargo test --test doc_truth` and the
four gates pass, and no `src/`, `tests/` or architecture.md diff. The
architect fixed six things at review:
- **Secret sources.** README and security.md said every value is read
  from the daemon's environment on stdin. Only `from_env` is; sbx
  resolves `command` and `ref` itself.
- **Network wording.** security.md said `network = "proxy"` "narrows" the
  global policy, but `proxy_allow` adds to it. Restored "inherits".
- **MCP bullets.** They now name servers registered with `sbx mcp add`.
  "Your configured MCP servers" read as DaemonEye's own
  `[mcp.servers]`.
- **README bullets.** The executor dropped three that are still true:
  no network by default / egress audited, only the approved script
  goes in, and pause acts inside the VM. Restored.
- **sre.toml.** Dropped an unmeasured claim that TUIs and terminal
  sizing do not work in cloud, and a speculative debugging hint.
- **security.md.** Removed a stale pre-existing sentence about commands
  in a tmux window; the daemon makes no tmux calls.

Part C (the live close) follows.

### 2026-12-04 — Part C, the live close on pinky (architect)

**Harness.**
- A throwaway `HOME=/tmp/de45-live` running the debug binary built from
  `c4ea5c94` plus the fixes below.
- sbx is reached through a `PATH` wrapper that runs it with the real
  `HOME`, where its sign-in lives.
- The model is GLM-5.3-Flash at brain:8000.
- Jobs were seeded into `schedules.json` with the daemon down. The chat
  ran in a private tmux.

**Results, read from the logs (not from the model's prose):**

| Criterion | Result |
|---|---|
| Local live contract (`DAEMONEYE_SBX_LIVE`) | pass (1 passed, 15.7 s) |
| Cloud live contract (`DAEMONEYE_SBX_CLOUD_LIVE`), local daemon stopped | pass (1 passed, 88.2 s) |
| `doctor` with sandbox enabled | `OK sandbox v0.55.0`, `OK sbx diagnose 16 pass, 4 skip`, `OK kits`, `OK secrets 1 declared, no global secrets` |
| AI writes a kit in chat | `write_kit` → sbx validation → diff panel → approved → `kits/de45-probe/kit.yaml` (a v3 mixin) |
| A ghost run uses the AI-written kit | scheduled ghost (`agent: kitghost`, `mixins = ["de45-probe"]`) in `de-ghost-ghost-de45-kit-…`: `cat /etc/de45-probe` → `kit-de45-ok`; egress read; teardown `Removed` |
| Scheduled script in its sandbox | `de45-probe.sh` in `de-ghost-<job id>`, user `agent`, `script-de45-ok`, job `succeeded`, teardown `Removed` |
| Chat `wait: false` in the session sandbox | ran in `de-chat-56633f63…` (sbx kernel, user `agent`), exit 0; `sandbox status` listed it; the next startup sweep removed it |
| A stopped sbx daemon at startup | `WARN sandbox unavailable: the sbx daemon is not running (stopped) — run sbx daemon start --detach …`; `sandbox status` shows the same reason, and `cloud  sbx cloud ok` |
| Cloud ghost run | `de-cloud-ghost-de45-cloud-…` on `sbx-001m…`, user `agent`, `cloud-ghost-ok`; teardown `Removed` |
| Cloud scheduled script (`script_profile = "cloudnightly"`) | ran on `sbx-001m…`, user `agent`, `script-de45-ok`, `succeeded` |
| Cloud profile secret reaches its service | `curl https://httpbin.org/headers` from the cloud ghost: httpbin received `X-Api-Key: de45-live-dummy-value` (a dummy value); `env` holds no copy; teardown `Removed` |
| **Local** profile secret reaches its service | **not met.** `env` holds only the placeholder, as it should. But httpbin received the **placeholder** `sbx-cs-…`, not the value. See below |
| Nothing left behind | `sbx ls` `[]`; `sbx --cloud ls`: no `de-*`; no `de-*` secret scope, local or cloud; no sandbox-scoped policy rule; empty ledger; no harness process; sbx daemon stopped as found |

**The local secret finding** is reproduced with plain sbx, without
DaemonEye:
- `secret set-custom --sandbox de-probe-s1 --host httpbin.org --env
  DE45_KEY --value-stdin`, set both before and after create;
- with `--header X-Api-Key` given explicitly;
- with an HTTP-level `--method ANY` allow rule.

Every time, httpbin echoed the placeholder. The policy log lists each
request as `proxy_type: "forward"`. (A later HTTP-rule probe showed the
proxy does decrypt the request; see the PE re-probe below.) A likely cause is the environment: every
`set-custom` printed "no keychain detected; this secret will be stored on
disk". The Claude shell has no keyring session, and it also started
`sandboxd`. The PE should re-run the probe from a terminal with the
keyring unlocked before the milestone closes.

**The PE's re-probe (2026-12-04)**, from the PE's own terminal, with
`sandboxd` started there: the same placeholder reached httpbin. The same
"no keychain detected" warning printed, so on pinky sbx finds no keychain
in either session. The architect then set the secret **after** create:
still the placeholder, and a restarted sandbox has no `DE45_KEY` in `env`
at all. **Conclusion:** on pinky with sbx v0.55.0, local sandbox-scoped
custom secrets are not injected, whatever the order or session. sbx
marks `secret set-custom` EXPERIMENTAL. Cloud injection works.

**Architect fixes made during the close.**
- `daemoneye sandbox --help` said "Manage the container sandbox image".
- `sandbox status` showed an `image  not used by sbx` row. It is dropped:
  `image` was retired in 05b. The `containers` label is now `sandboxes`.
- The always-asked edit panel called a kit write a "config edit". It now
  says "this edit".

The gates pass on the final tree: fmt, clippy `-D warnings`, and
`cargo test` (3515 lib; 14 suites, 0 failed).

### 2026-12-04 — architect: done
The PE's re-probe reproduced the local placeholder. The PE chose to
document it and close: the known-limit wording is now in the README,
`docs/security.md` and `sre.toml`. The PE approved the § 2.6 Network
amendment (inherits the operator's sbx policy, with `proxy_allow`
additions and `proxy_deny` denials), and it is applied. Status `done`.

### 2026-12-04 — architect: keyring, rule type and scope ruled out
- **Keyring.** sbx's "no keychain detected" means nothing on the D-Bus
  session bus owns `org.freedesktop.secrets` (pinky is SSH-only, so
  `gnome-keyring-daemon` was not running for `matt`). With the PE's
  keyring unlocked the warning went away, and the placeholder still
  arrived.
- **Rule type.** With an HTTP `--method ANY` rule, the policy log reads
  `l7-required`: the proxy decrypted the request, and still sent the
  placeholder. (The earlier HTTP-rule probe had been refused by the
  account policy, `authorization_required`.)
- **Scope.** A **global** custom secret (PE-approved, dummy value,
  removed straight after) also arrived as the placeholder.
- **Conclusion.** Local custom-secret injection does not work on
  v0.55.0 under any condition DaemonEye controls. The "tunnels the TLS"
  wording was false and is gone from the docs.
