use crate::cli::input::InputLine;
use crate::cli::status_bar::StatusModel;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Widget};

#[path = "render_ansi.rs"]
mod ansi;

pub use ansi::parse_ansi_to_spans;

/// The number of rows the inline viewport occupies (input + status bar).
const VIEWPORT_ROWS: u16 = 6;

/// Rows reserved above the input box for the streaming spinner line. The row
/// is always reserved — blank when idle — so the input box never moves
/// vertically when streaming starts or stops.
const SPINNER_ROWS: u16 = 1;

/// Minimum live-region height at which the spinner row is reserved. Below
/// this the row collapses so a very short region still gets a usable box.
const MIN_HEIGHT_FOR_SPINNER_ROW: u16 = 5;

/// Split a live-region area into (spinner_row, body). The spinner row is
/// reserved in every draw mode; `body` is what the existing vertical layouts
/// then split into input box and status bar. On a short region the spinner
/// row is zero-height.
fn split_spinner_row(area: Rect) -> (Rect, Rect) {
    if area.height < MIN_HEIGHT_FOR_SPINNER_ROW {
        let empty = Rect { height: 0, ..area };
        return (empty, area);
    }
    let chunks =
        Layout::vertical([Constraint::Length(SPINNER_ROWS), Constraint::Min(1)]).split(area);
    (chunks[0], chunks[1])
}

/// Carve the background-command lines (M52 03d2) off the live region: as
/// many as the region has grown for, and no more than the status
/// model has runs for. Returns the lines, their rows, and the rest of the
/// region, which the layouts below split as before.
fn split_background(area: Rect, status: &StatusModel) -> (Vec<String>, Rect, Rect) {
    let extra = area.height.saturating_sub(VIEWPORT_ROWS);
    if extra == 0 || status.running.is_empty() {
        return (Vec::new(), Rect { height: 0, ..area }, area);
    }
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut lines = crate::cli::background_lines::background_lines(
        &status.running,
        status.glyphs.background_line,
        now_unix,
        area.width as usize,
    );
    lines.truncate(extra as usize);
    let n = lines.len() as u16;
    let chunks = Layout::vertical([Constraint::Length(n), Constraint::Min(1)]).split(area);
    (lines, chunks[0], chunks[1])
}

/// The spinner row, the background-command lines under it, and the rest of
/// the region (M53 05b): the lines take the rows `split_background` carves,
/// moved below the spinner row so they sit between the spinner and the
/// input box. The spinner row's presence is decided on the region without
/// the lines, as before, and the box keeps its row whether a turn runs or
/// not. Returns (spinner row, lines, their rows, body).
fn split_spinner_and_background(
    area: Rect,
    status: &StatusModel,
) -> (Rect, Vec<String>, Rect, Rect) {
    let (bg, bg_rect, rest) = split_background(area, status);
    let (spinner_rect, body) = split_spinner_row(rest);
    if bg.is_empty() {
        return (spinner_rect, bg, bg_rect, body);
    }
    let spinner_rect = Rect {
        y: area.y,
        ..spinner_rect
    };
    let bg_rect = Rect {
        y: area.y + spinner_rect.height,
        ..bg_rect
    };
    (spinner_rect, bg, bg_rect, body)
}

/// Draw the background-command lines in their rows, dim gray like the
/// running-tool row.
fn render_background_lines(frame: &mut ratatui::Frame, rect: Rect, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let shown: Vec<Line<'static>> = lines
        .iter()
        .map(|l| {
            Line::styled(
                l.clone(),
                Style::default().fg(Color::Gray).add_modifier(Modifier::DIM),
            )
        })
        .collect();
    frame.render_widget(Paragraph::new(shown), rect);
}

/// Rows for a bottom repin: (clear_from, cursor_park).
///
/// `cursor_park` is the future viewport TOP (`height − rows`, the live region's
/// current height) —
/// see the phase-06 scroll-trap note for why never the bottom row.
/// `clear_from` starts the wipe at the highest of the safe rows: the old
/// viewport top, the end of real committed content (`content_end`), or the
/// park row — whichever is highest on screen. Clearing from `content_end`
/// is what removes stale live-region debris parked between history and the
/// bottom; the `park` clamp makes a full-scrolled session degrade to the
/// bottom-rows-only clear, which is correct there.
fn repin_rows(old_top: u16, content_end: u16, height: u16, rows: u16) -> (u16, u16) {
    let park = height.saturating_sub(rows);
    (old_top.min(content_end).min(park), park)
}

