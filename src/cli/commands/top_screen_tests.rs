//! The section builders' tests (M52 09c1). Every builder is pure, so the
//! tests need no HOME and no daemon: the panels are built by hand and the
//! lines are read by joining their spans, measured with `unicode_width`
//! the way the status bar's tests measure theirs.

use super::*;
use crate::cli::palette::{ColorDepth, Palette};
use crate::cli::status_glyphs::{ASCII, EMOJI, SYMBOLS};
use crate::config::glyphs::glyph_set_by_name;
use crate::ipc::AlertBadge;

fn palette() -> Palette {
    Palette::for_depth(ColorDepth::Truecolor)
}

fn glyphs(name: &str) -> &'static GlyphSet {
    glyph_set_by_name(name).expect("a shipped dialect")
}

fn text_of(line: &Line<'static>) -> String {
    line.spans.iter().map(|s| s.content.clone()).collect()
}

fn width_of(line: &Line<'static>) -> usize {
    unicode_width::UnicodeWidthStr::width(text_of(line).as_str())
}

fn alert(severity: &str, name: &str, fingerprint: &str) -> AlertBadge {
    AlertBadge {
        fingerprint: fingerprint.to_string(),
        name: name.to_string(),
        severity: severity.to_string(),
        first_seen_unix: 1_800_000_000 - 180,
        last_seen_unix: 1_800_000_000 - 30,
    }
}

fn failure(id: &str, subject: &str, outcome: &str) -> FailureRow {
    FailureRow {
        id: id.to_string(),
        subject: subject.to_string(),
        outcome: outcome.to_string(),
        summary: Some("disk is full".to_string()),
    }
}

#[test]
fn needs_you_lines_carry_their_tone() {
    let now_unix = 1_800_000_000;
    let alerts = AlertsPanel::Rows(vec![
        alert("critical", "ScrappyHighMemory", "fp-1"),
        alert("warning", "HighCPU", "fp-2"),
    ]);
    let failures = vec![failure("r1", "job:weather", "hard-fail")];
    let items = needs_you(
        &alerts,
        &ShellsPanel::Rows(Vec::new()),
        &failures,
        glyphs("emoji"),
        now_unix,
        120,
    );
    assert_eq!(items.len(), 3, "two alerts then a failure: {items:?}");
    assert_eq!(
        items[0].tone,
        Tone::Bad,
        "a critical alert reads bad: {items:?}"
    );
    assert_eq!(
        items[1].tone,
        Tone::Warn,
        "a warning alert reads warn: {items:?}"
    );
    assert_eq!(items[2].tone, Tone::Bad, "a failure reads bad: {items:?}");
    let down = needs_you(
        &AlertsPanel::DaemonDown,
        &ShellsPanel::Rows(Vec::new()),
        &[],
        glyphs("emoji"),
        now_unix,
        120,
    );
    assert_eq!(
        down[0].tone,
        Tone::Bad,
        "the daemon-down line reads bad: {down:?}"
    );
}

#[test]
fn an_overdue_job_reads_overdue_and_warns() {
    let now: DateTime<Utc> = "2026-12-23T12:00:00Z".parse().expect("fixed now");
    let job = JobRow {
        name: "weather-digest".to_string(),
        next_run: Some(now - chrono::Duration::seconds(90)),
        last_error: None,
        history: vec![JobOutcome::Ok],
    };
    let items = jobs(std::slice::from_ref(&job), &SYMBOLS, now, 120);
    let line = text_of(&items[0].line);
    assert!(
        line.contains("overdue 1m"),
        "the overdue age replaces next: {line:?}"
    );
    assert!(!line.contains("next 0s"), "no next line remains: {line:?}");
    assert_eq!(items[0].tone, Tone::Warn, "overdue reads warn: {items:?}");
}

