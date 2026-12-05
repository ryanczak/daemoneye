//! A stdio server's process: its command, a cleared environment, and the
//! task that drains its stderr into the daemon log.

use crate::config::StdioServer;
use anyhow::Result;
use tokio::io::AsyncReadExt;
use tokio::process::{ChildStderr, Command};

/// The daemon variables a stdio server inherits, when set. Everything else
/// is cleared, so the daemon's API keys never reach a server unasked;
/// `env_passthrough` adds names and `env` sets values.
const BASE_ENV: [&str; 7] = [
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR",
];

/// A logged stderr line is cut to this many characters.
const STDERR_LINE_CHARS: usize = 1000;

/// A stderr line longer than this is logged in pieces, so a server that
/// never writes a newline cannot grow the buffer without bound.
const STDERR_BUFFER_CAP: usize = 64 * 1024;

/// The server's command: `command` + `args`, the cleared environment, `cwd`.
pub(crate) fn command(server: &StdioServer) -> Result<Command> {
    let program = server.command.as_str();
    anyhow::ensure!(!program.trim().is_empty(), "a stdio server needs a command");
    let mut cmd = Command::new(program);
    cmd.args(&server.args).env_clear();
    let inherited = BASE_ENV
        .iter()
        .copied()
        .chain(server.env_passthrough.iter().map(String::as_str));
    for var in inherited {
        if let Some(value) = std::env::var_os(var) {
            cmd.env(var, value);
        }
    }
    cmd.envs(&server.env);
    if let Some(cwd) = &server.cwd {
        cmd.current_dir(cwd);
    }
    Ok(cmd)
}

/// Log the server's stderr at debug, line by line, masked and cut.
pub(crate) fn drain_stderr(name: String, mut stderr: ChildStderr) {
    tokio::spawn(async move {
        let mut pending: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = match stderr.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            pending.extend_from_slice(&chunk[..n]);
            while let Some(end) = pending.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = pending.drain(..=end).collect();
                log_line(&name, &line[..line.len() - 1]);
            }
            if pending.len() > STDERR_BUFFER_CAP {
                log_line(&name, &pending);
                pending.clear();
            }
        }
        if !pending.is_empty() {
            log_line(&name, &pending);
        }
    });
}

fn log_line(name: &str, line: &[u8]) {
    let text = String::from_utf8_lossy(line);
    let masked = crate::ai::mask_sensitive(&text);
    let cut: String = masked.chars().take(STDERR_LINE_CHARS).collect();
    log::debug!("mcp[{name}] stderr: {cut}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(command: &str) -> StdioServer {
        StdioServer {
            command: command.to_string(),
            ..StdioServer::default()
        }
    }

    #[test]
    fn command_is_passed_verbatim() {
        let cmd = command(&server(" /opt/x ")).expect("a non-blank command builds");
        assert_eq!(cmd.as_std().get_program(), " /opt/x ");
        let err = command(&server("  ")).expect_err("a blank command is refused");
        assert!(err.to_string().contains("needs a command"), "{err}");
    }
}
