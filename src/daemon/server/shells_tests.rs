use super::*;
use crate::shell::InFlight;
use crate::shell::Owner;
use std::sync::Arc;

// ── Shared fixtures ───────────────────────────────────────────────────

/// A real in-process PTY host serving the configured socket for `id`:
/// a bash session whose `.cast` the returned path points at, with the
/// per-id instance lock held (leaked) so `host_is_alive` reads it as live
/// exactly as a real host would. Fourth copy of the fixture — the
/// registry's `spawn` is a parameter so tests can pass this instead of a
/// detached launch, which cannot run under a test binary.
pub(crate) async fn spawn_in_process_host(id: crate::shell::ShellId) -> anyhow::Result<()> {
    use anyhow::Context as _;

    let dir = tempfile::tempdir().context("tempdir for cast")?;
    let cast = dir.path().join(format!("{}.cast", id.as_str()));
    let backend = crate::shell::PtyBackend::spawn("bash", &[], 24, 80, 100, &cast, 0)
        .context("spawning bash")?;
    let lock =
        crate::daemon::instance::InstanceLock::acquire(&crate::shell::lock_path(id.as_str()))
            .context("holding the per-id instance lock")?;
    let socket = crate::shell::socket_path(id.as_str());
    let listener = crate::shell::bind(&socket)
        .await
        .context("binding the in-process host's socket")?;
    tokio::spawn(crate::shell::serve(listener, Arc::clone(&backend)));
    std::mem::forget(lock);
    std::mem::forget(dir);
    Ok(())
}

/// The one response line `tx` produced, parsed.
pub(crate) fn parse_response(tx: &[u8]) -> Response {
    let text = String::from_utf8_lossy(tx);
    serde_json::from_str::<Response>(
        text.lines()
            .next()
            .expect("the handler wrote one response line"),
    )
    .expect("the response line parses")
}

// ── Tests ─────────────────────────────────────────────────────────────

/// Write a cast (header only) named `<id>`.cast into the logs dir, and its
/// index when `meta` is given.
fn write_recording(id: &str, meta: Option<serde_json::Value>) {
    let dir = crate::config::shell_logs_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let cast = dir.join(format!("{id}.cast"));
    std::fs::write(&cast, "{\"version\":2,\"width\":80,\"height\":24}\n").unwrap();
    if let Some(meta) = meta {
        std::fs::write(meta_path_for(&cast), meta.to_string()).unwrap();
    }
}

async fn log_list(
    since: Option<u64>,
    host: Option<&str>,
    owner: Option<&str>,
    limit: Option<usize>,
) -> (Vec<String>, usize, Vec<ShellLogInfo>) {
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_log_list(&mut tx, since, host, owner, limit)
        .await
        .unwrap();
    let Response::ShellLogList { logs, total } = parse_response(&tx) else {
        panic!("expected a ShellLogList response, got {tx:?}");
    };
    (logs.iter().map(|l| l.id.clone()).collect(), total, logs)
}

/// A recording written through the real `CastWriter`: a prompt, two
/// typed commands with their echo and output, and (with `indexed`) the
/// index naming both commands at their output lines. Returns the dir.
fn two_command_recording(id: &str, indexed: bool) -> std::path::PathBuf {
    use crate::shell::{CastWriter, CommandRecord, MetaIndex};
    use std::time::Duration;
    let dir = crate::config::shell_logs_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let cast = dir.join(format!("{id}.cast"));
    let at = Duration::from_secs_f64;
    let mut w = CastWriter::create(&cast, 100, 30, 17).unwrap();
    w.write_output(at(0.1), b"$ ").unwrap(); // event 0
    w.write_input(at(1.0), b"echo one\n").unwrap();
    w.write_output(at(1.1), b"echo one\r\n").unwrap(); // event 1
    let first0 = w.byte_len();
    w.write_output(at(1.2), b"one\r\n").unwrap(); // event 2
    let end0 = w.byte_len();
    w.write_output(at(1.3), b"$ ").unwrap(); // event 3
    w.write_input(at(2.0), b"echo two\n").unwrap();
    w.write_output(at(2.1), b"echo two\r\n").unwrap(); // event 4
    let first1 = w.byte_len();
    w.write_output(at(2.2), b"two\r\n").unwrap(); // event 5
    let end1 = w.byte_len();
    drop(w);
    if indexed {
        let record = |command: &str, exit_code, first_byte, end_byte| CommandRecord {
            index: 0,
            command: command.to_string(),
            started: 0.0,
            ended: 0.0,
            exit_code,
            first_byte,
            end_byte,
        };
        let meta = MetaIndex {
            shell_id: "s4".into(),
            cast: format!("{id}.cast"),
            started_unix: 17,
            commands: vec![
                record("echo one", 0, first0, end0),
                record("echo two", 3, first1, end1),
            ],
            owner: None,
            host: None,
        };
        meta.save(&meta_path_for(&cast)).unwrap();
    }
    dir
}

#[tokio::test]
async fn shell_log_read_returns_events_and_where_each_command_begins() {
    let (_guard, _dir) = crate::test_home();
    two_command_recording("s4-17", true);
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_log_read(&mut tx, "s4-17").await.unwrap();
    let Response::ShellLog {
        id,
        rows,
        cols,
        events,
        commands,
        truncated,
    } = parse_response(&tx)
    else {
        panic!("expected a ShellLog response, got {tx:?}");
    };
    assert_eq!(
        (id.as_str(), rows, cols),
        ("s4-17", 30, 100),
        "the header's size"
    );
    let data: Vec<&str> = events.iter().map(|e| e.data.as_str()).collect();
    assert_eq!(
        data,
        [
            "$ ",
            "echo one\r\n",
            "one\r\n",
            "$ ",
            "echo two\r\n",
            "two\r\n"
        ],
        "every output event in order; input events are not output"
    );
    assert_eq!(events[4].t, 2.1, "each event keeps its time");
    let marks: Vec<(usize, &str, i32)> = commands
        .iter()
        .map(|c| (c.event, c.command.as_str(), c.exit_code))
        .collect();
    assert_eq!(
        marks,
        [(1, "echo one", 0), (4, "echo two", 3)],
        "a command begins at the output after it was typed"
    );
    assert!(!truncated);
}

#[test]
fn shell_log_read_marks_at_the_output_when_nothing_was_typed() {
    let (_guard, _dir) = crate::test_home();
    let dir = two_command_recording("s4-17", true);
    let cast = dir.join("s4-17.cast");
    let text = std::fs::read_to_string(&cast).unwrap();
    let no_input: String = text
        .split_inclusive('\n')
        .map(|l| if l.contains(", \"i\", ") { " \n" } else { l })
        .collect();
    // Blanking the "i" lines moves no other line, but re-derive the
    // offsets from the new text anyway rather than trust that.
    std::fs::write(&cast, &no_input).unwrap();
    let mut meta = crate::shell::MetaIndex::load(&meta_path_for(&cast)).unwrap();
    let line_start = |needle: &str| no_input.find(needle).unwrap() as u64;
    meta.commands[0].first_byte = line_start("[1.2,");
    meta.commands[0].end_byte = line_start("[1.3,");
    meta.commands[1].first_byte = line_start("[2.2,");
    meta.commands[1].end_byte = no_input.len() as u64;
    meta.save(&meta_path_for(&cast)).unwrap();
    let log = read_shell_log(&dir, "s4-17", LOG_READ_CAP).unwrap();
    let marks: Vec<usize> = log.commands.iter().map(|c| c.event).collect();
    assert_eq!(
        marks,
        [2, 5],
        "with no typed line, the command's own output"
    );
}

