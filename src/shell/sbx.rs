//! The one module that knows the `sbx` CLI: command argv builders, the
//! `sbx ls --json` parser, daemon-sandbox naming, and the preflight
//! classifier for `sbx version` / `sbx daemon status --json` probes. Pure by
//! design — every function here returns data; callers spawn the processes.

pub const BINARY: &str = "sbx";

// Kit validation lives in the `sbx_kit` child module; it is part of this
// module's surface.
pub use super::sbx_kit::{
    KitValidation, error_summary, kit_validate_args, missing_arg_value, parse_kit_validate,
};
pub use super::sbx_secret::{
    StoredKind, StoredSecret, cloud_secret_ls_all_args, cloud_secret_ls_global_args,
    parse_secret_ls, secret_ls_all_args, secret_ls_args, secret_ls_global_args, secret_rm_args,
    secret_set_args,
};

/// Which daemon-owned sandbox a name refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxKind {
    Ghost,
    Chat,
    CloudGhost,
}

const GHOST_PREFIX: &str = "de-ghost-";
const CHAT_PREFIX: &str = "de-chat-";
const CLOUD_GHOST_PREFIX: &str = "de-cloud-";
/// sbx rejects names longer than 63 characters.
const MAX_NAME_LEN: usize = 63;

/// The daemon-internal name for a sandbox of `kind` for a run/chat with `id`.
/// ASCII letters are lower-cased, digits and `-` are kept, every other
/// character becomes `-`, an empty id becomes `x`, and the result is capped
/// at 63 bytes (pure ASCII after sanitizing, so byte truncation is safe).
pub fn sandbox_name(kind: SandboxKind, id: &str) -> String {
    let prefix = match kind {
        SandboxKind::Ghost => GHOST_PREFIX,
        SandboxKind::Chat => CHAT_PREFIX,
        SandboxKind::CloudGhost => CLOUD_GHOST_PREFIX,
    };
    let mut sanitized = String::with_capacity(id.len());
    for c in id.chars() {
        match c {
            'a'..='z' | '0'..='9' | '-' => sanitized.push(c),
            'A'..='Z' => sanitized.push(c.to_ascii_lowercase()),
            _ => sanitized.push('-'),
        }
    }
    if sanitized.is_empty() {
        sanitized.push('x');
    }
    let mut name = String::from(prefix);
    name.push_str(&sanitized);
    name.truncate(MAX_NAME_LEN);
    name
}

/// True only for names the daemon itself minted via `sandbox_name`. A sweep
/// deletes whatever this matches, so it must never match an operator's
/// sandbox: no prefix, no substring, no case-insensitive or truncated hit.
pub fn is_daemon_sandbox(name: &str) -> bool {
    name.starts_with(GHOST_PREFIX)
        || name.starts_with(CHAT_PREFIX)
        || name.starts_with(CLOUD_GHOST_PREFIX)
}

/// True only for `de-cloud-*` names — a daemon-minted cloud sandbox. False
/// for `de-cloudx` (no dash), `cloud-x` and any embedded `de-cloud-`.
pub fn is_cloud_sandbox(name: &str) -> bool {
    name.starts_with(CLOUD_GHOST_PREFIX)
}

/// How the sandbox may reach the network. `None` denies all egress with
/// `--deny-network '**'`; `Proxy` narrows the operator's global sbx policy
/// with per-sandbox denies and widens it with `policy allow` calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkPlan {
    None,
    Proxy {
        allow: Vec<String>,
        deny: Vec<String>,
    },
}

/// Map a config profile onto the sbx network flags. `none` ignores the
/// allow/deny lists because a deny-all rule beats any allow (measured);
/// `proxy` trims the lists and drops empty or all-whitespace entries in
/// order. Unknown modes are an `Err` naming the bad value.
pub fn network_plan(profile: &crate::config::SandboxProfile) -> Result<NetworkPlan, String> {
    match profile.network.as_str() {
        "none" => Ok(NetworkPlan::None),
        "proxy" => Ok(NetworkPlan::Proxy {
            allow: trimmed_list(&profile.proxy_allow),
            deny: trimmed_list(&profile.proxy_deny),
        }),
        other => Err(format!(
            "unknown sandbox network mode `{other}` (expected \"none\" or \"proxy\")"
        )),
    }
}

fn trimmed_list(entries: &[String]) -> Vec<String> {
    entries
        .iter()
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty())
        .collect()
}

