# Bug 1 on phase-04b: the run prompt sends the command unmasked

**Severity:** major
**Status:** fixed (e3fa857e, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/daemon/executor/shell_sandbox.rs`, `ask_sandbox_shell`, lines 38–44:

```rust
    let masked: Vec<String> = lines.into_iter().map(|l| mask_sensitive(&l)).collect();
    client
        .send(Response::SandboxShellPrompt {
            id: call_id.to_string(),
            profile: profile.to_string(),
            lines: masked,
            command: command.map(str::to_string),
```

The panel lines are masked, but the new `command` goes into the frame as the model wrote it. A `run_sandbox` call whose command carries a secret, such as `password=…` or a database URL with credentials, sends that secret to the chat pane in the `SandboxShellPrompt` frame. The client prints it as `    command: <command>` (`sandbox_run_prompt_lines`, `src/cli/commands/stream_prompts_sandbox.rs`). The executor's completion note says so itself: "`ask_sandbox_shell` takes it and masks nothing extra". No test sends a command with a secret through the prompt, so the suite is green.

Phase 04a's `SandboxRunReport::render` masks the same command, "so a secret on the command line never reaches the chat pane or the log" (`src/daemon/executor/sandbox_run.rs`). The prompt is the one path that skips the mask.

## What should happen

The phase doc, Edit order step 3: "`ask_sandbox_shell` gains a `command: Option<&str>` parameter, **masked before the send**". The frame's `command` is `Some(mask_sensitive(command))` for a run and `None` for an open, as before.

## Root cause

The new field was added beside the masked `lines` without going through `mask_sensitive`.

## Definition of done

- [ ] A test named `a_run_prompt_masks_its_command` exists in `src/daemon/executor/dispatch_open_shell.rs`'s `run_tool_tests`. It calls `crate::ai::filter::init_masking(&[])`, then drives `run_sandbox` through the module's `run_sandbox_call` harness with the command `echo password=hunter2` and a declining reply. It asserts that there is exactly one `SandboxShellPrompt` frame, that its `command` `assert_eq!`s `Some(crate::ai::mask_sensitive("echo password=hunter2"))`, that the frame's command contains `<REDACTED>`, and that it does not contain `hunter2`. Today `grep -rqE "fn a_run_prompt_masks_its_command\b" src/ || echo missing` prints `missing`.
- [ ] Mutation, run once after the fix: put back the unmasked `command: command.map(str::to_string)`. The new test FAILS. Paste its `test result:` line, then restore.
- [ ] `cargo test` passes, and so do the four gates.
