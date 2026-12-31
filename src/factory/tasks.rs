//! The executor's task list, all of it pure: the tasks of a phase doc's
//! `## Spec` section, kept as the executor works through them, the
//! `update_tasks` call that keeps it, and the `RoleTools` that answers it.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai::{CallKind, Message, PendingCall};
use crate::factory::conversation::CUT_OFF;
use crate::factory::execute::WorkResult;
use crate::factory::role_loop::{RoleTools, StepEnd};
use crate::util::UnpoisonExt;

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;

/// The tool that marks and adds tasks.
pub const UPDATE_TASKS: &str = "update_tasks";

/// One task of the executor's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskItem {
    /// The 1-based number the list renders the task under.
    pub id: usize,
    /// The task's title, control-free and at most 120 characters.
    pub title: String,
    pub state: TaskState,
    /// Whether the executor added it. The others are the doc's.
    #[serde(default)]
    pub added: bool,
}

/// How far a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Todo,
    InProgress,
    Done,
}

impl TaskState {
    fn marker(self) -> &'static str {
        match self {
            TaskState::Todo => "[ ]",
            TaskState::InProgress => "[~]",
            TaskState::Done => "[x]",
        }
    }

    fn of_word(word: &str) -> Option<Self> {
        match word {
            "todo" => Some(TaskState::Todo),
            "in_progress" => Some(TaskState::InProgress),
            "done" => Some(TaskState::Done),
            _ => None,
        }
    }
}

/// The task under way of a list as [`TaskList::render`] shows it, with how many
/// are done: `2. Write the docs (1 of 5 done)`.
pub fn under_way(shown: &str) -> Option<String> {
    let of = |state: TaskState| {
        let tasks = shown.lines().map(str::trim);
        tasks.filter_map(move |line| line.strip_prefix(state.marker()))
    };
    let now = of(TaskState::InProgress).next()?.trim();
    let done = of(TaskState::Done).count();
    let all = done + of(TaskState::InProgress).count() + of(TaskState::Todo).count();
    Some(format!("{now} ({done} of {all} done)"))
}

/// The title cap.
const TITLE_CAP: usize = 120;
/// The task of a doc that lists none.
const THE_WHOLE_DOC: &str = "Do what the phase doc asks";
/// The state names a refused update names.
const STATES: &str = "`todo`, `in_progress`, `done`";

/// The task list of one executor's step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TaskList {
    items: Vec<TaskItem>,
}

impl TaskList {
    /// The tasks of a phase doc's `## Spec` section. A task is a line that
    /// starts with a number, a dot and a space; its title is the bold text at
    /// its start, else the line's text. Lines inside a fenced code block and
    /// indented lines are no tasks. Without any task the list has one.
    pub fn from_doc(text: &str) -> Self {
        let mut items = Vec::new();
        for line in lines_under(text, "## Spec") {
            if let Some(rest) = after_number(line) {
                items.push(TaskItem {
                    id: items.len() + 1,
                    title: title_of(rest),
                    state: TaskState::Todo,
                    added: false,
                });
            }
        }
        if items.is_empty() {
            items.push(TaskItem {
                id: 1,
                title: THE_WHOLE_DOC.to_string(),
                state: TaskState::Todo,
                added: false,
            });
        }
        TaskList { items }
    }

    /// This list, with what an earlier try at the phase did of it: a task of
    /// the same title is as far as it was, and what was added then is still
    /// there.
    pub fn going_on_from(mut self, earlier: &TaskList) -> Self {
        for old in &earlier.items {
            match self.items.iter_mut().find(|t| t.title == old.title) {
                Some(task) => task.state = old.state,
                None if old.added => self.items.push(TaskItem {
                    id: self.items.len() + 1,
                    ..old.clone()
                }),
                None => {}
            }
        }
        self
    }

    /// This list after the updates that a conversation which began with it has.
    /// One without an answer was not made, nor was one that a restart cut off.
    pub fn after(mut self, messages: &[Message]) -> Self {
        for pair in messages.windows(2) {
            let answers = pair[1].tool_results.iter().flatten();
            let answered: Vec<&str> = answers
                .filter(|r| !r.content.starts_with(CUT_OFF))
                .map(|r| r.tool_call_id.as_str())
                .collect();
            for call in pair[0].tool_calls.iter().flatten() {
                if call.name == UPDATE_TASKS
                    && answered.contains(&call.id.as_str())
                    && let Ok(args) = serde_json::from_str(&call.arguments)
                {
                    // What was refused then is refused now.
                    update_tasks(&mut self, &args);
                }
            }
        }
        self
    }

