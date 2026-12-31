//! The repository's checks while the executor works: the gates it asks for
//! with `run_checks`, and the format fix and the quick check that run after
//! each reply that changed a file. They run where the step's commands run.
//! What a check said is known for the files it saw, so it does not run again
//! on the same ones. Work is accepted as done only when all gates pass and
//! each acceptance criterion that names a check holds.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Instant;

use async_trait::async_trait;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai::{CallKind, PendingCall};
use crate::config::RepoConfig;
use crate::factory::criteria::{Criterion, NAMES_A_TEST, Named, Proof, named_in};
use crate::factory::execute::WorkResult;
use crate::factory::role_loop::{RoleTools, StepEnd};

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;

/// The tool that runs the gates.
pub const RUN_CHECKS: &str = "run_checks";

/// The most seconds that a check may take: what a gate has.
const LIMIT_SECS: u64 = 30 * 60;

/// An output of at most so many lines and bytes is shown whole. Of a longer
/// one, so many lines from its first error and from its end.
const WHOLE_LINES: usize = 120;
const WHOLE_BYTES: usize = 8_000;
const FIRST_LINES: usize = 60;
const LAST_LINES: usize = 40;
/// So much of its log is read of a check that was ended.
const ENDED_BYTES: usize = 40_000;
/// The most lines of a passed test gate.
const COUNT_LINES: usize = 20;
/// The most characters of a line.
const LINE_CHARS: usize = 400;

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// Its exit code, or `None` when it was ended.
    pub code: Option<i32>,
    /// `exit 1`, `timed out after 600 s`.
    pub end: String,
    /// Masked, and cut in its middle when it is long.
    pub output: String,
}

/// Where the checks run. An error means that the command did not run.
#[async_trait]
pub trait Shell: Send + Sync {
    async fn command(&self, command: &str, secs: u64) -> Result<Ran, String>;
}

/// What tells whether the files changed.
#[async_trait]
pub trait Files: Send + Sync {
    /// A name for the files as they are now: the same for the same files.
    async fn now(&self) -> Result<String, String>;
    /// The files that differ between two of those.
    async fn changed(&self, from: &str, to: &str) -> Result<Vec<String>, String>;
    /// The files that the step began with.
    async fn first(&self) -> Result<String, String>;
    /// Notes `files` as the ones to go back to.
    async fn keep(&self, files: &str) -> Result<(), String>;
    /// The last ones noted.
    async fn kept(&self) -> Result<Option<String>, String>;
    /// Makes the files those of `to`.
    async fn go_back(&self, to: &str) -> Result<(), String>;
}

/// The description and the schema of `run_checks`.
pub fn run_checks_schema() -> (&'static str, Value) {
    (
        "Run the repository's gates on the files as they are now, and get what failed. The driver \
         runs the same gates when the step ends. Without arguments it runs all of them. When \
         nothing changed since a gate ran, you get its result from then.",
        json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "checks": {
                    "type": "array",
                    "description": "The gates to run. All of them when it is left out.",
                    "items": {
                        "type": "string",
                        "enum": ["format", "build", "lint", "test"]
                    }
                },
                "filter": {
                    "type": "string",
                    "description": "Run only the tests with this name or this part of a name. It \
                                    goes with `test` alone."
                },
                "go_back": {
                    "type": "boolean",
                    "description": "Runs nothing: puts all the repository's files back to where \
                                    the quick check or the build last passed. For a way that led \
                                    nowhere, or files that a command threw away. What you did \
                                    since then is lost."
                }
            }
        }),
    )
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Args {
    checks: Option<Vec<String>>,
    filter: Option<String>,
    /// Answered before the rest is looked at.
    #[serde(rename = "go_back")]
    _go_back: Option<bool>,
}

/// One check.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Check {
    name: String,
    command: String,
    /// Its log is `~/checks/<log>.log`.
    log: String,
}

impl Check {
    fn new(name: &str, command: &str) -> Check {
        Check {
            name: name.to_string(),
            command: command.to_string(),
            log: name.to_string(),
        }
    }
}

