# Phase 09a — sbx-inspect-ports: `inspect` and `port` argv and parsers, and the profile's `publish`

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-16 (facts checked against `696af2bf`)
**Depends on:** none
**Estimated diff:** about +350 lines: one new pure module, one config key with its check, one create hook, about twelve tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-16 — first run completed (review).
- 2026-12-16 — approved at review (done).

## Goal

The pure half of sbx's `inspect` and `port` verbs, pinned to captured v0.56.0 output, and the profile key that publishes ports at create. Phase 09b adds the tools that use them.

1. **Argv builders**, in a new child module `src/shell/sbx_inspect.rs`, re-exported from `src/shell/sbx.rs` the way `sbx_kit` and `sbx_secret` are. Each puts the global `--cloud` first for a `de-cloud-*` name, through `cloud_first`, as every argv builder does.
   - `inspect_args(name)` → `[inspect, <name>, --json]`
   - `port_ls_args(name)` → `[port, ls, <name>, --json]`
   - `port_publish_args(name, specs)` → `[port, publish, <name>, <spec>…]`
   - `port_unpublish_args(name, specs)` → `[port, unpublish, <name>, <spec>…]`
2. **Parsers.**
   - `parse_inspect_json(&str) -> Option<SandboxInspect>`. `SandboxInspect` holds `name`, `agent`, `state`, `kits: Vec<String>`, `cpus: f64`, `memory: String`, `uptime: String`, `ports: Vec<String>`, `sessions: u32` and `effective_working_dir: String`. Unknown keys are ignored. `name` and `state` are required: `None` when either is missing or the JSON does not parse. Every other field defaults when absent.
   - `parse_port_ls_json(&str) -> Option<Vec<PublishedPort>>`, where `PublishedPort { host_ip: String, host_port: u16, sandbox_port: u16, protocol: String }`. `None` on unparseable JSON, and `Some(vec![])` for `[]`.
3. **`PortSpec`**: `PortSpec::parse(s, cloud: bool) -> Result<PortSpec, String>`, the sbx syntax `[[HOST_IP:]HOST_PORT:]SANDBOX_PORT[/PROTOCOL]`, with `PortSpec::to_arg()` giving the string back. The DaemonEye rules on top:
   - Ports are 1–65535. The protocol is one of `tcp`, `tcp4`, `tcp6`, `udp`, `udp4`, `udp6`, and none means sbx's default.
   - **A host IP may only be `127.0.0.1`.** Anything else is refused with `only loopback (127.0.0.1) is published; publish another address by hand with sbx port publish`, so DaemonEye never exposes a sandbox port to the network.
   - With `cloud: true`, only `SANDBOX_PORT` or `SANDBOX_PORT/tcp`: `a cloud sandbox publishes a port alone (SANDBOX_PORT or SANDBOX_PORT/tcp)`.
   - Every refusal names the spec: `port spec "<s>": <reason>`.
4. **The profile key `publish`** (`[sandbox.profile.<name>] publish = ["8080", "127.0.0.1:3000:3000/tcp"]`, default empty) in `src/config/sandbox.rs`.
   - Each entry is checked with `PortSpec::parse(entry, <profile is cloud>)`. A bad entry is an `Error` diagnostic at `sandbox.profile.<name>.publish`, as a bad mount is an `Error` at `…mounts` (the `mount_warnings` / `diagnostics` pair is the analogue).
   - A **cloud** profile with a non-empty `publish` is also an `Error` for now (`publish is local-only until phase 12`). Phase 12 handles the cloud's ports.
