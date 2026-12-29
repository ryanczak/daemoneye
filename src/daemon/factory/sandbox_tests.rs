//! The factory's sandbox over a fake `sbx` that does the work on this host:
//! `cp` copies, and `exec` runs the command with a `HOME` of its own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;

use super::*;
use crate::shell::VmRun;

/// The fake's sandbox: every argv it was given, and the directory that is the
/// inside of the sandbox (`home` and `tmp`).
struct FakeVm {
    inside: tempfile::TempDir,
    calls: Arc<Mutex<Vec<Vec<String>>>>,
}

impl FakeVm {
    fn new() -> FakeVm {
        let inside = tempfile::tempdir().expect("tempdir");
        for name in ["home", "tmp"] {
            std::fs::create_dir(inside.path().join(name)).expect("the inside");
        }
        FakeVm {
            inside,
            calls: Arc::default(),
        }
    }

    fn home(&self) -> PathBuf {
        self.inside.path().join("home")
    }

    /// What production calls `sbx` with. `cp` and `exec` do their work; all
    /// else succeeds and says nothing.
    fn runner(&self) -> SbxRunner {
        let (home, calls) = (self.home(), Arc::clone(&self.calls));
        Arc::new(move |argv: Vec<String>| {
            calls.lock().expect("calls").push(argv.clone());
            let ran = fake_sbx(&argv, &home);
            async move { ran }.boxed()
        })
    }

    /// A sandbox as `open` leaves it, without a create.
    fn sandbox(&self) -> FactorySandbox {
        FactorySandbox {
            name: "de-factory-t".into(),
            state: Arc::default(),
            run: self.runner(),
            exec: ExecOpts::default(),
            vm_tmp: self.inside.path().join("tmp").display().to_string(),
        }
    }
}

fn fake_sbx(argv: &[String], home: &Path) -> VmRun {
    let mut cmd = match argv.first().map(String::as_str) {
        Some("cp") => {
            let (_, to) = argv[2].split_once(':').expect("a target");
            let mut cmd = std::process::Command::new("cp");
            cmd.args([&argv[1], to]);
            cmd
        }
        Some("exec") => {
            let mut cmd = std::process::Command::new(&argv[2]);
            cmd.args(&argv[3..]).env("HOME", home);
            cmd
        }
        _ => std::process::Command::new("true"),
    };
    let out = cmd.output().expect("the fake runs");
    VmRun {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

#[tokio::test]
async fn the_run_script_marks_the_end_of_a_command() {
    let vm = FakeVm::new();
    let sandbox = vm.sandbox();
    std::fs::create_dir(vm.home().join("it")).expect("the directory");
    let run = |dir: &str, command: &str, secs| {
        let limit = Duration::from_secs(secs);
        (sandbox.run)(run_args(
            sandbox.name(),
            &sandbox.exec,
            dir,
            command,
            limit,
            "END-1",
        ))
    };
    let ran = run("it", "pwd; echo bad >&2; exit 7", 60).await;
    assert_eq!(
        ran.stdout.trim(),
        vm.home().join("it").display().to_string()
    );
    assert_eq!(ran.stderr, "bad\n\nEND-1 7\n");
    let ran = run("it", "sleep 30", 1).await;
    assert_eq!(ran.stderr, "\nEND-1 124\n");
    // A command that cannot start has no mark.
    let ran = run("nowhere", "true", 60).await;
    assert_eq!(ran.code, Some(125));
    assert!(!ran.stderr.contains("END-1"), "{}", ran.stderr);
}
