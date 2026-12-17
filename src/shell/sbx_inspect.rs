//! `sbx inspect` and `sbx port` — argv builders and parsers, pure. A child
//! module of `src/shell/mod.rs`, re-exported from `shell::sbx`. The port
//! spec's shape and its rules live in `config::sandbox_ports`, beside the
//! profile key that validates against them.

use super::sbx::cloud_first;

/// Argv for `sbx inspect <name> --json`.
pub fn inspect_args(name: &str) -> Vec<String> {
    let mut argv = cloud_first(name);
    argv.extend([
        "inspect".to_string(),
        name.to_string(),
        "--json".to_string(),
    ]);
    argv
}

/// Argv for `sbx port ls <name> --json`.
pub fn port_ls_args(name: &str) -> Vec<String> {
    let mut argv = cloud_first(name);
    argv.extend(["port".to_string(), "ls".to_string(), name.to_string()]);
    argv.push("--json".to_string());
    argv
}

/// Argv for `sbx port publish <name> <spec>…`, one spec per port.
pub fn port_publish_args(name: &str, specs: &[String]) -> Vec<String> {
    let mut argv = cloud_first(name);
    argv.extend(["port".to_string(), "publish".to_string(), name.to_string()]);
    argv.extend(specs.iter().cloned());
    argv
}

/// Argv for `sbx port unpublish <name> <spec>…`, one spec per port.
pub fn port_unpublish_args(name: &str, specs: &[String]) -> Vec<String> {
    let mut argv = cloud_first(name);
    argv.extend([
        "port".to_string(),
        "unpublish".to_string(),
        name.to_string(),
    ]);
    argv.extend(specs.iter().cloned());
    argv
}

/// Insert `-p <spec>` for each publish entry before the create's workload
/// (the argv's last element after `create_args`), in the profile's order.
pub fn insert_publish_args(argv: &mut Vec<String>, specs: &[String]) {
    if specs.is_empty() {
        return;
    }
    let workload = argv.pop();
    for spec in specs {
        argv.push("-p".to_string());
        argv.push(spec.clone());
    }
    if let Some(workload) = workload {
        argv.push(workload);
    }
}

/// One published port from `sbx port ls --json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedPort {
    pub host_ip: String,
    pub host_port: u16,
    pub sandbox_port: u16,
    pub protocol: String,
}

#[derive(serde::Deserialize)]
struct RawPort {
    host_ip: String,
    host_port: u16,
    sandbox_port: u16,
    protocol: String,
}

/// Parse one `sbx port ls <name> --json` answer: a bare array of ports.
/// `None` on unparseable JSON; `Some(vec![])` for `[]`.
pub fn parse_port_ls_json(stdout: &str) -> Option<Vec<PublishedPort>> {
    let entries: Vec<RawPort> = serde_json::from_str(stdout.trim()).ok()?;
    Some(
        entries
            .into_iter()
            .map(|p| PublishedPort {
                host_ip: p.host_ip,
                host_port: p.host_port,
                sandbox_port: p.sandbox_port,
                protocol: p.protocol,
            })
            .collect(),
    )
}

/// One sandbox from `sbx inspect <name> --json`. `name` and `state` are
/// the fields DaemonEye must have; every other field defaults when absent.
#[derive(Debug, Clone, PartialEq)]
pub struct SandboxInspect {
    pub name: String,
    pub agent: String,
    pub state: String,
    pub kits: Vec<String>,
    pub cpus: f64,
    pub memory: String,
    pub uptime: String,
    pub ports: Vec<String>,
    pub sessions: u32,
    pub effective_working_dir: String,
}

impl Default for SandboxInspect {
    fn default() -> Self {
        Self {
            name: String::new(),
            agent: String::new(),
            state: String::new(),
            kits: Vec::new(),
            cpus: 0.0,
            memory: String::new(),
            uptime: String::new(),
            ports: Vec::new(),
            sessions: 0,
            effective_working_dir: String::new(),
        }
    }
}

