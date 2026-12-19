# Bug 1 on phase-07a: the view reports YOLO's source as `config` while YOLO is off, and reads a grant scoped `*` as a whole-gate grant

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-19)
**Filed:** 2026-12-19

## What's wrong

Measured at `4d55d590`. `approval_state` (`src/daemon/approval/view.rs`) disagrees with its own contract in one case and with `decide()` in another. No test covers either case, so the suite is green.

1. **`yolo_source` says `config` while YOLO is off.** `view.rs:14-20`:

   ```rust
   let yolo_source = if session.yolo_setting() == Some(true) {
       "session"
   } else if cfg.yolo {
       "config"
   } else {
       "off"
   };
   ```

   With `[approvals] yolo = true` and the session's `/approvals yolo off` (`set_yolo(false)`), `yolo_effective` is `false`, so `state.yolo` is `false`, but `yolo_source` is `"config"`. The wire state then says YOLO is off and also that it comes from the config. Phase 07b's client and 07c's status bar read `ApprovalState`. A reviewer probe (a scratch test, since removed) failed:

   ```
   assertion `left == right` failed: yolo_source with yolo off
     left: "config"
    right: "off"
   ```

2. **A grant scoped `*` reads as a whole-gate grant.** `view.rs:34-38` renders each `None` scope as `"*"`, and rule 4 then tests the rendered strings, at `view.rs:49`: `} else if scopes.iter().any(|s| s == "*") {`. A scoped grant `Some("*")` is indistinguishable from `None` there. `decide()` (`gate.rs`, `covers`) treats `Some("*")` as a grant of the literal scope `*` only. Grants take the request's scope (`ask.rs:308-312`), which is a path, script, host or tool name, so a scope of `*` is reachable, for example as an `edit_file` path. A reviewer probe granted `scripts` the scope `Some("*")` under default config, then compared the view with `decide` on a `scripts` request scoped `deploy.sh`:

   ```
   assertion `left == right` failed: view GateState { gate: "scripts", mode: "allow", source: "session", scopes: ["*"] } vs decide Ask { floor: false, not_safe: None }
   ```

   The view says `allow (session)`, but the gate asks.

## What should happen

- Phase doc Edit 1 and Goal 1: `yolo_source` names where the effective YOLO comes from: `session` when the session's own setting turned it on, `config` when `[approvals] yolo` did and the session has no setting, and `off` whenever `state.yolo` is `false`. A `yolo_source` other than `off` never appears with `yolo: false`.
- Edit 3, rule 4: a whole-gate grant is a `None` scope. The view's mode and source for every gate agree with `decide()` for a request the session's grants do not specifically cover. A scoped grant, whatever its name, leaves the gate's mode alone and only shows in `scopes`.

## Root cause

1. The source is picked from the two inputs separately, not from the effective value. A session `Some(false)` falls through to the `cfg.yolo` branch.
2. Rule 4 tests the display form of the scopes (`None` → `"*"`) instead of the `Option` that `SessionGrants::scopes` returns, so the rendering collides with a real scope name. The spec's wording, "`*` for a whole-gate grant", invited the shortcut.

## Definition of done

- [ ] `for t in the_view_reports_yolo_off_when_the_session_turns_it_off a_scope_named_star_is_not_a_whole_gate_grant; do grep -rqE "fn $t\b" src/daemon/approval || echo "missing: $t"; done` prints nothing. Today it prints two `missing:` lines.
- [ ] `the_view_reports_yolo_off_when_the_session_turns_it_off`: with `ApprovalsConfig { yolo: true, .. }` and `set_yolo(false)`, `state.yolo` is `false`, `yolo_source` is `"off"`, and `run_approvals_command(.., "")`'s last line is `yolo: off`. With the same config and no session setting, `yolo_source` is `"config"`, and an `ask` gate reads `allow` / `yolo`.
- [ ] `a_scope_named_star_is_not_a_whole_gate_grant`: under default config, after `grant(Gate::Scripts, Some("*".into()))`, the `scripts` row reads `ask` / `config`, and `decide` on `GateRequest::scoped(Gate::Scripts, "deploy.sh")` is an `Ask`. After a `grant(Gate::Scripts, None)`, the row reads `allow` / `session`, and `decide` on the same request is `Allow(AllowSource::Session)`.
- [ ] Phase doc mutations 6 and 7 each make their named test FAIL.
- [ ] `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