#[test]
fn shell_log_read_refuses_what_it_cannot_read() {
    let (_guard, _dir) = crate::test_home();
    let dir = two_command_recording("s4-17", false);
    let bare = read_shell_log(&dir, "s4", LOG_READ_CAP).err().unwrap();
    assert!(bare.contains("not a log id"), "{bare}");
    let missing = read_shell_log(&dir, "s9-99", LOG_READ_CAP).err().unwrap();
    assert!(missing.contains("no recording named s9-99"), "{missing}");
    let unindexed = read_shell_log(&dir, "s4-17", LOG_READ_CAP).unwrap();
    assert_eq!(
        unindexed.events.len(),
        6,
        "an unindexed recording still reads"
    );
    assert!(unindexed.commands.is_empty(), "but has no command marks");
    let cast = dir.join("s4-17.cast");
    let mut text = std::fs::read_to_string(&cast).unwrap();
    text.push_str("[3.0, \"o\", \"unfinish");
    std::fs::write(&cast, text).unwrap();
    let live = read_shell_log(&dir, "s4-17", LOG_READ_CAP).unwrap();
    assert_eq!(live.events.len(), 6, "a partial last line is skipped");
}

#[test]
fn shell_log_read_drops_the_oldest_events_past_the_cap() {
    let (_guard, _dir) = crate::test_home();
    let dir = two_command_recording("s4-17", true);
    // The last three events ("$ ", "echo two\r\n", "two\r\n") are 17 bytes.
    let log = read_shell_log(&dir, "s4-17", 17).unwrap();
    assert!(log.truncated);
    let data: Vec<&str> = log.events.iter().map(|e| e.data.as_str()).collect();
    assert_eq!(data, ["$ ", "echo two\r\n", "two\r\n"]);
    let marks: Vec<(usize, &str)> = log
        .commands
        .iter()
        .map(|c| (c.event, c.command.as_str()))
        .collect();
    assert_eq!(
        marks,
        [(1, "echo two")],
        "a dropped command goes; the rest shift"
    );
}

/// P2's preservation test, at the scale the old O(lines × commands) walk
/// was written for: a few hundred commands, some typed and some output-only
/// markers, every one mapped to its own start and to no other command's.
#[test]
fn shell_log_read_matches_each_command_to_its_own_start_across_many_commands() {
    use crate::shell::{CastWriter, CommandRecord, MetaIndex};
    use std::time::Duration;
    let (_guard, dir) = crate::test_home();
    let cast = dir.path().join("s9-7.cast");
    let mut w = CastWriter::create(&cast, 100, 30, 1).unwrap();
    let mut records: Vec<CommandRecord> = Vec::new();
    let at = 0.0f64;
    w.write_output(Duration::from_secs_f64(at), b"$ ").unwrap(); // event 0
    for i in 0..300usize {
        let typed = i % 3 != 2;
        if typed {
            let line = format!("cmd-{i}\n");
            w.write_input(Duration::from_secs_f64(at), line.as_bytes())
                .unwrap();
            w.write_output(
                Duration::from_secs_f64(at),
                format!("cmd-{i}\r\n").as_bytes(),
            )
            .unwrap();
        } else {
            w.write_output(
                Duration::from_secs_f64(at),
                format!("out-{i}\r\n").as_bytes(),
            )
            .unwrap();
        }
        let first = w.byte_len();
        w.write_output(
            Duration::from_secs_f64(at),
            format!("body-{i}\r\n").as_bytes(),
        )
        .unwrap();
        let end = w.byte_len();
        records.push(CommandRecord {
            index: i as u32,
            command: format!("cmd or out {i}"),
            started: at,
            ended: at,
            exit_code: 0,
            first_byte: first,
            end_byte: end,
        });
    }
    drop(w);
    let meta = MetaIndex {
        shell_id: "s9".into(),
        cast: "s9-7.cast".into(),
        started_unix: 1,
        commands: records,
        owner: None,
        host: None,
    };
    let meta_path = cast.with_extension("meta.json");
    meta.save(&meta_path).unwrap();
    // `read_shell_log` loads the index from the same directory by name.
    let dir = dir.path().to_path_buf();

    let log = read_shell_log(&dir, "s9-7", LOG_READ_CAP).unwrap();
    assert_eq!(log.commands.len(), 300, "every record read");
    // Each record's window is the events its own body covers — from the
    // line its `first_byte` opens to the line its `end_byte` closes — so a
    // mark must land inside it or not at all.
    for (k, c) in log.commands.iter().enumerate() {
        let cand = log.events[c.event].data.clone();
        let own_body = format!("body-{k}\r\n");
        let own_open = if k % 3 == 2 {
            format!("out-{k}\r\n")
        } else {
            format!("cmd-{k}\r\n")
        };
        assert!(
            cand == own_open || cand == own_body,
            "mark {k} must name command {k}'s opening or body line, got {cand:?}"
        );
    }
    assert!(!log.truncated);
}

/// A cast too large to read whole: `read_shell_log` must read only the
/// bounded tail, so a recording with invalid UTF-8 bytes in its early body —
/// which `read_to_string` rejects wholesale — still reads, with the tail's
/// output capped and the last event intact.
#[test]
fn shell_log_read_reads_only_the_tail_of_a_large_cast() {
    let (_guard, dir) = crate::test_home();
    let cast = dir.path().join("s5-3.cast");
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(b"{\"version\":2,\"width\":80,\"height\":24}\n");
    body.extend_from_slice(b"[0.0, \"o\", \"\xff\xfe\"]\n");
    let line = format!("[0.5, \"o\", \"{}\"]\n", "x".repeat(60));
    for _ in 0..20_000 {
        body.extend_from_slice(line.as_bytes());
    }
    body.extend_from_slice(b"[9.0, \"o\", \"LAST\"]\n");
    std::fs::write(&cast, &body).unwrap();

    let log = read_shell_log(dir.path(), "s5-3", 1024).unwrap();
    assert!(log.truncated);
    assert_eq!(log.events.last().unwrap().data, "LAST");
    let total: usize = log.events.iter().map(|e| e.data.len()).sum();
    assert!(total <= 1024, "kept {total} bytes of output past cap 1024");
}

