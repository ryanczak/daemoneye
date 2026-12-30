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
use crate::cli::status_bar::words::{TwoFormPart, age_str, clip_to_width, one_form};
use crate::cli::status_glyphs::GlyphSet;
use crate::ipc::ShellInfo;

/// The ranks a section line drops through, lowest first. The lead — a row's
/// name or id — sits at the highest rank, so it is the last part to go.
pub(super) mod rank {
    pub const SUMMARY: u16 = 1;
    pub const NEXT: u16 = 3;
    pub const SUBJECT: u16 = 4;
    pub const OUTCOME: u16 = 5;
    pub const SPARK: u16 = 6;
    pub const AGE: u16 = 7;
    pub const RUN: u16 = 8;
    pub const HISTORY: u16 = 9;
    pub const GLYPH: u16 = 10;
    pub const NAME: u16 = 11;
}

/// A text's first line with its control characters escaped: a row is one
/// screen line, so a multi-line summary keeps only its first.
pub(crate) fn one_line(s: &str) -> String {
    crate::cli::render::escape_controls(s.lines().next().unwrap_or_default())
}

/// A row's lead (its name or id) as one line, clipped so it fits beside a
/// glyph at `width`: the lead is cut, never dropped, so a row is never
/// blank.
pub(super) fn lead(s: &str, width: u16) -> String {
    clip_to_width(&one_line(s), (width as usize).saturating_sub(4).max(1))
}

/// A run's `kind:subject`, one line. A chat or scheduled run's subject
/// already names its kind (`chat:…`, `job:…`); a ghost's or delegate's
/// (`runbook ← trigger`) does not, so it gets the kind in front.
fn kind_subject(run: &TopRunRow) -> String {
    match run.kind.as_str() {
        "ghost" | "delegated" => one_line(&format!("{}:{}", run.kind, run.subject)),
        _ => one_line(&run.subject),
    }
}

/// A one-form part of plain text.
pub(crate) fn plain(text: String, rank: u16) -> TwoFormPart {
    one_form(vec![Span::styled(text, Style::default())], rank)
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
    /// How the row reads at a glance: `Bad` and `Warn` colour the line.
    pub tone: Tone,
}

/// A row's severity at a glance. `Bad` draws the palette's red, `Warn` its
/// yellow, `Dim` gray; `Plain` leaves the line as the builder styled it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Routine rows.
    Plain,
    /// A critical alert, a failure, a dead run, the daemon down.
    Bad,
    /// A warning alert, a stale run, a failed or dead job's newest mark.
    Warn,
    /// A row history has moved past.
    Dim,
}

/// The screen's sections, in the order the milestone sketch shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    NeedsYou,
    Chats,
    Factory,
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
    /// The factory project, by name.
    Factory(String),
    /// The section view: every item of one section, unfolded.
    Section(Section),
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

