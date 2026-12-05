// Included by `session_store.rs` behind `#[cfg(test)]`, so this file is test
// code even though it has no `#[cfg(test)]` of its own.
use super::*;
use crate::session_store::SaveSessionArgs;

fn with_temp_home<F: FnOnce()>(f: F) {
    let _guard = crate::test_home_guard();
    let dir = tempfile::tempdir().expect("tempdir");
    let old_home = std::env::var("HOME").ok();
    // SAFETY: single-threaded test context protected by HOME_LOCK.
    unsafe { std::env::set_var("HOME", dir.path()) };
    f();
    match old_home {
        Some(h) => unsafe { std::env::set_var("HOME", h) },
        None => unsafe { std::env::remove_var("HOME") },
    }
}

fn fake_messages(n: usize) -> Vec<Message> {
    (0..n)
        .map(|i| Message {
            role: if i % 2 == 0 {
                "user".to_string()
            } else {
                "assistant".to_string()
            },
            content: format!("message {}", i),
            tool_calls: None,
            tool_results: None,
            turn: None,
        })
        .collect()
}

fn user_message(content: &str) -> Message {
    Message {
        role: "user".to_string(),
        content: content.to_string(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    }
}

fn assistant_message(content: &str) -> Message {
    Message {
        role: "assistant".to_string(),
        content: content.to_string(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    }
}

fn user_tool_result(content: &str) -> Message {
    Message {
        role: "user".to_string(),
        content: String::new(),
        tool_calls: None,
        tool_results: Some(vec![crate::ai::ToolResult {
            tool_call_id: format!("call-{content}"),
            tool_name: "tool".to_string(),
            content: content.to_string(),
        }]),
        turn: None,
    }
}

// ── validate_session_name ────────────────────────────────────────────────

#[test]
fn valid_names_pass() {
    assert!(validate_session_name("nginx-timeout").is_ok());
    assert!(validate_session_name("db001").is_ok());
    assert!(validate_session_name("a").is_ok());
    assert!(validate_session_name("abc-def-123").is_ok());
}

#[test]
fn empty_name_rejected() {
    assert!(validate_session_name("").is_err());
}

#[test]
fn too_long_rejected() {
    let long = "a".repeat(65);
    assert!(validate_session_name(&long).is_err());
}

#[test]
fn reserved_names_rejected() {
    for name in ["default", "current", "new", "active", "none", "all"] {
        assert!(
            validate_session_name(name).is_err(),
            "{name} should be rejected"
        );
    }
}

#[test]
fn auto_prefix_rejected() {
    assert!(validate_session_name("auto-something").is_err());
}

#[test]
fn uppercase_rejected() {
    let err = validate_session_name("MySession");
    assert!(err.is_err());
    // Suggestion should be present
    assert!(err.unwrap_err().contains("my"));
}

#[test]
fn path_traversal_rejected() {
    assert!(validate_session_name("../evil").is_err());
    assert!(validate_session_name("foo/bar").is_err());
}

#[test]
fn name_starts_with_digit_ok() {
    assert!(validate_session_name("3am-incident").is_ok());
}

#[test]
fn name_leading_hyphen_rejected() {
    assert!(validate_session_name("-bad").is_err());
}

// ── save / load / list / delete / rename ─────────────────────────────────

#[test]
fn save_and_load_round_trip() {
    with_temp_home(|| {
        let msgs = fake_messages(4);
        save_session(SaveSessionArgs {
            name: "test-session",
            current_saved_name: None,
            description: "a test",
            messages: &msgs,
            turn_count: 2,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save");
        assert!(session_exists("test-session"));

        let meta = load_session_meta("test-session").expect("load meta");
        assert_eq!(meta.name, "test-session");
        assert_eq!(meta.description, "a test");
        assert_eq!(meta.turn_count, 2);
        assert_eq!(meta.message_count, 4);

        let loaded = load_session_messages("test-session", 0).expect("load msgs");
        assert_eq!(loaded.len(), 4);
    });
}

#[test]
fn load_messages_max_count_truncates() {
    with_temp_home(|| {
        let msgs = fake_messages(10);
        save_session(SaveSessionArgs {
            name: "trunc",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 5,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save");
        let loaded = load_session_messages("trunc", 3).expect("load");
        // The raw cut is index 7 (an assistant message); the clean-cut rule
        // advances the start to index 8, so only 2 messages come back.
        assert_eq!(loaded.len(), 2, "expected 2 messages, got {}", loaded.len());
        assert_eq!(loaded[0].content, "message 8");
        assert_eq!(loaded[1].content, "message 9");
    });
}

#[test]
fn load_session_messages_cuts_at_a_clean_turn_start() {
    with_temp_home(|| {
        let msgs = vec![
            user_message("hello"),
            assistant_message("thinking"),
            user_tool_result("result 1"),
            user_tool_result("result 2"),
            user_message("new question"),
            assistant_message("answer"),
        ];
        save_session(SaveSessionArgs {
            name: "cutclean",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 3,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save");
        let loaded = load_session_messages("cutclean", 3).expect("load");
        assert_eq!(loaded.len(), 2, "expected 2 messages, got {}", loaded.len());
        assert!(
            loaded[0].tool_results.as_ref().is_none_or(|v| v.is_empty()),
            "first loaded message must not carry tool_results: {:?}",
            loaded[0]
        );
        assert_eq!(loaded[0].content, "new question");
        assert_eq!(loaded[1].content, "answer");
    });
}

#[test]
fn save_session_keeps_tags_and_parent() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "tagged",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save");
        let mut meta = load_session_meta("tagged").expect("meta");
        meta.tags = vec!["db".to_string()];
        meta.parent = Some("base".to_string());
        let meta_str = toml::to_string_pretty(&meta).expect("serialize");
        std::fs::write(meta_path("tagged"), meta_str).expect("write meta");

        save_session(SaveSessionArgs {
            name: "tagged",
            current_saved_name: Some("tagged"),
            description: "",
            messages: &msgs,
            turn_count: 2,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("resave");

        let meta = load_session_meta("tagged").expect("meta");
        assert_eq!(meta.tags, vec!["db".to_string()]);
        assert_eq!(meta.parent, Some("base".to_string()));
    });
}

#[test]
fn rename_session_reports_a_failed_meta_write() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "a",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save");
        std::fs::create_dir(session_dir("a").join("meta.toml.tmp")).expect("mktmpdir");

        let result = rename_session("a", "b");
        assert!(
            result.is_err(),
            "rename must fail when meta write fails: {:?}",
            result
        );
        assert!(session_exists("a"), "old session must still exist");
        assert!(!session_exists("b"), "new session must not exist");
        assert!(
            session_dir("a").exists(),
            "old session dir must still exist"
        );
    });
}

#[test]
fn load_session_messages_repairs_when_no_clean_start() {
    with_temp_home(|| {
        let msgs = vec![
            user_message("intro"),
            assistant_message("reply"),
            user_tool_result("result 1"),
            user_tool_result("result 2"),
            user_tool_result("result 3"),
        ];
        save_session(SaveSessionArgs {
            name: "repair",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 2,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save");
        let loaded = load_session_messages("repair", 3).expect("load");
        assert_eq!(loaded.len(), 3, "expected 3 messages, got {}", loaded.len());
        for m in &loaded {
            assert!(
                m.tool_results.as_ref().is_none_or(|v| v.is_empty()),
                "no message may carry tool_results after repair: {:?}",
                m
            );
        }
    });
}

#[test]
fn collision_rejected_without_force() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "clash",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("first save");
        let result = save_session(SaveSessionArgs {
            name: "clash",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        });
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("already exists"));
    });
}

#[test]
fn collision_allowed_with_force() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "force-test",
            current_saved_name: None,
            description: "v1",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("first save");
        save_session(SaveSessionArgs {
            name: "force-test",
            current_saved_name: None,
            description: "v2",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: true,
        })
        .expect("forced overwrite");
        let meta = load_session_meta("force-test").expect("meta");
        assert_eq!(meta.description, "v2");
    });
}