/// The rest of the tones: an info alert is plain, a stale run warns, and a
/// job whose newest run failed warns while one whose older run failed does
/// not.
#[test]
fn stale_runs_failing_jobs_and_info_alerts_carry_their_tone() {
    let info = needs_you(
        &AlertsPanel::Rows(vec![alert("info", "Note", "fp-3")]),
        &ShellsPanel::Rows(Vec::new()),
        &[],
        glyphs("emoji"),
        1_800_000_000,
        120,
    );
    assert_eq!(info[0].tone, Tone::Plain, "an info alert is plain");
    let stale = TopRunRow {
        id: "stale".to_string(),
        kind: "ghost".to_string(),
        subject: "watch ← tick".to_string(),
        state: "running".to_string(),
        turns: 1,
        age_s: 400,
        liveness: Liveness::Stale,
    };
    let items = working(&[stale], &ShellsPanel::Rows(Vec::new()), 1_800_000_000, 120);
    assert_eq!(items[0].tone, Tone::Warn, "a stale run warns");
    let now: DateTime<Utc> = "2026-12-23T12:00:00Z".parse().expect("fixed now");
    let job = |history: Vec<JobOutcome>| JobRow {
        name: "j".to_string(),
        next_run: Some(now + chrono::Duration::hours(1)),
        last_error: None,
        history,
    };
    let rows = jobs(
        &[
            job(vec![JobOutcome::Ok, JobOutcome::Failed]),
            job(vec![JobOutcome::Failed, JobOutcome::Ok]),
        ],
        &SYMBOLS,
        now,
        120,
    );
    assert_eq!(rows[0].tone, Tone::Warn, "the newest run failed");
    assert_eq!(rows[1].tone, Tone::Plain, "only an older run failed");
}

#[test]
fn needs_you_lists_alerts_then_failures() {
    let now_unix = 1_800_000_000;
    let alerts = AlertsPanel::Rows(vec![alert("critical", "ScrappyHighMemory", "fp-1")]);
    let failures = vec![failure("r1", "job:weather", "hard-fail")];
    let items = needs_you(
        &alerts,
        &ShellsPanel::Rows(Vec::new()),
        &failures,
        glyphs("emoji"),
        now_unix,
        120,
    );
    assert_eq!(items.len(), 2, "an alert then a failure: {items:?}");
    assert_eq!(items[0].section, Section::NeedsYou);
    assert_eq!(items[0].target, Some(Target::Alert("fp-1".to_string())));
    let first = text_of(&items[0].line);
    assert!(
        first.starts_with(EMOJI.alert_critical),
        "the critical glyph leads: {first:?}"
    );
    assert!(
        first.contains("ScrappyHighMemory"),
        "the alert's name is drawn: {first:?}"
    );
    assert!(
        first.contains("firing 3m"),
        "the firing age is drawn: {first:?}"
    );
    assert_eq!(items[1].target, Some(Target::Run("r1".to_string())));
    let second = text_of(&items[1].line);
    assert!(
        second.contains(EMOJI.job_failed),
        "the failure glyph is drawn: {second:?}"
    );
    assert!(
        second.contains("job:weather"),
        "the subject is drawn: {second:?}"
    );
}

#[test]
fn a_daemon_down_alerts_panel_gives_one_line_without_a_target() {
    let items = needs_you(
        &AlertsPanel::DaemonDown,
        &ShellsPanel::Rows(Vec::new()),
        &[],
        glyphs("emoji"),
        0,
        120,
    );
    assert_eq!(items.len(), 1, "one daemon-down line: {items:?}");
    assert_eq!(items[0].target, None, "nothing to open: {items:?}");
    assert!(
        text_of(&items[0].line).contains(EMOJI.daemon_down),
        "the daemon-down glyph is drawn: {:?}",
        text_of(&items[0].line)
    );
}

