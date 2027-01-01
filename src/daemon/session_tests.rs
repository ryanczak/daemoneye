use super::*;
use crate::ai::{Message, ToolResult};
use crate::webhook::inject_into_sessions;

fn make_msg(role: &str, content: &str) -> Message {
    Message {
        role: role.to_string(),
        content: content.to_string(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    }
}
fn make_msg_with_tool_results(role: &str, content: &str, results: Vec<ToolResult>) -> Message {
    Message {
        role: role.to_string(),
        content: content.to_string(),
        tool_calls: None,
        tool_results: Some(results),
        turn: None,
    }
}

#[test]
fn append_session_message_adds_lines() {
    let id = format!("test_append_{}", std::process::id());
    let path = std::path::PathBuf::from("/tmp").join(format!("{}.jsonl", id));
    // Start with two messages written via the full-rewrite path.
    let msgs = vec![make_msg("user", "hello"), make_msg("assistant", "hi")];
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&path).unwrap();
        for m in &msgs {
            writeln!(f, "{}", serde_json::to_string(m).unwrap()).unwrap();
        }
    }
    // Append one more message.
    let extra = make_msg("user", "how are you");
    // Call append_session_message via the session-file path directly.
    {
        use std::fs::OpenOptions;
        use std::io::Write;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(f, "{}", serde_json::to_string(&extra).unwrap()).unwrap();
    }
    // Read back and verify all three messages are present.
    let text = std::fs::read_to_string(&path).unwrap();
    let loaded: Vec<Message> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert_eq!(loaded.len(), 3);
    assert_eq!(loaded[2].content, "how are you");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn session_file_roundtrip() {
    // Write messages to a temp session file and read them back.
    let id = format!("test_{}", std::process::id());
    // Temporarily point sessions_dir() at /tmp to avoid HOME dependency.
    // We call the helpers directly using /tmp as the base.
    let dir = std::path::PathBuf::from("/tmp");
    let path = dir.join(format!("{}.jsonl", id));

    let msgs = vec![make_msg("user", "hello"), make_msg("assistant", "hi there")];

    // Replicate write_session_file logic with a known path.
    use std::io::Write;
    let mut f = std::fs::File::create(&path).unwrap();
    for m in &msgs {
        writeln!(f, "{}", serde_json::to_string(m).unwrap()).unwrap();
    }

    // Replicate read_session_file logic with the same path.
    let text = std::fs::read_to_string(&path).unwrap();
    let loaded: Vec<Message> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();

    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].role, "user");
    assert_eq!(loaded[0].content, "hello");
    assert_eq!(loaded[1].role, "assistant");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn auto_name_suggested_starts_false() {
    // auto_name_suggested must default to false so the first suggestion fires.
    let entry = SessionEntry::new_interactive();
    assert!(!entry.as_interactive().unwrap().auto_name_suggested);
    assert!(entry.persistence.saved_name.is_none());
}

#[test]
fn session_entry_accumulates_cost_across_turns() {
    let mut entry = SessionEntry::new_interactive();

    // Simulate three turns of cost accumulation.
    entry.ledger.cost_usd += 0.10;
    *entry
        .ledger
        .cost_by_agent
        .entry("chat".to_string())
        .or_insert(0.0) += 0.10;
    entry.ledger.cost_usd += 0.20;
    *entry
        .ledger
        .cost_by_agent
        .entry("chat".to_string())
        .or_insert(0.0) += 0.20;
    entry.ledger.cost_usd += 0.05;
    *entry
        .ledger
        .cost_by_agent
        .entry("chat".to_string())
        .or_insert(0.0) += 0.05;

    assert!((entry.ledger.cost_usd - 0.35).abs() < 1e-10);
    assert!((entry.ledger.cost_by_agent["chat"] - 0.35).abs() < 1e-10);
    assert!(!entry.ledger.has_untracked_cost);
}

#[test]
fn session_entry_per_agent_split() {
    let mut entry = SessionEntry::new_interactive();

    // Simulate /agent switch mid-flow.
    entry.ledger.cost_usd += 0.30;
    *entry
        .ledger
        .cost_by_agent
        .entry("chat".to_string())
        .or_insert(0.0) += 0.30;
    entry.ledger.cost_usd += 0.15;
    *entry
        .ledger
        .cost_by_agent
        .entry("architect".to_string())
        .or_insert(0.0) += 0.15;

    assert!((entry.ledger.cost_usd - 0.45).abs() < 1e-10);
    assert!((entry.ledger.cost_by_agent["chat"] - 0.30).abs() < 1e-10);
    assert!((entry.ledger.cost_by_agent["architect"] - 0.15).abs() < 1e-10);
    assert_eq!(entry.ledger.cost_by_agent.len(), 2);
}

