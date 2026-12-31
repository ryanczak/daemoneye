//! Tests for `src/factory/tasks.rs`.

use super::*;
use serde_json::json;

const DOC: &str = "\
# Phase 02

## Behaviour

Some prose.

## Spec

1. **The task list** — behaviour 1, with its tests.
2. **The tool** — behaviour 2: `update`, `WithTasks`, the entry in `result_tools`.
2. **Numbered again** — the doc repeats a number; the list does not.
3. A title without bold on its own line.
   7. an indented line is no task

```text
3. **In a fence** — not a task.
```

## Tests

4. **After the next heading** — no task.
";

#[test]
fn tasks_come_from_the_spec_section() {
    let list = TaskList::from_doc(DOC);
    let titles: Vec<&str> = list.items().iter().map(|t| t.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "The task list",
            "The tool",
            "Numbered again",
            "A title without bold on its own line."
        ],
        "tasks in their order, renumbered from 1: {titles:?}"
    );
    assert_eq!(
        list.items().iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![1, 2, 3, 4],
        "the ids are 1, 2, 3 in their order"
    );
    assert!(
        list.items().iter().all(|t| t.state == TaskState::Todo),
        "every task starts as todo"
    );
}

/// The titles of a doc whose spec is `spec`.
fn titles(spec: &str) -> Vec<String> {
    let list = TaskList::from_doc(&format!("## Spec \n\n{spec}\n## Tests\n\n9. no\n"));
    list.items().iter().map(|t| t.title.clone()).collect()
}

#[test]
fn a_code_block_ends_where_it_ends() {
    for spec in [
        // One in another.
        "1. **A**\n````\n```\n2. **in**\n```\n2. **in**\n````\n3. **B**\n",
        // The other mark in one.
        "1. **A**\n~~~\n```\n2. **in**\n~~~\n3. **B**\n",
        // One that says its language does not end another.
        "1. **A**\n```\n```rust\n2. **in**\n```\n3. **B**\n",
        // A piece of code in a text opens none.
        "1. **A**\n```x``` is code.\n3. **B**\n",
        "1. **A** with\n   ```` ``` ```` in it\n3. **B**\n",
        "1. **A**\n   ```text\n   2. in\n   ```\n3. **B**\r\n",
    ] {
        assert_eq!(titles(spec), ["A", "B"], "{spec}");
    }
}

#[test]
fn a_title_is_the_whole_bold_text_or_the_whole_line() {
    for (spec, title) in [
        ("1. **Config — the key** — more\n", "Config — the key"),
        ("1. Do this — then that\n", "Do this — then that"),
        ("1.  **C** — more\n", "C"),
        (
            "1. **A long title that\n   wraps** — x\n",
            "A long title that",
        ),
        ("1. ****\n", "Do what the phase doc asks"),
    ] {
        assert_eq!(titles(spec), [title], "{spec}");
    }
    let mut list = TaskList::from_doc("## Spec\n\n1. A\n");
    update_tasks(&mut list, &json!({"add": ["a\n\u{7} b"]}));
    assert_eq!(list.items()[1].title, "a b");
}

#[test]
fn a_doc_without_items_has_one_task() {
    for text in [
        "",
        "# A phase\n\n## Spec\n\nProse only, no numbered lines.\n",
        "# A phase\n\n## Behaviour\n\n1. **Outside the spec** — not read.\n",
    ] {
        let list = TaskList::from_doc(text);
        assert_eq!(
            list.items(),
            &[TaskItem {
                id: 1,
                title: "Do what the phase doc asks".to_string(),
                state: TaskState::Todo,
                added: false,
            }],
            "{text:?}"
        );
    }
}

#[test]
fn render_gives_one_line_per_task() {
    let mut list = TaskList::from_doc("## Spec\n\n1. **One** — a.\n2. **Two** — b.\n");
    assert_eq!(
        update_tasks(
            &mut list,
            &json!({"tasks": [{"id": 1, "state": "done"}, {"id": 2, "state": "in_progress"}]})
        ),
        "[x] 1. One\n[~] 2. Two\n"
    );
    assert_eq!(
        list.items()
            .iter()
            .map(|t| (t.id, t.state))
            .collect::<Vec<_>>(),
        vec![(1, TaskState::Done), (2, TaskState::InProgress)]
    );
}

