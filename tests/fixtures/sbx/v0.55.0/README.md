# sbx v0.55.0 — captured output

Verbatim output of the real `sbx` CLI (v0.55.0, Linux x86_64), captured
2026-12-03 for M45. Only the home directory in socket paths was changed
(`/home/user/`).

Every shape DaemonEye parses is the same as v0.54.1 (`../v0.54.1/`). The
differences are:
- `sbx version` ends with ` (build <n>)`;
- `sbx daemon start` runs in the foreground and never returns; use
  `sbx daemon start --detach` (`daemon-start-detach.txt`). This may also
  hold for v0.54.1, which was not checked.

The signed-out error was not re-captured, because that needs a sign-out;
the v0.54.1 file stands.

| File | Command |
|---|---|
| `version.txt` | `sbx version` |
| `daemon-status-running.txt` / `.json` | `sbx daemon status [--json]`, daemon up |
| `daemon-status-stopped.txt` / `.json` | `sbx daemon status [--json]`, daemon stopped (exit 0) |
| `daemon-start-detach.txt` | `sbx daemon start --detach` |
| `ls-empty.json` / `ls-one.json` | `sbx ls --json`, a bare array |
| `create-stdout.txt` / `create-stderr.txt` | `sbx create --name … --no-progress --pull missing --memory 1g --cpus 1 --deny-network example.com shell` (4 s, kit cached) |
| `create-q-stderr.txt` | `sbx create … -q …` (exit 1) |
| `policy-log-one-blocked.json` | `sbx policy log <name> --json` after one denied request |
| `cloud-*` | the same cloud commands as `../v0.54.1/cloud-*`; same shapes |

A new sbx version is checked against the live contract test
(`DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`)
before its fixture directory is captured.