/// The billable cloud shapes sbx's `--cpus`/`--memory` pair accepts. Defined
/// once: the create builder and the config warnings both read it.
pub const CLOUD_SHAPES: &[(&str, &str, &str)] = &[
    ("micro", "1", "2g"),
    ("small", "2", "4g"),
    ("medium", "4", "8g"),
    ("large", "8", "16g"),
    ("xl", "16", "32g"),
];

/// The create-time shape of a cloud sandbox: the profile's `ttl` and the
/// `--cpus` / `--memory` its `cloud_size` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudPlan {
    pub ttl: String,
    pub cpus: String,
    pub memory: String,
}

/// `<digits><h|m|s>` groups, one or more, case-insensitive units — the ttl
/// shapes sbx accepts that carry a deadline. `none` is a valid sbx value but
/// means no deadline, so the daemon refuses it.
pub fn ttl_has_deadline(ttl: &str) -> bool {
    if ttl.is_empty() {
        return false;
    }
    let mut digits = 0usize;
    let mut ok = true;
    for b in ttl.as_bytes() {
        if b.is_ascii_digit() {
            digits += 1;
        } else if matches!(b, b'h' | b'm' | b's' | b'H' | b'M' | b'S') {
            if digits == 0 {
                ok = false;
            }
            digits = 0;
        } else {
            return false;
        }
    }
    // The string must end on a unit, so the last group carried digits.
    ok && digits == 0
}

/// Map a config profile onto the cloud create plan: `Ok(None)` for a local
/// profile, `Ok(Some(plan))` for a cloud one, `Err(reason)` naming the bad
/// key. The same three rules [`crate::config::SandboxConfig::warnings`]
/// applies, so a create the config only warned about can be refused. A local
/// profile's `ttl` and `cloud_size` are unused and never checked.
pub fn cloud_plan(profile: &crate::config::SandboxProfile) -> Result<Option<CloudPlan>, String> {
    match profile.location.as_str() {
        "local" => Ok(None),
        "cloud" => {
            if !ttl_has_deadline(&profile.ttl) {
                return Err(format!(
                    "sandbox profile ttl = {:?} is invalid — expected one or more \
                     <digits><h|m|s> groups such as \"30m\" or \"1h30m\" (never \"none\": \
                     a cloud sandbox with no deadline outlives the daemon)",
                    profile.ttl
                ));
            }
            let Some((_, cpus, memory)) = CLOUD_SHAPES
                .iter()
                .find(|(name, _, _)| *name == profile.cloud_size)
            else {
                let names: Vec<&str> = CLOUD_SHAPES.iter().map(|(n, _, _)| *n).collect();
                return Err(format!(
                    "sandbox profile cloud_size = {:?} is invalid — expected one of {}",
                    profile.cloud_size,
                    names.join(", ")
                ));
            };
            Ok(Some(CloudPlan {
                ttl: profile.ttl.clone(),
                cpus: (*cpus).to_string(),
                memory: (*memory).to_string(),
            }))
        }
        other => Err(format!(
            "sandbox profile location = {other:?} is invalid — expected \"local\" or \"cloud\""
        )),
    }
}

/// Render `cpus` as the integer string sbx's `--cpus` flag requires
/// (decimals are rejected): ceil, clamped to at least 1, `NaN`/infinite → 1.
fn cpus_arg(cpus: f64) -> String {
    if !cpus.is_finite() {
        return "1".to_string();
    }
    let n = cpus.ceil().max(1.0) as u64;
    n.to_string()
}

/// The global flag a cloud-named argv carries first: `--cloud` when the
/// name is a cloud sandbox, nothing for a local name.
pub(crate) fn cloud_first(name: &str) -> Vec<String> {
    if is_cloud_sandbox(name) {
        vec!["--cloud".to_string()]
    } else {
        Vec::new()
    }
}

/// The create-time shape a `create_args` call builds from: the config limits
/// for a local sandbox, the cloud plan for a cloud one.
#[derive(Debug, Clone, PartialEq)]
pub enum CreateShape {
    Local { memory: String, cpus: f64 },
    Cloud(CloudPlan),
}

impl CreateShape {
    /// The shape from the config limits and a profile: a cloud plan when the
    /// profile's `location = "cloud"`, the local limits otherwise. `Err`
    /// names the bad profile key — the same reason `cloud_plan` returns.
    pub fn from_profile(
        memory: &str,
        cpus: f64,
        profile: &crate::config::SandboxProfile,
    ) -> Result<CreateShape, String> {
        match cloud_plan(profile)? {
            Some(plan) => Ok(CreateShape::Cloud(plan)),
            None => Ok(CreateShape::Local {
                memory: memory.to_string(),
                cpus,
            }),
        }
    }
}

