//! Tests for `GrantSummary::from_state` (M51 07c) and the grants segment's
//! reading of the daemon's pushed `ApprovalState`.

use super::*;
use crate::cli::status_bar::{StatusModel, status_bar_line};
use crate::config::approvals::{ApprovalMode, GateSetting};
use crate::daemon::approval::gate::{Gate, SessionGrants};
use crate::daemon::approval::view::approval_state;
use crate::ipc::ApprovalState;

fn state_of(cfg: &crate::config::ApprovalsConfig, session: &SessionGrants) -> ApprovalState {
    approval_state(cfg, session)
}

fn yolo_summary() -> GrantSummary {
    let cfg = crate::config::ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    session.set_yolo(true);
    GrantSummary::from_state(&state_of(&cfg, &session))
}

fn bar_text(grants: GrantSummary, width: u16) -> String {
    let mut m = StatusModel {
        grants,
        ..StatusModel::default()
    };
    m.session_id = "0123456789abcdef".to_string();
    let now = std::time::Instant::now();
    let palette =
        crate::cli::palette::Palette::for_depth(crate::cli::palette::ColorDepth::Truecolor);
    status_bar_line(&m, now, &palette, width)
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect()
}

#[test]
fn the_grant_summary_reads_the_daemons_state() {
    // Defaults: the segment is the shipped default and hidden.
    let cfg = crate::config::ApprovalsConfig::default();
    let summary = GrantSummary::from_state(&state_of(&cfg, &SessionGrants::default()));
    assert!(
        summary.is_default(),
        "defaults give the default summary: {summary:?}"
    );

    // A whole-gate session grant of `scripts` gives `Scope::All`.
    let mut session = SessionGrants::default();
    session.grant(Gate::Scripts, None).expect("scripts grant");
    let summary = GrantSummary::from_state(&state_of(&cfg, &session));
    assert_eq!(summary.scripts, Scope::All, "{summary:?}");

    // Two scoped `scripts` grants give `Named(2)`.
    let mut session = SessionGrants::default();
    session
        .grant(Gate::Scripts, Some("backup.sh".into()))
        .expect("scoped grant");
    session
        .grant(Gate::Scripts, Some("tidy.sh".into()))
        .expect("scoped grant");
    let summary = GrantSummary::from_state(&state_of(&cfg, &session));
    assert_eq!(summary.scripts, Scope::Named(2), "{summary:?}");

    // `scripts = "allow"` in the config alone is not a grant.
    let cfg_allow = crate::config::ApprovalsConfig {
        scripts: GateSetting::new(ApprovalMode::Allow),
        ..crate::config::ApprovalsConfig::default()
    };
    let summary = GrantSummary::from_state(&state_of(&cfg_allow, &SessionGrants::default()));
    assert_eq!(summary.scripts, Scope::None, "{summary:?}");

    // Two `remote_commands` scopes give `hosts == 2`.
    let mut session = SessionGrants::default();
    session
        .grant(Gate::RemoteCommands, Some("web@host1:s0".into()))
        .expect("remote grant");
    session
        .grant(Gate::RemoteCommands, Some("web@host2:s1".into()))
        .expect("remote grant");
    let summary = GrantSummary::from_state(&state_of(&cfg, &session));
    assert_eq!(summary.hosts, 2, "{summary:?}");

    // The session's YOLO on: `yolo` true, and the summary is not default.
    let summary = yolo_summary();
    assert!(summary.yolo, "yolo reads through");
    assert!(
        !summary.is_default(),
        "yolo lights the segment: {summary:?}"
    );
}

#[test]
fn the_yolo_badge_shows_at_every_width() {
    let grants = yolo_summary();
    for width in [200u16, 30] {
        let text = bar_text(grants, width);
        assert!(text.contains("YOLO"), "width {width}: {text:?}");
    }
}

