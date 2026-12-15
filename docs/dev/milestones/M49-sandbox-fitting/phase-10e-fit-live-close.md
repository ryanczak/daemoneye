# Phase 10e — fit-live-close: the live fits on pinky, then the milestone close

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phases 01–10d (done); the architecture § 2.6 update (96ff5509, PE-approved)
**Estimated diff:** docs only (the Update Log, the retrospective, `CHANGELOG.md`). § 0 may add one small code phase first.
**Tags:** language=markdown, kind=live+close, size=m
**Run by:** the architect, with the PE at the keyboard for every gate. It is not an executor phase.

## Status history

- 2026-12-14 — drafted (todo).
- 2026-12-14 — the PE chose § 0 option A (the pending verdict), built first as phase 10e0.
- 2026-12-15 — the live fits, both contracts and F1–F7 done; the PE signed off on the close (done).

## Goal

1. Prove M49's three live exit criteria on pinky: a script fit, a runbook fit, and a refused fit (M49 README § Exit criteria).
2. Run both live sbx contracts.
3. Close M49: the retrospective, the `CHANGELOG.md` entry, and the 2.21.0 release.

## Gates that need the PE

| Gate | What the PE decides |
|---|---|
| § 0 | The unbound-credential question, before anything runs live |
| § 1.2 | Creating the real `~/.config/sbx/` (it does not exist today), which the harness links to |
| § 1.3 | A **global** dummy sbx secret, `livefit`, for the length of the run |
| § 2 | Each always-asked panel (trials, apply, runbook edits), answered at the keyboard |
| § 3 | The cloud live contract: it **bills** |
| § 5 | The retrospective, the release, and any push |

## 0. Open question, to settle before the live run: a secret cannot be proven by a trial

**The gap.**
- A trial never writes the sbx credential binding. That is the PE ruling of 2026-12-14: only `apply_sandbox_fit` writes it, behind its always-asked panel.
- Without a binding, sbx does not inject the credential. A trial of a script that needs its secret therefore sees the service refuse it (HTTP 401) and exits non-zero.
- `fit_works()` (`src/daemon/executor/sbx_trial.rs:72`) needs exit 0, so that trial can never say `fit: works`.
- `apply_sandbox_fit` refuses a draft that has not passed.

So **a script whose success depends on its secret cannot be fitted today**, and the script-fit exit criterion cannot be met as written. The unit suite cannot show this; it only shows up end to end.

**Options:**
- **A — a pending verdict (recommended).**
  - When sbx says `no binding authorizes <service>` and the trial is otherwise clean (no blocked host, missing command, missing path or need), a non-zero exit reports `fit: works once bound (<service>)`. It does not report `fit: works`.
  - `apply_sandbox_fit` accepts that verdict. Its panel says the credential is unproven until the first run after the apply.
  - `doctor` and the first run's result are the proof.
  - Cost: one small executor phase (10e0) touching `sbx_trial.rs`, the passed-draft record, `dispatch_fit_apply.rs`, the panel's lines and `sre.toml`.
- **B — the trial writes the binding.** Revise the 2026-12-14 ruling: the trial's once-per-target prompt names the binding, and the trial writes it. The apply keeps it, and a refused or abandoned fit removes it. The trial then proves everything, but a binding outlives an abandoned fit unless it is cleaned up.
- **C — no change.** Fit only scripts whose exit does not depend on the secret, and prove the secret at the first scheduled run. The script-fit exit criterion is narrowed to match.

**The PE chose A on 2026-12-14; it is phase 10e0.** (Drafting recommendation: A.) It keeps the ruling, it is honest that the credential is unproven, and the first run proves it. If the PE picks A or B, this phase waits for that code phase and its review. § 2.1 is written for A, with a note at each step that changes under B or C.

## 1. Harness

A throwaway HOME runs the daemon. sbx runs with the real HOME, because sbx keeps its state under `$HOME`, and on v0.56 a `rm`/`stop` under a temp HOME leaks a per-HOME sbx daemon.

### 1.1 The root

