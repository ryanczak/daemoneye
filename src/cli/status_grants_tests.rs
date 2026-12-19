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