#[test]
fn update_in_place_allowed() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "mywork",
            current_saved_name: None,
            description: "v1",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("first save");
        // Same session name as current_saved_name — should succeed without force.
        save_session(SaveSessionArgs {
            name: "mywork",
            current_saved_name: Some("mywork"),
            description: "v2",
            messages: &msgs,
            turn_count: 2,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("update in place");
        let meta = load_session_meta("mywork").expect("meta");
        assert_eq!(meta.description, "v2");
        assert_eq!(meta.turn_count, 2);
    });
}

#[test]
fn list_returns_newest_first() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "aaa",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("a");
        save_session(SaveSessionArgs {
            name: "bbb",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("b");
        let mut index = load_index();
        index.get_mut("aaa").expect("aaa indexed").last_updated =
            "2026-01-01T00:00:00Z".to_string();
        index.get_mut("bbb").expect("bbb indexed").last_updated =
            "2026-01-02T00:00:00Z".to_string();
        save_index(&index).expect("save index");
        let list = list_sessions();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].0, "bbb");
        assert_eq!(list[1].0, "aaa");
    });
}

#[test]
fn delete_removes_dir_and_index() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "del-me",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save");
        assert!(session_exists("del-me"));
        delete_session("del-me").expect("delete");
        assert!(!session_exists("del-me"));
        assert!(!session_dir("del-me").exists());
    });
}

