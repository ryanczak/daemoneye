//! `top`'s page (M52 09c2): the snapshot assembled into one screen — a
//! header line, then the sections in [`Section`] order with bold headings
//! and tone colour, folded to the height. `--once` prints it as plain
//! text; the live screen moves onto it in 09d.

use std::time::Instant;

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::screen::{ScreenItem, Section, Target, Tone};
use crate::cli::palette::Palette;
use crate::cli::status_bar::fit_slots;
use crate::cli::status_bar::words::TwoFormPart;
use crate::cli::status_glyphs::GlyphSet;

/// The page's `Recent` cap when nothing folds: `--once` keeps the newest
/// 10.
pub(crate) const RECENT_ONCE_ROWS: usize = 10;

/// One row of the page: its fitted line and where Enter takes the user.
#[derive(Debug, Clone, PartialEq)]
pub struct PageRow {
    /// The row's line, ready to draw.
    pub line: Line<'static>,
    /// Where Enter opens the row; `None` for a heading, the header and a
    /// row that opens nothing.
    pub target: Option<super::screen::Target>,
}

/// The rank the header's lead sits at: it drops last, after every fact.
const HEADER_LEAD_RANK: u16 = 30;
/// The header's facts' ranks, dropping from the right end inward.
const HEADER_UPTIME_RANK: u16 = 20;
const HEADER_MODEL_RANK: u16 = 19;
const HEADER_COST_RANK: u16 = 18;
const HEADER_CHATS_RANK: u16 = 17;
const HEADER_GHOSTS_RANK: u16 = 16;

/// One text slot in the header line.
fn header_part(text: String, rank: u16) -> Vec<TwoFormPart> {
    vec![TwoFormPart {
        wide: vec![Span::styled(text.clone(), Style::default())],
        compact: vec![Span::styled(text, Style::default())],
        rank,
    }]
}

/// The cost part by the bar's `$`-glyph rule: a dialect whose cost glyph is
/// the `$` sign shows the signed value alone, never `$$0.77`.
fn header_cost(cost: f64, g: &GlyphSet) -> Vec<TwoFormPart> {
    let text = format!("${cost:.2}");
    let text = if g.cost.contains('$') {
        text
    } else {
        format!("{} {text}", g.cost)
    };
    header_part(text, HEADER_COST_RANK)
}

/// The header row: `daemoneye` and the daemon's glyph, then `up <age>`, the
/// model, today's cost, `N chats` and `N ghosts`. The lead drops last.
/// `status`'s page draws this same row as its row 0.
pub(crate) fn header(snapshot: &super::TopSnapshot, g: &GlyphSet, width: u16) -> Line<'static> {
    let lead_glyph = if snapshot.daemon.is_some() {
        g.idle
    } else {
        g.daemon_down
    };
    let chats = match &snapshot.chats {
        // The chats a client is attached to, as `status` counts them; a
        // detached session keeps its row but is not a chat on screen.
        super::ChatsPanel::Rows(rows) => rows.iter().filter(|r| r.attached).count(),
        super::ChatsPanel::DaemonDown => 0,
    };
    // A ghost still running: live or stale, never a dead run whose state
    // still reads running.
    let ghosts = snapshot
        .runs
        .iter()
        .filter(|r| {
            r.kind == "ghost"
                && matches!(r.liveness, super::Liveness::Live | super::Liveness::Stale)
        })
        .count();
    let uptime = match &snapshot.daemon {
        Some(d) => format!("up {}", crate::cli::status::fmt_uptime(d.uptime_secs)),
        None => "up -".to_string(),
    };
    let slots = vec![
        header_part(format!("daemoneye {lead_glyph}"), HEADER_LEAD_RANK),
        header_part(uptime, HEADER_UPTIME_RANK),
        header_part(model_text(snapshot), HEADER_MODEL_RANK),
        header_cost(snapshot.budget.ai_cost, g),
        header_part(
            format!("{chats} {}", if chats == 1 { "chat" } else { "chats" }),
            HEADER_CHATS_RANK,
        ),
        header_part(format!("{ghosts} ghosts"), HEADER_GHOSTS_RANK),
    ];
    fit_slots(slots, width)
}

/// The model the header names: the daemon's when it answered, `-` when it
/// did not.
fn model_text(snapshot: &super::TopSnapshot) -> String {
    snapshot
        .daemon
        .as_ref()
        .map(|d| format!("{}/{}", d.provider, d.model))
        .unwrap_or_else(|| "-".to_string())
}

