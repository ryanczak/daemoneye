//! Table-driven tests for the approval gate. One test per rule family,
//! walking a slice of cases, so the file stays under the hygiene caps.

use super::{
    AllowSource, Decision, Gate, GateRequest, Override, Refusal, SessionGrants, decide,
    touches_approvals,
};
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GATE_NAMES, GateSetting};
use crate::daemon::approval::safe::NotSafe;

fn cfg_with(gate: Gate, mode: ApprovalMode) -> ApprovalsConfig {
    let mut cfg = ApprovalsConfig::default();
    match gate {
        Gate::Commands => cfg.commands = GateSetting::new(mode),
        Gate::Sudo => cfg.sudo = GateSetting::new(mode),
        Gate::RemoteCommands => cfg.remote_commands = GateSetting::new(mode),
        Gate::RemoteSudo => cfg.remote_sudo = GateSetting::new(mode),
        Gate::UserShell => cfg.user_shell = GateSetting::new(mode),
        Gate::NewHosts => cfg.new_hosts = GateSetting::new(mode),
        Gate::SandboxEscape => cfg.sandbox_escape = GateSetting::new(mode),
        Gate::FileEdits => cfg.file_edits = GateSetting::new(mode),
        Gate::SudoFileEdits => cfg.sudo_file_edits = GateSetting::new(mode),
        Gate::Scripts => cfg.scripts = GateSetting::new(mode),
        Gate::Runbooks => cfg.runbooks = GateSetting::new(mode),
        Gate::Agents => cfg.agents = GateSetting::new(mode),
        Gate::Deletes => cfg.deletes = GateSetting::new(mode),
        Gate::Schedules => cfg.schedules = GateSetting::new(mode),
        Gate::GhostSpawn => cfg.ghost_spawn = GateSetting::new(mode),
        Gate::Mcp => cfg.mcp = GateSetting::new(mode),
        Gate::SandboxShells => cfg.sandbox_shells = GateSetting::new(mode),
        Gate::SandboxRuns => cfg.sandbox_runs = GateSetting::new(mode),
        Gate::SandboxChanges => cfg.sandbox_changes = GateSetting::new(mode),
        Gate::Fit => cfg.fit = GateSetting::new(mode),
        Gate::Skills => cfg.skills = GateSetting::new(mode),
        Gate::Kits => cfg.kits = GateSetting::new(mode),
        Gate::Config => cfg.config = GateSetting::new(mode),
        Gate::Restart => cfg.restart = GateSetting::new(mode),
        Gate::Prompts => cfg.prompts = GateSetting::new(mode),
        Gate::Factory => cfg.factory = GateSetting::new(mode),
    }
    cfg
}

fn allow(source: AllowSource) -> Decision {
    Decision::Allow(source)
}

fn ask(floor: bool) -> Decision {
    Decision::Ask {
        floor,
        not_safe: None,
    }
}

/// Every gate's key is its config key, in table order; the floor and the
/// non-grantable sets are exact; `setting()` reads the field it names.
#[test]
fn every_gate_is_named_by_its_config_key() {
    let keys: Vec<&str> = Gate::ALL.iter().map(|g| g.key()).collect();
    assert_eq!(keys, GATE_NAMES.to_vec());

    let floors: Vec<Gate> = Gate::ALL.iter().copied().filter(|g| g.is_floor()).collect();
    assert_eq!(
        floors,
        vec![Gate::NewHosts, Gate::SandboxEscape, Gate::Restart]
    );

    let ungrantable: Vec<&str> = Gate::ALL
        .iter()
        .filter(|g| !g.grantable())
        .map(|g| g.key())
        .collect();
    assert_eq!(
        ungrantable,
        vec![
            "user_shell",
            "new_hosts",
            "sudo_file_edits",
            "sandbox_runs",
            "sandbox_changes",
            "fit",
            "skills",
            "kits",
            "config",
            "restart",
            "prompts",
            "factory",
        ]
    );

    let cfg = ApprovalsConfig {
        commands: GateSetting::new(ApprovalMode::Ask),
        mcp: GateSetting::new(ApprovalMode::Deny),
        ..ApprovalsConfig::default()
    };
    for gate in Gate::ALL {
        let expected = if gate == Gate::Mcp {
            ApprovalMode::Deny
        } else {
            ApprovalMode::Ask
        };
        assert_eq!(
            gate.setting(&cfg).mode(),
            expected,
            "gate {} reads the wrong field",
            gate.key()
        );
    }
}

