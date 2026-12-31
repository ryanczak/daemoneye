//! `daemoneye factory results`: what the runs' ledgers say of each executor
//! model. It reads the disk and needs no daemon.

use std::collections::BTreeMap;

use super::factory_run::safe;
use crate::factory::facts::{FindingKind, PhaseSize};
use crate::factory::projects::{self, Project};
use crate::factory::results::{Part, PhaseResult, Results, Spent, read_runs, results_of};
use crate::factory::{LedgerRecord, RunId, factory_root};

#[cfg(test)]
#[path = "factory_results_tests.rs"]
mod tests;

/// `daemoneye factory results [PROJECT] [--model TEXT]`.
pub(crate) fn run_results(what: Option<&str>, model: Option<&str>) -> anyhow::Result<()> {
    let root = factory_root();
    let projects = projects::load(&root).map_err(|e| anyhow::anyhow!("{e}"))?;
    let (runs, unread) = read_runs(&root);
    let results = pick(&runs, &projects, what, model)
        .ok_or_else(|| anyhow::anyhow!("no project or run is called {}", what.unwrap_or("?")))?;
    match model {
        Some(model) if results.phases.is_empty() => {
            println!("no phase of a model called {} has results yet", safe(model));
        }
        _ => print!("{}", render_results(&results, &projects)),
    }
    for why in unread {
        eprintln!("left out: {}", safe(&why));
    }
    Ok(())
}

/// The results of the project or run `what`, or of all, whose executor's model
/// has `model` in its name. `None` when nothing is called `what`.
fn pick(
    runs: &[(RunId, Vec<LedgerRecord>)],
    projects: &[Project],
    what: Option<&str>,
    model: Option<&str>,
) -> Option<Results> {
    let project = what.and_then(|word| projects::find(projects, word));
    let mut results = Results::default();
    let mut found = what.is_none() || project.is_some();
    for (id, records) in runs {
        let is_it = match (what, project) {
            (None, _) => true,
            (Some(_), Some(project)) => repo_of(records) == Some(&project.repo),
            (Some(word), None) => id.as_str() == word,
        };
        if is_it {
            found = true;
            let of_run = results_of(records);
            results.phases.extend(of_run.phases);
            results.rejections.extend(of_run.rejections);
        }
    }
    if let Some(model) = model {
        let model = model.to_lowercase();
        let (phases, rejections) = (&mut results.phases, &mut results.rejections);
        phases.retain(|p| p.model.to_lowercase().contains(&model));
        let is_left =
            |run: &str, id: &String| phases.iter().any(|p| p.run == run && p.phase_id == *id);
        rejections.retain(|no| no.phases.iter().any(|id| is_left(&no.run, id)));
    }
    found.then_some(results)
}

fn repo_of(records: &[LedgerRecord]) -> Option<&String> {
    records.iter().find_map(|record| match record {
        LedgerRecord::RunStarted { repo, .. } => Some(repo),
        _ => None,
    })
}

/// The results, a block for each model with its settings, then the phases.
pub(crate) fn render_results(results: &Results, projects: &[Project]) -> String {
    if results.phases.is_empty() {
        return "no phase has results yet\n".to_string();
    }
    let mut by_model: BTreeMap<(&str, Option<&str>), Vec<&PhaseResult>> = BTreeMap::new();
    for phase in &results.phases {
        let of = (phase.model.as_str(), phase.thinking.as_deref());
        by_model.entry(of).or_default().push(phase);
    }
    let mut out = String::new();
    for ((model, thinking), phases) in by_model {
        let model = match model {
            "" => "model not recorded".to_string(),
            model => format!(
                "{}, thinking {}",
                safe(model),
                thinking.unwrap_or("not set")
            ),
        };
        out.push_str(&format!("{model}: {}\n", count(phases.len(), "phase")));
        for (name, text) in block(&phases) {
            out.push_str(&format!("  {name:<9} {text}\n"));
        }
        out.push('\n');
    }
    out.push_str("Phases\n");
    for phase in &results.phases {
        out.push_str(&format!("  {}\n", phase_line(phase, projects)));
    }
    if !results.rejections.is_empty() {
        out.push_str("\nWhat you sent back\n");
    }
    for no in &results.rejections {
        let about = match no.is_milestone {
            true => format!("the milestone with {}", no.phases.join(", ")),
            false if no.phases.is_empty() => "the plan".to_string(),
            false => no.phases.join(", "),
        };
        let note = no.note.as_deref().unwrap_or("no note");
        out.push_str(&format!(
            "  {}  {}: {}\n",
            no.run,
            safe(&about),
            safe(&note.replace('\n', " "))
        ));
    }
    out
}

