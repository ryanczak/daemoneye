//! The live ratatui screen of `daemoneye top` (M52 09d1). The screen is the
//! page — [`super::page::page`] over the snapshot at the terminal's size —
//! redrawn every 500 ms over [`TopFingerprint`]: the disk panels are re-read
//! only when the fingerprint changes or the ages have gone stale, and the
//! daemon's shells, alerts, header and chats every 2 s. The selection moves
//! across the page's items by their [`super::screen::Target`]; `Enter` on a
//! shell attaches, `Enter` on a run opens its detail; `/` edits the filter;
//! `q` quits. Read-only, but for the answer a factory project's page takes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Widget};

use crate::cli::commands::top::screen::{Section, Target};
use crate::cli::commands::top::{
    AlertsPanel, ChatsPanel, IpcFetcher, TopFingerprint, fingerprint, shells_refresh,
};
use crate::cli::palette::Palette;
use crate::cli::render::escape_controls;
use crate::cli::status_glyphs::GlyphSet;
use crate::ipc::Response;

/// Poll the disk fingerprint every this long.
const TICK: Duration = Duration::from_millis(500);

/// Re-read the disk panels when the fingerprint has sat unchanged this long —
/// ages and the 30 s liveness window move with the clock even when nothing
/// new landed.
const DISK_MAX_AGE: Duration = Duration::from_secs(5);

/// Re-ask the daemon for its shells at least this often.
const SHELLS_INTERVAL: Duration = Duration::from_secs(2);

/// What the next refresh should re-read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refresh {
    /// Re-read the disk panels (runs, budget, activity).
    pub disk: bool,
    /// Ask the daemon for its shells.
    pub shells: bool,
}

/// Decide what one tick re-reads. Pure, so tests drive it with invented
/// elapsed times.
pub fn plan_refresh(
    last: Option<TopFingerprint>,
    now: TopFingerprint,
    since_disk: Duration,
    since_shells: Duration,
    disk_in_flight: bool,
) -> Refresh {
    let disk =
        !disk_in_flight && (last.is_none() || last != Some(now) || since_disk >= DISK_MAX_AGE);
    let shells = since_shells >= SHELLS_INTERVAL;
    Refresh { disk, shells }
}

/// Everything the screen shows, plus where the user is in it.
pub struct TopModel {
    /// The snapshot the screen draws.
    pub snapshot: crate::cli::commands::top::TopSnapshot,
    /// The selected item, kept by identity — its [`Target`] — and not by
    /// index, so a refresh that reorders or folds the page keeps it.
    pub selected: Option<Target>,
    /// The terminal size the page was last laid out at; `None` until the
    /// loop reports one. `after_refresh` sets it, and the page and the
    /// detail view draw inside it.
    pub size: Option<ratatui::layout::Rect>,
    /// The selected row's position among the selectable rows, kept with
    /// every move so a refresh that removes the selected item can land on
    /// the row now at that position.
    pub selected_pos: usize,
    /// The glyph set the page draws in, resolved once at startup.
    pub glyphs: &'static GlyphSet,
    /// The palette the page's tones draw in.
    pub palette: Palette,
    /// The Activity filter text.
    pub filter: String,
    /// Whether the filter is being edited.
    pub editing: bool,
    /// The loop saw a quit key.
    pub quit: bool,
    /// The run whose detail is open, when one is.
    pub detail: Option<OpenDetail>,
    /// The detail view's scroll: the index of the detail text's first
    /// visible line. Clamped through [`Self::clamp_offsets`].
    pub detail_top: usize,
    /// The open attach view on a shell, when one is.
    pub attach: Option<AttachBox>,
    /// Why the last attach open failed; cleared by the next key.
    pub attach_note: Option<String>,
    /// The answer to a factory run that is being given (M54 10d3).
    pub(crate) answering: Option<Answering>,
    /// The answer the loop is to send.
    pub(crate) to_send: Option<crate::ipc::Request>,
    /// What became of the answers, until the person has seen it.
    pub(crate) told: Vec<Told>,
    /// An answer is on its way.
    pub(crate) sending: bool,
    /// Set while a key asked for the attach view to open; the loop opens it.
    pub attach_requested: bool,
    /// The section view Enter opened from a `… N more` row, when one is
    /// open: the page method returns the section's rows while it lasts,
    /// `Esc` closes it.
    pub section: Option<Section>,
}