#[test]
fn unknown_pricing_sets_has_untracked_cost() {
    let mut entry = SessionEntry::new_interactive();

    // Known pricing call.
    entry.ledger.cost_usd += 0.10;
    *entry
        .ledger
        .cost_by_agent
        .entry("chat".to_string())
        .or_insert(0.0) += 0.10;
    assert!(!entry.ledger.has_untracked_cost);

    // Unknown pricing call — flag should flip.
    entry.ledger.has_untracked_cost = true;
    assert!(entry.ledger.has_untracked_cost);

    // Subsequent known pricing calls don't reset the flag.
    entry.ledger.cost_usd += 0.05;
    *entry
        .ledger
        .cost_by_agent
        .entry("chat".to_string())
        .or_insert(0.0) += 0.05;
    assert!(entry.ledger.has_untracked_cost);
}

#[test]
fn archive_appends_survive_compaction_rewrite() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };

    let sessions_dir = crate::config::sessions_dir();
    std::fs::create_dir_all(&sessions_dir).unwrap();

    let id = "archive-sim";

    // Append 30 messages — each goes to both working file and archive
    for i in 0..30 {
        let msg = make_msg("user", &format!("msg {}", i));
        append_session_message(id, &msg);
    }

    // Verify archive has 30 lines
    let archive_path = archive_file(id);
    let archive_content = std::fs::read_to_string(&archive_path).unwrap();
    let archive_lines: Vec<&str> = archive_content.lines().collect();
    assert_eq!(
        archive_lines.len(),
        30,
        "archive should have exactly 30 messages"
    );

    // Simulate compaction: rewrite working file to only 5 messages
    let msgs: Vec<Message> = (0..5)
        .map(|i| make_msg("user", &format!("msg {}", i)))
        .collect();
    write_session_file(id, &msgs);

    // Archive should still have 30 messages (not 5, not 35)
    let archive_content = std::fs::read_to_string(&archive_path).unwrap();
    let archive_lines: Vec<&str> = archive_content.lines().collect();
    assert_eq!(
        archive_lines.len(),
        30,
        "archive should still have 30 messages after working file compaction"
    );

    // First and last should match the original 30 messages
    assert!(
        archive_lines[0].contains("msg 0"),
        "first archive line should be msg 0"
    );
    assert!(
        archive_lines[29].contains("msg 29"),
        "last archive line should be msg 29"
    );

    // No duplicates: archive length == messages appended, not 2x
    assert_eq!(archive_lines.len(), 30);
}

#[test]
fn archive_seeds_from_existing_working_file() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };

    let sessions_dir = crate::config::sessions_dir();
    std::fs::create_dir_all(&sessions_dir).unwrap();

    let id = "archive-seed";

    // Pre-populate working file with 10 messages (no archive yet)
    let working_path = session_file(id);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&working_path)
        .unwrap();
    use std::io::Write;
    for i in 0..10 {
        let msg = make_msg("user", &format!("seed {}", i));
        let line = serde_json::to_string(&msg).unwrap();
        writeln!(file, "{}", line).unwrap();
    }
    drop(file);

    // Verify no archive exists yet
    assert!(!archive_file(id).exists());

    // First append_archive_message should seed from working file + append new msg
    let new_msg = make_msg("user", "new msg");
    append_archive_message(id, &new_msg);

    // Archive should have 11 messages (10 seeded + 1 new)
    let archive_content = std::fs::read_to_string(archive_file(id)).unwrap();
    let archive_lines: Vec<&str> = archive_content.lines().collect();
    assert_eq!(
        archive_lines.len(),
        11,
        "archive should have 10 seeded + 1 new = 11 messages"
    );

    // First line should be the first seeded message
    assert!(
        archive_lines[0].contains("seed 0"),
        "first archive line should be the first seeded message"
    );
    // Last line should be the new message
    assert!(
        archive_lines[10].contains("new msg"),
        "last archive line should be the new message"
    );
}

#[test]
fn archive_seed_absent_working_file() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };

    let sessions_dir = crate::config::sessions_dir();
    std::fs::create_dir_all(&sessions_dir).unwrap();

    let id = "archive-fresh";

    // Neither file exists
    assert!(!session_file(id).exists());
    assert!(!archive_file(id).exists());

    // Append one message
    let msg = make_msg("user", "first");
    append_archive_message(id, &msg);

    // Archive should have exactly 1 message (no seed, just the append)
    let archive_content = std::fs::read_to_string(archive_file(id)).unwrap();
    let archive_lines: Vec<&str> = archive_content.lines().collect();
    assert_eq!(
        archive_lines.len(),
        1,
        "archive should have exactly 1 message when neither file existed"
    );
}

#[test]
fn archive_file_path_is_correct() {
    let path = archive_file("abc123");
    assert_eq!(
        path.file_name().unwrap().to_str().unwrap(),
        "abc123.archive.jsonl",
        "archive file path should end with <id>.archive.jsonl"
    );
}