    /// One line for each task: `[ ] 1. Name`.
    pub fn render(&self) -> String {
        self.items
            .iter()
            .map(|t| format!("{} {}. {}\n", t.state.marker(), t.id, t.title))
            .collect()
    }

    /// The list as it stands, for the driver after the step.
    pub fn items(&self) -> &[TaskItem] {
        &self.items
    }

    /// Apply a checked update. An unknown id refuses the whole call and
    /// leaves the list as it was; the error names the valid ids.
    fn apply(&mut self, tasks: &[TaskUpdate], add: &[String]) -> Result<(), String> {
        let mut staged = self.items.clone();
        for u in tasks {
            let Some(item) = staged.iter_mut().find(|t| t.id == u.id) else {
                return Err(format!(
                    "unknown task id {}: the list has ids 1 to {}",
                    u.id,
                    self.items.len()
                ));
            };
            item.state = u.state;
        }
        for title in add {
            staged.push(TaskItem {
                id: staged.len() + 1,
                title: title_text(title)?,
                state: TaskState::Todo,
                added: true,
            });
        }
        self.items = staged;
        Ok(())
    }
}

/// One entry of `update_tasks`'s `tasks` argument.
#[derive(Debug, Clone, PartialEq)]
struct TaskUpdate {
    id: usize,
    state: TaskState,
}

/// The description and the schema of `update_tasks`.
pub fn update_tasks_schema() -> (&'static str, Value) {
    (
        "Show or change your task list. Without arguments it only shows the \
         list. It never removes a task or changes a title; a call that is \
         wrong anywhere changes nothing.",
        json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "tasks": {
                    "type": "array",
                    "description": "The tasks whose state changes.",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["id", "state"],
                        "properties": {
                            "id": {
                                "type": "integer",
                                "description": "The task's number in the list."
                            },
                            "state": {
                                "type": "string",
                                "enum": ["todo", "in_progress", "done"]
                            }
                        }
                    }
                },
                "add": {
                    "type": "array",
                    "description": "New tasks at the end of the list.",
                    "items": { "type": "string" }
                }
            }
        }),
    )
}

/// The answer to one `update_tasks` call: the list as it stands after it, or
/// `Error: …` with why the call was refused, the list as it was. The keys
/// `tasks` and `add` are both optional; a call with neither only shows the
/// list.
pub fn update_tasks(list: &mut TaskList, args: &Value) -> String {
    match apply_update(list, args) {
        Ok(()) => list.render(),
        Err(e) => format!("Error: {e}"),
    }
}

fn apply_update(list: &mut TaskList, args: &Value) -> Result<(), String> {
    let Some(map) = args.as_object() else {
        return Err("the arguments must be an object with `tasks` and `add`".to_string());
    };
    for key in map.keys() {
        if key != "tasks" && key != "add" {
            return Err(format!(
                "unknown key `{key}`: the keys are `tasks` and `add`"
            ));
        }
    }
    let tasks = match map.get("tasks") {
        // A model that fills in every field.
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(entries)) => {
            let mut updates = Vec::new();
            for entry in entries {
                updates.push(one_update(entry)?);
            }
            updates
        }
        Some(_) => {
            return Err("`tasks` must be an array of {\"id\": …, \"state\": …}".to_string());
        }
    };
    let add = match map.get("add") {
        // A model that fills in every field.
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(titles)) => {
            let mut out = Vec::new();
            for title in titles {
                let Some(title) = title.as_str() else {
                    return Err("each task to `add` is a title string".to_string());
                };
                out.push(title.to_string());
            }
            out
        }
        Some(_) => return Err("`add` must be an array of title strings".to_string()),
    };
    list.apply(&tasks, &add)
}

fn one_update(entry: &Value) -> Result<TaskUpdate, String> {
    let Some(map) = entry.as_object() else {
        return Err("each entry of `tasks` is an object with `id` and `state`".to_string());
    };
    for key in map.keys() {
        if key != "id" && key != "state" {
            return Err(format!(
                "unknown key `{key}` in a `tasks` entry: the keys are `id` and `state`"
            ));
        }
    }
    let Some(id) = map.get("id").and_then(Value::as_u64) else {
        return Err("a `tasks` entry needs an integer `id`".to_string());
    };
    let state = map
        .get("state")
        .and_then(Value::as_str)
        .and_then(TaskState::of_word);
    let Some(state) = state else {
        return Err(format!(
            "unknown state in the entry for id {id}: the states are {STATES}"
        ));
    };
    Ok(TaskUpdate {
        id: id as usize,
        state,
    })
}

