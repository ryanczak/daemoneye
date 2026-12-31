//! The conversation of a step at work, written to the step's directory as it
//! grows, so that a step a restart of the daemon cut off goes on where it was.
//! It stays when the step ended, for a person: a long step's `transcript.json`
//! is what its model still had, with old results cut.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::ai::{Message, ToolResult};
use crate::factory::facts::Used;
use crate::factory::session::mask;
use crate::util::UnpoisonExt;

#[cfg(test)]
#[path = "conversation_tests.rs"]
mod tests;

pub const FILE: &str = "conversation.jsonl";

/// What a call is told that the restart cut off.
pub(super) const CUT_OFF: &str = "Error: the daemon was restarted before this call had its \
                                  result. What it did in the repository can be there. Look \
                                  before you do it again.";

/// One addition to the conversation.
#[derive(Serialize, Deserialize)]
pub(super) struct Line {
    /// The step's turns and cost so far.
    pub(super) turns: usize,
    pub(super) cost_usd: f64,
    #[serde(default)]
    used: Used,
    /// When this was added. Unix seconds.
    #[serde(default)]
    pub(super) at: i64,
    /// When the step last changed a file of the product, as far as it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) changed_at: Option<i64>,
    pub(super) messages: Vec<Message>,
    /// Gemini's word on its own calls, by their ids: a message does not keep
    /// it, and Gemini refuses a call without it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    signatures: BTreeMap<String, String>,
}

/// What a step that was cut off had said and was told.
#[derive(Debug, Clone, Default)]
pub struct SoFar {
    pub messages: Vec<Message>,
    pub turns: usize,
    pub cost_usd: f64,
    pub used: Used,
}

/// The step's counts as something is added.
pub struct Counted<'a> {
    pub turns: usize,
    pub cost_usd: f64,
    pub used: &'a Used,
    pub changed_at: Option<i64>,
}

/// The file the conversation goes into.
#[derive(Default)]
pub struct Conversation {
    /// `None` once something could not be written: what follows a gap makes no
    /// sense.
    file: Mutex<Option<std::fs::File>>,
}

impl Conversation {
    /// A new conversation of the step at `dir`, which has no other then.
    pub fn begin(dir: &Path) -> io::Result<Conversation> {
        std::fs::File::create(dir.join(FILE)).map(Self::to)
    }

    /// The conversation at `dir`, to go on with. A line that a crash cut off
    /// goes.
    pub fn go_on(dir: &Path) -> io::Result<Conversation> {
        let path = dir.join(FILE);
        let (_, whole) = read(&path)?;
        let file = std::fs::OpenOptions::new().append(true).open(path)?;
        file.set_len(whole)?;
        Ok(Self::to(file))
    }

    fn to(file: std::fs::File) -> Conversation {
        Conversation {
            file: Mutex::new(Some(file)),
        }
    }

    /// Adds `messages`, masked. The rest is the step's so far.
    pub fn keep(&self, messages: &[Message], so_far: &Counted<'_>) {
        let mut file = self.file.lock().unwrap_or_log();
        let Some(open) = file.as_mut() else {
            return;
        };
        let calls = messages.iter().flat_map(|m| m.tool_calls.iter().flatten());
        let signatures = calls
            .filter_map(|c| Some((c.id.clone(), c.thought_signature.clone()?)))
            .collect();
        let mut messages = messages.to_vec();
        messages.iter_mut().for_each(mask);
        let line = Line {
            turns: so_far.turns,
            cost_usd: so_far.cost_usd,
            used: so_far.used.clone(),
            at: chrono::Utc::now().timestamp(),
            changed_at: so_far.changed_at,
            messages,
            signatures,
        };
        let written = serde_json::to_vec(&line)
            .map_err(io::Error::other)
            .and_then(|mut bytes| {
                bytes.push(b'\n');
                open.write_all(&bytes)
            });
        if let Err(e) = written {
            log::warn!("the step's conversation is not kept any more: {e}");
            *file = None;
        }
    }
}

/// What the step at `dir` said so far. `None` when it said nothing yet.
pub fn so_far(dir: &Path) -> io::Result<Option<SoFar>> {
    let (so_far, _) = read(&dir.join(FILE))?;
    Ok(Some(so_far).filter(|s| !s.messages.is_empty()))
}

/// Adds what the last reply's calls were told, once the step has ended: only
/// then is it known what became of its result. `told` is the last message of
/// its transcript.
pub fn close(dir: &Path, told: Option<&Message>) -> io::Result<()> {
    let so_far = so_far(dir)?.unwrap_or_default();
    let last = so_far.messages.last().and_then(|m| m.tool_calls.as_ref());
    let is_of =
        |r: &ToolResult| last.is_some_and(|calls| calls.iter().any(|c| c.id == r.tool_call_id));
    let results = told.and_then(|m| m.tool_results.as_ref());
    if let (Some(told), Some(true)) = (told, results.map(|r| r.iter().any(is_of))) {
        let counted = Counted {
            turns: so_far.turns,
            cost_usd: so_far.cost_usd,
            used: &so_far.used,
            changed_at: None,
        };
        Conversation::go_on(dir)?.keep(std::slice::from_ref(told), &counted);
    }
    Ok(())
}

/// What the whole lines of the file say, and how many bytes they are.
fn read(path: &PathBuf) -> io::Result<(SoFar, u64)> {
    let mut so_far = SoFar::default();
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((so_far, 0)),
        Err(e) => return Err(e),
    };
    let mut whole = 0;
    for text in bytes.split_inclusive(|b| *b == b'\n') {
        if !text.ends_with(b"\n") {
            break;
        }
        let Ok(mut line) = serde_json::from_slice::<Line>(text) else {
            break;
        };
        let calls = line.messages.iter_mut();
        for call in calls.flat_map(|m| m.tool_calls.iter_mut().flatten()) {
            call.thought_signature = line.signatures.get(&call.id).cloned();
        }
        so_far.messages.append(&mut line.messages);
        (so_far.turns, so_far.cost_usd) = (line.turns, line.cost_usd);
        so_far.used = line.used;
        whole += text.len() as u64;
    }
    Ok((so_far, whole))
}

impl SoFar {
    /// Makes it a conversation that can go on: each call of a reply that was
    /// cut off has a result, and `note` is said at the end. What is new goes
    /// into `log`.
    pub fn go_on(&mut self, note: &str, log: &Conversation) {
        let Some(last) = self.messages.last_mut() else {
            return;
        };
        if last.role == "user" {
            // What it says of the restart is not kept: the next one says it
            // again.
            match last.tool_results.as_mut().and_then(|r| r.last_mut()) {
                Some(result) => result.content.push_str(&format!("\n\n{note}")),
                None => last.content.push_str(&format!("\n\n{note}")),
            }
            return;
        }
        let mut results: Vec<ToolResult> = last
            .tool_calls
            .iter()
            .flatten()
            .map(|call| ToolResult {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                content: CUT_OFF.to_string(),
            })
            .collect();
        if let Some(result) = results.last_mut() {
            result.content.push_str(&format!("\n\n{note}"));
        }
        let told = Message {
            role: "user".to_string(),
            // The backends send no `content` beside results.
            content: match results.is_empty() {
                true => note.to_string(),
                false => String::new(),
            },
            tool_calls: None,
            tool_results: (!results.is_empty()).then_some(results),
            turn: None,
        };
        let told_now = std::slice::from_ref(&told);
        log.keep(
            told_now,
            &Counted {
                turns: self.turns,
                cost_usd: self.cost_usd,
                used: &self.used,
                changed_at: None,
            },
        );
        self.messages.push(told);
    }
}