#[test]
fn working_shows_live_runs_and_busy_shells_only() {
    let now_unix = 1_800_000_000;
    let runs = vec![
        TopRunRow {
            id: "live".to_string(),
            kind: "scheduled".to_string(),
            subject: "job:nightly".to_string(),
            state: "running".to_string(),
            turns: 2,
            age_s: 120,
            liveness: Liveness::Live,
        },
        TopRunRow {
            id: "stale".to_string(),
            kind: "ghost".to_string(),
            subject: "watch ← tick".to_string(),
            state: "running".to_string(),
            turns: 1,
            age_s: 400,
            liveness: Liveness::Stale,
        },
        TopRunRow {
            id: "dead".to_string(),
            kind: "chat".to_string(),
            subject: "chat:abcd1234".to_string(),
            state: "running".to_string(),
            turns: 1,
            age_s: 400,
            liveness: Liveness::Dead,
        },
        TopRunRow {
            id: "done".to_string(),
            kind: "chat".to_string(),
            subject: "chat:abcd1234".to_string(),
            state: "complete".to_string(),
            turns: 9,
            age_s: 4000,
            liveness: Liveness::Done,
        },
    ];
    let shell = |id: &str, foreground: Option<&str>, exited: Option<u64>| ShellInfo {
        id: id.to_string(),
        host: "local".to_string(),
        owner: "chat:abcd1234".to_string(),
        started_unix: now_unix - 60,
        dedicated: false,
        exited_unix: exited,
        last_command: None,
        foreground: foreground.map(str::to_string),
        last_line: None,
        programs: Vec::new(),
        sandbox: None,
        profile: None,
        where_label: None,
    };
    let shells = ShellsPanel::Rows(vec![
        shell("s1", Some("running cargo test"), None),
        shell("s2", Some("shell prompt"), None),
        shell("s3", Some("running x"), Some(now_unix - 10)),
        shell("s4", Some("unknown"), None),
    ]);
    let items = working(&runs, &shells, now_unix, 120);
    let ids: Vec<String> = items
        .iter()
        .map(|i| text_of(&i.line))
        .map(|t| t.split(' ').next().unwrap_or_default().to_string())
        .collect();
    assert_eq!(
        ids,
        vec!["live", "stale", "s1", "s2"],
        "runs, the busy shell, then the idle one at its prompt: {ids:?}"
    );
    assert_eq!(items[0].target, Some(Target::Run("live".to_string())));
    assert_eq!(items[2].target, Some(Target::Shell("s1".to_string())));
    // The idle shell reads Dim and comes last, so folding hides it first.
    assert_eq!(items[3].tone, Tone::Dim, "an idle shell reads Dim");
    let stale = text_of(&items[1].line);
    assert!(
        stale.contains("stale"),
        "the stale run is marked: {stale:?}"
    );
    assert!(!stale.contains(EMOJI.job_dead), "never as dead: {stale:?}");
    assert!(stale.contains("ghost:watch"), "its kind: {stale:?}");
    let live = text_of(&items[0].line);
    assert!(
        live.contains("job:nightly") && !live.contains("scheduled:"),
        "a job subject keeps its own kind word: {live:?}"
    );
    let busy = text_of(&items[2].line);
    assert!(busy.contains("cargo test"), "what the shell runs: {busy:?}");
    assert!(busy.contains("chat:abcd1234"), "the owner: {busy:?}");
}

#[test]
fn a_jobs_line_shows_its_history_and_next_run() {
    let now: DateTime<Utc> = "2026-12-23T12:00:00Z".parse().expect("fixed now");
    let job = JobRow {
        name: "deadman-watchdog".to_string(),
        next_run: Some(now + chrono::Duration::minutes(2)),
        last_error: None,
        history: vec![JobOutcome::Ok, JobOutcome::Ok, JobOutcome::Failed],
    };
    let items = jobs(std::slice::from_ref(&job), &SYMBOLS, now, 120);
    assert_eq!(items.len(), 1);
    let line = text_of(&items[0].line);
    assert!(line.contains("deadman-watchdog"), "the name: {line:?}");
    let marks = format!("{}{}{}", SYMBOLS.job_ok, SYMBOLS.job_ok, SYMBOLS.job_failed);
    assert!(line.contains(&marks), "the history in order: {line:?}");
    assert!(line.contains("next 2m"), "the next run: {line:?}");
    assert_eq!(
        items[0].target,
        Some(Target::Job("deadman-watchdog".to_string()))
    );

    let failed = JobRow {
        name: "weather-digest".to_string(),
        next_run: None,
        last_error: Some("the run's blocker, explained".to_string()),
        history: vec![JobOutcome::Failed],
    };
    let items = jobs(std::slice::from_ref(&failed), &SYMBOLS, now, 120);
    let line = text_of(&items[0].line);
    assert!(
        line.contains("the run's blocker"),
        "the last error stands in for the next run: {line:?}"
    );
    assert!(!line.contains("next"), "no next run is named: {line:?}");
}

