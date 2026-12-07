//! `daemoneye restart` — ask the running daemon to restart itself, then wait
//! for the new daemon to answer (M46 08e1).

use std::process;
use std::time::{Duration, Instant};

use crate::ipc::{Request, Response};

use super::ipc_client::{connect, recv, send_request};

/// How long the CLI waits for a daemon with a different pid to answer: the
/// successor's own bound is 60 s, so the CLI adds margin on top.
const WAIT: Duration = Duration::from_secs(75);
const POLL: Duration = Duration::from_millis(250);

/// The pid the answering daemon reports in its `Status` reply, or `None`
/// when nothing answers. The PID file is never read: its payload is
/// diagnostic only.
async fn answering_pid() -> Option<u32> {
    let stream = connect().await.ok()?;
    let (rx, mut tx) = stream.into_split();
    let mut rx = tokio::io::BufReader::new(rx);
    send_request(&mut tx, Request::Status).await.ok()?;
    match recv(&mut rx).await {
        Ok(Response::DaemonStatus(report)) => Some(report.pid),
        _ => None,
    }
}

/// Send `Request::Restart`, then poll for a daemon answering with a different
/// pid. Prints `restarted: pid <old> → pid <new>`, the recorded failure, or
/// the timeout, and exits non-zero on anything but success.
pub async fn run_restart(cancel_running: bool) -> anyhow::Result<()> {
    let stream = match connect().await {
        Ok(s) => s,
        Err(_) => {
            eprintln!("the daemon is not running — start it with: daemoneye daemon");
            process::exit(1);
        }
    };
    let (rx, mut tx) = stream.into_split();
    let mut rx = tokio::io::BufReader::new(rx);
    if let Err(e) = send_request(&mut tx, Request::Restart { cancel_running }).await {
        eprintln!("daemoneye restart: {e:#}");
        process::exit(1);
    }
    let reply = match recv(&mut rx).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("daemoneye restart: {e:#}");
            process::exit(1);
        }
    };
    drop(rx);
    drop(tx);

    let old_pid = match reply {
        Response::Restarting { pid } => pid,
        Response::Error(e) => {
            eprintln!("{e}");
            process::exit(1);
        }
        other => {
            eprintln!("unexpected reply from daemon ({})", other.kind());
            process::exit(1);
        }
    };

    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if let Some(pid) = answering_pid().await
            && pid != old_pid
        {
            println!("restarted: pid {old_pid} → pid {pid}");
            return Ok(());
        }
        tokio::time::sleep(POLL).await;
    }

    if let Some(line) = crate::daemon::restart::failure_record_line() {
        eprintln!("{line}");
    } else {
        eprintln!(
            "the daemon did not come back within {} s — see daemoneye logs",
            WAIT.as_secs()
        );
    }
    process::exit(1);
}

#[cfg(test)]
mod tests {
    #[test]
    fn wait_is_longer_than_the_successor_lock_bound() {
        assert!(
            super::WAIT > crate::daemon::restart::SUCCESSOR_LOCK_WAIT,
            "the CLI's wait must outlast the successor's own 60 s bound"
        );
    }
}