#[test]
fn the_list_round_trips_through_json() {
    let list = TaskList::from_doc("## Spec\n\n1. **One** — a.\n2. Two\n");
    let json = serde_json::to_string(&list).expect("the list serialises");
    let back: TaskList = serde_json::from_str(&json).expect("the list deserialises");
    assert_eq!(back, list);
}

#[test]
fn a_bad_update_changes_nothing() {
    let mut list = TaskList::from_doc("## Spec\n\n1. **One** — a.\n2. Two\n");
    let before = list.clone();
    // Each beside a change that would be good alone, before it and after it.
    let good = json!({"id": 1, "state": "done"});
    let refusals = [
        (
            json!({"tasks": [good, {"id": 9, "state": "done"}], "add": ["Three"]}),
            "unknown task id 9: the list has ids 1 to 2",
        ),
        (
            json!({"tasks": [good, {"id": 2, "state": "finished"}], "add": ["Three"]}),
            "the states are `todo`, `in_progress`, `done`",
        ),
        (
            json!({"tasks": [good], "add": ["Three"], "why": "because"}),
            "unknown key `why`: the keys are `tasks` and `add`",
        ),
        (
            json!({"tasks": [good], "add": ["Three", ""]}),
            "needs a non-empty title",
        ),
        (
            json!({"tasks": [good], "add": [" \n", "Three"]}),
            "needs a non-empty title",
        ),
    ];
    for (args, why) in &refusals {
        let answer = update_tasks(&mut list, args);
        let said = answer.strip_prefix("Error: ");
        assert!(
            said.is_some_and(|said| said.contains(why)),
            "{args}: {answer}"
        );
        assert_eq!(list, before, "{args}: the list stays as it was");
    }

    let answer = update_tasks(&mut list, &json!({"tasks": [{"id": 1, "state": "done"}]}));
    assert_eq!(answer, "[x] 1. One\n[ ] 2. Two\n", "a good call renders");
    let answer = update_tasks(&mut list, &json!({"add": ["Three"]}));
    assert_eq!(answer, "[x] 1. One\n[ ] 2. Two\n[ ] 3. Three\n", "{answer}");
    let err = update_tasks(&mut list, &json!({"tasks": [{"id": 9, "state": "done"}]}));
    assert!(err.starts_with("Error: "), "{err}");
    assert!(err.contains("ids 1 to 3"), "{err}");
    assert_eq!(list.items().len(), 3, "no task was removed");
}

#[test]
fn an_update_adds_tasks_and_sets_states() {
    let mut list = TaskList::from_doc("## Spec\n\n1. **One** — a.\n");
    let answer = update_tasks(&mut list, &json!({"add": ["Two", "Three"]}));
    assert_eq!(
        answer, "[ ] 1. One\n[ ] 2. Two\n[ ] 3. Three\n",
        "added tasks sit at the end, numbered in their order: {answer}"
    );
    update_tasks(
        &mut list,
        &json!({"tasks": [{"id": 2, "state": "in_progress"}]}),
    );
    assert!(list.render().starts_with("[ ] 1. One\n[~] 2. Two\n"));
    assert_eq!(
        list.items().iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![1, 2, 3],
        "no call removes a task"
    );
}

#[test]
fn another_try_goes_on_from_the_list_of_the_last() {
    let mut last = TaskList::from_doc("## Spec\n\n1. A\n2. B\n3. Gone from the doc\n");
    let done = json!({"tasks": [{"id": 1, "state": "done"}, {"id": 3, "state": "done"}]});
    update_tasks(&mut last, &done);
    update_tasks(&mut last, &json!({"add": ["Mine"]}));
    let doc = TaskList::from_doc("## Spec\n\n1. New\n2. A\n3. B\n");
    let now = doc.going_on_from(&last);
    assert_eq!(
        now.render(),
        "[ ] 1. New\n[x] 2. A\n[ ] 3. B\n[ ] 4. Mine\n"
    );
    assert_eq!(now.clone().going_on_from(&now), now);
}