/// Parse one `sbx inspect <name> --json` answer. `None` when the JSON does
/// not parse or `name` / `state` is missing; unknown keys are ignored.
pub fn parse_inspect_json(stdout: &str) -> Option<SandboxInspect> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let name = str_field(&value, "name")?;
    let state = str_field(&value, "state")?;
    Some(SandboxInspect {
        name,
        state,
        agent: str_field(&value, "agent").unwrap_or_default(),
        kits: value
            .get("kits")
            .and_then(serde_json::Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|k| k.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        cpus: value
            .get("cpus")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0),
        memory: str_field(&value, "memory").unwrap_or_default(),
        uptime: str_field(&value, "uptime").unwrap_or_default(),
        ports: value
            .get("ports")
            .and_then(serde_json::Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|p| p.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        sessions: value
            .get("sessions")
            .and_then(serde_json::Value::as_u64)
            .and_then(|s| u32::try_from(s).ok())
            .unwrap_or(0),
        effective_working_dir: str_field(&value, "effective_working_dir").unwrap_or_default(),
    })
}

fn str_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    // ── inspect and ports (M50 09a)
    use super::*;
    use crate::config::sandbox_ports::PortSpec;

    const INSPECT: &str = include_str!("../../tests/fixtures/sbx/v0.56.0/inspect.json");
    const INSPECT_WITH_PORTS: &str =
        include_str!("../../tests/fixtures/sbx/v0.56.0/inspect-with-ports.json");
    const PORT_LS_EMPTY: &str = include_str!("../../tests/fixtures/sbx/v0.56.0/port-ls-empty.json");
    const PORT_LS_ONE: &str = include_str!("../../tests/fixtures/sbx/v0.56.0/port-ls-one.json");
    const PORT_LS_TWO: &str = include_str!("../../tests/fixtures/sbx/v0.56.0/port-ls-two.json");
    const INSPECT_V57: &str = include_str!("../../tests/fixtures/sbx/v0.57.0/inspect.json");
    const INSPECT_WITH_PORTS_V57: &str =
        include_str!("../../tests/fixtures/sbx/v0.57.0/inspect-with-ports.json");
    const PORT_LS_EMPTY_V57: &str =
        include_str!("../../tests/fixtures/sbx/v0.57.0/port-ls-empty.json");
    const PORT_LS_TWO_V57: &str = include_str!("../../tests/fixtures/sbx/v0.57.0/port-ls-two.json");
    const PORT_LS_AFTER_REPEAT_V57: &str =
        include_str!("../../tests/fixtures/sbx/v0.57.0/port-ls-after-repeat.json");

    #[test]
    fn port_argv_builders() {
        assert_eq!(
            inspect_args("de-shell-x"),
            vec!["inspect", "de-shell-x", "--json"]
        );
        assert_eq!(
            port_ls_args("de-shell-x"),
            vec!["port", "ls", "de-shell-x", "--json"]
        );
        assert_eq!(
            port_publish_args("de-shell-x", &["8080".to_string(), "3000/udp".to_string()]),
            vec!["port", "publish", "de-shell-x", "8080", "3000/udp"]
        );
        assert_eq!(
            port_unpublish_args("de-shell-x", &["127.0.0.1:18081:9090/tcp".to_string()]),
            vec![
                "port",
                "unpublish",
                "de-shell-x",
                "127.0.0.1:18081:9090/tcp"
            ]
        );
        assert_eq!(
            inspect_args("de-cloud-x"),
            vec!["--cloud", "inspect", "de-cloud-x", "--json"]
        );
    }

    #[test]
    fn port_ls_parses_the_captured_shapes() {
        assert_eq!(parse_port_ls_json(PORT_LS_EMPTY), Some(vec![]));
        assert_eq!(
            parse_port_ls_json(PORT_LS_ONE),
            Some(vec![PublishedPort {
                host_ip: "127.0.0.1".to_string(),
                host_port: 32768,
                sandbox_port: 8080,
                protocol: "tcp4".to_string(),
            }])
        );
        assert_eq!(
            parse_port_ls_json(PORT_LS_TWO),
            Some(vec![
                PublishedPort {
                    host_ip: "127.0.0.1".to_string(),
                    host_port: 18081,
                    sandbox_port: 9090,
                    protocol: "tcp".to_string(),
                },
                PublishedPort {
                    host_ip: "127.0.0.1".to_string(),
                    host_port: 32768,
                    sandbox_port: 8080,
                    protocol: "tcp4".to_string(),
                },
            ])
        );
    }

    #[test]
    fn port_ls_rejects_garbage() {
        assert_eq!(parse_port_ls_json("not json"), None);
    }

    #[test]
    fn parse_port_ls_json_reads_the_v0_57_0_captures() {
        assert_eq!(parse_port_ls_json(PORT_LS_EMPTY_V57), Some(vec![]));
        assert_eq!(
            parse_port_ls_json(PORT_LS_TWO_V57),
            Some(vec![
                PublishedPort {
                    host_ip: "127.0.0.1".to_string(),
                    host_port: 18081,
                    sandbox_port: 9090,
                    protocol: "tcp".to_string(),
                },
                PublishedPort {
                    host_ip: "127.0.0.1".to_string(),
                    host_port: 32768,
                    sandbox_port: 8080,
                    protocol: "tcp4".to_string(),
                },
            ]),
            "the two-port capture reads whole"
        );
        assert_eq!(
            parse_port_ls_json(PORT_LS_AFTER_REPEAT_V57),
            Some(vec![PublishedPort {
                host_ip: "127.0.0.1".to_string(),
                host_port: 32768,
                sandbox_port: 8080,
                protocol: "tcp4".to_string(),
            }]),
            "a repeated publish reuses the one binding"
        );
    }

    #[test]
    fn parse_inspect_json_reads_the_v0_57_0_captures() {
        assert_eq!(
            parse_inspect_json(INSPECT_V57),
            Some(SandboxInspect {
                name: "m57-probe-a".to_string(),
                agent: "shell".to_string(),
                state: "running".to_string(),
                kits: vec![
                    "docker.io/sbx/shell@sha256:b107e12a8814827b8fa8a923c8f5dc62a3db626ca3c2245edd1767113814fca4"
                        .to_string(),
                ],
                cpus: 1.0,
                memory: "1g".to_string(),
                uptime: "5s".to_string(),
                ports: vec![],
                sessions: 0,
                effective_working_dir: "/home/agent/workspace".to_string(),
            }),
            "the no-ports inspect capture reads whole"
        );
        assert_eq!(
            parse_inspect_json(INSPECT_WITH_PORTS_V57),
            Some(SandboxInspect {
                name: "m57-probe-a".to_string(),
                agent: "shell".to_string(),
                state: "running".to_string(),
                kits: vec![
                    "docker.io/sbx/shell@sha256:b107e12a8814827b8fa8a923c8f5dc62a3db626ca3c2245edd1767113814fca4"
                        .to_string(),
                ],
                cpus: 1.0,
                memory: "1g".to_string(),
                uptime: "9s".to_string(),
                ports: vec![
                    "127.0.0.1:32768->8080/tcp4".to_string(),
                    "127.0.0.1:18081->9090/tcp".to_string(),
                ],
                sessions: 0,
                effective_working_dir: "/home/agent/workspace".to_string(),
            }),
            "the two-port inspect capture reads whole"
        );
    }

    #[test]
    fn inspect_parses_the_captured_shape() {
        assert_eq!(
            parse_inspect_json(INSPECT),
            Some(SandboxInspect {
                name: "m50-probe-ports".to_string(),
                agent: "shell".to_string(),
                state: "running".to_string(),
                kits: vec![
                    "docker.io/sbx/shell@sha256:0644abf3258111ab8aa5e6378ba149bb987de2216f3649d70f31bd9f1d564acc"
                        .to_string(),
                ],
                cpus: 1.0,
                memory: "1g".to_string(),
                uptime: "1s".to_string(),
                ports: vec![],
                sessions: 0,
                effective_working_dir: "/home/agent/workspace".to_string(),
            })
        );
        assert_eq!(
            parse_inspect_json(INSPECT_WITH_PORTS),
            Some(SandboxInspect {
                name: "m50-probe-ports".to_string(),
                agent: "shell".to_string(),
                state: "running".to_string(),
                kits: vec![
                    "docker.io/sbx/shell@sha256:0644abf3258111ab8aa5e6378ba149bb987de2216f3649d70f31bd9f1d564acc"
                        .to_string(),
                ],
                cpus: 1.0,
                memory: "1g".to_string(),
                uptime: "4s".to_string(),
                ports: vec![
                    "127.0.0.1:32768->8080/tcp4".to_string(),
                    "127.0.0.1:18081->9090/tcp".to_string(),
                ],
                sessions: 0,
                effective_working_dir: "/home/agent/workspace".to_string(),
            })
        );
    }

    #[test]
    fn inspect_needs_a_name_and_a_state() {
        assert_eq!(parse_inspect_json("{\"name\":\"x\"}"), None);
        assert_eq!(parse_inspect_json("{\"state\":\"running\"}"), None);
    }

    #[test]
    fn port_specs_parse_sbx_syntax() {
        assert_eq!(
            PortSpec::parse("8080", false),
            Ok(PortSpec {
                host_ip: None,
                host_port: None,
                sandbox_port: 8080,
                protocol: None,
            })
        );
        assert_eq!(
            PortSpec::parse("3000/udp", false),
            Ok(PortSpec {
                host_ip: None,
                host_port: None,
                sandbox_port: 3000,
                protocol: Some("udp".to_string()),
            })
        );
        assert_eq!(
            PortSpec::parse("18081:9090", false),
            Ok(PortSpec {
                host_ip: None,
                host_port: Some(18081),
                sandbox_port: 9090,
                protocol: None,
            })
        );
        assert_eq!(
            PortSpec::parse("127.0.0.1:18081:9090/tcp", false),
            Ok(PortSpec {
                host_ip: Some("127.0.0.1".to_string()),
                host_port: Some(18081),
                sandbox_port: 9090,
                protocol: Some("tcp".to_string()),
            })
        );
        assert_eq!(PortSpec::parse("8080", false).unwrap().to_arg(), "8080");
        assert_eq!(
            PortSpec::parse("3000/udp", false).unwrap().to_arg(),
            "3000/udp"
        );
        assert_eq!(
            PortSpec::parse("18081:9090", false).unwrap().to_arg(),
            "18081:9090"
        );
        assert_eq!(
            PortSpec::parse("127.0.0.1:18081:9090/tcp", false)
                .unwrap()
                .to_arg(),
            "127.0.0.1:18081:9090/tcp"
        );
    }

    #[test]
    fn a_non_loopback_host_ip_is_refused() {
        assert_eq!(
            PortSpec::parse("0.0.0.0:80:80", false),
            Err(
                "port spec \"0.0.0.0:80:80\": only loopback (127.0.0.1) is published; \
                 publish another address by hand with sbx port publish"
                    .to_string()
            )
        );
        assert_eq!(
            PortSpec::parse("192.168.1.5:80:80", false),
            Err(
                "port spec \"192.168.1.5:80:80\": only loopback (127.0.0.1) is published; \
                 publish another address by hand with sbx port publish"
                    .to_string()
            )
        );
    }

    #[test]
    fn bad_ports_and_protocols_are_refused() {
        assert_eq!(
            PortSpec::parse("0", false),
            Err("port spec \"0\": sandbox port must be between 1 and 65535 — got 0".to_string())
        );
        assert_eq!(
            PortSpec::parse("70000", false),
            Err(
                "port spec \"70000\": sandbox port must be a number between 1 and 65535 — got 70000"
                    .to_string()
            )
        );
        assert_eq!(
            PortSpec::parse("80/sctp", false),
            Err(
                "port spec \"80/sctp\": protocol must be one of tcp, tcp4, tcp6, udp, udp4, \
                 udp6 — got sctp"
                    .to_string()
            )
        );
        assert_eq!(
            PortSpec::parse("notaport", false),
            Err(
                "port spec \"notaport\": sandbox port must be a number between 1 and 65535 — got notaport"
                    .to_string()
            )
        );
    }

    #[test]
    fn a_cloud_spec_is_a_port_alone() {
        assert_eq!(
            PortSpec::parse("8080", true),
            Ok(PortSpec {
                host_ip: None,
                host_port: None,
                sandbox_port: 8080,
                protocol: None,
            })
        );
        assert_eq!(
            PortSpec::parse("8080/tcp", true),
            Ok(PortSpec {
                host_ip: None,
                host_port: None,
                sandbox_port: 8080,
                protocol: Some("tcp".to_string()),
            })
        );
        assert_eq!(
            PortSpec::parse("1:8080", true),
            Err(
                "port spec \"1:8080\": a cloud sandbox publishes a port alone \
                 (SANDBOX_PORT or SANDBOX_PORT/tcp)"
                    .to_string()
            )
        );
        assert_eq!(
            PortSpec::parse("8080/udp", true),
            Err(
                "port spec \"8080/udp\": a cloud sandbox publishes a port alone \
                 (SANDBOX_PORT or SANDBOX_PORT/tcp)"
                    .to_string()
            )
        );
    }

    #[test]
    fn publish_args_go_before_the_workload() {
        let mut argv: Vec<String> = ["create", "--name", "n", "shell"]
            .into_iter()
            .map(str::to_string)
            .collect();
        insert_publish_args(
            &mut argv,
            &["8080".to_string(), "127.0.0.1:3000:3000".to_string()],
        );
        assert_eq!(
            argv,
            vec![
                "create",
                "--name",
                "n",
                "-p",
                "8080",
                "-p",
                "127.0.0.1:3000:3000",
                "shell"
            ]
        );
    }
}
