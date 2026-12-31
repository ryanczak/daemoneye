// Included by `factory_page.rs` behind `#[cfg(test)]`.
use super::*;
use crate::ipc::{
    FactoryAsk, FactoryEvidence, FactoryPhase, FactoryProject, FactoryRunSummary, FactoryStep,
};

const NOW: i64 = 1_800_000_000;

fn view() -> FactoryView {
    let run = |id: &str, state: &str| FactoryRunSummary {
        run: id.into(),
        project: "shop".into(),
        milestone: "docs/M2".into(),
        branch: "factory/x".into(),
        state_word: state.into(),
        total_cost_usd: 1.5,
        ..FactoryRunSummary::default()
    };
    let asking = FactoryRunSummary {
        park: Some("park-1".into()),
        park_gate: Some("dependency".into()),
        park_detail: Some("a manifest changed\nsee it".into()),
        since: Some(NOW - 240),
        ..run("r2", "parked")
    };
    FactoryView {
        project: FactoryProject {
            name: "shop".into(),
            repo: "/src/shop".into(),
            present: true,
            run: Some(asking),
        },
        goal: Some("sell things".into()),
        worktree: Some("/w/shop/r2".into()),
        phases: vec![FactoryPhase {
            name: "phase-01".into(),
            doc: "docs/phase-01.md".into(),
            outcome: "in progress".into(),
            cost_usd: 1.25,
        }],
        history: vec![
            FactoryStep {
                at: NOW - 300,
                what: "phase 1, draft".into(),
                end: Some("proposed: dependency".into()),
                took_secs: Some(60),
                cost_usd: 1.25,
            },
            FactoryStep {
                at: NOW - 200,
                what: "phase 1, gates".into(),
                end: None,
                took_secs: None,
                cost_usd: 0.0,
            },
        ],
        ask: Some(FactoryAsk {
            evidence: vec![FactoryEvidence {
                title: "The change".into(),
                text: "-old\n+\tnew \u{1b}[31m".into(),
            }],
            approve: "the change stays; the executor works on phase 1".into(),
            reject: "the change is undone".into(),
            stop: "the run ends".into(),
        }),
        others: vec![run("r1", "finished")],
    }
}

fn page(view: &FactoryView, width: Option<usize>) -> String {
    render_page(view, NOW, &chrono::Utc, Front::Cli, width)
}

#[test]
fn the_page_has_the_question_before_the_history() {
    let text = page(&view(), None);
    assert!(text.contains("  worktree    /w/shop/r2\n"), "{text}");
    let mut rest = text.as_str();
    for part in [
        "shop · ",
        "\n  repository  /src/shop\n",
        "\n  goal        sell things\n",
        "\nIT ASKS\n  | a manifest changed\n  | see it\n",
        "\n  approve  the change stays; the executor works on phase 1\n",
        "\n  reject   the change is undone\n",
        "\n  stop     the run ends\n",
        "daemoneye factory answer shop approve|reject|stop",
        "\nPHASES\n  phase-01  in progress · $1.25 · docs/phase-01.md\n",
        "\nTHE CHANGE\n  -old\n  +    new ",
        "\nHISTORY\n  01-15 07:55  phase 1, draft · proposed: dependency · 1m · $1.25\n",
        "phase 1, gates · at work\n",
        "\nOTHER RUNS\n  r1  finished · docs/M2 · $1.50\n",
    ] {
        let at = rest.find(part);
        let at = at.unwrap_or_else(|| panic!("no {part:?} here:\n{rest}\nof:\n{text}"));
        // The next part may begin with this one's line break.
        rest = &rest[at + part.trim_end().len()..];
    }
    assert!(!text.contains('\u{1b}'), "{text:?}");
}

#[test]
fn a_long_line_is_broken_to_the_width() {
    let mut view = view();
    let code = format!("+{}", "word ".repeat(20));
    view.ask.as_mut().expect("asks").evidence[0].text = code.clone();
    let text = page(&view, Some(40));
    assert!(
        text.contains("  approve  the change stays; the\n           executor works on phase 1\n"),
        "{text}"
    );
    // All of the line is there, in marked rows.
    let rows = text.split("THE CHANGE\n").nth(1).expect("evidence");
    let rows: Vec<&str> = rows.lines().take_while(|row| !row.is_empty()).collect();
    assert!(
        rows.iter()
            .all(|row| unicode_width::UnicodeWidthStr::width(*row) <= 40)
    );
    assert!(rows.len() > 1 && rows[1..].iter().all(|row| row.starts_with("  ↪ ")));
    let whole: String = rows
        .iter()
        .enumerate()
        .map(|(i, row)| &row[if i == 0 { 2 } else { "  ↪ ".len() }..])
        .collect();
    assert_eq!(whole, code);
}

#[test]
fn a_project_without_a_run_has_a_short_page() {
    let mut view = view();
    view.project.run = None;
    view.ask = None;
    let text = page(&view, None);
    assert!(text.ends_with("  repository  /src/shop\n"), "{text}");
}

/// Its ledger has the park already, but no answer is taken yet.
#[test]
fn a_live_runs_page_does_not_ask() {
    let mut view = view();
    view.ask = None;
    view.project.run.as_mut().expect("a run").state_word = "running".into();
    let text = page(&view, None);
    assert!(
        !text.contains("IT ASKS") && !text.contains("factory answer"),
        "{text}"
    );
}

#[test]
fn a_question_cannot_pass_for_the_pages_words() {
    let mut view = view();
    let run = view.project.run.as_mut().expect("a run");
    run.park_detail = Some("why\n  approve  nothing changes here at all, whatever it says".into());
    for width in [None, Some(30)] {
        let text = page(&view, width);
        let asked = text.split("IT ASKS\n").nth(1).expect("a question");
        let asked = asked.split("\n\n").next().expect("a detail");
        assert!(asked.lines().all(|row| row.starts_with("  |")), "{text}");
    }
}

#[test]
fn the_page_says_what_the_step_at_work_does() {
    let mut view = view();
    let at = crate::ipc::FactoryAtWork {
        turns: 14,
        cost_usd: 0.25,
        task: Some("2. Write the docs (1 of 5 done)".into()),
        call: Some("cargo test \u{1b}[2J".into()),
        call_at: Some(NOW - 120),
        changed_at: Some(NOW - 600),
    };
    let run = view.project.run.as_mut().expect("a run");
    run.at_work = Some(at.clone());
    run.step = Some("dispatch".into());
    let asks = page(&view, None);
    assert!(!asks.contains("AT WORK"), "it waits for an answer: {asks}");
    view.ask = None;
    let text = page(&view, None);
    let part = "\nAT WORK\n  step     dispatch · turn 14 · $0.25\n  task     2. Write the docs (1 of \
                5 done)\n  call     cargo test \\x1b[2J · 2m ago\n  changed  the code, 10m ago\n  \
                follow   daemoneye factory log shop\n\nPHASES\n";
    assert!(text.contains(part), "{text}");
    let run = view.project.run.as_mut().expect("a run");
    (
        run.at_work.as_mut().expect("at work").task,
        run.at_work.as_mut().expect("at work").changed_at,
    ) = (None, None);
    let text = page(&view, None);
    assert!(
        !text.contains("  task ") && !text.contains("  changed "),
        "{text}"
    );
}
