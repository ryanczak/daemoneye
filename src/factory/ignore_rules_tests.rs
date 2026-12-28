use super::rules_from_top;
use std::path::Path;
use std::process::Command;

fn untracked(root: &Path, args: &[&str]) -> Vec<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "core.excludesFile=/dev/null"])
        .args(["ls-files", "-o", "-z"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect();
    names.sort();
    names
}

/// Git reads the ignore files where they are, and then the one file made of
/// them. Both must hide the same files; returns those that are not hidden.
fn same_at_the_top(root: &Path, ignores: &[(&str, &str)]) -> Vec<String> {
    let mut rules = Vec::new();
    for (dir, text) in ignores {
        std::fs::write(root.join(dir).join(".gitignore"), text).expect("write");
        rules.extend(rules_from_top(dir.as_bytes(), text.as_bytes()));
    }
    let init = Command::new("git").args(["init", "-q"]).arg(root).status();
    assert!(init.expect("git runs").success());
    let one = root.with_extension("rules");
    std::fs::write(&one, &rules).expect("write");

    let theirs = untracked(root, &["--exclude-standard"]);
    let from = format!("--exclude-from={}", one.display());
    assert_eq!(
        untracked(root, &[&from]),
        theirs,
        "{ignores:?} became {}",
        String::from_utf8_lossy(&rules)
    );
    theirs
}

#[test]
fn the_rules_mean_the_same_at_the_top() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("repo");
    let files = [
        "a.log",
        "keep.log",
        "build/x",
        "sub/build/x",
        "sub/a.log",
        "sub/only.txt",
        "sub/deep/only.txt",
        "sub/deep/keep.log",
        "sub/tied/b.txt",
        "sub/deep/tied/b.txt",
        "sub/mid/c/d.txt",
        "sub/deep/mid/c/d.txt",
        "sub/dironly",
        "sub/deep/dironly/x",
        "sub/#hash",
        "sub/!bang",
        "sub/trail ",
        "sub/trail",
        "sub/all/1/z.o",
        "sub/all/2/3/z.o",
        "we[i]rd*/x.tmp",
        "we[i]rd*/y.txt",
        "weird/x.tmp",
        "bom.txt",
        "crlf.txt",
    ];
    for name in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, "x").expect("write");
    }
    let ignores: [(&str, &str); 4] = [
        (
            "",
            "\u{feff}bom.txt\n# a comment\n\n*.log\n!keep.log\n/build/\ncrlf.txt\r\n",
        ),
        (
            "sub/",
            "only.txt\n/tied/b.txt\nmid/c\ndironly/\n\\#hash\n\\!bang\ntrail\\ \nall/**/z.o\n",
        ),
        ("sub/deep/", "!only.txt\nkeep.log\n"),
        ("we[i]rd*/", "*.tmp\n"),
    ];
    let theirs = same_at_the_top(&root, &ignores);
    // The fixture hides some files and leaves others at each level.
    for (name, seen) in [
        ("sub/a.log", false),
        ("keep.log", true),
        ("sub/build/x", true),
        ("sub/deep/only.txt", true),
        ("sub/deep/tied/b.txt", true),
        ("weird/x.tmp", true),
        ("we[i]rd*/x.tmp", false),
    ] {
        assert_eq!(theirs.contains(&name.to_string()), seen, "{name}");
    }
}

#[test]
fn odd_ignore_lines_mean_the_same_at_the_top() {
    let files = [
        "f",
        "cache/x",
        "cache\r/x",
        "d/x",
        "sub/f",
        "sub/cache/x",
        "sub/new/x",
        "sub/deep/cache/x",
        "sub/deep/f",
        "sub/deep/f ",
        "sub/a\\/x",
    ];
    // Each text, and how many of the files it hides at the top.
    let rows = [
        ("  \n", 0),
        ("/\n", 0),
        ("//\n", 0),
        ("/ \n", 0),
        ("!\n", 0),
        (" \r\n", 0),
        ("cache/ \n", 3),
        ("cache/  \r\n", 3),
        ("cache/\n!\n", 3),
        ("cache/\n!/\n", 3),
        ("cache/\n!  \n", 3),
        ("cache/\r\r\n", 0),
        ("cache\r\r\n", 1),
        ("cache/ \r\r\n", 0),
        ("f\\ \n", 1),
        ("f\\  \n", 1),
        ("f \\\n", 0),
        ("f", 3),
        ("f\0/g\n", 3),
        ("#\n \n", 0),
    ];
    for (text, hidden) in rows {
        for dir in ["", "sub/"] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let root = tmp.path().join("repo");
            for name in files {
                let path = root.join(name);
                std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
                std::fs::write(path, "x").expect("write");
            }
            let seen = same_at_the_top(&root, &[(dir, text)]);
            if dir.is_empty() {
                // The ignore file itself is one more.
                assert_eq!(files.len() + 1 - seen.len(), hidden, "{text:?}");
            }
        }
    }
}

#[test]
fn a_line_break_in_a_directory_name_is_no_new_rule() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("repo");
    for name in ["a\nb/cache/x", "a\nb/y", "a b/cache/x", "b/cache/x"] {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, "x").expect("write");
    }
    let seen = same_at_the_top(&root, &[("a\nb/", "cache/\n")]);
    assert!(!seen.contains(&"a\nb/cache/x".to_string()));
}