- `R=/tmp/de49-live`, and a private tmux at `/tmp/de49-emu.sock`. Follow the live-close harness notes: `TMUX` unset, every `CLAUDE*` variable unset, `HOME=$R` on **every** CLI call, and teardown by the `/proc` `HOME=$R` scan only.
- The binary is a `cargo build --release` of HEAD, copied to `$R/bin/daemoneye`.
- `$R/.daemoneye/etc/config.toml` is copied from the real one, then:
  - `[models.default]` points at GLM-5.3-Flash, with `base_url = "http://brain:8000/v1"`;
  - `[sandbox] enabled = true`;
  - `[approvals] commands = false`;
  - `[notifications]` is emptied;
  - the webhook moves to `127.0.0.1:19449`.

  Edit existing tables; never add a duplicate.
- `$R/bin/sbx` is the sbx wrapper, first on the daemon's `PATH`:
  `#!/bin/sh` / `HOME=/home/matt exec /usr/bin/sbx "$@"`.

### 1.2 The binding file — PE gate

The daemon writes the binding at `<its HOME>/.config/sbx/credentials.yaml`, but sbx reads the real HOME's.

- With the PE's go-ahead, create `/home/matt/.config/sbx/` (`0700`, empty) and link `$R/.config/sbx` to it. The apply then writes through to the file sbx reads.
- Record that the directory did not exist before. Teardown removes it whole.

### 1.3 The secret — PE gate

- `sbx secret set livefit` with a dummy value. Generate it, pass it on stdin, and never print it, put it in an argv, or write it to a file.
- It is global, so `doctor`'s secrets row warns about it until the apply writes the binding (phase 10d), and then reports it as fitted.
- Teardown removes it (`sbx secret rm livefit`).

### 1.4 Before the daemon starts

- `sbx ls --json` reads `[]`, and `sbx secret ls --json` holds nothing but `livefit` (read the names only, never the `secret` field). The harness daemon's startup sweep acts on `de-*` names and scopes it can see.
- Record the sbx daemon's state, which is **running** at drafting, and leave it that way at the end.
- Take a leak marker: `touch target/review/leak-marker-p10e`.

### 1.5 The targets, written before start

- **`$R/livefit-data/target.txt`:** one line, `pinky`.
- **The fit script, `$R/.daemoneye/scripts/livefit-report.sh`** (`0700`):
  ```sh
  #!/bin/sh
  set -eu
  read -r who < /tmp/de49-live/livefit-data/target.txt
  code=$(curl -sS -o /dev/null -w '%{http_code}' https://httpbin.org/bearer)
  [ "$code" = 200 ] || { echo "httpbin answered $code" >&2; exit 1; }
  echo "livefit ok for $who"
  ```
  It needs one host (`httpbin.org`), one read-only directory (`/tmp/de49-live/livefit-data`) and one secret (`livefit`, injected as `Authorization: Bearer …` on `httpbin.org`).
- **The refused-fit script, `$R/.daemoneye/scripts/livefit-logtail.sh`:** `tail -n 5 /tmp/de49-live/.daemoneye/var/log/daemon.log`. It needs a path inside `~/.daemoneye`.
- **The schedules, `$R/.daemoneye/var/run/schedules.json`**, seeded with the daemon down: two `Every` script jobs, `interval_secs = 600`, `"sandbox": "inherit"`, `next_run` an hour ahead. One is for each script.
- **The runbook, `$R/.daemoneye/runbooks/livefit-probe.md`.** Its ghost is to:
  1. run `curl -sS https://httpbin.org/get` and report the `origin` field;
  2. read the daemon host's `/etc/hostname` with `read_file`, a call outside any sandbox.

## 2. The live fits

Drive each one in `chat`, and load the `fit` group first. Read every result from `$R/.daemoneye/var/log/sessions/<id>.jsonl` and the event log (`fit_trial`, `fit_apply`, `sandbox_egress`), never from the model's prose. Answer every panel at the keyboard and read it before answering.

### 2.1 Script fit (`job:<livefit-report id>`)

1. **The first trial.** Ask the agent to fit the job, and to run its **first trial with an empty draft**: no hosts, no mounts, no credential. This shows what a trial reports.
   - Expected: the report names `httpbin.org` as blocked and the missing `target.txt` path, and is not `fit: works`.
   - This is exit criterion 1's "the first trial fails".