#[test]
fn delete_nonexistent_errors() {
    with_temp_home(|| {
        assert!(delete_session("ghost").is_err());
    });
}

#[test]
fn rename_updates_dir_and_index() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "before",
            current_saved_name: None,
            description: "desc",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save");
        rename_session("before", "after").expect("rename");
        assert!(!session_exists("before"));
        assert!(session_exists("after"));
        let meta = load_session_meta("after").expect("meta");
        assert_eq!(meta.name, "after");
        assert_eq!(meta.description, "desc");
    });
}

#[test]
fn rename_nonexistent_errors() {
    with_temp_home(|| {
        assert!(rename_session("ghost", "new-name").is_err());
    });
}

#[test]
fn rename_to_existing_errors() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        save_session(SaveSessionArgs {
            name: "a",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save a");
        save_session(SaveSessionArgs {
            name: "b",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 1,
            model: "default",
            artifacts: &[],
            force: false,
        })
        .expect("save b");
        assert!(rename_session("a", "b").is_err());
    });
}

#[test]
fn artifacts_round_trip() {
    with_temp_home(|| {
        let msgs = fake_messages(2);
        let artifacts = vec![
            ArtifactRef {
                kind: "memory".to_string(),
                name: "nginx-root-cause".to_string(),
                at_turn: 3,
            },
            ArtifactRef {
                kind: "runbook".to_string(),
                name: "nginx-recovery".to_string(),
                at_turn: 7,
            },
        ];
        save_session(SaveSessionArgs {
            name: "art-test",
            current_saved_name: None,
            description: "",
            messages: &msgs,
            turn_count: 8,
            model: "default",
            artifacts: &artifacts,
            force: false,
        })
        .expect("save");
        let meta = load_session_meta("art-test").expect("meta");
        assert_eq!(meta.artifacts_created.len(), 2);
        assert_eq!(meta.artifacts_created[0].name, "nginx-root-cause");
        assert_eq!(meta.artifacts_created[1].kind, "runbook");
    });
}

#[test]
fn build_resumed_banner_contains_name() {
    let meta = SavedSessionMeta {
        schema_version: 1,
        name: "nginx-debug".to_string(),
        description: "investigating timeouts".to_string(),
        tags: vec![],
        parent: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        last_resumed_at: chrono::Utc::now().to_rfc3339(),
        turn_count: 5,
        message_count: 12,
        model: "default".to_string(),
        artifacts_created: vec![],
    };
    let banner = build_resumed_banner(&meta, 10);
    assert!(banner.contains("nginx-debug"));
    assert!(banner.contains("5 turns"));
    assert!(banner.contains("10 message(s) loaded"));
}

