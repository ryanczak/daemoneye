use super::*;
use crate::ai::FileCall;
use crate::factory::checks::{Ran, Shell};

fn called(same_as: u64, is_check: bool) -> Called {
    Called {
        same_as,
        what: format!("call {same_as}"),
        is_check,
    }
}

/// Each run of the checks says another time, so no two are the same call.
#[test]
fn checks_alone_end_the_step_when_nothing_comes_of_them() {
    let run = |n: usize| Did {
        calls: vec![called(5000 + n as u64, true)],
        ..Did::default()
    };
    let mut rules = Rules::new(100);
    for n in 1..CHECKS_TOLD {
        assert_eq!(rules.after(&run(n)), Verdict::GoOn, "{n}");
    }
    let told = rules.after(&run(CHECKS_TOLD));
    assert!(
        matches!(&told, Verdict::Tell(t) if t.contains("only ran the checks")),
        "{told:?}"
    );
    // A look at the code does not start the count again. A change does.
    assert_eq!(rules.after(&looks(1)), Verdict::GoOn);
    for n in CHECKS_TOLD + 1..CHECKS_END {
        assert_eq!(rules.after(&run(n)), Verdict::GoOn, "{n}");
    }
    let changed = Did {
        changed: vec!["a".into()],
        ..Did::default()
    };
    assert_eq!(rules.after(&changed), Verdict::GoOn);
    let mut last = Verdict::GoOn;
    for n in 1..=CHECKS_END {
        assert!(!matches!(last, Verdict::End(..)), "{n}");
        last = rules.after(&run(n));
    }
    assert!(
        matches!(last, Verdict::End(StallRule::NoChange, _)),
        "{last:?}"
    );
    // A run of phase 10 had 30 of them, and came to green gates.
    let mut recorded = Rules::new(100);
    assert!((0..30).all(|n| !matches!(recorded.after(&run(n)), Verdict::End(..))));
    let mut off = Rules::new(0);
    assert!((0..60).all(|n| off.after(&run(n)) == Verdict::GoOn));
}

/// A reply with one call that no other has.
fn looks(n: usize) -> Did {
    Did {
        calls: vec![called(1000 + n as u64, false)],
        ..Did::default()
    }
}

fn changes(file: &str, errors: Option<usize>) -> Did {
    Did {
        changed: vec![file.into()],
        errors,
        ..Did::default()
    }
}

/// The numbers of the replies, from 1, that were told something or that ended
/// the step.
fn verdicts(
    rules: &mut Rules,
    replies: impl IntoIterator<Item = Did>,
) -> (Vec<usize>, Option<usize>) {
    let mut told = Vec::new();
    for (n, did) in replies.into_iter().enumerate() {
        match rules.after(&did) {
            Verdict::GoOn => {}
            Verdict::Tell(_) => told.push(n + 1),
            Verdict::End(..) => return (told, Some(n + 1)),
        }
    }
    (told, None)
}

#[test]
fn a_circle_of_the_same_calls_is_told_and_then_ended() {
    let same = || Did {
        calls: vec![called(1, false)],
        ..Did::default()
    };
    let mut rules = Rules::new(0);
    assert_eq!(
        verdicts(&mut rules, (0..9).map(|_| same())),
        (vec![3], Some(6))
    );
    // Others between them are no way out, and neither is a check.
    let mut rules = Rules::new(0);
    let between = (0..12).map(|n| if n % 2 == 0 { same() } else { looks(n) });
    assert_eq!(verdicts(&mut rules, between), (vec![5], Some(11)));
    let check = || Did {
        calls: vec![called(1, true)],
        ..Did::default()
    };
    let mut rules = Rules::new(0);
    assert_eq!(
        verdicts(&mut rules, (0..9).map(|_| check())),
        (vec![3], Some(6))
    );
    // So often in one reply is once: it was not told yet.
    let at_once = || Did {
        calls: (0..6).map(|_| called(1, false)).collect(),
        ..Did::default()
    };
    let mut rules = Rules::new(0);
    assert_eq!(
        verdicts(&mut rules, (0..9).map(|_| at_once())),
        (vec![3], Some(6))
    );
    // After a change the same call can say something else.
    let mut rules = Rules::new(0);
    let changing = (0..30).map(|n| match n % 3 {
        2 => changes("a.rs", None),
        _ => same(),
    });
    assert_eq!(verdicts(&mut rules, changing), (vec![], None));
}