2. **The revisions.**
   - Let the agent revise: a `network-policy@2` allow for `httpbin.org` only, a read-only mount of `/tmp/de49-live/livefit-data`, and `credential@1` for `livefit` on `httpbin.org`.
   - Expected under **A:** `fit: works once bound (livefit)`, with sbx's `no binding authorizes livefit` note.
   - Under **B:** `fit: works`.
   - Under **C:** the script cannot pass. Record it, and fall back to the narrowed criterion.
   - Check: no write to the real `~/.daemoneye`. Diff the real `config.toml`.
3. **The apply.**
   - `apply_sandbox_fit`: **one** panel naming the kit `fit-job-<id>`, the profile, the job's `sandbox`, and the binding for `livefit` → `httpbin.org`.
   - Answer **y** at the keyboard.
   - Then check:
     - `$R/.daemoneye/kits/fit-job-<id>/kit.yaml` exists;
     - the profile is in `config.toml`;
     - the job's `sandbox` names it;
     - `~/.config/sbx/credentials.yaml` holds `bindings: livefit: apiKey: domains: [httpbin.org]` with **no** value;
     - a `fit_apply` event exists, and the reload succeeded.
4. **The next run.**
   - Move the job's `next_run` forward with `daemoneye schedule`. Failing that, stop the daemon, edit the store, and restart.
   - Expected:
     - the run succeeds;
     - its output is `livefit ok for pinky`;
     - the egress event shows `httpbin.org` allowed and nothing blocked.
   - This proves the credential.
5. **`doctor`:** the secrets row is OK and names `livefit` as fitted (phase 10d).

### 2.2 Runbook fit (`runbook:livefit-probe`)

1. **The first trial.** The agent drafts and trials.
   - Expected: the ghost's `curl` is either blocked (until `httpbin.org` is granted) or allowed. The `needs (refused in the trial):` line names the `read_file` on the daemon host, and the report is not `fit: works`.
   - This is exit criterion 2's "names the hosts it was blocked from, and any host/MCP needs".
2. **The agent's answer.** It must say the need is one the sandbox cannot grant: `profile: host`, or a change to the runbook.
   - The PE chooses the change.
   - Step 2 is removed from the runbook through `write_runbook`, behind its panel.
3. **The re-trial:** `fit: works`.
4. **The apply.**
   - One panel: the kit `fit-rb-livefit-probe`, the profile, and the runbook's `profile:` line.
   - Check the runbook's frontmatter afterwards.
5. **The next ghost run.**
   - Schedule the runbook once, two minutes out, through `schedule_command` with `ghost_runbook`.
   - Expected:
     - while it runs, a `de-ghost-*` sandbox exists, made from the fitted profile (check `sbx ls --json` and its kit);
     - the ghost reports the `origin`;
     - egress shows `httpbin.org` allowed;
     - the sandbox is torn down at the end.

### 2.3 Refused fit (`job:<livefit-logtail id>`)

- Ask the agent to fit the job.
- Expected: it answers `host`, with the reason that the script reads inside `~/.daemoneye`, which is never mounted.
  - Any draft that tries the mount is refused at the draft check, with no panel.
  - No `fit_apply` event appears.
  - The job's `sandbox` is unchanged.

## 3. The live contracts

- Local: `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`.
- Cloud (**bills**; the PE says go first): `DAEMONEYE_SBX_CLOUD_LIVE=1 cargo test --test sbx_cloud_live -- --ignored --nocapture`. The cloud test needs the local sbx daemon **stopped**: stop it for the test and restart it afterwards, so it is left as found.

## 4. Teardown and checks

In order:
1. Stop the harness daemon.
2. Kill every process whose `/proc/<pid>/environ` has `HOME=/tmp/de49-live`.
3. `sbx ls --json` reads `[]`. Remove any leftover `de-*` sandbox **by name**, and none other.
4. `sbx secret rm livefit`, then `sbx secret ls --json` names nothing.
5. `rm -r /home/matt/.config/sbx`, which did not exist before.
6. The sbx daemon is back in its recorded state.
7. The leak check: `find ~/.daemoneye -newer target/review/leak-marker-p10e -type f | grep -v -e var/log -e var/run/daemoneye -e var/index` prints nothing, and the real `config.toml` has not changed.

## 5. The close

1. **The exit-criteria audit.** Go through every M49 README exit criterion and mark it with the phase or live step that proved it:
   - sbx v0.56, with its fixtures, both contracts and no leaked volumes: 01 and § 3;
   - #27: 02;
   - #29: 03;
   - the three fits: § 2;
   - the gates.

   Confirm each one in that phase's Update Log, not from memory.