/// The checks that a call asks for, in the order of the gates.
fn asked(config: &RepoConfig, args: &Value) -> Result<Vec<Check>, String> {
    let args: Args = match args {
        Value::Null => Args::default(),
        args => serde_json::from_value(args.clone()).map_err(|e| format!("{e}"))?,
    };
    let gates = config.gates();
    // A model that fills in every field.
    let named = args.checks.filter(|names| !names.is_empty());
    let filter = args.filter.filter(|f| !f.trim().is_empty());
    if let Some(unknown) = named
        .iter()
        .flatten()
        .find(|name| gates.iter().all(|(gate, _)| gate != name))
    {
        return Err(format!(
            "unknown check `{unknown}`: they are `format`, `build`, `lint` and `test`"
        ));
    }
    let wanted = |gate: &str| match (&named, &filter) {
        (Some(names), _) => names.iter().any(|name| name == gate),
        (None, Some(_)) => gate == "test",
        (None, None) => true,
    };
    let mut checks: Vec<Check> = gates
        .iter()
        .filter(|(name, _)| wanted(name))
        .map(|(name, command)| Check::new(name, command))
        .collect();
    if let Some(filter) = filter {
        let [test] = checks.as_mut_slice() else {
            return Err("`filter` goes with `test` alone".to_string());
        };
        if test.name != "test" {
            return Err("`filter` goes with `test` alone".to_string());
        }
        if config.filter.is_empty() {
            return Err(
                "this repository does not say how its tests are filtered ([gates] filter): run \
                 the one test with `run_terminal_command`"
                    .to_string(),
            );
        }
        let part = config.filter.replace("{}", &quoted(filter.trim()));
        test.command = format!("{} {part}", test.command);
        // The gate's own log stays that of all tests.
        test.log = "one-test".to_string();
    }
    Ok(checks)
}

/// What a check said.
#[derive(Debug, Clone)]
struct Said {
    passed: bool,
    text: String,
    /// The lines that tell of a failure.
    errors: usize,
    /// The check ran to its end: it says the same of the same files.
    whole: bool,
}

/// What a check said, and on which files.
struct Known {
    files: String,
    said: Said,
}

#[derive(Default)]
struct State {
    /// The files when the last reply was looked at.
    seen: Option<String>,
    /// A call since then can have changed a file.
    touched: bool,
    /// By command.
    known: HashMap<String, Known>,
    /// The setup commands ran well.
    is_set_up: bool,
    /// The files that the step began with.
    first: Option<String>,
    /// The files when the quick check or the build last passed.
    good: Option<String>,
}

/// The step's tools, with `run_checks` and with what runs after a reply.
pub struct WithChecks<'a> {
    config: &'a RepoConfig,
    inner: &'a dyn RoleTools,
    shell: &'a dyn Shell,
    files: &'a dyn Files,
    /// The phase's.
    criteria: Vec<Criterion>,
    state: tokio::sync::Mutex<State>,
}

impl<'a> WithChecks<'a> {
    pub fn new(
        config: &'a RepoConfig,
        inner: &'a dyn RoleTools,
        shell: &'a dyn Shell,
        files: &'a dyn Files,
    ) -> Self {
        WithChecks {
            config,
            inner,
            shell,
            files,
            criteria: Vec::new(),
            state: tokio::sync::Mutex::default(),
        }
    }

    /// The same, with the criteria that have to hold when the step ends.
    pub fn that_need(mut self, criteria: Vec<Criterion>) -> Self {
        self.criteria = criteria;
        self
    }

    /// Notes the files that the step begins with, and runs the repository's
    /// setup commands: the step's checkout is a new one. Gives what the
    /// executor has to know of it.
    pub async fn begin(&self) -> Option<String> {
        let mut state = self.state.lock().await;
        let said = self.set_up(&mut state).await.err();
        state.seen = self.files.now().await.ok();
        state.first = self.files.first().await.ok();
        state.good = self.files.kept().await.unwrap_or_else(|e| {
            log::warn!("the executor has no state to go back to: {e}");
            None
        });
        said
    }

    async fn set_up(&self, state: &mut State) -> Result<(), String> {
        if state.is_set_up {
            return Ok(());
        }
        for (at, command) in self.config.setup.iter().enumerate() {
            let setup = Check::new(&format!("setup-{}", at + 1), command);
            let said = self.run_one(&setup).await;
            if !said.passed {
                return Err(said.text);
            }
        }
        state.is_set_up = true;
        Ok(())
    }