/// A command whose window began in the bytes the tail skipped has no
/// readable start: it goes, and only the command whose window is inside the
/// tail keeps a mark, at its first line's event.
///
/// The body is long in bytes but short in output: about 1.3 MB of `"m"`
/// lines (which parse but make no events) push the early command's window
/// past the 1 MiB tail floor, while the tail's few `"o"` events stay under
/// the cap. So the cap drops nothing, and only the pre-walk `None` fill can
/// keep `early` from opening at event 0 on the walk's first line.
#[test]
fn shell_log_read_drops_a_command_that_began_before_the_tail() {
    use crate::shell::{CommandRecord, MetaIndex, meta_path_for};
    let (_guard, dir) = crate::test_home();
    let cast = dir.path().join("s6-4.cast");
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(b"{\"version\":2,\"width\":80,\"height\":24}\n");
    let early_first = body.len() as u64;
    for _ in 0..100 {
        body.extend_from_slice(b"[0.1, \"o\", \"early\"]\n");
    }
    let early_end = body.len() as u64;
    let filler = format!("[1.0, \"m\", \"{}\"]\n", "z".repeat(100));
    for _ in 0..12_000 {
        body.extend_from_slice(filler.as_bytes());
    }
    let late_first = body.len() as u64;
    body.extend_from_slice(b"[8.0, \"o\", \"A\"]\n");
    body.extend_from_slice(b"[8.1, \"o\", \"B\"]\n");
    let late_end = body.len() as u64;
    body.extend_from_slice(b"[9.0, \"o\", \"LAST\"]\n");
    std::fs::write(&cast, &body).unwrap();
    let record = |command: &str, exit_code, first_byte, end_byte| CommandRecord {
        index: 0,
        command: command.to_string(),
        started: 0.0,
        ended: 0.0,
        exit_code,
        first_byte,
        end_byte,
    };
    let meta = MetaIndex {
        shell_id: "s6".into(),
        cast: "s6-4.cast".into(),
        started_unix: 4,
        commands: vec![
            record("early", 0, early_first, early_end),
            record("late", 1, late_first, late_end),
        ],
        owner: None,
        host: None,
    };
    meta.save(&meta_path_for(&cast)).unwrap();

    let log = read_shell_log(dir.path(), "s6-4", 256).unwrap();
    assert!(log.truncated, "the tail skipped the early bytes");
    let data: Vec<&str> = log.events.iter().map(|e| e.data.as_str()).collect();
    assert_eq!(data, ["A", "B", "LAST"], "the cap dropped nothing");
    let marks: Vec<(usize, &str)> = log
        .commands
        .iter()
        .map(|c| (c.event, c.command.as_str()))
        .collect();
    assert_eq!(
        marks,
        [(0, "late")],
        "only the in-tail command keeps a mark, at its first line"
    );
}

#[tokio::test]
async fn shell_log_list_is_newest_first_and_filters() {
    let (_guard, _dir) = crate::test_home();
    let cmd = |c: &str| {
        serde_json::json!({"index": 0, "command": c, "started": 0.0,
            "ended": 0.0, "exit_code": 0, "first_byte": 0, "end_byte": 1})
    };
    write_recording(
        "s1-100",
        Some(
            serde_json::json!({"shell_id": "s1", "cast": "s1-100.cast", "started_unix": 100,
                "commands": [cmd("echo one")], "owner": "chat:t", "host": "local"}),
        ),
    );
    write_recording(
        "s2-200",
        Some(
            serde_json::json!({"shell_id": "s2", "cast": "s2-200.cast", "started_unix": 200,
                "commands": [cmd("uptime"), cmd("df -h")], "owner": "ghost:job-1",
                "host": "pinky"}),
        ),
    );
    write_recording("s3-300", None);
    write_recording("notes", None);

    let (ids, total, logs) = log_list(None, None, None, None).await;
    assert_eq!(
        ids,
        ["s3-300", "s2-200", "s1-100"],
        "newest first, junk skipped"
    );
    assert_eq!(total, 3);
    assert_eq!(logs[0].commands, None, "no index is unknown, not 0");
    assert_eq!(logs[1].commands, Some(2));
    assert_eq!(logs[1].first_command.as_deref(), Some("uptime"));
    assert_eq!(logs[1].host.as_deref(), Some("pinky"));

    assert_eq!(
        log_list(None, None, Some("ghost"), None).await.0,
        ["s2-200"]
    );
    assert_eq!(log_list(None, None, Some("chat"), None).await.0, ["s1-100"]);
    assert!(
        log_list(None, None, Some("gho"), None).await.0.is_empty(),
        "an owner filter matches a whole kind, not a prefix of one"
    );
    assert_eq!(
        log_list(None, Some("local"), None, None).await.0,
        ["s1-100"]
    );
    assert_eq!(
        log_list(Some(150), None, None, None).await.0,
        ["s3-300", "s2-200"]
    );
    let (ids, total, _) = log_list(None, None, None, Some(1)).await;
    assert_eq!(
        (ids.len(), total),
        (1, 3),
        "the limit caps rows, total counts all"
    );
}

#[tokio::test]
async fn shell_list_reports_every_shell_with_its_last_command() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id_a = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |_id| async { Ok(()) })
        .await
        .unwrap();
    let id_b = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |_id| async { Ok(()) })
        .await
        .unwrap();
    let started_unix: u64 = with_shells(&reg, |store| {
        store.get(id_a.as_str()).map(|record| record.started_unix)
    })
    .unwrap();

    let cast = crate::shell::cast_path(id_a.as_str(), started_unix);
    std::fs::create_dir_all(cast.parent().unwrap()).unwrap();
    let meta = serde_json::json!({
        "shell_id": id_a.as_str(),
        "cast": cast.file_name().unwrap().to_string_lossy(),
        "started_unix": started_unix,
        "commands": [{
            "index": 0,
            "command": "echo hi",
            "started": 1.0,
            "ended": 1.5,
            "exit_code": 0,
            "first_byte": 355,
            "end_byte": 355,
        }],
    });
    std::fs::write(
        crate::shell::meta_path_for(&cast),
        serde_json::to_string_pretty(&meta).unwrap(),
    )
    .unwrap();

    let mut tx: Vec<u8> = Vec::new();
    handle_shell_list(&mut tx, &reg).await.unwrap();
    let Response::ShellList { shells } = parse_response(&tx) else {
        panic!("expected a ShellList response, got {tx:?}");
    };
    assert_eq!(shells.len(), 2, "both shells the registry holds are listed");
    assert_eq!(shells[0].id, id_a.as_str(), "index order, not string order");
    assert_eq!(shells[1].id, id_b.as_str());
    for (shell, id) in shells.iter().zip([id_a.as_str(), id_b.as_str()]) {
        assert_eq!(shell.host, "local", "a local shell names its host");
        assert_eq!(shell.owner, owner.key(), "the owner key rides the wire");
        assert_eq!(shell.id, id, "the row is the shell the registry recorded");
    }
    assert_eq!(
        shells[0].last_command.as_deref(),
        Some("echo hi"),
        "the first shell's recorded last command is on the wire"
    );
    assert_eq!(
        shells[1].last_command, None,
        "a shell with no readable index reports no last command"
    );
}

