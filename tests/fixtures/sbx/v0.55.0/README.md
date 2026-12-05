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

## Secrets (captured 2026-12-03, for phase 03)

Dummy values only; probe sandbox names `de-probe-*`. The host has no
keychain, so sbx warns and stores secrets on disk.

| File | Command |
|---|---|
| `secret-ls-sandbox.json` | `sbx secret ls --sandbox de-probe-orphan --json`: one service and one custom secret scoped to a sandbox that does not exist |
| `secret-ls-empty.json` | `sbx secret ls --json` with nothing stored |
| `secret-ls-global.json` | `sbx secret ls -g --json` with one global custom secret (value prefix replaced by the dummy's): a global entry's `scope` is `global` |

Measured:
- **Scoping before create works.** `printf … | sbx --no-input secret set github --sandbox <name> -f`
  exits 0 when `<name>` does not exist yet. So does
  `printf … | sbx --no-input secret set-custom --sandbox <name> --host <h> --env <VAR> --value-stdin`,
  and `sbx secret set <service> --sandbox <name> --command '<abs path> …' -f`
  (sbx runs the command once to verify it: `✓ command resolved successfully`).
  A command secret lists as an ordinary `service` entry.
- **What the sandbox sees.** A custom secret set before create shows up in
  the sandbox's environment as its placeholder (`DE_TEST_KEY=sbx-cs-…`).
  The value never appears in `env`.
- **Values leak partially in sbx's own output.** `ls --json` gives a
  service secret's `secret` as `(stored)`, but a custom secret's as its
  first six characters plus asterisks (`dummy-************`). `secret rm`
  prints a table with the same prefix on stdout. DaemonEye must never print
  or log the `secret` field or `secret rm`'s stdout.
- **`sbx rm <sandbox>` removes that sandbox's scoped secrets.** A
  sandbox that was never created leaves its scoped secrets behind. They are
  removed with `sbx --no-input secret rm <service> --sandbox <name> -f`
  and `sbx --no-input secret rm --placeholder <ph> --sandbox <name> -f`.
  Removing a secret that is not there exits 0 and prints nothing.
- `set-custom` prints the generated placeholder on stdout:
  `Created custom secret <placeholder> for target <host> env <VAR> (<scope>)`.

## Cloud secrets and create (captured 2026-12-04, for phase 04)

Dummy values only; probe names `de-probe-c4` / `de-probe-c5`. The local
sbx daemon was **stopped** throughout: every `--cloud` command below
works without it.

| File | Command |
|---|---|
| `cloud-secret-ls-sandbox.json` | `sbx --cloud secret ls --sandbox de-probe-c4 --json` with one custom secret: **no `custom_secrets` key** — a custom secret is a `secrets` entry with `secret_type: "custom"`, `hosts`, `header`, `format`, `env`, `placeholder`, and a `name` (`api-example-com`, derived from the host). **No `secret` value field.** |
| `cloud-secret-ls-service.json` | the same with one service secret (`github`): `secret_type: "token"` |
| `cloud-secret-ls-global.json` | `sbx --cloud secret ls -g --json` with nothing global: `{"secrets": []}` |
| `cloud-secret-rm-placeholder-stderr.txt` | `sbx --cloud --no-input secret rm --placeholder <ph> --sandbox <n> -f` (exit 1): `--placeholder` is refused in cloud |
| `cloud-secret-rm-missing-stderr.txt` | `sbx --cloud --no-input secret rm <name> --sandbox <n> -f` for a secret that is not there (exit 1 — local exits 0) |

Measured:
- **Secrets before create work in cloud.** `printf … | sbx --cloud --no-input secret set-custom --sandbox <n> --host <h> --env <VAR> --value-stdin`
  and `printf … | sbx --cloud --no-input secret set github --sandbox <n> -f`
  both exit 0 for a name not yet created. The created sandbox sees
  `VAR=sbx-cs-…`; the value is in no variable.
- **`sbx --cloud rm -f <n>` does NOT remove the sandbox's scoped
  secrets** (local `rm` does). They are removed by name:
  `sbx --cloud --no-input secret rm <name> --sandbox <n> -f` (exit 0), for
  a custom secret too (its listed `name`).
- **Cloud create with local kits.** `sbx --cloud create --name <n> --ttl 10m --on-timeout delete --cpus 1 --memory 2g --no-progress --kit <abs path to assets/kits/daemoneye> --kit <abs path to argkit> --kit-arg argkit.scripts_dir=/de/x --deny-network example.org shell`
  exit 0 in 50 s (it uploads the kits and builds a template; progress
  still goes to stderr). The mixins' `user: "0"` install steps ran:
  `/de/scripts` and `/de/x` exist, owned by `agent`. `exec` runs as
  `agent`.
- **Cloud create flags.** `--pull` does **not** exist with `--cloud`.
  `--cpus` is an integer, and with `--memory` it must name a billable
  shape: micro (1 vCPU / 2048 MiB), small (2 / 4096), medium (4 / 8192),
  large (8 / 16384), xl (16 / 32768). `--allow-network` /
  `--deny-network` are create flags.
- **Network.** With `--deny-network example.org` and no allow rule,
  `curl https://example.org` failed (000) and `https://example.com` gave
  200.
- **`cp`.** Cloud copies do not preserve permissions (`sbx --cloud cp --help`).


## Cloud shells, signals, cp and rm (captured 2026-12-04, for phase 04b)

Probe sandbox `de-probe-sig` (`--cpus 1 --memory 2g --ttl 10m --on-timeout
delete --deny-network '**' shell`, no kits, created in 6 s), local sbx
daemon stopped throughout.

| File | Command |
|---|---|
| `cloud-rm-missing-stderr.txt` | `sbx --cloud rm -f <n>` for a name that is not there (exit 1): `not found`, as local |
| `cloud-stop-missing-stderr.txt` | `sbx --cloud stop <n>` for a name that is not there (exit 1) |

Measured:
- **The tagged shell works in cloud.** `sbx --cloud exec -it -e
  DE_SHELL=<tag> <n> bash` under a PTY gives a prompt as `agent`.
- **The in-VM signal script works in cloud**, run as `agent` with `sbx
  --cloud exec <n> sh -c "$VM_SIGNAL_SCRIPT" vmsig <tag> <OP>`: FIND reads
  the tagged bash, STOP leaves it `T`, CONT `S`, HUP ends it (the PTY
  client exits), and FIND afterwards prints `no-shell` (exit 3). Two
  defects showed up:
  - **STOP/CONT never reach the foreground job (local too).** The VM's
    `sh` is dash, and dash's `kill` rejects `--`:
    `kill -STOP -- "-$fg"` prints `kill: Illegal number: -`, so only bash
    stops and a running `sleep 300` stays `S+`. The form
    `kill -STOP "-$fg"` works: the job goes `T+`, then `S+` after CONT.
  - **Stderr noise in cloud.** `exec` runs as `agent`, so the redirect
    `< "$p/environ"` fails for root's processes, and the shell reports it
    before the trailing `2>/dev/null` applies (one `cannot open
    /proc/<pid>/environ: Permission denied` line per process, ~46). Stdout
    and the exit code are unaffected.
- **`cp` drops the mode.** A `0700` script copied with `sbx --cloud cp`
  arrives `-rw-r--r--` owned by `agent`, and running it fails with
  `Permission denied` (126). Run `chmod 700` inside the sandbox after the
  copy (exec runs as `agent`, the file's owner).
- **`rm`.** `sbx --cloud rm -f <n>` exits 0 with `Removed sandbox <n>` on
  stdout. Removing it again gives `error: sandbox '<n>' not found` (exit 1).

## The live cloud contract (M45 04d, 2026-12-04)

Measured by `tests/sbx_cloud_live.rs`:
- **sbx reads its sign-in from `$HOME`, not the XDG variables.** With
  `HOME` set to a temp dir, `sbx --cloud ls --json` says `not signed in
  to Docker`, even with `XDG_CONFIG_HOME` / `XDG_STATE_HOME` /
  `XDG_DATA_HOME` / `XDG_CACHE_HOME` / `DOCKER_CONFIG` pointing at the
  real dirs. sbx creates `~/.config/sandboxes`,
  `~/.config/com.docker.sandboxes`, `~/.local/state/sandboxes`,
  `~/.local/share/sandboxes` and `~/.cache/sandboxes` under whatever
  `HOME` it is given. The live test therefore puts a `sbx` wrapper first
  on `PATH` that runs the real sbx with the real `HOME`.
- **The cloud policy log lags.** After an allowed fetch of
  `https://example.com` from a cloud sandbox, one run's `policy log
  <n> --json` showed no entry for 30 s. The next run listed both
  `example.com:443` (allowed) and `example.org:443` (blocked, `curl`
  exit 56) within 60 s, both with `vm_name` set to the sandbox's `sbx_…`
  id.
- **After `rm`, the account log is empty.** Once the sandbox is removed,
  `sbx --cloud policy log --json` gives `{"allowed": [], "blocked": []}`.

## `diagnose` and `--static-mcp` (M45 05, 2026-12-04)

| File | Command |
|---|---|
| `diagnose-daemon-stopped.json` | `sbx diagnose --json` with the daemon stopped. Exit 1, `summary` `{"pass":11,"warn":0,"fail":1,"skip":8}`: `Daemon` fails `not reachable`, and four checks are skipped as `Skipped: Daemon failed` |
| `diagnose-daemon-running.json` | the same with the daemon running. Exit 0, `{"pass":16,"warn":0,"fail":0,"skip":4}` |

The home path in both captures is rewritten to `/home/user`.

Measured:
- **`diagnose` is read-only.**
  - It never starts the daemon: `daemon status` is `stopped` before and
    after.
  - It takes 0.64 s with the daemon stopped.
  - The exit code is 1 when any check fails, otherwise 0.
  - The JSON is `{version, summary: {pass, warn, fail, skip}, checks:
    [...]}`. Each check has `id`, `name`, `status`
    (`pass`/`warn`/`fail`/`skip`), `message`, `detail` and `hint`.
- **`--static-mcp none` (local).**
  - `sbx create … --static-mcp none … shell` succeeds in 4 s.
  - `sbx inspect --json` then shows `"mcp_mode": "static"`.
  - A create without it shows `"mcp_mode": "dynamic"`, `"static": []`.
    Dynamic means servers registered with `sbx mcp add` can be loaded
    into the running sandbox later (`sbx mcp load`).
  - Both modes keep `mcp_gateway: true` and set `MCP_GATEWAY_URL` in
    the VM.
  - `sbx create --help` says `none` is for local sandboxes only.
  - Not measured: the effect with a registered server. Registering one
    would change the operator's global sbx config.

## Local custom-secret injection (measured 2026-12-04, M45 live close)

- **What was measured.** A sandbox-scoped custom secret for
  `httpbin.org`, set before or after create, with or without
  `--header X-Api-Key`, with a TCP or an HTTP (`--method ANY`) allow
  rule. In every case a local sandbox's HTTPS request to the host
  carried the **placeholder**, not the value.
- **What the policy log showed.** Every request was
  `proxy_type: "forward"`.
- **Cloud, by contrast.** In a cloud sandbox the same secret, set with
  `--header`, was put on the request: httpbin received the value.
- **Not yet ruled out.** Every local `set-custom` warned "no keychain
  detected; this secret will be stored on disk" (no keyring session in
  the measuring shell). Re-measure with the keyring unlocked.
- **Re-measured from the PE's terminal (2026-12-04).** Still the
  placeholder. That session printed the same "no keychain detected"
  warning, so sbx sees no keychain on this host in either session. A
  secret set after create is never put in the sandbox's `env`, not even
  after a restart. Local custom-secret injection does not work here on
  v0.55.0; `set-custom` is marked EXPERIMENTAL.
- **Ruled out the same day.**
  - **Keyring:** with `gnome-keyring` running and unlocked, the warning
    is gone, but the placeholder still arrives. The warning means
    nothing owns `org.freedesktop.secrets` on the session bus; then sbx
    stores secrets under `~/.config/com.docker.sandboxes/`.
  - **TCP rule:** with an HTTP `--method ANY` rule the log reads
    `rule: "l7-required"`, so the proxy decrypts the request, and still
    sends the placeholder.
  - **Sandbox scope:** a global custom secret (no `--sandbox`) behaves
    the same.