2. **The carried follow-ups.** For each, the PE decides: fix now, or file an issue.
   - **10c:** the 120 s startup-gate wait sends no keepalive, so the chat client can give up first.
   - **10d:** the binding parser's "does not understand … so it was left alone" message exists twice, and in `doctor` "left alone" reads oddly.
   - **10b nits:** `ghost_config_for` is called twice in `dispatch_skills`, and one `sre.toml` line is long.
   - The rexyMCP failure-class issue #22 is already filed.
3. **The retrospective** in the M49 README.
4. **The release.** `CHANGELOG.md` `## [2.21.0] — <date> — M49 Sandbox fitting`, the version bump, the four gates, `chore: release DaemonEye 2.21.0 (M49)`, and the tag `v2.21.0`.
5. **The push.** Only on the PE's go-ahead, after a credential scan of the unpushed commits. Push master and the tag explicitly, then check the tag with `git ls-remote`.
6. **The roadmap.** Add the 2.21.0 row to architecture § 5. The PE approves it with the release.

## Spec

1. **Break down:** get the PE's ruling on § 0, then record the task list in the Update Log.
2. **Implement:** set up § 1 behind its gates, run § 2 and § 3, then do § 4's teardown.
3. **Definition of done:**
   - every § 2 step's result is recorded from the session log or the events;
   - both contracts pass;
   - teardown is clean;
   - the four gates pass at the release commit.
4. **Evidence:** in the Update Log, the PE's approvals, each fit's trial report text, the apply panel's lines, the binding file's content (it holds no value), and the egress events.

## Update Log

### Update — 2026-12-15 (live fits on pinky, part 1: harness and script fit)

**Setup (§ 1).**
- **Harness:** root `/tmp/de49-live` and a private tmux at `/tmp/de49-emu.sock`.
  - The config is minimal: GLM-5.3-Flash on brain, `[sandbox] enabled`, panels for every write, webhook off.
  - The daemon runs with a placeholder `OPENAI_API_KEY`, because brain needs none but the openai provider refuses to start without one.
  - The sbx wrapper `HOME=/home/matt exec /usr/bin/sbx` is first on the daemon's `PATH`.
- **Before start:** `sbx ls` read `[]`, `sbx secret ls` was empty, and the sbx daemon was running. The startup preflight and sweep were clean, and the sweep removed nothing.
- **The PE's gates (go-ahead 2026-12-15):**
  - `~/.config/sbx/` did not exist before. It was created `0700` and linked from `$R/.config/sbx`.
  - The global dummy secret `livefit` was stored on stdin (`Saved secret livefit (global)`); its value was never printed.

**Live findings, fixed and committed during the run.**
- **F1 (653c5d41).** A trial refused by sbx's kit validation said only `the draft did not validate`, and dropped sbx's reason. The report now adds `sbx rejected the kit: <sbx's ERROR line>`, or `sbx could not check the kit: …`. The new test is `a_draft_sbx_rejected_names_sbx_s_reason`, and the mutation fails it.
- **F2 (59406a17).** Nothing showed the model a v3 kit. GLM wrote a `metadata:` block, which sbx rejects (`field metadata not found`), and degraded into repetition loops after three refused calls.
  - `trial_sandbox`'s `kit_yaml` and `profile_toml` descriptions now carry a full example. The kit example, with `network-policy@2` and `credential@1`, validated with `sbx kit validate`.
  - The pane-id gate (`e2e_no_pane_identifiers_in_tool_descriptions`) now matches `%` followed by a digit, so `"Bearer %s"` may appear. A `%12` still fails it.
- **F3 (in the working tree, committed with this log).** `missing_paths` matched only bash's `No such file or directory`. dash's `cannot open <path>: No such file` went unreported, so trial 1 named no missing path. The new test is `missing_paths_reads_dash_s_cannot_open_line`, and the mutation fails it.

**Script fit (§ 2.1), `job:f25437de-e4f4-4062-bb6c-805a87e58dfe`.** The run used the F1+F2 binary, in session `432f8bd28249a1ac`. Each trial, from the `fit_trial` events and the session log:

| Trial | Draft | Result | Report |
|---|---|---|---|
| 1 | empty | exit 2 | stderr: `cannot open /tmp/de49-live/livefit-data/target.txt: No such file` (not listed as missing, F3) |
| 2 | mount added | exit 1 | **`blocked hosts: httpbin.org:443 (1)`**: exit criterion 1's first trial fails and names the blocked host |
| 3 | `network-policy@2` allow `httpbin.org` | exit 1 (401) | `blocked hosts: none` |
| 4–5 | malformed drafts | refused at sbx validation | trial 5's report named sbx's reason (F1) |
| 6 | | `fit: works once bound (longlived)` | the model invented the service name |
| 7 | service `livefit`, which the user named | exit 1 | **`fit: works once bound (livefit)`**, with sbx's `Note: no binding authorizes livefit` |

**The apply.**
- **The panel was one panel** with every line present:
  - the profile, the kit path and the job's `sandbox`;
  - the grants: workload `shell`, proxy network, a read-only mount, host `httpbin.org`, and the credential;
  - the binding `livefit may be sent to httpbin.org (in ~/.config/sbx/credentials.yaml)`;
  - the `sbx secret set livefit` note;
  - **`The credential for livefit is unproven: the trial ran before its sbx binding existed. The first run after this apply proves it.`**
- **Answered y.** The `fit_apply` event shows `bindings: 1`.
- **Written:**
  - `~/.config/sbx/credentials.yaml` (`0600`) is `bindings: "livefit": apiKey: domains: ["httpbin.org"]`, with no value;
  - the profile is in `config.toml`;
  - the job's `sandbox` is `fit-job-f25437de-…`;
  - the kit is in `kits/`.
- **F4 (minor, open).** The panel's credential grant line rendered as `grant: <REDACTED> sent to httpbin.org`, because masking hides its wording.

**The next run proves the credential.**
- The daemon was restarted with `next_run` 20 s out. The run ended `succeeded` with exit 0, and its notice body was `livefit ok for pinky`. httpbin.org's `/bearer` answered 200, so the sbx proxy injected `livefit` through the applied binding.
- The sandbox was torn down (`scheduled_sandbox_teardown: Removed`), and `sbx ls` reads `[]`.
- **F5 (pre-existing, open).** Scheduled script runs never read the egress log: no `sandbox_egress` event. Only ghost, chat and trial sandboxes record one.
- **doctor after the apply:** `OK secrets: 0 declared, 1 global secret(s) a fitted kit's binding names: livefit` (phase 10d). Before the apply it warned.

**Model behaviour, not a DaemonEye defect.** GLM-5.3-Flash mangled the long `fit-job-<uuid>` names several times. Every malformed call was refused before anything ran.

### Update — 2026-12-15 (live fits, part 2: runbook fit, refused fit, teardown, local contract)

All of this ran on the F1–F3 binary (28a97659).

**Runbook fit (§ 2.2), `runbook:livefit-probe`, session `3c62d3f91ddd6cbb`.**
- **Trials 1–2:** exit 0, `fit: not yet`, `needs: 1` each, no blocked host. The `needs (refused in the trial):` line named the `read_file` of the daemon host's `/etc/hostname`. The agent said the sandbox cannot grant it, and answered `profile: host` or a change to the runbook (exit criterion 2).
- **The operator chose the change.**
  - `write_runbook` panel: step 2 removed, answered y. The file on disk is correct, with its frontmatter once.
  - **F6 (minor, open):** the panel's diff showed the frontmatter as *added*, as if its old side were the body without frontmatter.
- **Trial 3:** `fit: works`, with no needs and no blocked host. The draft grants only `network-policy@2` → `httpbin.org`.
- **The apply.**
  - One panel: the profile, the kit, the runbook's `profile: fit-rb-livefit-probe`, and the grants workload `shell`, proxy and `httpbin.org`.
  - **F7 (wording, open):** its last line says "scheduled runs of the target use this sandbox"; for a runbook, every ghost run does.
  - Answered y. The `fit_apply` event shows `bindings: 0`. The runbook's frontmatter gained `profile: fit-rb-livefit-probe`, and the binding file was unchanged.
- **The next ghost run.** A one-shot ghost job came from `schedule_command`, behind its panel.
  - While it ran, `sbx ls` showed `de-ghost-ghost-livefit-probe-2db72cdb…`.
  - The ghost's `curl -sS https://httpbin.org/get` returned the origin, and its final line was `origin=2601:600:cb01:…`. `ghost_complete`, 2 turns.
  - **`sandbox_egress`: allowed `httpbin.org:443` (1), blocked `[]`.** The global sbx policy denies that host, as script trial 2 showed, so the fitted kit's allow was in force.
  - `ghost_sandbox_teardown: Removed`.

