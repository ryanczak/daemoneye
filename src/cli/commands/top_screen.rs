//! `top`'s screen sections (M52 09c1): pure builders that turn the
//! `TopSnapshot`'s pieces into fitted `Line`s, one per section row, in the
//! chat status bar's style. Every line except a chat row is built as slots
//! of the bar's `TwoFormPart`s and fitted with the bar's own `fit_slots`,
//! so the lines shrink by dropping their lowest-ranked part exactly as the
//! bar does. Nothing here draws: 09c2 assembles the screen, 09d moves the
//! live screen onto it.

use std::time::Instant;

use chrono::{DateTime, Utc};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::{
    ActivityRow, AlertsPanel, BudgetPanel, ChatsPanel, FailureRow, JobOutcome, JobRow, Liveness,
    ShellsPanel, SpendPanel, TopRunRow,
};
use crate::cli::palette::Palette;
use crate::cli::status_bar::fit_slots;
use crate::cli::status_bar::words::{TwoFormPart, age_str, clip_to_width, one_form, two_form};
use crate::cli::status_glyphs::GlyphSet;
use crate::ipc::ShellInfo;

/// The ranks a section line drops through, lowest first. The lead — a row's
/// name or id — sits at the highest rank, so it is the last part to go.
mod rank {
    pub const SUMMARY: u16 = 1;
    pub const NEXT: u16 = 3;
    pub const SUBJECT: u16 = 4;
    pub const OUTCOME: u16 = 5;
    pub const SPARK: u16 = 6;
    pub const AGE: u16 = 7;
    pub const RUN: u16 = 8;
    pub const HISTORY: u16 = 9;
    pub const NAME: u16 = 10;
    pub const GLYPH: u16 = 11;
}

/// One row the screen can show, with where Enter takes the user (09d).
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenItem {
    /// The section the row belongs to.
    pub section: Section,
    /// The row's line, already fitted to the screen's width.
    pub line: Line<'static>,
    /// Where Enter opens the row; `None` for a row that opens nothing.
    pub target: Option<Target>,
}

/// The screen's sections, in the order the milestone sketch shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    NeedsYou,
    Chats,
    Working,
    Jobs,
    Spend,
    Recent,
}

/// What Enter opens for a selected row (09d).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The alert's notice, by fingerprint.
    Alert(String),
    /// The run's detail or log, by run id.
    Run(String),
    /// The shell's attach view, by shell id.
    Shell(String),
    /// The job's run list, by job name.
    Job(String),
    /// The chat session, by session id.
    Chat(String),
}

/// The severity glyph and colour an `AlertBadge`'s severity draws.
fn severity_glyph(severity: &str, g: &GlyphSet) -> &'static str {
    match crate::daemon::webhook::active_severity_rank(severity) {
        3 => g.alert_critical,
        2 => g.alert_warning,
        1 => g.alert_info,
        _ => g.alert_unknown,
    }
}

/// The `NeedsYou` section: each firing alert worst first, then today's
/// failures, then the daemon-down mark. `now_unix` is the wall-clock second
/// the ages tick from.
pub fn needs_you(
    alerts: &AlertsPanel,
    failures: &[FailureRow],
    g: &GlyphSet,
    now_unix: u64,
    width: u16,
) -> Vec<ScreenItem> {
    let mut items = Vec::new();
    match alerts {
        AlertsPanel::DaemonDown => {
            items.push(item(
                Section::NeedsYou,
                vec![vec![one_form(
                    vec![Span::styled(g.daemon_down.to_string(), Style::default())],
                    rank::GLYPH,
                )]],
                width,
                None,
            ));
        }
        AlertsPanel::Rows(rows) => {
            for alert in rows {
                let escape = crate::cli::render::escape_controls;
                items.push(item(
                    Section::NeedsYou,
                    vec![
                        vec![one_form(
                            vec![Span::styled(
                                severity_glyph(&alert.severity, g).to_string(),
                                Style::default(),
                            )],
                            rank::GLYPH,
                        )],
                        vec![one_form(
                            vec![Span::styled(escape(&alert.name), Style::default())],
                            rank::NAME,
                        )],
                        vec![one_form(
                            vec![Span::styled(
                                format!(
                                    "firing {}",
                                    age_str(now_unix.saturating_sub(alert.first_seen_unix))
                                ),
                                Style::default(),
                            )],
                            rank::AGE,
                        )],
                    ],
                    width,
                    Some(Target::Alert(alert.fingerprint.clone())),
                ));
            }
        }
    }
    for failure in failures {
        let glyph = if failure.outcome == "dead" {
            g.job_dead
        } else {
            g.job_failed
        };
        let escape = crate::cli::render::escape_controls;
        items.push(item(
            Section::NeedsYou,
            vec![
                vec![one_form(
                    vec![Span::styled(glyph.to_string(), Style::default())],
                    rank::GLYPH,
                )],
                vec![one_form(
                    vec![Span::styled(escape(&failure.subject), Style::default())],
                    rank::SUBJECT,
                )],
                vec![one_form(
                    vec![Span::styled(escape(&failure.outcome), Style::default())],
                    rank::OUTCOME,
                )],
                vec![one_form(
                    vec![Span::styled(
                        failure
                            .summary
                            .as_deref()
                            .map(|s| clip_to_width(&escape(s), 40))
                            .unwrap_or_default(),
                        Style::default(),
                    )],
                    rank::SUMMARY,
                )],
            ],
            width,
            Some(Target::Run(failure.id.clone())),
        ));
    }
    items
}

