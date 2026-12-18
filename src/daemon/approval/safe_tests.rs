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
        ("kubectl -n prod get pods", "kubectl", "-n"),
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

/// Only the pinned redirection forms are allowed, and only after the
/// command word: an append redirection or a spaced target that is not
/// exactly `/dev/null` is refused.
#[test]
fn redirections_outside_the_allowed_forms_are_refused() {
    let redirection: &[&str] = &[
        "cat a >>b",
        "echo x >>~/.bashrc",
        "ls 2>>err",
        "ls > /dev/null2",
        "ls > /dev/null/../x",
        "2>/dev/null ls",
    ];
    for cmd in redirection {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Redirection),
            "expected {cmd:?} to be Redirection"
        );
    }
    for cmd in [
        "ls &>/dev/null",
        "ls &> /dev/null",
        "ls > /dev/null",
        "ls 2> /dev/null",
    ] {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            ok(),
            "expected {cmd:?} to be safe"
        );
    }
}

/// A redirection target is not one of the command's words, and any
/// unquoted parenthesis in a stage is a compound the classifier refuses.
#[test]
fn redirection_targets_and_parentheses_are_not_arguments() {
    let cases: &[(&str, &[&str], NotSafe)] = &[
        (
            "git <status push",
            &[],
            NotSafe::NotListed("git push".into()),
        ),
        (
            "cd /usr/bin; systemctl <cat restart nginx",
            &[],
            NotSafe::NotListed("systemctl restart".into()),
        ),
        (
            "docker <ps rm -f x",
            &[],
            NotSafe::NotListed("docker rm".into()),
        ),
        (
            "ip link <show set eth0 down",
            &[],
            NotSafe::NotListed("ip link set".into()),
        ),
        (
            "git stash <list drop",
            &["git stash list"],
            NotSafe::NotListed("git stash".into()),
        ),
        ("ls() (rm -rf /tmp/x); ls", &[], NotSafe::Compound),
        ("ls () (rm -rf /tmp/x)", &[], NotSafe::Compound),
        ("wc -l < /etc/passwd", &[], NotSafe::Empty),
        ("git status < /dev/null", &[], NotSafe::Empty),
    ];
    for (cmd, add, expected) in cases {
        let add_owned: Vec<String> = add.iter().map(|s| s.to_string()).collect();
        let expected = if *expected == NotSafe::Empty {
            ok()
        } else {
            Err(expected.clone())
        };
        assert_eq!(classify_command(cmd, &add_owned, &[]), expected, "{cmd:?}");
    }
}

/// An option taking a separate value cannot sit before the subcommand,
/// and an unambiguous long-option prefix of a denied word is denied too.
#[test]
fn option_values_and_abbreviations_fail_closed() {
    let denied: &[(&str, &str, &str)] = &[
        ("systemctl -p status stop nginx", "systemctl", "-p"),
        (
            "systemctl --property status stop nginx",
            "systemctl",
            "--property",
        ),
        ("docker -l info rm -f x", "docker", "-l"),
        ("kubectl -n get delete pod x", "kubectl", "-n"),
        ("ip -b addr", "ip", "-b"),
        ("sort --o=/tmp/x in", "sort", "--o=/tmp/x"),
        ("date --s=2020-01-01", "date", "--s=2020-01-01"),
        ("journalctl --rot", "journalctl", "--rot"),
        ("file --comp x", "file", "--comp"),
        ("git log --outp=/tmp/x", "git", "--outp=/tmp/x"),
        ("printf -v PROMPT_COMMAND x", "printf", "-v"),
        (
            "sort --compress-program=sh big",
            "sort",
            "--compress-program=sh",
        ),
        (
            "journalctl --cursor-file=/tmp/x",
            "journalctl",
            "--cursor-file=/tmp/x",
        ),
        ("git grep -Ovim x", "git", "-Ovim"),
        (
            "git grep --open-files-in-pager=sh x",
            "git",
            "--open-files-in-pager=sh",
        ),
        ("ss -K dst 1.2.3.4", "ss", "-K"),
        ("ss -D /tmp/x", "ss", "-D"),
    ];
    for (cmd, command, word) in denied {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::DeniedArgument {
                command: (*command).to_string(),
                word: (*word).to_string(),
            }),
            "expected {cmd:?} to be DeniedArgument({command}, {word})"
        );
    }
}