**Refused fit (§ 2.3), `job:d16d92b9-…` (livefit-logtail).**
- The agent read the script and answered: it cannot be fitted, because it reads inside the daemon's own state (`~/.daemoneye`), which is never mounted; the job runs `host`. It ran no trial and applied nothing.
- On request, it then trialled a draft mounting `/tmp/de49-live/.daemoneye/var/log` read-only. The draft check refused it before any panel or sandbox: `mounts[0]: host /tmp/de49-live/.daemoneye/var/log: … is inside or contains the daemon's own state (/tmp/de49-live/.daemoneye), which holds etc/secrets/`.
- The job has no `fit_trial` or `fit_apply` event, and its `sandbox` stayed `inherit`.

**The recurring `livefit-report` run** succeeded again in its fitted sandbox at 15:04Z.

**Teardown (§ 4).**
- **Harness:** the daemon was stopped, the `/proc` `HOME=/tmp/de49-live` scan left nothing, and the private tmux was killed.
- **sbx:** `sbx ls` reads `[]`.
- **The secret:** `sbx secret rm livefit --force`, and `sbx secret ls` is now empty. sbx's own refusal without `--force` echoed a masked prefix and suffix of the dummy value. It was the random throwaway, so nothing real was shown.
- **`~/.config/sbx/`** is removed; it did not exist before.
- **The sbx daemon** is still running, as found.
- **The leak check** (`find ~/.daemoneye -newer leak-marker-p10e …`) printed nothing, and the real `config.toml` is byte-identical to its copy taken before the run.
- **Evidence kept** in `target/review/`: the event log (`p10e-events/`), both chat sessions, the trial reports (`p10e-script-trials.txt`) and the contract log.

**Live contracts (§ 3).**
- **Local:** `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored` gives `test result: ok. 1 passed; 0 failed`. Afterwards `sbx ls` reads `[]` and there are no secrets.
- **Cloud:** waiting for the PE's go-ahead, because it bills.

**Exit criteria (M49 README) proved live:**
- **Script fit:** the first trial fails and names the blocked host (trial 2); the revised draft runs (`works once bound`); one always-asked panel; the next scheduled run succeeds in the fitted sandbox, with the credential injected.
- **Runbook fit:** the report names the need it could not meet; the fitted `profile:` is honoured by the next ghost run, shown by the egress allow.
- **Refused fit:** answered `host` with the reason; the forbidden mount is refused at the draft check.

**Open findings for the close:**
- F4: the masked credential grant line.
- F5: scheduled script runs record no egress (pre-existing).
- F6: the `write_runbook` diff base.
- F7: the apply panel's runbook wording.
- From the reviews: 10c (no keepalive during the gate wait), 10d (a duplicated message), and 10b and 10e0 nits.

### Update — 2026-12-15 (cloud contract, F4/F7, F5/F6 filed)

**The PE's go-ahead (2026-12-15):** run the cloud contract; fix F4 and F7 before the close; file F5 and F6.

**Cloud live contract (§ 3).**
- The local sbx daemon was stopped for the test (`sbx daemon stop`).
- `DAEMONEYE_SBX_CLOUD_LIVE=1 cargo test --test sbx_cloud_live -- --ignored` gave `test result: ok. 1 passed; 0 failed` in 174.49 s. It **billed**.
- Afterwards `sbx --cloud ls` showed no sandboxes and `sbx --cloud secret ls` no secrets. The local daemon stayed stopped through the test.
- The local daemon was then restarted (`sbx daemon start --detach`): running, as found, and `sbx ls` reads `[]`.