fn commands_allow_summary(
    cfg: &crate::config::ApprovalsConfig,
    session: &SessionGrants,
) -> GrantSummary {
    GrantSummary::from_state(&state_of(cfg, session))
}

#[test]
fn a_session_command_allow_shows_as_a_red_cmds_grant() {
    let cfg = crate::config::ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    session
        .set_override(
            &cfg,
            Gate::Commands,
            crate::daemon::approval::gate::Override::Allow,
        )
        .expect("a commands override");
    let summary = commands_allow_summary(&cfg, &session);
    assert_eq!(summary.cmds, CmdGrant::Cmds, "{summary:?}");
    assert_eq!(summary.active_kinds(), 1, "one active kind: {summary:?}");
    let palette =
        crate::cli::palette::Palette::for_depth(crate::cli::palette::ColorDepth::Truecolor);
    assert_eq!(
        grants_lead_colour(&summary, &palette),
        palette.red(),
        "a commands grant is red: {summary:?}"
    );
    let text = bar_text(summary, 200);
    assert!(text.contains("cmds"), "the wide bar names cmds: {text:?}");

    // `commands = "allow"` in the config gives `Cmds` too.
    let cfg_allow = crate::config::ApprovalsConfig {
        commands: GateSetting::new(ApprovalMode::Allow),
        ..crate::config::ApprovalsConfig::default()
    };
    let summary = commands_allow_summary(&cfg_allow, &SessionGrants::default());
    assert_eq!(summary.cmds, CmdGrant::Cmds, "{summary:?}");
}

#[test]
fn ask_and_safe_commands_hide_the_segment() {
    let cfg = crate::config::ApprovalsConfig::default();
    let summary = commands_allow_summary(&cfg, &SessionGrants::default());
    assert_eq!(
        summary.cmds,
        CmdGrant::None,
        "the safe default: {summary:?}"
    );
    assert!(summary.is_default(), "nothing granted: {summary:?}");
    assert!(
        grants_parts(
            &StatusModel {
                grants: summary,
                ..StatusModel::default()
            },
            &crate::config::glyphs::EMOJI,
            &crate::cli::palette::Palette::for_depth(crate::cli::palette::ColorDepth::Truecolor),
        )
        .is_empty(),
        "no parts without a grant"
    );

    let cfg_ask = crate::config::ApprovalsConfig {
        commands: GateSetting::new(ApprovalMode::Ask),
        ..crate::config::ApprovalsConfig::default()
    };
    let summary = commands_allow_summary(&cfg_ask, &SessionGrants::default());
    assert_eq!(summary.cmds, CmdGrant::None, "an ask gate: {summary:?}");
    assert!(
        summary.is_default(),
        "an ask gate grants nothing: {summary:?}"
    );
}

#[test]
fn a_yolo_command_allow_is_not_a_cmds_grant() {
    let summary = yolo_summary();
    assert_eq!(summary.cmds, CmdGrant::None, "{summary:?}");
}

#[test]
fn the_yolo_badge_renders_once_with_no_empty_core() {
    let grants = yolo_summary();
    for width in [200u16, 60, 30] {
        let text = bar_text(grants, width);
        assert_eq!(
            text.matches("YOLO").count(),
            1,
            "one YOLO at width {width}: {text:?}"
        );
        assert!(
            !text.contains(" grants "),
            "no core without a kind at width {width}: {text:?}"
        );
        assert!(
            !text.contains("grants 0"),
            "no count without a kind at width {width}: {text:?}"
        );
    }
}

#[test]
fn yolo_with_a_grant_shows_the_badge_and_the_core() {
    let cfg = crate::config::ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    session.set_yolo(true);
    session
        .grant(Gate::Scripts, Some("backup.sh".into()))
        .expect("a named scripts grant");
    let summary = commands_allow_summary(&cfg, &session);
    let text = bar_text(summary, 200);
    assert_eq!(text.matches("YOLO").count(), 1, "{text:?}");
    assert!(text.contains("grants 1"), "the core shows: {text:?}");
}
