use super::*;

fn tests(names: &[&str]) -> Option<Proof> {
    Some(Proof::Tests(names.iter().map(|n| n.to_string()).collect()))
}

fn run(command: &str) -> Option<Proof> {
    Some(Proof::Command(command.into()))
}

#[test]
fn each_criterion_names_its_check_at_its_end() {
    for (item, proof) in [
        ("It is so. Check: test `a_b`", tests(&["a_b"])),
        (
            "It is so. Check: tests `a_b` and `m::c`.",
            tests(&["a_b", "m::c"]),
        ),
        ("It is so. Check: run `grep -q x y`", run("grep -q x y")),
        ("It is so. Check: run ``echo `date` ``", run("echo `date`")),
        ("It is so. Check: gates", Some(Proof::Gates)),
        ("It is so. Check: Reviewer.", Some(Proof::Reviewer)),
        (
            "Says `Check: test` first. Check: reviewer",
            Some(Proof::Reviewer),
        ),
        ("It is so.", None),
        ("It is so. Check: test", None),
        ("It is so. Check: test `a", None),
        ("It is so. Check: run ` `", None),
        ("It is so. Check: somehow `x`", None),
        ("Test `a_b` passes.", None),
        // What would be passed over is not taken for looked at.
        ("Check: test `gone`. Check: run `true`", None),
        ("a. Check: test `gone` - b. Check: test `there`", None),
        ("Check: run `true` and `false`", None),
        ("Check: test `it_works` in `src/lib.rs`", None),
        ("Check: test `it_works` and run `true`", None),
        ("Check: gates and `true`", None),
        (
            "Check: run `grep -q 'Check: gates' docs/x`",
            run("grep -q 'Check: gates' docs/x"),
        ),
        ("Check: test `it_works()`", tests(&["it_works"])),
        ("Check: tests `a`, `b`, and `c`.", tests(&["a", "b", "c"])),
    ] {
        assert_eq!(proof_of(item), proof, "{item}");
    }
}

#[test]
fn the_items_of_the_section_are_the_criteria() {
    let doc = "# P\n\n- [ ] before\n\n## Acceptance criteria\n\nAll of these:\n\n- [ ] One goes\n  \
               on. Check: gates\n- [x] Two. Check: test `t`\n* Three\n\n  goes on\n\n```\n- [ ] in \
               code\n```\n- [ ]\n\n### More\n\n- Four. Check: reviewer\n\n## Update Log\n\n- [ ] \
               after\n";
    let found = criteria_of(doc);
    let texts: Vec<&str> = found.iter().map(|c| c.text.as_str()).collect();
    let all = [
        "One goes on. Check: gates",
        "Two. Check: test `t`",
        "Three goes on",
        "Four. Check: reviewer",
    ];
    assert_eq!(texts, all);
    assert_eq!(found[2].proof, None);
    assert_eq!(criteria_of("# P\n\n## Spec\n\n- a\n"), []);
    // A check that is somewhere else is not passed over.
    for (list, all, open) in [
        ("- A. Check: gates\n\n  - B. Check: run `false`\n", 1, 1),
        ("- A. Check: gates\nB. Check: run `false`\n", 1, 1),
        ("- A. Check: gates\n\nAlso B. Check: run `false`\n", 2, 0),
        ("- A. Check: gates\n\nAlso\nB, somehow. Check:\n", 2, 1),
        ("Also B. Check: run `false`.\n\n- A. Check: gates\n", 2, 0),
        ("- A. Check: gates\n\n### More\n\nB. Check: it.\n", 2, 1),
        (
            "1. A. Check: gates\n2) B. Check: gates\n+ C. Check: gates\n",
            3,
            0,
        ),
        // Words without one are only words, and the log is none of the doc's.
        (
            "All:\n\n- A. Check: gates\n\nRun it in\n  the root.\n",
            1,
            0,
        ),
        (
            "- A. Check: gates\n\n### Executor \u{2014} 2026-12-31 (factory executor, m)\n\n\
             Did it. Check: twice\n- one\n",
            1,
            0,
        ),
    ] {
        let found = criteria_of(&format!("## Acceptance criteria\n\n{list}"));
        let none = found.iter().filter(|c| c.proof.is_none()).count();
        assert_eq!((found.len(), none), (all, open), "{list}: {found:?}");
    }
}