/// The open detail view: what it shows and the text it draws. A run's
/// detail reads the disk (the heading, the record or running state, the end
/// state and the log tail, or the vanished line when the run's turn log is
/// no longer on disk); an alert, a job or a chat builds its text from the
/// snapshot, and a refresh rebuilds it — a gone item reads
/// `<kind> <key> is gone`. The text is rendered once per load, so scroll
/// clamping and drawing read the same lines.
#[derive(Debug, Clone, PartialEq)]
pub enum OpenDetail {
    /// A run's detail, read from disk.
    Run {
        /// The open run's id.
        id: crate::daemon::run::RunId,
        /// The text the detail panel draws, line-broken.
        text: String,
    },
    /// An alert's detail, by fingerprint.
    Alert {
        /// The alert's name, for the title.
        name: String,
        /// The alert's fingerprint.
        key: String,
        /// The text the detail panel draws, line-broken.
        text: String,
    },
    /// A job's detail, by name.
    Job {
        /// The job's name.
        key: String,
        /// The text the detail panel draws, line-broken.
        text: String,
    },
    /// A chat's detail, by session id.
    Chat {
        /// The chat's session id.
        key: String,
        /// The chat's name, when it has one: the title shows it.
        name: Option<String>,
        /// The text the detail panel draws, line-broken.
        text: String,
    },
    /// A factory project's page (M54 10d2), by its name. The daemon is asked
    /// for it, so it is empty until the loop has the answer.
    Project {
        key: String,
        view: Option<Result<Box<crate::ipc::FactoryView>, String>>,
        /// The text the detail panel draws, broken to the screen's width.
        text: String,
    },
}

impl OpenDetail {
    /// The bordered title: ` Run <id> `, ` Alert <name> `, ` Job <name> `,
    /// or ` Chat <name or session> `.
    pub fn title(&self) -> String {
        match self {
            OpenDetail::Run { id, .. } => format!(" Run {id} "),
            OpenDetail::Alert { name, .. } => format!(" Alert {} ", escape_controls(name)),
            OpenDetail::Job { key, .. } => format!(" Job {} ", escape_controls(key)),
            OpenDetail::Chat { key, name, .. } => {
                format!(" Chat {} ", escape_controls(name.as_deref().unwrap_or(key)))
            }
            OpenDetail::Project { key, .. } => {
                format!(" Project {} ", crate::cli::commands::factory_run::safe(key))
            }
        }
    }

    /// The text the detail panel draws.
    pub fn text(&self) -> &str {
        match self {
            OpenDetail::Run { text, .. }
            | OpenDetail::Alert { text, .. }
            | OpenDetail::Job { text, .. }
            | OpenDetail::Chat { text, .. }
            | OpenDetail::Project { text, .. } => text,
        }
    }
}
impl TopModel {
    /// The model over `snapshot`, in the emoji glyph set and a 16-colour
    /// palette — the test seam; the live loop resolves the real glyphs
    /// through `top_glyph_set` and the palette through `from_env`.
    #[cfg(test)]
    pub fn new(snapshot: crate::cli::commands::top::TopSnapshot) -> Self {
        Self::with_glyphs(
            snapshot,
            &crate::cli::status_glyphs::EMOJI,
            Palette::for_depth(crate::cli::palette::ColorDepth::Ansi16),
        )
    }

    /// The model over `snapshot`, drawing in `glyphs` and `palette`. The
    /// first selectable page row is selected.
    pub fn with_glyphs(
        snapshot: crate::cli::commands::top::TopSnapshot,
        glyphs: &'static GlyphSet,
        palette: Palette,
    ) -> Self {
        let mut model = Self {
            snapshot,
            selected: None,
            size: None,
            selected_pos: 0,
            glyphs,
            palette,
            filter: String::new(),
            editing: false,
            quit: false,
            detail: None,
            detail_top: 0,
            attach: None,
            attach_note: None,
            answering: None,
            to_send: None,
            told: Vec::new(),
            sending: false,
            attach_requested: false,
            section: None,
        };
        model.selected = model
            .page_rows()
            .iter()
            .find(|r| r.target.is_some())
            .and_then(|r| r.target.clone());
        model
    }

