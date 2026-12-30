# M54 — Factory foundations

**Goal:** DaemonEye runs the software development loop itself. Given a milestone (or a goal it turns into one), a factory run drafts each phase, dispatches it to an executor, has the gates run and the work reviewed, and escalates or moves on. It stops for a person at every gate that matters. The run keeps going in the background while you use the chat, survives a daemon restart, works with sandboxes on or off, and builds in whatever toolchain the target repo needs (Rust by default). The output is reviewed commits on a branch, parked for you to merge.

**Status:** done 2026-12-30. Behaviour approved by the PE 2026-12-26. Scoped 2026-12-26 against `b8c5682a` (2.25.0).

**Release:** 2.26.0

**Depends on:** M53 (released as 2.25.0). Builds on the named agents, the M44 MCP client, the M45/M50 sbx sandboxes (`--clone`, cloud profiles, the cloud ledger, the M52 memory budget), the M38 notice bus and its routes, the M51 approval gate, the M52 `top` and the M53 hand-off.

**Sources:**
- The PE (2026-12-24): DaemonEye becomes a software factory running an SDLC like `/rexymcp:auto`, with architect, reviewer and executor agents and rexyMCP as the first executor.
- The design discussion with the PE (2026-12-26), whose decisions are below.
- M52 and M53: the value is in checking the work from outside and isolating it (an executor fabricated mutation evidence; a test overwrote the real `config.toml`; live sessions found what green tests missed).

## Decisions (PE, 2026-12-26)

1. **The roles are DaemonEye agents on provider API tokens.** Claude Code and Codex runners are deferred; the role-runner interface stays so they can be added later.
2. **Models:** architect Claude Opus, reviewer OpenAI 6.2 Sol (6.3 Astra until 2026-12-27), executor rexyMCP on GLM.
3. **Cost:** a cost cap per run parks the run when reached. Its default is set at the live close, after real runs have been measured.
4. **Sandboxes on and off.** Every role states where it runs in both modes.
5. **Any toolchain, Rust by default.**
6. **Factory sandbox limits.** The factory has its own local and cloud sandbox limits, which are independent: zero local and many cloud is a valid configuration. The user chooses which cloud sandboxes the factory may use (a cloud profile). There is no cloud cost accounting in M54. The PE will keep `local` > 0; the executor may fall back to the host for M54 if rexyMCP cannot run in a sandbox.
7. **Cloud egress** is allowed at the Docker account level for the package registries and the Anthropic, OpenAI, Google Gemini and opencode.ai Go model endpoints. This is the PE's account setting; the factory does not change it.
8. **Configuration is DaemonEye's own:** a per-repo `.daemoneye/factory.toml` plus `[factory]` in `config.toml`. `rexymcp.toml` is not the factory's configuration.
9. **Notices are routable.** Factory notices can be routed with `[[notifications.route]]`, the chat included. A park notifies the chat by default.
10. **The driver runs the gates and the reviewer judges.** Parks are answered only by a person.
11. **Worktrees** live under `~/src/daemoneye-factory/<repo>/<run>` by default.
12. **Measure first.** The milestone opens with a spike, which also proves the API keys work.
13. **Two backend fixes join M54** (PE, 2026-12-27, after the spike): Anthropic prompt caching (02a) and the OpenAI Responses API (02b). The reviewer's entry is `[models.openai]` (`gpt-6.3-astra`; $8 input, $0.40 cached read, $10 cache write, $40 output per million tokens, from OpenAI's pricing page; requests over 272K input tokens bill higher). **PE, 2026-12-27, later:** the reviewer is `gpt-6.2-sol` instead, on the same `[models.openai]` entry ($2 input, $0.10 cached read, $2.50 cache write, $10 output per million tokens). It goes through the Responses API too, which the backend picks by host (`api.openai.com`), not by model.
14. **Sandbox sharing** (PE, 2026-12-27). Phases 05b and 08 follow these rules:
    - One executor sandbox serves the whole run, across its phases and bounces, and is removed when the run ends or parks (behaviour 13). One that no step works in gives way to a step that would otherwise wait (05b4), since a machine may have the memory for only one; the next dispatch makes a new one.
    - Each commit under review gets one fresh sandbox, shared by the gates and then the reviewer's commands, and removed after the review.
    - The executor never shares a sandbox with the checks, and no sandbox is shared between runs.
