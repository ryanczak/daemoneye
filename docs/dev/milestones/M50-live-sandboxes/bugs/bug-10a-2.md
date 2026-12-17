# Bug 2 on phase-10a: an env diagnostic's severity is read from message text that holds the operator's key, so an invalid name can be downgraded to a Warning

**Severity:** minor
**Status:** fixed (58e27464, architect takeover)
**Filed:** 2026-12-17

## What's wrong

`src/config/sandbox.rs:571-589`, in `diagnostics()`:

```rust
if let Some((profile, key, _)) = env_problems.iter().find(|(_, _, m)| *m == message)
{
    let severity = if message.contains("looks like a secret") {
        Severity::Warning
    } else {
        Severity::Error
    };
```

Every env message interpolates the operator's key, as in `[sandbox] profile.<p> env "<k>": …`. A key that contains the phrase therefore turns its own Error into a Warning. This was measured at review with a temporary test: a profile `web` with `env = { "x looks like a secret" = "v" }` gets these diagnostics:

```
[(Warning, "sandbox.profile.web.env", "[sandbox] profile.web env \"x looks like a secret\": a name is letters, digits and _, not starting with a digit"),
 (Warning, "sandbox.profile.web.env", "[sandbox] profile.web env \"x looks like a secret\" looks like a secret: env values sit in config.toml and in sbx's argv; use [[sandbox.profile.web.secrets]] or env_file")]
```

The first diagnostic should be an `Error`. Because it is a `Warning`, the config loads, and the invalid name reaches `sbx create` as `-e x looks like a secret=v`.

The new code also contradicts what sits beside it:
- `env_warnings`'s doc comment (`sandbox.rs:718`) says "Classification lives here, never in the message text".
- The mount and publish branches above it classify "from the producer's knowledge rather than the message text", because "the other `[sandbox]` messages interpolate operator text".

## What should happen

Goal 2 classes every env, env_file, workdir and user problem as an Error, except the secret-looking-name warning. The class has to come from where the problem is produced (`config::sandbox_env`), not from the rendered text. Whatever key the operator writes, an invalid env name must be an `Error`.

## Root cause

`profile_env_problems` returns `(key, message)` pairs and drops the severity it knew when it built each message. `diagnostics()` then guesses the severity back from a substring.

## Definition of done

- [ ] `grep -cF 'contains("looks like a secret")' src/config/sandbox.rs` prints `0` (prints `1` today).
- [ ] A new test, `an_invalid_env_name_mentioning_a_secret_is_an_error`, in `src/config/sandbox.rs`'s tests, compares the whole `(severity, path, message)` list for `env = { "x looks like a secret" = "v" }`: an `Error` for the name, then the `Warning` for the secret look. `grep -cE 'fn an_invalid_env_name_mentioning_a_secret_is_an_error\b' src/config/sandbox.rs` prints `1` (prints `0` today), and the test passes.
- [ ] `a_bad_env_profile_is_a_config_error`, `a_secret_looking_env_key_is_a_warning` and `a_cloud_profile_with_a_user_is_a_config_error` still pass unchanged.