    /// Open the detail view on one run: load its record and log from disk,
    /// render the detail text, and start scrolled to the top. The loop and
    /// the `--run` argument both open through this, so they cannot drift.
    pub fn open_detail(&mut self, id: crate::daemon::run::RunId) {
        self.detail = Some(self.load_detail(id));
        self.detail_top = 0;
    }

    /// Open the detail view on an alert, a job or a chat: its fresh text is
    /// built from the snapshot, scrolled to the top.
    fn open_item_detail(&mut self, d: OpenDetail) {
        self.detail = Some(self.reload_one(d));
        self.detail_top = 0;
    }

    /// Re-read an open detail: a run's from disk, an alert's, a job's or a
    /// chat's from the fresh snapshot. The scroll offset is left for
    /// [`Self::clamp_offsets`] to clamp. A run whose turn log has gone off
    /// disk draws the vanished line instead of panicking; an item the fresh
    /// snapshot no longer holds reads `<kind> <key> is gone`.
    pub fn reload_detail(&mut self) {
        let Some(d) = self.detail.clone() else { return };
        self.detail = Some(self.reload_one(d));
    }

    /// One open detail's fresh text.
    fn reload_one(&self, d: OpenDetail) -> OpenDetail {
        match d {
            OpenDetail::Run { id, .. } => self.load_detail(id),
            OpenDetail::Alert { name, key, .. } => {
                let found = match &self.snapshot.alerts {
                    AlertsPanel::Rows(alerts) => {
                        alerts.iter().find(|a| a.fingerprint == key).cloned()
                    }
                    AlertsPanel::DaemonDown => None,
                };
                let text = match &found {
                    Some(alert) => crate::cli::commands::top::alert_detail_text(
                        alert,
                        self.snapshot.taken_at.timestamp(),
                    ),
                    None => format!("alert {} is gone", escape_controls(&key)),
                };
                // The title names the alert when the snapshot still holds
                // it; a gone alert titles by its fingerprint.
                let name = found.map_or(name, |a| a.name);
                OpenDetail::Alert { name, key, text }
            }
            OpenDetail::Job { key, .. } => {
                let text = match self.snapshot.jobs.iter().find(|j| j.name == key) {
                    Some(job) => crate::cli::commands::top::job_detail_text(
                        job,
                        &self.snapshot.runs,
                        self.snapshot.taken_at,
                    ),
                    None => format!("job {} is gone", escape_controls(&key)),
                };
                OpenDetail::Job { key, text }
            }
            OpenDetail::Chat { key, name, .. } => {
                let found = match &self.snapshot.chats {
                    ChatsPanel::Rows(chats) => chats.iter().find(|c| c.session == key),
                    ChatsPanel::DaemonDown => None,
                };
                let (name, text) = match found {
                    Some(chat) => (
                        chat.name.clone(),
                        crate::cli::commands::top::chat_detail_text(
                            chat,
                            self.snapshot.taken_at.timestamp(),
                        ),
                    ),
                    None => (name, format!("chat {} is gone", escape_controls(&key))),
                };
                OpenDetail::Chat { key, name, text }
            }
            OpenDetail::Project { key, view, .. } => {
                let text = match &view {
                    None => "asking the daemon…".to_string(),
                    Some(Err(e)) => escape_controls(e),
                    Some(Ok(view)) => crate::cli::commands::factory_page::render_page(
                        view,
                        self.snapshot.taken_at.timestamp(),
                        &chrono::Local,
                        crate::cli::commands::factory_run::Front::Top,
                        self.size
                            .map(|size| usize::from(size.width.saturating_sub(2))),
                    ),
                };
                OpenDetail::Project { key, view, text }
            }
        }
    }

    /// The open project whose page is to be read: it never was, or the
    /// snapshot's project differs from the page's.
    pub(crate) fn project_due(&self) -> Option<String> {
        let Some(OpenDetail::Project { key, view, .. }) = &self.detail else {
            return None;
        };
        let known = self.snapshot.factory.iter().find(|p| p.name == *key);
        let current = matches!(view, Some(Ok(view)) if Some(&view.project) == known);
        (!current).then(|| key.clone())
    }