15. **The project is the unit people work with** (PE, 2026-12-27). A user names a project and never needs a run id or a repo path. The chat is the front door, one overview shows every project, and the work lands in M54 (phases 10a to 10d) so the live close tests it. Behaviour 21 to 24 has the detail.
16. **The architect takes over the code when it escalates** (PE, 2026-12-27). In a factory run the architect is what Claude Code is in a rexyMCP run: it drafts, decides each escalation, and finishes a phase itself when the executor cannot. There is no separate takeover role. Phases 07c and 07d1 both needed a takeover. Phase 08b builds it:
    - After a bounce or a failed executor run, the architect chooses: refine the phase doc and send it back, take the phase over, or submit `blocked`, which parks.
    - A takeover is a step of its own, run by `factory-architect`. In that step it may edit code as well as docs. In a drafting step it still edits only docs, and the diff check holds each step to its own rule.
    - Protected paths and dependency manifests still park the run, whoever changes them.
    - The architect never approves its own work: the driver runs the gates and the diff checks, and the reviewer, a different agent, judges the takeover like any other commit.
    - Each escalation counts against the phase's assists and the run's cost cap.

## Findings at scoping (2026-12-26)

- **`--clone` already exists.** `src/shell/sbx_clone.rs` builds `sbx create --clone`, and a profile's `clone` key needs `keep`. A factory run needs a fresh clone sandbox per run, without `keep`.
- **`--clone` shows the sandbox too much** (measured 2026-12-29, sbx v0.57.0; replaces the plan above). It mounts the whole checkout read-only at `/run/sandbox/source`: a command in the sandbox read an ignored `.env`, an untracked file and a login in `.git/config`. It also writes a remote into the person's `.git/config` until the sandbox is removed, and leaves refs behind. So a commit goes into every factory sandbox, local or cloud, as a git bundle, and commits come out the same way.
- **Cloud sandboxes have no host workspace.** Code goes in and commits come out through `sbx cp` (a git bundle each way). `--clone` is local only.
- **The executor's GLM endpoint is on the local network**, so a cloud sandbox cannot reach it. rexyMCP edits files and runs commands in its own process, so it cannot run on the host while its commands run in a cloud sandbox.
- **The OpenAI backend speaks only `/chat/completions`** (`ai/backends/openai.rs`). Phase 01 measured that `gpt-6.3-astra` cannot use tools there, only on `/v1/responses`: phase 02b. The Anthropic backend sets no `cache_control`, so Opus never caches: phase 02a. See [spike-findings.md](spike-findings.md).
- **A per-run MCP connection is possible.** `McpConnection::connect(name, &entry)` is public, and the client answers `roots/list` from the entry's `roots`, which satisfies rexyMCP's root check for a run's worktree.
- **Shell owners** are `Chat`, `Ghost`, `Scheduler`, `Adopted` and `User`; `Owner::from_key` refuses any other kind, so a restart would adopt a factory shell as owned by nobody. The only shell limit is per owner (`[shells] max_per_owner`, 5).
- **Notice sources** have no `factory` kind.
- **The ghost loop is for short remediation runs:** 20 turns by default, delegation one level deep, the ghost prompt's one-command-per-turn rules. Factory roles need a loop of their own.

## Behaviour (proposed)

### Starting and running

