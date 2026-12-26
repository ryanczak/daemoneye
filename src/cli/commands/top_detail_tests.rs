use super::*;

#[test]
fn a_detail_row_uses_the_daemons_in_flight_runs() {
    use crate::daemon::run::{
        RunId, RunKind, TurnLogEvent, TurnLogRecord, append_turn_event, turn_log_file,
    };

    let _g = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    // A running run whose log went quiet past the 10 s grace window: its
    // mtime is set back an hour.
    let id = RunId::parse("7eb9151d45fa49f1").unwrap();
    append_turn_event(&TurnLogRecord {
        timestamp: "2026-10-25T09:00:00Z".to_string(),
        run_id: id.clone(),
        event: TurnLogEvent::RunStarted {
            kind: RunKind::Ghost {
                runbook: "disk-full-l4".into(),
                trigger: "webhook".into(),
            },
        },
    });
    let stale = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let ft = filetime::FileTime::from_system_time(stale);
    filetime::set_file_mtime(turn_log_file(&id), ft).unwrap();

    let now = Utc::now();
    let log = crate::daemon::run::read_turn_log(&id);

    // The daemon does not name the run: it is dead.
    let held: Vec<String> = vec!["other-run".to_string()];
    let row = detail_row(&id, &log, now, Some(&held)).expect("a row from the log");
    assert_eq!(
        row.liveness,
        Liveness::Dead,
        "a running run the daemon's in_flight list does not name, its log quiet past the grace window, reads Dead"
    );

    // The daemon holds it: live, however quiet its log (M53 05a).
    let row =
        detail_row(&id, &log, now, Some(&[id.as_str().to_string()])).expect("a row from the log");
    assert_eq!(
        row.liveness,
        Liveness::Live,
        "the daemon holds the run: it is running, however quiet its log"
    );

    // No daemon answer: the old rule stands.
    let row = detail_row(&id, &log, now, None).expect("a row from the log");
    assert_eq!(row.liveness, Liveness::Stale);
}
