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
    /// The note had more than fits in one.
    pub cut: bool,
    /// The question: its gate and its park.
    pub asked: String,
    run: String,
    park: String,
}

impl Answering {
    /// The answer, as what is said of it names it.
    pub(crate) fn name(request: &Request) -> String {
        match request {
            Request::FactoryAnswer { run, answer, .. } => format!("\"{answer}\" to run {run}"),
            _ => "the answer".to_string(),
        }
    }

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
        self.cut = self.cut || text.chars().count() > room;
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
            cut: false,
            asked: crate::cli::commands::factory_run::safe(&format!(
                "{}, {}",
                run.park_gate.as_deref().unwrap_or("no gate"),
                run.park.as_deref().unwrap_or_default()
            )),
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
                answering.cut = false;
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
    let lead = match answering.cut {
        true => "note (cut at 2000 characters): ",
        false => "note (optional): ",
    };
    let room = usize::from(body.width.saturating_sub(2)).max(1);
    let space = room.saturating_sub(lead.len() + 1);
    let note = format!("{lead}{}\u{2588}", last_columns(&answering.note, space));
    let title = format!(" {}? · {} ", answering.word, answering.asked);
    draw_box(frame, title, &answering.effect, Some(note), body);
}

/// A box at the end of `body`, as high as `text` needs, with `last` under it.
fn draw_box(
    frame: &mut ratatui::Frame<'_>,
    title: String,
    text: &str,
    last: Option<String>,
    body: ratatui::layout::Rect,
) {
    let room = usize::from(body.width.saturating_sub(2)).max(1);
    let mut rows: Vec<String> = crate::cli::viewer::wrap_words(text, room)
        .iter()
        .flat_map(|row| crate::cli::render::wrap_display(row, room))
        .collect();
    rows.extend(last);
    let height = u16::try_from(rows.len()).unwrap_or(u16::MAX);
    let height = height.saturating_add(2).min(body.height);
    // The last row stays on a low screen.
    let shown = usize::from(height.saturating_sub(2));
    let rows = rows.split_off(rows.len().saturating_sub(shown));
    let rect = ratatui::layout::Rect::new(body.x, body.bottom() - height, body.width, height);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(Line::styled(
            title,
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
    let pieces = crate::cli::render::drawn_pieces(text, width);
    for (piece, cells) in pieces.into_iter().rev() {
        used += cells;
        if used > width {
            break;
        }
        from -= piece.len();
    }
    &text[from..]
}

/// What became of an answer that was sent.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Told {
    /// The daemon said that it took the answer.
    pub taken: bool,
    pub words: String,
}

/// How long a person who leaves waits for the answers that are on their way.
pub(super) const LEAVE_WAIT: Duration = Duration::from_secs(5);

/// The answers on their way to the daemon. They go beside the loop.
#[derive(Default)]
pub(super) struct Sending(tokio::task::JoinSet<Told>);

impl Sending {
    /// Sends the answer `what`, for which `reply` asks the daemon.
    pub(super) fn send(
        &mut self,
        what: String,
        reply: impl Future<Output = Result<Response>> + Send + 'static,
    ) {
        self.0.spawn(async move {
            let (taken, words) = match reply.await {
                Ok(Response::FactoryDone { message }) => (true, message),
                Ok(Response::Error(e)) => (false, format!("{what} was refused: {e}")),
                Ok(other) => (
                    false,
                    format!("{what}: unexpected reply from daemon ({})", other.kind()),
                ),
                Err(e) => (
                    false,
                    format!("{what} was not answered, so it may not have been taken: {e}"),
                ),
            };
            let words = escape_controls(&words);
            Told { taken, words }
        });
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The next answer the daemon spoke of. Pending while none is on its way.
    pub(super) async fn next(&mut self) -> Told {
        match self.0.join_next().await {
            Some(told) => told.unwrap_or_else(|e| unknown(&format!("it ended early: {e}"))),
            None => std::future::pending().await,
        }
    }

    /// What was said to every answer still on its way, `wait` long at most.
    pub(super) async fn finish(mut self, wait: Duration) -> Vec<Told> {
        let until = tokio::time::Instant::now() + wait;
        let mut told = Vec::new();
        while !self.is_empty() {
            match tokio::time::timeout_at(until, self.next()).await {
                Ok(next) => told.push(next),
                Err(_) => {
                    let late = || unknown("the daemon did not say in time");
                    told.extend((0..self.0.len()).map(|_| late()));
                    break;
                }
            }
        }
        told
    }
}

fn unknown(why: &str) -> Told {
    Told {
        taken: false,
        words: format!("an answer may not have been taken: {why}"),
    }
}

impl TopModel {
    /// Handles a key while the screen shows what became of an answer. That it
    /// was taken goes with the next key; anything else stays until the person
    /// closes it. True when the key did nothing but that.
    pub(super) fn told_key(&mut self, key: KeyEvent) -> bool {
        if self.told.is_empty() || self.answering.is_some() || self.editing {
            return false;
        }
        let closes = matches!(key.code, KeyCode::Enter | KeyCode::Esc);
        let all_taken = self.told.iter().all(|told| told.taken);
        if closes || all_taken {
            self.told.clear();
        }
        closes
    }
}

/// The box that says what became of the person's answers.
pub(super) fn draw_told(
    frame: &mut ratatui::Frame<'_>,
    told: &[Told],
    body: ratatui::layout::Rect,
) {
    let taken = told.iter().all(|told| told.taken);
    let title = match taken {
        true => " your answer ",
        false => " your answer may not have been taken · esc closes ",
    };
    let words: Vec<&str> = told.iter().map(|told| told.words.as_str()).collect();
    draw_box(frame, title.to_string(), &words.join("\n"), None, body);
}
