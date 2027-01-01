//! The host gate runner: setup and the four gates against one commit, in a
//! fresh detached checkout, with a throwaway `HOME` and a cleared environment.

use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::config::RepoConfig;
use crate::factory::workspace::{add_checkout, remove_checkout};

pub(crate) const DEFAULT_GATE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const TAIL_LINES: usize = 40;

/// The knobs a test or caller may set; production uses the daemon's own
/// environment as the base and the default timeout.
pub struct GateOptions {
    /// The environment the gate environment is taken from. Defaults to the
    /// daemon's own.
    pub base_env: Vec<(String, String)>,
    /// Each gate's wall-clock ceiling.
    pub timeout: Duration,
    /// Set last, over everything the runner itself names.
    pub extra_env: Vec<(String, String)>,
}

impl Default for GateOptions {
    fn default() -> Self {
        Self {
            base_env: text_env(std::env::vars_os()),
            timeout: DEFAULT_GATE_TIMEOUT,
            extra_env: Vec::new(),
        }
    }
}

/// The variables of an environment that are text. One that is not is left
/// out: `std::env::vars` would panic on it.
pub fn text_env(
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Vec<(String, String)> {
    vars.filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// How one gate ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOutcome {
    Passed,
    Failed(i32),
    TimedOut,
    SpawnError(String),
}

impl std::fmt::Display for GateOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GateOutcome::Passed => write!(f, "passed"),
            GateOutcome::Failed(code) => write!(f, "failed({code})"),
            GateOutcome::TimedOut => write!(f, "timed_out"),
            GateOutcome::SpawnError(msg) => write!(f, "spawn_error({msg})"),
        }
    }
}

/// One gate's record.
#[derive(Debug, Clone)]
pub struct GateRun {
    pub name: String,
    pub command: String,
    pub outcome: GateOutcome,
    pub duration: Duration,
    pub log: PathBuf,
    pub tail: String,
}

/// The whole run's gate verdict.
#[derive(Debug, Clone)]
pub struct GateReport {
    pub passed: bool,
    pub gates: Vec<GateRun>,
}

impl GateReport {
    /// One line per gate, then the first failing gate's tail.
    pub fn summary(&self) -> String {
        let mut lines: Vec<String> = self
            .gates
            .iter()
            .map(|g| format!("{}: {}", g.name, g.outcome))
            .collect();
        if let Some(failed) = self
            .gates
            .iter()
            .find(|g| !matches!(g.outcome, GateOutcome::Passed))
        {
            lines.push(failed.tail.clone());
        }
        lines.join("\n")
    }
}

/// Run the repo's setup commands and its four gates against `commit`.
///
/// The `Err` case is only for a checkout that cannot be made; a failing gate
/// is a report, not an error.
pub fn run_gates(
    repo: &Path,
    commit: &str,
    config: &RepoConfig,
    work: &Path,
    opts: &GateOptions,
) -> Result<GateReport, String> {
    let checkout = work.join("checkout");
    let home = work.join("home");
    let logs = work.join("logs");
    std::fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    make_step_home(&home, &opts.base_env).map_err(|e| e.to_string())?;
    let report = add_checkout(repo, &checkout, commit)
        .and_then(|()| run_all(config, &checkout, &home, &logs, opts));
    let _ = remove_checkout(repo, &checkout);
    let _ = std::fs::remove_dir_all(&home);
    report
}

/// The names and commands of a gate run, in order: the setup commands, then
/// the four gates.
pub fn gate_steps(config: &RepoConfig) -> Vec<(String, String)> {
    let setup = config.setup.iter().enumerate();
    let mut steps: Vec<(String, String)> = setup
        .map(|(i, c)| (format!("setup-{}", i + 1), c.clone()))
        .collect();
    for (name, command) in [
        ("format", &config.format),
        ("build", &config.build),
        ("lint", &config.lint),
        ("test", &config.test),
    ] {
        steps.push((name.to_string(), command.clone()));
    }
    steps
}

fn run_all(
    config: &RepoConfig,
    checkout: &Path,
    home: &Path,
    logs: &Path,
    opts: &GateOptions,
) -> Result<GateReport, String> {
    let env = gate_env(&opts.base_env, home, checkout, &opts.extra_env);
    let mut gates = Vec::new();
    let mut passed = true;
    for (index, (name, command)) in gate_steps(config).iter().enumerate() {
        let log = gate_log(logs, index, name);
        let (outcome, duration) = run_one(command, checkout, &env, &log, opts.timeout);
        let text = match &outcome {
            GateOutcome::SpawnError(msg) => msg.clone(),
            _ => String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).into_owned(),
        };
        let tail = gate_tail(&text);
        if !matches!(outcome, GateOutcome::Passed) {
            passed = false;
        }
        gates.push(GateRun {
            name: name.clone(),
            command: command.clone(),
            outcome: outcome.clone(),
            duration,
            log,
            tail,
        });
        if !passed {
            break;
        }
    }
    Ok(GateReport { passed, gates })
}