#[test]
fn an_empty_update_only_shows_the_list() {
    let mut list = TaskList::from_doc("## Spec\n\n1. **One** — a.\n");
    let before = list.clone();
    let answer = update_tasks(&mut list, &json!({}));
    assert_eq!(answer, list.render());
    assert_eq!(list, before);
    let answer = update_tasks(&mut list, &json!({"tasks": null, "add": null}));
    assert_eq!(answer, list.render());
    let answer = update_tasks(&mut list, &json!({"tasks": [], "add": []}));
    assert_eq!(answer, list.render());
    assert_eq!(list, before);
}

#[test]
fn a_title_keeps_no_control_characters_and_at_most_120() {
    let list = TaskList::from_doc("## Spec\n\n1. A\u{1b}[31m title\n");
    let title = &list.items()[0].title;
    assert!(!title.chars().any(|c| c.is_control()), "{title:?}");
    let long = format!("{}. {}", "x".repeat(TITLE_CAP + 20), "y");
    let mut list = TaskList::from_doc("## Spec\n\n1. **One**\n");
    update_tasks(&mut list, &json!({"add": [long]}));
    let added = &list.items().last().expect("the task landed").title;
    assert_eq!(added.chars().count(), TITLE_CAP, "{added:?}");
}

#[test]
fn a_malformed_call_is_refused_naming_why() {
    let mut list = TaskList::from_doc("## Spec\n\n1. **One**\n");
    let before = list.clone();
    for args in [
        json!({"tasks": "all done"}),
        json!({"tasks": [7]}),
        json!({"tasks": [{"id": "one", "state": "done"}]}),
        json!({"tasks": [{"id": 1, "state": "done", "why": ""}]}),
        json!({"tasks": [{"state": "done"}]}),
        json!({"add": [7]}),
        json!([{"id": 1}]),
    ] {
        let answer = update_tasks(&mut list, &args);
        assert!(
            answer.starts_with("Error: "),
            "{args}: refused with `Error: `: {answer}"
        );
        assert_eq!(list, before, "{args}: the list stays as it was");
    }
}

/// A tool runner that records what reached it.
struct RecordingTools {
    names: std::sync::Mutex<Vec<String>>,
}