/// With YOLO off and no session state, a non-floor gate decides exactly
/// what its config mode says.
#[test]
fn config_modes_decide_with_an_empty_session() {
    let cases: &[(ApprovalMode, Decision)] = &[
        (ApprovalMode::Allow, allow(AllowSource::Config)),
        (ApprovalMode::Ask, ask(false)),
        (ApprovalMode::Deny, Decision::Deny),
    ];
    let session = SessionGrants::default();
    for gate in Gate::ALL {
        if gate.is_floor() {
            continue;
        }
        for (mode, expected) in cases {
            let cfg = cfg_with(gate, *mode);
            let decision = decide(&cfg, &session, &GateRequest::new(gate));
            assert_eq!(
                &decision,
                expected,
                "gate {} as {}",
                gate.key(),
                mode.as_str()
            );
        }
    }
}

/// A config `deny` beats a grant, an override and session YOLO — even a
/// grant recorded before the config changed — and an override to allow on
/// it is refused.
#[test]
fn deny_beats_every_session_setting() {
    let mut session = SessionGrants::default();
    session
        .grant(Gate::Mcp, None)
        .unwrap_or_else(|e| panic!("{e}"));
    session.set_yolo(true);

    let cfg = cfg_with(Gate::Mcp, ApprovalMode::Deny);

    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Mcp)),
        Decision::Deny
    );
    let refusal = session
        .set_override(&cfg, Gate::Mcp, Override::Allow)
        .unwrap_err();
    assert_eq!(refusal, Refusal::ConfigDenies(Gate::Mcp));
}

/// The floor is never overridden or YOLO'd — but a floor gate the config
/// denies is still denied.
#[test]
fn the_floor_is_always_asked() {
    for gate in [Gate::NewHosts, Gate::SandboxEscape, Gate::Restart] {
        let mut cfg = cfg_with(gate, ApprovalMode::Ask);
        cfg.yolo = true;
        let mut session = SessionGrants::default();
        session.set_yolo(true);
        assert_eq!(
            decide(&cfg, &session, &GateRequest::new(gate)),
            ask(true),
            "floor gate {}",
            gate.key()
        );
    }

    let cfg = cfg_with(Gate::Restart, ApprovalMode::Allow);
    assert_eq!(
        decide(
            &cfg,
            &SessionGrants::default(),
            &GateRequest::new(Gate::Restart)
        ),
        ask(true)
    );

    let mut req = GateRequest::new(Gate::Config);
    req.key_paths = vec!["approvals.yolo".to_string()];
    let cfg = cfg_with(Gate::Config, ApprovalMode::Allow);
    assert_eq!(decide(&cfg, &SessionGrants::default(), &req), ask(true));

    let mut req = GateRequest::new(Gate::Config);
    req.key_paths = vec!["chat.glyphs".to_string()];
    assert_eq!(
        decide(&cfg, &SessionGrants::default(), &req),
        allow(AllowSource::Config)
    );

    let mut session = SessionGrants::default();
    let refusal = session
        .grant(Gate::NewHosts, Some("h".to_string()))
        .unwrap_err();
    assert_eq!(refusal, Refusal::NotGrantable(Gate::NewHosts));
    for gate in [Gate::NewHosts, Gate::Restart] {
        let cfg = ApprovalsConfig::default();
        let refusal = session
            .set_override(&cfg, gate, Override::Allow)
            .unwrap_err();
        assert!(
            refusal == Refusal::Floor(gate),
            "{} override: {refusal}",
            gate.key()
        );
    }

    let cfg = ApprovalsConfig {
        yolo: true,
        ..cfg_with(Gate::Restart, ApprovalMode::Deny)
    };
    let mut session = SessionGrants::default();
    session.set_yolo(true);
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Restart)),
        Decision::Deny
    );
}