/// The `NeedsYou` section: each firing alert worst first, then a live
/// shell's blocked or error program reports, then today's failures, then
/// the daemon-down mark. `now_unix` is the wall-clock second the ages tick
/// from.
pub fn needs_you(
    alerts: &AlertsPanel,
    shells: &ShellsPanel,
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
                Tone::Bad,
            ));
        }
        AlertsPanel::Rows(rows) => {
            for alert in rows {
                let tone = match crate::daemon::webhook::active_severity_rank(&alert.severity) {
                    3 => Tone::Bad,
                    2 => Tone::Warn,
                    _ => Tone::Plain,
                };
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
                        vec![plain(lead(&alert.name, width), rank::NAME)],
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
                    tone,
                ));
            }
        }
    }
    // A program that reported blocked or error needs the user before any
    // failure does: the items come after the alerts and before the
    // failures.
    if let ShellsPanel::Rows(shell_rows) = shells {
        for shell in shell_rows {
            for (line, state) in shell_program_needs_you(shell) {
                let (tone, glyph) = if state == "error" {
                    (Tone::Bad, g.alert_critical)
                } else {
                    (Tone::Warn, g.alert_warning)
                };
                items.push(item(
                    Section::NeedsYou,
                    vec![
                        vec![one_form(
                            vec![Span::styled(glyph.to_string(), Style::default())],
                            rank::GLYPH,
                        )],
                        vec![plain(shell_lead(shell, width), rank::NAME)],
                        vec![plain(clip_to_width(&one_line(&line), 60), rank::SUBJECT)],
                    ],
                    width,
                    Some(Target::Shell(shell.id.clone())),
                    tone,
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
        let mut slots = vec![
            vec![plain(glyph.to_string(), rank::GLYPH)],
            vec![plain(lead(&failure.subject, width), rank::NAME)],
            vec![plain(one_line(&failure.outcome), rank::OUTCOME)],
        ];
        if let Some(summary) = failure.summary.as_deref() {
            slots.push(vec![plain(
                clip_to_width(&one_line(summary), 40),
                rank::SUMMARY,
            )]);
        }
        items.push(item(
            Section::NeedsYou,
            slots,
            width,
            Some(Target::Run(failure.id.clone())),
            Tone::Bad,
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
                // A session no chat client is attached to reads dim, after
                // the attached ones' bright rows.
                tone: if row.attached || row.busy {
                    Tone::Plain
                } else {
                    Tone::Dim
                },
            }
        })
        .collect()
}

/// The `Working` section: the runs still running (live or stale, stale
/// marked), then the shells running something, then the shells idle at
/// their prompt (Dim, last, so folding hides them first). An exited shell,
/// and a dead or finished run, never appear.
pub fn working(
    runs: &[TopRunRow],
    shells: &ShellsPanel,
    now_unix: u64,
    width: u16,
) -> Vec<ScreenItem> {
    let mut items = Vec::new();
    for run in runs {
        if !matches!(run.liveness, Liveness::Live | Liveness::Stale) {
            continue;
        }
        // A stale run is still running, only quiet: its age says so in a
        // word, never with the dead mark.
        let age = age_str(run.age_s.max(0) as u64);
        let age = if run.liveness == Liveness::Stale {
            format!("{age} stale")
        } else {
            age
        };
        let tone = if run.liveness == Liveness::Stale {
            Tone::Warn
        } else {
            Tone::Plain
        };
        items.push(item(
            Section::Working,
            vec![
                vec![plain(lead(&run.id, width), rank::NAME)],
                vec![plain(kind_subject(run), rank::SUBJECT)],
                vec![plain(age, rank::AGE)],
            ],
            width,
            Some(Target::Run(run.id.clone())),
            tone,
        ));
    }
    let ShellsPanel::Rows(rows) = shells else {
        return items;
    };
    for shell in rows {
        let Some(what) = shell_what_it_runs(shell) else {
            continue;
        };
        let mut slots = shell_slots(shell, Some(what), now_unix, width);
        // A shell with program-status records shows its first one, clipped,
        // at the lowest rank — what the program last reported.
        if let Some(prog) = shell_program_line(shell) {
            slots.push(vec![plain(prog, rank::SUMMARY)]);
        }
        items.push(item(
            Section::Working,
            slots,
            width,
            Some(Target::Shell(shell.id.clone())),
            Tone::Plain,
        ));
    }
    // The idle shells come last: they are the least urgent rows, so folding
    // hides them first.
    for shell in rows {
        if shell_at_prompt(shell).is_none() {
            continue;
        }
        items.push(item(
            Section::Working,
            shell_slots(shell, Some("idle".to_string()), now_unix, width),
            width,
            Some(Target::Shell(shell.id.clone())),
            Tone::Dim,
        ));
    }
    items
}

/// A shell row's lead: its where-label, falling back to the bare id when an
/// older daemon sent none.
fn shell_lead(shell: &ShellInfo, width: u16) -> String {
    let name = shell.where_label.as_deref().unwrap_or(&shell.id);
    lead(name, width)
}

/// A shell's `Working` row: its id, its owner, what it holds, its age.
fn shell_slots(
    shell: &ShellInfo,
    what: Option<String>,
    now_unix: u64,
    width: u16,
) -> Vec<Vec<TwoFormPart>> {
    vec![
        vec![plain(shell_lead(shell, width), rank::NAME)],
        vec![plain(
            one_line(&super::short_owner(&shell.owner)),
            rank::SUBJECT,
        )],
        vec![plain(what.unwrap_or_default(), rank::OUTCOME)],
        vec![plain(
            age_str(now_unix.saturating_sub(shell.started_unix)),
            rank::AGE,
        )],
    ]
}

/// Whether a shell reads idle: live, and at its prompt — foreground
/// `shell prompt`, or nothing observed yet, so a fresh shell stays reachable.
/// Exited shells never read idle, and `unknown` (the host did not answer) is
/// neither busy nor idle.
fn shell_at_prompt(shell: &ShellInfo) -> Option<()> {
    if shell.exited_unix.is_some() {
        return None;
    }
    let Some(raw) = shell.foreground.as_deref() else {
        return Some(());
    };
    let bare = one_line(raw).trim().to_string();
    if bare == "shell prompt" {
        Some(())
    } else {
        None
    }
}

/// A live shell's first program-status line, for its `Working` row's
/// lowest-rank slot. The lines are already masked and escaped by
/// `program_line`.
fn shell_program_line(shell: &ShellInfo) -> Option<String> {
    if shell.exited_unix.is_some() {
        return None;
    }
    shell
        .programs
        .first()
        .map(|line| clip_to_width(&one_line(line), 40))
}

/// The shell's program-status lines that need the user, oldest record
/// last: a live shell whose line reads `(blocked` or `(error` after the app
/// name. The lines are already masked and escaped by `program_line`.
fn shell_program_needs_you(shell: &ShellInfo) -> Vec<(String, &'static str)> {
    if shell.exited_unix.is_some() {
        return Vec::new();
    }
    shell
        .programs
        .iter()
        .filter_map(|line| match program_state(line) {
            Some(state @ ("blocked" | "error")) => Some((line.clone(), state)),
            _ => None,
        })
        .collect()
}

/// The state word of one `program_line` rendering, `Program <app> (<state>)`
/// or `Program <app> (<state> (<kind>))`, then an optional ` NN%`, ` id:…`,
/// ` title: …` and ` msg: …`. The state is read from the group that ends the
/// line once those tails are cut, never from the app name (which is not
/// escaped) or the title and message: an app named `foo (blocked)` that
/// reports `done` reads `done`. `None` when no state group ends it.
pub(crate) fn program_state(line: &str) -> Option<&'static str> {
    const STATES: [&str; 5] = ["idle", "working", "blocked", "done", "error"];
    const KINDS: [&str; 3] = ["permission", "question", "auth"];
    let mut head = line;
    for marker in [" title: ", " msg: "] {
        if let Some(i) = head.find(marker) {
            head = &head[..i];
        }
    }
    if let Some(i) = head.rfind(" id:") {
        head = &head[..i];
    }
    let mut head = head.trim_end();
    if let Some((rest, tail)) = head.rsplit_once(' ')
        && let Some(digits) = tail.strip_suffix('%')
        && !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
    {
        head = rest;
    }
    STATES.into_iter().find(|state| {
        head.ends_with(&format!(" ({state})"))
            || KINDS
                .iter()
                .any(|kind| head.ends_with(&format!(" ({state} ({kind}))")))
    })
}

/// What a shell is running, or `None` when it is at its prompt, exited, or
/// its host did not say (`unknown`): the foreground text without its
/// `running ` lead, cut to one line.
fn shell_what_it_runs(shell: &ShellInfo) -> Option<String> {
    if shell.exited_unix.is_some() {
        return None;
    }
    let raw = shell.foreground.as_deref()?;
    let bare = raw.strip_prefix("running ").unwrap_or(raw);
    let bare = one_line(bare);
    let bare = bare.trim();
    if bare.is_empty() || bare == "shell prompt" || bare == "exited" || bare == "unknown" {
        return None;
    }
    Some(clip_to_width(bare, 40))
}

/// The `Jobs` section: one line per job — its name, its history as one
/// string of marks oldest first, and `next <age>` until its next run. A job
/// with no next run shows its last error instead, at the lowest rank.
pub fn jobs(jobs: &[JobRow], g: &GlyphSet, now: DateTime<Utc>, width: u16) -> Vec<ScreenItem> {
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
                vec![plain(lead(&job.name, width), rank::NAME)],
                vec![plain(history, rank::HISTORY)],
            ];
            match job.next_run {
                Some(next) => {
                    if next < now {
                        let secs = now.signed_duration_since(next).num_seconds() as u64;
                        slots.push(vec![one_form(
                            vec![Span::styled(
                                format!("overdue {}", age_str(secs)),
                                Style::default(),
                            )],
                            rank::NEXT,
                        )]);
                    } else {
                        let secs = next.signed_duration_since(now).num_seconds() as u64;
                        slots.push(vec![one_form(
                            vec![Span::styled(
                                format!("next {}", age_str(secs)),
                                Style::default(),
                            )],
                            rank::NEXT,
                        )]);
                    }
                }
                None => {
                    if let Some(error) = &job.last_error {
                        slots.push(vec![one_form(
                            vec![Span::styled(
                                clip_to_width(&one_line(error), 40),
                                Style::default(),
                            )],
                            rank::SUMMARY,
                        )]);
                    }
                }
            }
            let overdue = job.next_run.is_some_and(|next| next < now);
            let tone = if overdue {
                Tone::Warn
            } else {
                match job.history.last() {
                    Some(JobOutcome::Failed) | Some(JobOutcome::Dead) => Tone::Warn,
                    _ => Tone::Plain,
                }
            };
            item(
                Section::Jobs,
                slots,
                width,
                Some(Target::Job(job.name.clone())),
                tone,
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
    // The bar's rule: a dialect whose cost glyph is the `$` sign shows the
    // signed value alone, never `$$0.77`.
    let mut cost = format!("${:.2} today", budget.ai_cost);
    if budget.cap > 0.0 {
        cost.push_str(&format!(" of ${:.2}", budget.cap));
    }
    let cost = if g.cost.contains('$') {
        cost
    } else {
        format!("{} {cost}", g.cost)
    };
    let mut slots = vec![vec![plain(cost, rank::NAME)]];
    let busiest = spend.by_hour.iter().cloned().fold(0.0_f64, f64::max);
    if busiest > 0.0 {
        let cells: String = spend
            .by_hour
            .iter()
            .map(|hour| {
                let share = hour / busiest;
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
        slots.push(vec![plain(
            format!("{} ${cost:.2}", one_line(kind)),
            rank::SUMMARY,
        )]);
    }
    vec![item(Section::Spend, slots, width, None, Tone::Plain)]
}

/// The `Recent` section: the activity rows `collapse_activity` gives,
/// oldest first, `time name summary`, the summary at the lowest rank. No
/// target.
pub fn recent(activity: &[ActivityRow], width: u16) -> Vec<ScreenItem> {
    activity
        .iter()
        .map(|row| {
            let time = one_line(&row.time);
            let name = lead(&row.name, width);
            // The summary is cut to the room the time and name leave (with
            // a separator of up to three columns before each), never
            // dropped: a summary longer than the line used to vanish whole.
            let used = unicode_width::UnicodeWidthStr::width(time.as_str())
                + unicode_width::UnicodeWidthStr::width(name.as_str())
                + 6;
            let room = (width as usize).saturating_sub(used).max(1);
            item(
                Section::Recent,
                vec![
                    vec![plain(time, rank::RUN)],
                    vec![plain(name, rank::NAME)],
                    vec![plain(
                        clip_to_width(&one_line(&row.summary), room),
                        rank::SUMMARY,
                    )],
                ],
                width,
                None,
                Tone::Plain,
            )
        })
        .collect()
}

/// Fit the slots into one `ScreenItem`, carrying its tone.
pub(super) fn item(
    section: Section,
    slots: Vec<Vec<TwoFormPart>>,
    width: u16,
    target: Option<Target>,
    tone: Tone,
) -> ScreenItem {
    ScreenItem {
        section,
        line: fit_slots(slots, width),
        target,
        tone,
    }
}

#[cfg(test)]
#[path = "top_screen_tests.rs"]
mod tests;