    async fn run_one(&self, check: &Check) -> Said {
        let Check { name, command, log } = check;
        let start = Instant::now();
        let mut ran = match self.shell.command(&logged(log, command), LIMIT_SECS).await {
            Ok(ran) => ran,
            Err(e) => {
                return Said {
                    passed: false,
                    text: format!("{name} (`{command}`): it did not run: {e}\n"),
                    errors: 0,
                    whole: false,
                };
            }
        };
        let took = start.elapsed().as_secs_f64().ceil() as u64;
        if ran.code == Some(0) {
            return Said {
                passed: true,
                text: format!(
                    "{name} (`{command}`): passed in {took} s\n{}",
                    if name == "test" {
                        counts(&ran.output)
                    } else {
                        String::new()
                    }
                ),
                errors: 0,
                whole: true,
            };
        }
        if ran.code.is_none() && ran.output.trim().is_empty() {
            // It was ended before it could give its log.
            let end = format!("tail -c {ENDED_BYTES} ~/checks/{log}.log");
            if let Ok(log) = self.shell.command(&end, 60).await {
                ran.output = log.output;
            }
        }
        let shown = excerpt(&ran.output);
        let mut text = format!(
            "{name} (`{command}`): FAILED, {}, in {took} s\n{}\n",
            ran.end,
            shown.text.trim_end()
        );
        if shown.is_cut || ran.code.is_none() {
            text.push_str(&format!(
                "[All that it said is in `~/checks/{log}.log`: search it with a command.]\n"
            ));
        }
        Said {
            passed: false,
            text,
            errors: failures(&ran.output).max(1),
            whole: ran.code.is_some(),
        }
    }

    /// What `check` says of the files as they are: what it said of the same
    /// ones before, and `true`, or what it says now.
    async fn known_or_run(&self, state: &mut State, check: &Check) -> (Said, bool) {
        let before = self.files.now().await.ok();
        if let Some(known) = state.known.get(&check.command)
            && before.as_ref() == Some(&known.files)
        {
            let said = known.said.clone();
            self.note_good(state, check, &said, before).await;
            return (said, true);
        }
        let said = self.run_one(check).await;
        // A check can write a file, as a lock file. What it said is of those
        // files too, and they are no change of the executor's.
        let after = self.files.now().await.ok();
        if before.is_some() && state.seen == before {
            state.seen = after.clone();
        }
        self.note_good(state, check, &said, after.clone()).await;
        match after {
            Some(files) if said.whole => {
                let said = said.clone();
                let known = Known { files, said };
                state.known.insert(check.command.clone(), known);
            }
            _ => {
                state.known.remove(&check.command);
            }
        }
        (said, false)
    }

    /// Notes `files` when code that compiles was all that `check` wants.
    async fn note_good(
        &self,
        state: &mut State,
        check: &Check,
        said: &Said,
        files: Option<String>,
    ) {
        let compiles = [&self.config.check, &self.config.build].contains(&&check.command);
        let Some(files) = files.filter(|_| compiles && said.passed) else {
            return;
        };
        // Work that is thrown away compiles too.
        if [&state.good, &state.first].contains(&&Some(files.clone())) {
            return;
        }
        if let Err(e) = self.files.keep(&files).await {
            log::warn!("the state that passed is not noted: {e}");
        }
        state.good = Some(files);
    }

    async fn go_back(&self) -> String {
        let mut state = self.state.lock().await;
        let Some(good) = state.good.clone() else {
            return "Error: neither the quick check nor the build has passed in this step yet, so \
                    there is nothing to go back to."
                .to_string();
        };
        let before = self.files.now().await;
        if before.as_ref() == Ok(&good) {
            return "The files are as they were when the check last passed.".to_string();
        }
        if let Err(e) = self.files.go_back(&good).await {
            return format!("Error: the files could not all be put back: {e}");
        }
        state.touched = true;
        let names = match before {
            Ok(before) => self.files.changed(&before, &good).await,
            Err(e) => Err(e),
        };
        format!(
            "The files are as they were when the check last passed. That changed {}.",
            some_of(&names.unwrap_or_default())
        )
    }

    async fn run_checks(&self, args: &Value) -> String {
        if args["go_back"] == true {
            return self.go_back().await;
        }
        let checks = match asked(self.config, args) {
            Ok(checks) => checks,
            Err(e) => return format!("Error: {e}"),
        };
        let mut state = self.state.lock().await;
        self.run_all(&mut state, &checks).await.1
    }