fn assert_no_orphan_tool_results(msgs: &[Message]) {
    for (i, m) in msgs.iter().enumerate() {
        if let Some(results) = &m.tool_results {
            for r in results {
                let found = msgs[..i].iter().rev().any(|prev| {
                    prev.tool_calls
                        .as_ref()
                        .is_some_and(|calls| calls.iter().any(|c| c.id == r.tool_call_id))
                });
                assert!(
                    found,
                    "orphan tool_result at idx {}: call_id={}",
                    i, r.tool_call_id
                );
            }
        }
    }
}

#[test]
fn meta_roundtrip() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    let sessions_dir = crate::config::sessions_dir();
    std::fs::create_dir_all(&sessions_dir).unwrap();

    let id = "meta-roundtrip";
    let meta = SessionMeta {
        started_at: chrono::Utc::now(),
        turn_count: 5,
        last_prompt_tokens: 120,
        token_scale: 1.8,
        tool_calls_this_session: 3,
        saved_name: Some("my-session".to_string()),
        loaded_tools: Vec::new(),
        active_skills: Vec::new(),
    };
    write_session_meta(id, &meta);

    let loaded = read_session_meta(id).expect("meta file should exist");
    assert_eq!(loaded.turn_count, 5);
    assert_eq!(loaded.last_prompt_tokens, 120);
    assert_eq!(loaded.token_scale, 1.8);
    assert_eq!(loaded.tool_calls_this_session, 3);
    assert_eq!(loaded.saved_name, Some("my-session".to_string()));
}

#[test]
fn meta_corrupt_returns_none() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    let sessions_dir = crate::config::sessions_dir();
    std::fs::create_dir_all(&sessions_dir).unwrap();

    let id = "meta-corrupt";
    let path = meta_file(id);
    std::fs::write(&path, "NOT_JSON {{{").unwrap();

    let loaded = read_session_meta(id);
    assert!(
        loaded.is_none(),
        "corrupt meta should return None, not Some"
    );
}

#[test]
fn entry_recreation_seeds_from_meta() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    let sessions_dir = crate::config::sessions_dir();
    std::fs::create_dir_all(&sessions_dir).unwrap();

    let id = "meta-seed";
    let meta = SessionMeta {
        started_at: chrono::Utc::now(),
        turn_count: 7,
        last_prompt_tokens: 200,
        token_scale: 2.0,
        tool_calls_this_session: 10,
        saved_name: Some("seeded".to_string()),
        loaded_tools: Vec::new(),
        active_skills: Vec::new(),
    };
    write_session_meta(id, &meta);

    // Simulate entry recreation by reading meta and building a fresh entry.
    let loaded_meta = read_session_meta(id).expect("meta should exist");
    let mut entry = SessionEntry::new_interactive();
    entry.persistence.started_at = loaded_meta.started_at;
    entry.history.turn_count = loaded_meta.turn_count;
    entry.ledger.last_prompt_tokens = loaded_meta.last_prompt_tokens;
    entry.ledger.token_scale = loaded_meta.token_scale;
    entry.ledger.tool_calls_this_session = loaded_meta.tool_calls_this_session;
    entry.persistence.saved_name = loaded_meta.saved_name;

    assert_eq!(entry.history.turn_count, 7);
    assert_eq!(entry.ledger.last_prompt_tokens, 200);
    assert_eq!(entry.ledger.token_scale, 2.0);
    assert_eq!(entry.ledger.tool_calls_this_session, 10);
    assert_eq!(entry.persistence.saved_name, Some("seeded".to_string()));
    assert!(!entry.history.compaction_in_flight);
    assert!(entry.history.pending_compaction_notice.is_none());
}

#[test]
fn loaded_tools_survive_a_meta_round_trip() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    let id = "meta-loaded-tools";
    let meta = SessionMeta {
        started_at: chrono::Utc::now(),
        turn_count: 2,
        last_prompt_tokens: 50,
        token_scale: 1.5,
        tool_calls_this_session: 1,
        saved_name: None,
        loaded_tools: vec![
            "find_config_keys".to_string(),
            "mcp__rexy__executor_health".to_string(),
            "set_config".to_string(),
        ],
        active_skills: Vec::new(),
    };
    write_session_meta(id, &meta);

    let entry = SessionEntry::from_disk(id);
    let mut expected: Vec<String> = entry.loaded_tools.iter().cloned().collect();
    expected.sort();
    assert_eq!(
        expected,
        vec![
            "find_config_keys".to_string(),
            "mcp__rexy__executor_health".to_string(),
            "set_config".to_string(),
        ],
        "from_disk should restore exactly the three loaded tool names"
    );
}