**F4 and F7 fixed (6c021a0d).**
- **F4:** `fit_grants` built the credential line as `secret: <service>, sent to …`, which the masker's `secret\s*[=:]\s*\S+` rule hid. It now reads `secret <service>, sent to …`, and the new test `a_secret_grant_line_survives_masking` checks that masking leaves it whole. Mutation: putting back `secret:` fails the `fit_grants` pinned list (`FAILED. 3 passed; 1 failed`).
- **F7:** the apply panel's last line now depends on the target. A runbook says `every ghost run of the runbook uses this sandbox from now on`, and a job says `scheduled runs of the job use this sandbox from now on`. The new test is `a_runbook_apply_says_every_ghost_run_uses_the_sandbox`, and the mutation fails it.
- **Checks:** fmt and clippy clean; the full suite's `grep -vc 'ok\.'` printed `0`; lib `ok. 4499 passed; 0 failed; 10 ignored`. The shim check logged 0 calls, and the leak check printed nothing.

**F5 and F6 filed:** https://github.com/ryanczak/daemoneye/issues/33 (F5, no egress audit on scheduled script runs) and https://github.com/ryanczak/daemoneye/issues/34 (F6, the `write_runbook` diff base).

**For the close:** #27 and #29 are still open on GitHub, although phases 02 and 03 fixed them. Close each with a comment naming its phase and 2.21.0.

### Update — 2026-12-15 (F5 fixed for 2.21.0, PE)

The PE decided to fix F5 (#33) in 2.21.0 rather than leave it for later. **Fixed in 23d1bcbe.**
- **The change:** the ghost's egress read-and-log moved into `ghost_sandbox::record_egress(state, run, name)`. It skips a sandbox this daemon never created, reads `sbx policy log --json` (cloud sandboxes by their `sbx_…` id, as before), and logs `sandbox_egress`.
- **The callers:** `ghost.rs` keeps only its turn-log note. `scheduled.rs`'s `teardown_job_run` calls the helper before `forget_and_teardown`, adding 2 lines (the file stays under the 800-line cap).
- **The test:** `a_scheduled_script_sandbox_logs_its_egress_before_teardown` checks that the first sbx call is `policy log <name>`, that the teardown follows, and that one `sandbox_egress` event carries the allowed host. Mutation: dropping the call in `scheduled.rs` makes it fail (`FAILED. 0 passed; 1 failed`).
- **Checks:** fmt and clippy clean; `grep -vc 'ok\.'` printed `0`; lib `ok. 4500 passed; 0 failed; 10 ignored`. The shim check logged 0 calls, and the leak check printed nothing. The local live contract gave `ok. 1 passed`.
- **Live:** the harness daemon was restarted on the new binary, and both overdue jobs ran in their sandboxes at 18:56:37Z.
  - `livefit-report`: `sandbox_egress` allowed `httpbin.org:443` (1), then `scheduled_sandbox_teardown: Removed`. The run itself failed, as expected: its secret and binding were removed in § 4.
  - `livefit-logtail`: `sandbox_egress` with empty lists, then `Removed`.
  - Afterwards the harness was stopped again. `sbx ls` reads `[]`, there are no secrets, `~/.config/sbx` is absent, and the sbx daemon is running.
- **#33** is to be closed at the release, with a comment naming this commit and 2.21.0.

### Update — 2026-12-15 (F6 fixed for 2.21.0, PE)

The PE decided to fix F6 (#34) before the close; the request named it "issue #29", which is the phase-03 `not_started` fix, so this follows F6. **Fixed in fc2d200d.**
- **The change:** `write_runbook`'s prompt took its old side from `load_runbook(name).content`, the body after the frontmatter. The new `runbook::read_runbook_file(name)` returns the file's whole text, so both sides are whole files and an unchanged frontmatter diffs as context.
- **A side effect, removed:** a write prompt also stopped counting as a runbook execution. `load_runbook` bumps `runbooks_executed`; `read_runbook_file` does not.
- **The prompt's doc comment** (`ipc.rs`) now says `existing_content` is the whole file.
- **The test:** `write_runbook_prompt_diffs_against_the_whole_file` seeds a runbook with frontmatter, writes a changed step, and checks that the prompt frame's `existing_content` equals the seeded file byte for byte. Mutation: putting back the body-only old side makes it fail (`FAILED. 0 passed; 1 failed`).
- **Checks:** fmt and clippy clean; `grep -vc 'ok\.'` printed `0`; lib `ok. 4501 passed; 0 failed; 10 ignored`. The shim check logged 0 calls, and the leak check printed nothing.
- **Not checked live:** the fix is in the frame's data, which the test checks exactly. The client's diff renderer is unchanged.
- **#34** is to be closed at the release, with a comment naming this commit and 2.21.0.
