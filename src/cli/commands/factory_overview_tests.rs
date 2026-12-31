use super::*;

const NOW: i64 = 1_800_000_000;

fn project(name: &str, state: &str, change: impl FnOnce(&mut FactoryRunSummary)) -> FactoryProject {
    let mut run = FactoryRunSummary {
        run: "r20270115-080000-ab12".into(),
        project: name.into(),
        milestone: "docs/dev/milestones/M2-chat".into(),
        state_word: state.into(),
        phase: 3,
        total_cost_usd: 1.5,
        ..FactoryRunSummary::default()
    };
    change(&mut run);
    FactoryProject {
        name: name.into(),
        repo: format!("/src/{name}"),
        present: true,
        run: Some(run),
    }
}

fn parked(name: &str, gate: &str, retry_at: Option<i64>) -> FactoryProject {
    project(name, "parked", |run| {
        run.park_gate = Some(gate.into());
        run.park_detail = Some("what \u{1b}[31mhappened\nmore".into());
        run.since = Some(NOW - 720);
        run.retry_at = retry_at;
    })
}

#[test]
fn each_project_is_under_what_it_needs() {
    let idle = FactoryProject {
        run: None,
        ..project("bare", "", |_| {})
    };
    let gone = FactoryProject {
        present: false,
        ..project("old", "finished", |_| {})
    };
    let working = project("web", "running", |run| {
        run.step = Some("review".into());
        run.since = Some(NOW - 240);
        run.phase_id = Some("phase-03-login".into());
        run.at_work = Some(crate::ipc::FactoryAtWork {
            turns: 14,
            cost_usd: 0.25,
            ..Default::default()
        });
    });
    let all = [
        idle,
        project("later", "queued", |_| {}),
        gone,
        parked("limits", "quota", Some(NOW + 300)),
        working,
        parked("app", "contract_doc", None),
        project("boxed", "running", |run| {
            run.step = Some("gates".into());
            run.since = Some(NOW - 60);
            run.waits_for = Some("a sandbox".into());
        }),
    ];
    let text = render_overview(&all, NOW, Front::Cli);
    let expected = "\
NEEDS YOU
  app  M2-chat  phase 3  contract doc 12m  $1.50
    what \\x1b[31mhappened
    answer: daemoneye factory answer app approve|reject|stop [--note <text>]
WORKING
  web  M2-chat  phase 3 (phase-03-login)  review 4m, turn 14  $1.75
WAITING
  later  M2-chat  phase 3  waits for a free slot  $1.50
  limits  M2-chat  phase 3  quota, tries again in 5m  $1.50
    what \\x1b[31mhappened
  boxed  M2-chat  phase 3  gates waits for a sandbox  $1.50
IDLE
  bare  no run yet
  old  the repository is gone: /src/old  M2-chat  last run finished  $1.50
";
    assert_eq!(text, expected);
}

#[test]
fn the_chat_is_told_the_chats_command() {
    let text = render_overview(&[parked("app", "ship", None)], NOW, Front::Chat);
    assert!(
        text.contains("answer: /factory answer app approve|reject|stop [note]"),
        "{text}"
    );
    assert!(!text.contains("daemoneye"), "{text}");
}

#[test]
fn no_project_says_how_to_make_one() {
    let text = render_overview(&[], NOW, Front::Cli);
    assert!(
        text.contains("factory new") && text.contains("factory add"),
        "{text}"
    );
}