#[test]
fn many_replies_without_a_change_are_told_and_then_ended() {
    assert_eq!(
        verdicts(&mut Rules::new(10), (0..20).map(looks)),
        (vec![5], Some(10))
    );
    assert_eq!(
        verdicts(&mut Rules::new(0), (0..500).map(looks)),
        (vec![], None)
    );
    // A change begins the count again, and is told again.
    let with_a_change = (0..20).map(|n| match n {
        7 => changes("a.rs", None),
        _ => looks(n),
    });
    assert_eq!(
        verdicts(&mut Rules::new(10), with_a_change),
        (vec![5, 13], Some(18))
    );
    // A reply without a call that is known counts.
    let nothing = (0..20).map(|_| Did::default());
    assert_eq!(verdicts(&mut Rules::new(10), nothing), (vec![5], Some(10)));
    // A reply that only ran checks does not count.
    let with_checks = (0..20).map(|n| match n % 2 {
        0 => looks(n),
        _ => Did {
            calls: vec![called(n as u64, true)],
            ..Did::default()
        },
    });
    assert_eq!(
        verdicts(&mut Rules::new(10), with_checks),
        (vec![9], Some(19))
    );
}

#[test]
fn a_file_whose_errors_do_not_fall_is_told_and_then_ended() {
    let no_fewer = (0..20).map(|_| changes("a.rs", Some(3)));
    assert_eq!(
        verdicts(&mut Rules::new(100), no_fewer),
        (vec![6], Some(15))
    );
    // Up and down is no progress, though each rise can be a new start.
    let up_and_down = (0..40).map(|n| changes("a.rs", Some(3 + n % 2)));
    assert_eq!(
        verdicts(&mut Rules::new(100), up_and_down),
        (vec![12], Some(21))
    );
    // Code that parses again shows what was wrong before.
    let parses = [1].into_iter().chain((2..=40).rev());
    let parses = parses.map(|errors| changes("a.rs", Some(errors)));
    assert_eq!(verdicts(&mut Rules::new(100), parses), (vec![], None));
    // Fewer errors begin it again, and so does none.
    let slowly = (0..40).map(|n| changes("a.rs", Some(20 - n / 5)));
    assert_eq!(verdicts(&mut Rules::new(100), slowly), (vec![], None));
    let now_and_then_none = (0..40).map(|n| changes("a.rs", Some((n % 5).min(1))));
    assert_eq!(
        verdicts(&mut Rules::new(100), now_and_then_none),
        (vec![], None)
    );
    // A change through many files has errors for long.
    let many = (0..40).map(|n| changes(&format!("{}.rs", n % 10), Some(9)));
    assert_eq!(verdicts(&mut Rules::new(100), many), (vec![], None));
}

/// A checkout whose files are one word. A command that begins with `write` puts
/// its second word there, and the check has as many errors as that word's end
/// says.
struct World(Mutex<String>);

#[async_trait]
impl Files for World {
    async fn now(&self) -> Result<String, String> {
        Ok(self.0.lock().unwrap().clone())
    }

    async fn changed(&self, _: &str, to: &str) -> Result<Vec<String>, String> {
        Ok(vec![
            if to.starts_with("doc") {
                "docs/phase-01.md"
            } else {
                "a.rs"
            }
            .into(),
        ])
    }

    async fn first(&self) -> Result<String, String> {
        Ok("begin".into())
    }

    async fn keep(&self, _: &str) -> Result<(), String> {
        Ok(())
    }

    async fn kept(&self) -> Result<Option<String>, String> {
        Ok(None)
    }

    async fn go_back(&self, _: &str) -> Result<(), String> {
        Err("not asked".into())
    }
}

#[async_trait]
impl Shell for World {
    async fn command(&self, command: &str, _: u64) -> Result<Ran, String> {
        let errors: usize = match command.contains("cargo check") {
            true => self
                .0
                .lock()
                .unwrap()
                .chars()
                .last()
                .and_then(|c| c.to_digit(10)),
            false => None,
        }
        .unwrap_or(0) as usize;
        Ok(Ran {
            code: Some(i32::from(errors > 0)),
            end: "exit 1".into(),
            output: "error: it is wrong\n".repeat(errors),
        })
    }
}

