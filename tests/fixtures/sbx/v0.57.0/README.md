# sbx v0.57.0 — captured output

This is verbatim output of the real `sbx` CLI (v0.57.0, Linux x86_64), captured on 2026-12-17 for M50 phase 13a.

- Paths were changed in two ways only: the home directory became `/home/user/`, and the scratch directory became `/tmp/scratch/`.
- The probe sandboxes were named `m57-probe-*`, and every secret was a dummy value. Probes, secrets, rules and the template were all removed afterwards.
- `sbx ls --json` and `sbx secret ls --json` read empty afterwards.
- The sbx daemon was restarted onto v0.57.0 first (`sbx daemon restart`). The upgraded CLI refuses to talk to an older daemon without an interactive restart prompt.

## Local set (the same commands as `../v0.56.0/`, with `m57-probe-*` names)

| File | Command | Exit |
|---|---|---|
| `version.txt` | `sbx version` | 0 |
| `daemon-status-running.txt` / `.json` | `sbx daemon status [--json]` | 0 |
| `diagnose-daemon-running.json` | `sbx diagnose --json`: 17 pass, 4 skip | 0 |
| `ls-empty.json` / `ls-one.json` / `ls-stopped.json` | `sbx ls --json` (none / `m57-probe-a` running / the same, stopped) | 0 |
| `create-stdout.txt` / `create-stderr.txt` | `sbx create --name m57-probe-a --no-progress --pull missing --memory 1g --cpus 1 --deny-network example.com shell` | 0 |
| `create-q-stderr.txt` | the same with `-q` | 1 |
| `policy-log-one-blocked.json` | `sbx policy log m57-probe-a --json` after a request to each of `example.com` (denied by the local rule) and `example.org` (default deny) | 0 |
| `kit-validate-*` | as in v0.56, against `kits/` (a copy of `../v0.56.0/kits/`) | as v0.56 |
| `create-undeclared-kit-arg-stderr.txt` / `create-missing-kit-stderr.txt` | as in v0.56 | 1 |
| `secret-ls-empty.json` | `sbx secret ls --json` with nothing stored | 0 |
| `secret-ls-sandbox.json` | `sbx secret ls --sandbox m57-probe-orphan --json`: one service secret (`github`) and one custom secret (env `DE_TEST_KEY`, target `httpbin.org`), both dummy values | 0 |
| `volume-ls-empty.json` | `sbx volume ls --json` | 0 |
| `rm-missing-stderr.txt` | `sbx rm --force m57-probe-nonexistent`: still says `not found`, which the teardown reads | 1 |

## The M50 sets (the commands of `../v0.56.0/` § Inspect and ports, § Environment, § Templates, § Clone)

| File | Command | Exit |
|---|---|---|
| `inspect.json` / `inspect.txt` | `sbx inspect m57-probe-a [--json]` | 0 |
| `port-ls-empty.json`, `port-ls-one.json`, `port-ls-two.json`, `port-ls-after-unpublish.json` | `sbx port ls m57-probe-a --json` | 0 |
| `port-publish-stdout.txt` / `port-publish-fixed-stdout.txt` / `port-unpublish-stdout.txt` | as in v0.56 | 0 |
| `port-publish-repeat-stdout.txt` / `port-ls-after-repeat.json` | `sbx port publish m57-probe-a 8080` a second time: the same host port is reused (new in v0.57) | 0 |
| `inspect-with-ports.json` | `sbx inspect --json` with two ports | 0 |
| `port-publish-bad-spec-stderr.txt` / `inspect-missing-stderr.txt` | as in v0.56 | 1 |
| `exec-workdir-missing-stderr.txt` | `sbx exec -w /nonexistent-dir … pwd` | 127 |
| `exec-user-missing-stderr.txt` | `sbx exec -u nosuchuser … id`: now **empty**; the `user nosuchuser not found` line moved to stdout | 126 |
| `stop-stdout.txt`, `template-save-stdout.txt`, `template-rm-stdout.txt`, `create-template-missing-stderr.txt` | as in v0.56 | as v0.56 |
| `template-ls-one.json` / `template-ls-kit-src.json` | `sbx template ls --json`, filtered to the saved template and to one `sbx-kit-src` entry | 0 |
| `create-clone-stdout.txt` | `sbx create --clone … shell <repo>`: stdout now holds only the sandbox name; the `info:` and `✓ workspace` lines moved to stderr | 0 |
| `create-clone-not-repo-stderr.txt` / `rm-clone-stderr.txt` | as in v0.56; `Removed sandbox <n>` moved from stderr to stdout | 1 / 0 |

## What changed from v0.56

- **The parsed shapes are the same.**
  - The JSON keys of `inspect`, `port ls`, `policy log`, `kit validate`, `secret ls`, `diagnose`, `daemon status` and `template ls` are unchanged.
  - `ls --json` gains `effective_working_dir` on every entry. A stopped entry now also carries `cpus`, `memory` and `memory_mib`.
- **Some human-readable lines moved between stdout and stderr.** This affects `exec -u`, `create --clone` and `rm`; see the table above. Exit codes are unchanged, and DaemonEye reads only exit codes and the `not found` of `rm`.
- **`exec -w`** on a missing directory prints its `chdir to …` line once, not twice.
- **Cloud size: `--type`.**
  - `sbx create --help` says `--type string  Cloud sandbox type: included, micro, small, medium, large, xl (cloud only; cannot be combined with --cpus or --memory)`, and also `Use --type included for the allocation provided by your account, or select a paid shape by name`.
  - `--ttl` also accepts `none`, which needs `--on-timeout stop`. DaemonEye keeps a deadline and `--on-timeout delete`.
- **`sbx --cloud ttl [+DURATION] SANDBOX [--json]`** inspects or extends a cloud sandbox's TTL. This is not adopted in M50; it is a follow-up.
- **The credentials directory.** Local sandboxes now refuse mounts that overlap the credentials bindings directory (`~/.config/sbx`). DaemonEye's `refused_mount` already refuses it.

## Measured on v0.57.0

- **The local live contract holds.** `tests/sbx_live.rs` passed with only its version pin moved to `v0.57.0`: `2 passed` in 15 s.
- **Local custom-secret injection still fails.**
  - A sandbox-scoped `set-custom` secret for `httpbin.org` reached the server as its placeholder (`Authorization: Bearer sbx-cs-…`), with the host allowed by `sbx policy allow network`.
  - New in v0.57: a placeholder in a header outside the substituted set (`Authorization`, `X-Api-Key`, `Api-Key`, `X-Auth-Token`, `Private-Token`, `X-Goog-Api-Key`, `DD-API-KEY`) makes sbx print a hint naming that set.
- **Not re-captured:** the cloud set. The cloud live contract covers it at the 13a review; it bills.