#[test]
fn spend_sparkline_scales_to_the_busiest_hour() {
    let mut by_hour = [0.0; 24];
    by_hour[0] = 0.0;
    by_hour[1] = 0.5;
    by_hour[2] = 2.0;
    let spend = SpendPanel {
        by_hour,
        by_kind: vec![("chat".to_string(), 0.07)],
    };
    let budget = BudgetPanel {
        ai_cost: 0.77,
        tokens: 0,
        cap: 5.0,
        refused: 0,
        tok_per_s: 0.0,
    };
    let items = super::spend(&spend, &budget, &SYMBOLS, 120);
    assert_eq!(items.len(), 1);
    let line = text_of(&items[0].line);
    assert!(line.contains("$0.77"), "today's spend: {line:?}");
    assert!(line.contains("of $5.00"), "the cap: {line:?}");
    assert!(
        line.contains(SYMBOLS.spark[7]),
        "cell 2, the busiest hour, is the top cell: {line:?}"
    );
    assert!(
        line.contains(&format!("{}▃█", SYMBOLS.spark[0])),
        "cell 1 is a quarter, cell 0 empty: {line:?}"
    );
    assert_eq!(items[0].target, None, "spend opens nothing");

    let quiet = SpendPanel {
        by_kind: spend.by_kind.clone(),
        ..Default::default()
    };
    let items = super::spend(&quiet, &budget, &SYMBOLS, 120);
    let line = text_of(&items[0].line);
    for cell in SYMBOLS.spark {
        assert!(
            !line.contains(cell),
            "no sparkline when every hour is zero: {line:?}"
        );
    }
}

#[test]
fn section_lines_shrink_to_the_width() {
    let now_unix = 1_800_000_000;
    let g = glyphs("emoji");
    let alerts = AlertsPanel::Rows(vec![alert("critical", "ScrappyHighMemoryUsage", "fp-1")]);
    let failures = vec![failure("r1", "job:weather-digest", "hard-fail")];
    let chat_row = crate::ipc::ChatRow {
        session: "abcdefabcdefabcd".to_string(),
        model: "glm-5".to_string(),
        turn: 7,
        name: Some("deploy".to_string()),
        prompt_tokens: 120_000,
        context_window: 200_000,
        cost_usd: 0.42,
        has_untracked: false,
        busy: true,
        attached: true,
        started_unix: now_unix - 3600,
        shells: 1,
        background: 0,
        sandboxes: 0,
        approvals: crate::ipc::ApprovalState::default(),
    };
    let chats_panel = ChatsPanel::Rows(vec![chat_row.clone()]);
    let runs = vec![TopRunRow {
        id: "a1b2c3d4e5f6a7b8".to_string(),
        kind: "scheduled".to_string(),
        subject: "job:nightly-backup".to_string(),
        state: "running".to_string(),
        turns: 3,
        age_s: 1500,
        liveness: Liveness::Live,
    }];
    let shell = ShellInfo {
        id: "s1".to_string(),
        host: "local".to_string(),
        owner: "chat:abcdefabcdefabcd".to_string(),
        started_unix: now_unix - 300,
        dedicated: false,
        exited_unix: None,
        last_command: None,
        foreground: Some("running cargo test --all-features".to_string()),
        last_line: None,
        programs: Vec::new(),
        sandbox: None,
        profile: None,
        where_label: None,
    };
    let shells = ShellsPanel::Rows(vec![shell]);
    let now: DateTime<Utc> = "2026-12-23T12:00:00Z".parse().expect("fixed now");
    let job = JobRow {
        name: "deadman-watchdog".to_string(),
        next_run: Some(now + chrono::Duration::minutes(2)),
        last_error: None,
        history: vec![JobOutcome::Ok; 8],
    };
    let jobs_rows = vec![job];
    let mut by_hour = [0.0; 24];
    by_hour[9] = 0.5;
    let spend_panel = SpendPanel {
        by_hour,
        by_kind: vec![("chat".to_string(), 0.07), ("watchdog".to_string(), 0.01)],
    };
    let budget = BudgetPanel {
        ai_cost: 0.77,
        tokens: 0,
        cap: 0.0,
        refused: 0,
        tok_per_s: 0.0,
    };
    let activity = vec![ActivityRow {
        time: "18:20:00".to_string(),
        name: "alert_resolved".to_string(),
        summary: "ScrappyHighMemoryUsage went quiet".to_string(),
    }];
    let now_instant = std::time::Instant::now();
    for width in [120u16, 30] {
        let sections = [
            needs_you(&alerts, &shells, &failures, g, now_unix, width),
            chats(&chats_panel, g, &palette(), now_instant, now_unix, width),
            working(&runs, &shells, now_unix, width),
            jobs(&jobs_rows, g, now, width),
            spend(&spend_panel, &budget, g, width),
            recent(&activity, width),
        ];
        for (i, section) in sections.iter().enumerate() {
            for item in section {
                assert!(
                    width_of(&item.line) <= width as usize,
                    "section {i} overflows at width {width}: {:?}",
                    text_of(&item.line)
                );
            }
        }
        if width == 30 {
            let alert_line = &sections[0][0];
            assert!(
                text_of(&alert_line.line).contains("ScrappyHighMemoryUsage"),
                "the alert's name survives at 30: {:?}",
                text_of(&alert_line.line)
            );
        }
    }
}