/// Argv for `sbx create` — the flags, then the `--kit` mixins, then the
/// `--kit-arg` pairs, then the network flags, and the workload last (it is
/// the positional argument). The daemon's `daemoneye` mixin is always first;
/// a profile mixin that resolves to the same reference is skipped. The shape
/// decides local vs cloud: a local create pulls with the config limits and
/// leaves allow hosts to later `policy_allow_args` calls; a cloud create
/// carries `--ttl … --on-timeout delete`, the plan's billable shape and the
/// allow hosts on the create itself (cloud has no post-create policy
/// command). A cloud name with a local shape, or the reverse, is a caller bug.
pub fn create_args(
    name: &str,
    plan: &NetworkPlan,
    shape: &CreateShape,
    workload: &str,
    mixins: &[String],
    kit_args: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
) -> Vec<String> {
    let is_cloud = is_cloud_sandbox(name);
    debug_assert_eq!(
        is_cloud,
        matches!(shape, CreateShape::Cloud(_)),
        "create_args: a cloud name needs the cloud shape and a local name the local shape"
    );
    let mut argv = cloud_first(name);
    argv.extend(["create".to_string(), "--name".to_string(), name.to_string()]);
    argv.push("--no-progress".to_string());
    match shape {
        CreateShape::Cloud(cloud) => {
            argv.extend([
                "--ttl".to_string(),
                cloud.ttl.clone(),
                "--on-timeout".to_string(),
                "delete".to_string(),
                "--cpus".to_string(),
                cloud.cpus.clone(),
                "--memory".to_string(),
                cloud.memory.clone(),
            ]);
        }
        CreateShape::Local { memory, cpus } => {
            argv.extend([
                "--pull".to_string(),
                // The OS keychain is usually locked, and `--pull always` fails on it;
                // `missing` only reaches the registry when the image is absent.
                "missing".to_string(),
                "--memory".to_string(),
                (*memory).to_string(),
                "--cpus".to_string(),
                cpus_arg(*cpus),
            ]);
        }
    }
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for reference in mixins {
        if !seen.insert(reference.as_str()) {
            continue;
        }
        argv.push("--kit".to_string());
        argv.push(reference.clone());
    }
    let mut pairs: Vec<(&String, &String, &String)> = kit_args
        .iter()
        .flat_map(|(kit, args)| args.iter().map(move |(arg, value)| (kit, arg, value)))
        .collect();
    pairs.sort();
    for (kit, arg, value) in pairs {
        argv.push("--kit-arg".to_string());
        argv.push(format!("{kit}.{arg}={value}"));
    }
    match plan {
        NetworkPlan::None => {
            argv.push("--deny-network".to_string());
            argv.push("**".to_string());
        }
        NetworkPlan::Proxy { allow, deny } => {
            for host in deny {
                argv.push("--deny-network".to_string());
                argv.push(host.clone());
            }
            if is_cloud {
                for host in allow {
                    argv.push("--allow-network".to_string());
                    argv.push(host.clone());
                }
            }
        }
    }
    argv.push(workload.to_string());
    argv
}

/// The per-command bound `real_runner` gives one `sbx` invocation. A create
/// can pull a cold kit, which takes minutes; every other command is a
/// quick probe or exec.
pub fn command_timeout(args: &[String]) -> std::time::Duration {
    let verb = args
        .iter()
        .find(|a| a.as_str() != "--cloud" && a.as_str() != "--no-input");
    if verb.map(String::as_str) == Some("create") {
        std::time::Duration::from_secs(600)
    } else {
        std::time::Duration::from_secs(10)
    }
}

/// Argv to allow `host` egress for one sandbox, after create.
pub fn policy_allow_args(name: &str, host: &str) -> Vec<String> {
    let mut argv = cloud_first(name);
    argv.extend([
        "policy".to_string(),
        "allow".to_string(),
        "network".to_string(),
        "--sandbox".to_string(),
        name.to_string(),
        host.to_string(),
    ]);
    argv
}

/// Argv for the interactive shell host: `sbx exec -it [-w <dir>] <n> bash`.
pub fn shell_exec_args(name: &str, workdir: Option<&str>) -> Vec<String> {
    let mut argv = cloud_first(name);
    argv.extend(["exec".to_string(), "-it".to_string()]);
    if let Some(dir) = workdir {
        argv.push("-w".to_string());
        argv.push(dir.to_string());
    }
    argv.push(name.to_string());
    argv.push("bash".to_string());
    argv
}