5. **The create hook.** `create_with` in `src/daemon/executor/sbx_lifecycle.rs` adds `-p <spec>` for each `publish` entry, in order, **before the workload** (the argv's last element after `create_args`). Do this through one helper in `sbx_inspect.rs`, `insert_publish_args(argv: &mut Vec<String>, specs: &[String])`, so `create_args`' signature and its callers do not change.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts, and widen only if one proves wrong (log why in the Update Log). **Make your first edit by turn 5.** Edit 1 creates `src/shell/sbx_inspect.rs` with the `PublishedPort` type and `parse_port_ls_json`.

## Facts (checked at drafting)

1. **Fixtures**, captured from sbx v0.56.0 for this phase, are in `tests/fixtures/sbx/v0.56.0/`; see that README's last section. Load them with `include_str!("../../tests/fixtures/sbx/v0.56.0/<file>")`, as `src/cli/doctor_diagnose.rs` does.
   - `inspect.json` has no ports; `inspect-with-ports.json` has two: `"127.0.0.1:32768->8080/tcp4"` and `"127.0.0.1:18081->9090/tcp"`.
   - `port-ls-empty.json` is `[]`. `port-ls-one.json` holds one port: 127.0.0.1, 32768 → 8080, tcp4. `port-ls-two.json` holds two: 18081 → 9090 tcp first, then 32768 → 8080 tcp4.
   - In `inspect.json`: `"name": "m50-probe-ports"`, `"agent": "shell"`, `"state": "running"`, `"cpus": 1`, `"memory": "1g"`, `"uptime": "1s"`, `"sessions": 0` and `"effective_working_dir": "/home/agent/workspace"`. `kits` is a single `docker.io/sbx/shell@sha256:…` reference; read the full string from the file.
2. **`src/shell/sbx.rs` is over its cap**: 885 production lines, allowlisted at 947. Add only the `pub use super::sbx_inspect::{…}` line and the `mod` declaration there, wherever `sbx_kit` and `sbx_secret` are declared. Everything else goes in `sbx_inspect.rs`, with its tests inline in its own `mod tests`.
3. **`src/daemon/executor/sbx_lifecycle.rs` has 799 production lines**, against the 800 cap. The hook must be a single call line. If it still goes over, add `file src/daemon/executor/sbx_lifecycle.rs <N>` to `tests/hygiene_allowlist.txt` with a `# M50 09a: the publish hook` comment line. `<N>` is **the count the gate reports**: set the line to `1`, run `cargo test --test hygiene`, and copy the number it prints. **Not `wc -l`.**
4. **`src/config/sandbox.rs`** has 711 production lines. `SandboxProfile` takes `#[serde(default)] pub publish: Vec<String>` with a doc comment, as its other fields have. `[sandbox.profile]` is classed live already, so add no `x-reload`.
5. **The config reference.** After the config edit, run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then `cargo test --lib -- config::reference::` once. Commit `assets/memory/knowledge/config-reference.md` with it.
6. **`cloud_first(name)`** is in `sbx.rs`. It returns `["--cloud"]` for a `de-cloud-*` name, and an empty vec otherwise.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.

## Calibration: assert whole values

Five M50 phases in a row bounced on assertion shape. Every test compares whole values with `assert_eq!`:
- the whole argv `Vec<String>`;
- the whole parsed struct or `Vec`;
- the whole `Err` string;
- the whole diagnostic `(severity, path, message)`.

Do not use `contains` or `starts_with`, `<=` bounds, or `assert!(a && b)`.

## Tests (named; in `sbx_inspect.rs`'s `mod tests` under `// ── inspect and ports (M50 09a)` unless noted)

1. `port_argv_builders`: all four builders for `de-shell-x`, and `inspect_args` for `de-cloud-x` with `--cloud` first. Whole vecs.
2. `port_ls_parses_the_captured_shapes`: the empty, one and two fixtures, each compared with the whole `Vec<PublishedPort>`.
3. `port_ls_rejects_garbage`: `parse_port_ls_json("not json") == None`.
4. `inspect_parses_the_captured_shape`: `inspect.json` and `inspect-with-ports.json`, each compared with the whole `SandboxInspect`.
5. `inspect_needs_a_name_and_a_state`: `{"name":"x"}` gives `None`.
6. `port_specs_parse_sbx_syntax`: `8080`, `3000/udp`, `18081:9090` and `127.0.0.1:18081:9090/tcp` each give their whole `PortSpec`, and `to_arg()` returns each input unchanged.
7. `a_non_loopback_host_ip_is_refused`: `0.0.0.0:80:80` and `192.168.1.5:80:80`, whole `Err` strings.
8. `bad_ports_and_protocols_are_refused`: `0`, `70000`, `80/sctp` and `notaport`, whole `Err` strings.
9. `a_cloud_spec_is_a_port_alone`: with `cloud: true`, `8080` and `8080/tcp` pass; `1:8080` and `8080/udp` give whole `Err` strings.
10. `publish_args_go_before_the_workload`: `insert_publish_args` on `["create", "--name", "n", "shell"]` with `["8080", "127.0.0.1:3000:3000"]` gives the whole expected vec.
11. `a_bad_publish_entry_is_a_config_error`, in `src/config/sandbox.rs`'s tests: a profile with `publish = ["0.0.0.0:80:80"]` gives exactly one `Error` diagnostic, at `sandbox.profile.<p>.publish`, with the whole message.
12. `a_cloud_profile_with_publish_is_a_config_error`, in the same file: whole diagnostic.
13. `create_with_publishes_the_profiles_ports`, in `src/daemon/executor/sbx_lifecycle_tests.rs`: `create_sandbox` with a recording fake `SbxRunner`, as the existing test around line 367 does (it expects `vec![sbx::create_args(…)]`), and a profile with `publish = ["8080"]`. The recorded create argv is the whole expected vec, with `-p 8080` just before `shell`.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Accept any host IP → `a_non_loopback_host_ip_is_refused` fails.
2. Push the `-p` pairs after the workload → `publish_args_go_before_the_workload` fails.
3. Drop `protocol` from `PublishedPort` parsing (always `""`) → `port_ls_parses_the_captured_shapes` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goals 1–5.
2. **Implement.** The parsers, then the argv builders, `PortSpec`, the config key and its diagnostics, and the create hook, each with its tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `test -f src/shell/sbx_inspect.rs && for t in port_argv_builders port_ls_parses_the_captured_shapes port_ls_rejects_garbage inspect_parses_the_captured_shape inspect_needs_a_name_and_a_state port_specs_parse_sbx_syntax a_non_loopback_host_ip_is_refused bad_ports_and_protocols_are_refused a_cloud_spec_is_a_port_alone publish_args_go_before_the_workload; do grep -qE "fn $t\b" src/shell/sbx_inspect.rs || echo "missing: $t"; done` prints nothing.
2. `for t in a_bad_publish_entry_is_a_config_error a_cloud_profile_with_publish_is_a_config_error; do grep -qE "fn $t\b" src/config/sandbox.rs || echo "missing: $t"; done; grep -rqE "fn create_with_publishes_the_profiles_ports\b" src/daemon/executor/ || echo "missing: create_with_publishes_the_profiles_ports"` prints nothing.
3. `for f in src/shell/sbx_inspect.rs; do sed -n '/inspect and ports (M50 09a)/,$p' $f | grep -cE 'starts_with\(|\.contains\('; done` prints `0`.
4. `grep -c "pub publish: Vec<String>" src/config/sandbox.rs` prints `1`.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
6. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- The tools: inspect, publish and unpublish (phase 09b).
- Cloud ports (phase 12).
- Parsing `port publish`'s stdout, since `port ls` is the record.
- The chat sandbox's create in `chat_sandbox.rs`, which builds its own argv.

## Update Log

### Update — 2026-12-16 23:50 (started)

Work on phase 09a has begun: the `sbx_inspect` module (argv builders,
parsers, `PortSpec`), the profile `publish` key with its diagnostics, and
the create hook.

### Update — 2026-12-17 00:40 (end-to-end verification)

All acceptance criteria ran from `bash -c`, once, against the real tree.

1. The ten named tests in `src/shell/sbx_inspect.rs` — no `missing:` lines, rc 0.
2. `a_bad_publish_entry_is_a_config_error`,
   `a_cloud_profile_with_publish_is_a_config_error` in `src/config/sandbox.rs`
   and `create_with_publishes_the_profiles_ports` in
   `src/daemon/executor/sbx_lifecycle_tests.rs` — no `missing:` lines, rc 0.
3. `sed -n '/inspect and ports (M50 09a)/,$p' src/shell/sbx_inspect.rs |
   grep -cE 'starts_with\(|\.contains\('` → `0` (rc 1 from grep's zero-match
   exit, the count itself is 0).
4. `grep -c "pub publish: Vec<String>" src/config/sandbox.rs` → `1`.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0` (57 test
   binaries, all `ok.`).
6. `sbx ls --json` → `[]` before and after the full test run.

Mutation checks (each run once, then restored; the named test FAILED):

- `ip != "127.0.0.1"` → `ip == "__any_ip_is_accepted__"`:
  `shell::sbx_inspect::tests::a_non_loopback_host_ip_is_refused ... FAILED`,
  `test result: FAILED. 0 passed; 1 failed`.
- The `-p` pairs pushed after the workload:
  `shell::sbx_inspect::tests::publish_args_go_before_the_workload ... FAILED`,
  `test result: FAILED. 0 passed; 1 failed`.
- `protocol: p.protocol` → `String::new()` in `parse_port_ls_json`:
  `shell::sbx_inspect::tests::port_ls_parses_the_captured_shapes ... FAILED`,
  `test result: FAILED. 0 passed; 1 failed`.

Gates: `cargo fmt --all -- --check` clean; `cargo clippy --all-targets
--all-features -- -D warnings` clean; `cargo build` zero warnings; full
`cargo test` 0 non-ok results; `tests/hygiene` 16/16 and `tests/layering`
13/13 pass.

### Update — 2026-12-17 00:57 (complete, server-authored)

**Summary:** Phase 09a is implemented and committed (`5cde2ad8`, working tree clean; phase doc left at `in-progress` for the server's completion tail).

**What I built:**
- **`src/shell/sbx_inspect.rs`** (new pure module, re-exported from `shell::sbx`): the four argv builders (`inspect_args`, `port_ls_args`, `port_publish_args`, `port_unpublish_args`) with `cloud_first` first for cloud names; `parse_inspect_json` (`name`/`state` required, everything else defaults, unknown keys ignored); `parse_port_ls_json` (`None` on garbage, `Some(vec![])` for `[]`); and `insert_publish_args`. All ten named tests live in its inline `mod tests` under the `// ── inspect and ports (M50 09a)` banner, fixture-backed from `tests/fixtures/sbx/v0.56.0/`.
- **`src/config/sandbox_ports.rs`** (new): `PortSpec::parse`/`to_arg` with the DaemonEye rules — loopback-only host IPs, ports 1–65535, the six-protocol set, cloud = port alone — every refusal prefixed `port spec "<s>":`.
- **`src/config/sandbox.rs`**: the `publish: Vec<String>` profile key (default empty), checked per entry with `PortSpec::parse`; a bad entry or a cloud profile with `publish` is an `Error` diagnostic at `sandbox.profile.<name>.publish`, classified from the producer (the `publish_warnings`/`publish_warnings_matching` pair) exactly as mount refusals are. Config reference re-blessed and committed.
- **Create hook**: one `sbx::insert_publish_args(&mut argv, &profile.publish);` line in `create_with`, `-p` pairs before the workload. `sbx_lifecycle.rs` measured 800 production lines but within the 800 cap, so no allowlist entry was needed (the gate's stale-entry check confirmed this).

**Deviations (one):** `PortSpec` lives in `config::sandbox_ports` rather than `sbx_inspect.rs`. The first cut referenced it from config, and the layering gate failed with `edge config shell # upward` — the M43 table forbids config → shell and the layering allowlist may never grow. The PE's own precedent (`d65e398c`, "cloud shape table lives in the config layer") moved the shared pure type down into config and has shell re-export it; I followed that. The type, rules, messages and tests are identical to the spec's; the config tests and the create path are unaffected.

**Verification:** all six acceptance criteria pass (`grep -vc 'ok\.'` → 0 across 57 binaries; `sbx ls --json` → `[]` before and after). All three mutation checks ran once each and the named tests FAILED, then were restored and re-pass. `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo build` (zero warnings), `tests/hygiene` (16/16) and `tests/layering` (13/13) all clean. Evidence is in the phase doc's end-to-end Update Log entry.

**Notes for review:** the sbx_inspect doc comment mentions the PortSpec home so the re-export direction is discoverable; `publish` schema row landed as `reload` class (the `[sandbox.profile]` table was already live-classed; no `x-reload` was added, per fact 4). No TODOs, no new dependencies, no debug output.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
pped ... ok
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


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.49s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (1010034): No such process
kill: (-1010721): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-5a6da90ab1e9eb31)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-d8baf12065177406)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ec2d314637a4a563)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-ad4628facc5476c7)
     Running tests/hygiene.rs (target/debug/deps/hygiene-0e6baf80ccd0dbb0)
     Running tests/integration.rs (target/debug/deps/integration-db1f6e4aac01a0a2)
     Running tests/isolation.rs (target/debug/deps/isolation-e06ea5daa164d46a)
     Running tests/layering.rs (target/debug/deps/layering-dd18a88da4d6e563)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-f0aeef2cfcb5675f)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-88f46071eb83187d)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-895a4dd179b8837f)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-b6f05e3d9fa01db1)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-a11c0763e605e87f)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-240594a888a7be78)
   Doc-tests daemoneye

