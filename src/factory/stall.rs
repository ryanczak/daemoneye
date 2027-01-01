//! When the executor is stuck: rules over what its replies did, each of which
//! says once what is wrong, and ends the step when that did not help. The
//! limits are measured on 250 recorded runs of an executor (M55 phase 06).
//!
//! A change of the product's files is progress, however it was made. The phase
//! doc and the task list are not the product.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use async_trait::async_trait;

use crate::ai::{CallKind, PendingCall};
use crate::config::RepoConfig;
use crate::factory::checks::{Files, RUN_CHECKS, WithChecks};
use crate::factory::execute::WorkResult;
use crate::factory::facts::StallRule;
use crate::factory::role_loop::{RoleTools, StepEnd};
use crate::util::UnpoisonExt;

#[cfg(test)]
#[path = "stall_tests.rs"]
mod tests;

/// The same call with the same result, and no change since: so often until it
/// is told, and until the step ends. A good run has it two times, rarely three.
const SAME_TOLD: usize = 3;
const SAME_END: usize = 6;

/// Replies that changed one file while its errors did not fall. The most in a
/// good run was 11.
const NOT_FALLING_TOLD: usize = 6;
const NOT_FALLING_END: usize = 15;

/// Replies that only ran the checks, with no change since. The times in their
/// output differ, so none is the same call. Most good runs had 6 at most; one had
/// 24, 28 and 30, and came out of each (M55 phase 10).
const CHECKS_TOLD: usize = 10;
const CHECKS_END: usize = 45;

/// So often a count of errors that rose is a new start: code that parses again
/// shows errors that were there before. One that goes up and down is none.
const RISES: usize = 3;

/// So many of the last calls are told to who looks at the phase next.
const LAST_CALLS: usize = 12;
const CALL_CHARS: usize = 200;

/// What work that passed its checks is answered, once. The changed files follow.
const LOOK_AGAIN: &str = "\
The checks pass, and the work is not submitted yet. Read it once as its reviewer will. The \
reviewer sees the change and the text you submit, and nothing of this conversation.
1. Read the new code in the files below. For each function: what does it do with nothing, with \
one, with two, at a limit and one past it? Can it panic, delete or show something that it must not?
2. Go through the phase doc's `## Spec` and its acceptance criteria one by one. Is each there, and \
does a test fail when it is not?
3. What the doc asks you to show has to be in `summary` or `notes` itself: the command and the \
lines of its output, copied. \"See above\" shows the reviewer nothing.
4. Take out of your text each claim that you did not see for yourself, or check it now.
Put right what you find, add nothing that the doc does not ask for, and submit again.
You changed:
";

/// One call of a reply.
#[derive(Debug, Clone)]
pub struct Called {
    /// The call and its result, the same for the same ones.
    pub same_as: u64,
    /// `grep -n foo src/lib.rs`
    pub what: String,
    /// It ran the repository's checks: no progress, and a stall only when
    /// nothing else comes of it.
    pub is_check: bool,
}

/// What one reply did.
#[derive(Debug, Default)]
pub struct Did {
    pub calls: Vec<Called>,
    /// The files of the product that it changed, by any call.
    pub changed: Vec<String>,
    /// How many errors the quick check has after the change, when it ran.
    pub errors: Option<usize>,
}

/// What the rules say of a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    GoOn,
    /// For the executor.
    Tell(String),
    /// For who looks at the phase next.
    End(StallRule, String),
}

/// A file that is changed again and again.
struct Edited {
    replies: usize,
    fewest: usize,
    last: usize,
    /// How often the count rose and was taken as a new start.
    rises: usize,
}

/// The rules, over one step.
pub struct Rules {
    /// Replies without a change until the step ends. 0 is never.
    stall_replies: usize,
    unchanged: usize,
    /// Replies since the last change that only ran the checks.
    checked: usize,
    same: HashMap<u64, usize>,
    edited: HashMap<String, Edited>,
}

impl Rules {
    pub fn new(stall_replies: usize) -> Rules {
        Rules {
            stall_replies,
            unchanged: 0,
            checked: 0,
            same: HashMap::new(),
            edited: HashMap::new(),
        }
    }

    pub fn after(&mut self, did: &Did) -> Verdict {
        if did.changed.is_empty() {
            self.after_no_change(did)
        } else {
            self.unchanged = 0;
            self.checked = 0;
            self.same.clear();
            self.after_change(did)
        }
    }