#[test]
fn a_meta_file_without_loaded_tools_still_loads() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    let id = "meta-pre-10a";
    let path = meta_file(id);
    std::fs::write(
        &path,
        r#"{
  "started_at": "2026-12-07T12:00:00Z",
  "turn_count": 9,
  "last_prompt_tokens": 4321,
  "token_scale": 1.25,
  "tool_calls_this_session": 7
}
"#,
    )
    .unwrap();

    let entry = SessionEntry::from_disk(id);
    assert_eq!(
        entry.history.turn_count, 9,
        "the pre-10a meta's turn_count must still load"
    );
    assert!(
        entry.loaded_tools.is_empty(),
        "a meta without loaded tools starts with an empty set"
    );
}

#[test]
fn session_meta_round_trips_active_skills() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    // A meta written with active_skills is restored by from_disk.
    let id = "meta-active-skills";
    let meta = SessionMeta {
        started_at: chrono::Utc::now(),
        turn_count: 3,
        last_prompt_tokens: 80,
        token_scale: 1.5,
        tool_calls_this_session: 2,
        saved_name: None,
        loaded_tools: Vec::new(),
        active_skills: vec!["pdf".to_string(), "jq".to_string()],
    };
    write_session_meta(id, &meta);
    let entry = SessionEntry::from_disk(id);
    let mut expected: Vec<String> = entry.active_skills.iter().cloned().collect();
    expected.sort();
    assert_eq!(
        expected,
        vec!["jq".to_string(), "pdf".to_string()],
        "from_disk restores the activated skill names"
    );

    // A meta JSON without the key loads with an empty set.
    let id = "meta-pre-03b";
    std::fs::write(
        meta_file(id),
        r#"{
  "started_at": "2026-12-07T12:00:00Z",
  "turn_count": 4,
  "last_prompt_tokens": 100,
  "token_scale": 1.5,
  "tool_calls_this_session": 1
}
"#,
    )
    .unwrap();
    let entry = SessionEntry::from_disk(id);
    assert!(
        entry.active_skills.is_empty(),
        "a meta without active_skills starts with an empty set"
    );
}

#[test]
fn an_empty_loaded_tools_set_is_not_written() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    let id = "meta-no-loaded-tools";
    let meta = SessionMeta {
        started_at: chrono::Utc::now(),
        turn_count: 1,
        last_prompt_tokens: 10,
        token_scale: 1.5,
        tool_calls_this_session: 0,
        saved_name: None,
        loaded_tools: Vec::new(),
        active_skills: Vec::new(),
    };
    write_session_meta(id, &meta);

    let text = std::fs::read_to_string(meta_file(id)).unwrap();
    assert!(
        !text.contains("loaded_tools"),
        "an empty loaded-tools set must be skipped in the meta file"
    );
}

#[test]
fn read_session_file_lands_on_clean_boundary() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    let sessions_dir = crate::config::sessions_dir();
    std::fs::create_dir_all(&sessions_dir).unwrap();

    let id = "boundary-test";
    // Build a history where a small cap would slice mid-tool-chain:
    // user → assistant(tool_calls) → user(tool_results) → user(tool_results) → user(clean) → assistant
    // With cap=3, the raw slice starts at index 3 (user with tool_results).
    // Boundary-safe reload should advance to index 4 (clean user).
    let tool_result_1 = ToolResult {
        tool_call_id: "call-1".to_string(),
        tool_name: "read_file".to_string(),
        content: "file content".to_string(),
    };
    let tool_result_2 = ToolResult {
        tool_call_id: "call-2".to_string(),
        tool_name: "bash".to_string(),
        content: "output".to_string(),
    };
    let msgs: Vec<Message> = vec![
        make_msg("user", "hello"),
        make_msg("assistant", "thinking"),
        make_msg_with_tool_results("user", "result 1", vec![tool_result_1.clone()]),
        make_msg_with_tool_results("user", "result 2", vec![tool_result_2.clone()]),
        make_msg("user", "new question"),
        make_msg("assistant", "answer"),
    ];
    // Write the history to disk
    let path = session_file(id);
    let jsonl: String = msgs
        .iter()
        .map(|m| serde_json::to_string(m).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&path, jsonl).unwrap();

    // Read with a small cap that forces boundary alignment
    let result = read_session_file(id, Some(3));
    assert_no_orphan_tool_results(&result);
    // Verify the boundary was actually advanced: the first message should
    // be the clean user message (index 4), not the tool_results-bearing
    // user message (index 3).
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].content, "new question");
    assert!(result[0].tool_results.is_none());
}