#[test]
fn recent_shows_time_name_and_summary_oldest_first() {
    let activity = vec![
        ActivityRow {
            time: "18:20:00".to_string(),
            name: "alert_resolved".to_string(),
            summary: "ScrappyHighMemoryUsage went quiet".to_string(),
        },
        ActivityRow {
            time: "18:25:00".to_string(),
            name: "run_finished".to_string(),
            summary: "job:nightly complete".to_string(),
        },
    ];
    let items = recent(&activity, 120);
    assert_eq!(items.len(), 2);
    let first = text_of(&items[0].line);
    assert!(first.starts_with("18:20:00"), "the time leads: {first:?}");
    assert!(
        first.contains("alert_resolved"),
        "the event name: {first:?}"
    );
    assert!(first.contains("went quiet"), "the summary: {first:?}");
    assert_eq!(items[0].target, None, "recent opens nothing");
}

#[test]
fn chat_rows_carry_their_session_as_the_target() {
    let row = crate::ipc::ChatRow {
        session: "abcdefabcdefabcd".to_string(),
        model: "glm-5".to_string(),
        turn: 1,
        name: None,
        prompt_tokens: 0,
        context_window: 0,
        cost_usd: 0.0,
        has_untracked: false,
        busy: false,
        attached: false,
        started_unix: 0,
        shells: 0,
        background: 0,
        sandboxes: 0,
        approvals: crate::ipc::ApprovalState::default(),
    };
    let items = chats(
        &ChatsPanel::Rows(vec![row]),
        glyphs("emoji"),
        &palette(),
        std::time::Instant::now(),
        1_800_000_000,
        120,
    );
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].target,
        Some(Target::Chat("abcdefabcdefabcd".to_string()))
    );
    assert_eq!(items[0].section, Section::Chats);
}

#[test]
fn the_ascii_dialects_failure_mark_is_ascii() {
    let now_unix = 1_800_000_000;
    let failures = vec![failure("r1", "job:weather", "hard-fail")];
    let items = needs_you(
        &AlertsPanel::Rows(vec![]),
        &ShellsPanel::Rows(Vec::new()),
        &failures,
        &ASCII,
        now_unix,
        120,
    );
    let line = text_of(&items[0].line);
    assert!(
        line.contains(ASCII.job_failed),
        "the ascii failure mark: {line:?}"
    );
}

/// A lead wider than the width is clipped, never dropped: the row still
/// names what it is.
#[test]
fn a_lead_wider_than_the_width_is_clipped_not_dropped() {
    let job = JobRow {
        name: "a-very-long-job-name-that-will-not-fit-here".to_string(),
        next_run: None,
        last_error: None,
        history: Vec::new(),
    };
    let items = super::jobs(&[job], &ASCII, chrono::Utc::now(), 20);
    let line = text_of(&items[0].line);
    assert!(
        line.starts_with("a-very"),
        "the clipped name leads: {line:?}"
    );
    assert!(
        unicode_width::UnicodeWidthStr::width(line.as_str()) <= 20,
        "the line fits: {line:?}"
    );
}