1. **Setup is a conversation.** `daemoneye factory init <repo>` (or the chat) detects the toolchain from `Cargo.toml`, `go.mod`, `pyproject.toml` or `package.json`. It proposes `.daemoneye/factory.toml`, and the user approves it through an always-asked prompt. With the sandbox on, the M49 fitting tools try the gates in a throwaway sandbox. If the repo lacks the workflow docs (STANDARDS, WORKFLOW, NEXT.md, a milestones directory), setup seeds them.
2. **A run starts from a milestone or a goal.**
   - `daemoneye factory start <repo> --milestone <dir>` runs a milestone whose README the person has approved.
   - `--goal "<text>"` has the architect draft the README first, then parks for the person to approve its scope.
3. **A run is a background daemon task**, like a scheduled job. It keeps going while the user chats, and after the chat or terminal closes. It ends only when it parks, finishes or is stopped. Its notices never wake the chat. `[factory] max_concurrent_runs` defaults to 1.
4. **The loop** is code, not a coordinating model. Each phase goes draft → dispatch → gates → review, then approve, bounce or escalate. Approved phase commits stay on the run's branch, `factory/<run>`. A finished milestone parks at the boundary, ready for the person to merge.

### The run record and restarts

5. **One run, one record.** `var/factory/<run>/ledger.jsonl` is append-only: step intents and outcomes, parks and answers, session ids, commit SHAs, costs. The run's state is a fold of it. Each step has a directory holding `brief.md` (exactly what the role was given), the transcript, `result.json` and the gate logs.
6. **Restart-safe by construction.** The driver writes an intent before each step and an outcome after it. At startup it folds each run's record and reconciles the steps that have an intent but no outcome:
   - an executor step: ask rexyMCP for its status;
   - a role step: re-attach if its shell is still alive;
   - otherwise, look for the step's artifact, and if it's missing, run the step again.

   Every step is written so it can safely run twice. Factory shells carry a `factory:<run>` owner, which survives adoption.

### Roles, context and placement

7. **Roles share nothing in memory.** Each role invocation starts fresh from a brief the driver builds:
   - the architect gets the milestone, the earlier phases, their reviews and the calibration notes;
   - the executor gets the phase doc;
   - the reviewer gets the phase doc, the commit, the diff and the driver's gate results, and **not** the executor's transcript.

   The architect keeps one session per milestone, and can always fall back to the docs alone. The reviewer is always fresh.
8. **Every role ends with a structured result,** submitted through a result tool and checked against a schema:
   - architect: `submit_phase_doc` (path, ready, blocker);
   - reviewer: `submit_review` (verdict, findings, checks run).

   The driver writes the person-readable part into the phase doc's Update Log. An invalid result gets one retry, then the run parks.
9. **Where each step runs:**

   | Step | Sandbox off | Sandbox on |
   |---|---|---|
   | Architect, reviewer (model calls) | Host | Host. These are DaemonEye agents; only their commands enter a sandbox. |
   | Architect edits | The run's host worktree, docs only | The same |
   | Executor | Host worktree, throwaway `HOME` | rexyMCP in a local sandbox, on a clone made from a git bundle |
   | Architect commands (11b) | The run's host worktree, throwaway `HOME` | The sandbox of the checks, on a checkout kept the same as the worktree |
   | Gates, reviewer commands | Fresh host checkout of the commit, throwaway `HOME` | Local sandbox, else a cloud sandbox, else wait (the commit goes in as a git bundle) |

10. **Sandbox placement follows the factory's limits:**
    ```toml
    [factory.sandboxes]
    local_profile = "factory"
    local = 2
    cloud_profile = "factory-cloud"   # location = "cloud", with its size and ttl
    cloud = 0                         # the default: no cloud
    ```
    - A step takes a local sandbox if the factory holds fewer than `local` and `[sandbox] max_memory` fits it.
    - Otherwise it takes a cloud sandbox if the factory holds fewer than `cloud`.
    - Otherwise it waits, shown in `top` as waiting for a sandbox.
    - Each cloud sandbox is created with its profile's `ttl` and `--on-timeout delete`, and is recorded in the cloud ledger, so the startup sweep removes leftovers.
    - The executor never goes to the cloud in M54.
    - Gates run at lower CPU priority.