/// The lines of one model, each for one question.
fn block(phases: &[&PhaseResult]) -> Vec<(&'static str, String)> {
    let mut lines = vec![("quality", quality(phases))];
    let ends = tally(
        phases
            .iter()
            .flat_map(|p| p.ends.iter().map(String::as_str)),
    );
    let gates = tally(
        phases
            .iter()
            .flat_map(|p| p.failed_gates.iter().map(String::as_str)),
    );
    let failures = [("steps ended", ends), ("gates failed", gates)];
    let failures: Vec<String> = failures
        .iter()
        .filter(|(_, tally)| !tally.is_empty())
        .map(|(what, tally)| format!("{what}: {tally}"))
        .collect();
    if !failures.is_empty() {
        lines.push(("failures", failures.join(" · ")));
    }
    let reviewed: Vec<_> = phases.iter().filter_map(|p| p.findings.as_ref()).collect();
    if !reviewed.is_empty() {
        let found = reviewed.iter().copied().flatten();
        let of = |kind: FindingKind| found.clone().filter(|f| f.kind == kind).count();
        let mut kinds: Vec<_> = FindingKind::ALL.map(|k| (k.words(), of(k))).into();
        kinds.retain(|(_, n)| *n > 0);
        kinds.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
        let kinds = match kinds.is_empty() {
            true => "none".to_string(),
            false => kinds.join(", "),
        };
        let of = count(reviewed.len(), "reviewed phase");
        lines.push(("findings", format!("{kinds}, in {of}")));
    }
    let mut spent: BTreeMap<Part, Spent> = BTreeMap::new();
    for (part, of) in phases.iter().flat_map(|p| &p.spent) {
        spent.entry(*part).or_default().add(of);
    }
    lines.extend(time_and_money(&spent, phases.len()));
    lines.extend(size(phases).map(|text| ("size", text)));
    lines
}

fn quality(phases: &[&PhaseResult]) -> String {
    let share = |of: fn(&PhaseResult) -> Option<bool>| {
        let said: Vec<bool> = phases.iter().filter_map(|p| of(p)).collect();
        let yes = said.iter().filter(|yes| **yes).count();
        format!("{yes} of {}", said.len())
    };
    let mut parts = vec![
        format!("gates green the first time {}", share(|p| p.gates_first)),
        format!(
            "approved at the first review {}",
            share(|p| p.approved_first)
        ),
    ];
    let bounced: usize = phases.iter().map(|p| p.bounced).sum();
    if bounced > 0 {
        let doc: usize = phases.iter().map(|p| p.bounced_for_doc).sum();
        let doc = match doc {
            0 => String::new(),
            doc => format!(" ({doc} for a wrong doc)"),
        };
        parts.push(format!("sent back {}{doc}", count(bounced, "time")));
    }
    let over = phases.iter().filter(|p| p.taken_over).count();
    if over > 0 {
        parts.push(format!(
            "taken over by the architect {over} of {}",
            phases.len()
        ));
    }
    parts.join(" · ")
}

