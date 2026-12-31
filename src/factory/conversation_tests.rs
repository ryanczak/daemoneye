use super::*;
use crate::ai::types::ToolCall;

fn counted(turns: usize, cost_usd: f64, used: &Used) -> Counted<'_> {
    Counted {
        turns,
        cost_usd,
        used,
        changed_at: None,
    }
}

fn calls(ids: &[&str]) -> Message {
    let call = |id: &&str| ToolCall {
        id: id.to_string(),
        name: "read_file".into(),
        arguments: r#"{"path":"a"}"#.into(),
        thought_signature: Some(format!("of {id}")),
    };
    Message {
        role: "assistant".into(),
        content: "I look.".into(),
        tool_calls: Some(ids.iter().map(call).collect()),
        tool_results: None,
        turn: None,
    }
}

fn says(text: &str) -> Message {
    Message {
        role: "user".into(),
        content: text.into(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    }
}

fn answer(id: &str) -> Message {
    Message {
        tool_results: Some(vec![ToolResult {
            tool_call_id: id.into(),
            tool_name: "read_file".into(),
            content: "text".into(),
        }]),
        ..says("")
    }
}

fn results(m: &Message) -> Vec<&str> {
    let results = m.tool_results.iter().flatten();
    results.map(|r| r.content.as_str()).collect()
}

#[test]
fn a_cut_off_conversation_goes_on() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dir = dir.path();
    assert!(so_far(dir).expect("none").is_none());
    let used = Used {
        calls: 2,
        model_secs: 1.5,
        ..Used::default()
    };
    let log = Conversation::begin(dir).expect("begin");
    assert!(so_far(dir).expect("empty").is_none());
    let secret = "key AKIAIOSFODNN7EXAMPLE";
    log.keep(&[says(secret)], &counted(0, 0.0, &Used::default()));
    log.keep(&[calls(&["a", "b"])], &counted(1, 0.5, &used));
    drop(log);
    let path = dir.join(FILE);
    let text = std::fs::read_to_string(&path).expect("it");
    assert!(!text.contains("AKIA"), "{text}");

    // A crash in the middle of a line.
    std::fs::write(&path, format!("{text}{{\"turns\":2,\"mess")).expect("torn");
    let mut said = so_far(dir).expect("read").expect("some");
    assert_eq!(
        (said.messages.len(), said.turns, said.cost_usd),
        (2, 1, 0.5)
    );
    assert_eq!(said.used, used);
    let first = &said.messages[1].tool_calls.as_ref().expect("calls")[0];
    assert_eq!(first.thought_signature.as_deref(), Some("of a"));
    let log = Conversation::go_on(dir).expect("go on");
    said.go_on("[restarted]", &log);
    let told = results(&said.messages[2]);
    assert_eq!(told.len(), 2, "each call has a result");
    assert_eq!(told[0], CUT_OFF);
    assert_eq!(told[1], format!("{CUT_OFF}\n\n[restarted]"));

    // The same after the next restart.
    let mut again = so_far(dir).expect("read").expect("some");
    assert_eq!(results(&again.messages[2]), told);
    again.go_on("[twice]", &log);
    assert_eq!(again.messages.len(), 3);
    assert!(results(&again.messages[2])[1].ends_with("[restarted]\n\n[twice]"));
    std::fs::remove_file(dir.join(FILE)).expect("remove");
    assert!(so_far(dir).expect("gone").is_none());
}

#[test]
fn a_whole_conversation_only_gets_the_note() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = Conversation::begin(dir.path()).expect("begin");
    let ends = |messages: Vec<Message>| {
        let mut said = SoFar {
            messages,
            ..SoFar::default()
        };
        said.go_on("[note]", &log);
        said.messages
    };
    assert_eq!(ends(vec![says("brief")])[0].content, "brief\n\n[note]");
    let told = ends(vec![says("brief"), calls(&["a"]), answer("a")]);
    assert_eq!(told.len(), 3);
    assert_eq!(results(&told[2]), ["text\n\n[note]"]);
    assert!(told[2].content.is_empty(), "no text beside results");
}