#[test]
fn last_command_and_line_loads_the_index_once() {
    use crate::shell::{CastWriter, CommandRecord, MetaIndex};
    use std::time::Duration;
    let (_guard, _dir) = crate::test_home();
    let logs = crate::config::shell_logs_dir();
    std::fs::create_dir_all(&logs).unwrap();
    let cast = logs.join("s5-42.cast");
    let at = Duration::from_secs_f64;
    let mut w = CastWriter::create(&cast, 100, 30, 42).unwrap();
    w.write_output(at(0.1), b"$ ").unwrap(); // event 0
    w.write_input(at(1.0), b"printf hello world\n").unwrap();
    w.write_output(at(1.1), b"printf hello world\r\n").unwrap(); // event 1
    let first = w.byte_len();
    w.write_output(at(1.2), b"hello world\r\n").unwrap(); // event 2
    let end = w.byte_len();
    drop(w);
    let meta = MetaIndex {
        shell_id: "s5".into(),
        cast: "s5-42.cast".into(),
        started_unix: 42,
        commands: vec![CommandRecord {
            index: 0,
            command: "printf hello world".to_string(),
            started: 1.0,
            ended: 1.5,
            exit_code: 0,
            first_byte: first,
            end_byte: end,
        }],
        owner: None,
        host: None,
    };
    meta.save(&meta_path_for(&cast)).unwrap();
    super::META_LOADS.with(|c| c.set(0));
    let (last_command, last_line) = super::last_command_and_line("s5", 42);
    assert_eq!(
        last_command,
        Some(("printf hello world".to_string(), 43)),
        "the recorded command is the first of the pair, with the second it \
         started: the recording's start plus the command's offset"
    );
    assert_eq!(
        last_line.as_deref(),
        Some("hello world"),
        "the last readable output line is the second of the pair"
    );
    super::META_LOADS.with(|c| {
        assert_eq!(
            c.get(),
            1,
            "one index load serves both the command and its last line"
        )
    });
}