#[async_trait]
impl RoleTools for World {
    async fn run(&self, call: &PendingCall) -> String {
        if let CallKind::Foreground { cmd, .. } = &call.kind
            && let Some(word) = cmd.strip_prefix("write ")
        {
            *self.0.lock().unwrap() = word.into();
        }
        "ok".into()
    }
}

/// A checkout that never changes, whose check is red and takes longer each time.
struct Red(Mutex<usize>);

#[async_trait]
impl RoleTools for Red {
    async fn run(&self, _: &PendingCall) -> String {
        "ok".into()
    }
}

#[async_trait]
impl Shell for Red {
    async fn command(&self, command: &str, _: u64) -> Result<Ran, String> {
        let is_red = command.contains("cargo check");
        let mut n = self.0.lock().unwrap();
        *n += usize::from(is_red);
        Ok(Ran {
            code: Some(i32::from(is_red)),
            end: "exit 1".into(),
            output: match *n % 2 {
                0 => format!("error: it is wrong\nerror: b\nfinished in {n}.5 s\n"),
                _ => format!("error: b\nerror: it is wrong\nfinished in {n}.5 s\n"),
            },
        })
    }
}

fn command(cmd: &str) -> PendingCall {
    PendingCall {
        id: "1".into(),
        thought_signature: None,
        kind: CallKind::Foreground {
            cmd: cmd.into(),
            shell: None,
            host: None,
            timeout_secs: None,
            interactive: false,
        },
    }
}

fn read(path: &str) -> PendingCall {
    PendingCall {
        kind: CallKind::File(FileCall::ReadFile {
            path: path.into(),
            offset: None,
            limit: None,
            pattern: None,
            host: None,
        }),
        ..command("")
    }
}

/// What the replies, of one call each, were told, and what ended them.
async fn told(
    calls: Vec<PendingCall>,
    stall_replies: usize,
) -> (Vec<Option<String>>, Option<String>) {
    let config = crate::config::resolve_factory_repo("preset = \"rust\"\n").expect("a config");
    let world = World(Mutex::new("begin".into()));
    let checks = WithChecks::new(&config, &world, &world, &world);
    checks.begin().await;
    let doc = "docs/phase-01.md".to_string();
    let rules = WithRules::begin(&checks, &checks, &world, &config, doc, stall_replies).await;
    let mut said = Vec::new();
    for call in calls {
        rules.run(&call).await;
        said.push(rules.after_reply().await);
        if let Some(StepEnd::Stuck(_, why)) = rules.over() {
            return (said, Some(why));
        }
    }
    (said, None)
}

#[tokio::test]
async fn a_command_that_changes_the_product_is_progress() {
    // Each is a new state of the product.
    let writes = (0..12).map(|n| command(&format!("write v{n}x"))).collect();
    let (_, end) = told(writes, 4).await;
    assert_eq!(end, None);
    // The phase doc is not, nor is going back to what was there.
    for words in [
        ["doc1x", "doc2x", "doc3x", "doc4x"],
        ["v1x", "begin", "v1x", "begin"],
    ] {
        let mut calls: Vec<_> = words
            .iter()
            .map(|w| command(&format!("write {w}")))
            .collect();
        calls.extend((0..2).map(|n| read(&format!("{n}.rs"))));
        let (said, end) = told(calls, 5).await;
        let end = end.expect("it is no progress");
        assert!(
            end.starts_with("5 replies in a row changed no file"),
            "{end}"
        );
        let hint = said
            .iter()
            .flatten()
            .find(|t| t.contains("submit `blocked`"));
        assert!(hint.is_some(), "{said:?}");
    }
}

#[tokio::test]
async fn a_gate_run_by_hand_is_no_stall() {
    let by_hand = (0..12).map(|n| command(&format!("cd . && cargo test n{n}")));
    let (_, end) = told(by_hand.collect(), 4).await;
    assert_eq!(end, None);
}