/// A failure's subject is its lead: at a narrow width the outcome goes
/// first, and a multi-line summary keeps only its first line.
#[test]
fn a_failure_keeps_its_subject_and_one_summary_line() {
    let mut row = failure("r1", "job:weather-digest", "hard-fail");
    row.summary = Some("disk is full\nsecond line".to_string());
    let wide = needs_you(
        &AlertsPanel::Rows(vec![]),
        &ShellsPanel::Rows(Vec::new()),
        &[row.clone()],
        &ASCII,
        0,
        120,
    );
    let wide = text_of(&wide[0].line);
    assert!(wide.contains("disk is full"), "the summary: {wide:?}");
    assert!(!wide.contains("second line"), "one line only: {wide:?}");
    let narrow = needs_you(
        &AlertsPanel::Rows(vec![]),
        &ShellsPanel::Rows(Vec::new()),
        &[row],
        &ASCII,
        0,
        22,
    );
    let narrow = text_of(&narrow[0].line);
    assert!(
        narrow.contains("job:weather"),
        "the subject stays: {narrow:?}"
    );
}

/// A shell row leads with its where-label: a busy local shell's row names
/// its label, an idle sandbox shell's row names its label, and a shell with
/// no label (an older daemon) falls back to the bare id. The target stays
/// the shell id, so Enter still opens the attach view. A blocked program's
/// NEEDS YOU item names the label too.
#[test]
fn top_rows_name_where_a_shell_runs() {
    let now_unix = 1_800_000_000;
    let mk = |id: &str,
              owner: &str,
              foreground: Option<&str>,
              label: Option<&str>,
              programs: Vec<String>| ShellInfo {
        id: id.to_string(),
        host: "local".to_string(),
        owner: owner.to_string(),
        started_unix: now_unix - 60,
        dedicated: false,
        exited_unix: None,
        last_command: None,
        foreground: foreground.map(str::to_string),
        last_line: None,
        programs,
        sandbox: None,
        profile: None,
        where_label: label.map(str::to_string),
    };
    let busy = mk(
        "s1",
        "chat:abcd1234",
        Some("running cargo test"),
        Some("matt@bender:s1"),
        Vec::new(),
    );
    let idle = mk(
        "s2",
        "chat:abcd1234",
        Some("shell prompt"),
        Some("agent@sbx-dev:s2"),
        Vec::new(),
    );
    let unlabelled = mk(
        "s3",
        "chat:abcd1234",
        Some("shell prompt"),
        None,
        Vec::new(),
    );
    let shells = ShellsPanel::Rows(vec![busy, idle, unlabelled]);
    let items = working(&[], &shells, now_unix, 120);
    assert_eq!(items.len(), 3, "all three shells are listed: {items:?}");
    let texts: Vec<String> = items.iter().map(|i| text_of(&i.line)).collect();
    assert!(
        texts[0].contains("matt@bender:s1"),
        "the busy local shell leads with its label: {texts:?}"
    );
    assert!(
        texts[1].contains("agent@sbx-dev:s2") && texts[1].contains("idle"),
        "the idle sandbox shell leads with its label: {texts:?}"
    );
    assert!(
        texts[2].contains("s3"),
        "a shell with no label falls back to its id: {texts:?}"
    );
    for (i, id) in items.iter().zip(["s1", "s2", "s3"]) {
        assert_eq!(
            i.target,
            Some(Target::Shell(id.to_string())),
            "the target stays the shell id: {items:?}"
        );
    }

    let blocked = mk(
        "s4",
        "chat:abcd1234",
        Some("running cargo test"),
        Some("agent@sbx-dev:s4"),
        vec!["Program claude (blocked (permission)) title: approve?".to_string()],
    );
    let shells = ShellsPanel::Rows(vec![blocked]);
    let items = needs_you(
        &AlertsPanel::Rows(vec![]),
        &shells,
        &[],
        glyphs("emoji"),
        now_unix,
        120,
    );
    assert_eq!(items.len(), 1, "one blocked item: {items:?}");
    let line = text_of(&items[0].line);
    assert!(
        line.contains("agent@sbx-dev:s4") && line.contains("blocked"),
        "the NEEDS YOU item names the label and the program line: {line:?}"
    );
    assert_eq!(
        items[0].target,
        Some(Target::Shell("s4".to_string())),
        "Enter still opens the shell"
    );
}