/// Cap on the committed-line history ring used for reanchor repaints. Only
/// the last screenful ever gets repainted, so this just needs to exceed any
/// realistic pane height.
const MAX_REPAINT_HISTORY: usize = 2048;

/// Repaint plan for a reanchor once the screen has scrolled: where to start
/// clearing, where to paint the history tail, and how many rows of it.
///
/// Once any `insert_before` has scrolled the screen, absolute row arithmetic
/// (`origin_row + inserted_rows`) no longer describes reality — tmux may have
/// shifted the grid by amounts the application cannot observe (screen scroll,
/// height-shrink reflow, bottom-park gaps being consumed). The only safe
/// recovery is to clear everything that could hold committed content or live
/// -region debris and repaint the transcript tail from the history ring,
/// bottom-anchored against the future viewport top (`park`).
///
/// `content_top` is the highest row that may still hold committed content:
/// `origin_row - rows_scrolled` (everything above it is pre-renderer shell
/// output that only ever moves into scrollback, never into our region).
/// Returns `(clear_from, paint_top, paint_rows)`.
fn scrolled_repaint_plan(content_top: u16, history_rows: u16, park: u16) -> (u16, u16, u16) {
    let clear_from = content_top.min(park);
    let paint_rows = history_rows.min(park - clear_from);
    (clear_from, park - paint_rows, paint_rows)
}

/// Ratatui-based inline-viewport renderer.
///
/// Owns a `Terminal<B>` with an inline viewport.  The viewport holds only the
/// input box and status bar; everything else is committed to scrollback via
/// `insert_before`.
///
/// `B` is the backend.  Production uses `CrosstermBackend<Stdout>`; tests use
/// `TestBackend`.
pub struct RatatuiRenderer<B: Backend> {
    terminal: Terminal<B>,
    palette: crate::cli::palette::Palette,
    /// Viewport top row at construction — where committed content starts.
    origin_row: u16,
    /// Total rows ever passed to `insert_before` (saturating). origin_row +
    /// inserted_rows = the row just past real content, until the screen
    /// fills and the clamp in `repin_rows` takes over.
    inserted_rows: u16,
    /// Pane width at the last construction or reanchor. A change between
    /// reanchors means tmux reflowed the grid — `reanchor` then takes the
    /// repaint path instead of trusting row arithmetic.
    last_width: u16,
    /// Pane height at the last reanchor (0 until the first one). A change
    /// means tmux shifted the grid vertically by an unobservable amount.
    last_height: u16,
    /// Rows scrolled off the top of the screen by `insert_before` since the
    /// last reanchor normalization: the shortfall between rows inserted and
    /// how far the viewport actually moved down. Zero means the screen has
    /// never scrolled and absolute row arithmetic is still exact; non-zero
    /// switches `reanchor` to the repaint-from-history path.
    rows_scrolled: u16,
    /// Ring of committed transcript rows (one `Line` per screen row), used to
    /// repaint the visible tail deterministically on reanchor. Capped at
    /// `MAX_REPAINT_HISTORY`.
    history: std::collections::VecDeque<Line<'static>>,
    /// Terminal-restore duty; `None` on a TestBackend renderer.
    guard: Option<crate::cli::terminal_guard::TerminalGuard>,
    /// Rows the live region has grown by for the background-command lines
    /// (M52 03d2): the viewport is `VIEWPORT_ROWS + extra_rows` high.
    extra_rows: u16,
}

// Type alias for the production backend.
pub type RatatuiRendererStdout =
    RatatuiRenderer<ratatui::backend::CrosstermBackend<std::io::Stdout>>;

