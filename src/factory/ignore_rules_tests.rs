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
/// them. Both must hide the same files.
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
    let mut rules = Vec::new();
    for (dir, text) in ignores {
        std::fs::write(root.join(dir).join(".gitignore"), text).expect("write");
        rules.extend(rules_from_top(dir.as_bytes(), text.as_bytes()));
    }
    let init = Command::new("git").args(["init", "-q"]).arg(&root).status();
    assert!(init.expect("git runs").success());
    let one = tmp.path().join("rules");
    std::fs::write(&one, &rules).expect("write");

    let theirs = untracked(&root, &["--exclude-standard"]);
    let from = format!("--exclude-from={}", one.display());
    assert_eq!(
        untracked(&root, &[&from]),
        theirs,
        "{}",
        String::from_utf8_lossy(&rules)
    );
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