// ── Auto-naming / threshold / flag ────────────────────────────────────────

#[test]
fn auto_name_turn_threshold_default_is_10() {
    let cfg = crate::config::SessionsConfig::default();
    assert_eq!(cfg.auto_name_turn_threshold, 10);
    assert!(cfg.auto_name_enabled);
    assert_eq!(cfg.load_recent_turns, 10);
}

#[test]
fn auto_name_enabled_flag_respected() {
    // When auto_name_enabled = false, the threshold is irrelevant.
    let cfg = crate::config::SessionsConfig {
        auto_name_enabled: false,
        auto_name_turn_threshold: 10,
        load_recent_turns: 10,
        archive_retention: crate::config::ConfigDuration::from_secs(0),
        log_retention: crate::config::ConfigDuration::from_secs(0),
    };
    assert!(!cfg.auto_name_enabled);
}

#[test]
fn validate_name_exactly_64_chars_ok() {
    let name = "a".repeat(64);
    assert!(validate_session_name(&name).is_ok());
}

#[test]
fn validate_name_exactly_65_chars_err() {
    let name = "a".repeat(65);
    assert!(validate_session_name(&name).is_err());
}

// ── backfill_session_origin ───────────────────────────────────────────────

#[test]
fn backfill_stamps_memory_without_frontmatter() {
    with_temp_home(|| {
        // Write a memory with no frontmatter.
        let base = crate::config::config_dir();
        let mem_dir = base.join("memory/knowledge");
        std::fs::create_dir_all(&mem_dir).unwrap();
        let mem_path = mem_dir.join("root-cause.md");
        std::fs::write(&mem_path, "Memory content here").unwrap();

        let artifacts = vec![ArtifactRef {
            kind: "memory".to_string(),
            name: "root-cause".to_string(),
            at_turn: 1,
        }];
        let errs = backfill_session_origin(&artifacts, "postgres-incident");
        assert!(errs.is_empty(), "unexpected errors: {:?}", errs);

        let patched = std::fs::read_to_string(&mem_path).unwrap();
        assert!(
            patched.contains("session_origin: \"postgres-incident\""),
            "got: {patched}"
        );
    });
}

#[test]
fn backfill_stamps_runbook() {
    with_temp_home(|| {
        let base = crate::config::config_dir();
        let rb_dir = base.join("runbooks");
        std::fs::create_dir_all(&rb_dir).unwrap();
        let rb_path = rb_dir.join("nginx-recovery.md");
        std::fs::write(
            &rb_path,
            "---\ntags: [nginx]\n---\n# Runbook: nginx-recovery\n",
        )
        .unwrap();

        let artifacts = vec![ArtifactRef {
            kind: "runbook".to_string(),
            name: "nginx-recovery".to_string(),
            at_turn: 2,
        }];
        let errs = backfill_session_origin(&artifacts, "nginx-debug");
        assert!(errs.is_empty(), "unexpected errors: {:?}", errs);

        let patched = std::fs::read_to_string(&rb_path).unwrap();
        assert!(
            patched.contains("session_origin: \"nginx-debug\""),
            "got: {patched}"
        );
    });
}

