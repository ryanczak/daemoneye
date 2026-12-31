use super::*;
use crate::cli::commands::top::{
    ActivityRow, AlertsPanel, BudgetPanel, ChatsPanel, FailureRow, ShellsPanel, SpendPanel,
    TopSnapshot, page,
};
use crate::cli::palette::{ColorDepth, Palette};
use crate::cli::status_glyphs::EMOJI;
use crate::ipc::{AlertBadge, FactoryRunSummary};

const NOW: u64 = 1_800_000_000;

fn project(name: &str, state: &str, change: impl FnOnce(&mut FactoryRunSummary)) -> FactoryProject {
    let mut run = FactoryRunSummary {
        run: "r20270115-080000-ab12".into(),
        project: name.into(),
        milestone: "docs/dev/milestones/M2-chat".into(),
        state_word: state.into(),
        phase: 3,
        total_cost_usd: 1.5,
        since: Some(NOW as i64 - 240),
        ..FactoryRunSummary::default()
    };
    change(&mut run);
    FactoryProject {
        name: name.into(),
        repo: format!("/src/{name}"),
        present: true,
        run: Some(run),
    }
}

/// One project of each kind, none in the order it is shown in.
fn projects() -> Vec<FactoryProject> {
    let parked = |retry_at| {
        move |run: &mut FactoryRunSummary| {
            run.park_gate = Some("boundary".into());
            run.park_detail =
                Some("\napprove postgres://bob:hunter2pw@db/x \u{1b}[31m\nmore".into());
            run.retry_at = retry_at;
        }
    };
    vec![
        project("done", "finished", |_| {}),
        project("app", "parked", parked(None)),
        project("limits", "parked", parked(Some(NOW as i64 + 300))),
        project("boxed", "running", |run| {
            run.step = Some("gates".into());
            run.waits_for = Some("a sandbox".into());
        }),
        project("web", "running", |run| {
            run.step = Some("review".into());
            run.phase_id = Some("phase-03-login".into());
        }),
    ]
}

fn snapshot() -> TopSnapshot {
    let alert = |name: &str| AlertBadge {
        fingerprint: name.to_string(),
        name: name.to_string(),
        severity: "critical".to_string(),
        first_seen_unix: NOW - 60,
        last_seen_unix: NOW,
    };
    TopSnapshot {
        taken_at: chrono::DateTime::from_timestamp(NOW as i64, 0).expect("a time"),
        runs: Vec::new(),
        budget: BudgetPanel {
            ai_cost: 0.0,
            tokens: 0,
            cap: 0.0,
            refused: 0,
            tok_per_s: 0.0,
        },
        activity: Vec::<ActivityRow>::new(),
        shells: ShellsPanel::Rows(Vec::new()),
        alerts: AlertsPanel::Rows(vec![alert("DiskFull"), alert("HighCPU")]),
        daemon: None,
        chats: ChatsPanel::Rows(Vec::new()),
        in_flight_runs: Some(Vec::new()),
        jobs: Vec::new(),
        failures: vec![FailureRow {
            id: "r1".to_string(),
            subject: "job:weather".to_string(),
            outcome: "hard-fail".to_string(),
            summary: None,
        }],
        spend: SpendPanel::default(),
        factory: projects(),
    }
}

fn text(item: &ScreenItem) -> String {
    item.line.spans.iter().map(|s| s.content.as_ref()).collect()
}

fn names(items: &[ScreenItem]) -> Vec<&str> {
    let name = |item: &'_ ScreenItem| match &item.target {
        Some(Target::Factory(name)) => name.clone(),
        other => panic!("no project: {other:?}"),
    };
    let found: Vec<String> = items.iter().map(name).collect();
    let known = ["app", "boxed", "done", "limits", "web"];
    let same = |found: &String| known.iter().copied().find(|k| k == found).expect("known");
    found.iter().map(same).collect()
}

#[test]
fn a_project_with_a_question_needs_the_person() {
    let items = factory_needs_you(&projects(), &EMOJI, NOW, 200);
    assert_eq!(names(&items), ["app"], "what ends by itself is not theirs");
    let shown = text(&items[0]);
    for part in [
        EMOJI.alert_warning,
        "app",
        "boundary 4m",
        "M2-chat",
        "phase 3",
        "$1.50",
    ] {
        assert!(shown.contains(part), "no {part:?}: {shown}");
    }
    assert!(shown.contains("approve <DB_URL>"), "masked: {shown}");
    assert!(
        !shown.contains('\u{1b}') && !shown.contains("more"),
        "{shown:?}"
    );
    assert_eq!(
        (items[0].section, items[0].tone),
        (Section::NeedsYou, Tone::Warn)
    );
}

#[test]
fn the_other_projects_are_in_the_overviews_order() {
    let items = factory(&projects(), NOW, 200);
    assert_eq!(names(&items), ["web", "limits", "boxed", "done"]);
    let shown: Vec<String> = items.iter().map(text).collect();
    for (row, part) in [
        (0, "phase 3 (phase-03-login)"),
        (0, "review 4m"),
        (1, "boundary, tries again in 5m"),
        (2, "gates waits for a sandbox"),
        (3, "M2-chat · last run finished · $1.50"),
    ] {
        assert!(shown[row].contains(part), "no {part:?}: {shown:?}");
    }
    let tones: Vec<Tone> = items.iter().map(|item| item.tone).collect();
    assert_eq!(tones, [Tone::Plain, Tone::Plain, Tone::Plain, Tone::Dim]);
    assert!(items.iter().all(|item| item.section == Section::Factory));
}

