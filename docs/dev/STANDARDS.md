# Engineering standards

What every change is held to, whoever makes it. The executor gets this text at the start of its step, and the reviewer checks the work against it and the phase doc.

---

## 1. Definition of Done

- [ ] Every task in the phase doc's `## Spec` is done, and every acceptance criterion holds.
- [ ] The gates pass: format, build, lint and test, as `.daemoneye/factory.toml` has them. There is no new warning.
- [ ] New behaviour is covered by tests, as §3 says.
- [ ] Every new test **calls the function that production calls**. A test that drives a copy of production logic is a fake test, even when it passes. If the code is hard to reach from a test, add a seam that production also goes through.
- [ ] What the phase ships was run for real where that is possible: the command, the file that the program loads, the page it draws. The report says what was run and what it printed, and that check could have failed (§1.1).
- [ ] No `TODO`, `FIXME` or `XXX`, unless the phase doc allows one and names the phase that takes it up.
- [ ] No debugging code and no commented-out code.
- [ ] No `.unwrap()`, `.expect()` or `panic!()` in production code. Tests are exempt. See §2.
- [ ] No `unsafe`. Work that needs one is a blocker for the principal engineer.
- [ ] Nothing outside the phase's scope is changed.

### 1.1 A check must be able to fail

If the number you report is also the number you would get when nothing ran, you have verified nothing. So a check by hand has a positive control: something seen in the same session that would have come out differently if the check were not live.

- Start from a state that must give a result. Only then does "nothing was added the second time" say anything.
- Prefer a difference measured in one session to a number from elsewhere.
- Look at the exit status. A command that fails prints nothing and changes nothing, which reads like a pass wherever zero is expected.
- Report only what a command printed. Do not retype, shorten or combine outputs.

---

## 2. Code Quality

### 2.1 Error handling

Errors are split by audience:

- **Programmer / infrastructure failures** → a typed error enum
  (`Result<_, _>` or equivalent). Add a new variant only if no existing one fits.
- **Things the model is supposed to see and adapt to** (failed tool calls, parse
  failures, verifier disagreements) → a structured result value, **not**
  an exception or error. This is a normal outcome, not a programmer mistake.
- **A generic error-wrapping type** is acceptable at binary entry
  points (`main`) where errors propagate to user-visible output. Library code
  uses specific error types.
- **The language's propagation operator** is the default. Never suppress errors
  in production paths. A contextual message is acceptable when the value is set
  at compile-time or the invariant was already proven upstream.
- **Never** silently swallow a `Result` you don't want to ignore — that's how
  bugs hide.

### 2.2 What to write (and not write)

- **No new files unless the phase requires them.** Prefer editing.
- **No premature abstraction.** Three similar lines are better than a generic
  helper. Abstract when the *fourth* caller appears.
- **No error handling for cases that can't happen.** Trust framework guarantees
  and internal invariants. Validate at system boundaries (user input, external
  APIs, the model response), not internally.
- **No feature flags or back-compat shims** unless the phase calls for them.
- **No backwards-compatibility renames.** If a symbol is unused, delete it.
- **No fallbacks for "if X is missing."** Either X is required (fail loud) or it
  has a default (use it). No silent degradation.

### 2.3 Comments

Default: **write no comments.** Add one only when *why* is non-obvious — a hidden
constraint, a subtle invariant, a workaround for a known bug. If removing the
comment wouldn't confuse a future reader, don't write it.

Specifically forbidden: restating what the code does; "used by X" / "added for
Y" references (they rot); TODO/NOTE with no actionable instruction; block
comments above every function. Doc comments on public APIs are fine.

### 2.4 Naming

- Use the language's conventional naming style consistently.
- Test functions describe behavior in present tense
  (`loads_default_when_no_config_present`), not `test1` / `it_works`.

### 2.5 Module layout

- Public API at a single declared entry point per module.
- Internal helpers below public items.
- Unit tests co-located with source; integration tests in a dedicated test directory.
- Grouped imports following the language's conventions.