#[test]
fn backfill_stamps_script() {
    with_temp_home(|| {
        let base = crate::config::config_dir();
        let scripts_dir = base.join("scripts");
        std::fs::create_dir_all(&scripts_dir).unwrap();
        let script_path = scripts_dir.join("rotate-certs.sh");
        std::fs::write(&script_path, "#!/bin/bash\necho done\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700)).unwrap();

        let artifacts = vec![ArtifactRef {
            kind: "script".to_string(),
            name: "rotate-certs.sh".to_string(),
            at_turn: 3,
        }];
        let errs = backfill_session_origin(&artifacts, "cert-rotation");
        assert!(errs.is_empty(), "unexpected errors: {:?}", errs);

        let patched = std::fs::read_to_string(&script_path).unwrap();
        assert!(
            patched.contains("session_origin: cert-rotation"),
            "got: {patched}"
        );
    });
}

#[test]
fn backfill_idempotent() {
    with_temp_home(|| {
        let base = crate::config::config_dir();
        let mem_dir = base.join("memory/knowledge");
        std::fs::create_dir_all(&mem_dir).unwrap();
        let mem_path = mem_dir.join("already-stamped.md");
        std::fs::write(&mem_path, "---\nsession_origin: \"existing\"\n---\nbody\n").unwrap();

        let artifacts = vec![ArtifactRef {
            kind: "memory".to_string(),
            name: "already-stamped".to_string(),
            at_turn: 1,
        }];
        let errs = backfill_session_origin(&artifacts, "new-session");
        assert!(errs.is_empty(), "unexpected errors: {:?}", errs);

        let content = std::fs::read_to_string(&mem_path).unwrap();
        assert!(
            !content.contains("new-session"),
            "should not overwrite existing session_origin"
        );
        assert!(content.contains("existing"));
    });
}

#[test]
fn backfill_missing_artifact_returns_error_name() {
    with_temp_home(|| {
        let artifacts = vec![ArtifactRef {
            kind: "memory".to_string(),
            name: "nonexistent-key".to_string(),
            at_turn: 1,
        }];
        let errs = backfill_session_origin(&artifacts, "some-session");
        assert_eq!(errs, vec!["memory/nonexistent-key"]);
    });
}

#[test]
fn incident_memory_gets_session_origin_stamped() {
    with_temp_home(|| {
        let base = crate::config::config_dir();
        let inc_dir = base.join("memory/incidents");
        std::fs::create_dir_all(&inc_dir).unwrap();
        let inc_path = inc_dir.join("outage-report.md");
        std::fs::write(&inc_path, "---\ntags: [outage]\n---\n# Outage Report\n").unwrap();

        let artifacts = vec![ArtifactRef {
            kind: "memory".to_string(),
            name: "outage-report".to_string(),
            at_turn: 1,
        }];
        let errs = backfill_session_origin(&artifacts, "incident-response");
        assert!(errs.is_empty(), "unexpected errors: {:?}", errs);

        let patched = std::fs::read_to_string(&inc_path).unwrap();
        assert!(
            patched.contains("session_origin: \"incident-response\""),
            "got: {patched}"
        );
    });
}

#[test]
fn load_session_meta_refuses_a_traversing_name() {
    with_temp_home(|| {
        // Plant a valid meta.toml where "../../x" resolves from the saved-sessions dir:
        // saved_sessions_dir() = config_dir()/var/sessions, so "../.." is config_dir()/x.
        let planted = crate::config::config_dir().join("x");
        std::fs::create_dir_all(crate::session_store::saved_sessions_dir()).unwrap();
        std::fs::create_dir_all(&planted).unwrap();
        std::fs::write(
            planted.join("meta.toml"),
            "schema_version = 2\nname = \"x\"\ncreated_at = \"2026-01-01T00:00:00Z\"\nlast_resumed_at = \"2026-01-01T00:00:00Z\"\nturn_count = 1\nmessage_count = 1\n",
        )
        .unwrap();

        let result = load_session_meta("../../x");
        assert!(
            result.is_err(),
            "a traversing name must be refused before the disk is touched: {:?}",
            result
        );

        // Positive control: the same file is readable through the real path
        // (saved_sessions_dir()/x), so the refusal above is the validator's,
        // not a missing file.
        let real = crate::session_store::saved_sessions_dir().join("x");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::copy(planted.join("meta.toml"), real.join("meta.toml")).unwrap();
        let ok = load_session_meta("x");
        assert!(ok.is_ok(), "positive control failed: {:?}", ok);
    });
}