fn run_one(
    command: &str,
    checkout: &Path,
    env: &[(String, String)],
    log_path: &Path,
    timeout: Duration,
) -> (GateOutcome, Duration) {
    let mut cmd = Command::new("nice");
    cmd.arg("-n").arg("10").arg("sh").arg("-c").arg(command);
    cmd.current_dir(checkout);
    cmd.env_clear();
    for (k, v) in env {
        cmd.env(k, v);
    }
    let start = std::time::Instant::now();
    match crate::process::bounded_output_with(&mut cmd, timeout) {
        Ok(out) => {
            let duration = start.elapsed();
            let mut combined = out.stdout.clone();
            combined.extend_from_slice(&out.stderr);
            if let Err(e) = std::fs::write(log_path, &combined) {
                return (GateOutcome::SpawnError(e.to_string()), duration);
            }
            match (out.status.code(), out.status.signal()) {
                (Some(0), _) => (GateOutcome::Passed, duration),
                (Some(code), _) => (GateOutcome::Failed(code), duration),
                // A signal kill (an OOM kill, a segfault) reads as the
                // shell's 128 + signal, and its tail stays the log's.
                (None, Some(sig)) => (GateOutcome::Failed(128 + sig), duration),
                (None, None) => (
                    GateOutcome::SpawnError("ended with no exit code or signal".to_string()),
                    duration,
                ),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            // The bounded runner discards a timed-out command's output; the
            // log still exists and says so.
            let note = format!(
                "timed out after {} s; the command's process group was killed and its output discarded\n",
                timeout.as_secs()
            );
            let _ = std::fs::write(log_path, note);
            (GateOutcome::TimedOut, start.elapsed())
        }
        Err(e) => (GateOutcome::SpawnError(e.to_string()), start.elapsed()),
    }
}

/// The real cargo directory a base environment points at: its `CARGO_HOME`,
/// else `.cargo` under its `HOME`, and only when that directory exists. A
/// relative path is not taken: the links to it would resolve elsewhere.
fn real_cargo_home(base: &[(String, String)]) -> Option<PathBuf> {
    let get = |name: &str| base.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    if let Some(home) = get("CARGO_HOME") {
        let path = PathBuf::from(&home);
        if path.is_absolute() && path.is_dir() {
            return Some(path);
        }
    }
    let path = Path::new(&get("HOME")?).join(".cargo");
    (path.is_absolute() && path.is_dir()).then_some(path)
}

/// The settings that keep every registry login out of a command run in
/// `cwd`. Cargo reads `.cargo/config.toml` from `cwd` and each directory
/// above it, whatever `CARGO_HOME` says, so a checkout under the person's
/// home still finds theirs. For crates.io and each registry those files name,
/// the token is set empty and the provider to the one that only reads the
/// token. The files' other settings still apply.
fn no_registry_login(cwd: &Path) -> Vec<(String, String)> {
    let mut prefixes = std::collections::BTreeSet::from(["CARGO_REGISTRY".to_string()]);
    // Cargo walks up from the real path, not from a symlink to it.
    let real = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    for dir in real.ancestors() {
        for file in [".cargo/config.toml", ".cargo/config"] {
            let Ok(text) = std::fs::read_to_string(dir.join(file)) else {
                continue;
            };
            let Ok(config) = text.parse::<toml::Table>() else {
                continue;
            };
            let Some(registries) = config.get("registries").and_then(|r| r.as_table()) else {
                continue;
            };
            for name in registries.keys() {
                // Whatever cargo allows in a name, as long as a variable can
                // have it.
                if !name.contains(['=', '\0']) {
                    let name = name.to_uppercase().replace('-', "_");
                    prefixes.insert(format!("CARGO_REGISTRIES_{name}"));
                }
            }
        }
    }
    prefixes
        .into_iter()
        .flat_map(|prefix| {
            [
                (format!("{prefix}_TOKEN"), String::new()),
                (
                    format!("{prefix}_CREDENTIAL_PROVIDER"),
                    "cargo:token".to_string(),
                ),
            ]
        })
        .collect()
}

/// The names of the real cargo home a step's own shares: the two cache
/// directories when they exist, and the lock and index files always, so a
/// step and the person's own cargo take the same locks.
const CARGO_SHARE: [&str; 2] = ["registry", "git"];
const CARGO_SHARE_ALWAYS: [&str; 3] = [".package-cache", ".package-cache-mutate", ".global-cache"];

/// Make a step's own `home`: created, with a `.cargo` inside it that shares
/// the person's caches but none of their login when the base environment
/// leads to a real cargo home. Running it again on the same `home` is not an
/// error.
pub fn make_step_home(home: &Path, base_env: &[(String, String)]) -> std::io::Result<()> {
    std::fs::create_dir_all(home)?;
    let Some(real) = real_cargo_home(base_env) else {
        return Ok(());
    };
    let step_cargo = home.join(".cargo");
    std::fs::create_dir_all(&step_cargo)?;
    for name in CARGO_SHARE {
        let source = real.join(name);
        if source.is_dir() {
            link_once(&source, &step_cargo.join(name))?;
        }
    }
    for name in CARGO_SHARE_ALWAYS {
        link_once(&real.join(name), &step_cargo.join(name))?;
    }
    Ok(())
}

/// Make the home of a step whose own tools run the commands, and pass them
/// little more than `PATH` and `HOME`: also the person's Rust toolchains, where
/// they are looked for, and a git identity. What such a step commits is
/// squashed, so the name is never on the branch.
pub fn make_executor_home(home: &Path, base_env: &[(String, String)]) -> std::io::Result<()> {
    make_step_home(home, base_env)?;
    let toolchains = gate_env(base_env, home, home, &[])
        .into_iter()
        .find(|(name, _)| name == "RUSTUP_HOME")
        .map(|(_, path)| PathBuf::from(path));
    if let Some(real) = toolchains
        && real.is_absolute()
        && real.is_dir()
    {
        link_once(&real, &home.join(".rustup"))?;
    }
    std::fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = factory executor\n\temail = executor@factory.invalid\n\
         [commit]\n\tgpgsign = false\n",
    )
}