    /// Runs `checks` in their order. Gives whether all passed, and the text.
    async fn run_all(&self, state: &mut State, checks: &[Check]) -> (bool, String) {
        if let Err(text) = self.set_up(state).await {
            let text = format!("No check ran, since the repository's setup failed.\n{text}");
            return (false, text);
        }
        let mut out = String::new();
        let (mut ran, mut from_before) = (0, 0);
        let (mut stopped, mut all_passed) = (false, true);
        for check in checks {
            if stopped {
                out.push_str(&format!("{}: not run\n", check.name));
                continue;
            }
            let (said, before) = self.known_or_run(state, check).await;
            all_passed &= said.passed;
            ran += 1;
            from_before += usize::from(before);
            out.push_str(&said.text);
            // Code that does not build fails the others as well. Code that is
            // only not formatted does not.
            stopped = !said.passed && check.name != "format";
        }
        let text = match from_before {
            0 => out,
            n if n == ran => format!(
                "Nothing changed since these checks ran, so they did not run again. They said:\n\
                 {out}"
            ),
            _ => format!(
                "Where nothing changed since a check ran, this is what it said then.\n{out}"
            ),
        };
        (all_passed, text)
    }

    /// What of the phase does not hold: a gate, or a criterion that names its
    /// check.
    async fn what_is_open(&self, state: &mut State) -> Option<String> {
        let gates: Vec<Check> = self
            .config
            .gates()
            .iter()
            .map(|(name, command)| Check::new(name, command))
            .collect();
        let (passed, text) = self.run_all(state, &gates).await;
        if !passed {
            return Some(format!("The gates do not all pass:\n{text}"));
        }
        let mut open = String::new();
        let mut tests: Vec<(&str, &str)> = Vec::new();
        for (at, criterion) in self.criteria.iter().enumerate() {
            match &criterion.proof {
                Some(Proof::Tests(names)) => {
                    tests.extend(names.iter().map(|name| (name.as_str(), &*criterion.text)));
                }
                Some(Proof::Command(command)) => {
                    let check = Check::new(&format!("criterion-{}", at + 1), command);
                    let (said, _) = self.known_or_run(state, &check).await;
                    if !said.passed {
                        open.push_str(&format!("- {}\n{}", criterion.text, said.text));
                    }
                }
                Some(Proof::Gates | Proof::Reviewer) | None => {}
            }
        }
        let names: Vec<&str> = tests.iter().map(|(name, _)| *name).collect();
        for ((name, text), problem) in tests.iter().zip(self.look_for(&names).await) {
            if let Some(problem) = problem {
                open.push_str(&format!("- {text}\n  `{name}`: {problem}\n"));
            }
        }
        (!open.is_empty()).then(|| format!("These acceptance criteria do not hold:\n{open}"))
    }

    /// What is wrong with each of the named tests, after the test gate passed.
    async fn look_for(&self, names: &[&str]) -> Vec<Option<String>> {
        if names.is_empty() {
            return Vec::new();
        }
        let words: String = names.iter().map(|n| format!(" -e {}", quoted(n))).collect();
        // The count of the lines that name a test comes first: a tool that
        // names none says nothing of these.
        let look = format!(
            "grep -cE {} ~/checks/test.log; grep -wF{words} ~/checks/test.log; true",
            quoted(NAMES_A_TEST)
        );
        let log = match self.shell.command(&look, 60).await {
            Ok(ran) => ran.output,
            Err(e) => return names.iter().map(|_| Some(e.clone())).collect(),
        };
        let (count, log) = log.split_once('\n').unwrap_or((&log, ""));
        let names_tests = count.trim() != "0";
        let mut problems = Vec::new();
        for name in names {
            problems.push(match named_in(log, name) {
                Named::Passed => None,
                Named::Skipped => Some("the test gate passed over it".to_string()),
                Named::Missing if names_tests => {
                    Some("the test gate ran no test of this name".to_string())
                }
                Named::Missing => self.is_in_code(name).await.err(),
            });
        }
        problems
    }

    /// Whether a file beside the docs has the name of the test.
    async fn is_in_code(&self, name: &str) -> Result<(), String> {
        let docs = quoted(&format!(":(top,exclude){}", self.config.docs_root));
        let look = format!(
            "git --no-pager grep -qwF --untracked -e {} -- ':(top)' {docs}",
            quoted(name)
        );
        match self.shell.command(&look, 60).await?.code {
            Some(0) => Ok(()),
            Some(1) => Err("no file has a test of this name".to_string()),
            _ => Err("it could not be looked for".to_string()),
        }
    }