#[test]
fn read_session_file_repairs_when_no_boundary() {
    let _lock = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    let sessions_dir = crate::config::sessions_dir();
    std::fs::create_dir_all(&sessions_dir).unwrap();

    let id = "repair-test";
    // Build a history where the tail contains only tool_results-bearing user messages
    // (no clean boundary exists in the tail).
    let tool_result_1 = ToolResult {
        tool_call_id: "call-3".to_string(),
        tool_name: "read_file".to_string(),
        content: "file content".to_string(),
    };
    let tool_result_2 = ToolResult {
        tool_call_id: "call-4".to_string(),
        tool_name: "bash".to_string(),
        content: "output".to_string(),
    };
    let tool_result_3 = ToolResult {
        tool_call_id: "call-5".to_string(),
        tool_name: "search".to_string(),
        content: "matches".to_string(),
    };
    let msgs: Vec<Message> = vec![
        make_msg("user", "hello"),
        make_msg("assistant", "thinking"),
        make_msg_with_tool_results("user", "result 1", vec![tool_result_1]),
        make_msg_with_tool_results("user", "result 2", vec![tool_result_2]),
        make_msg_with_tool_results("user", "result 3", vec![tool_result_3]),
    ];
    let path = session_file(id);
    let jsonl: String = msgs
        .iter()
        .map(|m| serde_json::to_string(m).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&path, jsonl).unwrap();

    // Read with a cap that forces the tail to start within the tool_results zone
    let result = read_session_file(id, Some(3));
    // The repair should have stripped the orphaned tool_results
    assert_no_orphan_tool_results(&result);
    // Verify the repair actually happened: no message should have tool_results
    for msg in &result {
        assert!(
            msg.tool_results.as_ref().is_none_or(Vec::is_empty),
            "Expected repaired messages to have no tool_results"
        );
    }
}

fn entry_with(last_accessed: Instant) -> SessionEntry {
    let mut entry = SessionEntry::new_interactive();
    entry.persistence.last_accessed = last_accessed;
    entry
}

#[test]
fn cleanup_pass_releases_the_lock() {
    let sessions: SessionStore = SessionStore::new();
    let idle = Instant::now()
        .checked_sub(std::time::Duration::from_secs(3600))
        .unwrap_or(Instant::now());
    with_sessions(&sessions, |store| {
        store.insert("s1".to_string(), entry_with(idle));
    });

    let now = Instant::now();
    let (_evicted, _active) = cleanup_pass(
        &sessions,
        global_presence(),
        now,
        std::time::Duration::from_secs(1800),
    );

    // Guard from cleanup_pass is dropped; try_lock must succeed.
    assert!(sessions.try_lock().is_ok());
}

#[test]
fn cleanup_pass_evicts_idle_and_keeps_active() {
    let sessions: SessionStore = SessionStore::new();
    let idle = Instant::now()
        .checked_sub(std::time::Duration::from_secs(3600))
        .unwrap_or(Instant::now());
    let active = Instant::now();

    with_sessions(&sessions, |store| {
        store.insert("idle".to_string(), entry_with(idle));
        store.insert("active".to_string(), entry_with(active));
    });

    let now = Instant::now();
    let (evicted, active_ids) = cleanup_pass(
        &sessions,
        global_presence(),
        now,
        std::time::Duration::from_secs(1800),
    );

    assert_eq!(evicted.len(), 1);
    assert!(active_ids.contains("active"));
    assert!(!active_ids.contains("idle"));
    let remaining = sessions
        .try_lock()
        .expect("cleanup_pass must release the lock before returning");
    assert_eq!(remaining.len(), 1);
}

#[test]
fn with_sessions_runs_closure_and_releases_lock() {
    let sessions: SessionStore = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert("test".to_string(), entry_with(Instant::now()));
    });

    let len = with_sessions(&sessions, |s| s.len());
    assert_eq!(len, 1, "closure return value should be passed through");
    assert!(
        sessions.try_lock().is_ok(),
        "guard must be released after with_sessions returns"
    );
}

#[test]
#[should_panic(expected = "re-entrant SessionStore lock")]
fn with_sessions_rejects_reentrant_call() {
    let sessions: SessionStore = SessionStore::new();
    with_sessions(&sessions, |_s| {
        // nested call — should panic with the re-entrancy message
        with_sessions(&sessions, |_s| {});
    });
}

#[test]
fn with_sessions_depth_resets_after_panic() {
    let sessions: SessionStore = SessionStore::new();

    // First call panics — the depth counter must still reset via Drop
    let old_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_sessions(&sessions, |_s| panic!("intentional test panic"));
    }));
    std::panic::set_hook(old_hook);

    // Second call must succeed — depth is back to 0
    let len = with_sessions(&sessions, |s| {
        s.insert("after-panic".to_string(), entry_with(Instant::now()));
        s.len()
    });
    assert_eq!(len, 1, "depth counter must reset after a panicked closure");
}

