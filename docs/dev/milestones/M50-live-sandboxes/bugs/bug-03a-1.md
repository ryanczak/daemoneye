# Bug 1 on phase-03a: the sandbox panel shows the profile line twice, and no test pins the panel's lines

**Severity:** major
**Status:** fixed (8707860b, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/cli/commands/stream_prompts_sandbox.rs`, `sandbox_prompt_lines`, lines 15–20:

```rust
pub(super) fn sandbox_prompt_lines(profile: &str, lines: &[String]) -> Vec<String> {
    let mut out = vec![format!("\n  ⧉ AI wants to open a shell in a new sandbox\n")];
    out.push(format!("    profile: {profile}\n"));
    out.extend(lines.iter().map(|l| format!("    {l}\n")));
    out
}
```

The `lines` a `SandboxShellPrompt` carries come from `sandbox_shell_lines` (`src/config/sandbox_shell_lines.rs`), whose first line is already `profile: <profile_name>` (edit 1, and the test `sandbox_shell_lines_name_every_grant_in_order` pins it). The panel therefore commits:

```
  ⧉ AI wants to open a shell in a new sandbox
    profile: p
    profile: p
    workload: shell
    …
```

No test calls `sandbox_prompt_lines` (`grep -rn sandbox_prompt_lines src` finds only the definition and the one call in `handle_sandbox_shell_prompt`, line 80), although its doc comment (line 13) says "The tests pin every line".

## What should happen

Phase doc, edit order step 4: "the header `\n  ⧉ AI wants to open a shell in a new sandbox\n`, then each line indented four spaces". The panel adds no line of its own between the header and the lines. Fact 9: "Use `assert_eq!` on the line vectors and on the panel lines".

## Root cause

`sandbox_prompt_lines` pushes its own `profile:` line (line 17) on top of the builder's, and because the panel's lines have no test, the duplicate was never seen.

## Definition of done

- [ ] `grep -c '"    profile: {profile}' src/cli/commands/stream_prompts_sandbox.rs` prints `0`. Today it prints `1`.
- [ ] `grep -rqE "fn the_sandbox_panel_shows_each_line_once\b" src/ || echo missing` prints nothing. Today it prints `missing`.
- [ ] That test, in `stream_prompts_sandbox.rs`'s tests, `assert_eq!`s `sandbox_prompt_lines("p", &sandbox_shell_lines("p", &SandboxProfile::default(), None))` to exactly the header followed by `"    profile: p\n"`, `"    workload: shell\n"`, `"    network: none (no host is reachable)\n"` and `"    the sandbox is removed when the shell closes\n"` (five elements in all).
- [ ] `cargo test --lib the_sandbox_panel_shows_each_line_once 2>&1 | grep 'test result: ok. 1 passed'` prints one line.
- [ ] Mutation: put the `profile:` push back. The new test FAILS.
