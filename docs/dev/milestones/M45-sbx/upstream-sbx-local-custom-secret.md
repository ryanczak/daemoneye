# sbx v0.55.0: custom secrets are not injected in local sandboxes (the placeholder reaches the service)

*Filed 2026-12-04 as [docker/sbx-releases#969](https://github.com/docker/sbx-releases/issues/969)
(the PE's request). Related: docker/sbx-releases#873.*

## Summary

A local sandbox sends a custom secret's placeholder (`sbx-cs-…`) to the
target host where the real value should be. That holds for
sandbox-scoped and global secrets alike, for a TCP or an HTTP-level
allow rule, and with or without an OS keychain. The policy log shows
the request went through the forward proxy, and with an HTTP rule
`rule: "l7-required"`, so the proxy decrypted the request. The daemon
log shows no injection attempt and no error. The same kind of secret
**is** injected in a cloud sandbox (`sbx --cloud …`).

## Environment

- `sbx version v0.55.0 4e3a1998da25c1634f14e4c6ddc6ccefc9904449 (build 46441190749.1)`
- Ubuntu 26.04.1 LTS, kernel 7.0.0-44-generic, x86_64
- Signed in; standalone `sbx` (no Docker Desktop)
- Kit: `shell` (resolves to `docker.io/sbx/shell:latest`)
- Keychain: tested both with no Secret Service on the session bus
  ("no keychain detected", so stored on disk) and with
  `gnome-keyring-daemon` 50.0 running and unlocked

## Reproduction

```sh
sbx daemon start --detach
printf 'probe-value' | sbx --no-input secret set-custom \
  --sandbox probe --host httpbin.org --env DE45_KEY --value-stdin
sbx create --name probe --no-progress --pull missing shell
sbx policy allow network --sandbox probe httpbin.org
sbx exec probe sh -c \
  'curl -s -H "X-Api-Key: $DE45_KEY" https://httpbin.org/headers | grep -i api-key'
sbx rm -f probe
```

**Expected:** `"X-Api-Key": "probe-value"`. `X-Api-Key` is in the default
`secret.custom.defaultHeaders`, the value is 11 characters long, and
the request is HTTPS to the configured host.

**Actual:** `"X-Api-Key": "sbx-cs-…"`, the placeholder itself.

## Variants tried (all still send the placeholder)

| Variant | Result |
|---|---|
| Secret set **before** create (as above) | placeholder |
| Secret set **after** create | placeholder; also, `DE45_KEY` is never set in the sandbox's `env`, not even after `sbx stop` + `exec` |
| Explicit `--header X-Api-Key` | placeholder |
| TCP allow rule (`httpbin.org [tcp]`) | placeholder; policy log `proxy_type: "forward"` |
| HTTP allow rule (`--method ANY`, `ANY httpbin.org/**`) | placeholder; request 200, policy log `proxy_type: "forward"`, `rule: "l7-required"` |
| **Global** custom secret (no `--sandbox`) | placeholder |
| No keychain (file store) | placeholder |
| `gnome-keyring` running and unlocked (no "no keychain" warning) | placeholder |
| Run from a different login session/terminal | placeholder |

## Cloud, by contrast

The same flow with `--cloud` works: `secret set-custom --cloud --sandbox
<name> --host httpbin.org --header X-Api-Key …`, then a cloud
sandbox's `curl` to `https://httpbin.org/headers` shows the real value,
and the sandbox's `env` holds no copy.

## Logs

`sandboxd/daemon.log` around the request shows only:
- `POST /sandbox/:name/credentials` (200);
- `mcp: registered gateway credential in secrets store`;
- the proxy setup (`using proxy CA`, `created network proxy`,
  `installed transparent forwarding dialer on virtual network`).

There is no WARN or ERROR about credentials, injection or withheld
credentials. `sbx diagnose` passes.

## Questions

1. Is local custom-secret injection expected to work in v0.55.0, or is
   something more required, such as a credential binding?
2. If a binding or approval is required, could `set-custom` or the proxy
   say so, rather than silently forwarding the placeholder?