/// YOLO allows what would ask, and only that: a deny still denies and the
/// floor still asks, and a session YOLO-off beats config `yolo = true`.
#[test]
fn yolo_allows_only_what_would_ask() {
    let mut cfg = cfg_with(Gate::Sudo, ApprovalMode::Ask);
    cfg.mcp = GateSetting::new(ApprovalMode::Deny);

    let mut session = SessionGrants::default();
    session.set_yolo(true);
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Sudo)),
        allow(AllowSource::Yolo)
    );
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Mcp)),
        Decision::Deny
    );
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Restart)),
        ask(true)
    );

    let cfg = ApprovalsConfig {
        yolo: true,
        ..ApprovalsConfig::default()
    };
    let mut session = SessionGrants::default();
    session.set_yolo(false);
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Sudo)),
        ask(false)
    );
}

/// The safe mode runs the classifier: a listed command allows (source
/// safe), an unlisted one asks with the reason, `add` and `remove` shift
/// the set, and YOLO allows what the classifier refused.
#[test]
fn safe_mode_runs_the_classifier() {
    let mut cfg = cfg_with(Gate::Commands, ApprovalMode::Safe);
    let session = SessionGrants::default();
    let req = |cmd: &str| {
        let mut r = GateRequest::new(Gate::Commands);
        r.command = Some(cmd.to_string());
        r
    };

    assert_eq!(
        decide(&cfg, &session, &req("ls -la")),
        allow(AllowSource::Safe)
    );
    assert_eq!(
        decide(&cfg, &session, &req("rm -rf x")),
        Decision::Ask {
            floor: false,
            not_safe: Some(NotSafe::NotListed("rm".to_string())),
        }
    );

    cfg.safe_commands.add = vec!["htop".to_string()];
    assert_eq!(
        decide(&cfg, &session, &req("htop -d 5")),
        allow(AllowSource::Safe)
    );
    cfg.safe_commands.remove = vec!["cat".to_string()];
    assert_eq!(
        decide(&cfg, &session, &req("cat f")),
        Decision::Ask {
            floor: false,
            not_safe: Some(NotSafe::NotListed("cat".to_string())),
        }
    );

    let mut session = SessionGrants::default();
    session.set_yolo(true);
    assert_eq!(
        decide(&cfg, &session, &req("rm -rf x")),
        allow(AllowSource::Yolo)
    );

    let cfg = cfg_with(Gate::RemoteCommands, ApprovalMode::Safe);
    let session = SessionGrants::default();
    let mut req = GateRequest::new(Gate::RemoteCommands);
    req.command = Some("ls -la".to_string());
    assert_eq!(decide(&cfg, &session, &req), allow(AllowSource::Safe));

    let cfg = cfg_with(Gate::Commands, ApprovalMode::Safe);
    assert_eq!(
        decide(
            &cfg,
            &SessionGrants::default(),
            &GateRequest::new(Gate::Commands)
        ),
        ask(false)
    );
}

/// A scoped grant covers only its scope, a whole-gate grant covers every
/// scope, revocation clears both, and a non-grantable gate is refused.
#[test]
fn session_grants_cover_their_scope() {
    let mut cfg = cfg_with(Gate::FileEdits, ApprovalMode::Ask);
    cfg.commands = GateSetting::new(ApprovalMode::Ask);
    let mut session = SessionGrants::default();
    session
        .grant(Gate::FileEdits, Some("/etc/hosts".to_string()))
        .unwrap_or_else(|e| panic!("{e}"));

    assert_eq!(
        decide(
            &cfg,
            &session,
            &GateRequest::scoped(Gate::FileEdits, "/etc/hosts")
        ),
        allow(AllowSource::Session)
    );
    assert_eq!(
        decide(
            &cfg,
            &session,
            &GateRequest::scoped(Gate::FileEdits, "/etc/passwd")
        ),
        ask(false)
    );

    session
        .grant(Gate::Commands, None)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decide(
            &cfg,
            &session,
            &GateRequest::scoped(Gate::Commands, "web-1")
        ),
        allow(AllowSource::Session)
    );

    session.revoke(Gate::FileEdits);
    assert_eq!(
        decide(
            &cfg,
            &session,
            &GateRequest::scoped(Gate::FileEdits, "/etc/hosts")
        ),
        ask(false),
        "revoking file_edits drops its scoped grant"
    );
    assert_eq!(
        decide(
            &cfg,
            &session,
            &GateRequest::scoped(Gate::Commands, "web-1")
        ),
        allow(AllowSource::Session),
        "revoking one gate leaves another gate's grant"
    );
    session.revoke(Gate::Commands);
    assert_eq!(
        decide(
            &cfg,
            &session,
            &GateRequest::scoped(Gate::Commands, "web-1")
        ),
        ask(false),
        "revoking commands drops its whole-gate grant"
    );

    let mut overridden = SessionGrants::default();
    overridden
        .set_override(&cfg, Gate::FileEdits, Override::Allow)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decide(&cfg, &overridden, &GateRequest::new(Gate::FileEdits)),
        allow(AllowSource::Session)
    );
    overridden.revoke(Gate::FileEdits);
    assert_eq!(
        decide(&cfg, &overridden, &GateRequest::new(Gate::FileEdits)),
        ask(false),
        "revoke clears the gate's override too"
    );

    let cfg = cfg_with(Gate::Commands, ApprovalMode::Ask);
    let mut fresh = SessionGrants::default();
    fresh.set_yolo(true);
    assert_eq!(
        decide(&cfg, &fresh, &GateRequest::scoped(Gate::Commands, "web-1")),
        allow(AllowSource::Yolo)
    );
    fresh.revoke_all();
    assert_eq!(
        decide(&cfg, &fresh, &GateRequest::scoped(Gate::Commands, "web-1")),
        ask(false),
        "revoke_all clears the session's YOLO too"
    );

    let mut session = SessionGrants::default();
    let refusal = session.grant(Gate::UserShell, None).unwrap_err();
    assert_eq!(refusal, Refusal::NotGrantable(Gate::UserShell));
    assert!(refusal.to_string().contains("user_shell"), "{refusal}");
}