/// The step's tools over a step's host tools: `update_tasks` is answered from
/// its own list, every other call goes to the inner tools unchanged. The list
/// can be read out after the step.
pub struct WithTasks<'a> {
    list: std::sync::Mutex<TaskList>,
    inner: &'a dyn RoleTools,
}

impl<'a> WithTasks<'a> {
    /// The list comes from the phase doc the brief carries.
    pub fn new(list: TaskList, inner: &'a dyn RoleTools) -> Self {
        WithTasks {
            list: std::sync::Mutex::new(list),
            inner,
        }
    }

    /// The list as it stands.
    pub fn list(&self) -> TaskList {
        self.list.lock().unwrap_or_log().clone()
    }
}

#[async_trait::async_trait]
impl RoleTools for WithTasks<'_> {
    async fn run(&self, call: &PendingCall) -> String {
        if call.wire_name() == UPDATE_TASKS {
            let arguments = match &call.kind {
                CallKind::Mcp { arguments, .. } => arguments.clone(),
                _ => Value::Null,
            };
            let mut list = self.list.lock().unwrap_or_log();
            return update_tasks(&mut list, &arguments);
        }
        self.inner.run(call).await
    }

    fn over(&self) -> Option<StepEnd> {
        self.inner.over()
    }

    async fn after_reply(&self) -> Option<String> {
        self.inner.after_reply().await
    }

    async fn refuse_end(&self, end: &StepEnd) -> Option<String> {
        let mut why = String::new();
        if matches!(end, StepEnd::Work(WorkResult::Done { .. })) {
            let list = self.list();
            let open = list.items.iter().filter(|t| t.state != TaskState::Done);
            let open: String = open.map(|t| format!("- {}. {}\n", t.id, t.title)).collect();
            if !open.is_empty() {
                why = format!(
                    "These tasks of your list are not done. Do them, or mark each that you \
                     did:\n{open}\n"
                );
            }
        }
        why.push_str(&self.inner.refuse_end(end).await.unwrap_or_default());
        (!why.is_empty()).then_some(why)
    }
}

/// The lines under `heading` in a doc, up to its next `## ` heading, without
/// those of fenced code blocks.
pub(crate) fn lines_under<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    let mut lines = Vec::new();
    let mut fence: Option<Fence> = None;
    let mut is_under = false;
    for line in text.lines() {
        if let Some(open) = &fence {
            if open.is_closed_by(line) {
                fence = None;
            }
            continue;
        }
        fence = Fence::opened_by(line);
        if fence.is_some() {
            continue;
        }
        if line.trim_end() == heading {
            is_under = true;
        } else if is_under && line.starts_with("## ") {
            break;
        } else if is_under {
            lines.push(line);
        }
    }
    lines
}

/// A code block that is open: what a line needs to close it.
struct Fence {
    mark: char,
    length: usize,
}

impl Fence {
    /// The code block that `line` opens. A line with more of its backticks
    /// after the first ones is a piece of code in a text.
    fn opened_by(line: &str) -> Option<Fence> {
        let line = line.trim_start();
        let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let about = line.trim_start_matches(mark);
        let length = line.len() - about.len();
        (length >= 3 && !(mark == '`' && about.contains('`'))).then_some(Fence { mark, length })
    }

    fn is_closed_by(&self, line: &str) -> bool {
        let line = line.trim();
        line.len() >= self.length && line.trim_start_matches(self.mark).is_empty()
    }
}

/// What follows the number, the dot and the space that `line` starts with.
fn after_number(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    (rest.len() < line.len()).then(|| rest.strip_prefix(". "))?
}

/// The title of a task whose line goes on with `rest`. A bold text can go on
/// in the next line of the doc.
fn title_of(rest: &str) -> String {
    let rest = rest.trim_start();
    let title = match rest.strip_prefix("**") {
        Some(bold) => bold.split("**").next().unwrap_or(bold),
        None => rest,
    };
    tidy(title).unwrap_or_else(|| THE_WHOLE_DOC.to_string())
}

/// A title that a call adds.
fn title_text(title: &str) -> Result<String, String> {
    tidy(title).ok_or_else(|| "a task to add needs a non-empty title".to_string())
}

/// A title as the list keeps it: on one line, without control characters and
/// at most 120 characters. `None` when nothing is left.
fn tidy(title: &str) -> Option<String> {
    let kept: String = title
        .chars()
        .filter(|c| c.is_whitespace() || !c.is_control())
        .collect();
    let one_line = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = one_line.chars().take(TITLE_CAP).collect();
    (!cut.is_empty()).then(|| cut.trim_end().to_string())
}