impl RatatuiRenderer<ratatui::backend::CrosstermBackend<std::io::Stdout>> {
    /// Create a new renderer with an inline viewport on stdout.
    ///
    /// Enters raw mode via `crossterm::terminal::enable_raw_mode()` and
    /// constructs the terminal. Callers must **not** have called
    /// `set_raw_mode()` from `input.rs` before this — the two raw-mode
    /// paths conflict.  Call `restore()` on exit to leave the terminal
    /// in cooked mode.
    pub fn new() -> std::io::Result<Self> {
        use crate::cli::terminal_guard::{TerminalGuard, install_panic_restore, restore_terminal};
        install_panic_restore();
        crossterm::terminal::enable_raw_mode()?;
        // Armed before the fallible rest: a later Err still restores via Drop.
        let guard = TerminalGuard::arm(restore_terminal);
        // Bracketed paste: a pasted multi-line block arrives as one paste
        // event, not keypresses. Focus reporting (DEC 1004): ESC[I / ESC[O
        // on tmux pane re-focus — the cue `reanchor` re-pins the box on.
        use crossterm::event::{EnableBracketedPaste, EnableFocusChange};
        use crossterm::execute;
        let _ = execute!(std::io::stdout(), EnableBracketedPaste, EnableFocusChange);
        let backend = ratatui::backend::CrosstermBackend::new(std::io::stdout());
        let mut terminal = Terminal::with_options(
            backend,
            ratatui::TerminalOptions {
                viewport: ratatui::Viewport::Inline(VIEWPORT_ROWS),
            },
        )?;
        let origin_row = terminal.get_frame().area().y;
        let (last_width, last_height) = terminal
            .size()
            .map(|s| (s.width, s.height))
            .unwrap_or((0, 0));
        Ok(Self {
            terminal,
            palette: crate::cli::palette::Palette::from_env(),
            origin_row,
            inserted_rows: 0,
            last_width,
            last_height,
            rows_scrolled: 0,
            history: std::collections::VecDeque::new(),
            guard: Some(guard),
            extra_rows: 0,
        })
    }

