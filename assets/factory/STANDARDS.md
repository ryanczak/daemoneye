# Engineering standards

What every phase is held to, whoever writes it. The reviewer checks the work against this list and the phase doc.

## Definition of done

- Everything in the phase doc's `## Spec` is done, and each acceptance criterion holds.
- The gates pass: the format, build, lint and test commands in `.daemoneye/factory.toml`. The build gives no new warning.
- New behaviour has tests that fail without it.
- What the phase ships was run for real where that is possible, and the report gives the output, copied from the command.
- No debugging code, no commented-out code, and no `TODO` without a phase that takes it up.

## Code

- Handle each error or pass it on. Production code does not crash on bad input, and does not hide a failure.
- Check what comes from outside: a person's input, files, the network. Inside the program, rely on what is already checked.
- Change what the phase asks for, and nothing else. Prefer an existing file and an existing helper to a new one.
- Add an abstraction when several callers need it, not before.
- Follow the language's usual style and names. Comment only what the code cannot say: why it is so.
- Never write a password, a key or a token into the repository.

## Tests

- A test's name says what holds: `an_empty_list_is_refused`, not `test2`.
- Cover the ordinary case, the limits, and the inputs that must be refused.
- Tests need no network, no order and no waiting for the clock. They write only in a temporary directory.
- Never weaken or delete a test to make the gates pass.

## What needs a person

Stop and report a blocker, rather than decide it alone, when the work needs:

- a new dependency that the phase doc does not name;
- a change to this file, to `WORKFLOW.md` or to the architecture doc;
- something that the milestone or the architecture speaks against.