    fn after_no_change(&mut self, did: &Did) -> Verdict {
        let mut tell = Vec::new();
        // The same call twice in one reply is not told apart from one.
        let mut of_the_reply = HashSet::new();
        for call in did.calls.iter().filter(|c| of_the_reply.insert(c.same_as)) {
            let times = self.same.entry(call.same_as).or_default();
            *times += 1;
            let said = format!(
                "the same call gave the same result {times} times, with no change of the code \
                 between them: {}",
                call.what
            );
            if *times >= SAME_END {
                return Verdict::End(StallRule::SameCall, said);
            }
            if *times == SAME_TOLD {
                tell.push(format!(
                    "You go round in a circle: {said}\nIt will say the same again. Use what it \
                     said, or look somewhere else."
                ));
            }
        }
        if !did.calls.is_empty() && did.calls.iter().all(|call| call.is_check) {
            return self.after_checks_alone(tell);
        }
        self.unchanged += 1;
        let (n, most) = (self.unchanged, self.stall_replies);
        if most > 0 && n >= most {
            let why = format!("{n} replies in a row changed no file of the product");
            return Verdict::End(StallRule::NoChange, why);
        }
        if most > 0 && n == most.div_ceil(2) {
            tell.push(format!(
                "Your last {n} replies changed no file but the phase doc, and at {most} the step \
                 ends. When you know enough for one change, make it now, however small. When the \
                 work is done, submit it. When something keeps you from it, submit `blocked` and \
                 say what."
            ));
        }
        say(tell)
    }

    fn after_checks_alone(&mut self, mut tell: Vec<String>) -> Verdict {
        self.checked += 1;
        let n = self.checked;
        if self.stall_replies > 0 && n >= CHECKS_END {
            let why = format!("{n} replies only ran the checks, with no change of the code");
            return Verdict::End(StallRule::NoChange, why);
        }
        if self.stall_replies > 0 && n == CHECKS_TOLD {
            tell.push(format!(
                "{n} of your replies only ran the checks, and no file changed since the first of \
                 them. At {CHECKS_END} the step ends. Another run will say the same. Read the \
                 code that the failing test goes through, and the test, and name the cause: is \
                 the code wrong, or does the test stand on something that the phase changes? Then \
                 change that. When something keeps you from it, submit `blocked` and say what."
            ));
        }
        say(tell)
    }

    fn after_change(&mut self, did: &Did) -> Verdict {
        let Some(errors) = did.errors else {
            return Verdict::GoOn;
        };
        if errors == 0 {
            self.edited.clear();
            return Verdict::GoOn;
        }
        let mut tell = Vec::new();
        for file in &did.changed {
            let edited = self.edited.entry(file.clone()).or_insert(Edited {
                replies: 0,
                fewest: errors,
                last: errors,
                rises: 0,
            });
            let is_new_start = errors > edited.last && edited.rises < RISES;
            edited.rises += usize::from(is_new_start);
            if errors < edited.fewest || is_new_start {
                edited.fewest = errors;
                edited.replies = 0;
            }
            edited.last = errors;
            edited.replies += 1;
            let said = format!(
                "`{file}` was changed in {} replies, and the check has no fewer errors than \
                 before",
                edited.replies
            );
            if edited.replies >= NOT_FALLING_END {
                return Verdict::End(StallRule::SameFile, said);
            }
            if edited.replies == NOT_FALLING_TOLD {
                tell.push(format!(
                    "This way does not lead there: {said}. Read the first error again with the \
                     code around it, and find its cause before the next change. You can also take \
                     your changes of this file back and do it another way."
                ));
            }
        }
        say(tell)
    }
}

fn say(all: Vec<String>) -> Verdict {
    match all.is_empty() {
        true => Verdict::GoOn,
        false => Verdict::Tell(all.join("\n\n")),
    }
}

/// What a refusal says without its numbers, and without the order of its lines:
/// the gates run again, take another time and can fail in another order.
fn without_numbers(said: &str) -> String {
    let plain = |line: &str| line.chars().filter(|c| !c.is_numeric()).collect();
    let mut lines: Vec<String> = said.lines().map(plain).collect();
    lines.sort_unstable();
    lines.join("\n")
}

/// The start of a gate's command that a run of it by hand has too: its program,
/// and what it is told to do. `RUST_LOG=x cargo test --all` is `cargo test`.
fn start_of(gate: &str) -> String {
    let mut words = gate
        .split_whitespace()
        .skip_while(|word| word.contains('='));
    let mut start: Vec<&str> = words.next().into_iter().collect();
    let rest: Vec<&str> = words.collect();
    if let Some(verb) = rest.iter().position(|word| !word.starts_with('-')) {
        start.extend(&rest[..=verb]);
    }
    start.join(" ")
}

