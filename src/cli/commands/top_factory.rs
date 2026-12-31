//! The factory's projects in `top` and `daemoneye status` (M54 10d1), in the
//! groups and words of the one overview (`factory_overview.rs`): a project that
//! needs the person is under `NEEDS YOU`, every other one under `FACTORY`.

use crate::cli::commands::factory_overview::{GROUPS, Group, group, words};
use crate::cli::commands::factory_run::safe;
use crate::cli::status_bar::words::clip_to_width;
use crate::cli::status_glyphs::GlyphSet;
use crate::ipc::{FactoryProject, FactoryView};
use unicode_width::UnicodeWidthStr;

use super::screen::{ScreenItem, Section, Target, Tone, item, lead, one_line, plain, rank};

/// Fewer columns than this say nothing of a question.
const LEAST_DETAIL: usize = 16;

#[cfg(test)]
#[path = "top_factory_tests.rs"]
mod tests;

/// Ask the daemon for its projects: one read-only `Request::FactoryProjects`.
/// Empty when no daemon answers.
pub async fn factory_panel() -> Vec<FactoryProject> {
    match super::ipc_client::request_once(crate::ipc::Request::FactoryProjects).await {
        Ok(crate::ipc::Response::FactoryProjects { projects }) => projects,
        _ => Vec::new(),
    }
}

/// One project's page.
pub async fn project_view(project: &str) -> Result<Box<FactoryView>, String> {
    let project = project.to_string();
    match super::ipc_client::request_once(crate::ipc::Request::FactoryView { project }).await {
        Ok(crate::ipc::Response::FactoryView { view }) => Ok(view),
        Ok(crate::ipc::Response::Error(e)) => Err(e),
        Ok(other) => Err(format!("unexpected reply from daemon ({})", other.kind())),
        Err(_) => Err("the daemon does not answer".to_string()),
    }
}

/// The projects whose run waits for the person's answer.
pub fn factory_needs_you(
    projects: &[FactoryProject],
    g: &GlyphSet,
    now_unix: u64,
    width: u16,
) -> Vec<ScreenItem> {
    let row = |project| {
        project_item(
            project,
            Group::NeedsYou,
            Some(g.alert_warning),
            now_unix,
            width,
        )
    };
    let parked = projects.iter().filter(|p| group(p) == Group::NeedsYou);
    parked.map(row).collect()
}

/// The other projects: those at work, those that wait, then the idle ones.
pub fn factory(projects: &[FactoryProject], now_unix: u64, width: u16) -> Vec<ScreenItem> {
    let mut items = Vec::new();
    for (wanted, _) in GROUPS {
        if wanted == Group::NeedsYou {
            continue;
        }
        let shown = projects.iter().filter(|p| group(p) == wanted);
        items.extend(shown.map(|p| project_item(p, wanted, None, now_unix, width)));
    }
    items
}

fn project_item(
    project: &FactoryProject,
    group: Group,
    glyph: Option<&str>,
    now_unix: u64,
    width: u16,
) -> ScreenItem {
    let words = words(project, group, i64::try_from(now_unix).unwrap_or(i64::MAX));
    let name = lead(&safe(&project.name), width);
    // What it waits on, or what happened: the detail's first line; of a step at
    // work its task, or its last call. Without one, where a repository that is
    // gone was.
    let detail = match group {
        Group::NeedsYou | Group::Waiting => (project.run.as_ref())
            .and_then(|run| run.park_detail.as_deref())
            .and_then(|detail| detail.lines().find(|line| !line.trim().is_empty())),
        Group::Working => (project.run.as_ref())
            .and_then(|run| run.at_work.as_ref())
            .and_then(|at| at.task.as_deref().or(at.call.as_deref())),
        Group::Idle => None,
    };
    let detail = detail.or(words.gone.map(|_| project.repo.as_str()));
    let detail = detail.map(|detail| one_line(&safe(detail)));
    let mut shown: Vec<(String, u16)> = [
        (glyph.map(str::to_string), rank::GLYPH),
        (Some(name), rank::NAME),
        (words.gone.map(str::to_string), rank::RUN),
        (words.milestone, rank::SUBJECT),
        (words.phase, rank::OUTCOME),
        (words.state, rank::HISTORY),
        (words.cost, rank::NEXT),
    ]
    .into_iter()
    .filter_map(|(text, rank)| Some((one_line(&text?), rank)))
    .collect();
    if let Some(detail) = detail {
        // Cut to the room that is left, with what goes between two parts.
        let used: usize = shown.iter().map(|(text, _)| text.width() + 3).sum();
        let room = usize::from(width).saturating_sub(used);
        if room >= LEAST_DETAIL {
            let first = detail;
            let cut = match first.width() > room {
                true => clip_to_width(&first, room - 1) + "…",
                false => first,
            };
            shown.push((cut, rank::SUMMARY));
        }
    }
    let slots = shown
        .into_iter()
        .map(|(text, rank)| vec![plain(text, rank)]);
    let (section, tone) = match group {
        Group::NeedsYou => (Section::NeedsYou, Tone::Warn),
        Group::Working | Group::Waiting => (Section::Factory, Tone::Plain),
        Group::Idle => (Section::Factory, Tone::Dim),
    };
    let target = Some(Target::Factory(project.name.clone()));
    item(section, slots.collect(), width, target, tone)
}
