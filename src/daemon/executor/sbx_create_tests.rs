//! The local create argv pins, moved out of `sbx_tests.rs` (M45 05) so that
//! file stays under its hygiene cap. The names of the first two say what
//! they pin: the daemon's local create carries `--static-mcp none`, which
//! keeps dynamic MCP load out of a daemon sandbox, and every cloud create
//! stays without it.

use super::tests::profile as profile_for_pins;
use super::*;
use crate::config::SandboxProfile;
use crate::shell::sbx;
use crate::shell::sbx::CreateShape;

fn profile(allow: &[&str], deny: &[&str]) -> SandboxProfile {
    profile_for_pins(allow, deny)
}

#[test]
fn create_args_none_denies_everything() {
    assert_eq!(
        create_args(
            "de-ghost-r1",
            &NetworkPlan::None,
            &CreateShape::Local {
                memory: "1g".to_string(),
                cpus: 2.0
            },
            "shell",
            &["daemoneye".to_string()],
            &Default::default(),
        ),
        vec![
            "create",
            "--name",
            "de-ghost-r1",
            "--no-progress",
            "--pull",
            "missing",
            "--memory",
            "1g",
            "--cpus",
            "2",
            "--static-mcp",
            "none",
            "--kit",
            "daemoneye",
            "--deny-network",
            "**",
            "shell",
        ]
    );
}

#[test]
fn create_args_proxy_lists_each_deny_and_no_allow() {
    let plan = NetworkPlan::Proxy {
        allow: vec!["a.example".to_string(), "b.example".to_string()],
        deny: vec!["a.example".to_string(), "b.example".to_string()],
    };
    let argv = create_args(
        "n",
        &plan,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    assert_eq!(
        refs,
        vec![
            "create",
            "--name",
            "n",
            "--no-progress",
            "--pull",
            "missing",
            "--memory",
            "1g",
            "--cpus",
            "2",
            "--static-mcp",
            "none",
            "--kit",
            "daemoneye",
            "--deny-network",
            "a.example",
            "--deny-network",
            "b.example",
            "shell",
        ]
    );
}

#[test]
fn local_create_argv_is_unchanged() {
    let profile = profile(&["a.example"], &["c.example"]);
    let plan = sbx::network_plan(&profile).expect("proxy is a known mode");
    let argv = create_args(
        "de-ghost-r1",
        &plan,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    assert_eq!(
        argv,
        vec![
            "create",
            "--name",
            "de-ghost-r1",
            "--no-progress",
            "--pull",
            "missing",
            "--memory",
            "1g",
            "--cpus",
            "2",
            "--static-mcp",
            "none",
            "--kit",
            "daemoneye",
            "--deny-network",
            "c.example",
            "shell",
        ],
        "a local proxy create is byte for byte what it was before this phase, apart from the \
         two new `--static-mcp none` words; its allow hosts still go through \
         policy_allow_args after create"
    );
}

#[test]
fn local_create_carries_static_mcp_none() {
    let local = create_args(
        "de-ghost-r1",
        &NetworkPlan::None,
        &CreateShape::Local {
            memory: "1g".to_string(),
            cpus: 2.0,
        },
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    let i = local
        .iter()
        .position(|a| a == "--static-mcp")
        .expect("a local create carries --static-mcp");
    assert_eq!(local[i + 1], "none", "its value is `none`");

    let cloud = create_args(
        "de-cloud-r1",
        &NetworkPlan::None,
        &CreateShape::Cloud(CloudPlan {
            ttl: "1h".to_string(),
            cpus: "2".to_string(),
            memory: "4g".to_string(),
            platform: None,
            volumes: Vec::new(),
        }),
        "shell",
        &["daemoneye".to_string()],
        &Default::default(),
    );
    assert!(
        !cloud.contains(&"--static-mcp".to_string()),
        "`none` is local-only: {cloud:?}"
    );
}
