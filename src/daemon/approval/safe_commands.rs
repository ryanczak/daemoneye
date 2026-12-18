//! The built-in table's per-command checks behind
//! [`crate::daemon::approval::safe`]: which words each listed command
//! refuses, and the subcommand tables of `git`, `systemctl`, `kubectl`,
//! `docker` and `ip`.

use super::NotSafe;
use super::table::{
    DMESG_DENIED, DOCKER_SUBCOMMANDS, FIND_DENIED, GIT_SUBCOMMANDS, IP_OBJECTS, IP_VALUELESS,
    JOURNALCTL_DENIED, KUBECTL_DENIED_LONG, KUBECTL_SUBCOMMANDS, PLAIN, SYSTEMCTL_SUBCOMMANDS,
    SYSTEMCTL_VALUELESS,
};

/// The built-in read-only table. A command not in it is `NotListed`; a
/// subcommand table's unlisted subcommand is `NotListed("<command>
/// <subcommand>")`.
pub(super) fn check_builtin(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    if PLAIN.contains(&command) {
        return Ok(());
    }
    match command {
        "printf" => denied_argument(command, args, &["-v"]),
        "ss" => denied_argument(command, args, &["-K", "--kill", "-D", "--diag"]),
        "find" => denied_argument(command, args, FIND_DENIED),
        "sort" => denied_argument(command, args, &["-o", "--output", "--compress-program"]),
        "date" => denied_argument(command, args, &["-s", "--set"]),
        "dmesg" => denied_argument(command, args, DMESG_DENIED),
        "journalctl" => journalctl_options(args),
        "rg" => denied_argument(command, args, &["--pre", "--pre-glob", "--hostname-bin"]),
        "file" => denied_argument(command, args, &["-C", "--compile"]),
        "uniq" => uniq_check(command, args),
        "hostname" => hostname_check(command, args),
        "env" => env_check(command, args),
        "git" => git_check(args),
        "systemctl" => systemctl_check(args),
        "kubectl" => {
            kubectl_options(args)?;
            subcommand_check(command, args, KUBECTL_SUBCOMMANDS, &[])
        }
        "getent" => getent_check(args),
        "docker" => subcommand_check(command, args, DOCKER_SUBCOMMANDS, &[]),
        "ip" => ip_check(args),
        _ => Err(NotSafe::NotListed(command.to_string())),
    }
}

/// True when `word` is one of `denied`, or starts with a listed `--long`
/// followed by `=`, or is an unambiguous long-option prefix of a listed
/// word (getopt_long accepts abbreviations), or is a short-option cluster
/// containing a listed one-letter flag.
fn word_is_denied(word: &str, denied: &[&str]) -> bool {
    if denied.contains(&word) {
        return true;
    }
    if let Some(body) = word.strip_prefix("--") {
        let name = body.split('=').next().unwrap_or(body);
        if name.is_empty() {
            return false;
        }
        return denied.iter().any(|d| {
            d.strip_prefix("--").is_some_and(|long| {
                long == name || (long.starts_with(name) && name.len() < long.len())
            })
        });
    }
    let Some(flag) = word.strip_prefix('-') else {
        return false;
    };
    denied.iter().any(|d| {
        let Some(short) = d.strip_prefix('-') else {
            return false;
        };
        short.len() == 1 && flag.contains(short)
    })
}

/// Fail with `DeniedArgument` when any argument word is denied.
fn denied_argument(command: &str, args: &[&str], denied: &[&str]) -> Result<(), NotSafe> {
    for word in args {
        if word_is_denied(word, denied) {
            return Err(NotSafe::DeniedArgument {
                command: command.to_string(),
                word: (*word).to_string(),
            });
        }
    }
    Ok(())
}

/// `journalctl` denies any word starting `--vacuum` plus its maintenance
/// flags; every other word is fine.
fn journalctl_options(args: &[&str]) -> Result<(), NotSafe> {
    denied_argument("journalctl", args, JOURNALCTL_DENIED)?;
    for word in args {
        if word.starts_with("--vacuum") {
            return Err(NotSafe::DeniedArgument {
                command: "journalctl".to_string(),
                word: (*word).to_string(),
            });
        }
    }
    Ok(())
}

/// `kubectl` sends the kubeconfig's credentials to whatever `--server` names,
/// runs a `--kubeconfig`'s exec credential plugin, and writes files for
/// `--cache-dir`, `--log-file`, `--profile-output` and
/// `cluster-info dump --output-directory`. pflag takes a short option's
/// value attached (`-shttps://…`) and a long one's after `=`.
fn kubectl_options(args: &[&str]) -> Result<(), NotSafe> {
    for word in args {
        let long = word
            .strip_prefix("--")
            .map(|b| b.split('=').next().unwrap_or(b));
        let denied = match long {
            Some(name) => KUBECTL_DENIED_LONG.contains(&name),
            None => word.starts_with("-s"),
        };
        if denied {
            return Err(NotSafe::DeniedArgument {
                command: "kubectl".to_string(),
                word: (*word).to_string(),
            });
        }
    }
    Ok(())
}

/// `getent`'s host databases resolve names over DNS, a network request
/// that can carry `$NAME` text off the host.
fn getent_check(args: &[&str]) -> Result<(), NotSafe> {
    denied_argument("getent", args, &["hosts", "ahosts", "ahostsv4", "ahostsv6"])
}

