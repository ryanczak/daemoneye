//! The pieces `daemoneye factory` and `/factory` share (M54 06c): the run
//! renderer, the repo resolver and the answer-word check. Pure, so both the
//! CLI and the chat render one factory run the same way.

use std::path::{Path, PathBuf};

use crate::ipc::{FactoryKeyProbe, FactoryRunSummary};

/// Where the text is shown, and so which commands it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Front {
    Cli,
    Chat,
    /// The project's page in `daemoneye top`, which takes the answer itself.
    Top,
}

/// How a person answers the open park of `name`.
pub(crate) fn answer_hint(front: Front, name: &str) -> String {
    match front {
        Front::Cli => {
            format!("daemoneye factory answer {name} approve|reject|stop [--note <text>]")
        }
        Front::Top => "a approve · r reject · s stop".to_string(),
        Front::Chat => format!("/factory answer {name} approve|reject|stop [note]"),
    }
}

/// What a person is told of a run that has started, or waits to.
pub(crate) fn started_text(run: &str, queued: bool, note: Option<String>) -> String {
    let run = safe(run);
    let mut out = match queued {
        true => format!("queued {run} (waits for a free slot)"),
        false => format!("started {run}"),
    };
    if let Some(note) = note {
        out.push_str(&format!("\n{}", safe(&note)));
    }
    out
}

/// How many lines of a park's detail follow its first.
const MORE_DETAIL_LINES: usize = 4;

/// The runs, one block per run, in the order given (the daemon sends newest
/// first). Every piece of outside text goes through `mask_sensitive` then
/// `escape_controls`.
pub(crate) fn render_runs(runs: &[FactoryRunSummary], front: Front) -> String {
    if runs.is_empty() {
        return "no factory runs\n".to_string();
    }
    let mut out = String::new();
    for r in runs {
        if !r.project.is_empty() {
            out.push_str(&format!("{}  ", safe(&r.project)));
        }
        out.push_str(&format!(
            "{}  {}  {}  phase {}",
            r.run,
            r.state_word,
            safe(&r.milestone),
            r.phase
        ));
        if let Some(phase_id) = &r.phase_id {
            out.push_str(&format!(" ({})", safe(phase_id)));
        }
        out.push_str(&format!(
            "  ${:.2}  assists {}\n",
            r.total_cost_usd, r.assists
        ));
        out.push_str(&format!(
            "  repo {}  branch {}\n",
            safe(&r.repo),
            safe(&r.branch)
        ));
        if let (Some(park), Some(gate)) = (&r.park, &r.park_gate) {
            let detail = r.park_detail.as_deref().unwrap_or("");
            out.push_str(&format!(
                "  park {park} ({gate}): {}\n",
                safe(detail.lines().next().unwrap_or_default())
            ));
            for line in detail.lines().skip(1).take(MORE_DETAIL_LINES) {
                out.push_str(&format!("    {}\n", safe(line)));
            }
            let name = match r.project.as_str() {
                "" => r.run.clone(),
                project => safe(project),
            };
            out.push_str(&format!("  answer: {}\n", answer_hint(front, &name)));
        }
    }
    out
}

/// One line for each role: whether its model answered, and if not, why.
pub(crate) fn render_keys(probes: &[FactoryKeyProbe]) -> String {
    let line = |p: &FactoryKeyProbe| {
        let model = match p.model.as_str() {
            "" => "no model".to_string(),
            model => safe(model),
        };
        match &p.error {
            None => format!("ok    {:<9}  {model}\n", p.role),
            Some(e) => format!("FAIL  {:<9}  {model}: {}\n", p.role, safe(e)),
        }
    };
    probes.iter().map(line).collect()
}

/// Outside text a model may have written: masked, then escape-stripped.
pub(crate) fn safe(text: &str) -> String {
    crate::util::escape_controls(&crate::ai::mask_sensitive(text))
}

/// The repository a person named, as the daemon takes it: a project's name as
/// it is, else the path. `./name` is always the path.
pub(crate) fn project_or_repo(arg: &str) -> Result<String, String> {
    let root = crate::factory::factory_root();
    let projects = crate::factory::projects::load(&root)?;
    if crate::factory::projects::find(&projects, arg).is_some() {
        return Ok(arg.to_string());
    }
    let cwd = std::env::current_dir().map_err(|e| format!("the current directory: {e}"))?;
    let path =
        resolve_repo(&cwd, arg).map_err(|e| format!("no project is called {arg}, and {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// `repo` resolved against `cwd` and canonicalised; a missing path is
/// refused with a message naming it.
pub(crate) fn resolve_repo(cwd: &Path, arg: &str) -> Result<PathBuf, String> {
    let path = Path::new(arg);
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    joined.canonicalize().map_err(|e| {
        format!(
            "repo {} does not exist ({e}); give the path to the repository",
            joined.display()
        )
    })
}

/// `approve`, `reject` or `stop`, in any case; anything else is refused
/// naming the three.
pub(crate) fn answer_word(word: &str) -> Result<&'static str, String> {
    match word.to_ascii_lowercase().as_str() {
        "approve" => Ok("approve"),
        "reject" => Ok("reject"),
        "stop" => Ok("stop"),
        _ => Err(format!(
            "answer {word:?} is not one of approve, reject, stop"
        )),
    }
}

#[cfg(test)]
#[path = "factory_run_tests.rs"]
mod tests;
