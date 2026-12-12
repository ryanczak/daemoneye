//! The doctor `daemon` row, split out of `doctor.rs` to keep that file under
//! the M31 hygiene cap. It is never a FAIL: a daemon that is down, wedged or
//! running a replaced binary is a WARN with a remedy.

use super::{Check, DoctorInputs};

/// How long `doctor` waits for the daemon's `Status` reply — the bound
/// `daemon_liveness` gives its `Ping`. `doctor` is what you run when the
/// daemon is in trouble, so it never waits on a socket without one.
const STATUS_BOUND: std::time::Duration = std::time::Duration::from_secs(2);

/// The daemon's `Status` reply, or `None` when it cannot be read: nothing
/// listening, an answer that is not a status, or no answer within
/// [`STATUS_BOUND`].
pub(super) async fn daemon_status() -> Option<crate::ipc::DaemonStatusReport> {
    status_at(&crate::config::default_socket_path(), STATUS_BOUND).await
}

/// [`daemon_status`] against `socket`, giving up after `bound`.
async fn status_at(
    socket: &std::path::Path,
    bound: std::time::Duration,
) -> Option<crate::ipc::DaemonStatusReport> {
    let ask = async {
        let stream = tokio::net::UnixStream::connect(socket).await.ok()?;
        let (rx, mut tx) = stream.into_split();
        let mut rx = tokio::io::BufReader::new(rx);
        crate::cli::commands::ipc_client::send_request(&mut tx, crate::ipc::Request::Status)
            .await
            .ok()?;
        match crate::cli::commands::ipc_client::recv(&mut rx).await {
            Ok(crate::ipc::Response::DaemonStatus(report)) => Some(report),
            _ => None,
        }
    };
    tokio::time::timeout(bound, ask).await.ok().flatten()
}

/// The doctor `daemon` row. A running daemon on a replaced binary warns with
/// the restart remedy; a running daemon on its own binary stays OK, and so
/// does a running daemon whose status could not be read.
pub(super) fn daemon_check(inputs: &DoctorInputs) -> Check {
    if !inputs.daemon_running {
        let detail = if inputs.daemon_unresponsive {
            "not answering"
        } else {
            "not running"
        };
        return Check::warn("daemon", detail, "daemoneye daemon");
    }
    if inputs.daemon_exe_replaced {
        return Check::warn(
            "daemon",
            "running a replaced binary",
            "daemoneye restart — to pick up the new one",
        );
    }
    Check::ok("daemon", "running")
}

#[cfg(test)]
mod tests {
    use super::super::tests::inputs_base;
    use super::super::{DoctorInputs, Level, exit_code};
    use super::{daemon_check, status_at};
    use std::time::{Duration, Instant};

    #[tokio::test]
    async fn doctor_daemon_status_gives_up_on_a_silent_socket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("silent.sock");
        let listener = tokio::net::UnixListener::bind(&socket).expect("bind the test socket");
        // Accept and hold the connection, never answering.
        let holder = tokio::spawn(async move {
            let held = listener.accept().await;
            tokio::time::sleep(Duration::from_secs(60)).await;
            drop(held);
        });
        let started = Instant::now();
        let status = tokio::time::timeout(
            Duration::from_secs(10),
            status_at(&socket, Duration::from_millis(300)),
        )
        .await
        .expect("the status fetch must give up within its bound, not hang");
        assert!(
            status.is_none(),
            "a silent socket is a status that cannot be read"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "gave up after {:?}",
            started.elapsed()
        );
        holder.abort();
    }

    #[test]
    fn doctor_daemon_running_on_its_own_binary_is_ok() {
        let inputs = DoctorInputs {
            daemon_exe_replaced: false,
            ..inputs_base()
        };
        let row = daemon_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
        assert_eq!(row.detail, "running", "{row:?}");
        assert_eq!(exit_code(std::slice::from_ref(&row)), 0);
    }

    #[test]
    fn doctor_warns_on_a_replaced_binary() {
        let inputs = DoctorInputs {
            daemon_exe_replaced: true,
            ..inputs_base()
        };
        let row = daemon_check(&inputs);
        assert_eq!(row.level, Level::Warn, "never a FAIL: {row:?}");
        assert!(
            row.detail.contains("replaced binary"),
            "the warn names the replaced binary: {}",
            row.detail
        );
        assert_eq!(
            row.fix.as_deref(),
            Some("daemoneye restart — to pick up the new one"),
            "{row:?}"
        );
        assert_eq!(exit_code(std::slice::from_ref(&row)), 0);
    }

    #[test]
    fn doctor_daemon_down_stays_a_warn() {
        let inputs = DoctorInputs {
            daemon_running: false,
            ..inputs_base()
        };
        let row = daemon_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert_eq!(row.detail, "not running", "{row:?}");
    }

    #[test]
    fn doctor_daemon_unresponsive_stays_a_warn() {
        let inputs = DoctorInputs {
            daemon_running: false,
            daemon_unresponsive: true,
            ..inputs_base()
        };
        let row = daemon_check(&inputs);
        assert_eq!(row.level, Level::Warn, "{row:?}");
        assert_eq!(row.detail, "not answering", "{row:?}");
    }

    #[test]
    fn doctor_daemon_running_with_an_unreadable_status_is_ok() {
        let inputs = DoctorInputs {
            daemon_running: true,
            daemon_unresponsive: false,
            daemon_exe_replaced: false,
            ..inputs_base()
        };
        let row = daemon_check(&inputs);
        assert_eq!(row.level, Level::Ok, "{row:?}");
    }
}
