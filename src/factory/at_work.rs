//! What a role does right now, read from the conversation of its open step.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::ai::types::ToolCall;
use crate::factory::conversation::{FILE, Line};
use crate::factory::tasks::{UPDATE_TASKS, under_way};
use crate::ipc::FactoryAtWork;

#[cfg(test)]
#[path = "at_work_tests.rs"]
mod tests;

/// So much of the conversation's end is read, since `top` asks again and again.
const TAIL: u64 = 1024 * 1024;

const MOST_CHARS: usize = 300;

/// What a call works on, by the names its tools give it.
const SUBJECTS: [&str; 6] = ["command", "path", "file_path", "pattern", "query", "name"];

/// What the role of the step at `dir` does. `None` while it said nothing yet,
/// and for a step that keeps no conversation.
pub fn at_work(dir: &Path) -> Option<FactoryAtWork> {
    let tail = tail(&dir.join(FILE)).ok()?;
    let mut now: Option<FactoryAtWork> = None;
    for text in tail.split_inclusive(|b| *b == b'\n') {
        let Ok(line) = serde_json::from_slice::<Line>(text) else {
            continue;
        };
        let now = now.get_or_insert_default();
        (now.turns, now.cost_usd) = (line.turns, line.cost_usd);
        now.changed_at = line.changed_at.or(now.changed_at);
        for message in &line.messages {
            if let Some(call) = message.tool_calls.iter().flatten().next_back() {
                now.call = Some(call_words(call));
                now.call_at = Some(line.at);
            }
            let mut results = message.tool_results.iter().flatten();
            let list = results.rfind(|r| r.tool_name == UPDATE_TASKS);
            if let Some(list) = list.filter(|l| !l.content.starts_with("Error:")) {
                now.task = under_way(&list.content);
            }
        }
    }
    now
}

/// The last whole lines of the file, and what comes after them.
fn tail(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let from = file.metadata()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// A call in one line: a command as it is, else the tool with what it works on.
pub fn call_words(call: &ToolCall) -> String {
    let arguments: serde_json::Value = serde_json::from_str(&call.arguments).unwrap_or_default();
    let subject = SUBJECTS.iter().find_map(|key| arguments.get(key)?.as_str());
    let subject = subject.unwrap_or_default().trim();
    let mut lines = subject.lines();
    let line = lines.next().unwrap_or_default();
    let mut first: String = line.chars().take(MOST_CHARS).collect();
    if first.len() < line.len() || lines.next().is_some() {
        first.push_str(" …");
    }
    match (call.name.as_str(), first.is_empty()) {
        ("run_terminal_command", false) => first,
        (name, true) => name.to_string(),
        (name, false) => format!("{name} {first}"),
    }
}