/// A shell at its prompt reads idle, Dim, and comes last in `Working`; an
/// exited shell never appears.
#[test]
fn an_idle_shell_is_listed_last_and_dim() {
    let now_unix = 1_800_000_000;
    let shell = |id: &str, foreground: Option<&str>, exited: Option<u64>| ShellInfo {
        id: id.to_string(),
        host: "local".to_string(),
        owner: format!("chat:{id}{id}"),
        started_unix: now_unix - 60,
        dedicated: false,
        exited_unix: exited,
        last_command: None,
        foreground: foreground.map(str::to_string),
        last_line: None,
        programs: Vec::new(),
        sandbox: None,
        profile: None,
        where_label: None,
    };
    let shells = ShellsPanel::Rows(vec![
        shell("s-idle", Some("shell prompt"), None),
        shell("s-exited", Some("shell prompt"), Some(now_unix - 10)),
        shell("s-busy", Some("running cargo test"), None),
    ]);
    let items = working(&[], &shells, now_unix, 120);
    assert_eq!(items.len(), 2, "the exited shell is left out: {items:?}");
    let texts: Vec<String> = items.iter().map(|i| text_of(&i.line)).collect();
    assert!(
        texts[0].contains("s-busy"),
        "the busy shell comes first: {texts:?}"
    );
    assert!(
        texts[1].contains("s-idle") && texts[1].contains("idle"),
        "the idle shell reads idle: {texts:?}"
    );
    assert_eq!(
        items[1].tone,
        Tone::Dim,
        "an idle shell reads Dim: {items:?}"
    );
    assert_eq!(
        items[1].target,
        Some(Target::Shell("s-idle".to_string())),
        "an idle shell opens the attach view"
    );
}

