# Phase 09a — sbx-inspect-ports: `inspect` and `port` argv and parsers, and the profile's `publish`

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16 (facts checked against `696af2bf`)
**Depends on:** none
**Estimated diff:** about +350 lines: one new pure module, one config key with its check, one create hook, about twelve tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).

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