    /// Whether a project was opened whose page nobody asked for yet.
    pub(crate) fn project_opened(&self) -> bool {
        matches!(&self.detail, Some(OpenDetail::Project { view: None, .. }))
    }

    /// Takes the daemon's answer for the project `name`, if it is still open.
    pub(crate) fn apply_project(
        &mut self,
        name: &str,
        answer: Result<Box<crate::ipc::FactoryView>, String>,
    ) {
        if let Some(OpenDetail::Project { key, view, .. }) = &mut self.detail
            && key == name
        {
            *view = Some(answer);
            self.reload_detail();
            self.clamp_offsets();
        }
    }

    /// Load one run's detail text from disk. Private: opening and reloading
    /// differ only in whether the scroll resets.
    fn load_detail(&self, id: crate::daemon::run::RunId) -> OpenDetail {
        let loaded = crate::cli::commands::top::load_run_detail(&id);
        let row = loaded.as_ref().and_then(|d| {
            crate::cli::commands::top::detail_row(
                &id,
                &d.log,
                chrono::Utc::now(),
                self.snapshot.in_flight_runs.as_deref(),
            )
        });
        let text = match (row, loaded) {
            (Some(row), Some(loaded)) => crate::cli::commands::top::run_detail_text(
                &row,
                loaded.record.as_ref(),
                &loaded.log,
            ),
            _ => format!("run {id} is no longer on disk"),
        };
        OpenDetail::Run { id, text }
    }

    /// The page's rows at the stored size: one per terminal row, the last
    /// one the footer. Empty until the loop reports a size — and every
    /// caller that reaches the page before that draws nothing.
    pub fn page_rows(&self) -> Vec<crate::cli::commands::top::page::PageRow> {
        let Some(size) = self.size else {
            return Vec::new();
        };
        // The section view replaces the page while one is open: the header,
        // then that section alone with every item, no folding.
        if let Some(section) = self.section {
            return crate::cli::commands::top::page::section_page(
                &self.snapshot,
                &self.filter,
                self.glyphs,
                &self.palette,
                std::time::Instant::now(),
                size.width,
                section,
            );
        }
        crate::cli::commands::top::page::page(
            &self.snapshot,
            &self.filter,
            self.glyphs,
            &self.palette,
            std::time::Instant::now(),
            size.width,
            Some(size.height.saturating_sub(1)),
        )
    }

    /// The page's selectable rows: the rows whose `target` is `Some`.
    fn selectable(&self) -> Vec<crate::cli::commands::top::page::PageRow> {
        self.page_rows()
            .into_iter()
            .filter(|r| r.target.is_some())
            .collect()
    }