#[tokio::test]
async fn shell_input_reaches_the_shell() {
    let (_guard, dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let probe = dir.path().join("in-ok");
    let probe_str = probe.display().to_string();
    let cmd = format!("printf in-ok > {probe_str}\n");
    let mut tx: Vec<u8> = Vec::new();
    {
        use crate::daemon::run::global;
        handle_shell_input(&mut tx, &reg, global(), id.as_str(), cmd.as_bytes())
            .await
            .unwrap();
    }
    assert!(
        matches!(parse_response(&tx), Response::Ok),
        "an acked write answers Ok, got {tx:?}"
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut content = String::new();
    while std::time::Instant::now() < deadline {
        content = std::fs::read_to_string(&probe).unwrap_or_default();
        if content == "in-ok" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        probe.exists(),
        "the shell must have run what was typed: {probe:?}"
    );
    assert_eq!(
        content, "in-ok",
        "the typed command's output landed in the file"
    );

    let _ = crate::daemon::executor::knowledge::close_shell_with(
        &reg,
        id.as_str(),
        &owner,
        std::time::Duration::from_millis(3000),
    )
    .await;
}

/// What `handle_shell_signal` answered: the settled state, or the error.
async fn signal_state(reg: &ShellRegistry, id: &str, signal: &str) -> Result<String, String> {
    use crate::daemon::run::global;
    let runs = global();
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_signal(&mut tx, reg, runs, id, signal)
        .await
        .unwrap();
    match parse_response(&tx) {
        Response::ShellSignalled { state, .. } => Ok(state),
        Response::Error(msg) => Err(msg),
        other => panic!("unexpected reply {other:?}"),
    }
}

/// Poll the shell's own status until it reads `want` (5 s cap).
async fn status_reaches(id: &str, want: crate::shell::ShellState) -> bool {
    let sock = crate::shell::socket_path(id);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if let Ok(crate::shell::ShellResponse::Status { state, .. }) =
            crate::shell::status(&sock, RELAY_TIMEOUT).await
            && state == want
        {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn shell_signal_pauses_resumes_and_interrupts_the_foreground_job() {
    use crate::shell::ShellState;
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let id = id.as_str().to_string();
    let state = |name: &str| Ok(name.to_string());

    assert_eq!(
        signal_state(&reg, &id, "STOP").await,
        state("Idle"),
        "STOP with nothing running pauses nothing"
    );

    let mut tx: Vec<u8> = Vec::new();
    {
        use crate::daemon::run::global;
        handle_shell_input(&mut tx, &reg, global(), &id, b"sleep 30\n")
            .await
            .unwrap();
    }
    assert!(
        status_reaches(&id, ShellState::Running).await,
        "sleep 30 must be running before it is signalled"
    );
    assert_eq!(
        signal_state(&reg, &id, "STOP").await,
        state("Paused"),
        "STOP answers with the state it settled in"
    );
    assert_eq!(signal_state(&reg, &id, "CONT").await, state("Running"));
    assert_ne!(
        signal_state(&reg, &id, "INT").await,
        state("Paused"),
        "INT leaves nothing paused"
    );
    assert!(
        status_reaches(&id, ShellState::Idle).await,
        "INT ended the foreground job"
    );

    let _ = crate::daemon::executor::knowledge::close_shell_with(
        &reg,
        &id,
        &owner,
        std::time::Duration::from_millis(3000),
    )
    .await;
}

#[tokio::test]
async fn shell_signal_int_cancels_the_run_that_owns_the_shell() {
    use crate::daemon::run::{CancelDoor, global, register_active, register_run, take_cancel_door};
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let runs = global();
    let session = "shells-08b-owner";
    let owner = Owner::Chat(session.into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let run = crate::daemon::run::cancel::test_support::fresh_run_id();
    let (_cancel_guard, signal) = register_run(&run);
    let _active_guard = register_active(session, &run);

    let cancelled = |tx: &[u8]| match parse_response(tx) {
        Response::ShellSignalled { cancelled_run, .. } => cancelled_run,
        other => panic!("unexpected reply {other:?}"),
    };
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_signal(&mut tx, &reg, runs, id.as_str(), "STOP")
        .await
        .unwrap();
    assert_eq!(cancelled(&tx), None, "STOP cancels no run");
    assert!(!signal.is_cancelled());

    let mut tx: Vec<u8> = Vec::new();
    handle_shell_signal(&mut tx, &reg, runs, id.as_str(), "INT")
        .await
        .unwrap();
    assert_eq!(
        cancelled(&tx).as_deref(),
        Some(run.as_str()),
        "INT names the owning run it cancelled"
    );
    assert!(signal.is_cancelled());
    assert_eq!(
        take_cancel_door(runs, &run),
        Some(CancelDoor::UserAttached),
        "the run records the attached door"
    );

    let _ = crate::daemon::executor::knowledge::close_shell_with(
        &reg,
        id.as_str(),
        &owner,
        std::time::Duration::from_millis(3000),
    )
    .await;
}

#[tokio::test]
async fn shell_signal_stop_parks_and_cont_wakes_the_owning_run() {
    use crate::daemon::run::{global, is_paused, register_active, take_pause_notice};
    use crate::shell::ShellState;
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let runs = global();
    let session = "shells-08c-owner";
    let owner = Owner::Ghost(session.into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let id = id.as_str().to_string();
    let run = crate::daemon::run::cancel::test_support::fresh_run_id();
    let _active_guard = register_active(session, &run);

    assert_eq!(
        signal_state(&reg, &id, "STOP").await,
        Ok("Idle".to_string())
    );
    assert!(!is_paused(&run), "a STOP that paused nothing parks no run");

    let mut tx: Vec<u8> = Vec::new();
    handle_shell_input(&mut tx, &reg, runs, &id, b"sleep 30\n")
        .await
        .unwrap();
    assert!(status_reaches(&id, ShellState::Running).await);
    assert_eq!(
        signal_state(&reg, &id, "STOP").await,
        Ok("Paused".to_string())
    );
    assert!(is_paused(&run), "a STOP that paused the job parks its run");
    assert_eq!(
        signal_state(&reg, &id, "CONT").await,
        Ok("Running".to_string())
    );
    assert!(!is_paused(&run), "CONT wakes the run");
    assert_eq!(
        take_pause_notice(&run).map(|(shell, _)| shell),
        Some(id.clone()),
        "the run is told which shell was paused"
    );
    let _ = signal_state(&reg, &id, "INT").await;
    assert!(status_reaches(&id, ShellState::Idle).await);

    let _ = crate::daemon::executor::knowledge::close_shell_with(
        &reg,
        &id,
        &owner,
        std::time::Duration::from_millis(3000),
    )
    .await;
}

#[tokio::test]
async fn shell_input_records_a_user_input_event_without_its_content() {
    use crate::daemon::run::{global, register_active, take_typed_notice};
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let runs = global();
    let session = "shells-08d-owner";
    let owner = Owner::Ghost(session.into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let id = id.as_str().to_string();
    let run = crate::daemon::run::cancel::test_support::fresh_run_id();
    let _active_guard = register_active(session, &run);
    let input_events = || -> Vec<String> {
        std::fs::read_to_string(crate::config::current_event_segment_path())
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("\"shell_input\""))
            .map(str::to_string)
            .collect()
    };

    let mut tx: Vec<u8> = Vec::new();
    handle_shell_input(&mut tx, &reg, runs, "s99", b"refused\n")
        .await
        .unwrap();
    assert!(input_events().is_empty(), "refused input records nothing");

    let typed = b"echo secret-xyz\n";
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_input(&mut tx, &reg, runs, &id, typed)
        .await
        .unwrap();
    let events = input_events();
    assert_eq!(events.len(), 1, "{events:?}");
    let event: serde_json::Value = serde_json::from_str(&events[0]).unwrap();
    assert_eq!(event["shell"], id.as_str());
    assert_eq!(event["owner"], format!("ghost:{session}"));
    assert_eq!(event["bytes"], typed.len());
    assert_eq!(event["source"], "user_attached");
    assert!(
        !events[0].contains("secret-xyz"),
        "what was typed is never recorded: {}",
        events[0]
    );
    assert_eq!(
        take_typed_notice(&run),
        Some((id.clone(), typed.len())),
        "the owning run is told how much was typed and where"
    );

    let _ = crate::daemon::executor::knowledge::close_shell_with(
        &reg,
        &id,
        &owner,
        std::time::Duration::from_millis(3000),
    )
    .await;
}

#[tokio::test]
async fn shell_open_opens_a_user_owned_shell() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_open(&mut tx, &reg, None).await.unwrap();
    let Response::ShellOpened { id } = parse_response(&tx) else {
        panic!("expected ShellOpened, got {tx:?}");
    };
    let owner = with_shells(&reg, |store| {
        store.get(&id).map(|record| record.owner.key())
    });
    assert_eq!(owner.as_deref(), Some("user"), "the user owns it");

    let mut tx: Vec<u8> = Vec::new();
    handle_shell_open(&mut tx, &reg, Some("no-such-host-08x"))
        .await
        .unwrap();
    let Response::Error(msg) = parse_response(&tx) else {
        panic!("an unknown host is refused, got {tx:?}");
    };
    assert!(msg.contains("no-such-host-08x"), "{msg}");
    assert!(
        !msg.starts_with("Error: "),
        "the client adds its own prefix: {msg}"
    );

    let _ = crate::daemon::executor::knowledge::close_shell_with(
        &reg,
        &id,
        &crate::shell::Owner::User,
        std::time::Duration::from_millis(3000),
    )
    .await;
}

#[tokio::test]
async fn shell_signal_refuses_unknown_signals_and_shells() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let bad = signal_state(&reg, "s1", "TERM").await.unwrap_err();
    assert!(bad.contains("STOP, CONT, INT"), "{bad}");
    let missing = signal_state(&reg, "s99", "STOP").await.unwrap_err();
    assert!(missing.contains("no live shell s99"), "{missing}");
}

#[tokio::test]
async fn shell_resize_changes_the_shells_size() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_resize(&mut tx, &reg, id.as_str(), 30, 100)
        .await
        .unwrap();
    assert!(
        matches!(parse_response(&tx), Response::Ok),
        "an acked resize answers Ok, got {tx:?}"
    );
    match crate::shell::status(&crate::shell::socket_path(id.as_str()), RELAY_TIMEOUT)
        .await
        .expect("the resized shell answers a status probe")
    {
        crate::shell::ShellResponse::Status { rows, cols, .. } => {
            assert_eq!(rows, 30, "the resize must have reached the PTY");
            assert_eq!(cols, 100, "the resize must have reached the PTY");
        }
        other => panic!("expected a Status frame, got {other:?}"),
    }

    let _ = crate::daemon::executor::knowledge::close_shell_with(
        &reg,
        id.as_str(),
        &owner,
        std::time::Duration::from_millis(3000),
    )
    .await;
}

#[tokio::test]
async fn shell_ipc_refuses_an_unknown_shell() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let mut tx: Vec<u8> = Vec::new();
    {
        use crate::daemon::run::global;
        handle_shell_input(&mut tx, &reg, global(), "s99", b"x")
            .await
            .unwrap();
    }
    assert!(
        matches!(parse_response(&tx), Response::Error(ref msg) if msg.contains("s99")),
        "an unknown id is refused with the id named: {tx:?}"
    );
    let mut tx2: Vec<u8> = Vec::new();
    handle_shell_resize(&mut tx2, &reg, "not-a-shell", 1, 1)
        .await
        .unwrap();
    assert!(
        matches!(parse_response(&tx2), Response::Error(_)),
        "an id outside the grammar is refused too: {tx2:?}"
    );
    assert!(reg.try_lock().is_ok(), "the registry lock was released");
}

#[tokio::test]
async fn shell_list_carries_sandbox_and_profile() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::User;
    let host_id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |_id| async { Ok(()) })
        .await
        .unwrap();
    let sbx_id = crate::shell::spawn_for_in_sandbox(
        &reg,
        owner,
        5,
        "de-shell-0123456789ab".to_string(),
        false,
        |_id| async { Ok(()) },
    )
    .await
    .unwrap();
    with_shells(&reg, |store| {
        store.get_mut(sbx_id.as_str()).unwrap().profile = Some("dev".to_string());
    });

    let mut tx: Vec<u8> = Vec::new();
    handle_shell_list(&mut tx, &reg).await.unwrap();
    let Response::ShellList { shells } = parse_response(&tx) else {
        panic!("expected a ShellList response, got {tx:?}");
    };
    let find = |id: &crate::shell::ShellId| {
        shells
            .iter()
            .find(|s| s.id == id.as_str())
            .map(|s| (s.sandbox.clone(), s.profile.clone()))
    };
    assert_eq!(
        find(&sbx_id),
        Some((
            Some("de-shell-0123456789ab".to_string()),
            Some("dev".to_string())
        ))
    );
    assert_eq!(find(&host_id), Some((None, None)));
}