#[derive(Default)]
struct State {
    /// The calls of the reply that runs now.
    calls: Vec<Called>,
    last_calls: VecDeque<String>,
    /// The files after the last reply, and all that there were. One that goes
    /// back to where it was made no progress.
    files: Option<String>,
    changed_at: Option<i64>,
    had: HashSet<String>,
    /// Each change of the files in this step, in order.
    changes: Vec<Change>,
    /// The last reply ran a command.
    ran: bool,
    /// What the last reply that something was wrong with was told.
    failure: Option<String>,
    /// It was asked to read its work again.
    looked: bool,
    stuck: Option<(StallRule, String)>,
}

/// What one reply changed.
struct Change {
    /// The files before it.
    before: String,
    names: Vec<String>,
}

/// The changes that are looked through for what a file was before.
const LOOK_BACK: usize = 40;

/// The executor's tools under the rules.
pub struct WithRules<'a> {
    inner: &'a dyn RoleTools,
    checks: &'a WithChecks<'a>,
    files: &'a dyn Files,
    config: &'a RepoConfig,
    /// The phase doc, as the files name it.
    doc: String,
    stall_replies: usize,
    rules: Mutex<Rules>,
    state: Mutex<State>,
}

impl<'a> WithRules<'a> {
    /// `inner` has `checks` in it. The files are as the step begins with them.
    pub async fn begin(
        inner: &'a dyn RoleTools,
        checks: &'a WithChecks<'a>,
        files: &'a dyn Files,
        config: &'a RepoConfig,
        doc: String,
        stall_replies: usize,
    ) -> Self {
        let now = files.now().await.ok();
        let state = State {
            had: now.iter().cloned().collect(),
            files: now,
            ..State::default()
        };
        WithRules {
            inner,
            checks,
            files,
            config,
            doc,
            stall_replies,
            rules: Mutex::new(Rules::new(stall_replies)),
            state: Mutex::new(state),
        }
    }

    fn note(&self, name: &str, call: String, what: &str, said: &str, is_check: bool) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        (name, call, said).hash(&mut hasher);
        let what: String = match what.trim() {
            "" => name.to_string(),
            what => what.chars().take(CALL_CHARS).collect(),
        };
        let mut state = self.state.lock().unwrap_or_log();
        if state.last_calls.len() == LAST_CALLS {
            state.last_calls.pop_front();
        }
        state.last_calls.push_back(what.clone());
        state.calls.push(Called {
            same_as: hasher.finish(),
            what,
            is_check,
        });
    }

    /// The first time that work is done, its executor is asked to read it as
    /// the reviewer will: green gates do not show a wrong edge case, nor a
    /// report of what nobody can see.
    async fn look_again(&self, end: &StepEnd) -> Option<String> {
        if !matches!(end, StepEnd::Work(WorkResult::Done { .. })) {
            return None;
        }
        let first = self.files.first().await.ok()?;
        let now = self.files.now().await.ok()?;
        let changed = self.files.changed(&first, &now).await.ok()?;
        let mut state = self.state.lock().unwrap_or_log();
        if changed.is_empty() || state.looked {
            return None;
        }
        state.looked = true;
        // It is asked to read, so what it read before does not end it.
        *self.rules.lock().unwrap_or_log() = Rules::new(self.stall_replies);
        let names: String = changed.iter().map(|name| format!("- `{name}`\n")).collect();
        Some(format!("{LOOK_AGAIN}{names}"))
    }

    /// What to tell when a command put files back to what they were before
    /// earlier changes: a `git checkout` that undoes one takes those before it
    /// along, and every check can still pass.
    async fn put_back(&self, names: &[String], now: &str) -> Option<String> {
        let (from, befores) = {
            let state = self.state.lock().unwrap_or_log();
            let from = state.changes.len().saturating_sub(LOOK_BACK);
            let befores = state.changes[from..].iter().map(|c| c.before.clone());
            (from, Vec::from_iter(befores))
        };
        let mut open = Vec::from_iter(names.iter().filter(|name| **name != self.doc));
        let mut told = Vec::new();
        for (at, before) in befores.iter().enumerate().rev() {
            if open.is_empty() {
                break;
            }
            let differ = self.files.changed(before, now).await.ok()?;
            open.retain(|name| {
                let is_as_before = !differ.contains(name);
                if is_as_before {
                    let state = self.state.lock().unwrap_or_log();
                    let since = state.changes[from + at..].iter();
                    let lost = since.filter(|c| c.names.contains(name)).count();
                    if lost > 0 {
                        told.push(format!("- `{name}`: your last {lost}"));
                    }
                }
                !is_as_before
            });
        }
        (!told.is_empty()).then(|| {
            format!(
                "A command put files back to what they were before, and these changes of yours \
                 are gone:\n{}\nIf that is more than you meant to undo, make the rest again.",
                told.join("\n")
            )
        })
    }

    /// The files of the product that the last reply changed, and what to tell
    /// of a change that it undid.
    async fn changed(&self) -> (Vec<String>, Option<String>) {
        let now = match self.files.now().await {
            Ok(now) => now,
            Err(e) => {
                // A stall that is not seen is better than one that is not there.
                log::warn!("cannot tell what the reply changed: {e}");
                return (Vec::new(), None);
            }
        };
        let (before, is_new, ran) = {
            let mut state = self.state.lock().unwrap_or_log();
            let before = state.files.replace(now.clone());
            let is_new = state.had.insert(now.clone());
            (before, is_new, std::mem::take(&mut state.ran))
        };
        let Some(before) = before.filter(|before| *before != now) else {
            return (Vec::new(), None);
        };
        let mut names = self.files.changed(&before, &now).await.unwrap_or_default();
        let told = match ran {
            true => self.put_back(&names, &now).await,
            false => None,
        };
        let change = Change {
            before,
            names: names.clone(),
        };
        self.state.lock().unwrap_or_log().changes.push(change);
        names.retain(|name| *name != self.doc && is_new);
        (names, told)
    }

    /// Whether the command is one of the gates, run by hand.
    fn is_gate(&self, command: &str) -> bool {
        self.config.gates().iter().any(|(_, gate)| {
            let start = start_of(gate);
            let is_part = |c: char| c.is_alphanumeric() || "-_./".contains(c);
            !start.is_empty()
                && command.match_indices(&start).any(|(at, _)| {
                    !command[..at].ends_with(is_part)
                        && !command[at + start.len()..].starts_with(is_part)
                })
        })
    }
}