### Checks done in code

11. **The driver runs the gates itself**, from the repo's `factory.toml`. A model never reports gate results.
12. **Boundaries are read from the diff**, not taken from a model:
    - an architect step that changes anything outside the docs layout parks the run;
    - a reviewer step that changes any file parks it;
    - an executor diff that touches a dependency manifest or a protected path (the contract docs) parks it.

### Parks

13. **A park is a durable record** naming the gate, the detail, the options and the context files. The run's task then exits: a parked run holds no task, shell or sandbox.
14. **Gate kinds:**
    - boundary: milestone scope to approve, or all phases done;
    - ship: ready to merge;
    - dependency, contract-doc;
    - blocker: raised in a role's result;
    - budget: assists, turns or the cost cap;
    - quota: a provider's rate or usage limit; resumes by itself;
    - infra: sbx or the executor endpoint down after retries.
15. **A park notifies the chat by default** (the chat-notice and history sinks), and appears in `top` NEEDS YOU and the away digest. Other factory notices go to the journal and `top` unless a `[[notifications.route]]` sends them elsewhere.
16. **Only a person answers,** through `daemoneye factory answer <run> approve|reject|stop [--note …]`, `/factory` in the chat, or `top`. No model tool can answer a park.
    - Approve resumes the recorded state. After a contract-doc or dependency park it keeps the change and goes on; the step does not run again.
    - Reject sends the note to the architect as a redirect. A change the park was about is undone first, and kept as a patch in the run record.
    - Stop ends the run, closing its shells and sandboxes.

### Configuration

17. **Two files, both DaemonEye's own, both written by the agent through always-asked tools:**
    - **Per repo, committed: `.daemoneye/factory.toml`.** It holds the toolchain preset, the setup and gate commands (fmt, build, lint, test), the docs layout, the protected paths and dependency manifests the driver watches, and the sandbox profile. Presets ship for Rust (the default), Go, Python and TypeScript.
    - **Daemon-wide: `[factory]` in `config.toml`.** It holds `workspace_root` (default `~/src/daemoneye-factory`), `max_concurrent_runs`, `[factory.sandboxes]`, the role agents, the cost cap per run and the assist and turn budgets.
    - **`rexymcp.toml` is an executor detail.** The driver generates it into each run's worktree from `factory.toml` and keeps it out of commits. A repo that has one is imported once at setup.

### Keys, limits and visibility

18. **Keys are proven before a run starts.** Each role's model must resolve to a `[models.*]` entry with a key, and one small call with a tool definition must succeed (fail closed, naming the role and the provider's error).
    - `daemoneye factory check` runs the same probes on demand.
    - Doctor gets a `factory` row that checks presence only, with no network call.
19. **Limits.** A run is the shell owner `factory:<run>` under the existing `[shells] max_per_owner`, and takes no ghost slots. Budgets per run are turns and cost per step, assists per phase, and the cost cap. Reaching any of them parks the run.
20. **Visible.** `top` gets a factory section: run, phase, step, elapsed time, cost, what it waits on. A run's detail shows its steps. `daemoneye factory status` shows the same in plain text, and `daemoneye status` lists the runs.

### Projects and the user's view

21. **A project is a registered repo with a short name.** Setup registers it; the name defaults to the directory's and is unique. A project has at most one active run, so every command takes the project's name, and a run id still works. A registered project with no run is still listed.
22. **Setup covers new and existing projects,** from the chat or the command line.
    - New (`daemoneye factory new`): one approval shows the location, toolchain, gates and docs. Approving it creates the git repo, `.daemoneye/factory.toml` and the workflow docs, and registers the project.
    - Existing (`daemoneye factory add`): the same, without creating the repo. It adds only the workflow docs that are missing and never overwrites one.
    - Either can go straight on to a run from a goal (behaviour 2), which parks for the person to approve the scope.