/// Every row names where the shell runs: a local shell's label contains `@`
/// and ends `:<id>`, a sandbox shell with profile `dev` reads
/// `agent@sbx-dev:<id>`, and an exited shell is labelled too.
#[tokio::test]
async fn shell_list_names_where_each_shell_runs() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::User;
    let host_id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |_id| async { Ok(()) })
        .await
        .unwrap();
    let sbx_id = crate::shell::spawn_for_in_sandbox(
        &reg,
        owner,
        5,
        "de-shell-0123456789ab".to_string(),
        false,
        |_id| async { Ok(()) },
    )
    .await
    .unwrap();
    with_shells(&reg, |store| {
        let rec = store.get_mut(sbx_id.as_str()).unwrap();
        rec.profile = Some("dev".to_string());
        rec.exited_unix = Some(42);
    });

    let mut tx: Vec<u8> = Vec::new();
    handle_shell_list(&mut tx, &reg).await.unwrap();
    let Response::ShellList { shells } = parse_response(&tx) else {
        panic!("expected a ShellList response, got {tx:?}");
    };
    let label_of = |id: &crate::shell::ShellId| {
        shells
            .iter()
            .find(|s| s.id == id.as_str())
            .and_then(|s| s.where_label.clone())
    };
    let local = label_of(&host_id).expect("the local shell is labelled");
    assert!(
        local.contains('@') && local.ends_with(&format!(":{}", host_id.as_str())),
        "a local shell's label names the user and host: {local}"
    );
    let sbx = label_of(&sbx_id).expect("the sandbox shell is labelled");
    assert_eq!(
        sbx,
        format!("agent@sbx-dev:{}", sbx_id.as_str()),
        "a sandbox shell reads like a remote host, exited shell included: {sbx}"
    );
}

#[tokio::test]
async fn shell_list_carries_each_shells_flags() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id_a = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |_id| async { Ok(()) })
        .await
        .unwrap();
    let id_b = crate::shell::spawn_for(&reg, owner.clone(), 5, true, |_id| async { Ok(()) })
        .await
        .unwrap();
    with_shells(&reg, |store| {
        store.get_mut(id_b.as_str()).unwrap().exited_unix = Some(42);
    });

    let mut tx: Vec<u8> = Vec::new();
    handle_shell_list(&mut tx, &reg).await.unwrap();
    let Response::ShellList { shells } = parse_response(&tx) else {
        panic!("expected a ShellList response, got {tx:?}");
    };
    let (first, second) = if shells[0].id == id_a.as_str() {
        (&shells[0], &shells[1])
    } else {
        (&shells[1], &shells[0])
    };
    assert_eq!(first.id, id_a.as_str());
    assert!(!first.dedicated);
    assert_eq!(first.exited_unix, None);
    assert_eq!(second.id, id_b.as_str());
    assert!(second.dedicated, "the spawn's dedicated flag rides");
    assert_eq!(
        second.exited_unix,
        Some(42),
        "an exited shell's stamp rides the wire"
    );
}

// ── ShellTail ─────────────────────────────────────────────────────────

/// The client's end of a tail: the response lines it reads.
type ClientLines =
    tokio::io::Lines<tokio::io::BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>;

/// Every response line `buf` holds, parsed.
fn parse_all(buf: &[u8]) -> Vec<Response> {
    String::from_utf8_lossy(buf)
        .lines()
        .map(|l| serde_json::from_str::<Response>(l).expect("a response line parses"))
        .collect()
}

/// The next response the tail wrote to the client, within 10 s.
async fn next_response(lines: &mut ClientLines) -> Response {
    let line = tokio::time::timeout(std::time::Duration::from_secs(10), lines.next_line())
        .await
        .expect("a response within 10 s")
        .expect("reading the client side")
        .expect("the tail is still writing");
    serde_json::from_str(&line).expect("a response line parses")
}

/// Render escape-code bytes on a fresh 24×80 terminal and return the text.
fn rendered(bytes: &[u8]) -> String {
    let mut p = vt100::Parser::new(
        core::num::NonZeroU16::new(24).unwrap_or(core::num::NonZeroU16::MIN),
        core::num::NonZeroU16::new(80).unwrap_or(core::num::NonZeroU16::MIN),
        0,
    );
    p.process(bytes);
    p.screen().contents()
}

/// Run `handle_shell_tail` against `reg` in a task with a duplex standing
/// in for the client connection. Returns the client's line reader, its
/// write half (drop it to hang up), and the task.
fn spawn_tail(
    reg: ShellRegistry,
    id: String,
) -> (
    ClientLines,
    tokio::io::WriteHalf<tokio::io::DuplexStream>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
) {
    use tokio::io::AsyncBufReadExt;
    let (client, server) = tokio::io::duplex(1 << 20);
    let (server_r, mut server_w) = tokio::io::split(server);
    let task = tokio::spawn(async move {
        let mut rx = tokio::io::BufReader::new(server_r);
        handle_shell_tail(&mut rx, &mut server_w, &reg, &id, true).await
    });
    let (client_r, client_w) = tokio::io::split(client);
    (tokio::io::BufReader::new(client_r).lines(), client_w, task)
}

/// A host that predates `SubscribeScreen`: it refuses that frame the way
/// an older binary does, accepts `Subscribe` and sends one chunk, and
/// answers `Status` as idle.
async fn spawn_old_host(id: crate::shell::ShellId) -> anyhow::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let listener = crate::shell::bind(&crate::shell::socket_path(id.as_str())).await?;
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (r, mut w) = stream.into_split();
                let mut lines = tokio::io::BufReader::new(r).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let reply: &[u8] = if line.contains("SubscribeScreen") {
                        b"{\"type\":\"Error\",\"message\":\"malformed frame: unknown variant `SubscribeScreen`\"}\n"
                    } else if line.contains("Subscribe") {
                        b"{\"type\":\"Ok\"}\n{\"type\":\"Chunk\",\"bytes\":[111,108,100]}\n"
                    } else {
                        b"{\"type\":\"Status\",\"state\":\"Idle\",\"rows\":24,\"cols\":80,\"pid\":0}\n"
                    };
                    if w.write_all(reply).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    Ok(())
}

/// Close an in-process shell through the executor's close path, waiting
/// up to 3 s for it to end. The last statement of every test that leaves
/// a shell behind, so the suite never strands one.
async fn close_tail_shell(reg: &ShellRegistry, id: &str, owner: &Owner) {
    let _ = crate::daemon::executor::knowledge::close_shell_with(
        reg,
        id,
        owner,
        std::time::Duration::from_millis(3000),
    )
    .await;
}