    /// Deterministically re-pin the inline viewport to the bottom of the
    /// terminal after tmux moved or rewrapped the screen (window switch,
    /// resize). `Terminal::resize` cannot do this — it anchors relative to
    /// the live cursor and only clears on horizontal shrink — so instead:
    /// wipe from the old viewport top downward, park the cursor exactly at
    /// the new viewport top, and rebuild the Terminal (inline init anchors
    /// at the cursor row with offset 0).
    pub fn reanchor(&mut self) {
        use crossterm::cursor::MoveTo;
        use crossterm::execute;
        use crossterm::terminal::{Clear, ClearType};

        let Ok(size) = self.terminal.size() else {
            return;
        };
        let old_top = self.terminal.get_frame().area().y;
        let rows = self.rows();
        let park = size.height.saturating_sub(rows);
        let old_w = self.last_width;
        let old_h = self.last_height;
        self.last_width = size.width;
        self.last_height = size.height;

        // A pane resize reflows/shifts the grid by amounts we cannot observe,
        // so even a never-scrolled layout stops being trustworthy: force the
        // repaint path whenever the size changed.
        let resized = old_h != size.height || old_w != size.width;

        let (clear_from, paint_top, paint_rows) = if self.rows_scrolled == 0 && !resized {
            // Exact regime: nothing has ever scrolled and the pane size is
            // unchanged, so every committed row is still on screen where we
            // put it and `origin_row + inserted_rows` is the true end of
            // committed content. Clear from the highest trustworthy marker;
            // nothing needs repainting.
            let content_end = self.origin_row.saturating_add(self.inserted_rows);
            let (clear_from, _park) = repin_rows(old_top, content_end, size.height, rows);
            (clear_from, 0, 0)
        } else {
            // Repaint regime: the screen scrolled and/or the pane was
            // resized, so absolute arithmetic is stale. Clear everything that
            // may hold committed content or live-region debris and repaint
            // the transcript tail from the history ring. A height shrink can
            // additionally shift the grid up by as much as the height delta;
            // a width change reflows unpredictably, so clear the whole
            // region in that case.
            let content_top = if old_w != size.width {
                0
            } else {
                self.origin_row
                    .saturating_sub(self.rows_scrolled)
                    .saturating_sub(old_h.saturating_sub(size.height))
            };
            let history_rows = u16::try_from(self.history.len()).unwrap_or(u16::MAX);
            scrolled_repaint_plan(content_top, history_rows, park)
        };

        if std::env::var("DAEMONEYE_REANCHOR_TRACE").is_ok()
            && let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("/tmp/daemoneye-reanchor.log")
        {
            use std::io::Write as _;
            let _ = writeln!(
                f,
                "reanchor old_top={old_top} inserted={} scrolled={} park={park} w={} h={} old_w={old_w} clear_from={clear_from} paint_top={paint_top} paint_rows={paint_rows}",
                self.inserted_rows, self.rows_scrolled, size.width, size.height
            );
        }

        let mut out = std::io::stdout();
        if execute!(out, MoveTo(0, clear_from), Clear(ClearType::FromCursorDown)).is_err() {
            return;
        }
        if paint_rows > 0 {
            let tail: Vec<Line<'static>> = self
                .history
                .iter()
                .skip(self.history.len().saturating_sub(paint_rows as usize))
                .cloned()
                .collect();
            let area = Rect {
                x: 0,
                y: paint_top,
                width: size.width,
                height: paint_rows,
            };
            let backend = ratatui::backend::CrosstermBackend::new(std::io::stdout());
            if let Ok(mut fixed) = Terminal::with_options(
                backend,
                ratatui::TerminalOptions {
                    viewport: ratatui::Viewport::Fixed(area),
                },
            ) {
                let _ = fixed.draw(|frame| {
                    let text: ratatui::text::Text<'static> = tail.into();
                    frame.render_widget(Paragraph::new(text), frame.area());
                });
            }
        }
        if execute!(out, MoveTo(0, park)).is_err() {
            return;
        }
        let backend = ratatui::backend::CrosstermBackend::new(std::io::stdout());
        if let Ok(terminal) = Terminal::with_options(
            backend,
            ratatui::TerminalOptions {
                viewport: ratatui::Viewport::Inline(rows),
            },
        ) {
            self.terminal = terminal;
            if self.rows_scrolled > 0 {
                // Normalize back into the exact regime: committed content now
                // provably ends at `park` (the repainted tail), so absolute
                // arithmetic is trustworthy again until the next scroll.
                self.origin_row = paint_top;
                self.inserted_rows = paint_rows;
                self.rows_scrolled = 0;
            }
        }
    }
}

/// A backend the renderer can build again for a new live-region height
/// (M52 03d2): ratatui fixes an inline viewport's height when the
/// `Terminal` is made, so growing or shrinking it means a new `Terminal`.
pub trait Rebuild: Backend + Sized {
    /// A backend on the same screen, for the new `Terminal`.
    fn fresh(&self) -> Self;
}

impl Rebuild for ratatui::backend::CrosstermBackend<std::io::Stdout> {
    fn fresh(&self) -> Self {
        ratatui::backend::CrosstermBackend::new(std::io::stdout())
    }
}

impl<B: Backend> RatatuiRenderer<B> {
    /// The live region's current height: the base rows plus the rows the
    /// background-command lines take.
    pub(crate) fn rows(&self) -> u16 {
        VIEWPORT_ROWS.saturating_add(self.extra_rows)
    }
}

impl<B: Rebuild> RatatuiRenderer<B> {
    /// Size the live region for `n` background-command lines (M52 03d2).
    /// Nothing happens when `n` is the current count. Otherwise the old
    /// region is cleared and the inline viewport is built again at the same
    /// top row with the new height. When the screen has no room below for a
    /// taller region, ratatui scrolls it up first, so committed text moves
    /// up instead of being drawn over; those rows count as scrolled, which
    /// sends the next `reanchor` down its repaint path. A shorter region
    /// leaves blank rows below it.
    pub fn set_extra_rows(&mut self, n: u16) {
        if n == self.extra_rows {
            return;
        }
        let old_top = self.terminal.get_frame().area().y;
        let _ = self.terminal.clear();
        let _ = self.terminal.backend_mut().flush();
        let mut backend = self.terminal.backend().fresh();
        if backend
            .set_cursor_position(ratatui::layout::Position { x: 0, y: old_top })
            .is_err()
        {
            return;
        }
        let rows = VIEWPORT_ROWS.saturating_add(n);
        if let Ok(mut terminal) = Terminal::with_options(
            backend,
            ratatui::TerminalOptions {
                viewport: ratatui::Viewport::Inline(rows),
            },
        ) {
            let new_top = terminal.get_frame().area().y;
            self.rows_scrolled = self
                .rows_scrolled
                .saturating_add(old_top.saturating_sub(new_top));
            self.terminal = terminal;
            self.extra_rows = n;
        }
    }
}