23. **The chat agent can set up, start and explain; it cannot answer.** Reading projects, runs and parks needs no approval. Creating or adding a project and starting a run are always asked. There is no tool that answers a park (behaviour 16), and ghosts are refused the tools that change anything.
24. **One overview, the same in `/factory`, `daemoneye factory status` and `top`.** Projects are grouped by what they need: NEEDS YOU, WORKING, WAITING (with what each waits on), IDLE.
    - A working project shows its milestone, phase, step, elapsed time and cost.
    - Opening a project shows its phases, history and cost.
    - A park shows what happened, the evidence (diff, review or gate log), and what approve and reject will do.
    - The chat status bar counts the active factories and those that need the person.

## Phases

| Phase | Scope | Status |
|---|---|---|
| 01 | spike ([phase-01-spike.md](phase-01-spike.md), findings in [spike-findings.md](spike-findings.md)): rexyMCP in a local sandbox over `sbx exec -i`; the `--clone` round trip for a run branch; a git bundle in and out of a cloud sandbox and a Rust gate run there under the account allow-list; Rust build time with a cache mount; the API keys (a tool-calling probe each for Opus and the OpenAI reviewer model, its API model id, and `/chat/completions` support). Findings and fixtures; decisions back to the PE where something fails | done (taken directly) |
| 02a | anthropic-caching ([phase-02a-anthropic-caching.md](phase-02a-anthropic-caching.md)): prompt caching in the Anthropic backend (the stable prefix of system prompt, tools and history marked cacheable), with cache reads and writes counted in `ai_cost` | done |
| 02b | openai-responses ([phase-02b-openai-responses.md](phase-02b-openai-responses.md)): the Responses API in the OpenAI backend (request and stream shapes, tool calls as output items, reasoning carried across turns), chosen for models that need it; the reviewer on `gpt-6.3-astra` | done |
| 02c | factory-section ([phase-02c-factory-section.md](phase-02c-factory-section.md)): `[factory]` in `config.toml` (schema, reference, load-time diagnostics) | done |
| 02d | repo-config ([phase-02d-repo-config.md](phase-02d-repo-config.md)): `.daemoneye/factory.toml`, the Rust/Go/Python/TypeScript presets, toolchain detection | done |
| 02e | rexymcp-gen ([phase-02e-rexymcp-gen.md](phase-02e-rexymcp-gen.md)): `[executor] project_id`, the `rexymcp.toml` generation, the proposed `factory.toml` text, importing an existing `rexymcp.toml` | done        |
| 02f | factory-init ([phase-02f-factory-init.md](phase-02f-factory-init.md)): `daemoneye factory init` | done        |
| 03 | run record ([phase-03-run-record.md](phase-03-run-record.md)): the ledger, the pure state machine and its fold | done |
| 04 | driver ([phase-04-driver.md](phase-04-driver.md)): the drive loop over the ledger, restart reconciliation, the torn-tail repair, `Owner::Factory`, the placement rule, fake runners | done |
| 05a | host-gates ([phase-05a-host-gates.md](phase-05a-host-gates.md)): the run worktree and branch, the host gate runner (fresh checkout, throwaway `HOME`, cleared env, logs, masked tails), the diff checks | done |
| 05b1 | the factory's sandbox ([phase-05b1-sandbox-core.md](phase-05b1-sandbox-core.md)): a commit into a sandbox as a git bundle, commands with a time limit and a sure exit code, the gates there with the host's report, its removal; local and cloud | done |
| 05b2 | sandboxed checks ([phase-05b2-sandboxed-checks.md](phase-05b2-sandboxed-checks.md)): the placement rule at run time (`[factory.sandboxes]`, the memory budget, waiting), one sandbox for the gates and the reviewer's commands of a commit, what a park and a restart leave | done |
| 05b3 | the factory's profile ([phase-05b3-factory-profile.md](phase-05b3-factory-profile.md)): a default `factory` profile, a Rust kit and its hosts, the build cache on a writable mount with a size limit | done |
| 05b4 | the executor in a sandbox ([phase-05b4-sandboxed-executor.md](phase-05b4-sandboxed-executor.md)): rexyMCP over `sbx exec -i` in one local sandbox per run, its work brought back as a bundle before the sandbox goes | done |
| 06a | run-task ([phase-06a-run-task.md](phase-06a-run-task.md)): the run as a daemon task (`FactoryRuns`, `max_concurrent_runs` queueing, startup resume, stop on shutdown), `Source::Factory`, the factory notices, the default park route | done |
| 06b | run-control ([phase-06b-run-control.md](phase-06b-run-control.md)): status, answer and stop in the daemon (a person's stop finishes the run, a shutdown stop does not), the four `Factory*` IPC requests and their handler | done |
| 06c | commands ([phase-06c-commands.md](phase-06c-commands.md)): `daemoneye factory` start, status, answer, stop over IPC, and `/factory` | done |
| 06d | self-resuming parks ([phase-06d-self-resuming-parks.md](phase-06d-self-resuming-parks.md)): a quota or infra park resumes itself after a backoff | done |
| 07a | role-results ([phase-07a-role-results.md](phase-07a-role-results.md)): the result tools (`submit_phase_doc`, `submit_review`), their schema checks, the mapping to the ledger, the review's Update Log entry, the architect and reviewer briefs (pure) | done |
| 07b | provider-seams ([phase-07b-provider-seams.md](phase-07b-provider-seams.md)): `ToolSelection.only` (a narrow tool render), the result-tool names reaching the caller, a typed `ProviderFailure` (quota, rate-limited, unavailable, rejected) | done        |
| 07c | role loop core ([phase-07c-role-loop.md](phase-07c-role-loop.md)): the headless loop for one role step over `AiClient::chat` (turn and cost budgets, compaction, the result tool intercepted with one retry, quota and infra ends), a scripted test client | done        |
| 07d1 | host role tools ([phase-07d1-host-role-tools.md](phase-07d1-host-role-tools.md)): the host tool runner (confined `read_file`, docs-only `edit_file`, commands in the checkout with a throwaway `HOME`), and the loop passing a command's host and timeout on | done |
| 07d2 | factory agents ([phase-07d2-factory-agents.md](phase-07d2-factory-agents.md)): the factory prompt, each role's tool list, the factory-architect and factory-reviewer agents seeded | done |
| 07e1 | step safety ([phase-07e1-step-safety.md](phase-07e1-step-safety.md)): a step's own cargo home with the shared caches and no login, quoted blocks in the briefs, a `blocked` review, the command runner's two open edges | done |
| 07e2 | step records ([phase-07e2-step-records.md](phase-07e2-step-records.md)): each step's directory, its git (start, commit, undo without losing work, no hooks), step ends to outcomes and parks, one park for a cap reached inside a step | done |
| 07e3a | kept changes ([phase-07e3a-kept-changes.md](phase-07e3a-kept-changes.md)): approving a contract-doc or dependency park keeps the change and goes on, rejecting has the next step undo it; a person's note survives a park, a crash and the cost cap; the pure facts a brief takes from the run | done |
| 07e3b | architect step ([phase-07e3b-architect-step.md](phase-07e3b-architect-step.md)): the daemon's role runner for a draft (the agent and its exact model, the brief, the tools, the diff boundary check, the commit, the undo, parks for a person), reconciling after a crash | done |
| 07e3c | reviewer step ([phase-07e3c-reviewer-step.md](phase-07e3c-reviewer-step.md)): the fresh checkout, the diff since the phase's first dispatch, the review entry in the phase doc and its commit; the role runner installed in the daemon | done |
| 07e4 | architect session ([phase-07e4-architect-session.md](phase-07e4-architect-session.md)): one conversation kept across a milestone's drafts, reviews and escalations, surviving a restart, with the docs alone as the fallback | done |
| 08a | executor step ([phase-08a-executor-step.md](phase-08a-executor-step.md)): the dispatch step over rexyMCP on the host (its config, status polling, the cost cap, the result mapping, one commit for its work) and the gates' step | done |
| 08b | escalation and takeover ([phase-08b-escalation-takeover.md](phase-08b-escalation-takeover.md)): the architect's choice after a bounce or a failed run (refine and send back, take over, or park), the takeover step with code-editing tools, its prompt and its diff rule | done |
| 09 | keys ([phase-09-keys.md](phase-09-keys.md)): the pre-run probes, `factory check`, the doctor row | done |
| 10a | projects ([phase-10a-projects.md](phase-10a-projects.md)): the project registry, project names in the factory commands, the current step and its start time in the run summary, the grouped overview in `/factory` and `factory status` | done |
| 10b1 | project setup ([phase-10b1-project-setup.md](phase-10b1-project-setup.md)): `factory new` and `factory add`, seeding the missing workflow docs, one commit of what a run needs | done |
| 10b2 | a run from a goal ([phase-10b2-run-from-goal.md](phase-10b2-run-from-goal.md)): the architect plans the milestone's README, then a person approves the scope | done |
| 10c | the chat's factory tools ([phase-10c-factory-tools.md](phase-10c-factory-tools.md)): read projects, runs and parks (no approval), set a project up and start a run (always asked); no tool answers a park | done |
| 10d1 | the factory in `top` ([phase-10d1-factory-in-top.md](phase-10d1-factory-in-top.md)): its rows in `top` and `daemoneye status`, a step that waits for a sandbox, the status bar's count | done |
| 10d2 | a project's page ([phase-10d2-project-page.md](phase-10d2-project-page.md)): phases, history and cost, a park's evidence and what each answer does, in `top` and `factory show` | done |
| 10d3 | answering in `top` ([phase-10d3-answer-in-top.md](phase-10d3-answer-in-top.md)): approve, reject or stop from the project's page, with a note | done |
| 11 | docs ([phase-11-docs.md](phase-11-docs.md)): README, CLAUDE.md, `docs/security.md`, `docs/architecture.md` ([proposal](architecture-proposal.md)), the base prompt | done |
| 11b | the architect's commands in a sandbox ([phase-11b-architect-sandbox.md](phase-11b-architect-sandbox.md)): with the sandbox on, no command of a run is on the host; edits go in before each command, and a takeover's changes come out as a bundle | done |
| 12 | live close ([phase-12-live-close.md](phase-12-live-close.md)): a throwaway Rust repo, once with the sandbox off and once on (cloud for the gates), a park answered, a restart mid-run, the cost cap default set; then the 2.26.0 release | done |

Phases will be split further at drafting where a phase is too large for one dispatch.

## Exit criteria

- A factory run on a throwaway Rust repo takes a milestone from its first phase to the boundary park with no person involved except at the parks, with the sandbox off and again with it on.
- With the sandbox on, the executor's work never touches the user's checkout, and no step sees `~/.daemoneye` or the user's secrets. With it off, every gate runs with a throwaway `HOME`, and a marker check shows the real `~/.daemoneye` untouched.
- With `local = 0` sandboxes free, gates and reviewer commands run in a cloud sandbox. With both limits reached, a step waits and `top` says so.
- A dependency added by the executor, and an architect edit outside the docs, each park the run. A person's answer resumes it; no model can answer.
- A park shows in the chat by default. A `[[notifications.route]]` sends other factory notices to the chat.
- A daemon restart in the middle of a step resumes the run without repeating a finished step.
- A run with a bad key is refused before it starts, naming the role.
- `top` shows each run's phase, step and what it waits on.
- A new project goes from a chat request to a running milestone without the user typing a path or a run id.
- The overview lists every registered project, those that need the person first.
- All four gates are green.

## Notes

- **Out of scope:**
  - Claude Code and Codex runners (deferred, decision 1);
  - cloud cost accounting (decision 6);
  - an executor in the cloud;
  - a native executor;
  - more than one run on the same repo at once;
  - merging or pushing (always a park);
  - DaemonEye as an MCP server, which comes after this milestone.
- **Ghost rules.** Factory roles are not ghosts, so ghost runs keep `ghost-shell.txt`; the factory roles get their own prompt. #44 (`await_agent_result` on a ghost with no agent) stays with the ghost backlog.
- **M55 candidates:** a cloud executor on a model the cloud can reach, Docker AI Models as an executor engine, a native executor, calibration memory across runs, and the Claude Code and Codex runners.

## Retrospective (2026-12-30)

**Outcome.** A factory run works from a request in the chat to reviewed commits on a branch. The live close (phase 12) ran five of them with real models: with the sandbox off, on, and with the checks in the cloud. The PE signed the milestone off on 2026-12-30.
- Every exit criterion was seen live except one part of one: an architect's edit outside the docs. Only a takeover can make one, and no live run had a takeover. Tests cover it.
- Also not seen live: an escalation or a takeover over a cloud sandbox. `sbx_cloud_live` was not run at the close.
- A run of one or two small phases cost $0.22 to $0.58 in model calls, with the executor free. The default cost cap is $5 (PE).

**Phases.** There were 42, against about 12 at scoping.
- Six were approved first try: 02a, 02c, 02d, 02e, 02f and 07b. 02b took one bounce.
- 33 were escalated. That word covers two things: phases taken over from the executor, and phases that the architect wrote directly, as agreed with the PE on 2026-12-28.
- Phase 01 was a spike, and 12 the live close.
- The reviews filed 131 bugs. 27 of them were in one phase, 07e2 (a step's git).

**What went well.**
- The spike came first. It found that the reviewer's model needs the Responses API, that caching was missing, and that `--clone` shows a sandbox too much. Each would have broken a later design.
- The ledger as the only truth. A restart, a crash and a page all read the same fold, and no live run did a finished step twice.
- An independent reviewer that tries to break the work. Most of the 131 bugs passed every gate.
- A page says what an answer does by asking the state machine, so its words cannot drift from what the run will do.

**What did not.**
- The executor did not get through wiring or stateful phases. It stalled on small side items before the main work, or wrote more than a hundred debug tests for one function.
- Trust boundaries took many rounds. In 07e2, 05b4 and 11b each fix opened the next case: ignore rules, links, nested repositories, files that both sides have.
- The live test found four faults that 5952 green tests had not, all where two parts meet. A note given with an approval was stored and read by nobody. A person's leave to change a protected file was not followed. A reload said that nothing had changed. A protected directory did not protect what is in it.

**Calibration to carry.**
- For everything a person can type, one test that follows it to where it is used. The lost note had tests for the storing alone.
- When the driver takes files back from a place that a model controls, write the list of odd files first (links, ignored, nested repositories, too large, gone) and test each in both directions.
- Commit a skeleton before a dispatch; the architect writes the wiring.
- A live run with real models belongs before the docs, not after them: it changed what the docs had to say.

**Carried forward.**
- The factory with a cloud sandbox at a takeover, to be watched the first time it happens.
- The seeded factory agents name the models `opus` and `openai`: a config with other names needs its own.
- A local model that has a price in `[models]` counts toward the cap.
- A new workspace manifest whose member is a link to a directory outside the repository does not park the run (found at the last review). The outside crate has to be on the machine already, and a build script reaches as far without a manifest.
- #43 and #44 stay open. The M55 candidates are in the notes above.
