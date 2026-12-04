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

## Kits (captured 2026-12-03, for 02a/02b)

The kits these were run against are in `kits/`. Paths are shown as
`/home/user/.daemoneye/kits`.

| File | Command |
|---|---|
| `kit-validate-valid.json` | `sbx kit validate ./daemoneye --json` (exit 0, stderr empty) |
| `kit-validate-invalid-arg.json` / `-stderr.txt` | `sbx kit validate ./argkit --kit-arg scripts_dir='bad path' --json` (exit 1) |
| `kit-validate-undeclared-arg.json` | `sbx kit validate ./daemoneye --kit-arg nosuch=1 --json` (exit 1) |
| `kit-validate-missing-stderr.txt` | `sbx kit validate ./nonexistent --json` (exit 1, stdout empty) |
| `kit-validate-required-arg.json` / `-stderr.txt` | `sbx kit validate ./reqkit --json` (exit 1): an arg with no default and no `--kit-arg`; with `--kit-arg token_dir=/x` it is valid (exit 0) |
| `kit-validate-schema-error.json` / `-stderr.txt` | `sbx kit validate ./badfield --json` (exit 1): a misspelled top-level field; the error is a build log whose last line names the field |
| `create-undeclared-kit-arg-stderr.txt` | `sbx create … --kit ./daemoneye --kit-arg nosuch=1 shell` (exit 1) |
| `create-missing-kit-stderr.txt` | `sbx create … --kit ./nonexistent shell` (exit 1) |

Measured with these kits:
- **Validation:** `sbx kit validate --offline` refuses a v3 source kit
  ("no kit builder configured"). Online validation needs the sbx daemon
  and takes under a second for a declaration-only mixin.
- **Install hook:** with `--kit ./daemoneye`, the `lifecycle@1` install
  hook (`user: "0"`) leaves `/de/scripts` owned by `agent`. The create
  takes about 4 s and builds nothing.
- **Required args (captured 2026-12-03 for 02d):** a kit whose arg has
  no default validates only when given a value: without one the answer is
  `create-phase kit arg "<arg>" has no resolved value`. A misspelled field
  fails the kit build; the `error` is the whole build log, and its last
  line names the field. Build progress (`KITS … building…`) goes to
  stderr; stdout stays one JSON object.
- **Kit args:** `--kit-arg name=value` and `--kit-arg kit.name=value` both
  work. A local kit's name is its directory's basename. An argument that
  no kit in the composition declares fails the create.
- **Network:** a mixin's `network-policy@1` runtime allow opens its host
  (200) unless the create carries `--deny-network '**'`; with the deny,
  the host still gets 403.