    /// The format fix, when a file changed since the last look. `None` when
    /// none did, else what it did and, when it failed, what it said.
    async fn fix(&self, state: &mut State) -> Option<(String, Option<String>)> {
        if !std::mem::take(&mut state.touched) {
            return None;
        }
        let now = match self.files.now().await {
            Ok(now) => now,
            Err(e) => {
                log::warn!("no check after the reply: {e}");
                return None;
            }
        };
        if state.seen.as_ref() == Some(&now) {
            return None;
        }
        state.seen = Some(now.clone());
        let fix = &self.config.fix;
        if fix.is_empty() {
            return Some((String::new(), None));
        }
        let mut done = String::new();
        let said = self.run_one(&Check::new("fix", fix)).await;
        if let Ok(fixed) = self.files.now().await
            && fixed != now
        {
            let names = self.files.changed(&now, &fixed).await.unwrap_or_default();
            done = format!(
                "`{fix}` changed the format of {}. Your text of it from before may no longer \
                 match.\n",
                some_of(&names)
            );
            state.seen = Some(fixed);
        }
        Some((done, (!said.passed).then_some(said.text)))
    }

    /// The format fix and the quick check, when the reply changed a file.
    async fn after(&self) -> Option<String> {
        let mut state = self.state.lock().await;
        let (mut out, mut not_fixed) = self.fix(&mut state).await?;
        // A `git checkout .` or a `git stash` takes hours of work with it.
        if state.good.is_some() && state.seen.is_some() && state.seen == state.first {
            out.push_str(
                "All that you changed in this step is gone from the files. If you did not mean \
                 that, `run_checks` with `go_back` brings back what last passed the check.\n",
            );
        }
        let check = &self.config.check;
        if !check.is_empty() && !self.gates_said_it(&state) {
            let check = Check::new("check", check);
            let (said, _) = self.known_or_run(&mut state, &check).await;
            out.push_str(&said.text);
            if !said.passed {
                // Code that does not parse fails both, with the same words.
                not_fixed = None;
                out.push_str("If your change is not whole yet, go on with it.\n");
            }
        }
        out.extend(not_fixed);
        (!out.is_empty()).then(|| format!("[After this reply's changes]\n{}", out.trim_end()))
    }

    /// How many errors the quick check has on the files as they were after the
    /// last reply. `None` when it did not run on them.
    pub async fn errors(&self) -> Option<usize> {
        let state = self.state.lock().await;
        if self.gates_said_it(&state) {
            return Some(0);
        }
        let known = state.known.get(&self.config.check)?;
        (Some(&known.files) == state.seen.as_ref()).then_some(known.said.errors)
    }

    /// Whether the build and the lint gate passed on the files as they are.
    fn gates_said_it(&self, state: &State) -> bool {
        [&self.config.build, &self.config.lint].iter().all(|gate| {
            let known = state.known.get(*gate);
            known.is_some_and(|k| k.said.passed && Some(&k.files) == state.seen.as_ref())
        })
    }
}

#[async_trait]
impl RoleTools for WithChecks<'_> {
    async fn run(&self, call: &PendingCall) -> String {
        if call.wire_name() == RUN_CHECKS {
            let arguments = match &call.kind {
                CallKind::Mcp { arguments, .. } => arguments,
                _ => &Value::Null,
            };
            return self.run_checks(arguments).await;
        }
        let said = self.inner.run(call).await;
        if matches!(call.wire_name(), "edit_file" | "run_terminal_command") {
            self.state.lock().await.touched = true;
        }
        said
    }

    async fn after_reply(&self) -> Option<String> {
        self.after().await
    }

    fn over(&self) -> Option<StepEnd> {
        self.inner.over()
    }

    async fn refuse_end(&self, end: &StepEnd) -> Option<String> {
        if !matches!(end, StepEnd::Work(WorkResult::Done { .. })) {
            return self.inner.refuse_end(end).await;
        }
        let mut state = self.state.lock().await;
        // An edit of the same reply has its format fixed before the gates look.
        let fixed = self.fix(&mut state).await.unwrap_or_default().0;
        let open = self.what_is_open(&mut state).await?;
        Some(format!(
            "The phase is not done yet. {fixed}{}\nPut it right and submit again. When you \
             cannot, submit `blocked` and say why.",
            open.trim_end()
        ))
    }
}

