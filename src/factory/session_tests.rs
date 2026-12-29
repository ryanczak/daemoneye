use super::*;

fn user(text: &str) -> Message {
    Message {
        role: "user".to_string(),
        content: text.to_string(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    }
}

#[test]
fn a_transcript_reads_back() {
    let run = tempfile::tempdir().expect("tempdir");
    let outcome = OutcomeResult::MilestoneComplete;
    let kept = Transcript::new("m", &StepEnd::NoResult, vec![user("the brief")], &outcome);
    let dir = crate::factory::step_dir::StepDir::open(run.path(), "p01-draft-1").expect("open");
    dir.write_transcript(&kept).expect("write");
    let read = crate::factory::step_dir::transcript_of(run.path(), "p01-draft-1")
        .expect("read")
        .expect("it is there");
    assert_eq!(read.model, "m");
    assert!(!read.closed, "the step ended without a result");
    assert_eq!(read.messages[0].content, "the brief");
}