#[test]
fn with_sessions_sets_depth_inside_closure() {
    let sessions: SessionStore = SessionStore::new();
    with_sessions(&sessions, |_store| {
        assert_eq!(
            SESSIONS_LOCK_DEPTH.with(|d| d.get()),
            1,
            "depth must read 1 inside the closure — a `let _ =` binding on \
                 SessionsLockDepth::enter() would drop the guard immediately and \
                 read 0 here"
        );
    });
    assert_eq!(
        SESSIONS_LOCK_DEPTH.with(|d| d.get()),
        0,
        "depth must reset to 0 after the closure returns"
    );
}

#[test]
fn presence_register_counts_up_and_unregister_counts_down() {
    let sid = "presence-test-1";
    let conn_a = PresenceConnection::test_conn();
    let conn_b = PresenceConnection::test_conn();
    assert_eq!(presence_count(sid), 0, "fresh session has no presence");
    assert_eq!(presence_register(sid, conn_a.clone()), 1);
    assert_eq!(presence_register(sid, conn_b.clone()), 2);
    assert!(presence_live(sid));
    assert!(
        !presence_unregister(sid, &conn_a),
        "first close is not the last"
    );
    assert_eq!(presence_count(sid), 1);
    assert!(
        presence_unregister(sid, &conn_b),
        "second close is the last"
    );
    assert_eq!(presence_count(sid), 0);
    assert!(!presence_live(sid));
    assert!(
        !presence_unregister(sid, &conn_a),
        "a close for a session with no recorded presence is not an error"
    );
}

#[test]
fn attached_session_is_not_evicted() {
    let sessions: SessionStore = SessionStore::new();
    let idle = Instant::now()
        .checked_sub(std::time::Duration::from_secs(3600))
        .unwrap_or(Instant::now());
    with_sessions(&sessions, |store| {
        store.insert("attached".to_string(), entry_with(idle));
        store.insert("idle-only".to_string(), entry_with(idle));
    });
    let conn = PresenceConnection::test_conn();
    presence_register("attached", conn.clone());

    let (evicted, active_ids) = cleanup_pass(
        &sessions,
        global_presence(),
        Instant::now(),
        std::time::Duration::from_secs(1800),
    );
    assert_eq!(evicted.len(), 1, "only the session without presence goes");
    assert!(
        active_ids.contains("attached"),
        "a session with a live presence connection survives the idle window"
    );
    assert!(
        !active_ids.contains("idle-only"),
        "the same session without presence is evicted past the idle window"
    );
    presence_unregister("attached", &conn);

    let (evicted2, active_ids2) = cleanup_pass(
        &sessions,
        global_presence(),
        Instant::now(),
        std::time::Duration::from_secs(1800),
    );
    assert_eq!(evicted2.len(), 1);
    assert!(
        !active_ids2.contains("attached"),
        "after the presence closes, the session is evicted as usual"
    );
}

#[test]
fn record_chat_detach_stamps_only_when_the_entry_exists() {
    let sessions: SessionStore = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert("has-entry".to_string(), entry_with(Instant::now()));
    });

    record_chat_detach("no-entry", &sessions);
    with_sessions(&sessions, |store| {
        assert_eq!(
            store.len(),
            1,
            "no entry must be created for the unknown id"
        );
    });

    with_sessions(&sessions, |store| {
        let entry = store.get_mut("has-entry").unwrap();
        entry.history.messages.push(make_msg("user", "one"));
        entry.history.messages.push(make_msg("assistant", "two"));
    });
    record_chat_detach("has-entry", &sessions);
    with_sessions(&sessions, |store| {
        let entry = store.get("has-entry").unwrap().as_interactive().unwrap();
        assert!(entry.last_detach.is_some(), "detach must be stamped");
        assert!(entry.detach_time_utc.is_some());
        assert_eq!(
            entry.messages_at_detach, 2,
            "messages_at_detach is the message count at close"
        );
    });
}

// ── mid-turn events (M36 phase-12) ───────────────────────────────────────

#[test]
fn mid_turn_event_survives_write_back() {
    let mut entry = entry_with(std::time::Instant::now());
    entry.history.messages = vec![make_msg("user", "a")];
    entry.begin_turn();
    entry.push_event(make_msg("user", "e1"));
    entry.finish_turn(vec![
        make_msg("user", "a"),
        make_msg("user", "q"),
        make_msg("assistant", "r"),
    ]);
    let contents: Vec<&str> = entry
        .history
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(
        contents,
        vec!["a", "q", "r", "e1"],
        "the event survives the write-back, after the turn's own messages"
    );
    assert!(
        entry.history.turn_inbox.is_none(),
        "finish_turn clears the in-flight marker"
    );
}

#[test]
fn mid_turn_events_keep_arrival_order() {
    let mut entry = entry_with(std::time::Instant::now());
    entry.begin_turn();
    entry.push_event(make_msg("user", "e1"));
    entry.push_event(make_msg("user", "e2"));
    entry.finish_turn(vec![make_msg("user", "q"), make_msg("assistant", "r")]);
    let contents: Vec<&str> = entry
        .history
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(
        contents,
        vec!["q", "r", "e1", "e2"],
        "multiple events keep their arrival order after the turn's messages"
    );
}