/// `uniq` takes at most one non-option argument: the second is an output
/// file.
fn uniq_check(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    let operands: Vec<&&str> = args
        .iter()
        .filter(|w| !w.starts_with('-') || *w == &"-")
        .collect();
    if operands.len() > 1 {
        return Err(NotSafe::DeniedArgument {
            command: command.to_string(),
            word: (*operands[1]).to_string(),
        });
    }
    Ok(())
}

/// `hostname` takes no non-option argument and none of `-F`, `--file`,
/// `-b`, `--boot`.
fn hostname_check(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    denied_argument(command, args, &["-F", "--file", "-b", "--boot"])?;
    if let Some(word) = args.iter().find(|w| !w.starts_with('-') || *w == &"-") {
        return Err(NotSafe::DeniedArgument {
            command: command.to_string(),
            word: (*word).to_string(),
        });
    }
    Ok(())
}

/// `env` takes no argument at all: `env cmd` runs `cmd`.
fn env_check(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    if let Some(word) = args.first() {
        return Err(NotSafe::DeniedArgument {
            command: command.to_string(),
            word: (*word).to_string(),
        });
    }
    Ok(())
}

/// `git`: a fixed subcommand table; only `--no-pager` may precede the
/// subcommand, and `--output*` is denied anywhere.
fn git_check(args: &[&str]) -> Result<(), NotSafe> {
    for word in args {
        if word.starts_with("--output") || word_is_denied(word, &["--output"]) {
            return Err(NotSafe::DeniedArgument {
                command: "git".to_string(),
                word: (*word).to_string(),
            });
        }
    }
    let mut subcommand: Option<&&str> = None;
    let mut after_sub = false;
    for word in args {
        if after_sub {
            if word_is_denied(word, &["-O", "--open-files-in-pager"]) {
                return Err(NotSafe::DeniedArgument {
                    command: "git".to_string(),
                    word: (*word).to_string(),
                });
            }
            continue;
        }
        if *word == "--no-pager" {
            continue;
        }
        if word.starts_with('-') {
            return Err(NotSafe::DeniedArgument {
                command: "git".to_string(),
                word: (*word).to_string(),
            });
        }
        subcommand = Some(word);
        after_sub = true;
    }
    match subcommand {
        Some(sub) if GIT_SUBCOMMANDS.contains(sub) => Ok(()),
        Some(sub) => Err(NotSafe::NotListed(format!("git {sub}"))),
        None => Err(NotSafe::NotListed("git".to_string())),
    }
}

/// `systemctl`: a fixed subcommand table; only options that take no
/// separate value may sit before it.
fn systemctl_check(args: &[&str]) -> Result<(), NotSafe> {
    // `-H` runs the call on another host over ssh, `-M` in a container.
    denied_argument("systemctl", args, &["-H", "--host", "-M", "--machine"])?;
    subcommand_check(
        "systemctl",
        args,
        SYSTEMCTL_SUBCOMMANDS,
        SYSTEMCTL_VALUELESS,
    )
}

/// The subcommand is the first word after the command that does not start
/// with `-`. An option before it is allowed only if it takes no separate
/// value, so an option's value can never be read as the subcommand.
fn subcommand_check(
    command: &str,
    args: &[&str],
    listed: &[&str],
    valueless_before: &[&str],
) -> Result<(), NotSafe> {
    let mut before: Vec<&str> = Vec::new();
    let mut subcommand: Option<&str> = None;
    for word in args {
        if !word.starts_with('-') {
            subcommand = Some(word);
            break;
        }
        before.push(word);
    }
    for word in &before {
        if !valueless_before.contains(word) {
            return Err(NotSafe::DeniedArgument {
                command: command.to_string(),
                word: (*word).to_string(),
            });
        }
    }
    let Some(sub) = subcommand else {
        return Err(NotSafe::NotListed(command.to_string()));
    };
    if listed.contains(&sub) {
        Ok(())
    } else {
        Err(NotSafe::NotListed(format!("{command} {sub}")))
    }
}

/// `ip`: the object is one of the read-only ones, and after it comes
/// nothing, or a first word of `show`, `list`, `ls` or `get`. Options
/// before the object are allowed only when they take no separate value;
/// `-b` (batch) does not, so `ip -b addr` is denied.
fn ip_check(args: &[&str]) -> Result<(), NotSafe> {
    let mut before: Vec<&str> = Vec::new();
    let mut object: Option<&str> = None;
    for word in args {
        if !word.starts_with('-') {
            object = Some(word);
            break;
        }
        before.push(word);
    }
    for word in &before {
        if !IP_VALUELESS.contains(word) {
            return Err(NotSafe::DeniedArgument {
                command: "ip".to_string(),
                word: (*word).to_string(),
            });
        }
    }
    let Some(object) = object else {
        return Err(NotSafe::NotListed("ip".to_string()));
    };
    if !IP_OBJECTS.contains(&object) {
        return Err(NotSafe::NotListed(format!("ip {object}")));
    }
    let after = args
        .iter()
        .position(|w| *w == object)
        .and_then(|pos| args.get(pos + 1))
        .copied();
    match after {
        None => Ok(()),
        Some("show" | "list" | "ls" | "get") => Ok(()),
        Some(next) => Err(NotSafe::NotListed(format!("ip {object} {next}"))),
    }
}