/// `text` as one word of a shell command.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// `command` as the driver's gates run it, with its output in the check's log
/// as well.
fn logged(name: &str, command: &str) -> String {
    format!(
        "mkdir -p ~/checks && sh -c {} >~/checks/{name}.log 2>&1\n\
         code=$?; cat ~/checks/{name}.log; exit $code",
        quoted(command)
    )
}

/// At most three names of many.
fn some_of(names: &[String]) -> String {
    let shown: Vec<String> = names.iter().take(3).map(|n| format!("`{n}`")).collect();
    match names.len() {
        0 => "some files".to_string(),
        n if n > 3 => format!("{} and {} more", shown.join(", "), n - 3),
        _ => shown.join(", "),
    }
}

/// A line that tells of a failure, in the words of the usual tools.
static FAILURE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i:\b(errors?|fail|failed|failures?|panicked|fatal|undefined|traceback)\b)|\b[A-Z]\w*(Error|Exception)\b",
    )
    .ok()
});

/// A line that tells of something that went well: a test that passed, a
/// package that was built. A long output is mostly these.
static WELL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(\.\.\. (ok|ignored)|\bPASSED( +\[ *\d+%\])?)$|^\s*(--- PASS|=== RUN|ok  \t|Compiling |Checking |Downloaded |Downloading |Fresh )|\b(0 failed|0 errors|0 failures|no errors)\b",
    )
    .ok()
});

fn is_like(line: &str, pattern: &LazyLock<Option<Regex>>) -> bool {
    pattern.as_ref().is_some_and(|p| p.is_match(line))
}

fn failures(output: &str) -> usize {
    let tells = |line: &&str| is_like(line, &FAILURE) && !is_like(line, &WELL);
    output.lines().filter(tells).count()
}

/// A line that says how many tests ran.
static COUNT: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\b\d+ (passed|passing|tests?)\b").ok());

/// The last lines in which passed tests are counted, or else the end of what
/// they said. A filter that no test has is seen in it.
fn counts(output: &str) -> String {
    let lines = || output.lines().rev().filter(|line| !line.trim().is_empty());
    let mut told: Vec<&str> = lines().filter(|line| is_like(line, &COUNT)).collect();
    told.truncate(COUNT_LINES);
    if told.is_empty() {
        told = lines().take(3).collect();
    }
    told.iter()
        .rev()
        .map(|line| format!("  {}\n", line.chars().take(LINE_CHARS).collect::<String>()))
        .collect()
}

struct Excerpt {
    text: String,
    is_cut: bool,
}

/// What is shown of a failed check: all of a short output. Of a long one what
/// went well is left out, and when it is still long, what follows its first
/// failure and its end are shown.
fn excerpt(output: &str) -> Excerpt {
    let lines: Vec<&str> = output.lines().collect();
    if lines.len() <= WHOLE_LINES && output.len() <= WHOLE_BYTES {
        return Excerpt {
            text: output.to_string(),
            is_cut: false,
        };
    }
    let telling: Vec<String> = lines
        .iter()
        .filter(|line| !is_like(line, &WELL))
        .map(|line| match line.char_indices().nth(LINE_CHARS) {
            Some((end, _)) => format!("{}…", &line[..end]),
            None => line.to_string(),
        })
        .collect();
    let last = telling.len().saturating_sub(LAST_LINES);
    let first = telling.iter().position(|line| is_like(line, &FAILURE));
    let first = first.unwrap_or(last).min(last);
    let until = (first + FIRST_LINES).min(last);
    let mut parts = Vec::new();
    if telling.len() < lines.len() {
        let well = lines.len() - telling.len();
        parts.push(format!("[{well} lines of what went well are left out]"));
    }
    if first > 0 {
        parts.push(format!("[… {first} lines …]"));
    }
    parts.extend_from_slice(&telling[first..until]);
    if until < last {
        parts.push(format!("[… {} lines …]", last - until));
    }
    parts.extend_from_slice(&telling[last..]);
    Excerpt {
        text: parts.join("\n"),
        is_cut: true,
    }
}