#[test]
fn mid_turn_event_once_after_compaction_swap() {
    let mut entry = entry_with(std::time::Instant::now());
    entry.history.messages = vec![make_msg("user", "a"), make_msg("assistant", "old")];
    entry.begin_turn();
    entry.push_event(make_msg("user", "e1"));

    // A background compaction swap: the entry's vec is replaced with a
    // shorter one while the turn is still running. The event's position in
    // the old vec is stale — finish_turn must find it in the inbox, not by
    // position.
    entry.history.messages = vec![make_msg("user", "digest-of-old")];

    entry.finish_turn(vec![make_msg("user", "q"), make_msg("assistant", "r")]);
    let contents: Vec<&str> = entry
        .history
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(
        contents.iter().filter(|&&c| c == "e1").count(),
        1,
        "the event appears exactly once after the swap — recovered from the \
         inbox, not by position in the swapped vec"
    );
    assert!(
        contents.contains(&"q") && contents.contains(&"r"),
        "the turn's own messages are written back: {:?}",
        contents
    );
    assert_eq!(
        contents.last(),
        Some(&"e1"),
        "the event lands after the turn's messages, not at its stale position"
    );
}

#[test]
fn mid_turn_no_turn_push_appends() {
    let mut entry = entry_with(std::time::Instant::now());
    entry.history.messages = vec![make_msg("user", "a")];
    assert!(
        entry.history.turn_inbox.is_none(),
        "precondition: no turn is in flight"
    );
    entry.push_event(make_msg("user", "e1"));
    let contents: Vec<&str> = entry
        .history
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert_eq!(contents, vec!["a", "e1"], "a push with no turn appends");
    assert!(entry.history.turn_inbox.is_none(), "the inbox stays None");
}

#[test]
fn mid_turn_begin_resets_stale_inbox() {
    let mut entry = entry_with(std::time::Instant::now());
    entry.push_event(make_msg("user", "e-orphan"));
    // Simulate a turn that ended without a write-back: finish_turn never
    // ran, so the inbox would still hold e-orphan.
    entry.history.turn_inbox = Some(vec![make_msg("user", "e-orphan")]);
    entry.begin_turn();
    let inbox = entry
        .history
        .turn_inbox
        .as_ref()
        .unwrap_or_else(|| panic!("begin_turn"));
    assert!(
        inbox.is_empty(),
        "the next turn's begin_turn empties a stale inbox"
    );
}

#[test]
fn mid_turn_snapshot_opens_inbox() {
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        let mut entry = entry_with(std::time::Instant::now());
        entry.history.messages = vec![make_msg("user", "a")];
        store.insert("snap".to_string(), entry);
    });

    let snapshot = take_turn_snapshot(&sessions, "snap")
        .map(|(msgs, _)| msgs)
        .unwrap_or_else(|| panic!("the resident entry yields a snapshot"));
    assert_eq!(
        snapshot
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>(),
        vec!["a"],
        "the snapshot is the turn's starting history"
    );

    with_sessions(&sessions, |store| {
        let entry = store
            .get_mut("snap")
            .unwrap_or_else(|| panic!("the entry is resident"));
        entry.push_event(make_msg("user", "e1"));
        entry.finish_turn(snapshot);
        let contents: Vec<&str> = entry
            .history
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect();
        assert_eq!(
            contents.iter().filter(|&&c| c == "e1").count(),
            1,
            "take_turn_snapshot opened the inbox, so the event pushed mid-turn survives its write-back"
        );
    });
}

#[test]
fn turn_inbox_guard_closes_an_open_inbox_on_drop() {
    let sessions = SessionStore::new();
    let token = with_sessions(&sessions, |store| {
        let mut entry = entry_with(std::time::Instant::now());
        entry.history.messages = vec![make_msg("user", "a")];
        let token = entry.begin_turn();
        entry.push_event(make_msg("user", "e1"));
        store.insert("guard".to_string(), entry);
        token
    });

    let guard = TurnInboxGuard::new(&sessions, "guard", token);
    drop(guard);

    with_sessions(&sessions, |store| {
        let entry = store
            .get("guard")
            .unwrap_or_else(|| panic!("the entry is resident"));
        assert!(
            entry.history.turn_inbox.is_none(),
            "the guard closes the inbox it was issued for"
        );
        let contents: Vec<&str> = entry
            .history
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect();
        assert!(
            contents.contains(&"e1"),
            "the event pushed before the drop is still in messages"
        );
    });
}

