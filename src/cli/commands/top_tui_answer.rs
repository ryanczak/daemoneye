//! Answering a factory run from its project's page in `top` (M54 10d3): the
//! keys, and the box that says what the answer does and takes a note. The
//! answer names the park the page showed, so it never reaches a later one.

use super::*;
use crate::ipc::Request;

/// The most characters of a note; the daemon refuses a longer one.
const NOTE_CAP: usize = 2000;

/// An answer that is being given.
pub(crate) struct Answering {
    /// The word the daemon takes: `approve`, `reject` or `stop`.
    pub word: &'static str,
    /// What it does, as the page said.
    pub effect: String,
    pub note: String,
    run: String,
    park: String,
}

impl Answering {
    pub(crate) fn request(self) -> Request {
        Request::FactoryAnswer {
            run: self.run,
            park: Some(self.park),
            answer: self.word.to_string(),
            note: Some(self.note).filter(|note| !note.trim().is_empty()),
        }
    }

    fn type_in(&mut self, text: &str) {
        let room = NOTE_CAP.saturating_sub(self.note.chars().count());
        let typed = text.chars().map(|c| if c.is_control() { ' ' } else { c });
        self.note.extend(typed.take(room));
    }
}

impl TopModel {
    /// Whether the open page takes an answer.
    pub(crate) fn takes_answer(&self) -> bool {
        self.answer_to("approve").is_some()
    }

    /// The answer `word` to what the open page asks.
    fn answer_to(&self, word: &'static str) -> Option<Answering> {
        let Some(OpenDetail::Project {
            view: Some(Ok(view)),
            ..
        }) = &self.detail
        else {
            return None;
        };
        let (ask, run) = (view.ask.as_ref()?, view.project.run.as_ref()?);
        let effect = match word {
            "approve" => &ask.approve,
            "reject" => &ask.reject,
            _ => &ask.stop,
        };
        Some(Answering {
            word,
            effect: crate::cli::commands::factory_run::safe(effect),
            note: String::new(),
            run: run.run.clone(),
            park: run.park.clone()?,
        })
    }

    /// Handles a key in the box, or one that opens it. False when the key is
    /// not for an answer.
    pub(super) fn answer_key(&mut self, key: KeyEvent) -> bool {
        let plain = key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT;
        let Some(answering) = &mut self.answering else {
            let word = match key.code {
                KeyCode::Char('a') if plain => "approve",
                KeyCode::Char('r') if plain => "reject",
                KeyCode::Char('s') if plain => "stop",
                _ => return false,
            };
            self.answering = self.answer_to(word);
            return self.answering.is_some();
        };
        match key.code {
            KeyCode::Enter => self.to_send = self.answering.take().map(Answering::request),
            KeyCode::Esc => self.answering = None,
            KeyCode::Backspace => {
                answering.note.pop();
            }
            KeyCode::Char(c) if plain => answering.type_in(c.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        true
    }

    /// Text that was pasted is typed where text is typed, and is never keys: a
    /// line break in it must not send an answer.
    pub fn handle_paste(&mut self, text: &str) {
        if let Some(answering) = &mut self.answering {
            answering.type_in(text);
        } else if self.editing {
            self.filter.extend(text.chars().filter(|c| !c.is_control()));
            self.restore_selection();
        }
    }
}

/// The box over the end of the page: what the answer does, then its note.
pub(super) fn draw_answering(
    frame: &mut ratatui::Frame<'_>,
    answering: &Answering,
    body: ratatui::layout::Rect,
) {
    let room = usize::from(body.width.saturating_sub(2)).max(1);
    let mut rows = crate::cli::viewer::wrap_words(&answering.effect, room);
    let height = u16::try_from(rows.len()).unwrap_or(u16::MAX);
    let height = height.saturating_add(3).min(body.height);
    let lead = "note (optional): ";
    let space = room.saturating_sub(lead.len() + 1);
    rows.push(format!(
        "{lead}{}\u{2588}",
        last_columns(&answering.note, space)
    ));
    // The note stays on a low screen.
    let shown = usize::from(height.saturating_sub(2));
    let rows = rows.split_off(rows.len().saturating_sub(shown));
    let rect = ratatui::layout::Rect::new(body.x, body.bottom() - height, body.width, height);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(Line::styled(
            format!(" {}? ", answering.word),
            Style::default().add_modifier(Modifier::BOLD),
        ));
    ratatui::widgets::Clear.render(rect, frame.buffer_mut());
    let lines: Vec<Line<'_>> = rows.into_iter().map(Line::raw).collect();
    Paragraph::new(lines)
        .block(block)
        .render(rect, frame.buffer_mut());
}

/// The end of `text` that fits `width` columns.
fn last_columns(text: &str, width: usize) -> &str {
    let mut used = 0;
    let mut from = text.len();
    for (at, c) in text.char_indices().rev() {
        used += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used > width {
            break;
        }
        from = at;
    }
    &text[from..]
}