/// An override follows the precedence: allow on an ask gate allows, ask on
/// an allow gate asks, an ask override beats a grant, and every refusal's
/// text names the gate.
#[test]
fn session_overrides_follow_the_precedence() {
    let mut cfg = cfg_with(Gate::Sudo, ApprovalMode::Ask);
    cfg.mcp = GateSetting::new(ApprovalMode::Allow);

    let mut session = SessionGrants::default();
    session
        .set_override(&cfg, Gate::Sudo, Override::Allow)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Sudo)),
        allow(AllowSource::Session)
    );

    let mut session = SessionGrants::default();
    session
        .set_override(&cfg, Gate::Mcp, Override::Ask)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Mcp)),
        ask(false),
        "an ask override beats the config's allow"
    );

    let cfg_ask = cfg_with(Gate::Sudo, ApprovalMode::Ask);
    let mut session = SessionGrants::default();
    session
        .grant(Gate::Sudo, None)
        .unwrap_or_else(|e| panic!("{e}"));
    session
        .set_override(&cfg_ask, Gate::Sudo, Override::Ask)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decide(&cfg_ask, &session, &GateRequest::new(Gate::Sudo)),
        ask(false)
    );

    let mut deny_cfg = cfg_with(Gate::Mcp, ApprovalMode::Deny);
    deny_cfg.commands = GateSetting::new(ApprovalMode::Ask);
    let mut session = SessionGrants::default();
    let refusal = session
        .set_override(&deny_cfg, Gate::Mcp, Override::Allow)
        .unwrap_err();
    assert!(refusal.to_string().contains("mcp"), "{refusal}");
    let refusal = session.grant(Gate::UserShell, None).unwrap_err();
    assert!(refusal.to_string().contains("user_shell"), "{refusal}");
    let cfg = ApprovalsConfig::default();
    let refusal = session
        .set_override(&cfg, Gate::Restart, Override::Allow)
        .unwrap_err();
    assert!(refusal.to_string().contains("restart"), "{refusal}");
}

/// `touches_approvals` is exact: the section itself and anything under it,
/// never a name that merely starts the same.
#[test]
fn approvals_key_paths_are_the_config_floor() {
    for path in [
        "approvals",
        "approvals.commands",
        "approvals.safe_commands.add[0]",
    ] {
        assert!(touches_approvals(path), "{path} touches approvals");
    }
    for path in ["approvalsx", "chat.glyphs", "sandbox.profile.approvals"] {
        assert!(!touches_approvals(path), "{path} does not touch approvals");
    }
}