/// The sandbox shell argv, tagged so a side `sbx exec` can find this shell's
/// bash among the sandbox's other shells:
/// `exec -it -e DE_SHELL=<tag> <name> bash`.
pub fn tagged_shell_exec_args(name: &str, tag: &str) -> Vec<String> {
    let mut argv = cloud_first(name);
    argv.extend([
        "exec".to_string(),
        "-it".to_string(),
        "-e".to_string(),
        format!("DE_SHELL={tag}"),
        name.to_string(),
        "bash".to_string(),
    ]);
    argv
}

/// The in-VM signal script, measured on sbx v0.46.0 (see the M26 README).
///
/// Reads `$1` = the shell's tag and `$2` = one of `FIND`, `STOP`, `CONT`,
/// `HUP`. It finds the process whose environment holds `DE_SHELL=<tag>`,
/// which is a **session leader** and whose **parent is not tagged** (the
/// outer bash), then acts on it and on its terminal's foreground group
/// (`tpgid`).
pub const VM_SIGNAL_SCRIPT: &str = r#"id=$1; sig=$2; bash_pid=""
for p in /proc/[0-9]*; do
  pid=${p#/proc/}
  tr '\0' '\n' < "$p/environ" 2>/dev/null | grep -qx "DE_SHELL=$id" || continue
  # stat: pid (comm) state ppid pgrp session tty_nr tpgid ...
  rest=$(sed 's/.*) //' "$p/stat" 2>/dev/null) || continue
  set -- $rest; state=$1; sid=$4; tpgid=$6
  [ "$sid" = "$pid" ] || continue
  ppid=$2
  tr '\0' '\n' < "/proc/$ppid/environ" 2>/dev/null | grep -qx "DE_SHELL=$id" && continue
  bash_pid=$pid; fg=$tpgid; st=$state; break
done
[ -n "$bash_pid" ] || { echo "no-shell"; exit 3; }
case $sig in
  FIND) echo "bash=$bash_pid fg=$fg state=$st";;
  HUP) kill -CONT "$bash_pid"; [ "$fg" != "$bash_pid" ] && kill -CONT -- "-$fg"; kill -HUP "$bash_pid"; echo "hup bash=$bash_pid";;
  STOP) kill -STOP "$bash_pid"; [ "$fg" != "$bash_pid" ] && kill -STOP -- "-$fg"; echo "stopped bash=$bash_pid fg=$fg";;
  CONT) [ "$fg" != "$bash_pid" ] && kill -CONT -- "-$fg"; kill -CONT "$bash_pid"; echo "cont bash=$bash_pid fg=$fg";;
esac
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VmOp {
    Find,
    Stop,
    Cont,
    Hup,
}

impl VmOp {
    pub fn as_str(self) -> &'static str {
        match self {
            VmOp::Find => "FIND",
            VmOp::Stop => "STOP",
            VmOp::Cont => "CONT",
            VmOp::Hup => "HUP",
        }
    }
}