#[tokio::test]
async fn shell_tail_without_follow_sends_only_the_screen() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    crate::shell::send_input(
        &crate::shell::socket_path(id.as_str()),
        b"printf 'marker-%s\\n' tail-a\n",
        RELAY_TIMEOUT,
    )
    .await
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut tx: Vec<u8> = Vec::new();
    loop {
        let mut rx = tokio::io::BufReader::new(tokio::io::empty());
        handle_shell_tail(&mut rx, &mut tx, &reg, id.as_str(), false)
            .await
            .unwrap();
        if let [Response::ShellScreen { bytes, .. }] = &parse_all(&tx)[..]
            && rendered(bytes).contains("marker-tail-a")
        {
            break;
        }
        tx.clear();
        assert!(
            std::time::Instant::now() < deadline,
            "no screen with marker-tail-a within 10 s: {:?}",
            parse_all(&tx)
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let frames = parse_all(&tx);
    assert_eq!(
        frames.len(),
        1,
        "without follow exactly one frame is sent, got {frames:?}"
    );
    close_tail_shell(&reg, id.as_str(), &owner).await;
}

#[tokio::test]
async fn shell_tail_reports_the_shells_size() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    crate::shell::send_resize(
        &crate::shell::socket_path(id.as_str()),
        30,
        100,
        RELAY_TIMEOUT,
    )
    .await
    .unwrap();
    let mut rx = tokio::io::BufReader::new(tokio::io::empty());
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_tail(&mut rx, &mut tx, &reg, id.as_str(), false)
        .await
        .unwrap();
    match parse_all(&tx).as_slice() {
        [Response::ShellScreen { rows, cols, .. }] => {
            assert_eq!(
                (*rows, *cols),
                (30, 100),
                "the shell's own size, not a default"
            )
        }
        other => panic!("expected one ShellScreen, got {other:?}"),
    }
    close_tail_shell(&reg, id.as_str(), &owner).await;
}

#[tokio::test]
async fn shell_tail_follow_streams_live_chunks_until_the_client_disconnects() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let (mut lines, client_w, task) = spawn_tail(reg.clone(), id.as_str().to_string());

    match next_response(&mut lines).await {
        Response::ShellScreen { .. } => {}
        other => panic!("the tail's first frame is the screen, got {other:?}"),
    }

    crate::shell::send_input(
        &crate::shell::socket_path(id.as_str()),
        b"printf 'marker-%s\\n' tail-b\n",
        RELAY_TIMEOUT,
    )
    .await
    .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut seen = Vec::new();
    loop {
        let bytes = match next_response(&mut lines).await {
            Response::ShellChunk { bytes } => bytes,
            other => panic!("only chunks after the screen, got {other:?}"),
        };
        seen.extend_from_slice(&bytes);
        if String::from_utf8_lossy(&seen).contains("marker-tail-b") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "marker-tail-b never arrived: {:?}",
            String::from_utf8_lossy(&seen)
        );
    }

    drop(client_w);
    drop(lines);
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .expect("the tail ends within 5 s of the client hanging up");
    assert!(
        matches!(&outcome, Ok(Ok(()))),
        "the tail returns Ok after a hang-up, got {outcome:?}"
    );
    close_tail_shell(&reg, id.as_str(), &owner).await;
}

/// A client connection that takes the first frame and then hangs up:
/// every later write fails with `BrokenPipe`.
struct HangsUpAfterFirstFrame {
    done: bool,
}

impl tokio::io::AsyncWrite for HangsUpAfterFirstFrame {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        if self.done {
            return std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        if buf.contains(&b'\n') {
            self.done = true;
        }
        std::task::Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn shell_tail_ends_quietly_when_the_client_hangs_up_mid_stream() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    // The client's reading side never reaches EOF (its other end is kept
    // open), so the tail can only learn of the hang-up from a failed write.
    let (_keep_open, client_side) = tokio::io::duplex(64);
    let task_reg = reg.clone();
    let task_id = id.as_str().to_string();
    let task = tokio::spawn(async move {
        let mut rx = tokio::io::BufReader::new(client_side);
        let mut tx = HangsUpAfterFirstFrame { done: false };
        handle_shell_tail(&mut rx, &mut tx, &task_reg, &task_id, true).await
    });
    // Give the tail time to send its screen, then make the shell print.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    crate::shell::send_input(
        &crate::shell::socket_path(id.as_str()),
        b"printf 'marker-%s\\n' tail-c\n",
        RELAY_TIMEOUT,
    )
    .await
    .unwrap();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .expect("the tail ends within 5 s of the failed write");
    assert!(
        matches!(&outcome, Ok(Ok(()))),
        "a client that hung up ends the tail without an error, got {outcome:?}"
    );
    close_tail_shell(&reg, id.as_str(), &owner).await;
}

#[tokio::test]
async fn shell_tail_reports_exited_when_the_shell_ends() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let (mut lines, _client_w, task) = spawn_tail(reg.clone(), id.as_str().to_string());

    match next_response(&mut lines).await {
        Response::ShellScreen { .. } => {}
        other => panic!("the tail's first frame is the screen, got {other:?}"),
    }

    crate::shell::send_input(
        &crate::shell::socket_path(id.as_str()),
        b"exit\n",
        RELAY_TIMEOUT,
    )
    .await
    .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match next_response(&mut lines).await {
            Response::ShellChunk { .. } => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "ShellExited never arrived within 10 s"
                );
            }
            Response::ShellExited => break,
            other => panic!("the tail relays chunks then ShellExited, got {other:?}"),
        }
    }

    let outcome = tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .expect("the tail ends within 5 s of the shell exiting");
    assert!(
        matches!(&outcome, Ok(Ok(()))),
        "the tail returns Ok after the shell ends, got {outcome:?}"
    );
}

#[tokio::test]
async fn shell_tail_falls_back_to_subscribe_on_an_old_host() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_old_host(id))
    })
    .await
    .unwrap();
    let (mut lines, client_w, task) = spawn_tail(reg.clone(), id.as_str().to_string());

    match next_response(&mut lines).await {
        Response::ShellScreen { bytes, .. } => assert!(
            bytes.is_empty(),
            "an old host's screen is empty, got {} bytes",
            bytes.len()
        ),
        other => panic!("the tail's first frame is the screen, got {other:?}"),
    }
    match next_response(&mut lines).await {
        Response::ShellChunk { bytes } => {
            assert_eq!(bytes, b"old", "the old host's one chunk rides through")
        }
        other => panic!("the chunk after the empty screen, got {other:?}"),
    }

    drop(client_w);
    drop(lines);
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .expect("the tail ends within 5 s of the client hanging up");
    assert!(
        matches!(&outcome, Ok(Ok(()))),
        "the tail returns Ok after a hang-up, got {outcome:?}"
    );
    close_tail_shell(&reg, id.as_str(), &owner).await;
}

#[tokio::test]
async fn shell_tail_refuses_an_unknown_shell() {
    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let mut rx = tokio::io::BufReader::new(tokio::io::empty());
    let mut tx: Vec<u8> = Vec::new();
    handle_shell_tail(&mut rx, &mut tx, &reg, "s99", true)
        .await
        .unwrap();
    assert!(
        matches!(parse_response(&tx), Response::Error(ref msg) if msg.contains("s99")),
        "an unknown id is refused with the id named: {tx:?}"
    );
}

// ── shell_foreground / last_visible_line ──────────────────────────────