/// The `Chats` section: one line per live chat session, drawn by the chat
/// status bar itself.
pub fn chats(
    chats: &ChatsPanel,
    g: &'static GlyphSet,
    palette: &Palette,
    now: Instant,
    now_unix: u64,
    width: u16,
) -> Vec<ScreenItem> {
    let ChatsPanel::Rows(rows) = chats else {
        return Vec::new();
    };
    rows.iter()
        .map(|row| {
            let model = crate::cli::status_bar::StatusModel::from_chat_row(row, g, now, now_unix);
            ScreenItem {
                section: Section::Chats,
                line: crate::cli::status_bar::status_bar_line(&model, now, palette, width),
                target: Some(Target::Chat(row.session.clone())),
            }
        })
        .collect()
}

/// The `Working` section: the runs still running (live or stale, stale
/// marked), then the shells running something. A shell at its prompt, an
/// exited shell, and a dead or finished run never appear.
pub fn working(
    runs: &[TopRunRow],
    shells: &ShellsPanel,
    g: &GlyphSet,
    now_unix: u64,
    width: u16,
) -> Vec<ScreenItem> {
    let mut items = Vec::new();
    for run in runs {
        if !matches!(run.liveness, Liveness::Live | Liveness::Stale) {
            continue;
        }
        let stale = run.liveness == Liveness::Stale;
        let id = if stale {
            format!("{} {}", run.id, g.job_dead)
        } else {
            run.id.clone()
        };
        items.push(item(
            Section::Working,
            vec![
                vec![one_form(
                    vec![Span::styled(id, Style::default())],
                    rank::RUN,
                )],
                vec![one_form(
                    vec![Span::styled(run.subject.clone(), Style::default())],
                    rank::SUBJECT,
                )],
                vec![one_form(
                    vec![Span::styled(
                        age_str(run.age_s.max(0) as u64),
                        Style::default(),
                    )],
                    rank::AGE,
                )],
            ],
            width,
            Some(Target::Run(run.id.clone())),
        ));
    }
    let ShellsPanel::Rows(rows) = shells else {
        return items;
    };
    for shell in rows {
        let Some(what) = shell_what_it_runs(shell) else {
            continue;
        };
        items.push(item(
            Section::Working,
            vec![
                vec![one_form(
                    vec![Span::styled(shell.id.clone(), Style::default())],
                    rank::RUN,
                )],
                vec![one_form(
                    vec![Span::styled(
                        super::short_owner(&shell.owner),
                        Style::default(),
                    )],
                    rank::SUBJECT,
                )],
                vec![one_form(
                    vec![Span::styled(what, Style::default())],
                    rank::OUTCOME,
                )],
                vec![one_form(
                    vec![Span::styled(
                        age_str(now_unix.saturating_sub(shell.started_unix)),
                        Style::default(),
                    )],
                    rank::AGE,
                )],
            ],
            width,
            Some(Target::Shell(shell.id.clone())),
        ));
    }
    items
}

/// What a shell is running, or `None` when it is at its prompt or exited:
/// the foreground text without its `running ` lead, cut to one line. A
/// shell the daemon holds with a foreground recorded shows that; `programs`
/// carries the OSC 7501 record, which names a TUI program the foreground
/// text may not.
fn shell_what_it_runs(shell: &ShellInfo) -> Option<String> {
    if shell.exited_unix.is_some() {
        return None;
    }
    let raw = shell.foreground.as_deref()?;
    let bare = raw.strip_prefix("running ").unwrap_or(raw);
    let bare = bare.split('\n').next().unwrap_or_default().trim();
    if bare.is_empty() || bare == "shell prompt" || bare == "exited" {
        return None;
    }
    Some(clip_to_width(bare, 40))
}