#[path = "render_ratatui_draw.rs"]
mod draw;

use draw::paint_cursor;

/// The history panel's border style: palette red, bold — the style
/// `commit_panel_labeled` draws its `╭─ … ─╮` rules with, and the style the
/// input box's rules must match so the live region reads as one system.
pub(crate) fn history_border_style(palette: &crate::cli::palette::Palette) -> Style {
    Style::default()
        .fg(palette.red())
        .add_modifier(Modifier::BOLD)
}

/// The input box's `Block`: top and bottom rules only — the side columns are
/// blank so a multi-line copy from the terminal has no `│` in it — with
/// horizontal padding 1 so the inner area is where `Borders::ALL` put it.
fn input_box_block(palette: &crate::cli::palette::Palette) -> Block<'static> {
    Block::default()
        .borders(Borders::TOP | Borders::BOTTOM)
        .border_type(BorderType::Plain)
        .border_style(history_border_style(palette))
        .padding(Padding::horizontal(1))
}

/// Overwrite the input box's four corner cells in `frame`'s buffer. ratatui
/// draws no corners on a `Block` with only `TOP | BOTTOM` borders — the
/// box's sides must stay blank paste-safe columns — so the `╭`/`╮`/`╰`/`╯`
/// are painted onto the rule rows after the paragraph renders, in the same
/// style the rules carry. Shared by every region that draws the box.
fn draw_input_box_corners(frame: &mut ratatui::Frame, area: Rect, style: Style) {
    let left = area.x;
    let right = area.x + area.width.saturating_sub(1);
    let top = area.y;
    let bottom = area.y + area.height.saturating_sub(1);
    for (x, y, glyph) in [
        (left, top, "╭"),
        (right, top, "╮"),
        (left, bottom, "╰"),
        (right, bottom, "╯"),
    ] {
        if let Some(cell) = frame.buffer_mut().cell_mut((x, y)) {
            cell.set_symbol(glyph).set_style(style);
        }
    }
}

/// Render the live (non-committed) region: input box + status bar.
fn render_live_region(
    frame: &mut ratatui::Frame,
    area: Rect,
    input_text: &ratatui::text::Text<'_>,
    status: &StatusModel,
    cursor_pos: Option<(u16, u16)>, // (col, row) within content area (before scroll)
    palette: &crate::cli::palette::Palette,
) {
    let (spinner_rect, bg, bg_rect, body) = split_spinner_and_background(area, status);
    render_background_lines(frame, bg_rect, &bg);
    let _spinner_rect = spinner_rect; // reserved, blank in this mode

    let chunks = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(body);

    // ── Input box ──────────────────────────────────────────────
    let content_area = chunks[0];
    let content_height = content_area.height.saturating_sub(2) as usize; // minus borders

    // Compute scroll offset so the cursor row stays visible
    let scroll_offset = if let Some((_, cursor_row)) = cursor_pos {
        let cursor_row = cursor_row as usize;
        if cursor_row >= content_height {
            (cursor_row + 1).saturating_sub(content_height) as u16
        } else {
            0
        }
    } else {
        0
    };

    let input_para = Paragraph::new(input_text.clone())
        .block(input_box_block(palette))
        .scroll((scroll_offset, 0));
    frame.render_widget(input_para, content_area);
    draw_input_box_corners(frame, content_area, history_border_style(palette));

    // ── Set cursor position (clamped to visible content area) ──
    if let Some((col, row)) = cursor_pos {
        let visible_row = (row as usize).saturating_sub(scroll_offset as usize);
        // Clamp to the text width (width - 2): the padding column right of
        // the text, so a cursor at the end of a full row sits after the last
        // character, not on it.
        let x = content_area.x + 1 + col.min(content_area.width.saturating_sub(2));
        let y =
            content_area.y + 1 + (visible_row as u16).min(content_area.height.saturating_sub(3));
        paint_cursor(frame, x, y, palette);
        frame.set_cursor_position((x, y));
    }

    // ── Status bar ─────────────────────────────────────────────
    render_status_bar(frame, chunks[1], status, palette);
}