#[test]
fn foreground_prefers_the_newer_observation() {
    let fg = crate::shell::Foreground::Prompt;
    // An observation newer than the in-flight command: the observation
    // wins, worded by its `Display`.
    assert_eq!(
        shell_foreground(
            Some(&(fg.clone(), 200)),
            Some(&InFlight {
                cmd: "cargo test".into(),
                started_unix: 100,
                handed_off: false,
            })
        ),
        Some("shell prompt".to_string()),
        "the newer observation wins"
    );
    // An in-flight command started after the observation: it wins, because
    // it is newer news about the same terminal.
    assert_eq!(
        shell_foreground(
            Some(&(fg.clone(), 100)),
            Some(&InFlight {
                cmd: "cargo test".into(),
                started_unix: 200,
                handed_off: false,
            })
        ),
        Some("running cargo test".to_string()),
        "a newer in-flight command wins"
    );
    // A tie: the observation wins.
    assert_eq!(
        shell_foreground(
            Some(&(fg.clone(), 100)),
            Some(&InFlight {
                cmd: "cargo test".into(),
                started_unix: 100,
                handed_off: false,
            })
        ),
        Some("shell prompt".to_string()),
        "on a tie the observation wins"
    );
    // Neither: no foreground word.
    assert_eq!(shell_foreground(None, None), None, "neither gives None");
    // Only the in-flight command: it is the only news there is.
    assert_eq!(
        shell_foreground(
            None,
            Some(&InFlight {
                cmd: "cargo test".into(),
                started_unix: 100,
                handed_off: false,
            })
        ),
        Some("running cargo test".to_string()),
        "an in-flight command with no observation still names it"
    );
    // Only the observation.
    assert_eq!(
        shell_foreground(Some(&(fg, 100)), None),
        Some("shell prompt".to_string()),
        "an observation with no in-flight command still names it"
    );
}

#[test]
fn last_line_is_the_last_visible_non_empty_line() {
    let _masking =
        crate::util::UnpoisonExt::unwrap_or_log(crate::ai::filter::MASKING_TEST_LOCK.lock());
    crate::ai::filter::init_masking(&[]);
    // ANSI colour, a carriage-return overwrite and trailing blank lines.
    let raw = b"\x1b[01;32m$ \x1b[00mecho hi\r\n10%\r50%\r100% done\r\n\r\n\r\n";
    let out = last_visible_line(raw).expect("a readable line comes back");
    assert_eq!(
        out, "100% done",
        "escapes gone, the last write of a rewritten line wins: {out:?}"
    );

    // A secret on the last line is masked before it reaches the frame.
    let secret = b"key set\nmore\napi_key=sk-abcdefghijklmnopqrstuvwxyz0123\n";
    let masked = last_visible_line(secret).expect("the secret's line comes back");
    assert!(
        !masked.contains("sk-abcdefghijklmnopqrstuvwxyz0123"),
        "the key never reaches the frame: {masked:?}"
    );
    assert!(masked.contains("<REDACTED>"), "masked: {masked:?}");

    // A long line is cut to 120 characters, not bytes — the cut counts
    // characters so a multi-byte line keeps whole characters.
    let long = "é".repeat(200);
    let cut = last_visible_line(long.as_bytes()).expect("the long line comes back");
    assert_eq!(cut.chars().count(), 120, "cut to 120 characters: {cut:?}");

    // An empty recording gives no line.
    assert_eq!(last_visible_line(b""), None, "empty input gives None");
    assert_eq!(
        last_visible_line(b"\r\n\r\n"),
        None,
        "all-blank input gives None"
    );
}

/// An oversized client line ends the tail within the byte budget: the tail
/// ends Ok, and the client had at most 2 MiB accepted before its first
/// write failed.
#[tokio::test]
async fn shell_tail_ends_on_an_oversized_client_line() {
    use tokio::io::AsyncWriteExt;

    let (_guard, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("t".into());
    let id = crate::shell::spawn_for(&reg, owner.clone(), 5, false, |id| {
        Box::pin(spawn_in_process_host(id))
    })
    .await
    .unwrap();
    let (mut lines, mut client_w, task) = spawn_tail(reg.clone(), id.as_str().to_string());

    match next_response(&mut lines).await {
        Response::ShellScreen { .. } => {}
        other => panic!("the tail's first frame is the screen, got {other:?}"),
    }

    // Feed one oversized line: more than the 1 MiB cap, no newline yet. The
    // duplex's 1 MiB buffer bounds what the daemon accepts before the
    // writer must block; the bounded read refuses at the cap, and the tail
    // ends. The write loop is under a timeout so a regression that never
    // refuses fails instead of hanging.
    let chunk = vec![b'a'; 64 << 10];
    let mut accepted: usize = 0;
    let write = async {
        while let Ok(()) = client_w.write_all(&chunk).await {
            accepted += chunk.len();
        }
    };
    let result = tokio::time::timeout(std::time::Duration::from_secs(10), write).await;
    assert!(
        result.is_ok(),
        "the write loop ends within 10 s once the daemon stops reading"
    );
    let _ = client_w.shutdown().await;

    let outcome = tokio::time::timeout(std::time::Duration::from_secs(10), task)
        .await
        .expect("the tail ends within 10 s of the oversized line")
        .expect("the tail task did not panic");
    assert!(
        matches!(&outcome, Ok(())),
        "the tail ends Ok on an oversized line, got {outcome:?}"
    );
    assert!(
        accepted <= 2 << 20,
        "at most 2 MiB is accepted before the daemon stops reading: {accepted}"
    );
    close_tail_shell(&reg, id.as_str(), &owner).await;
}

/// Issue #41: an interactive launch is the shell's last command when it is
/// newer than the recording's last command, and reads `<cmd> (interactive)`;
/// a recorded command started after the launch shows instead. The flag says
/// the launch won, which is what drops the row's last output line.
#[test]
fn an_interactive_launch_is_the_shells_last_command() {
    let launch = || Some(("vim notes.md".to_string(), 200));
    let won = |text: &str, from_launch: bool| Some((text.to_string(), from_launch));
    assert_eq!(
        super::newer_last_command(None, launch()),
        won("vim notes.md (interactive)", true),
        "a launch with nothing recorded"
    );
    assert_eq!(
        super::newer_last_command(Some(("make".to_string(), 100)), launch()),
        won("vim notes.md (interactive)", true),
        "a launch after the recorded command"
    );
    assert_eq!(
        super::newer_last_command(Some(("make".to_string(), 300)), launch()),
        won("make", false),
        "a recorded command after the launch"
    );
    assert_eq!(
        super::newer_last_command(Some(("make".to_string(), 100)), None),
        won("make", false),
        "no launch"
    );
    assert_eq!(super::newer_last_command(None, None), None, "neither");
}

/// The list's fill step carries a launch through to the row: a shell with
/// no recording and a launch shows the launch, with no last line.
#[test]
fn the_shell_list_row_shows_a_launch_with_no_recording() {
    let (_home, _dir) = crate::test_home();
    let info = crate::ipc::ShellInfo {
        id: "s4".to_string(),
        host: "local".to_string(),
        owner: "chat:a".to_string(),
        started_unix: 42,
        dedicated: false,
        exited_unix: None,
        last_command: None,
        foreground: None,
        last_line: None,
        programs: Vec::new(),
        sandbox: None,
        profile: None,
        where_label: None,
    };
    let rows = super::fill_last_command_and_line(vec![(info, Some(("htop".to_string(), 50)))]);
    assert_eq!(rows[0].last_command.as_deref(), Some("htop (interactive)"));
    assert_eq!(rows[0].last_line, None);
}