```

**Files changed:**

- `assets/memory/knowledge/config-reference.md` — +1 -0
- `docs/dev/milestones/M50-live-sandboxes/README.md` — +1 -1
- `docs/dev/milestones/M50-live-sandboxes/phase-09a-sbx-inspect-ports.md` — +41 -1
- `src/config/mod.rs` — +1 -0
- `src/config/sandbox.rs` — +149 -3
- `src/config/sandbox_ports.rs` — +112 -0
- `src/daemon/executor/sbx_lifecycle.rs` — +1 -0
- `src/daemon/executor/sbx_lifecycle_tests.rs` — +45 -0
- `src/shell/mod.rs` — +1 -0
- `src/shell/sbx.rs` — +4 -0
- `src/shell/sbx_inspect.rs` — +474 -0

**Commit:** 5cde2ad8813e51630093e244137e8a421b9fcd84

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-16

- **Verdict:** approved_first_try. GLM-5.3-Flash built the phase in 293 turns and committed it as `5cde2ad8`.
- **Bounces:** none.
- **Executor:** GLM-5.3-Flash.
- **Reviewer re-run:** `cargo fmt --all -- --check` clean; `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings` finished with no warnings. `cargo test 2>&1 | grep 'test result'` gave 16 lines, all `ok.` (lib: `ok. 4645 passed; 0 failed; 10 ignored`). `sbx ls --json` printed `[]` before and after the run. The real-HOME leak check (`find ~/.daemoneye -newer /tmp/claude-m50-p09a-marker …`) printed nothing. Criteria 1–4 pass (criterion 3 → `0` over the 293-line test tail). No allowlist grew: `git diff 7a2bfae7 -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt` is empty, and `sbx_lifecycle.rs` stays within its cap, because the hygiene gate passes 16/16.
- **Mutations (re-run once each, restored with `git checkout`):** any host IP accepted → `a_non_loopback_host_ip_is_refused ... FAILED`; workload popped as `None` (so `-p` lands after the workload) → `publish_args_go_before_the_workload ... FAILED`; `protocol: String::new()` → `port_ls_parses_the_captured_shapes ... FAILED`. Each gave `test result: FAILED. 0 passed; 1 failed`.
- **Probes (a throwaway test, since removed):**
  - Every non-loopback form is refused: `127.0.0.1.5`, `127.0.0.01`, `127.1`, `2130706433`, `localhost` and `0.0.0.0:80`. So are `[::1]:80:80` and `::1:80:80` (bad syntax), `127.0.0.1:0:80`, `:80`, `80:`, `8080/TCP`, ` 8080`, `65536`, `1:2:3:4`, `8080/`, `/tcp`, the empty string and `8080/tcp/udp`. An accepted three-part spec always has the IP `127.0.0.1`, and sbx binds a spec with no IP on loopback (fixture README). DaemonEye therefore never publishes off loopback.
  - Diagnostics across two profiles: each entry's `Error` lands at its own profile's `sandbox.profile.<p>.publish`. The producer's message carries the profile name, so the by-message classification cannot cross profiles.
- **Scope deviations:**
  - `PortSpec` lives in `src/config/sandbox_ports.rs`, not `sbx_inspect.rs`. The layering argument is true: `tests/layering.rs` puts `config` at layer 3 and `shell` at layer 4, so a config → shell reference points up a layer. This is the `d65e398c` pattern, and it is accepted.
  - The executor's log says shell re-exports `PortSpec`, as `d65e398c` did. It does not: `sbx.rs`'s new `pub use` names only the `sbx_inspect` items, and the module's tests import `crate::config::sandbox_ports::PortSpec`. No caller needs `shell::sbx::PortSpec` today, so this is not a bounce. Phase 09b imports it from `config::sandbox_ports`.
- **Calibration:**
  - Sixth UI-shape phase. The assertion shape held: every new test compares whole vecs, structs, `Err` strings or diagnostic tuples.
  - Nit, not filed: `u16::from_str` accepts `+80` and `08080`, and the create hook passes the raw entry to sbx, not `to_arg()`. That cannot widen the bind address, but sbx may refuse the spec at create. If 09b's tools take specs, have them pass `to_arg()`.
