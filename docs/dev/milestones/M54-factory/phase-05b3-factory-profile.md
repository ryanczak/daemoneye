# Phase 05b3: The factory's profile

**Milestone:** M54 Factory foundations
**Status:** in-progress
**Depends on:** phase-05b2
**Estimated diff:** ~450 lines, half tests
**Tags:** language=rust, kind=feature, size=s

Architect-written: it is a profile, a kit and wiring (PE, 2026-12-28). The review is independent.

## Goal

With `[sandbox] enabled` and nothing else configured, a run's checks build a Rust repository in their sandbox, and the second build does not start from the beginning.

## Measured (2026-12-29, sbx v0.57.0, DaemonEye itself, 8 CPUs)

| What | Result |
|---|---|
| Create with the kit (gcc, libc6-dev, Rust) | 36 to 41 s |
| `cargo test --no-run` with 4 GiB | the compiler is killed; there is no swap |
| The same with 8 GiB | passes, with a peak of 5.9 GiB |
| build, clippy, `test --no-run`, dependencies there but nothing built | 98 s, 89 s, 167 s |
| The same in a new sandbox, with the cache | 15 s, 33 s, 34 s |
| The whole `cargo test` | 536 s; 5545 pass, 4 fail |
| The cache's build output | 20 GB after two toolchains, of which 5.2 GB from the first |

- A kit's own network policy holds while it installs and afterwards. DaemonEye's rules for a local sandbox come only after the create.
- The newest stable Rust has lints that DaemonEye's code fails with `-D warnings`. The checks of a repository without a `rust-toolchain.toml` change with Rust's releases.
- Two of the four failures need `sbx` on the `PATH`. Two need `target/` in the checkout.

## Behaviour

1. **The profile `factory`** needs no definition. The built-in one has the kit `daemoneye-factory`, 8 GiB, and the operator's proxy. A `[sandbox.profile.factory]` in the configuration stands for it whole.
2. **The kit `daemoneye-factory`** installs gcc, libc6-dev and Rust with clippy and rustfmt, and puts `cargo` on the `PATH`. Its argument `toolchain` is `stable` by default. While installing it allows the Debian and Rust hosts, and afterwards the registries of the four presets. It is daemon-owned: restored at each start, and neither `write_kit` nor `delete_kit` touches it.
3. **The build cache.** A local sandbox for checks has `<workspace_root>/.cache/<repository>-<hash>/checks` at `/cache`, writable, and the environment that brings cargo, Go, pip and npm there. A profile's own `env` goes before it. A cloud profile gets none, and neither does one with a mount of its own there.
4. **Its size.** `[factory.sandboxes] cache_max` (40 GiB) is looked at before a sandbox opens; a cache that holds more is emptied whole. `"0B"` means no cache.
5. **A problem with the cache never stops a run:** it is logged, and the build is a slow one.
6. **The code under review writes in the cache.** The host follows no link in it and runs nothing from it. The executor does not get it (05b4).

## Scope

- `src/config/sandbox_factory.rs` (new), `sandbox_chat.rs`, `factory.rs`, `kits.rs`, `seeds.rs`, `mod.rs`; `assets/kits/daemoneye-factory/kit.yaml` (new); the generated `config-reference.md`
- `src/daemon/factory/cache.rs` (new), `pool.rs`, `sandbox.rs`, `role_runner/gates.rs`, and their tests
- `src/skills/install/git_tests.rs`, `pool_tests.rs`: the tests that needed `target/` or `sbx`
- `tests/factory_sandbox_live.rs`, `CLAUDE.md`

## Spec

1. **Profile and kit** — built in, seeded, daemon-owned.
2. **Cache** — place, size, mount, environment.
3. **Evidence** — tests, mutations, the live check, the four gates.

## Acceptance criteria

- [ ] The four gates pass.
- [ ] With no profile configured, the create has the kit, 8 GiB and the cache (`the_built_in_profile_needs_no_configuration`).
- [ ] The live check passes on the installed `sbx`: the Rust preset's gates pass on a crate with a dependency, and a second sandbox does not build the dependency again.
- [ ] Mutations, each red: the size check; following a link while emptying; the cloud profile's exception; the built-in fallback of `factory_profile`; the refusal to write the kit.
- [ ] No test calls the real `sbx`.

## Out of scope

- The executor's sandbox and its own cache (05b4). A cloud profile for the factory: the person defines it, and can name the kit in its `mixins`.
- A `rust-toolchain.toml` for DaemonEye itself: for phase 12 and the PE.

## Update Log