fn time_and_money(spent: &BTreeMap<Part, Spent>, phases: usize) -> Vec<(&'static str, String)> {
    let mean = |of: f64| of / phases.max(1) as f64;
    let each = |of: &dyn Fn(&Spent) -> Option<String>| {
        let parts = Part::ALL.iter().filter_map(|part| {
            let text = of(spent.get(part)?)?;
            Some(format!("{} {text}", part.word()))
        });
        parts.collect::<Vec<_>>().join(" · ")
    };
    let secs: f64 = spent.values().map(|s| s.secs).sum();
    let cost: f64 = spent.values().map(|s| s.cost_usd).sum();
    let times = each(&|s| (s.secs >= 1.0).then(|| took(mean(s.secs))));
    let costs = each(&|s| (s.cost_usd > 0.0).then(|| format!("${:.2}", mean(s.cost_usd))));
    let mut lines = vec![("time", format!("{} a phase: {times}", took(mean(secs))))];
    if let Some(executor) = spent.get(&Part::Executor)
        && executor.secs >= 1.0
        && executor.turns > 0
    {
        let used = &executor.used;
        let part = |secs: f64| (100.0 * secs / executor.secs).min(100.0);
        lines.push((
            "executor",
            format!(
                "{:.0} % in the model, {:.0} % in checks, {:.0} % in commands · {:.0} turns, \
                 {:.0} calls, {} tokens in ({:.0} % cached) and {} out a phase",
                part(used.model_secs),
                part(used.check_secs),
                part(used.command_secs),
                mean(executor.turns as f64),
                mean(used.calls as f64),
                tokens(mean(used.tokens_in as f64)),
                100.0 * used.tokens_cached as f64 / used.tokens_in.max(1) as f64,
                tokens(mean(used.tokens_out as f64)),
            ),
        ));
    }
    let costs = match costs.is_empty() {
        true => String::new(),
        false => format!(": {costs}"),
    };
    lines.push(("cost", format!("${:.2} a phase{costs}", mean(cost))));
    lines
}

fn size(phases: &[&PhaseResult]) -> Option<String> {
    let sizes: Vec<&PhaseSize> = phases.iter().filter_map(|p| p.size.as_ref()).collect();
    if sizes.is_empty() {
        return None;
    }
    let mean = |of: fn(&PhaseSize) -> usize| {
        sizes.iter().map(|s| of(s)).sum::<usize>() as f64 / sizes.len() as f64
    };
    let tags = tally(sizes.iter().filter_map(|s| s.tag.as_deref()));
    let tags = match tags.is_empty() {
        true => String::new(),
        false => format!(" · sizes {tags}"),
    };
    Some(format!(
        "{:.0} files, +{:.0} −{:.0} lines a phase, of {}{tags}",
        mean(|s| s.files),
        mean(|s| s.added),
        mean(|s| s.removed),
        count(sizes.len(), "phase"),
    ))
}

fn phase_line(phase: &PhaseResult, projects: &[Project]) -> String {
    let project = projects::of_repo(projects, &phase.repo);
    let project = project.map_or(phase.repo.as_str(), |p| p.name.as_str());
    let end = match (phase.approved, phase.bounced) {
        _ if phase.approved && phase.taken_over => "approved after a takeover".to_string(),
        (true, 0) if phase.approved_first == Some(true) => "approved".to_string(),
        (true, 0) => "approved with help".to_string(),
        (true, n) => format!("approved, sent back {}", count(n, "time")),
        (false, _) => "not approved".to_string(),
    };
    let size = phase.size.as_ref().map_or(String::new(), |s| {
        let tag = s
            .tag
            .as_ref()
            .map_or(String::new(), |t| format!("size {t}, "));
        format!("  {tag}{} files +{} −{}", s.files, s.added, s.removed)
    });
    let total = phase.total();
    safe(&format!(
        "{project}  {}  {}  {end}  {}  ${:.2}{size}",
        phase.run,
        phase.phase_id,
        took(total.secs),
        total.cost_usd
    ))
}

/// `blocked 2, out of turns 1`, the most frequent first.
fn tally<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let mut times: BTreeMap<&str, usize> = BTreeMap::new();
    for word in words {
        *times.entry(word).or_default() += 1;
    }
    let mut times: Vec<_> = times.into_iter().collect();
    times.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let times: Vec<String> = times
        .iter()
        .map(|(w, n)| format!("{} {n}", safe(w)))
        .collect();
    times.join(", ")
}

fn count(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

fn took(secs: f64) -> String {
    let secs = secs.round() as u64;
    match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, _) => format!("{m}m"),
        (h, m, _) => format!("{h}h{m:02}m"),
    }
}

fn tokens(n: f64) -> String {
    match n {
        n if n >= 1e6 => format!("{:.1}M", n / 1e6),
        n if n >= 1e3 => format!("{:.0}k", n / 1e3),
        n => format!("{n:.0}"),
    }
}
