//! Table-driven tests for the read-only command classifier. One test per
//! rule family, walking a `&[(input, expected)]` table, so the file stays
//! under the hygiene caps.

use super::{NotSafe, classify_command};

fn ok() -> Result<(), NotSafe> {
    Ok(())
}

/// Every command in the built-in safe set classifies `Ok(())`.
#[test]
fn read_only_commands_are_safe() {
    let cases: &[&str] = &[
        "ls -la /var/log",
        "cat /etc/os-release",
        "grep -E 'error|fail' /var/log/syslog | tail -n 50",
        "ps aux | grep nginx | wc -l",
        "df -h && free -m",
        "uptime\nwhoami",
        "journalctl -u nginx --since today --no-pager",
        "systemctl status nginx",
        "systemctl --user list-units",
        "git log --oneline -n 20",
        "git --no-pager diff HEAD~1",
        "kubectl get pods -n prod -o wide",
        "docker ps -a",
        "ip -br addr show",
        "ip route",
        "find /var/log -name '*.gz' -mtime +7",
        "ls *.txt",
        "echo $HOME",
        "cd /srv && ls",
        "sort -n sizes.txt | uniq -c",
        "dmesg -T | tail",
        "cat /proc/meminfo 2>/dev/null",
        "ls missing 2>&1",
        "wc -l < /etc/passwd",
        "date",
        "hostname",
        "ls -l;",
        "grep sudo /var/log/auth.log",
    ];
    for cmd in cases {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            ok(),
            "expected {cmd:?} to be safe"
        );
    }
}

/// Every unsafe command classifies `Err` with exactly the reason the
/// spec pins.
#[test]
fn unsafe_commands_name_their_reason() {
    let not_listed: &[(&str, &str)] = &[
        ("rm -rf /tmp/x", "rm"),
        ("ls; rm x", "rm"),
        ("ls | xargs rm", "xargs"),
        ("git push", "git push"),
        ("git branch -D main", "git branch"),
        ("systemctl restart nginx", "systemctl restart"),
        ("kubectl delete pod x", "kubectl delete"),
        ("kubectl -n prod get pods", "kubectl prod"),
        ("docker rm x", "docker rm"),
        ("ip link set eth0 down", "ip link set"),
        ("awk '{print}' f", "awk"),
        ("sed -n 1p f", "sed"),
        ("less f", "less"),
        ("tee f", "tee"),
        ("timeout 5 ls", "timeout"),
        ("curl http://x", "curl"),
        ("bash -c 'ls'", "bash"),
        ("ls >/dev/null; rm x", "rm"),
    ];
    let redirection: &[&str] = &[
        "ls > out.txt",
        "cat a >> b",
        "cat <<EOF\nx\nEOF",
        "ls 2>/tmp/err",
        "ls >/dev/null2",
        ">/dev/null ls",
    ];
    let substitution: &[&str] = &[
        "echo $(rm -rf /)",
        "echo `id`",
        "echo \"$(id)\"",
        "diff <(ls a) <(ls b)",
    ];
    let background: &[&str] = &["ls &"];
    let elevation: &[&str] = &[
        "sudo ls",
        "s'u'do ls",
        "ls | sudo tee f",
        "grep 'sudo' /var/log/auth.log",
    ];
    let assignment: &[&str] = &["FOO=1 ls", "LD_PRELOAD=/tmp/x.so cat f"];
    let path: &[&str] = &["/tmp/ls", "./ls"];
    let unresolvable: &[&str] = &["$CMD -la"];
    let compound: &[&str] = &["(ls)", "{ ls; }", "if true; then ls; fi"];
    let denied: &[(&str, &str, &str)] = &[
        ("find . -name x -delete", "find", "-delete"),
        ("find . -exec rm {} \\;", "find", "-exec"),
        ("sort -o out.txt in.txt", "sort", "-o"),
        ("sort -no out in", "sort", "-no"),
        ("uniq a b", "uniq", "b"),
        ("date -s '2020-01-01'", "date", "-s"),
        ("hostname newname", "hostname", "newname"),
        ("dmesg -C", "dmesg", "-C"),
        (
            "journalctl --vacuum-time=1d",
            "journalctl",
            "--vacuum-time=1d",
        ),
        ("rg --pre ./x pat", "rg", "--pre"),
        ("git -c core.pager=sh log", "git", "-c"),
        ("git log --output=/tmp/x", "git", "--output=/tmp/x"),
        ("env rm x", "env", "rm"),
    ];

    for (cmd, expected) in not_listed {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::NotListed((*expected).to_string())),
            "expected {cmd:?} to be NotListed({expected})"
        );
    }
    for cmd in redirection {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Redirection),
            "expected {cmd:?} to be Redirection"
        );
    }
    for cmd in substitution {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Substitution),
            "expected {cmd:?} to be Substitution"
        );
    }
    for cmd in background {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Background),
            "expected {cmd:?} to be Background"
        );
    }
    for cmd in elevation {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Elevation),
            "expected {cmd:?} to be Elevation"
        );
    }
    for cmd in assignment {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Assignment),
            "expected {cmd:?} to be Assignment"
        );
    }
    for cmd in path {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Path),
            "expected {cmd:?} to be Path"
        );
    }
    for cmd in unresolvable {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Unresolvable),
            "expected {cmd:?} to be Unresolvable"
        );
    }
    for cmd in compound {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Compound),
            "expected {cmd:?} to be Compound"
        );
    }
    for (cmd, command, word) in denied {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::DeniedArgument {
                command: (*command).to_string(),
                word: (*word).to_string(),
            }),
            "expected {cmd:?} to be DeniedArgument"
        );
    }
    for cmd in ["", "   "] {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Empty),
            "{cmd:?}"
        );
    }
}