#[test]
fn a_long_question_is_cut_to_the_room_there_is() {
    let mut all = projects();
    let run = all[1].run.as_mut().expect("a run");
    run.park_detail = Some("approve the scope in docs/dev/milestones/M2-chat/README.md".into());
    for width in [80, 98] {
        let shown = text(&factory_needs_you(&all, &EMOJI, NOW, width)[0]);
        assert!(
            shown.contains("$1.50 · approve the") && shown.contains('…'),
            "{shown}"
        );
        assert!(shown.width() <= usize::from(width), "{shown}");
    }
}

#[test]
fn a_narrow_row_keeps_its_name_and_state() {
    let items = factory(&projects(), NOW, 24);
    let shown = text(&items[0]);
    assert!(
        shown.contains("web") && shown.contains("review 4m"),
        "{shown}"
    );
    assert!(
        unicode_width::UnicodeWidthStr::width(&*shown) <= 24,
        "{shown}"
    );
}

#[test]
fn the_page_shows_each_project_once() {
    let palette = Palette::for_depth(ColorDepth::Truecolor);
    let now = std::time::Instant::now();
    let rows = page::page(&snapshot(), "", &EMOJI, &palette, now, 160, None);
    let shown = page::rows_to_plain_text(&rows);
    let at = |part: &str| {
        assert_eq!(shown.matches(part).count(), 1, "{part}: {shown}");
        shown.find(part).expect("found")
    };
    // The alerts, then the question, then what failed; the rest on its own.
    let order = [
        "NEEDS YOU",
        "HighCPU",
        "· app ·",
        "job:weather",
        "FACTORY",
        "web",
        "done",
    ]
    .map(at);
    assert!(order.is_sorted(), "{order:?}: {shown}");

    let only = |section| {
        let rows = page::section_page(&snapshot(), "", &EMOJI, &palette, now, 160, section);
        page::rows_to_plain_text(&rows)
    };
    assert!(only(Section::Factory).contains("boxed"));
    assert!(only(Section::NeedsYou).contains("app"));
}

#[test]
fn an_idle_row_keeps_how_its_run_ended() {
    let long = |run: &mut FactoryRunSummary| run.milestone = "M1-a-page-that-says-hello".into();
    let idle = [project("done", "finished", long)];
    for width in [28, 58] {
        let shown = text(&factory(&idle, NOW, width)[0]);
        assert!(
            shown.contains("done") && shown.contains("finished"),
            "{shown}"
        );
    }
}

#[test]
fn a_long_path_does_not_take_the_other_parts_along() {
    let mut all = projects();
    let web = all.last_mut().expect("web");
    web.present = false;
    web.repo = "/home/matt/src/a-rather-long-directory/for-a-repository/web".into();
    let row = |width| text(&factory(&all, NOW, width)[0]);
    for part in ["gone", "M2-chat", "phase 3", "review 4m", "$1.50"] {
        assert!(row(98).contains(part), "no {part:?}: {}", row(98));
    }
    assert!(row(110).contains("/home/matt/") && row(110).ends_with('…'));
    assert!(row(200).contains("for-a-repository/web"), "{}", row(200));
}

#[test]
fn a_projects_name_is_masked() {
    let mut all = projects();
    all[1].name = "postgres://bob:hunter2pw@db/x".into();
    let shown = text(&factory_needs_you(&all, &EMOJI, NOW, 200)[0]);
    assert!(
        !shown.contains("hunter2pw") && shown.contains("<DB_URL>"),
        "{shown}"
    );
}

#[test]
fn a_project_that_tries_again_says_what_happened() {
    let shown = text(&factory(&projects(), NOW, 200)[1]);
    assert!(
        shown.contains("limits") && shown.contains("approve <DB_URL>"),
        "{shown}"
    );
}

#[test]
fn the_projects_come_after_unknown_alerts() {
    let mut snapshot = snapshot();
    snapshot.alerts = AlertsPanel::DaemonDown;
    let items = page::attention(&snapshot, &EMOJI, NOW, 160);
    assert_eq!(items[0].target, None, "the daemon is down");
    assert_eq!(items[1].target, Some(Target::Factory("app".into())));
}

#[test]
fn a_path_with_a_line_break_stays_on_its_row() {
    let mut lost = project("lost", "running", |_| {});
    lost.present = false;
    lost.repo = "/src/x\nNEEDS YOU".to_string();
    let rows = factory(&[lost], NOW, 200);
    assert!(rows.iter().all(|row| !text(row).contains('\n')));
}

#[test]
fn a_project_at_work_says_what_it_does() {
    let at = |task: Option<&str>| {
        let web = project("web", "running", |run| {
            run.step = Some("dispatch".into());
            run.at_work = Some(crate::ipc::FactoryAtWork {
                turns: 14,
                task: task.map(str::to_string),
                call: Some("cargo test \u{1b}[2J".into()),
                ..Default::default()
            });
        });
        text(&factory(&[web], NOW, 200)[0])
    };
    let shown = at(Some("2. Write the docs (1 of 5 done)"));
    assert!(shown.contains("dispatch 4m, turn 14"), "{shown}");
    assert!(shown.contains("2. Write the docs (1 of 5 done)"), "{shown}");
    let shown = at(None);
    assert!(
        shown.contains("cargo test ") && !shown.contains('\u{1b}'),
        "{shown:?}"
    );
}