/// The approval options line: bright-yellow key letters in blood-red
/// brackets, dim redirect affordance. `session_label` is "session" or
/// "sudo session"; an empty label means the panel offers no session grant,
/// so the `[A]` span and its separator are dropped.
fn approval_options_line(session_label: &str, red: Color, yellow: Color) -> Line<'static> {
    let key =
        |c: &'static str| Span::styled(c, Style::default().fg(yellow).add_modifier(Modifier::BOLD));
    let br = |s: &'static str| Span::styled(s, Style::default().fg(red));
    let word = |s: String| Span::styled(s, Style::default().fg(red));
    let mut spans = vec![br("["), key("Y"), br("]"), word("es".to_string())];
    if !session_label.is_empty() {
        spans.extend([
            Span::raw("  "),
            br("["),
            key("A"),
            br("]"),
            word(format!("pprove for {session_label}")),
        ]);
    }
    spans.extend([
        Span::raw("  "),
        br("["),
        key("N"),
        br("]"),
        word("o".to_string()),
        Span::raw("  "),
        Span::styled(
            "or type to redirect",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::DIM),
        ),
    ]);
    Line::from(spans)
}

/// The credential-dialog hint line: `[Enter] submit  [Esc] cancel`,
/// yellow key words in blood-red brackets, dim tail.
fn credential_hint_line(red: Color, yellow: Color) -> Line<'static> {
    let key =
        |c: &'static str| Span::styled(c, Style::default().fg(yellow).add_modifier(Modifier::BOLD));
    let br = |s: &'static str| Span::styled(s, Style::default().fg(red));
    Line::from(vec![
        br("["),
        key("Enter"),
        br("]"),
        Span::styled(" submit", Style::default().fg(red)),
        Span::raw("  "),
        br("["),
        key("Esc"),
        br("]"),
        Span::styled(" cancel", Style::default().fg(red)),
    ])
}

/// Render the live region with a prompt above the input box.
///
/// Layout: top rows show the prompt text, the bottom rows show the
/// bordered input box (with the current input text) and the status bar.
fn render_prompt_region(
    frame: &mut ratatui::Frame,
    area: Rect,
    prompt: &str,
    input: &InputLine,
    status: &StatusModel,
    palette: &crate::cli::palette::Palette,
) {
    let (bg, bg_rect, area) = split_background(area, status);
    render_background_lines(frame, bg_rect, &bg);
    let (spinner_rect, body) = split_spinner_row(area);

    if area.height < 4 {
        // Genuinely too small for prompt + box + status — existing fallback.
        let input_text = input.as_str();
        let it: ratatui::text::Text<'_> = input_text
            .split('\n')
            .map(|l| Line::from(Span::raw(l)))
            .collect();
        render_live_region(frame, area, &it, status, None, palette);
        return;
    }

    // Rows the prompt, box and status bar are drawn into. When the reserved
    // spinner row exists (height >= MIN_HEIGHT_FOR_SPINNER_ROW) the prompt
    // takes it and the box keeps its stable row. When it does not, carve a
    // one-row prompt strip off the top of `body` instead — the box shifts, but
    // at this size a visible prompt matters more than a stable box.
    let (prompt_rect, rest) = if spinner_rect.height > 0 {
        (spinner_rect, body)
    } else {
        let split = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).split(body);
        (split[0], split[1])
    };

    let chunks = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(rest);

    // ── Prompt text ────────────────────────────────────────────
    let prompt_line = Line::from(Span::styled(
        prompt,
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
    ));
    let prompt_para = Paragraph::new(prompt_line);
    frame.render_widget(prompt_para, prompt_rect);

    // ── Input box ──────────────────────────────────────────────
    // The same wrapper `draw` uses, so the glyphs and the cursor agree on
    // the wrap points.
    let content_area = chunks[0];
    let content_width = content_area.width.saturating_sub(2) as usize;
    let visual: Vec<String> = input
        .visual_lines(content_width)
        .into_iter()
        .map(|l| l.into_iter().collect())
        .collect();
    let input_text_obj: ratatui::text::Text<'_> = visual
        .into_iter()
        .map(|l| Line::from(Span::raw(l)))
        .collect();
    let (vis_row, vis_col) = input.cursor_visual_pos(content_width);
    let input_para = Paragraph::new(input_text_obj).block(input_box_block(palette));
    frame.render_widget(input_para, content_area);
    draw_input_box_corners(frame, content_area, history_border_style(palette));

    // ── Cursor ─────────────────────────────────────────────────
    let x = content_area.x + 1 + (vis_col as u16).min(content_area.width.saturating_sub(2));
    let y = content_area.y + 1 + (vis_row as u16).min(content_area.height.saturating_sub(3));
    paint_cursor(frame, x, y, palette);
    frame.set_cursor_position((x, y));

    // ── Status bar ─────────────────────────────────────────────
    render_status_bar(frame, chunks[1], status, palette);
}