### 2.6 Dependencies

- **Do not add new dependencies** unless the phase doc authorizes it. Adding a
  dependency is a design decision, not an implementation choice. If you need one,
  **stop, report a blocker**, and wait for principal-engineer authorization.
- **Runtime toolchain binaries are distinct from package dependencies.** A package
  dep is compiled/installed by the build; a *runtime* shell-out to a binary (a
  compiler, a linter, a language server) must exist on the executor host. If a
  phase makes the code shell out to a **new** binary, the phase doc names it
  (the architect verifies that it is available). When a required binary is **absent at runtime**, degrade to a
  model-visible advisory result that names the missing binary and the remedy —
  never a panic and never an opaque "spawn failed". A missing tool is a *skipped*
  check, not a failed one.

---

## 3. Test Coverage

### 3.1 What requires a test

- **Every new pure function** (no side effects, no async): unit test.
- **Every new public function with non-trivial behavior**: at least one
  unit test covering the happy path, plus tests for the boundary cases the
  function's contract names.
- **Every new integration with an external system** (process, network, file
  system, database): a hermetic test using a mock or fake. Real-system
  exercise is the end-to-end concern (§3.4), not the unit-test concern.
- **Every new parsing / data-transformation step**: a positive example of
  the input it handles, plus at least one edge case (malformed input,
  boundary value, the case the spec explicitly pins as `must-NOT-match`).

### 3.2 What does not require a test

- Pure plumbing: a function that only constructs a struct from its fields or
  forwards args.
- Vendored backend wire-protocol code (covered upstream).
- Code paths the phase doc explicitly marks "stub, no behavior yet."

### 3.3 How tests are written

- One assertion per test where possible; multi-assertion tests need
  per-assertion messages.
- Tests are **hermetic**: no real network, no writes to the host home or shared
  locations. Use a mocked AI client for any AI-backend interaction.
- Tests are **deterministic**: no `sleep`, no real wall-clock time (inject a clock),
  no unseeded RNG. If a test can't be made deterministic, mark it as ignored
  and explain why in a comment on the test.
- **A test calls the code it pins.** The seam a test drives is the one
  production goes through: the same function, writer, or opener. A copy of
  production logic in a test module is a fake test, because deleting the
  production line leaves it green. Check by mutation: break the production
  line and the test must fail.
- **Inject subprocess / external-IO dependencies behind a trait seam.** Anything
  that would shell out or touch a real external process (a compiler/verifier, the
  final command set, the AI backend) goes behind an interface with a production impl and
  a test mock, so loop/integration tests stay hermetic and fast.

### 3.4 Live-model tests

Don't write them unless the phase doc explicitly asks. They are opt-in,
ignored by default, and never run on CI — they need a live endpoint and
carry setup the CI environment can't reliably provide. When the phase doc calls
for one, gate it as ignored and document how to run it.

---

## 4. Files that need a person

A change to one of these stops a factory run, and a person decides:

- the dependency manifests, `Cargo.toml` and `Cargo.lock`
- `docs/architecture.md`, `docs/dev/STANDARDS.md`, `docs/dev/WORKFLOW.md`, `docs/dev/FACTORY.md`
- `.github`

Leave the docs of other milestones and phases alone too.

---

## 5. Commits

In a factory run the driver makes the commit. For work outside one:

- One conventional commit for each logical change: `feat:`, `fix:`, `refactor:`, `test:`, `docs:`, `chore:`.
- The body says *why*. The diff shows what.

---

## 6. When something is missing

Take the sensible reading of a small gap, and say so in the report. Stop with a blocker, and do not improvise, when:

- the work needs a new dependency or `unsafe`;
- two readings of the phase doc lead to different behaviour that a person would notice;
- an acceptance criterion cannot be met as it is written;
- a file that the phase doc relies on is not there;
- a test shows that the design is wrong, and not only the code.

---

## 7. Which document wins

The architecture doc wins over this one. When the phase doc speaks against the architecture, stop with a blocker: the phase doc has drifted from the design.
