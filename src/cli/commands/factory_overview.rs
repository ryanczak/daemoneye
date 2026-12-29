//! The one overview of the factory's projects (M54 10a), the same in
//! `daemoneye factory status` and `/factory`. Pure: the daemon's answer in,
//! text out.

use super::factory_run::{Front, answer_hint, safe};
use crate::ipc::{FactoryProject, FactoryRunSummary};
use crate::shell::status::format_age;

#[cfg(test)]
#[path = "factory_overview_tests.rs"]
mod tests;

/// What a project needs, in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    NeedsYou,
    Working,
    Waiting,
    Idle,
}

const GROUPS: [(Group, &str); 4] = [
    (Group::NeedsYou, "NEEDS YOU"),
    (Group::Working, "WORKING"),
    (Group::Waiting, "WAITING"),
    (Group::Idle, "IDLE"),
];

fn group(project: &FactoryProject) -> Group {
    let Some(run) = &project.run else {
        return Group::Idle;
    };
    match run.state_word.as_str() {
        "running" => Group::Working,
        "parked" if run.retry_at.is_none() => Group::NeedsYou,
        "parked" | "queued" => Group::Waiting,
        _ => Group::Idle,
    }
}

/// Every project under what it needs. A heading without a project is left out.
pub(crate) fn render_overview(projects: &[FactoryProject], now: i64, front: Front) -> String {
    if projects.is_empty() {
        return "no factory projects — `daemoneye factory new <directory>` makes one, \
                `daemoneye factory add <repository>` takes an existing repository\n"
            .to_string();
    }
    let mut out = String::new();
    for (wanted, heading) in GROUPS {
        let shown: Vec<_> = projects.iter().filter(|p| group(p) == wanted).collect();
        if shown.is_empty() {
            continue;
        }
        out.push_str(&format!("{heading}\n"));
        for project in shown {
            out.push_str(&format!(
                "  {}  {}\n",
                safe(&project.name),
                line(project, wanted, now)
            ));
            let Some(run) = &project.run else { continue };
            if matches!(wanted, Group::NeedsYou | Group::Waiting)
                && let Some(detail) = &run.park_detail
            {
                let first = detail.lines().next().unwrap_or_default();
                out.push_str(&format!("    {}\n", safe(first)));
            }
            if wanted == Group::NeedsYou {
                let hint = answer_hint(front, &safe(&project.name));
                out.push_str(&format!("    answer: {hint}\n"));
            }
        }
    }
    out
}

/// What follows a project's name.
fn line(project: &FactoryProject, group: Group, now: i64) -> String {
    let gone = match project.present {
        true => String::new(),
        false => format!("the repository is gone: {}  ", safe(&project.repo)),
    };
    let Some(run) = &project.run else {
        return format!("{gone}no run yet");
    };
    let cost = format!("${:.2}", run.total_cost_usd);
    let place = place(run);
    let since = run.since.map(|at| age(now - at));
    let gate = run.park_gate.as_deref().unwrap_or("park").replace('_', " ");
    let state = match group {
        Group::NeedsYou => format!("{gate} {}", since.unwrap_or_default()),
        Group::Working => match (&run.step, since) {
            (Some(step), Some(since)) => format!("{step} {since}"),
            _ => "between steps".to_string(),
        },
        Group::Waiting => match run.retry_at {
            Some(at) if at > now => format!("{gate}, tries again in {}", age(at - now)),
            Some(_) => format!("{gate}, tries again now"),
            None => "waits for a free slot".to_string(),
        },
        Group::Idle => {
            let milestone = milestone(run);
            return format!("{gone}last run: {milestone}, {}, {cost}", run.state_word);
        }
    };
    format!("{gone}{place}  {}  {cost}", state.trim_end())
}

fn place(run: &FactoryRunSummary) -> String {
    let phase = match &run.phase_id {
        Some(id) => format!("phase {} ({})", run.phase, safe(id)),
        None => format!("phase {}", run.phase),
    };
    format!("{}  {phase}", milestone(run))
}

/// The milestone's directory: the path to it is the same for each.
fn milestone(run: &FactoryRunSummary) -> String {
    let path = run.milestone.trim_end_matches('/');
    safe(path.rsplit('/').next().unwrap_or(path))
}

fn age(secs: i64) -> String {
    format_age(u64::try_from(secs).unwrap_or(0))
}
