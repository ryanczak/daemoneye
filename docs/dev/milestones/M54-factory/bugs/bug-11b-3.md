# Bug 3 on phase-11b: the security model says that who writes the code cannot change what the gates build with, and that code can

**Severity:** major
**Status:** fixed
**Filed:** 2026-12-30

## What's wrong

`docs/security.md` § The software factory, new in this phase: "A repository's runs share its build caches. The checks have one of their own, so who writes the code cannot change what the gates build with."

The gates run the code that the executor or the architect wrote: its build scripts and its tests. They run it with the checks' own cache, which is writable and stays for the next gates of every run of that repository:

- `src/daemon/factory/cache.rs`, `into_profile`: the mount at `/cache` has `writable: true`, and `CARGO_HOME`, `CARGO_TARGET_DIR`, `GOMODCACHE` and the others are in it.
- `gates_in_sandbox` (`src/daemon/factory/role_runner/gates.rs`) opens that sandbox with `Part::Checks`, and the reviewer's commands run in it too.
- `tests/factory_sandbox_live.rs` relies on it: its warm build finds what the cold one left.

So a `build.rs` can change an unpacked dependency's source or a built artifact in `/cache`, and later gates build with that. The module's comment has both sides in one paragraph: "The code under review writes here", then "who writes the code cannot reach the one of the checks".

## What should happen

The security model does not name a protection that is not there. A cache of its own keeps the checks' from the executor's and the architect's *commands*. It does not keep it from the code that they write, once the gates or the reviewer run that. A person who does not trust the code should learn that a passed gate leans on a cache that earlier code could write, and that `cache_max = "0B"` turns it off.

## Root cause

The text takes a separate directory for a separate trust. What writes the cache is the code that runs in the sandbox, whichever role wrote it.

## Definition of done

- [x] `grep -c 'cannot change what the gates build with' docs/security.md` prints 0, or the code makes it true. (At review: 1.)
- [x] The section says that code under review can write the checks' cache when the gates or the reviewer run it, and that later gates use it.
- [x] The comment of `src/daemon/factory/cache.rs` does not contradict itself.