/// A section's heading row: its name, bold, no target.
///
/// With `label: None` the section's own word; `status` passes its own
/// headings through `Some`.
pub(crate) fn heading(section: Section, label: Option<&str>) -> PageRow {
    PageRow {
        line: Line::styled(
            label.unwrap_or(section_label(section)).to_string(),
            Style::default().bold(),
        ),
        target: None,
    }
}

/// The heading word a section shows.
fn section_label(section: Section) -> &'static str {
    match section {
        Section::NeedsYou => "NEEDS YOU",
        Section::Chats => "CHATS",
        Section::Factory => "FACTORY",
        Section::Working => "WORKING",
        Section::Jobs => "JOBS",
        Section::Spend => "SPEND",
        Section::Recent => "RECENT",
    }
}

/// Two spaces before a row's first span, and the tone's colour: a section's
/// shown item.
pub(crate) fn shown(item: ScreenItem, palette: &Palette) -> PageRow {
    PageRow {
        line: tone_line(indent(item.line), item.tone, palette),
        target: item.target,
    }
}

/// Two spaces before a row's first span.
pub(crate) fn indent(line: Line<'static>) -> Line<'static> {
    let mut spans = vec![Span::raw("  ".to_string())];
    spans.extend(line.spans.iter().cloned());
    Line::from(spans)
}

/// Apply a tone to a line's foreground, leaving the bar's own styling on a
/// chat row untouched.
pub(crate) fn tone_line(line: Line<'static>, tone: Tone, palette: &Palette) -> Line<'static> {
    let fg = match tone {
        Tone::Plain => return line,
        Tone::Bad => palette.red(),
        Tone::Warn => palette.yellow(),
        Tone::Dim => ratatui::style::Color::Gray,
    };
    line.patch_style(Style::default().fg(fg))
}

/// What needs the person, the same for `status`: the firing alerts, the factory
/// projects with a question, then the shells and the failures.
pub(crate) fn attention(
    snapshot: &super::TopSnapshot,
    g: &GlyphSet,
    now_unix: u64,
    width: u16,
) -> Vec<ScreenItem> {
    let (alerts, shells) = (&snapshot.alerts, &snapshot.shells);
    let mut items =
        super::screen::needs_you(alerts, shells, &snapshot.failures, g, now_unix, width);
    let first = |item: &ScreenItem| matches!(item.target, None | Some(Target::Alert(_)));
    let at = items.iter().take_while(|item| first(item)).count();
    let parked = super::factory::factory_needs_you(&snapshot.factory, g, now_unix, width);
    items.splice(at..at, parked);
    items
}

/// The page: the header, then every shown section in order — heading first,
/// then its items. With `height: Some(h)` at most `h` rows are kept: every
/// shown section first earns its heading and one item, then a section with
/// more items earns a second slot for its `… N more` row, then the
/// sections grow in section order while rows remain. A section that cannot
/// show everything ends with `… N more` (N = every item not shown) unless
/// it has only its one slot, and one whose heading does not fit is left
/// out.
/// With `height: None` nothing folds except `Recent`, which keeps its
/// newest 10. The ages run from the snapshot's `taken_at`; `now` is the
/// monotonic clock the chat rows' burn rates use.
pub fn page(
    snapshot: &super::TopSnapshot,
    filter: &str,
    g: &'static GlyphSet,
    palette: &Palette,
    now: Instant,
    width: u16,
    height: Option<u16>,
) -> Vec<PageRow> {
    if height == Some(0) {
        return Vec::new();
    }
    let now_unix = snapshot.taken_at.timestamp().max(0) as u64;
    // Items are indented two columns, so they are built two narrower.
    let item_w = width.saturating_sub(2);
    let mut sections: Vec<(Section, Vec<ScreenItem>)> = Vec::new();
    let needs_you = attention(snapshot, g, now_unix, item_w);
    if !needs_you.is_empty() {
        sections.push((Section::NeedsYou, needs_you));
    }
    let chats = super::screen::chats(&snapshot.chats, g, palette, now, now_unix, item_w);
    if !chats.is_empty() {
        sections.push((Section::Chats, chats));
    }
    let factory = super::factory::factory(&snapshot.factory, now_unix, item_w);
    if !factory.is_empty() {
        sections.push((Section::Factory, factory));
    }
    let working = super::screen::working(&snapshot.runs, &snapshot.shells, now_unix, item_w);
    if !working.is_empty() {
        sections.push((Section::Working, working));
    }
    let jobs = super::screen::jobs(&snapshot.jobs, g, snapshot.taken_at, item_w);
    if !jobs.is_empty() {
        sections.push((Section::Jobs, jobs));
    }
    let spend = super::screen::spend(&snapshot.spend, &snapshot.budget, g, item_w);
    sections.push((Section::Spend, spend));
    let activity =
        super::collapse_activity(super::filter_activity(snapshot.activity.clone(), filter));
    let recent = super::screen::recent(&activity, item_w);
    if !recent.is_empty() {
        sections.push((Section::Recent, recent));
    }

    let mut rows = vec![PageRow {
        line: header(snapshot, g, width),
        target: None,
    }];
    let mut remaining = height.map(|h| h.saturating_sub(1) as usize);

    // Pass 1: every shown section earns its heading and one item, in
    // section order, while rows remain. A section whose heading (and one
    // item) does not fit is left out, and nothing after it fits either.
    let mut planned: Vec<(Section, Vec<ScreenItem>, usize)> = Vec::new();
    for (section, mut items) in sections {
        if items.is_empty() {
            continue;
        }
        // `--once`: nothing folds except `Recent`, which keeps its newest
        // 10.
        if remaining.is_none() && section == Section::Recent && items.len() > RECENT_ONCE_ROWS {
            let start = items.len() - RECENT_ONCE_ROWS;
            items.drain(..start);
        }
        match remaining {
            Some(b) if b < 2 => break,
            Some(b) => {
                remaining = Some(b - 2);
                planned.push((section, items, 1));
            }
            None => {
                let visible = items.len();
                planned.push((section, items, visible));
            }
        }
    }

    // Pass 1b: a section with more items than its one slot gets a second
    // slot for its `… N more` row, in section order, before any section
    // grows. One that gets none keeps its single item: every shown section
    // shows at least one.
    if remaining.is_some() {
        for (_section, items, visible) in &mut planned {
            if *visible == 1 && items.len() > 1 {
                match remaining {
                    Some(0) | None => break,
                    Some(b) => {
                        remaining = Some(b - 1);
                        *visible += 1;
                    }
                }
            }
        }
    }

    // Pass 2: grow the sections, in section order, to all their items
    // while rows remain.
    if remaining.is_some() {
        for (_section, items, visible) in &mut planned {
            while *visible < items.len() {
                match remaining {
                    Some(0) | None => break,
                    Some(b) => {
                        remaining = Some(b - 1);
                        *visible += 1;
                    }
                }
            }
        }
    }

    // Emit: `Recent` shows its newest rows — the oldest are folded away
    // first — and a section that cannot show every item ends with
    // `… N more` in place of its last visible item.
    for (section, items, visible) in planned {
        rows.push(heading(section, None));
        // A section that cannot show every item gives its last slot to the
        // `… N more` row, and N counts every item not shown. With a single
        // slot it keeps its item instead.
        let truncated = visible < items.len() && visible >= 2;
        let shown_rows = if truncated { visible - 1 } else { visible };
        let hidden = items.len() - shown_rows;
        // `Recent` keeps its newest rows: the oldest are folded away first.
        let start = if section == Section::Recent {
            items.len() - shown_rows
        } else {
            0
        };
        for item in items.into_iter().skip(start).take(shown_rows) {
            rows.push(shown(item, palette));
        }
        if truncated {
            rows.push(more_row(hidden, section));
        }
    }
    rows
}

/// A section's `… N more` line, dim, targeted at the section view Enter
/// opens.
fn more_row(hidden: usize, section: Section) -> PageRow {
    PageRow {
        line: Line::styled(
            format!("  … {hidden} more"),
            Style::default().fg(ratatui::style::Color::Gray),
        ),
        target: Some(super::screen::Target::Section(section)),
    }
}

/// The section view Enter opens from a `… N more` row: the header, then
/// that section alone with every item and no folding — for `Recent`, every
/// filtered row with no cap. The same heading, indent and tone rules as
/// [`page`].
pub fn section_page(
    snapshot: &super::TopSnapshot,
    filter: &str,
    g: &'static GlyphSet,
    palette: &Palette,
    now: Instant,
    width: u16,
    section: Section,
) -> Vec<PageRow> {
    let now_unix = snapshot.taken_at.timestamp().max(0) as u64;
    let item_w = width.saturating_sub(2);
    let items: Vec<ScreenItem> = match section {
        Section::NeedsYou => attention(snapshot, g, now_unix, item_w),
        Section::Chats => super::screen::chats(&snapshot.chats, g, palette, now, now_unix, item_w),
        Section::Factory => super::factory::factory(&snapshot.factory, now_unix, item_w),
        Section::Working => {
            super::screen::working(&snapshot.runs, &snapshot.shells, now_unix, item_w)
        }
        Section::Jobs => super::screen::jobs(&snapshot.jobs, g, snapshot.taken_at, item_w),
        Section::Spend => super::screen::spend(&snapshot.spend, &snapshot.budget, g, item_w),
        Section::Recent => {
            let activity =
                super::collapse_activity(super::filter_activity(snapshot.activity.clone(), filter));
            super::screen::recent(&activity, item_w)
        }
    };
    let mut rows = vec![PageRow {
        line: header(snapshot, g, width),
        target: None,
    }];
    if items.is_empty() {
        return rows;
    }
    rows.push(heading(section, None));
    rows.extend(items.into_iter().map(|item| shown(item, palette)));
    rows
}

/// The page's rows as plain text: the spans joined per row, one row per
/// line. No ANSI and no tone colour — the caller pipes this through
/// `escape_controls`. Shared by `top --once` and `daemoneye status`.
pub(crate) fn rows_to_plain_text(rows: &[PageRow]) -> String {
    rows.iter()
        .map(|row| {
            row.line
                .spans
                .iter()
                .map(|s| s.content.clone())
                .collect::<String>()
        })
        .collect::<Vec<String>>()
        .join("\n")
}

/// The page's rows with their colours, for a terminal: each span's style
/// over its line's (the tone colour and a heading's bold live on the line)
/// as one SGR sequence, its text through `escape_controls` so no control
/// byte from outside reaches the terminal, and a reset after it.
pub(crate) fn rows_to_ansi(rows: &[PageRow]) -> String {
    rows.iter()
        .map(|row| {
            let mut out = String::new();
            for span in &row.line.spans {
                let text = crate::cli::render::escape_controls(&span.content);
                let sgr = sgr_of(row.line.style.patch(span.style));
                if sgr.is_empty() {
                    out.push_str(&text);
                } else {
                    out.push_str(&format!("\x1b[{sgr}m{text}\x1b[0m"));
                }
            }
            out
        })
        .collect::<Vec<String>>()
        .join("\n")
}

/// One style's SGR parameters: bold, dim and the foreground colour.
fn sgr_of(style: Style) -> String {
    use ratatui::style::{Color, Modifier};
    let mut codes: Vec<String> = Vec::new();
    if style.add_modifier.contains(Modifier::BOLD) {
        codes.push("1".to_string());
    }
    if style.add_modifier.contains(Modifier::DIM) {
        codes.push("2".to_string());
    }
    let fg = match style.fg {
        None | Some(Color::Reset) => None,
        Some(Color::Black) => Some("30".to_string()),
        Some(Color::Red) => Some("31".to_string()),
        Some(Color::Green) => Some("32".to_string()),
        Some(Color::Yellow) => Some("33".to_string()),
        Some(Color::Blue) => Some("34".to_string()),
        Some(Color::Magenta) => Some("35".to_string()),
        Some(Color::Cyan) => Some("36".to_string()),
        Some(Color::Gray) => Some("37".to_string()),
        Some(Color::DarkGray) => Some("90".to_string()),
        Some(Color::LightRed) => Some("91".to_string()),
        Some(Color::LightGreen) => Some("92".to_string()),
        Some(Color::LightYellow) => Some("93".to_string()),
        Some(Color::LightBlue) => Some("94".to_string()),
        Some(Color::LightMagenta) => Some("95".to_string()),
        Some(Color::LightCyan) => Some("96".to_string()),
        Some(Color::White) => Some("97".to_string()),
        Some(Color::Rgb(r, g, b)) => Some(format!("38;2;{r};{g};{b}")),
        Some(Color::Indexed(n)) => Some(format!("38;5;{n}")),
    };
    codes.extend(fg);
    codes.join(";")
}

/// The `--once` text: the page at `width` with nothing folded but
/// `Recent`, as plain text, one row per line, no ANSI. The caller escapes
/// it before printing.
pub fn once_text(
    snapshot: &super::TopSnapshot,
    filter: &str,
    g: &'static GlyphSet,
    width: u16,
) -> String {
    let palette = crate::cli::palette::Palette::for_depth(crate::cli::palette::ColorDepth::Ansi16);
    let rows = page(snapshot, filter, g, &palette, Instant::now(), width, None);
    rows_to_plain_text(&rows)
}