/// An `&` followed by `<` is a lone background separator, not a
/// redirection: what follows is a second command bash would run.
#[test]
fn an_ampersand_before_input_redirection_is_background() {
    for cmd in [
        "ls &</etc/passwd rm -rf /tmp/x",
        "ls 2>&1 &</etc/passwd rm -rf /tmp/x",
    ] {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Background),
            "expected {cmd:?} to be Background"
        );
    }
    for cmd in ["ls &>/dev/null", "ls missing 2>&1", "wc -l < /etc/passwd"] {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            ok(),
            "expected {cmd:?} to be safe"
        );
    }
}

/// Argument words are checked as bash expands them: brace expansions,
/// `$` forms that assign or run code, and backslash-newline continuations
/// make a word a `DeniedArgument`, and checked (non-Plain) commands
/// refuse every unresolvable argument word.
#[test]
fn argument_expansions_fail_closed() {
    let denied: &[(&str, &str, &str)] = &[
        ("find . -{delete,true}", "find", "-{delete,true}"),
        ("find . $'-delete'", "find", "$-delete"),
        ("find . -de${x}lete", "find", "-de${x}lete"),
        ("find . \"-de${x}lete\"", "find", "-de${x}lete"),
        ("find . -dele\\\nte", "find", "-delete"),
        (
            "sort --out{put,put}=/tmp/x in",
            "sort",
            "--out{put,put}=/tmp/x",
        ),
        ("git log -$@-output=/tmp/x", "git", "-$@-output=/tmp/x"),
        (
            "git log x${IFS}--output=/tmp/x",
            "git",
            "x${IFS}--output=/tmp/x",
        ),
        (
            "git log ${x:-\"--output=/tmp/x\"}",
            "git",
            "${x:---output=/tmp/x}",
        ),
        ("uniq a{,.bak}", "uniq", "a{,.bak}"),
        ("uniq *", "uniq", "*"),
        ("rg --pr{e,e}=sh x", "rg", "--pr{e,e}=sh"),
        ("date $'-s' 2020-01-01", "date", "$-s"),
        ("echo ${PROMPT_COMMAND:=x}", "echo", "${PROMPT_COMMAND:=x}"),
        (
            "echo \"${PROMPT_COMMAND:=x}\"",
            "echo",
            "${PROMPT_COMMAND:=x}",
        ),
        ("echo $[x=1]", "echo", "$[x=1]"),
        ("echo ${x@P}", "echo", "${x@P}"),
    ];
    for (cmd, command, word) in denied {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::DeniedArgument {
                command: (*command).to_string(),
                word: (*word).to_string(),
            }),
            "expected {cmd:?} to be DeniedArgument({command}, {word})"
        );
    }
    for cmd in [
        "echo $HOME",
        "echo ${HOME}",
        "ls *.txt",
        "ls x; echo $?",
        "grep -E \"error$\" /var/log/syslog",
        "grep -c error$ /var/log/syslog",
        "find /var/log -name '*.gz'",
    ] {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            ok(),
            "expected {cmd:?} to be safe"
        );
    }
}

fn denied(command: &str, word: &str) -> Result<(), NotSafe> {
    Err(NotSafe::DeniedArgument {
        command: command.to_string(),
        word: word.to_string(),
    })
}

/// Every backslash-newline outside single quotes is removed from the whole
/// command before any rule reads it, as bash does; inside single quotes it
/// is kept.
#[test]
fn line_continuations_are_removed_before_every_rule() {
    let cases: &[(&str, Result<(), NotSafe>)] = &[
        ("cat < \"$\\\n(touch /tmp/p)\"", Err(NotSafe::Substitution)),
        ("echo \"$\\\n(touch /tmp/p)\"", Err(NotSafe::Substitution)),
        ("echo $\\\n(touch /tmp/p)", Err(NotSafe::Substitution)),
        ("find . '-de'le\\\nte", denied("find", "-delete")),
        ("find . -d'e'le\\\nte", denied("find", "-delete")),
        ("find . \"'\" -dele\\\nte", denied("find", "-delete")),
        (
            "git log '--out'\\\nput=/tmp/x",
            denied("git", "--output=/tmp/x"),
        ),
        ("grep 'a\\\nb' f", ok()),
        ("ls\\\n -la", ok()),
    ];
    for (cmd, expected) in cases {
        assert_eq!(
            &classify_command(cmd, &[], &[]),
            expected,
            "classifying {cmd:?}"
        );
    }
}