/// A `preapproved` request (an MCP server's `auto_approve` entry) is an
/// allow with the config source under `ask`, still refused under `deny`,
/// and still asked when the session overrides the gate to `ask`.
#[test]
fn a_preapproved_request_is_a_config_allow() {
    let cfg = cfg_with(Gate::Mcp, ApprovalMode::Ask);
    let session = SessionGrants::default();
    let mut req = GateRequest::new(Gate::Mcp);
    req.preapproved = true;
    assert_eq!(
        decide(&cfg, &session, &req),
        allow(AllowSource::Config),
        "a preapproved ask-gate request is a config allow"
    );

    let cfg = cfg_with(Gate::Mcp, ApprovalMode::Deny);
    assert_eq!(
        decide(&cfg, &session, &req),
        Decision::Deny,
        "deny still wins over preapproved"
    );

    let cfg = cfg_with(Gate::Mcp, ApprovalMode::Ask);
    let mut session = SessionGrants::default();
    session
        .set_override(&cfg, Gate::Mcp, Override::Ask)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decide(&cfg, &session, &req),
        ask(false),
        "a session ask-override beats preapproved"
    );
}

/// The prompts gate (08a): a default config asks, it is not a floor gate,
/// and it is never grantable — no session grant, override offer or YOLO
/// covers a role write.
#[test]
fn the_prompts_gate_defaults_to_ask_and_is_never_granted() {
    assert_eq!(
        Gate::Prompts.setting(&ApprovalsConfig::default()).mode(),
        ApprovalMode::Ask,
        "the default config's prompts mode is ask"
    );
    assert!(!Gate::Prompts.is_floor(), "prompts is not a floor gate");
    assert!(
        !Gate::Prompts.grantable(),
        "prompts is never granted: not by [A], not by a session grant"
    );
    let mut session = SessionGrants::default();
    let refusal = session.grant(Gate::Prompts, None).unwrap_err();
    assert_eq!(refusal, Refusal::NotGrantable(Gate::Prompts));
    let mut cfg = ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    session
        .set_override(&cfg, Gate::Prompts, Override::Allow)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Prompts)),
        allow(AllowSource::Session),
        "an override behaves as for any other non-floor gate"
    );
    cfg.prompts = GateSetting::new(ApprovalMode::Allow);
    cfg.yolo = true;
    let mut session = SessionGrants::default();
    session.set_yolo(true);
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Prompts)),
        allow(AllowSource::Config),
        "config allow behaves as for any other non-floor gate"
    );
    let cfg = cfg_with(Gate::Prompts, ApprovalMode::Deny);
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::Prompts)),
        Decision::Deny
    );
}

/// An `[A]` on the sandbox-escape prompt grants the gate for the session:
/// later escapes are allowed as a session allow, without a prompt, while
/// the other floor gates still ask. YOLO and an override never cover it.
#[test]
fn an_escape_grant_covers_later_escapes() {
    let cfg = cfg_with(Gate::SandboxEscape, ApprovalMode::Ask);
    let mut session = SessionGrants::default();
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::SandboxEscape)),
        ask(true),
        "the first escape asks, on the floor"
    );

    session
        .grant(Gate::SandboxEscape, None)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::SandboxEscape)),
        allow(AllowSource::Session),
        "the session grant covers the later escapes"
    );

    let other = cfg_with(Gate::NewHosts, ApprovalMode::Ask);
    assert_eq!(
        decide(&other, &session, &GateRequest::new(Gate::NewHosts)),
        ask(true),
        "a NewHosts request in the same session still asks"
    );
}

/// YOLO never covers the sandbox-escape floor: with YOLO on and no grant,
/// an escape asks.
#[test]
fn yolo_still_asks_for_an_escape() {
    let mut cfg = cfg_with(Gate::SandboxEscape, ApprovalMode::Ask);
    cfg.yolo = true;
    let mut session = SessionGrants::default();
    session.set_yolo(true);
    assert_eq!(
        decide(&cfg, &session, &GateRequest::new(Gate::SandboxEscape)),
        ask(true),
        "YOLO does not skip the escape"
    );
}

/// A session override of the sandbox escape is refused, as for any floor
/// gate.
#[test]
fn an_escape_override_is_still_refused() {
    let cfg = ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    let refusal = session
        .set_override(&cfg, Gate::SandboxEscape, Override::Allow)
        .unwrap_err();
    assert_eq!(refusal, Refusal::Floor(Gate::SandboxEscape));
    assert!(refusal.to_string().contains("sandbox_escape"), "{refusal}");
}