impl RecordingTools {
    fn new() -> Self {
        RecordingTools {
            names: std::sync::Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl crate::factory::role_loop::RoleTools for RecordingTools {
    async fn run(&self, call: &crate::ai::PendingCall) -> String {
        self.names
            .lock()
            .unwrap()
            .push(call.wire_name().to_string());
        format!("ran {}", call.wire_name())
    }
}

fn mcp(name: &str, arguments: serde_json::Value) -> crate::ai::PendingCall {
    crate::ai::PendingCall {
        id: format!("call-{name}"),
        thought_signature: None,
        kind: crate::ai::CallKind::Mcp {
            name: name.to_string(),
            arguments,
        },
    }
}

fn read_file_call(path: &str) -> crate::ai::PendingCall {
    crate::ai::PendingCall {
        id: format!("call-read-{path}"),
        thought_signature: None,
        kind: crate::ai::CallKind::File(crate::ai::FileCall::ReadFile {
            path: path.to_string(),
            offset: None,
            limit: None,
            pattern: None,
            host: None,
        }),
    }
}

#[tokio::test]
async fn update_tasks_is_answered_from_the_list() {
    let inner = RecordingTools::new();
    let tasks = WithTasks::new(
        TaskList::from_doc("## Spec\n\n1. **One** — a.\n2. Two\n"),
        &inner,
    );
    let answer = tasks
        .run(&mcp(
            "update_tasks",
            json!({"tasks": [{"id": 1, "state": "done"}]}),
        ))
        .await;
    assert_eq!(answer, "[x] 1. One\n[ ] 2. Two\n", "{answer}");
    assert!(
        inner.names.lock().unwrap().is_empty(),
        "the inner tools never saw it"
    );
    assert_eq!(
        tasks.list().items()[0].state,
        TaskState::Done,
        "the list keeps the change"
    );

    let answer = tasks.run(&mcp("update_tasks", json!({}))).await;
    assert_eq!(answer, "[x] 1. One\n[ ] 2. Two\n");

    let answer = tasks
        .run(&mcp(
            "update_tasks",
            json!({"tasks": [{"id": 9, "state": "done"}]}),
        ))
        .await;
    assert!(answer.starts_with("Error: "), "{answer}");

    let other = tasks.run(&read_file_call("docs/a.md")).await;
    assert_eq!(
        other, "ran read_file",
        "another call reaches the inner tools"
    );
    assert_eq!(
        *inner.names.lock().unwrap(),
        vec!["read_file"],
        "the inner tools saw it once"
    );
    assert_eq!(
        tasks.list().items()[0].state,
        TaskState::Done,
        "an inner call changes no task"
    );
}

#[test]
fn update_tasks_is_offered_to_the_executor_alone() {
    use crate::factory::roles::{Task, result_tools};
    for task in [
        Task::Scope,
        Task::Draft,
        Task::Escalate,
        Task::Takeover,
        Task::Review,
    ] {
        let tools = result_tools(task);
        assert_eq!(tools.len(), 1, "{task:?}: only the result tool");
        assert_ne!(tools[0].name, "update_tasks");
    }
    let executor = result_tools(Task::Execute);
    let names: Vec<&str> = executor.iter().map(|t| t.name.as_str()).collect();
    assert!(
        names.contains(&"update_tasks"),
        "the executor's tools offer it: {names:?}"
    );
    assert!(
        names.contains(&"submit_work"),
        "the executor's result tool is still there: {names:?}"
    );
    let schema = &executor
        .iter()
        .find(|t| t.name == "update_tasks")
        .expect("the tool")
        .input_schema;
    assert_eq!(schema["additionalProperties"], serde_json::json!(false));
}

/// Has its own reason why a step cannot end.
struct Refusing(Option<&'static str>);

#[async_trait::async_trait]
impl RoleTools for Refusing {
    async fn run(&self, _: &PendingCall) -> String {
        String::new()
    }

    async fn refuse_end(&self, _: &StepEnd) -> Option<String> {
        self.0.map(str::to_string)
    }
}

#[tokio::test]
async fn work_with_an_open_task_is_not_done() {
    let end = StepEnd::Work(WorkResult::Done {
        summary: "s".into(),
        notes: None,
    });
    let blocked = StepEnd::Work(WorkResult::Blocked {
        blocker: "b".into(),
    });
    let mut list = TaskList::from_doc("## Spec\n\n1. **One** — a.\n2. **Two** — b.\n");
    let args = json!({"tasks": [{"id": 1, "state": "done"}, {"id": 2, "state": "in_progress"}]});
    update_tasks(&mut list, &args);
    let (quiet, red) = (Refusing(None), Refusing(Some("a red gate")));
    let said = WithTasks::new(list.clone(), &red).refuse_end(&end).await;
    let said = said.expect("two reasons");
    assert!(said.contains("- 2. Two\n\na red gate"), "{said}");
    assert!(!said.contains("One"), "{said}");
    let tasks = WithTasks::new(list.clone(), &quiet);
    assert_eq!(tasks.refuse_end(&blocked).await, None);
    update_tasks(&mut list, &json!({"tasks": [{"id": 2, "state": "done"}]}));
    assert_eq!(WithTasks::new(list, &quiet).refuse_end(&end).await, None);
}

/// What was not done is not counted, whoever says so and whenever.
#[test]
fn an_update_that_a_restart_cut_off_is_none() {
    let list = TaskList::from_doc("## Spec\n\n1. A\n");
    let call = crate::ai::types::ToolCall {
        id: "c".into(),
        name: UPDATE_TASKS.into(),
        arguments: r#"{"tasks": [{"id": 1, "state": "done"}], "add": ["B"]}"#.into(),
        thought_signature: None,
    };
    let message = |calls, results| Message {
        role: String::new(),
        content: String::new(),
        tool_calls: calls,
        tool_results: results,
        turn: None,
    };
    let after = |answer: &str| {
        let result = crate::ai::ToolResult {
            tool_call_id: "c".into(),
            tool_name: UPDATE_TASKS.into(),
            content: answer.into(),
        };
        let said = [
            message(Some(vec![call.clone()]), None),
            message(None, Some(vec![result])),
        ];
        list.clone().after(&said).render()
    };
    assert_eq!(after("[x] 1. A\n[ ] 2. B\n"), "[x] 1. A\n[ ] 2. B\n");
    assert_eq!(after(&format!("{CUT_OFF}\n\nThe daemon")), "[ ] 1. A\n");
}
