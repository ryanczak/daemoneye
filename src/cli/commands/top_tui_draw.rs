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
    draw_view(frame, model);
    // Over whatever view is open. A box that is being filled in comes first.
    if !model.told.is_empty() && model.answering.is_none() && model.attach.is_none() {
        let area = frame.area();
        let height = area.height.saturating_sub(1);
        let body = ratatui::layout::Rect::new(area.x, area.y, area.width, height);
        draw_told(frame, &model.told, body);
    }
}

fn draw_view(frame: &mut ratatui::Frame<'_>, model: &TopModel) {
    if let Some(attach) = &model.attach {
        crate::cli::tail::render_tail(frame, &attach.view.tail);
        return;
    }
    let area = frame.area();
    let body_h = area.height.saturating_sub(1);
    if let Some(detail) = &model.detail {
        draw_detail(frame, model, detail, body_h);
        if let Some(answering) = &model.answering {
            let body = ratatui::layout::Rect::new(area.x, area.y, area.width, body_h);
            draw_answering(frame, answering, body);
        }
        render_footer(frame, model);
        return;
    }
    let rows = model.page_rows();
    let start = if model.section.is_some() {
        let sel = rows
            .iter()
            .position(|r| r.target.is_some() && r.target == model.selected)
            .unwrap_or(0);
        section_scroll(rows.len(), sel, body_h as usize)
    } else {
        0
    };
    for (y, row) in rows
        .into_iter()
        .skip(start)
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
        if selected {
            // The reverse runs across the whole row, past the line's end.
            frame
                .buffer_mut()
                .set_style(rect, Style::default().add_modifier(Modifier::REVERSED));
        }
    }
    render_footer(frame, model);
}

/// The section view's scroll: the index of the page row drawn first, so the
/// selected row (`selected_pos`, an index into the view's rows) stays on
/// screen. Pure.
fn section_scroll(rows: usize, selected_pos: usize, visible: usize) -> usize {
    selected_pos
        .saturating_sub(visible.saturating_sub(1))
        .min(rows.saturating_sub(visible))
}

/// The detail view: one bordered panel titled `Run <id>` over the detail
/// text's clamped window, from the stored size down to the footer row.
fn draw_detail(frame: &mut ratatui::Frame<'_>, model: &TopModel, detail: &OpenDetail, body_h: u16) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(Line::styled(
            detail.title(),
            Style::default().add_modifier(Modifier::BOLD),
        ));
    let rect = ratatui::layout::Rect::new(0, 0, frame.area().width, body_h);
    let inner = block.inner(rect);
    block.render(rect, frame.buffer_mut());
    let inner_h = inner.height as usize;
    let total = detail.text().lines().count();
    let start = model.detail_top.min(total.saturating_sub(inner_h));
    let lines: Vec<Line<'_>> = detail
        .text()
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
    if model.answering.is_some() {
        let rect =
            ratatui::layout::Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
        Paragraph::new(Line::raw("enter send \u{b7} esc cancel")).render(rect, frame.buffer_mut());
        return;
    }
    let open_hint = if matches!(model.selected, Some(Target::Shell(_))) {
        "enter attach"
    } else {
        "enter open"
    };
    let mut hints = vec![
        "\u{2191}\u{2193} select".to_string(),
        open_hint.to_string(),
        "/ filter".to_string(),
    ];
    // A detail only scrolls. From it, as from the section view, Esc goes back.
    if model.detail.is_some() {
        hints = vec!["\u{2191}\u{2193} scroll".to_string()];
        if model.takes_answer() {
            hints.push("a approve \u{b7} r reject \u{b7} s stop".to_string());
        }
    }
    if model.detail.is_some() || model.section.is_some() {
        hints.insert(0, "esc back".to_string());
    }
    if model.sending {
        hints.push("sending your answer".to_string());
    }
    if let Some(note) = &model.attach_note {
        hints.push(note.clone());
    }
    if !model.filter.is_empty() {
        hints.push(format!("filter: {}", model.filter));
    }
    // `q quit` leads and is never dropped; an overflow drops the hints
    // after it from the left, keeping the newest — the note and the filter.
    let width = area.width as usize;
    let footer = loop {
        let line = std::iter::once("q quit".to_string())
            .chain(hints.iter().cloned())
            .collect::<Vec<String>>()
            .join(" \u{b7} ");
        if hints.is_empty() || unicode_width::UnicodeWidthStr::width(line.as_str()) <= width {
            break line;
        }
        hints.remove(0);
    };
    let rect = ratatui::layout::Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
    Paragraph::new(Line::raw(footer)).render(rect, frame.buffer_mut());
}
