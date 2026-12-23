//! Drawing `top` (M52 09d1): one frame of the page — [`super::page::page`]
//! over the snapshot at the model's stored size — one row per terminal row,
//! with the selected row reversed across its line, and the footer on the
//! last row.

use super::*;

/// Draw one frame at the wall clock: [`draw_at`] with the local zone now.
pub fn draw(frame: &mut ratatui::Frame<'_>, model: &TopModel) {
    draw_at(frame, model);
}

/// Draw one frame: the page's rows from the top, one per terminal row, the
/// selected row drawn reversed across its line; the last row is the footer.
/// With a detail open, the page gives way to the detail view inside its
/// border; with an attach view open, the view fills the screen.
pub fn draw_at(frame: &mut ratatui::Frame<'_>, model: &TopModel) {
    if let Some(attach) = &model.attach {
        crate::cli::tail::render_tail(frame, &attach.view.tail);
        return;
    }
    let area = frame.area();
    let body_h = area.height.saturating_sub(1);
    if let Some(detail) = &model.detail {
        draw_detail(frame, model, detail, body_h);
        render_footer(frame, model);
        return;
    }
    for (y, row) in model
        .page_rows()
        .into_iter()
        .take(body_h as usize)
        .enumerate()
    {
        let selected = row.target.is_some() && row.target == model.selected;
        let line = if selected {
            row.line
                .patch_style(Style::default().add_modifier(Modifier::REVERSED))
        } else {
            row.line
        };
        let rect = ratatui::layout::Rect::new(area.x, area.y + y as u16, area.width, 1);
        Paragraph::new(line).render(rect, frame.buffer_mut());
    }
    render_footer(frame, model);
}

/// The detail view: one bordered panel titled `Run <id>` over the detail
/// text's clamped window, from the stored size down to the footer row.
fn draw_detail(frame: &mut ratatui::Frame<'_>, model: &TopModel, detail: &OpenDetail, body_h: u16) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(Line::styled(
            format!(" Run {} ", detail.id),
            Style::default().add_modifier(Modifier::BOLD),
        ));
    let rect = ratatui::layout::Rect::new(0, 0, frame.area().width, body_h);
    let inner = block.inner(rect);
    block.render(rect, frame.buffer_mut());
    let inner_h = inner.height as usize;
    let total = detail.text.lines().count();
    let start = model.detail_top.min(total.saturating_sub(inner_h));
    let lines: Vec<Line<'_>> = detail
        .text
        .lines()
        .skip(start)
        .take(inner_h)
        .map(Line::raw)
        .collect();
    Paragraph::new(lines).render(inner, frame.buffer_mut());
}

/// The footer line: the key hints, then the attach note and the filter text.
/// When a shell is selected it reads `enter attach` instead of `enter open`.
/// An overflow drops hints from the left, never `q quit` — how the user
/// leaves.
fn render_footer(frame: &mut ratatui::Frame<'_>, model: &TopModel) {
    let area = frame.area();
    let open_hint = if matches!(model.selected, Some(Target::Shell(_))) {
        "enter attach"
    } else {
        "enter open"
    };
    let mut footer =
        format!("q quit \u{b7} \u{2191}\u{2193} select \u{b7} {open_hint} \u{b7} / filter");
    if let Some(note) = &model.attach_note {
        footer.push_str(&format!(" \u{b7} {note}"));
    }
    if !model.filter.is_empty() {
        footer.push_str(&format!(" \u{b7} filter: {}", model.filter));
    }
    let width = area.width as usize;
    while footer.chars().count() > width {
        let Some(sep) = footer.char_indices().skip(2).find(|(_, c)| *c == '\u{b7}') else {
            break;
        };
        footer = footer[sep.0 + 2..].to_string();
    }
    let rect = ratatui::layout::Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
    Paragraph::new(Line::raw(footer)).render(rect, frame.buffer_mut());
}
