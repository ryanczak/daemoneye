//! The `[[HOST_IP:]HOST_PORT:]SANDBOX_PORT[/PROTOCOL]` port spec: sbx's
//! syntax, checked in the config layer before any `sbx port publish` runs.

/// One parsed port spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortSpec {
    pub host_ip: Option<String>,
    pub host_port: Option<u16>,
    pub sandbox_port: u16,
    pub protocol: Option<String>,
}

impl PortSpec {
    /// Parse one spec in sbx's syntax with DaemonEye's rules on top. With
    /// `cloud`, only `SANDBOX_PORT` or `SANDBOX_PORT/tcp` is allowed. Every
    /// refusal names the spec.
    pub fn parse(s: &str, cloud: bool) -> Result<PortSpec, String> {
        let refuse = |reason: &str| format!("port spec \"{s}\": {reason}");
        let (spec, protocol) = match s.split_once('/') {
            Some((spec, protocol)) => (spec, Some(protocol.to_string())),
            None => (s, None),
        };
        if let Some(protocol) = &protocol
            && !matches!(
                protocol.as_str(),
                "tcp" | "tcp4" | "tcp6" | "udp" | "udp4" | "udp6"
            )
        {
            return Err(refuse(&format!(
                "protocol must be one of tcp, tcp4, tcp6, udp, udp4, udp6 — got {protocol}"
            )));
        }
        let port = |text: &str, what: &str| -> Result<u16, String> {
            text.parse::<u16>().map_err(|_| {
                refuse(&format!(
                    "{what} must be a number between 1 and 65535 — got {text}"
                ))
            })
        };
        let (host_ip, host_port, sandbox_port) = match spec.split(':').collect::<Vec<_>>()[..] {
            [sandbox] => (None, None, port(sandbox, "sandbox port")?),
            [host, sandbox] => {
                let host_port = port(host, "host port")?;
                (None, Some(host_port), port(sandbox, "sandbox port")?)
            }
            [ip, host, sandbox] => (
                Some(ip.to_string()),
                Some(port(host, "host port")?),
                port(sandbox, "sandbox port")?,
            ),
            _ => {
                return Err(refuse(
                    "expected [[HOST_IP:]HOST_PORT:]SANDBOX_PORT[/PROTOCOL]",
                ));
            }
        };
        for (what, n) in [
            ("host port", host_port),
            ("sandbox port", Some(sandbox_port)),
        ] {
            if let Some(n) = n
                && n == 0
            {
                return Err(refuse(&format!(
                    "{what} must be between 1 and 65535 — got 0"
                )));
            }
        }
        if let Some(ip) = &host_ip
            && ip != "127.0.0.1"
        {
            return Err(refuse(
                "only loopback (127.0.0.1) is published; publish another address by hand \
                 with sbx port publish",
            ));
        }
        if cloud
            && (host_ip.is_some()
                || host_port.is_some()
                || protocol.as_deref().is_some_and(|p| p != "tcp"))
        {
            return Err(refuse(
                "a cloud sandbox publishes a port alone (SANDBOX_PORT or SANDBOX_PORT/tcp)",
            ));
        }
        Ok(PortSpec {
            host_ip,
            host_port,
            sandbox_port,
            protocol,
        })
    }

    /// The spec's sbx form: the string `parse` accepted, rebuilt.
    pub fn to_arg(&self) -> String {
        let mut out = String::new();
        if let Some(ip) = &self.host_ip {
            out.push_str(ip);
            out.push(':');
        }
        if let Some(host) = self.host_port {
            out.push_str(&host.to_string());
            out.push(':');
        }
        out.push_str(&self.sandbox_port.to_string());
        if let Some(protocol) = &self.protocol {
            out.push('/');
            out.push_str(protocol);
        }
        out
    }
}