fn joined<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let parts = Vec::from_iter(parts.into_iter().flatten());
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

#[async_trait]
impl RoleTools for WithRules<'_> {
    async fn run(&self, call: &PendingCall) -> String {
        let said = self.inner.run(call).await;
        let name = call.wire_name();
        let is_check = match &call.kind {
            CallKind::Foreground { cmd, .. } => {
                self.state.lock().unwrap_or_log().ran = true;
                self.is_gate(cmd)
            }
            _ => name == RUN_CHECKS,
        };
        let arguments = format!("{:?}", call.kind);
        self.note(name, arguments, &call.summary(), &said, is_check);
        said
    }

    fn refused(&self, call: &PendingCall, said: &str) {
        let arguments = format!("{:?}", call.kind);
        self.note(call.wire_name(), arguments, "", said, false);
    }

    async fn after_reply(&self) -> Option<String> {
        let said = self.inner.after_reply().await;
        let (changed, put_back) = self.changed().await;
        let errors = match changed.is_empty() {
            true => None,
            false => self.checks.errors().await,
        };
        let mut state = self.state.lock().unwrap_or_log();
        if !changed.is_empty() {
            state.changed_at = Some(chrono::Utc::now().timestamp());
        }
        let did = Did {
            calls: std::mem::take(&mut state.calls),
            changed,
            errors,
        };
        match errors {
            Some(0) => state.failure = None,
            Some(_) => state.failure = said.clone(),
            None => {}
        }
        let told = match self.rules.lock().unwrap_or_log().after(&did) {
            Verdict::GoOn => return joined([said, put_back]),
            Verdict::Tell(told) => told,
            Verdict::End(rule, why) => {
                let calls = Vec::from_iter(state.last_calls.iter().map(|c| format!("- {c}")));
                let mut why = format!("{why}\n\nIts last calls:\n{}", calls.join("\n"));
                if let Some(failure) = &state.failure {
                    why.push_str(&format!("\n\nThe last errors it was told of:\n{failure}"));
                }
                state.stuck = Some((rule, why));
                return said;
            }
        };
        log::info!("the executor is told that it is stuck: {told}");
        joined([said, put_back, Some(told)])
    }

    fn over(&self) -> Option<StepEnd> {
        let stuck = || self.state.lock().unwrap_or_log().stuck.clone();
        let ended = |(rule, why)| StepEnd::Stuck(rule, why);
        self.inner.over().or_else(|| stuck().map(ended))
    }

    fn changed_at(&self) -> Option<i64> {
        self.state.lock().unwrap_or_log().changed_at
    }

    async fn refuse_end(&self, end: &StepEnd) -> Option<String> {
        // What a blocked executor did is kept as well.
        if matches!(end, StepEnd::Work(_))
            && let Some(why) = self.files.misplaced().await
        {
            self.note("submit_work", String::new(), "submit_work", &why, false);
            return Some(why);
        }
        let Some(why) = self.inner.refuse_end(end).await else {
            return self.look_again(end).await;
        };
        // The same work submitted again is a circle as well.
        let same = without_numbers(&why);
        self.note("submit_work", String::new(), "submit_work", &same, false);
        Some(why)
    }
}
