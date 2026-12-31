//! The one overview of the factory's projects (M54 10a), the same in
//! `daemoneye factory status`, `/factory` and `top` (`top_factory.rs`, 10d1).
//! Pure: the daemon's answer in, text out.

use super::factory_run::{Front, answer_hint, safe};
use crate::ipc::{FactoryProject, FactoryRunSummary};
use crate::shell::status::format_age;

#[cfg(test)]
#[path = "factory_overview_tests.rs"]
mod tests;

/// What a project needs, in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    NeedsYou,
    Working,
    Waiting,
    Idle,
}

pub(crate) const GROUPS: [(Group, &str); 4] = [
    (Group::NeedsYou, "NEEDS YOU"),
    (Group::Working, "WORKING"),
    (Group::Waiting, "WAITING"),
    (Group::Idle, "IDLE"),
];

pub(crate) fn group(project: &FactoryProject) -> Group {
    let Some(run) = &project.run else {
        return Group::Idle;
    };
    match run.state_word.as_str() {
        "running" if run.waits_for.is_some() => Group::Waiting,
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
            out.push_str(&format!("  {}\n", line(project, wanted, now)));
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

/// The project on one line, its name first.
pub(crate) fn line(project: &FactoryProject, group: Group, now: i64) -> String {
    let name = safe(&project.name);
    format!("{name}  {}", standing(project, group, now))
}

/// What follows a project's name.
fn standing(project: &FactoryProject, group: Group, now: i64) -> String {
    let words = words(project, group, now);
    let gone = (words.gone).map(|gone| format!("{gone}: {}", safe(&project.repo)));
    let all = [
        &gone,
        &words.milestone,
        &words.phase,
        &words.state,
        &words.cost,
    ];
    let said: Vec<&str> = all.into_iter().flatten().map(String::as_str).collect();
    said.join("  ")
}

/// How a project stands, each part masked and escaped.
pub(crate) struct Words {
    /// Said when the repository is not there.
    pub gone: Option<&'static str>,
    pub milestone: Option<String>,
    pub phase: Option<String>,
    /// The step or the gate with its time, or what is waited for.
    pub state: Option<String>,
    pub cost: Option<String>,
}

pub(crate) fn words(project: &FactoryProject, group: Group, now: i64) -> Words {
    let gone = (!project.present).then_some("the repository is gone");
    let Some(run) = &project.run else {
        return Words {
            gone,
            milestone: None,
            phase: None,
            state: Some("no run yet".to_string()),
            cost: None,
        };
    };
    let now_costs = run.at_work.as_ref().map_or(0.0, |at| at.cost_usd);
    let cost = Some(format!("${:.2}", run.total_cost_usd + now_costs));
    if group == Group::Idle {
        return Words {
            gone,
            milestone: Some(milestone(run)),
            phase: None,
            state: Some(format!("last run {}", run.state_word)),
            cost,
        };
    }
    let since = run.since.map(|at| age(now - at));
    let gate = run.park_gate.as_deref().unwrap_or("park").replace('_', " ");
    let state = match group {
        Group::NeedsYou | Group::Idle => format!("{gate} {}", since.unwrap_or_default()),
        Group::Working => match (&run.step, since) {
            (Some(step), Some(since)) => match &run.at_work {
                Some(at) if at.turns > 0 => format!("{step} {since}, turn {}", at.turns),
                _ => format!("{step} {since}"),
            },
            _ => "between steps".to_string(),
        },
        Group::Waiting => match (&run.waits_for, run.retry_at) {
            (Some(what), _) => {
                let step = run.step.as_deref().unwrap_or("a step");
                format!("{step} waits for {}", safe(what))
            }
            (None, Some(at)) if at > now => format!("{gate}, tries again in {}", age(at - now)),
            (None, Some(_)) => format!("{gate}, tries again now"),
            (None, None) => "waits for a free slot".to_string(),
        },
    };
    let phase = match &run.phase_id {
        Some(id) => format!("phase {} ({})", run.phase, safe(id)),
        None => format!("phase {}", run.phase),
    };
    Words {
        gone,
        milestone: Some(milestone(run)),
        phase: Some(phase),
        state: Some(state.trim_end().to_string()),
        cost,
    }
}

/// The milestone's directory: the path to it is the same for each.
fn milestone(run: &FactoryRunSummary) -> String {
    let path = run.milestone.trim_end_matches('/');
    safe(path.rsplit('/').next().unwrap_or(path))
}

fn age(secs: i64) -> String {
    format_age(u64::try_from(secs).unwrap_or(0))
}