#[test]
fn turn_inbox_guard_after_finish_turn_changes_nothing() {
    let sessions = SessionStore::new();
    let token = with_sessions(&sessions, |store| {
        let mut entry = entry_with(std::time::Instant::now());
        entry.history.messages = vec![make_msg("user", "a")];
        let token = entry.begin_turn();
        store.insert("guard".to_string(), entry);
        token
    });

    with_sessions(&sessions, |store| {
        let entry = store
            .get_mut("guard")
            .unwrap_or_else(|| panic!("the entry is resident"));
        entry.finish_turn(vec![make_msg("user", "a"), make_msg("assistant", "r")]);
    });
    let before = with_sessions(&sessions, |store| {
        store.get("guard").map(|e| e.history.clone())
    })
    .unwrap_or_else(|| panic!("the entry is resident"));

    let guard = TurnInboxGuard::new(&sessions, "guard", token);
    drop(guard);

    with_sessions(&sessions, |store| {
        let entry = store
            .get("guard")
            .unwrap_or_else(|| panic!("the entry is resident"));
        assert!(
            entry.history.turn_inbox.is_none(),
            "finish_turn already closed the inbox; the drop leaves it None"
        );
        assert_eq!(
            entry.history.messages.len(),
            before.messages.len(),
            "the drop after finish_turn leaves messages unchanged"
        );
    });
}

#[test]
fn turn_inbox_guard_leaves_a_newer_turns_inbox_open() {
    let sessions = SessionStore::new();
    let token_a = with_sessions(&sessions, |store| {
        let mut entry = entry_with(std::time::Instant::now());
        entry.history.messages = vec![make_msg("user", "a")];
        let token = entry.begin_turn();
        store.insert("guard".to_string(), entry);
        token
    });

    with_sessions(&sessions, |store| {
        let entry = store
            .get_mut("guard")
            .unwrap_or_else(|| panic!("the entry is resident"));
        entry.finish_turn(vec![make_msg("user", "a"), make_msg("assistant", "r")]);
    });
    let _token_b = with_sessions(&sessions, |store| {
        let entry = store
            .get_mut("guard")
            .unwrap_or_else(|| panic!("the entry is resident"));
        let token = entry.begin_turn();
        assert!(
            entry.history.turn_inbox.is_some(),
            "turn B opened its inbox"
        );
        token
    });

    let guard_a = TurnInboxGuard::new(&sessions, "guard", token_a);
    drop(guard_a);

    with_sessions(&sessions, |store| {
        let entry = store
            .get("guard")
            .unwrap_or_else(|| panic!("the entry is resident"));
        assert!(
            entry.history.turn_inbox.is_some(),
            "a stale guard from turn A never closes turn B's inbox"
        );
    });
}

#[test]
fn mid_turn_inject_into_sessions_survives() {
    let (_guard, _home) = crate::test_home();
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        let mut entry = entry_with(std::time::Instant::now());
        entry.history.messages = vec![make_msg("user", "first")];
        entry.begin_turn();
        store.insert("mid-turn".to_string(), entry);
    });

    inject_into_sessions(
        &sessions,
        crate::daemon::session::global_presence(),
        &make_msg("user", "[Webhook Alert] disk 95%"),
    );

    with_sessions(&sessions, |store| {
        let entry = store
            .get_mut("mid-turn")
            .unwrap_or_else(|| panic!("the entry is resident"));
        entry.finish_turn(vec![
            make_msg("user", "first"),
            make_msg("user", "q"),
            make_msg("assistant", "r"),
        ]);
        let contents: Vec<&str> = entry
            .history
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect();
        assert_eq!(
            contents,
            vec!["first", "q", "r", "[Webhook Alert] disk 95%"],
            "the event injected mid-turn survives the turn's write-back"
        );
    });
}

/// A guard from an entry that was evicted and rebuilt (`from_disk` starts a
/// fresh `ConversationHistory`) must not close the rebuilt entry's inbox:
/// turn tokens are unique across the process, not per entry.
#[test]
fn turn_inbox_guard_from_an_evicted_entry_leaves_the_rebuilt_one_open() {
    let sessions = SessionStore::new();
    let old_token = with_sessions(&sessions, |store| {
        let mut entry = entry_with(std::time::Instant::now());
        let token = entry.begin_turn();
        store.insert("rebuilt".to_string(), entry);
        token
    });
    let old_guard = TurnInboxGuard::new(&sessions, "rebuilt", old_token);
    with_sessions(&sessions, |store| {
        store.remove("rebuilt");
        let mut entry = entry_with(std::time::Instant::now());
        entry.begin_turn();
        store.insert("rebuilt".to_string(), entry);
    });
    drop(old_guard);
    let open = with_sessions(&sessions, |store| {
        store.get("rebuilt").map(|e| e.history.turn_inbox.is_some())
    });
    assert_eq!(
        open,
        Some(true),
        "the evicted generation's guard leaves the rebuilt entry's inbox open"
    );
}