/// Render the live region with a spinner message replacing the input box content.
/// `typeahead_text` is what the user typed mid-turn (M32 #18): it fills the
/// input box instead of today's empty one.
fn render_spinner_region(
    frame: &mut ratatui::Frame,
    area: Rect,
    spinner_line: Line<'static>,
    typeahead_text: &str,
    status: &StatusModel,
    palette: &crate::cli::palette::Palette,
) {
    let (spinner_rect, bg, bg_rect, body) = split_spinner_and_background(area, status);
    render_background_lines(frame, bg_rect, &bg);

    // ── Spinner line in the reserved row ───────────────────────
    let spinner_para = Paragraph::new(spinner_line);
    frame.render_widget(spinner_para, spinner_rect);

    // ── Bordered input box holding the kept text ──
    let chunks = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(body);
    let content_area = chunks[0];
    let input_para = Paragraph::new(typeahead_text.to_string()).block(input_box_block(palette));
    frame.render_widget(input_para, content_area);
    draw_input_box_corners(frame, content_area, history_border_style(palette));

    // ── Cursor at the end of the type-ahead text ───────────
    let lines: Vec<&str> = typeahead_text.split('\n').collect();
    let last = lines.last().copied().unwrap_or_default();
    let cursor_cells = unicode_width::UnicodeWidthStr::width(last);
    let x = content_area
        .x
        .saturating_add(1 + cursor_cells as u16)
        .min(content_area.x + content_area.width.saturating_sub(1));
    let y = content_area.y + 1 + (lines.len().saturating_sub(1) as u16);
    paint_cursor(frame, x, y, palette);
    frame.set_cursor_position((x, y));

    // ── Status bar ─────────────────────────────────────────────
    render_status_bar(frame, chunks[1], status, palette);
}

/// The rows `[start, end)` a picker of `len` rows shows in `height` lines:
/// all of them when they fit, otherwise a window that ends at `selected` once
/// it has moved past the first `height` rows.
pub(crate) fn picker_window(len: usize, selected: usize, height: usize) -> (usize, usize) {
    if len <= height {
        return (0, len);
    }
    let start = (selected + 1).saturating_sub(height).min(len - height);
    (start, start + height)
}

fn truncate_with_ellipsis(s: &str, max: usize) -> String {
    if Span::raw(s).width() <= max {
        s.to_string()
    } else if max == 0 {
        String::new()
    } else {
        let kept = take_width(s, max - 1);
        format!("{kept}…")
    }
}

/// The longest prefix of `s` whose display width is at most `max` columns. A
/// grapheme wider than the remaining budget is not split; the prefix ends
/// before it.
pub(crate) fn take_width(s: &str, max: usize) -> String {
    let mut kept = String::new();
    let mut used = 0usize;
    for ch in s.chars() {
        let w = Span::raw(ch.to_string()).width();
        if used + w > max {
            break;
        }
        used += w;
        kept.push(ch);
    }
    kept
}

