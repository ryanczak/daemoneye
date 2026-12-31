//! `daemoneye factory log`: what the role of a step said and was told. It reads
//! the disk and needs no daemon, and goes on for as long as the step does.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::factory_run::safe;
use crate::ai::Message;
use crate::factory::at_work::call_words;
use crate::factory::{
    LedgerRecord, RunId, conversation, factory_root, ledger_path, projects, read_ledger,
    results::read_runs, run_dir, state, step_dir,
};

#[cfg(test)]
#[path = "factory_log_tests.rs"]
mod tests;

const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// Of a longer text, so many lines at its start and at its end are shown: a
/// command says at its end what failed.
const HEAD: usize = 4;
const TAIL: usize = 8;

/// `daemoneye factory log PROJECT [STEP] [--full]`.
pub(crate) async fn run_log(word: &str, step: Option<&str>, full: bool) -> anyhow::Result<()> {
    let root = factory_root();
    let run = run_of(&root, word).map_err(anyhow::Error::msg)?;
    let mut log = Log::open(&root, &run, step, full).map_err(anyhow::Error::msg)?;
    let written = async {
        let mut out = io::stdout();
        writeln!(out, "{}", log.title())?;
        loop {
            // Asked first, so that what came before the end is shown.
            let ended = log.ended();
            write!(out, "{}", log.more()?)?;
            if let Some(end) = ended {
                return writeln!(out, "\n── {end} ──");
            }
            out.flush()?;
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    };
    match written.await {
        // `| head` has what it wanted.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        done => Ok(done?),
    }
}

/// A run by its id, or a project's unfinished run, else its newest.
fn run_of(root: &Path, word: &str) -> Result<RunId, String> {
    if let Ok(id) = RunId::parse(word)
        && ledger_path(root, &id).is_file()
    {
        return Ok(id);
    }
    let projects = projects::load(root)?;
    let project = projects::find(&projects, word)
        .ok_or_else(|| format!("no project or run is called {word}"))?;
    let (runs, _) = read_runs(root);
    let states = runs
        .into_iter()
        .rev()
        .filter_map(|(id, records)| Some((id, state::fold(&records).ok()?)));
    let own = |s: &state::RunState| s.facts.as_ref().is_some_and(|f| f.repo == project.repo);
    let mut own: Vec<_> = states.filter(|(_, s)| own(s)).collect();
    let at = own.iter().position(|(_, s)| !s.finished).unwrap_or(0);
    match own.is_empty() {
        true => Err(format!("the project {} has no run yet", project.name)),
        false => Ok(own.swap_remove(at).0),
    }
}

/// The conversation of one step, shown as it grows.
struct Log {
    ledger: PathBuf,
    run_dir: PathBuf,
    run: String,
    step: String,
    full: bool,
    /// How many messages are shown, and the replies among them.
    shown: usize,
    turns: usize,
    /// The conversation file as it was read last.
    seen: Option<(u64, std::time::SystemTime)>,
}

impl Log {
    /// The conversation of `step`, or of the newest step that has one.
    fn open(root: &Path, run: &RunId, step: Option<&str>, full: bool) -> Result<Log, String> {
        let ledger = ledger_path(root, run);
        let run_dir = run_dir(root, run);
        let records = read_ledger(&ledger)?;
        let mut steps = Vec::new();
        for record in &records {
            if let LedgerRecord::StepIntent { step, .. } = record
                && !steps.contains(step)
                && has_conversation(&run_dir, step)
            {
                steps.push(step.clone());
            }
        }
        let step = match step {
            Some(word) => steps.iter().find(|step| *step == word).ok_or_else(|| {
                let word = safe(word);
                match steps.is_empty() {
                    true => no_conversation(run),
                    false => format!(
                        "no conversation of a step {word} is kept; there are {}",
                        steps.join(", ")
                    ),
                }
            }),
            None => steps.last().ok_or_else(|| no_conversation(run)),
        }?;
        Ok(Log {
            ledger,
            run: run.as_str().to_string(),
            step: step.clone(),
            run_dir,
            full,
            shown: 0,
            turns: 0,
            seen: None,
        })
    }

    fn title(&self) -> String {
        format!("run {}, step {}", self.run, self.step)
    }

    /// How the step ended, or `None` while it goes on.
    fn ended(&self) -> Option<String> {
        let records = match read_ledger(&self.ledger) {
            Ok(records) => records,
            Err(e) => return Some(safe(&e)),
        };
        let open = match state::fold(&records) {
            Ok(state) => state.open_step,
            Err(e) => return Some(safe(&e)),
        };
        if open.is_some_and(|open| open.step == self.step) {
            return None;
        }
        let ended = records.iter().rev().find_map(|record| match record {
            LedgerRecord::StepOutcome {
                step,
                facts: Some(facts),
                ..
            } if *step == self.step => facts.ended.clone(),
            _ => None,
        });
        let ended = ended.map(|end| format!(": {}", safe(&end)));
        Some(format!("the step ended{}", ended.unwrap_or_default()))
    }

    /// What was said since the last time.
    fn more(&mut self) -> io::Result<String> {
        let dir = self.run_dir.join("steps").join(&self.step);
        let now = std::fs::metadata(dir.join(conversation::FILE))
            .and_then(|file| Ok((file.len(), file.modified()?)))
            .ok();
        if now.is_some() && now == self.seen {
            return Ok(String::new());
        }
        self.seen = now;
        let (messages, is_whole) = match conversation::so_far(&dir)? {
            Some(so_far) => (so_far.messages, true),
            // An older step only has its transcript.
            None => match step_dir::transcript_of(&self.run_dir, &self.step)? {
                Some(transcript) => (transcript.messages, false),
                None => return Ok(String::new()),
            },
        };
        let mut out = String::new();
        if messages.len() < self.shown {
            if !is_whole {
                return Ok(out);
            }
            (self.shown, self.turns) = (0, 0);
            out.push_str("\n── the step begins again ──\n");
        }
        for message in &messages[self.shown..] {
            self.show(message, &mut out);
        }
        self.shown = messages.len();
        Ok(out)
    }

    fn show(&mut self, message: &Message, out: &mut String) {
        if message.role == "assistant" {
            self.turns += 1;
            out.push_str(&format!("\n── turn {} ──\n", self.turns));
        } else if message.tool_results.is_none() {
            out.push_str("\n── told ──\n");
        }
        if !message.content.trim().is_empty() {
            let is_reply = message.role == "assistant";
            let text = safe(message.content.trim());
            self.lines(&text, "", is_reply, out);
        }
        for call in message.tool_calls.iter().flatten() {
            out.push_str(&format!("→ {}\n", safe(&call_words(call))));
            if self.full {
                let arguments = serde_json::from_str::<serde_json::Value>(&call.arguments);
                let all = arguments.and_then(|a| serde_json::to_string_pretty(&a));
                let all = all.unwrap_or_else(|_| call.arguments.clone());
                self.lines(&safe(&all), "  ", true, out);
            }
        }
        for result in message.tool_results.iter().flatten() {
            out.push_str(&format!("← {}\n", safe(&result.tool_name)));
            self.lines(&safe(result.content.trim_end()), "  | ", false, out);
        }
    }

    fn lines(&self, text: &str, lead: &str, whole: bool, out: &mut String) {
        let lines: Vec<&str> = text.lines().collect();
        let cut = match whole || self.full {
            true => 0,
            false => lines.len().saturating_sub(HEAD + TAIL),
        };
        for (i, line) in lines.iter().enumerate() {
            // One line is no gain over its note.
            if cut > 1 && (HEAD..HEAD + cut).contains(&i) {
                if i == HEAD {
                    out.push_str(&format!("{lead}… {cut} more lines, with --full\n"));
                }
                continue;
            }
            out.push_str(format!("{lead}{line}").trim_end());
            out.push('\n');
        }
    }
}

fn has_conversation(run_dir: &Path, step: &str) -> bool {
    let dir = run_dir.join("steps").join(step);
    [conversation::FILE, step_dir::TRANSCRIPT]
        .iter()
        .any(|file| dir.join(file).is_file())
}

fn no_conversation(run: &RunId) -> String {
    format!(
        "no conversation of the run {} is kept: no model has said anything yet, or it finished \
         more than 30 days ago",
        run.as_str()
    )
}
