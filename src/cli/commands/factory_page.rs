//! One factory project's page (M54 10d2), the same in `top` and
//! `daemoneye factory show`. Pure: the daemon's answer in, text out.

use chrono::{DateTime, TimeZone};

use super::factory_overview::{group, line};
use super::factory_run::{Front, answer_hint, safe};
use crate::cli::render::wrap_display;
use crate::cli::viewer::wrap_words;
use crate::ipc::FactoryView;
use crate::shell::status::format_age;

#[cfg(test)]
#[path = "factory_page_tests.rs"]
mod tests;

/// Less room than this is not worth a break.
const NARROWEST: usize = 16;

/// Between the parts of a line: breaking it to a width drops double spaces.
const BETWEEN: &str = " · ";

/// The page as text. With a `width`, prose is broken to it between words. A
/// longer line that a program wrote goes on in a marked row, so that none of it
/// is out of sight.
pub(crate) fn render_page<Tz: TimeZone>(
    view: &FactoryView,
    now: i64,
    zone: &Tz,
    front: Front,
    width: Option<usize>,
) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let project = &view.project;
    let mut page = Page {
        out: String::new(),
        width,
    };
    let first = line(project, group(project), now);
    page.put("", &first.replace("  ", BETWEEN));
    page.put("  repository  ", &safe(&project.repo));
    let Some(run) = &project.run else {
        return page.out;
    };
    page.put("  run         ", &safe(&run.run));
    page.put("  branch      ", &safe(&run.branch));
    if let Some(worktree) = &view.worktree {
        page.put("  worktree    ", &safe(worktree));
    }
    page.put("  milestone   ", &safe(&run.milestone));
    if let Some(goal) = &view.goal {
        page.put("  goal        ", &safe(goal));
    }

    // Not by the run's park: a run that is still driven takes no answer to it.
    if let Some(ask) = &view.ask {
        page.heading("IT ASKS");
        let detail = safe(run.park_detail.as_deref().unwrap_or_default());
        for text in detail.lines() {
            page.quote(text);
        }
        page.out.push('\n');
        page.put("  approve  ", &safe(&ask.approve));
        page.put("  reject   ", &safe(&ask.reject));
        page.put("  stop     ", &safe(&ask.stop));
        page.put("  ", &answer_hint(front, &safe(&project.name)));
    }
    if let Some(at) = &run.at_work
        && view.ask.is_none()
    {
        page.heading("AT WORK");
        let ago = |then: i64| format!("{} ago", format_age(u64::try_from(now - then).unwrap_or(0)));
        let step = run.step.as_deref().unwrap_or("a step");
        let turn = format!("turn {}", at.turns);
        page.put(
            "  step     ",
            &[safe(step), turn, format!("${:.2}", at.cost_usd)].join(BETWEEN),
        );
        if let Some(task) = &at.task {
            page.put("  task     ", &safe(task));
        }
        if let Some(call) = &at.call {
            let when = at.call_at.map(ago).unwrap_or_default();
            page.put("  call     ", &[safe(call), when].join(BETWEEN));
        }
        if let Some(changed) = at.changed_at {
            page.put("  changed  ", &format!("the code, {}", ago(changed)));
        }
        let name = safe(&project.name);
        page.put("  follow   ", &format!("daemoneye factory log {name}"));
    }
    if !view.phases.is_empty() {
        page.heading("PHASES");
    }
    for phase in &view.phases {
        let (name, doc) = (safe(&phase.name), safe(&phase.doc));
        let cost = format!("${:.2}", phase.cost_usd);
        let said = [safe(&phase.outcome), cost, doc].join(BETWEEN);
        page.put(&format!("  {name}  "), &said);
    }
    for piece in view.ask.iter().flat_map(|ask| &ask.evidence) {
        page.heading(&safe(&piece.title).to_uppercase());
        for text in safe(&piece.text.replace('\t', "    ")).lines() {
            page.code(text);
        }
    }
    if !view.history.is_empty() {
        page.heading("HISTORY");
    }
    for step in &view.history {
        let at = DateTime::from_timestamp(step.at, 0).map_or_else(String::new, |at| {
            at.with_timezone(zone).format("%m-%d %H:%M").to_string()
        });
        let mut said = vec![safe(&step.what)];
        said.push(safe(step.end.as_deref().unwrap_or("at work")).replace('\n', " "));
        if let Some(took) = step.took_secs {
            said.push(format_age(u64::try_from(took).unwrap_or(0)));
            said.push(format!("${:.2}", step.cost_usd));
        }
        page.put(&format!("  {at}  "), &said.join(BETWEEN));
    }
    if !view.others.is_empty() {
        page.heading("OTHER RUNS");
    }
    for other in &view.others {
        let cost = format!("${:.2}", other.total_cost_usd);
        let said = [safe(&other.state_word), safe(&other.milestone), cost].join(BETWEEN);
        page.put(&format!("  {}  ", safe(&other.run)), &said);
    }
    page.out
}

struct Page {
    out: String,
    width: Option<usize>,
}

impl Page {
    fn heading(&mut self, text: &str) {
        self.out.push_str(&format!("\n{text}\n"));
    }

    /// What a model may have written, marked on every row, so that it cannot
    /// pass for the page's own words.
    fn quote(&mut self, text: &str) {
        for row in self.broken(text, 4) {
            self.out.push_str(format!("  | {row}").trim_end());
            self.out.push('\n');
        }
    }

    /// A line that a program wrote.
    fn code(&mut self, text: &str) {
        let room = self.width.map(|width| width.saturating_sub(4));
        let rows = match room.filter(|room| *room >= NARROWEST) {
            Some(room) => wrap_display(text, room),
            None => vec![text.to_string()],
        };
        for (i, row) in rows.iter().enumerate() {
            let lead = if i == 0 { "  " } else { "  ↪ " };
            self.out.push_str(&format!("{lead}{row}\n"));
        }
    }

    fn broken(&self, text: &str, indent: usize) -> Vec<String> {
        match self.width.map(|width| width.saturating_sub(indent)) {
            // The second for what the first takes to be narrower than it is.
            Some(room) if room >= NARROWEST => wrap_words(text, room)
                .iter()
                .flat_map(|row| wrap_display(row, room))
                .collect(),
            _ => vec![text.to_string()],
        }
    }

    /// `text` after `lead`, its further lines under its first.
    fn put(&mut self, lead: &str, text: &str) {
        let indent = unicode_width::UnicodeWidthStr::width(lead);
        for (i, row) in self.broken(text, indent).iter().enumerate() {
            match i {
                0 => self.out.push_str(lead),
                _ => self.out.push_str(&" ".repeat(indent)),
            }
            self.out.push_str(row.trim_end());
            self.out.push('\n');
        }
    }
}