/// The display width of `s` in terminal columns.
pub(crate) fn display_width(s: &str) -> usize {
    ratatui::text::Span::raw(s).width()
}

/// The status bar under the live region: the model's glyph-led line, at
/// this instant, over the palette.
fn render_status_bar(
    frame: &mut ratatui::Frame,
    area: Rect,
    status: &StatusModel,
    palette: &crate::cli::palette::Palette,
) {
    let line = crate::cli::status_bar::status_bar_line(
        status,
        std::time::Instant::now(),
        palette,
        area.width,
    );
    let status_block = Block::default().borders(Borders::NONE);
    frame.render_widget(Paragraph::new(line).block(status_block), area);
}

/// The panel an approval or credential dialog draws in: rounded, a red
/// border, a bold yellow title. The picker draws a plain border on purpose:
/// it asks for a choice, not an approval.
fn alert_panel(title: &str, red: Color, yellow: Color) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(red))
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(yellow).add_modifier(Modifier::BOLD),
        ))
}

#[cfg(test)]
pub(crate) mod test_support {
    //! Test-only access to `RatatuiRenderer<TestBackend>`: a constructor the
    //! production paths never call, and the committed rows in screen order.
    use super::*;
    use ratatui::backend::TestBackend;

    /// A renderer over an `cols`×`rows` test backend with an inline viewport
    /// of `VIEWPORT_ROWS` rows, drawing in truecolour.
    pub(crate) fn renderer(cols: u16, rows: u16) -> RatatuiRenderer<TestBackend> {
        let terminal = Terminal::with_options(
            TestBackend::new(cols, rows),
            ratatui::TerminalOptions {
                viewport: ratatui::Viewport::Inline(VIEWPORT_ROWS),
            },
        )
        .unwrap();
        RatatuiRenderer {
            terminal,
            palette: crate::cli::palette::Palette::for_depth(
                crate::cli::palette::ColorDepth::Truecolor,
            ),
            origin_row: 0,
            inserted_rows: 0,
            rows_scrolled: 0,
            history: std::collections::VecDeque::new(),
            last_width: 0,
            last_height: 0,
            guard: None,
            extra_rows: 0,
        }
    }

    impl super::Rebuild for TestBackend {
        fn fresh(&self) -> Self {
            self.clone()
        }
    }

    /// The committed rows, oldest first, from the history ring: the order
    /// `commit`, `commit_styled` and `commit_panel_labeled` record is the
    /// order on screen.
    pub(crate) fn committed_rows(renderer: &RatatuiRenderer<TestBackend>) -> Vec<String> {
        renderer
            .history
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
            })
            .collect()
    }

    /// The live region's rows in screen order, read from the backend's
    /// buffer: the spinner row sits just above the input box's top rule,
    /// so the rows from `corner_row - 1` down are what the live frame drew.
    pub(crate) fn live_rows(renderer: &RatatuiRenderer<TestBackend>) -> Vec<String> {
        let buf = renderer.terminal.backend().buffer();
        let cols = buf.area.width;
        let is_rule = |y: u16| {
            (0..cols).all(|x| {
                let sym = buf[(x, y)].symbol();
                sym == "─" || sym == "╭" || sym == "╮" || sym == "╰" || sym == "╯"
            })
        };
        let corner = (0..buf.area.height).find(|&y| is_rule(y));
        let start = corner.map(|c| c.saturating_sub(1)).unwrap_or(0);
        (start..buf.area.height)
            .map(|y| (0..cols).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    /// The live region's rows, read from the backend's buffer by the
    /// viewport's place, where `live_rows` finds the region by the input
    /// box's top rule.
    pub(crate) fn viewport_rows(renderer: &mut RatatuiRenderer<TestBackend>) -> Vec<String> {
        let viewport = renderer.terminal.get_frame().area();
        let buf = renderer.terminal.backend().buffer();
        let cols = buf.area.width;
        (viewport.y..viewport.y + viewport.height)
            .map(|y| (0..cols).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect()
    }
}

#[cfg(test)]
#[path = "render_ratatui_layout_tests.rs"]
mod layout_tests;
#[cfg(test)]
#[path = "render_ratatui_tests.rs"]
mod tests;
