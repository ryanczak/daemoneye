//! The doctor `daemon` row, split out of `doctor.rs` to keep that file under
//! the M31 hygiene cap. It is never a FAIL: a daemon that is down, wedged or
//! running a replaced binary is a WARN with a remedy.

use super::{Check, DoctorInputs};

/// The daemon's `Status` reply, or `None` when nothing answers like a
/// DaemonEye daemon. The same socket round-trip `answering_pid` does in the
/// restart command.
pub(super) async fn daemon_status() -> Option<crate::ipc::DaemonStatusReport> {
    let stream = crate::cli::commands::ipc_client::connect().await.ok()?;
    let (rx, mut tx) = stream.into_split();
    let mut rx = tokio::io::BufReader::new(rx);
    crate::cli::commands::ipc_client::send_request(&mut tx, crate::ipc::Request::Status)
        .await
        .ok()?;
    match crate::cli::commands::ipc_client::recv(&mut rx).await {
        Ok(crate::ipc::Response::DaemonStatus(report)) => Some(report),
        _ => None,
    }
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
    use super::daemon_check;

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