/// A live shell whose program line reads `(blocked` gives a `NEEDS YOU`
/// item with the shell's id, tone Warn; `(error` gives one with tone Bad; a
/// shell whose program is done gives none. The busy shell's `Working` row
/// shows its program line.
#[test]
fn a_blocked_program_needs_you() {
    let now_unix = 1_800_000_000;
    let shell = |id: &str, programs: Vec<String>| ShellInfo {
        id: id.to_string(),
        host: "local".to_string(),
        owner: "chat:abcd1234".to_string(),
        started_unix: now_unix - 60,
        dedicated: false,
        exited_unix: None,
        last_command: None,
        foreground: Some("running cargo test".to_string()),
        last_line: None,
        programs,
        sandbox: None,
        profile: None,
        where_label: None,
    };
    let blocked = shell(
        "s1",
        vec![
            "Program claude (blocked (permission)) title: approve? (error 3)".to_string(),
            "Program vim (working)".to_string(),
        ],
    );
    let errored = shell("s2", vec!["Program make (error) msg: exit 2".to_string()]);
    // An app name carrying a state group, and a title carrying one, never
    // decide the state: this program reports done.
    let done = shell(
        "s3",
        vec!["Program ls (blocked) (done) 40% id:7 title: (blocked)".to_string()],
    );
    let shells = ShellsPanel::Rows(vec![blocked, errored, done]);

    // NEEDS YOU: blocked and error, each with the shell id and its line.
    let items = needs_you(
        &AlertsPanel::Rows(vec![]),
        &shells,
        &[],
        glyphs("emoji"),
        now_unix,
        120,
    );
    assert_eq!(
        items.len(),
        2,
        "one blocked and one error item, the done shell left out: {items:?}"
    );
    assert_eq!(
        items[0].tone,
        Tone::Warn,
        "a blocked program reads Warn: {items:?}"
    );
    assert_eq!(
        items[0].target,
        Some(Target::Shell("s1".to_string())),
        "Enter opens the shell: {items:?}"
    );
    let first = text_of(&items[0].line);
    assert!(
        first.contains("s1") && first.contains("blocked"),
        "the item names the shell and the program line: {first:?}"
    );
    assert_eq!(
        items[1].tone,
        Tone::Bad,
        "an error program reads Bad: {items:?}"
    );
    // Items come after the alerts and before the failures.
    let failures = vec![failure("r9", "job:weather", "hard-fail")];
    let alerts = AlertsPanel::Rows(vec![alert("warning", "HighCPU", "fp-2")]);
    let items = needs_you(&alerts, &shells, &failures, glyphs("emoji"), now_unix, 120);
    let texts: Vec<String> = items.iter().map(|i| text_of(&i.line)).collect();
    let alert_pos = texts
        .iter()
        .position(|t| t.contains("HighCPU"))
        .expect("the alert");
    let blocked_pos = texts
        .iter()
        .position(|t| t.contains("s1"))
        .expect("blocked");
    let fail_pos = texts
        .iter()
        .position(|t| t.contains("job:weather"))
        .expect("failure");
    assert!(
        alert_pos < blocked_pos && blocked_pos < fail_pos,
        "alerts, then the program items, then the failures: {texts:?}"
    );

    // Working: the busy shell shows its first program line, clipped.
    let work = working(&[], &shells, now_unix, 120);
    let first = text_of(&work[0].line);
    assert!(
        first.contains("Program claude"),
        "the shell's first program line is on its Working row: {first:?}"
    );
    // An exited shell's program lines never need the user.
    let mut exited = shell(
        "s4",
        vec!["Program claude (blocked permission)".to_string()],
    );
    exited.exited_unix = Some(now_unix - 10);
    let shells = ShellsPanel::Rows(vec![exited]);
    let items = needs_you(
        &AlertsPanel::Rows(vec![]),
        &shells,
        &[],
        glyphs("emoji"),
        now_unix,
        120,
    );
    assert!(items.is_empty(), "an exited shell is left out: {items:?}");
}

/// A chat row with no client attached reads `detached` and is dim; an
/// attached one stays plain.
#[test]
fn a_detached_chat_row_reads_detached_and_dim() {
    let row = |attached: bool| crate::ipc::ChatRow {
        session: "abcdefabcdefabcd".to_string(),
        model: "glm-5".to_string(),
        turn: 1,
        name: None,
        prompt_tokens: 0,
        context_window: 0,
        cost_usd: 0.0,
        has_untracked: false,
        busy: false,
        attached,
        started_unix: 0,
        shells: 0,
        background: 0,
        sandboxes: 0,
        approvals: crate::ipc::ApprovalState::default(),
    };
    let items = chats(
        &ChatsPanel::Rows(vec![row(false), row(true)]),
        glyphs("emoji"),
        &palette(),
        std::time::Instant::now(),
        1_800_000_000,
        120,
    );
    assert_eq!(items[0].tone, Tone::Dim, "the detached row is dim");
    assert!(
        text_of(&items[0].line).contains("detached"),
        "it says detached: {:?}",
        text_of(&items[0].line)
    );
    assert_eq!(items[1].tone, Tone::Plain, "the attached row is plain");
    assert!(
        text_of(&items[1].line).contains("idle"),
        "it says idle: {:?}",
        text_of(&items[1].line)
    );
}

/// A summary longer than the room left is cut, never dropped: the live
/// close's ghost-start rows showed a time and a name and nothing else.
#[test]
fn a_long_recent_summary_is_cut_not_dropped() {
    let activity = vec![ActivityRow {
        time: "18:20:00".to_string(),
        name: "ghost_lifecycle".to_string(),
        summary: "[Ghost Shell Started] AI-requested ghost shell started for runbook: a-runbook-with-a-long-name and more words".to_string(),
    }];
    let items = recent(&activity, 60);
    let text = text_of(&items[0].line);
    assert!(
        text.contains("[Ghost Shell Started]"),
        "the summary's start is kept: {text:?}"
    );
    assert!(
        unicode_width::UnicodeWidthStr::width(text.as_str()) <= 60,
        "the line fits: {text:?}"
    );
}