/// `exec <sandbox> sh -c <VM_SIGNAL_SCRIPT> vmsig <tag> <OP>`.
pub fn vm_signal_args(sandbox: &str, tag: &str, op: VmOp) -> Vec<String> {
    let mut argv = cloud_first(sandbox);
    argv.extend([
        "exec".to_string(),
        sandbox.to_string(),
        "sh".to_string(),
        "-c".to_string(),
        VM_SIGNAL_SCRIPT.to_string(),
        "vmsig".to_string(),
        tag.to_string(),
        op.as_str().to_string(),
    ]);
    argv
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmShellState {
    pub bash_pid: u32,
    pub fg_pgid: u32,
    pub state: char,
}

impl VmShellState {
    /// The shell is stopped (`T`).
    pub fn is_paused(&self) -> bool {
        self.state == 'T'
    }

    /// A job holds the terminal (`fg_pgid != bash_pid`).
    pub fn has_foreground_job(&self) -> bool {
        self.fg_pgid != self.bash_pid
    }
}

/// Parse `FIND` output: one line `bash=<u32> fg=<u32> state=<one char>`.
pub fn parse_vm_find(stdout: &str) -> Option<VmShellState> {
    let mut fields = stdout.split_whitespace();
    let bash_pid = fields.next()?.strip_prefix("bash=")?.parse().ok()?;
    let fg_pgid = fields.next()?.strip_prefix("fg=")?.parse().ok()?;
    let state = fields.next()?.strip_prefix("state=")?;
    if state.chars().count() != 1 {
        return None;
    }
    let state = state.chars().next()?;
    if fields.next().is_some() {
        return None;
    }
    Some(VmShellState {
        bash_pid,
        fg_pgid,
        state,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmOpOutcome {
    Done,
    NoShell,
    Failed(String),
}

/// The outcome of any `vm_signal_args` run. `exit_code` is `None` when the
/// process was killed by a signal.
pub fn vm_op_outcome(exit_code: Option<i32>, stdout: &str, stderr: &str) -> VmOpOutcome {
    match exit_code {
        Some(0) => VmOpOutcome::Done,
        Some(3) if stdout.trim() == "no-shell" => VmOpOutcome::NoShell,
        other => {
            let detail = match (stderr.trim(), stdout.trim()) {
                ("", "") => match other {
                    Some(code) => format!("exit {code}"),
                    None => "killed by a signal".to_string(),
                },
                ("", out) => out.to_string(),
                (err, _) => err.to_string(),
            };
            VmOpOutcome::Failed(detail)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SbxTarget {
    pub sandbox: String,
    pub tag: String,
}

/// `Some` when a shell host's `program` + `args` are exactly what
/// `tagged_shell_exec_args` builds: `program`'s file name is `sbx` and
/// `args == ["exec", "-it", "-e", "DE_SHELL=<tag>", <sandbox>, "bash"]`
/// with a non-empty tag and sandbox.
pub fn sbx_target_from_host(program: &str, args: &[String]) -> Option<SbxTarget> {
    if std::path::Path::new(program)
        .file_name()
        .and_then(|n| n.to_str())
        != Some("sbx")
    {
        return None;
    }
    // A cloud tagged shell has one leading `--cloud`: `--cloud exec -it -e …`.
    // A `--cloud` anywhere else, or a doubled one, is not a shape we act on.
    let (args, cloud) = if args.first().map(String::as_str) == Some("--cloud") {
        (&args[1..], true)
    } else {
        (args, false)
    };
    if args.iter().any(|a| a == "--cloud") {
        return None;
    }
    if args.len() != 6
        || args[0] != "exec"
        || args[1] != "-it"
        || args[2] != "-e"
        || args[5] != "bash"
    {
        return None;
    }
    let tag = args[3]
        .strip_prefix("DE_SHELL=")
        .filter(|t| !t.is_empty())?;
    if args[4].is_empty() || is_cloud_sandbox(&args[4]) != cloud {
        return None;
    }
    Some(SbxTarget {
        sandbox: args[4].clone(),
        tag: tag.to_string(),
    })
}

/// Argv for a one-off command whose exit status passes through.
pub fn exec_args(name: &str, argv: &[&str]) -> Vec<String> {
    let mut out = cloud_first(name);
    out.extend(["exec".to_string(), name.to_string()]);
    out.extend(argv.iter().map(|a| a.to_string()));
    out
}

/// Where staged scripts live inside a sandbox.
pub const STAGED_SCRIPTS_DIR: &str = "/de/scripts";

/// A script name safe to put on a path and a command line: no `..`, no
/// whitespace, none of `/ ; & | $ \` ' " \n`.
pub fn script_name_is_safe(script_name: &str) -> bool {
    if script_name.is_empty() || script_name.contains("..") {
        return false;
    }
    script_name.chars().all(|c| {
        !c.is_whitespace() && !matches!(c, '/' | ';' | '&' | '|' | '$' | '`' | '\'' | '"' | '\n')
    })
}

/// The in-VM command for a staged script: its path under
/// [`STAGED_SCRIPTS_DIR`], then the verbatim argument tail.
pub fn staged_script_command(script_name: &str, args_tail: &str) -> String {
    format!("{STAGED_SCRIPTS_DIR}/{script_name}{args_tail}")
}

/// Argv to copy the host script into the sandbox at
/// `<sandbox>:[STAGED_SCRIPTS_DIR]/<name>`. The directory exists already:
/// the daemon's `daemoneye` mixin creates it at create time.
pub fn stage_cp_args(host_path: &str, sandbox: &str, script_name: &str) -> Vec<String> {
    let mut argv = cloud_first(sandbox);
    argv.extend([
        "cp".to_string(),
        host_path.to_string(),
        format!("{sandbox}:{STAGED_SCRIPTS_DIR}/{script_name}"),
    ]);
    argv
}

/// Argv to stop sandboxes. Empty for no names — callers skip an empty argv,
/// because `sbx stop` with no names must never run.
pub fn stop_args(names: &[String]) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    debug_assert!(
        names.iter().all(|n| is_cloud_sandbox(n)) || names.iter().all(|n| !is_cloud_sandbox(n)),
        "stop_args: mixing cloud and local names is a caller bug — one call per location"
    );
    let mut argv = if is_cloud_sandbox(&names[0]) {
        vec!["--cloud".to_string()]
    } else {
        Vec::new()
    };
    argv.push("stop".to_string());
    argv.extend(names.iter().cloned());
    argv
}

/// Argv to force-remove sandboxes. Empty for no names — callers skip an
/// empty argv, because `sbx rm -f` with no names must never run (and rm
/// fails outright while the keychain is locked; use `stop` first).
pub fn rm_args(names: &[String]) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    debug_assert!(
        names.iter().all(|n| is_cloud_sandbox(n)) || names.iter().all(|n| !is_cloud_sandbox(n)),
        "rm_args: mixing cloud and local names is a caller bug — one call per location"
    );
    let mut argv = if is_cloud_sandbox(&names[0]) {
        vec!["--cloud".to_string()]
    } else {
        Vec::new()
    };
    argv.extend(["rm".to_string(), "-f".to_string()]);
    argv.extend(names.iter().cloned());
    argv
}

/// Argv for the sandbox listing (`ls --json`, empty list still exits 0).
pub fn ls_args() -> Vec<String> {
    vec!["ls".to_string(), "--json".to_string()]
}

/// Argv for the cloud sandbox listing: `sbx --cloud ls --json`.
pub fn cloud_ls_args() -> Vec<String> {
    vec![
        "--cloud".to_string(),
        "ls".to_string(),
        "--json".to_string(),
    ]
}

/// Argv for the version probe.
pub fn version_args() -> Vec<String> {
    vec!["version".to_string()]
}

/// Argv for the daemon-status probe.
pub fn daemon_status_args() -> Vec<String> {
    vec![
        "daemon".to_string(),
        "status".to_string(),
        "--json".to_string(),
    ]
}

/// One row of `sbx ls --json`, narrowed to what the daemon acts on. Extra
/// fields (`agent`, `workspaces`, …) are ignored by serde. A cloud row also
/// carries an `id` (`sbx_…`), which a local row has none of; the cloud
/// policy log and the egress lookup name that id, not the name.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct SandboxInfo {
    pub name: String,
    pub status: String,
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(serde::Deserialize)]
struct LsOutput {
    sandboxes: Vec<SandboxInfo>,
}

/// Parse `sbx ls --json` output. Accepts both shapes sbx has printed: the
/// v0.54.1 bare array and the older `{"sandboxes": […]}` object. `None` when
/// the text is neither: not JSON at all (e.g. the human text `No sandboxes
/// found.`), an empty object, or a JSON value of some other shape.
pub fn parse_ls_json(text: &str) -> Option<Vec<SandboxInfo>> {
    if let Ok(list) = serde_json::from_str::<Vec<SandboxInfo>>(text) {
        return Some(list);
    }
    serde_json::from_str::<LsOutput>(text)
        .ok()
        .map(|o| o.sandboxes)
}

/// Names in `listed`, in listed order, that the daemon minted and that are
/// not in the live set — the sweep targets. Foreign sandboxes are never
/// returned, whatever their status.
pub fn stale_daemon_sandboxes(listed: &[SandboxInfo], live: &[String]) -> Vec<String> {
    listed
        .iter()
        .filter(|s| is_daemon_sandbox(&s.name) && !live.contains(&s.name))
        .map(|s| s.name.clone())
        .collect()
}

/// Argv for one sandbox's egress log: `policy log <name> --json`.
pub fn policy_log_args(sandbox: &str) -> Vec<String> {
    let mut argv = cloud_first(sandbox);
    argv.extend([
        "policy".to_string(),
        "log".to_string(),
        sandbox.to_string(),
        "--json".to_string(),
    ]);
    argv
}

/// One host the proxy saw. Extra fields (`proxy_type`, `rule`, `since`, …)
/// are ignored by serde. The aliases are the field names sbx printed before
/// v0.54.1; the Rust names (and the `sandbox_egress` event's field names)
/// do not change.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EgressEntry {
    pub host: String,
    #[serde(alias = "sandbox_id")]
    pub vm_name: String,
    #[serde(alias = "count")]
    pub count_since: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EgressAudit {
    pub allowed: Vec<EgressEntry>,
    pub blocked: Vec<EgressEntry>,
}

/// Parse `sbx policy log <name> --json` output. Reads both the pre-v0.54.1
/// field names (`allowed_hosts` / `blocked_hosts`) and the v0.54.1 ones
/// (`allowed` / `blocked`). `None` when the JSON carries neither list under
/// either name, so a future rename shows as unreadable rather than empty.
/// Entries whose sandbox is not `sandbox` are dropped: the log survives `rm`
/// and accumulates across sandboxes that reuse a name.
pub fn parse_policy_log(text: &str, sandbox: &str) -> Option<EgressAudit> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let list = |names: &[&str]| -> Option<Vec<EgressEntry>> {
        names
            .iter()
            .find_map(|n| value.get(n).and_then(serde_json::Value::as_array))
            .and_then(|list| {
                // Every entry must decode: an entry sbx renamed a field in
                // makes the whole log unreadable (`None`), never silently
                // absent from an audit that then reads as empty.
                list.iter()
                    .map(|e| serde_json::from_value::<EgressEntry>(e.clone()))
                    .collect::<Result<Vec<_>, _>>()
                    .ok()
            })
            .map(|entries| {
                entries
                    .into_iter()
                    .filter(|e| e.vm_name == sandbox)
                    .collect()
            })
    };
    let allowed = list(&["allowed", "allowed_hosts"])?;
    let blocked = list(&["blocked", "blocked_hosts"])?;
    Some(EgressAudit { allowed, blocked })
}

/// The one-line turn-log note: hosts sorted by host, each with its count.
pub fn egress_summary(audit: &EgressAudit) -> String {
    if audit.allowed.is_empty() && audit.blocked.is_empty() {
        return "sandbox egress: no network requests".to_string();
    }
    let side = |list: &[EgressEntry]| -> String {
        if list.is_empty() {
            return "none".to_string();
        }
        let mut hosts: Vec<&EgressEntry> = list.iter().collect();
        hosts.sort_by(|a, b| a.host.cmp(&b.host));
        hosts
            .iter()
            .map(|e| format!("{} ({})", e.host, e.count_since))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "sandbox egress: allowed {}; blocked {}",
        side(&audit.allowed),
        side(&audit.blocked)
    )
}

/// The `sandbox_egress` event payload.
pub fn egress_event(sandbox: &str, audit: &EgressAudit) -> serde_json::Value {
    serde_json::json!({ "sandbox": sandbox, "allowed": audit.allowed, "blocked": audit.blocked })
}

/// The collected outcome of one preflight probe (`sbx version` or
/// `sbx daemon status --json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    /// `Some(kind)` when the spawn itself failed.
    pub spawn_error: Option<std::io::ErrorKind>,
    pub exit_ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Why sandboxed execution is unavailable, in the order preflight checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SbxUnavailable {
    NotInstalled,
    SpawnFailed { detail: String },
    NotAuthenticated,
    KeychainLocked,
    DaemonNotRunning { detail: String },
    UnrecognisedVersion { output: String },
    UnrecognisedDaemonStatus { output: String },
    ListFailed { detail: String },
}

/// Classify the two preflight probes; `Ok` is the sbx version string (e.g.
/// `v0.46.0`). The version probe is checked first, then the daemon probe.
/// The keychain and authentication stderr markers are checked even when
/// `exit_ok` is true, because sbx prints the keychain message as a `WARN` on
/// a command that still succeeds; the keychain marker wins when both appear.
pub fn classify_preflight(version: &Probe, daemon: &Probe) -> Result<String, SbxUnavailable> {
    for probe in [version, daemon] {
        if let Some(kind) = probe.spawn_error {
            if kind == std::io::ErrorKind::NotFound {
                return Err(SbxUnavailable::NotInstalled);
            }
            return Err(SbxUnavailable::SpawnFailed {
                detail: format!("{kind:?}"),
            });
        }
        if probe.stderr.contains("the OS keychain is locked") {
            return Err(SbxUnavailable::KeychainLocked);
        }
        if probe.stderr.contains("Not authenticated to Docker")
            || probe.stderr.contains("not signed in to Docker")
        {
            return Err(SbxUnavailable::NotAuthenticated);
        }
    }
    let parsed = classify_version(version)
        .map_err(|output| SbxUnavailable::UnrecognisedVersion { output })?;
    classify_daemon(daemon)?;
    Ok(parsed)
}

// `classify_version` and `classify_daemon` both read one probe contract,
// pinned by `tests/fixtures/sbx/<version>/`: when sbx's output changes, the
// fixtures change and both classifiers must be checked against them.

/// `Ok(version)` when stdout's first line is `sbx version[:] … <v…> …`, else
/// `Err(stdout+stderr trimmed)` for the operator-facing dump. The version is
/// the first later token that starts with `v` (sbx 0.54.0 prints
/// `sbx version v0.54.0 <sha>` with no colon, and may interleave other
/// tokens such as `(beta)`).
fn classify_version(probe: &Probe) -> Result<String, String> {
    if !probe.exit_ok {
        return Err(format!("{}{}", probe.stdout, probe.stderr)
            .trim()
            .to_string());
    }
    let first = probe.stdout.lines().next().unwrap_or_default().trim();
    let mut tokens = first.split_whitespace();
    if tokens.next() != Some("sbx")
        || !tokens
            .next()
            .is_some_and(|t| t == "version" || t == "version:")
    {
        return Err(probe.stdout.trim().to_string());
    }
    first
        .split_whitespace()
        .skip(2)
        .find(|t| t.starts_with('v'))
        .map(|t| t.to_string())
        .ok_or_else(|| probe.stdout.trim().to_string())
}

/// `Ok(())` when the JSON probe's `status` field is `running`
/// (case-insensitive), `Err(DaemonNotRunning)` for any other readable status
/// word, and `Err(UnrecognisedDaemonStatus)` when stdout is not JSON with a
/// string `status` — the text form `  Status:  ● running` included.
pub(crate) fn classify_daemon(probe: &Probe) -> Result<(), SbxUnavailable> {
    if !probe.exit_ok {
        let detail = first_non_empty_line(&probe.stderr)
            .or_else(|| first_non_empty_line(&probe.stdout))
            .unwrap_or_default();
        return Err(SbxUnavailable::DaemonNotRunning { detail });
    }
    let status = serde_json::from_str::<serde_json::Value>(probe.stdout.trim())
        .ok()
        .and_then(|v| {
            v.get("status")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        });
    match status {
        Some(s) if s.eq_ignore_ascii_case("running") => Ok(()),
        Some(s) => Err(SbxUnavailable::DaemonNotRunning { detail: s }),
        None => Err(SbxUnavailable::UnrecognisedDaemonStatus {
            output: format!("{} {}", probe.stdout.trim(), probe.stderr.trim())
                .trim()
                .to_string(),
        }),
    }
}

pub(super) fn first_non_empty_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

/// Classify an `sbx ls --json` probe: `Ok` when it listed, and the reason it
/// is unusable otherwise. The list probe is the one verb preflight runs that
/// needs a Docker sign-in, so its stderr is where the signed-out error shows
/// (`error: not signed in to Docker` on v0.54.1; the older
/// `Not authenticated to Docker` is accepted too).
pub fn classify_list(probe: &Probe) -> Result<(), SbxUnavailable> {
    if probe.exit_ok {
        return Ok(());
    }
    if probe.stderr.contains("not signed in to Docker")
        || probe.stderr.contains("Not authenticated to Docker")
    {
        return Err(SbxUnavailable::NotAuthenticated);
    }
    if probe.stderr.contains("the OS keychain is locked") {
        return Err(SbxUnavailable::KeychainLocked);
    }
    let detail = first_non_empty_line(&probe.stderr)
        .or_else(|| first_non_empty_line(&probe.stdout))
        .unwrap_or_default();
    Err(SbxUnavailable::ListFailed { detail })
}

/// One-line, operator-facing explanation with the concrete fix, in the same
/// voice as the docker `describe_unavailable` messages.
pub fn describe_unavailable(reason: &SbxUnavailable) -> String {
    match reason {
        SbxUnavailable::NotInstalled => {
            "sandbox unavailable: `sbx` is not installed — install Docker Sandboxes (sbx) and try again".to_string()
        }
        SbxUnavailable::SpawnFailed { detail } => format!(
            "sandbox unavailable: `sbx` could not be spawned ({detail}) — check the installation and permissions, then try again"
        ),
        SbxUnavailable::NotAuthenticated => {
            "sandbox unavailable: not authenticated to Docker — run `sbx login` and try again".to_string()
        }
        SbxUnavailable::KeychainLocked => {
            "sandbox unavailable: the OS keychain is locked — unlock your keyring and retry".to_string()
        }
        SbxUnavailable::DaemonNotRunning { detail } => format!(
            "sandbox unavailable: the sbx daemon is not running ({detail}) — run `sbx daemon start --detach` and try again"
        ),
        SbxUnavailable::UnrecognisedVersion { output } => format!(
            "sandbox unavailable: unrecognised `sbx version` output ({output}) — check the installed sbx version"
        ),
        SbxUnavailable::UnrecognisedDaemonStatus { output } => format!(
            "sandbox unavailable: unrecognised `sbx daemon status --json` output ({output}) — check the installed sbx version"
        ),
        SbxUnavailable::ListFailed { detail } => format!(
            "sandbox unavailable: `sbx ls` failed ({detail}) — run `sbx diagnose` and try again"
        ),
    }
}