#[tokio::test]
async fn who_looks_next_learns_the_last_errors_and_calls() {
    let mut calls: Vec<_> = (0..15).map(|n| command(&format!("write v{n}y2"))).collect();
    calls.insert(3, read("why.rs"));
    let (said, end) = told(calls, 100).await;
    let end = end.expect("the errors do not fall");
    for part in [
        "`a.rs` was changed in 15 replies",
        "- \"write v14y2\"",
        "The last errors it was told of:",
        "error: it is wrong",
    ] {
        assert!(end.contains(part), "{part}: {end}");
    }
    assert!(!end.contains("write v0y2"), "only the last ones: {end}");
    let told = said[6].as_deref().unwrap_or_default();
    // The errors first, then what to do about them.
    let (errors, hint) = (
        told.find("FAILED"),
        told.find("This way does not lead there"),
    );
    assert!(errors.is_some() && errors < hint, "{told}");
}

/// The recorded runs of an executor under these rules. On demand:
/// `DAEMONEYE_STALL_REPLAY` names a file with one run a line.
#[test]
#[ignore = "needs DAEMONEYE_STALL_REPLAY"]
fn the_recorded_runs() {
    #[derive(serde::Deserialize)]
    struct Reply {
        calls: Vec<(u64, bool)>,
        changed: Vec<String>,
        errors: Option<usize>,
    }
    #[derive(serde::Deserialize)]
    struct Recorded {
        name: String,
        end: String,
        replies: Vec<Reply>,
    }
    let path = std::env::var("DAEMONEYE_STALL_REPLAY").expect("the file");
    let text = std::fs::read_to_string(path).expect("read");
    let mut sums: std::collections::BTreeMap<String, [usize; 3]> = Default::default();
    for line in text.lines() {
        let run: Recorded = serde_json::from_str(line).expect("a run");
        let (mut rules, of) = (Rules::new(100), run.replies.len());
        let sum = sums.entry(run.end.clone()).or_default();
        sum[0] += 1;
        let mut was_told = false;
        for (at, reply) in run.replies.into_iter().enumerate() {
            let did = Did {
                calls: reply.calls.iter().map(|(h, c)| called(*h, *c)).collect(),
                changed: reply.changed,
                errors: reply.errors,
            };
            match rules.after(&did) {
                Verdict::GoOn => {}
                Verdict::Tell(_) => was_told = true,
                Verdict::End(_, why) => {
                    println!(
                        "{} ({}): ended at {} of {of}: {why}",
                        run.name,
                        run.end,
                        at + 1
                    );
                    sum[2] += 1;
                    break;
                }
            }
        }
        sum[1] += usize::from(was_told);
    }
    for (end, [all, told, ended]) in sums {
        println!("{end}: {all} runs, {told} told, {ended} ended");
    }
}

/// Each has something to say, and both are said.
#[test]
fn two_rules_speak_in_the_same_reply() {
    let same = Did {
        calls: vec![called(1, false)],
        ..Did::default()
    };
    let mut rules = Rules::new(6);
    assert_eq!(rules.after(&same), Verdict::GoOn);
    assert_eq!(rules.after(&same), Verdict::GoOn);
    let Verdict::Tell(told) = rules.after(&same) else {
        panic!("both speak at the third");
    };
    for part in ["round in a circle", "changed no file but the phase doc"] {
        assert!(told.contains(part), "{part} in {told}");
    }
}

#[test]
fn a_gate_is_known_by_its_start() {
    for (gate, start) in [
        ("pytest", "pytest"),
        ("cargo test --all", "cargo test"),
        ("RUST_LOG=x cargo --locked test", "cargo --locked test"),
        ("python -m pytest -q", "python -m pytest"),
        ("", ""),
    ] {
        assert_eq!(start_of(gate), start, "{gate}");
    }
}