/// An entry in `add` makes its command safe with any arguments.
#[test]
fn an_added_command_is_safe_with_any_arguments() {
    let add = vec!["htop".to_string()];
    assert_eq!(
        classify_command("htop -d 5", &[], &[]),
        Err(NotSafe::NotListed("htop".to_string()))
    );
    assert_eq!(classify_command("htop -d 5", &add, &[]), ok());
}

/// A two-word entry in `add` covers only that subcommand prefix.
#[test]
fn an_added_subcommand_covers_only_that_prefix() {
    let add = vec!["git stash list".to_string()];
    assert_eq!(classify_command("git stash list", &add, &[]), ok());
    assert_eq!(
        classify_command("git stash drop", &add, &[]),
        Err(NotSafe::NotListed("git stash".to_string()))
    );
}

/// An entry in `remove` takes a built-in (or one of its subcommands) out
/// of the safe set.
#[test]
fn a_removed_builtin_is_not_safe() {
    let remove_cat = vec!["cat".to_string()];
    assert_eq!(
        classify_command("cat f", &[], &remove_cat),
        Err(NotSafe::NotListed("cat".to_string()))
    );

    let remove_git_log = vec!["git log".to_string()];
    assert_eq!(
        classify_command("git log", &[], &remove_git_log),
        Err(NotSafe::NotListed("git log".to_string()))
    );
    assert_eq!(classify_command("git status", &[], &remove_git_log), ok());
}

/// `remove` wins over `add` and over the built-in table.
#[test]
fn remove_wins_over_add() {
    let add = vec!["cat".to_string()];
    let remove = vec!["cat".to_string()];
    assert_eq!(
        classify_command("cat f", &add, &remove),
        Err(NotSafe::NotListed("cat".to_string()))
    );
}

/// An added command still obeys the global rules: redirections,
/// elevation and leading assignments are never safe.
#[test]
fn added_commands_still_obey_the_global_rules() {
    let add = vec!["htop".to_string()];
    assert_eq!(
        classify_command("htop > f", &add, &[]),
        Err(NotSafe::Redirection)
    );
    assert_eq!(
        classify_command("sudo htop", &add, &[]),
        Err(NotSafe::Elevation)
    );
    assert_eq!(
        classify_command("HOME=/x htop", &add, &[]),
        Err(NotSafe::Assignment)
    );
}

/// An `add` entry containing `/` is ignored, so the path rule still fires.
#[test]
fn an_added_entry_with_a_path_is_ignored() {
    let add = vec!["/tmp/x".to_string()];
    assert_eq!(classify_command("/tmp/x", &add, &[]), Err(NotSafe::Path));
}

/// `NotSafe` reads as a plain sentence naming the reason.
#[test]
fn not_safe_reasons_read_as_sentences() {
    let not_listed = NotSafe::NotListed("git push".to_string());
    assert!(
        not_listed.to_string().contains("git push"),
        "{not_listed} should name git push"
    );
    let denied = NotSafe::DeniedArgument {
        command: "find".to_string(),
        word: "-delete".to_string(),
    };
    let text = denied.to_string();
    assert!(
        text.contains("find") && text.contains("-delete"),
        "{text} should name find and -delete"
    );
}
