//! The `factory_run.rs` tests: the renderer, the repo resolver and the
//! answer-word check. The renderer's outside text is masked with the real
//! pattern set (`mask_sensitive`'s lazy built-ins), so no daemon or config.

use std::path::Path;

use tempfile::tempdir;

use super::{Front, answer_word, render_keys, render_runs, resolve_repo};
use crate::ipc::{FactoryKeyProbe, FactoryRunSummary};

fn run(state_word: &str) -> FactoryRunSummary {
    FactoryRunSummary {
        run: "r20261227-000000-abcd".to_string(),
        repo: "/home/matt/src/demo".to_string(),
        milestone: "milestones/M2-chat".to_string(),
        branch: "factory/r20261227-000000-abcd".to_string(),
        state_word: state_word.to_string(),
        phase: 2,
        phase_id: Some("02b-openai-responses".to_string()),
        total_cost_usd: 1.5,
        assists: 4,
        park: None,
        park_gate: None,
        park_detail: None,
        ..FactoryRunSummary::default()
    }
}

#[test]
fn render_runs_names_the_park_and_how_to_answer() {
    let mut parked = run("parked");
    parked.park = Some("gate-1".to_string());
    parked.park_gate = Some("blocker".to_string());
    parked.park_detail = Some("first line\nsecond line".to_string());
    let out = render_runs(&[parked], Front::Cli);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 5, "{out}");
    assert_eq!(lines[3], "    second line");
    assert_eq!(
        lines[0],
        "r20261227-000000-abcd  parked  milestones/M2-chat  phase 2 (02b-openai-responses)  $1.50  assists 4",
        "the head line carries the state, milestone, phase, cost and assists: {out}"
    );
    assert_eq!(
        lines[1], "  repo /home/matt/src/demo  branch factory/r20261227-000000-abcd",
        "the repo line names the repo and branch: {out}"
    );
    assert_eq!(
        lines[2], "  park gate-1 (blocker): first line",
        "the park line names the id, the gate and only the detail's first line: {out}"
    );
    assert_eq!(
        lines[4],
        "  answer: daemoneye factory answer r20261227-000000-abcd approve|reject|stop [--note <text>]",
        "the answer line tells how to answer: {out}"
    );

    let finished = render_runs(&[run("finished")], Front::Cli);
    assert_eq!(
        finished.lines().count(),
        2,
        "a finished run has no park lines: {finished}"
    );
    assert!(
        !finished.contains("park "),
        "no park line for a finished run: {finished}"
    );
    assert!(
        !finished.contains("answer:"),
        "no answer line for a finished run: {finished}"
    );
    assert!(
        finished.contains("$1.50"),
        "the cost shows two decimals: {finished}"
    );

    assert_eq!(render_runs(&[], Front::Cli), "no factory runs\n");
}

#[test]
fn render_runs_masks_and_escapes_outside_text() {
    let mut parked = run("parked");
    parked.park = Some("gate-1".to_string());
    parked.park_gate = Some("blocker".to_string());
    parked.park_detail = Some(
        "key sk-ant-api03-abcdefghijklmnopqrstuvwxyz123456 then \x1b[31mred\n\
         sk-ant-api03-abcdefghijklmnopqrstuvwxyz123456 \x1b[31m\n3\n4\nline 5\nline 6"
            .to_string(),
    );
    let out = render_runs(&[parked], Front::Cli);
    assert!(
        !out.contains("sk-ant-api03-abcdefghijklmnopqrstuvwxyz123456"),
        "the key is masked: {out}"
    );
    assert!(!out.contains('\x1b'), "the escape byte is gone: {out:?}");
    assert!(
        out.contains("line 5") && !out.contains("line 6"),
        "a long detail is cut: {out}"
    );
}

#[test]
fn resolve_repo_joins_relative_paths_to_the_working_directory() {
    let dir = tempdir().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).expect("create repo");

    let resolved = resolve_repo(dir.path(), "repo").expect("relative resolves");
    assert_eq!(
        resolved,
        repo.canonicalize().expect("canonical"),
        "a relative path joins the cwd and canonicalises"
    );

    let absolute = resolve_repo(dir.path(), repo.to_str().expect("utf8 repo path"))
        .expect("absolute resolves");
    assert_eq!(absolute, resolved, "an absolute path is kept as is");

    let missing = resolve_repo(dir.path(), "nope").expect_err("missing refuses");
    assert!(
        missing.contains("nope"),
        "the refusal names the path: {missing}"
    );
}

#[test]
fn answer_word_takes_the_three_words() {
    assert_eq!(answer_word("Approve"), Ok("approve"));
    assert_eq!(answer_word("REJECT"), Ok("reject"));
    assert_eq!(answer_word("stop"), Ok("stop"));
    let refused = answer_word("maybe").expect_err("maybe refuses");
    for word in ["approve", "reject", "stop"] {
        assert!(refused.contains(word), "names {word}: {refused}");
    }
}

#[test]
fn the_cwd_argument_is_what_resolve_repo_joins() {
    let dir = tempdir().expect("tempdir");
    let repo = dir.path().join("r");
    std::fs::create_dir_all(&repo).expect("create r");
    let cwd = Path::new(dir.path());
    assert_eq!(
        resolve_repo(cwd, "./r").expect("dot path resolves"),
        repo.canonicalize().expect("canonical"),
    );
}

#[test]
fn render_keys_has_a_line_for_each_role() {
    let probe = |role: &str, model: &str, error: Option<&str>| FactoryKeyProbe {
        role: role.to_string(),
        model: model.to_string(),
        error: error.map(str::to_string),
    };
    let text = render_keys(&[
        probe("architect", "opus", None),
        probe("reviewer", "", Some("no\u{1b}[31m key")),
    ]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(lines[0], "ok    architect  opus");
    assert!(
        lines[1].starts_with("FAIL  reviewer   no model: no"),
        "{text}"
    );
    assert!(!text.contains('\u{1b}'), "{text}");
}