    /// Apply one key. Ctrl-C quits in every mode, because raw mode swallows
    /// SIGINT. Only `KeyEventKind::Press` counts — release and repeat events
    /// would double every action.
    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if self.attach.is_none() && self.told_key(key) {
            return;
        }
        if self.editing {
            match key.code {
                KeyCode::Char(c) => self.filter.push(c),
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Enter => self.editing = false,
                KeyCode::Esc => {
                    self.filter.clear();
                    self.editing = false;
                }
                _ => {}
            }
            // The filter changes Recent's rows: keep the selection on the
            // page.
            self.restore_selection();
            return;
        }
        if self.detail.is_some() {
            if self.answer_key(key) {
                return;
            }
            match key.code {
                KeyCode::Esc => self.detail = None,
                KeyCode::Up | KeyCode::Char('k') => {
                    self.detail_top = self.detail_top.saturating_sub(1)
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.detail_top = self.detail_top.saturating_add(1)
                }
                KeyCode::PageUp => self.detail_top = self.detail_top.saturating_sub(self.page()),
                KeyCode::PageDown => self.detail_top = self.detail_top.saturating_add(self.page()),
                KeyCode::Home => self.detail_top = 0,
                KeyCode::End => {
                    let lines = self.detail_lines();
                    self.detail_top = self.last_window_top(lines, self.detail_height());
                }
                KeyCode::Char('q') => self.quit = true,
                _ => {}
            }
            self.clamp_offsets();
            return;
        }
        if self.attach.is_some() {
            self.attach_key(key);
            return;
        }
        self.attach_note = None;
        if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT {
            match key.code {
                KeyCode::Enter | KeyCode::Char('a') => match self.selected.clone() {
                    Some(Target::Shell(_)) => self.attach_requested = true,
                    Some(Target::Run(id)) if key.code == KeyCode::Enter => {
                        if let Ok(id) = crate::daemon::run::RunId::parse(&id) {
                            self.open_detail(id);
                        }
                    }
                    Some(Target::Alert(target)) if key.code == KeyCode::Enter => {
                        self.open_item_detail(OpenDetail::Alert {
                            name: target.clone(),
                            key: target,
                            text: String::new(),
                        });
                    }
                    Some(Target::Job(target)) if key.code == KeyCode::Enter => {
                        self.open_item_detail(OpenDetail::Job {
                            key: target,
                            text: String::new(),
                        });
                    }
                    Some(Target::Chat(target)) if key.code == KeyCode::Enter => {
                        self.open_item_detail(OpenDetail::Chat {
                            key: target,
                            name: None,
                            text: String::new(),
                        });
                    }
                    Some(Target::Factory(target)) if key.code == KeyCode::Enter => {
                        self.open_item_detail(OpenDetail::Project {
                            key: target,
                            view: None,
                            text: String::new(),
                        });
                    }
                    Some(Target::Section(section)) if key.code == KeyCode::Enter => {
                        self.section = Some(section);
                        self.select_first();
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Home | KeyCode::PageUp => self.select_first(),
            KeyCode::End | KeyCode::PageDown => self.select_last(),
            KeyCode::Char('/') => self.editing = true,
            KeyCode::Esc if self.section.is_some() => {
                // Back on the page, the section's more row is the landing
                // spot; when it no longer folds, the usual rules apply.
                self.selected = self.section.take().map(Target::Section);
                self.restore_selection();
            }
            _ => {}
        }
    }

    /// Move the selection `dir` selectable rows: `1` down, `-1` up. Stops
    /// at the ends and does not wrap.
    fn move_selection(&mut self, dir: isize) {
        let selectable = self.selectable();
        if selectable.is_empty() {
            self.selected = None;
            return;
        }
        let pos = selectable
            .iter()
            .position(|r| r.target == self.selected)
            .unwrap_or(self.selected_pos.min(selectable.len() - 1));
        let next = (pos as isize + dir).clamp(0, selectable.len() as isize - 1) as usize;
        self.selected = selectable[next].target.clone();
        self.selected_pos = next;
    }

    /// Select the first selectable row.
    fn select_first(&mut self) {
        let selectable = self.selectable();
        self.selected = selectable.first().and_then(|r| r.target.clone());
        self.selected_pos = 0;
    }

    /// Select the last selectable row.
    fn select_last(&mut self) {
        let selectable = self.selectable();
        self.selected = selectable.last().and_then(|r| r.target.clone());
        self.selected_pos = selectable.len().saturating_sub(1);
    }

    /// A page of the detail view: its inner height minus one, at least 1.
    fn page(&self) -> usize {
        self.detail_height().saturating_sub(1).max(1)
    }

    /// The detail view's inner height: the full height minus the footer,
    /// inside its border. Zero until the loop reports a size.
    fn detail_height(&self) -> usize {
        self.size
            .map(|s| s.height.saturating_sub(1).saturating_sub(2) as usize)
            .unwrap_or(0)
    }

    /// The first top offset that shows the last full window of `total`
    /// lines in `inner_h` lines: `total - inner_h` when the content
    /// overflows, else 0.
    fn last_window_top(&self, total: usize, inner_h: usize) -> usize {
        total.saturating_sub(inner_h)
    }

    /// Pull the detail scroll back inside the open detail's text and the
    /// detail view's height, after a key or a refresh.
    pub fn clamp_offsets(&mut self) {
        if let Some(detail) = &self.detail {
            let lines = detail.text().lines().count();
            self.detail_top = self
                .detail_top
                .min(self.last_window_top(lines, self.detail_height()));
        }
    }

    /// The detail text's line count — the same lines the detail panel
    /// windows. Zero when no detail is open.
    fn detail_lines(&self) -> usize {
        self.detail
            .as_ref()
            .map(|d| d.text().lines().count())
            .unwrap_or(0)
    }

    /// Everything the loop applies after a refresh or a resize: store the
    /// size, keep the selection on its `Target` when it is still on the
    /// page, otherwise land it on the selectable row at the old position,
    /// clamped to the last one, and clamp the detail scroll.
    pub fn after_refresh(&mut self, size: Option<ratatui::layout::Rect>) {
        if size.is_some() {
            self.size = size;
        }
        self.restore_selection();
        // A page is broken to the width, and counts its times from now.
        if matches!(self.detail, Some(OpenDetail::Project { .. })) {
            self.reload_detail();
        }
        self.clamp_offsets();
    }

    /// Keep the selection on its item across a refresh: the same `Target`
    /// when it is still selectable; otherwise the selectable row at the
    /// old position, clamped to the last one; `None` with no selectable
    /// rows. No selection yet (the first frame) selects the first row.
    fn restore_selection(&mut self) {
        let selectable = self.selectable();
        if selectable.is_empty() {
            self.selected = None;
            self.selected_pos = 0;
            return;
        }
        // The same item when it is still on the page; otherwise the row now
        // at the selection's last position, clamped to the last one.
        let pos = match self.selected.as_ref().and_then(|sel| {
            selectable
                .iter()
                .position(|r| r.target.as_ref() == Some(sel))
        }) {
            Some(pos) => pos,
            None => self.selected_pos.min(selectable.len() - 1),
        };
        self.selected = selectable[pos].target.clone();
        self.selected_pos = pos;
    }

    /// Apply one disk read to the model: the panels replaced, the frame's
    /// `taken_at` kept — the daemon's answers move that clock, not the disk's —
    /// and an open detail reloaded. The loop calls it with a blocking
    /// read's result; [`Self::after_refresh`] follows.
    pub(super) fn apply_disk(&mut self, disk: crate::cli::commands::top::DiskPanels) {
        let taken_at = self.snapshot.taken_at;
        self.snapshot.runs = disk.runs;
        self.snapshot.budget = disk.budget;
        self.snapshot.activity = disk.activity;
        self.snapshot.jobs = disk.jobs;
        self.snapshot.failures = disk.failures;
        self.snapshot.spend = disk.spend;
        self.snapshot.taken_at = taken_at;
        self.reload_detail();
    }

    /// The selected shell's id when a key may open the attach view on it:
    /// a shell's `Target` selected, not editing the filter. The drawn
    /// selection is the selection.
    pub fn attach_candidate(&self) -> Option<String> {
        if self.editing {
            return None;
        }
        match &self.selected {
            Some(Target::Shell(id)) => Some(id.clone()),
            _ => None,
        }
    }

    /// Apply one key to the open attach view; the tail viewer's key table
    /// decides what it means. `Ctrl-C` closes the view and quits `top`.
    /// Returns nothing: the view's own state is the answer.
    fn attach_key(&mut self, key: KeyEvent) {
        self.attach_note = None;
        let page = self.detail_height().max(1);
        let Some(view) = self.attach.as_mut() else {
            return;
        };
        let keep = attach_key(&mut view.view, key, page);
        if !keep {
            // Dropping the box closes the view: its `Drop` aborts the
            // forwarding task and shuts the connection's write side down,
            // which the daemon reads as the client hanging up.
            self.attach = None;
        }
    }

    /// Apply one frame the attach view's channel gave: `Some` feeds the
    /// model, `None` marks the stream ended and keeps the view. Kept on the
    /// model so the select arm reads as one step.
    pub(super) fn apply_attach_frame(&mut self, frame: Option<Response>) {
        let Some(view) = self.attach.as_mut() else {
            return;
        };
        view.view.apply_frame(frame);
    }
}

#[path = "top_tui_draw.rs"]
mod draw;
pub use draw::draw;
#[path = "top_tui_answer.rs"]
mod answer;
use answer::{Answering, LEAVE_WAIT, Sending, Told, draw_answering, draw_told};

#[path = "top_tui_attach.rs"]
mod attach;
use attach::attach_key;
pub(crate) use attach::{AttachBox, AttachOpen, open_attach};
#[cfg(test)]
#[path = "top_tui_tests.rs"]
pub(crate) mod tests;
#[cfg(test)]
#[path = "top_tui_once_tests.rs"]
mod top_once_escape_tests;
#[path = "top_tui_loop.rs"]
mod tui_loop;
pub(crate) use tui_loop::run_tui;