/// The `Jobs` section: one line per job — its name, its history as one
/// string of marks oldest first, and `next <age>` until its next run. A job
/// with no next run shows its last error instead, at the lowest rank.
pub fn jobs(jobs: &[JobRow], g: &GlyphSet, now: DateTime<Utc>, width: u16) -> Vec<ScreenItem> {
    let escape = crate::cli::render::escape_controls;
    jobs.iter()
        .map(|job| {
            let history: String = job
                .history
                .iter()
                .map(|outcome| match outcome {
                    JobOutcome::Ok => g.job_ok,
                    JobOutcome::Failed => g.job_failed,
                    JobOutcome::Cancelled => g.job_cancelled,
                    JobOutcome::Running => g.job_running,
                    JobOutcome::Dead => g.job_dead,
                })
                .collect();
            let mut slots = vec![
                vec![one_form(
                    vec![Span::styled(escape(&job.name), Style::default())],
                    rank::NAME,
                )],
                vec![one_form(
                    vec![Span::styled(history, Style::default())],
                    rank::HISTORY,
                )],
            ];
            match job.next_run {
                Some(next) => {
                    let secs = next.signed_duration_since(now).num_seconds().max(0) as u64;
                    slots.push(vec![one_form(
                        vec![Span::styled(
                            format!("next {}", age_str(secs)),
                            Style::default(),
                        )],
                        rank::NEXT,
                    )]);
                }
                None => {
                    if let Some(error) = &job.last_error {
                        slots.push(vec![one_form(
                            vec![Span::styled(
                                clip_to_width(&escape(error), 40),
                                Style::default(),
                            )],
                            rank::SUMMARY,
                        )]);
                    }
                }
            }
            item(
                Section::Jobs,
                slots,
                width,
                Some(Target::Job(job.name.clone())),
            )
        })
        .collect()
}

/// The `Spend` section: one line with the cost, today's sparkline by local
/// hour and the kinds, largest first. No sparkline when every hour is zero.
pub fn spend(
    spend: &SpendPanel,
    budget: &BudgetPanel,
    g: &GlyphSet,
    width: u16,
) -> Vec<ScreenItem> {
    let mut slots = vec![vec![two_form(
        Style::default(),
        g.cost,
        format!("${:.2} today", budget.ai_cost),
        Some((format!("today ${:.2}", budget.ai_cost), false)),
        rank::GLYPH,
    )]];
    if budget.cap > 0.0 {
        slots[0].push(two_form(
            Style::default(),
            "",
            format!("of ${:.2}", budget.cap),
            Some((format!("of ${:.2}", budget.cap), false)),
            rank::SUBJECT,
        ));
    }
    let busiest = spend.by_hour.iter().cloned().fold(0.0_f64, f64::max);
    if busiest > 0.0 {
        let cells: String = spend
            .by_hour
            .iter()
            .map(|hour| {
                let share = if busiest > 0.0 { hour / busiest } else { 0.0 };
                let index = ((share * 7.0).round() as usize).min(7);
                g.spark[index]
            })
            .collect();
        slots.push(vec![one_form(
            vec![Span::styled(cells, Style::default())],
            rank::SPARK,
        )]);
    }
    for (kind, cost) in spend.by_kind.iter().take(3) {
        slots.push(vec![two_form(
            Style::default(),
            "",
            format!("{kind} ${cost:.2}"),
            Some((format!("{kind} ${cost:.2}"), false)),
            rank::SUMMARY,
        )]);
    }
    vec![item(Section::Spend, slots, width, None)]
}

/// The `Recent` section: the activity rows `collapse_activity` gives,
/// oldest first, `time name summary`, the summary at the lowest rank. No
/// target.
pub fn recent(activity: &[ActivityRow], width: u16) -> Vec<ScreenItem> {
    let escape = crate::cli::render::escape_controls;
    activity
        .iter()
        .map(|row| {
            item(
                Section::Recent,
                vec![
                    vec![one_form(
                        vec![Span::styled(row.time.clone(), Style::default())],
                        rank::RUN,
                    )],
                    vec![one_form(
                        vec![Span::styled(escape(&row.name), Style::default())],
                        rank::NAME,
                    )],
                    vec![one_form(
                        vec![Span::styled(escape(&row.summary), Style::default())],
                        rank::SUMMARY,
                    )],
                ],
                width,
                None,
            )
        })
        .collect()
}

/// Fit the slots into one `ScreenItem`.
fn item(
    section: Section,
    slots: Vec<Vec<TwoFormPart>>,
    width: u16,
    target: Option<Target>,
) -> ScreenItem {
    ScreenItem {
        section,
        line: fit_slots(slots, width),
        target,
    }
}

#[cfg(test)]
#[path = "top_screen_tests.rs"]
mod tests;