/// Links `link` to `source`, leaving alone whatever is already there: an
/// earlier call's link, or a directory cargo made itself.
fn link_once(source: &Path, link: &Path) -> std::io::Result<()> {
    if link.symlink_metadata().is_ok() {
        return Ok(());
    }
    std::os::unix::fs::symlink(source, link)
}

/// Where the log of a run's step goes.
pub(crate) fn gate_log(logs: &Path, index: usize, name: &str) -> PathBuf {
    logs.join(format!("{index:02}-{name}.log"))
}

/// The end of a gate's output as a report shows it, with no secret in it.
pub(crate) fn gate_tail(text: &str) -> String {
    crate::ai::filter::mask_sensitive(&tail_lines(text, TAIL_LINES))
}

fn tail_lines(text: &str, lines: usize) -> String {
    let collected: Vec<&str> = text.lines().collect();
    let start = collected.len().saturating_sub(lines);
    collected[start..].join("\n")
}

/// The command environment: the pass-through names from the base, the
/// throwaway `HOME`, the toolchain caches, the step's own cargo home, no
/// registry login, and the extras. `home` must be a directory
/// `make_step_home` made; `cwd` is where the command runs.
pub(crate) fn gate_env(
    base: &[(String, String)],
    home: &Path,
    cwd: &Path,
    extra: &[(String, String)],
) -> Vec<(String, String)> {
    let get = |name: &str| base.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    let mut env: Vec<(String, String)> = Vec::new();
    for name in ["PATH", "LANG", "TERM", "TZ"] {
        if let Some(v) = get(name) {
            env.push((name.to_string(), v));
        }
    }
    env.push(("HOME".to_string(), home.to_string_lossy().into_owned()));
    for name in ["RUSTUP_HOME", "GOPATH", "GOMODCACHE", "npm_config_cache"] {
        if let Some(v) = get(name) {
            env.push((name.to_string(), v));
        }
    }
    if get("RUSTUP_HOME").is_none()
        && let Some(real_home) = get("HOME")
    {
        let candidate = Path::new(&real_home).join(".rustup");
        if candidate.is_dir() {
            env.push((
                "RUSTUP_HOME".to_string(),
                candidate.to_string_lossy().into_owned(),
            ));
        }
    }
    // A step's own cargo home: the person's caches, not their login. Set
    // only when the base environment leads to a real cargo home, and then
    // only to the `.cargo` `make_step_home` made inside the step's `home` —
    // never to the real path.
    if real_cargo_home(base).is_some() {
        env.push((
            "CARGO_HOME".to_string(),
            home.join(".cargo").to_string_lossy().into_owned(),
        ));
    }
    env.extend(no_registry_login(cwd));
    for (k, v) in extra {
        env.retain(|(name, _)| name != k);
        env.push((k.clone(), v.clone()));
    }
    env
}

#[cfg(test)]
#[path = "gates_tests.rs"]
mod tests;