/// Rule (a)'s `$` forms are checked before `remove`, `add` and the table, on an
/// added command's arguments and on input-redirection targets.
#[test]
fn dollar_forms_are_checked_on_targets_and_added_commands() {
    let htop = ["htop".to_string()];
    let cases: &[(&str, &[String], Result<(), NotSafe>)] = &[
        (
            "echo x < \"${PROMPT_COMMAND:=x}\"",
            &[],
            denied("echo", "${PROMPT_COMMAND:=x}"),
        ),
        ("cat <${x:=1}", &[], denied("cat", "${x:=1}")),
        ("cat <$[x]", &[], denied("cat", "$[x]")),
        ("cat < ${x@P}", &[], denied("cat", "${x@P}")),
        (
            "htop ${PROMPT_COMMAND:=x}",
            &htop,
            denied("htop", "${PROMPT_COMMAND:=x}"),
        ),
        ("htop $[x=1]", &htop, denied("htop", "$[x=1]")),
        ("wc -l < $F", &[], ok()),
        ("htop $HOME", &htop, ok()),
        ("htop -d 5", &htop, ok()),
    ];
    for (cmd, add, expected) in cases {
        assert_eq!(
            &classify_command(cmd, add, &[]),
            expected,
            "classifying {cmd:?} with add {add:?}"
        );
    }
}

/// The PTY shell is an interactive bash whose history expansion rewrites a
/// `!` outside single quotes before the line is parsed.
#[test]
fn history_expansion_fails_closed() {
    for cmd in ["ls !!", "ls !-2", "cat !$", "echo \"!!\"", "ls !?rm?"] {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            Err(NotSafe::Substitution),
            "expected {cmd:?} to be Substitution"
        );
    }
    for cmd in ["grep '!' f", "git log -- '!'"] {
        assert_eq!(
            classify_command(cmd, &[], &[]),
            ok(),
            "expected {cmd:?} safe"
        );
    }
}

/// What the interactive bash may read differently from the classifier
/// fails closed: control characters, comments, unclosed quotes, a `^`
/// quick substitution, ANSI-C quotes that hide a `!`, named file
/// descriptors and network redirections; and the read-only commands that
/// send data off the host or run a plugin are not safe.
#[test]
fn the_shell_reads_the_command_as_classified() {
    let cases: &[(&str, Result<(), NotSafe>)] = &[
        ("ls\t-la", Err(NotSafe::Unreadable)),
        ("ls\r rm -rf x", Err(NotSafe::Unreadable)),
        ("ls \u{1b}.", Err(NotSafe::Unreadable)),
        ("ls # it's\nrm -rf x", Err(NotSafe::Unreadable)),
        ("ls # x \\\nrm -rf x", Err(NotSafe::Unreadable)),
        ("echo 'abc", Err(NotSafe::Unreadable)),
        ("echo \"abc", Err(NotSafe::Unreadable)),
        ("ls \\", Err(NotSafe::Unreadable)),
        ("ls\n^ls^rm", Err(NotSafe::Substitution)),
        ("echo $'\\'' !!", Err(NotSafe::Substitution)),
        ("echo $\"x\"", Err(NotSafe::Substitution)),
        ("grep 'a\nb!' f", Err(NotSafe::Substitution)),
        ("ls {fd}>/dev/null", Err(NotSafe::Redirection)),
        ("cat </dev/tcp/example.com/80", Err(NotSafe::Redirection)),
        ("cat < /dev/${P}/example.com/80", Err(NotSafe::Redirection)),
        ("dig example.com", Err(NotSafe::NotListed("dig".into()))),
        ("ping example.com", Err(NotSafe::NotListed("ping".into()))),
        ("getent hosts example.com", denied("getent", "hosts")),
        (
            "kubectl get pods --server=https://x",
            denied("kubectl", "--server=https://x"),
        ),
        (
            "kubectl get pods -shttps://x",
            denied("kubectl", "-shttps://x"),
        ),
        (
            "kubectl get pods --kubeconfig /tmp/k",
            denied("kubectl", "--kubeconfig"),
        ),
        (
            "rg --hostname-bin=/tmp/x foo",
            denied("rg", "--hostname-bin=/tmp/x"),
        ),
        (
            "systemctl status x -H example.com",
            denied("systemctl", "-H"),
        ),
        ("echo $#", ok()),
        ("ls a#b", ok()),
        ("grep '^foo' f", ok()),
        ("getent passwd root", ok()),
        ("kubectl get pods -o jsonpath='{.items}'", ok()),
    ];
    for (cmd, expected) in cases {
        assert_eq!(
            &classify_command(cmd, &[], &[]),
            expected,
            "classifying {cmd:?}"
        );
    }
}