/// The tools of a step under the rules, for `config`.
async fn with_rules<T>(
    config: &str,
    stall: usize,
    does: impl AsyncFnOnce(&WithRules<'_>) -> T,
) -> T {
    let config = crate::config::resolve_factory_repo(config).expect("a config");
    let world = World(Mutex::new("begin".into()));
    let checks = WithChecks::new(&config, &world, &world, &world);
    checks.begin().await;
    let doc = "docs/phase-01.md".to_string();
    let rules = WithRules::begin(&checks, &checks, &world, &config, doc, stall).await;
    does(&rules).await
}

#[tokio::test]
async fn a_gate_of_one_word_run_by_hand_is_no_stall() {
    with_rules("preset = \"python\"\n", 4, async |rules| {
        for n in 0..12 {
            rules
                .run(&command(&format!("pytest tests/test_{n}.py")))
                .await;
            rules.after_reply().await;
        }
        assert!(rules.over().is_none());
        for n in 0..4 {
            rules.run(&command(&format!("cat pytest.ini{n}"))).await;
            rules.after_reply().await;
        }
        assert!(rules.over().is_some(), "that is no gate");
    })
    .await;
}

fn mcp(name: &str, arguments: serde_json::Value) -> PendingCall {
    PendingCall {
        kind: CallKind::Mcp {
            name: name.into(),
            arguments,
        },
        ..command("")
    }
}

/// The repository's checks do not count as a stall, and have a limit of their
/// own.
#[tokio::test]
async fn calls_that_do_nothing_are_a_circle_too() {
    let list = || mcp("update_tasks", serde_json::json!({}));
    let checks = |n: usize| {
        mcp(
            RUN_CHECKS,
            serde_json::json!({"checks": ["test"], "filter": n.to_string()}),
        )
    };
    let ended = async |stall: usize, reply: &dyn Fn(usize) -> PendingCall, refused: bool| {
        with_rules("preset = \"rust\"\n", stall, async |rules| {
            for n in 0..60 {
                match refused {
                    true => rules.refused(&reply(n), "it is not available"),
                    false => drop(rules.run(&reply(n)).await),
                }
                rules.after_reply().await;
                if rules.over().is_some() {
                    return Some(n + 1);
                }
            }
            None
        })
        .await
    };
    assert_eq!(ended(100, &|_| list(), false).await, Some(6));
    assert_eq!(ended(100, &|_| list(), true).await, Some(6));
    assert_eq!(ended(8, &|n| mcp("no_tool", n.into()), true).await, Some(8));
    assert_eq!(ended(8, &checks, false).await, Some(CHECKS_END));
}

/// It is asked to read its work, and reading changes nothing.
#[tokio::test]
async fn a_last_look_has_the_replies_it_needs() {
    let gates = "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\n\
                 lint = \"true\"\ntest = \"true\"\n";
    let done = StepEnd::Work(crate::factory::execute::WorkResult::Done {
        summary: "s".into(),
        notes: None,
    });
    with_rules(gates, 4, async |rules| {
        for n in 0..3 {
            rules.run(&command(&format!("cat {n}.rs"))).await;
            rules.after_reply().await;
        }
        let said = rules.refuse_end(&done).await.expect("it looks again");
        assert!(said.contains("Read it once as its reviewer will"), "{said}");
        for n in 3..5 {
            rules.after_reply().await;
            assert!(rules.over().is_none(), "at {n}");
            rules.run(&command(&format!("cat {n}.rs"))).await;
        }
        assert!(rules.refuse_end(&done).await.is_none());
    })
    .await;
}

/// The gates run again for each, and take another time.
#[tokio::test]
async fn work_that_is_refused_again_and_again_ends_the_step() {
    let done = StepEnd::Work(crate::factory::execute::WorkResult::Done {
        summary: "s".into(),
        notes: None,
    });
    let gates = "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"cargo check\"\n\
                 lint = \"true\"\ntest = \"true\"\n";
    let world = Red(Mutex::new(0));
    let config = crate::config::resolve_factory_repo(gates).expect("a config");
    let files = World(Mutex::new("begin".into()));
    let checks = WithChecks::new(&config, &world, &world, &files);
    checks.begin().await;
    let rules = WithRules::begin(&checks, &checks, &files, &config, "d".into(), 100).await;
    // The first says nothing of what it knows from before.
    for n in 1..=7 {
        assert!(rules.over().is_none(), "at {n}");
        let said = rules.refuse_end(&done).await.expect("it is red");
        assert!(said.contains(&format!("in {n}.5 s")), "{said}");
        rules.after_reply().await;
    }
    assert!(rules.over().is_some());
}
