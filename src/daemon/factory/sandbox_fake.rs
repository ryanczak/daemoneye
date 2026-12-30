//! A fake `sbx` that does the work on this host: each sandbox is a directory
//! with a `home` and a `tmp`, `cp` copies into it and `exec` runs there.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;

use crate::daemon::executor::ghost_sandbox::test_support::{ok_run, run as vm_run};
use crate::shell::{SbxRunner, VmRun};
use crate::util::UnpoisonExt;

/// Every argv the fake was given, and the directory of its sandboxes.
pub(crate) struct FakeSbx {
    dir: tempfile::TempDir,
    pub(crate) calls: Arc<Mutex<Vec<Vec<String>>>>,
}

impl FakeSbx {
    pub(crate) fn new() -> FakeSbx {
        FakeSbx {
            dir: tempfile::tempdir().expect("tempdir"),
            calls: Arc::default(),
        }
    }

    /// Makes the sandbox `name`, as a create does.
    pub(crate) fn make(&self, name: &str) {
        make(&self.dir.path().join(name));
    }

    /// Where the sandboxes are.
    pub(crate) fn dir(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }

    /// The inside of a sandbox.
    pub(crate) fn home(&self, name: &str) -> PathBuf {
        self.dir.path().join(name).join("home")
    }

    pub(crate) fn tmp(&self, name: &str) -> PathBuf {
        self.dir.path().join(name).join("tmp")
    }

    /// The sandboxes there are.
    pub(crate) fn sandboxes(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.dir.path()).expect("the sandboxes");
        let name = |e: std::io::Result<std::fs::DirEntry>| e.expect("an entry").file_name();
        let mut names: Vec<String> = entries
            .map(|e| name(e).to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// What production calls `sbx` with. What is no work succeeds and says
    /// nothing.
    pub(crate) fn runner(&self) -> SbxRunner {
        let (dir, calls) = (self.dir.path().to_path_buf(), Arc::clone(&self.calls));
        Arc::new(move |argv: Vec<String>| {
            calls.lock().unwrap_or_log().push(argv.clone());
            let dir = dir.clone();
            async move {
                let ran = tokio::task::spawn_blocking(move || answer(&argv, &dir));
                ran.await.expect("the fake answers")
            }
            .boxed()
        })
    }
}

fn make(sandbox: &Path) {
    for name in ["home", "tmp"] {
        std::fs::create_dir_all(sandbox.join(name)).expect("the inside");
    }
}

fn answer(argv: &[String], dir: &Path) -> VmRun {
    let words: Vec<&str> = argv.iter().map(String::as_str).collect();
    let words = words.strip_prefix(&["--cloud"]).unwrap_or(&words);
    // As sbx: a cloud sandbox is not there for a call that does not say so.
    let is_cloud = |arg: &String| arg.starts_with("de-cloud-");
    if words.len() == argv.len() && argv.iter().any(is_cloud) {
        return vm_run(Some(1), "", "ERROR: sandbox not found");
    }
    let is_name = |word: &&str| word.starts_with("de-") && !word.contains([':', '/']);
    let named = words.iter().position(is_name);
    let sandbox = named.map(|at| dir.join(words[at]));
    match (words[0], sandbox) {
        ("version", _) => ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.57.0/version.txt"
        )),
        ("daemon", _) => ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.57.0/daemon-status-running.json"
        )),
        ("ls", _) if words.len() < argv.len() => ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.55.0/cloud-ls-empty.json"
        )),
        ("ls", _) => ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.57.0/ls-empty.json"
        )),
        ("create", Some(sandbox)) => {
            make(&sandbox);
            ok_run("")
        }
        ("rm", Some(sandbox)) => {
            let _ = std::fs::remove_dir_all(sandbox);
            ok_run("")
        }
        ("cp", _) => {
            // `-P`, as sbx: a link comes over as one.
            let there = |word: &str| match word.split_once(':') {
                Some((name, path)) => inside(&dir.join(name), path),
                None => word.to_string(),
            };
            let (from, to) = (there(words[1]), there(words[2]));
            done(std::process::Command::new("cp").args(["-P", &from, &to]))
        }
        ("exec", Some(sandbox)) if !sandbox.exists() => {
            vm_run(Some(1), "", "ERROR: no such sandbox")
        }
        ("exec", Some(sandbox)) => {
            let command = &words[named.unwrap_or_default() + 1..];
            let args = command[1..].iter().map(|arg| inside(&sandbox, arg));
            let mut cmd = std::process::Command::new(command[0]);
            done(cmd.args(args).env("HOME", sandbox.join("home")))
        }
        _ => ok_run(""),
    }
}

/// A path under the sandbox's `/tmp`, on this host.
fn inside(sandbox: &Path, arg: &str) -> String {
    match arg.strip_prefix("/tmp/") {
        Some(rest) => sandbox.join("tmp").join(rest).display().to_string(),
        None => arg.to_string(),
    }
}

fn done(cmd: &mut std::process::Command) -> VmRun {
    let out = cmd.output().expect("the fake runs");
    VmRun {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}