/// What the architect is told to write is what is understood.
#[test]
fn the_form_that_is_asked_for_is_understood() {
    let doc = format!("## Acceptance criteria\n\n{HOW_TO_WRITE}");
    let found = criteria_of(&doc);
    assert_eq!(found.len(), 4);
    assert!(found.iter().all(|c| c.proof.is_some()), "{found:?}");
    let template = include_str!("../../assets/factory/WORKFLOW.md");
    let (_, template) = template
        .rsplit_once("```markdown")
        .expect("the phase doc's form");
    let (template, _) = template.split_once("\n```").expect("its end");
    let found = criteria_of(template);
    assert_eq!(found.len(), 3, "{template}");
    assert!(found.iter().all(|c| c.proof.is_some()), "{found:?}");
}

#[test]
fn a_draft_without_its_checks_goes_back() {
    let dir = tempfile::tempdir().expect("a directory");
    let write = |text: &str| std::fs::write(dir.path().join("p.md"), text).expect("write");
    let problem = || problem_with_draft(dir.path(), "p.md");
    assert!(problem().expect("no doc").contains("`p.md`"));
    write("# P\n\n## Acceptance criteria\n\nIt works.\n");
    assert!(problem().expect("no list").contains("has no list under"));
    write("## Acceptance criteria\n\n- [ ] Good. Check: reviewer\n- [ ] It works.\n");
    let said = problem().expect("one names none");
    assert!(said.contains("- It works.\n"), "{said}");
    assert!(said.contains("one check, at its end"), "{said}");
    assert!(!said.contains("- Good."), "{said}");
    assert!(said.contains("Check: test `<name>`"), "{said}");
    write("## Acceptance criteria\n\n- [ ] Good. Check: reviewer\n");
    assert_eq!(problem(), None);
}

#[test]
fn a_test_is_found_by_its_name_alone() {
    let log = "test a::tests::it_works ... ok\ntest it_is_slow ... ignored, needs a disk\n\
               test it_works_too::other ... ok\ntest it_panics - should panic ... ok\n\
               tests/test_a.py::test_b PASSED  [ 50%]\ntests/test_a.py::test_c[1-2] PASSED\n\
               --- PASS: TestX (0.00s)\n--- SKIP: TestY (0.00s)\n  ✓ adds two numbers (3 ms)\n\
               note: it_said is fine\nFooTest > bar() PASSED\n";
    for name in [
        "it_works",
        "tests::it_works",
        "it_panics",
        "test_b",
        "test_c",
        "TestX",
        "bar",
        "adds two numbers",
    ] {
        assert_eq!(named_in(log, name), Named::Passed, "{name}");
    }
    for name in ["it_is_slow", "TestY"] {
        assert_eq!(named_in(log, name), Named::Skipped, "{name}");
    }
    for name in ["works", "it_works_too", "it_said", "Test", "nope"] {
        assert_eq!(named_in(log, name), Named::Missing, "{name}");
    }
}

#[test]
fn the_code_has_a_test_without_what_a_tool_puts_before_it() {
    for (name, in_code) in [
        ("it_works", "it_works"),
        ("a::tests::it_works", "it_works"),
        ("tests/test_a.py::TestA::test_b", "test_b"),
        ("test_c[1-2]", "test_c"),
        ("TestX/empty_text", "TestX"),
        ("reads a/b", "reads a/b"),
    ] {
        assert_eq!(name_in_code(name), in_code, "{name}");
    }
}

/// Only then is a test that the log does not name one that did not run.
#[test]
fn some_tools_name_all_tests_that_passed() {
    let names = Regex::new(NAMES_A_TEST).expect("a pattern");
    let is = |log: &str| log.lines().any(|line| names.is_match(line));
    for log in [
        "test a::b ... ok",
        "--- PASS: TestX (0.00s)",
        "a.py::test_b PASSED [ 50%]",
        "[gw0] [ 50%] PASSED a.py::test_b",
    ] {
        assert!(is(log), "{log}");
    }
    for log in [
        "ok  \tx\t0.1s",
        "ALL TESTS PASSED",
        "[       OK ] Suite.Adds (0 ms)\n[  PASSED  ] 1 test.",
        "SKIPPED [1] test_a.py:9: no disk\n1 passed, 1 skipped in 0.1s",
        " \u{2713} src/a.test.ts (3 tests) 5ms",
        "running 3 tests\n...\ntest result: ok. 3 passed; 0 failed",
    ] {
        assert!(!is(log), "{log}");
    }
}
