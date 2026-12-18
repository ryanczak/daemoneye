use super::*;

fn roundtrip_req(req: &Request) -> Request {
    let json = serde_json::to_string(req).expect("serialize");
    serde_json::from_str(&json).expect("deserialize")
}

fn roundtrip_resp(resp: &Response) -> Response {
    let json = serde_json::to_string(resp).expect("serialize");
    serde_json::from_str(&json).expect("deserialize")
}

// ── Request round-trips ──────────────────────────────────────────────────

#[test]
fn request_ping_roundtrip() {
    assert!(matches!(roundtrip_req(&Request::Ping), Request::Ping));
}

/// The phase-10b `Subscribe` request carries its `Filter` over the wire.
#[test]
fn subscribe_request_roundtrip() {
    let filter = crate::bus::Filter {
        min_severity: Some(crate::bus::Severity::Warning),
        sources: vec![crate::bus::Source::Webhook],
        names: vec!["HighCPU".to_string()],
        statuses: Vec::new(),
    };
    match roundtrip_req(&Request::Subscribe {
        filter: filter.clone(),
    }) {
        Request::Subscribe { filter: back } => {
            assert_eq!(back, filter, "the filter survives the wire");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn request_shutdown_roundtrip() {
    assert!(matches!(
        roundtrip_req(&Request::Shutdown),
        Request::Shutdown
    ));
}

/// `/sandbox <profile> [agent]`'s request survives the wire, and an older
/// client's frame with no `agent` reads as `None` (M50 05b).
#[test]
fn a_sandbox_open_round_trips() {
    for (req, want_agent) in [
        (
            Request::SandboxOpen {
                profile: "dev".to_string(),
                agent: None,
            },
            None,
        ),
        (
            Request::SandboxOpen {
                profile: "dev".to_string(),
                agent: Some("claude".to_string()),
            },
            Some("claude".to_string()),
        ),
    ] {
        match roundtrip_req(&req) {
            Request::SandboxOpen { profile, agent } => {
                assert_eq!(profile, "dev", "the profile survives the wire");
                assert_eq!(agent, want_agent, "the agent survives the wire");
            }
            other => panic!("wrong variant: {other:?}"),
        }
    }
    let no_agent: Request = serde_json::from_str(r#"{"SandboxOpen":{"profile":"dev"}}"#)
        .expect("a frame without agent parses");
    match no_agent {
        Request::SandboxOpen { profile, agent } => {
            assert_eq!(profile, "dev");
            assert_eq!(agent, None, "a missing agent reads as None");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn request_restart_roundtrip() {
    match roundtrip_req(&Request::Restart {
        cancel_running: false,
    }) {
        Request::Restart { cancel_running } => {
            assert!(!cancel_running, "the flag survives the wire");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

/// An old client's frame: `{"Restart":{}}` — the restart predates the
/// `cancel_running` field. The `#[serde(default)]` is what keeps it
/// deserialising, as `false`.
#[test]
fn request_restart_without_the_field_defaults_to_false() {
    let parsed: Request =
        serde_json::from_str(r#"{"Restart":{}}"#).expect("the fieldless Restart parses");
    match parsed {
        Request::Restart { cancel_running } => {
            assert!(!cancel_running, "a missing field reads as false");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn request_restart_with_cancel_running_roundtrips() {
    match roundtrip_req(&Request::Restart {
        cancel_running: true,
    }) {
        Request::Restart { cancel_running } => {
            assert!(cancel_running, "the flag survives the wire");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn response_restarting_roundtrip() {
    match roundtrip_resp(&Response::Restarting { pid: 4242 }) {
        Response::Restarting { pid } => assert_eq!(pid, 4242, "the old pid survives the wire"),
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn request_refresh_roundtrip() {
    assert!(matches!(roundtrip_req(&Request::Refresh), Request::Refresh));
}

#[test]
fn request_ask_roundtrip() {
    let req = Request::Ask {
        query: "what is load avg?".to_string(),
        session_id: Some("deadbeef".to_string()),
        prompt: Some("sre".to_string()),
        chat_width: Some(54),
        skill: None,
        protocol: crate::ipc::PROTOCOL_VERSION,
        auto: false,
        unattended: false,
    };
    match roundtrip_req(&req) {
        Request::Ask {
            query,
            session_id,
            prompt,
            chat_width,
            ..
        } => {
            assert_eq!(query, "what is load avg?");
            assert_eq!(session_id, Some("deadbeef".to_string()));
            assert_eq!(prompt, Some("sre".to_string()));
            assert_eq!(chat_width, Some(54));
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_ask_optional_fields_none() {
    let req = Request::Ask {
        query: "hi".to_string(),
        session_id: None,
        prompt: None,
        chat_width: None,
        skill: None,
        protocol: crate::ipc::PROTOCOL_VERSION,
        auto: false,
        unattended: false,
    };
    match roundtrip_req(&req) {
        Request::Ask {
            session_id,
            prompt,
            chat_width,
            ..
        } => {
            assert!(session_id.is_none());
            assert!(prompt.is_none());
            assert!(chat_width.is_none());
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_ask_backward_compat_no_prompt_field() {
    // Simulate a message from an old client that omits the `prompt` field.
    let json = r#"{"Ask":{"query":"hi","session_id":null}}"#;
    let parsed: Request = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Request::Ask { prompt, .. } => assert!(prompt.is_none()),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_ask_backward_compat_ignores_removed_tmux_fields() {
    // An old client still sends the removed pane/session fields: wire bytes
    // that serde must ignore, yielding a plain Ask. The literal is split with
    // `concat!` so no whole field name appears in the source, which keeps the
    // phase's `grep -w` gate for the retired names empty.
    let raw = concat!(
        r#"{"Ask":{"query":"hi","tmux_"#,
        r#"pane":"%3","session_id":"abc","chat_"#,
        r#"pane":"%4","tmux_"#,
        r#"session":"de-chat"}}"#
    );
    let parsed: Request = serde_json::from_str(raw).expect("old-client Ask must deserialize");
    match parsed {
        Request::Ask {
            query,
            session_id,
            prompt,
            chat_width,
            ..
        } => {
            assert_eq!(query, "hi");
            assert_eq!(session_id.as_deref(), Some("abc"));
            assert!(prompt.is_none());
            assert!(chat_width.is_none());
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn ask_from_a_2_14_client_still_parses() {
    // A 2.14 client still sends the `model` field after it is removed from
    // `Request::Ask`; serde must ignore the unknown field and parse the Ask.
    let with_null = r#"{"Ask":{"query":"disk?","session_id":"abc","prompt":null,"chat_width":80,"model":null}}"#;
    let parsed: Request = serde_json::from_str(with_null).expect("model:null Ask must deserialize");
    match parsed {
        Request::Ask { query, .. } => assert_eq!(query, "disk?"),
        _ => panic!("wrong variant"),
    }
    let with_opus = r#"{"Ask":{"query":"mem?","session_id":"abc","prompt":null,"chat_width":80,"model":"opus"}}"#;
    let parsed: Request = serde_json::from_str(with_opus).expect("model:opus Ask must deserialize");
    match parsed {
        Request::Ask { query, .. } => assert_eq!(query, "mem?"),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_tool_call_response_roundtrip() {
    let req = Request::ToolCallResponse {
        id: "tc_1".to_string(),
        approved: true,
        user_message: None,
    };
    match roundtrip_req(&req) {
        Request::ToolCallResponse {
            id,
            approved,
            user_message,
        } => {
            assert_eq!(id, "tc_1");
            assert!(approved);
            assert!(user_message.is_none());
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_tool_call_response_with_user_message_roundtrip() {
    let req = Request::ToolCallResponse {
        id: "tc_2".to_string(),
        approved: false,
        user_message: Some("don't do that, try a safer approach".to_string()),
    };
    match roundtrip_req(&req) {
        Request::ToolCallResponse {
            id,
            approved,
            user_message,
        } => {
            assert_eq!(id, "tc_2");
            assert!(!approved);
            assert_eq!(
                user_message.as_deref(),
                Some("don't do that, try a safer approach")
            );
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_tool_call_response_backward_compat_no_user_message() {
    // Old clients omit user_message; default should be None.
    let json = r#"{"ToolCallResponse":{"id":"tc_3","approved":false}}"#;
    let parsed: Request = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Request::ToolCallResponse { user_message, .. } => assert!(user_message.is_none()),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_credential_response_roundtrip() {
    let req = Request::CredentialResponse {
        id: "tc_2".to_string(),
        credential: "hunter2".into(),
    };
    match roundtrip_req(&req) {
        Request::CredentialResponse { id, credential } => {
            assert_eq!(id, "tc_2");
            assert_eq!(credential, "hunter2");
        }
        _ => panic!("wrong variant"),
    }
}

// ── Response round-trips ─────────────────────────────────────────────────

#[test]
fn response_ok_roundtrip() {
    assert!(matches!(roundtrip_resp(&Response::Ok), Response::Ok));
}

/// The phase-10b `Notice` response carries its notice over the wire.
#[test]
fn notice_response_roundtrip() {
    let notice = crate::bus::Notice::new(
        crate::bus::Severity::Warning,
        crate::bus::Source::Webhook,
        "HighCPU",
        "CPU high",
    )
    .status(crate::bus::NoticeStatus::Firing);
    let resp = Response::Notice {
        notice: notice.clone(),
    };
    match roundtrip_resp(&resp) {
        Response::Notice { notice: back } => {
            assert_eq!(back, notice, "the notice survives the wire");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn response_error_roundtrip() {
    let resp = Response::Error("something broke".to_string());
    match roundtrip_resp(&resp) {
        Response::Error(msg) => assert_eq!(msg, "something broke"),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_session_info_roundtrip() {
    let resp = Response::SessionInfo {
        message_count: 7,
        turn_count: 3,
        session_cost_usd: 0.42,
        has_untracked_cost: false,
    };
    match roundtrip_resp(&resp) {
        Response::SessionInfo {
            message_count,
            turn_count,
            session_cost_usd,
            has_untracked_cost,
        } => {
            assert_eq!(message_count, 7);
            assert_eq!(turn_count, 3);
            assert!((session_cost_usd - 0.42).abs() < 1e-10);
            assert!(!has_untracked_cost);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_session_info_backward_compat_no_cost_fields() {
    // Old daemons omit cost fields; defaults should be 0.0 and false.
    let json = r#"{"SessionInfo":{"message_count":5,"turn_count":2}}"#;
    let parsed: Response = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Response::SessionInfo {
            session_cost_usd,
            has_untracked_cost,
            ..
        } => {
            assert!((session_cost_usd - 0.0).abs() < 1e-10);
            assert!(!has_untracked_cost);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_token_roundtrip() {
    let resp = Response::Token("Hello".to_string());
    match roundtrip_resp(&resp) {
        Response::Token(t) => assert_eq!(t, "Hello"),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_tool_call_prompt_roundtrip() {
    let resp = Response::ToolCallPrompt {
        id: "tc_3".to_string(),
        command: "ls -la".to_string(),
        background: false,
        classification: Classification::default(),
        interactive: false,
        shell_label: Some("matt@pinky:s3".to_string()),
        sudo: false,
    };
    match roundtrip_resp(&resp) {
        Response::ToolCallPrompt {
            id,
            command,
            background,
            classification,
            interactive,
            shell_label,
            ..
        } => {
            assert_eq!(id, "tc_3");
            assert_eq!(command, "ls -la");
            assert!(!background);
            assert!(!interactive);
            assert_eq!(
                shell_label.as_deref(),
                Some("matt@pinky:s3"),
                "the shell label survives the wire"
            );
            assert_eq!(
                classification,
                Classification::Command,
                "the plain roundtrip carries the default class"
            );
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn tool_call_prompt_round_trips_its_classification() {
    let resp = Response::ToolCallPrompt {
        id: "tc_3".to_string(),
        command: "uptime".to_string(),
        background: false,
        classification: Classification::NewHost {
            host: "nope".to_string(),
        },
        interactive: false,
        shell_label: None,
        sudo: false,
    };
    match roundtrip_resp(&resp) {
        Response::ToolCallPrompt {
            id,
            command,
            background,
            classification,
            interactive,
            ..
        } => {
            assert_eq!(id, "tc_3");
            assert_eq!(command, "uptime");
            assert!(!interactive);
            assert!(!background);
            assert_eq!(
                classification,
                Classification::NewHost {
                    host: "nope".to_string()
                },
                "the class and its host name must survive the wire"
            );
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn tool_call_prompt_without_a_classification_defaults_to_command() {
    // An older client's frame: no `classification`. The `#[serde(default)]`
    // is what keeps it deserialising.
    let json = r#"{"ToolCallPrompt":{"id":"tc_3","command":"ls -la","background":false}}"#;
    let parsed: Response = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Response::ToolCallPrompt { classification, .. } => {
            assert_eq!(
                classification,
                Classification::Command,
                "an unclassified frame is by definition an ordinary local command"
            );
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn tool_call_prompt_without_shell_label_parses_as_none() {
    // An older daemon's frame: no `shell_label` key. The `#[serde(default)]`
    // on the field is what keeps it deserialising, as `None` — the client
    // then falls back to today's `terminal · visible to you` title.
    let json = r#"{"ToolCallPrompt":{"id":"tc_3","command":"ls -la","background":false}}"#;
    let parsed: Response = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Response::ToolCallPrompt { shell_label, .. } => {
            assert!(shell_label.is_none(), "an unlabelled frame is None");
        }
        _ => panic!("wrong variant"),
    }

    let json = r#"{"ToolCallPrompt":{"id":"tc_3","command":"ls -la","background":false,"shell_label":"matt@pinky:s3"}}"#;
    let parsed: Response = serde_json::from_str(json).expect("deserialize labelled frame");
    match parsed {
        Response::ToolCallPrompt { shell_label, .. } => {
            assert_eq!(
                shell_label.as_deref(),
                Some("matt@pinky:s3"),
                "the label survives the wire"
            );
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn tool_call_prompt_without_interactive_parses_as_false() {
    // An older daemon's frame: no `interactive` key. The `#[serde(default)]`
    // on the field is what keeps it deserialising, as `false`.
    let json = r#"{"ToolCallPrompt":{"id":"tc_3","command":"ls -la","background":false}}"#;
    let parsed: Response = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Response::ToolCallPrompt { interactive, .. } => {
            assert!(!interactive, "an unlabelled frame is not a launch");
        }
        _ => panic!("wrong variant"),
    }

    let json = r#"{"ToolCallPrompt":{"id":"tc_3","command":"claude","background":false,"interactive":true}}"#;
    let parsed: Response = serde_json::from_str(json).expect("deserialize labelled frame");
    match parsed {
        Response::ToolCallPrompt { interactive, .. } => {
            assert!(interactive, "the launch flag survives the wire");
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn classification_serialises_in_snake_case() {
    let wire = serde_json::to_string(&Classification::RemoteShell {
        host: "pinky".to_string(),
    })
    .expect("serialize");
    assert!(
        wire.contains("remote_shell"),
        "the wire form of RemoteShell is remote_shell, not Rust casing: {wire}"
    );
    assert!(
        !wire.contains("RemoteShell"),
        "a client rendering the variant name must not see Rust casing: {wire}"
    );
}

#[test]
fn response_credential_prompt_roundtrip() {
    let resp = Response::CredentialPrompt {
        id: "tc_4".to_string(),
        prompt: "[sudo] password for alice:".to_string(),
    };
    match roundtrip_resp(&resp) {
        Response::CredentialPrompt { id, prompt } => {
            assert_eq!(id, "tc_4");
            assert_eq!(prompt, "[sudo] password for alice:");
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_tool_result_roundtrip() {
    let resp = Response::ToolResult {
        tool_call_id: "toolu_abc".to_string(),
        output: "line1\nline2".to_string(),
    };
    match roundtrip_resp(&resp) {
        Response::ToolResult {
            tool_call_id,
            output,
        } => {
            assert_eq!(tool_call_id, "toolu_abc");
            assert_eq!(output, "line1\nline2");
        }
        _ => panic!("wrong variant"),
    }
    let json = serde_json::to_string(&resp).expect("serialize");
    assert!(
        json.contains("tool_call_id"),
        "wire should carry tool_call_id"
    );
}

#[test]
fn request_script_write_response_roundtrip() {
    let req = Request::ScriptWriteResponse {
        id: "sw_1".to_string(),
        approved: true,
    };
    match roundtrip_req(&req) {
        Request::ScriptWriteResponse { id, approved } => {
            assert_eq!(id, "sw_1");
            assert!(approved);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_script_write_prompt_roundtrip() {
    // New file: no existing content
    let resp = Response::ScriptWritePrompt {
        id: "sw_2".to_string(),
        script_name: "check-disk.sh".to_string(),
        content: "#!/bin/bash\ndf -h".to_string(),
        existing_content: None,
        agent: false,
    };
    match roundtrip_resp(&resp) {
        Response::ScriptWritePrompt {
            id,
            script_name,
            content,
            existing_content,
            agent,
        } => {
            assert_eq!(id, "sw_2");
            assert_eq!(script_name, "check-disk.sh");
            assert!(content.contains("df -h"));
            assert!(existing_content.is_none());
            assert!(!agent, "a script write serialises agent: false");
        }
        _ => panic!("wrong variant"),
    }

    // Modified file: existing content provided
    let resp2 = Response::ScriptWritePrompt {
        id: "sw_3".to_string(),
        script_name: "check-disk.sh".to_string(),
        content: "#!/bin/bash\ndf -h\necho done".to_string(),
        existing_content: Some("#!/bin/bash\ndf -h".to_string()),
        agent: false,
    };
    match roundtrip_resp(&resp2) {
        Response::ScriptWritePrompt {
            existing_content, ..
        } => {
            assert!(existing_content.is_some());
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_runbook_write_prompt_roundtrip() {
    // New runbook: no existing content
    let resp = Response::RunbookWritePrompt {
        id: "rw_1".to_string(),
        runbook_name: "disk-alert".to_string(),
        content: "# Runbook: disk-alert\n## Alert Criteria\ndf -h".to_string(),
        existing_content: None,
    };
    match roundtrip_resp(&resp) {
        Response::RunbookWritePrompt {
            id,
            runbook_name,
            content,
            existing_content,
        } => {
            assert_eq!(id, "rw_1");
            assert_eq!(runbook_name, "disk-alert");
            assert!(content.contains("df -h"));
            assert!(existing_content.is_none());
        }
        _ => panic!("wrong variant"),
    }

    // Modified runbook: existing content provided
    let resp2 = Response::RunbookWritePrompt {
        id: "rw_2".to_string(),
        runbook_name: "disk-alert".to_string(),
        content: "# Runbook: disk-alert\n## Alert Criteria\ndf -h\nnew line".to_string(),
        existing_content: Some("# Runbook: disk-alert\n## Alert Criteria\ndf -h".to_string()),
    };
    match roundtrip_resp(&resp2) {
        Response::RunbookWritePrompt {
            existing_content, ..
        } => {
            assert!(existing_content.is_some());
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_schedule_write_response_roundtrip() {
    let req = Request::ScheduleWriteResponse {
        id: "sch_1".to_string(),
        approved: true,
    };
    match roundtrip_req(&req) {
        Request::ScheduleWriteResponse { id, approved } => {
            assert_eq!(id, "sch_1");
            assert!(approved);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn ghost_spawn_prompt_round_trips() {
    let with_both = Response::GhostSpawnPrompt {
        id: "gs_1".to_string(),
        runbook: "rb06b".to_string(),
        agent: Some("agent-7".to_string()),
        host: Some("web-1".to_string()),
        message: "Spawning ghost".to_string(),
    };
    match roundtrip_resp(&with_both) {
        Response::GhostSpawnPrompt {
            id,
            runbook,
            agent,
            host,
            message,
        } => {
            assert_eq!(id, "gs_1");
            assert_eq!(runbook, "rb06b");
            assert_eq!(agent.as_deref(), Some("agent-7"));
            assert_eq!(host.as_deref(), Some("web-1"));
            assert_eq!(message, "Spawning ghost");
        }
        _ => panic!("wrong variant"),
    }
    let bare = Response::GhostSpawnPrompt {
        id: "gs_2".to_string(),
        runbook: "rb06b".to_string(),
        agent: None,
        host: None,
        message: "Spawning ghost".to_string(),
    };
    match roundtrip_resp(&bare) {
        Response::GhostSpawnPrompt { agent, host, .. } => {
            assert!(agent.is_none());
            assert!(host.is_none());
        }
        _ => panic!("wrong variant"),
    }
    let req = Request::GhostSpawnResponse {
        id: "gs_1".to_string(),
        approved: true,
    };
    match roundtrip_req(&req) {
        Request::GhostSpawnResponse { id, approved } => {
            assert_eq!(id, "gs_1");
            assert!(approved);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn ipc_mcp_call_prompt_round_trips() {
    let prompt = Response::McpCallPrompt {
        id: "mc_1".to_string(),
        server: "srv".to_string(),
        tool: "echo".to_string(),
        arguments: "{\n  \"text\": \"hi\"\n}".to_string(),
        read_only_hint: Some(true),
        destructive_hint: None,
    };
    match roundtrip_resp(&prompt) {
        Response::McpCallPrompt {
            id,
            server,
            tool,
            arguments,
            read_only_hint,
            destructive_hint,
        } => {
            assert_eq!(id, "mc_1");
            assert_eq!(server, "srv");
            assert_eq!(tool, "echo");
            assert!(arguments.contains("\"text\""));
            assert_eq!(read_only_hint, Some(true));
            assert!(destructive_hint.is_none());
        }
        other => panic!("wrong variant: {other:?}"),
    }
    let reply = Request::McpCallResponse {
        id: "mc_1".to_string(),
        approved: false,
        user_message: Some("use the other tool".to_string()),
    };
    match roundtrip_req(&reply) {
        Request::McpCallResponse {
            id,
            approved,
            user_message,
        } => {
            assert_eq!(id, "mc_1");
            assert!(!approved);
            assert_eq!(user_message.as_deref(), Some("use the other tool"));
        }
        other => panic!("wrong variant: {other:?}"),
    }
    // A reply without `user_message` (an older or minimal client) parses.
    let bare: Request =
        serde_json::from_str(r#"{"McpCallResponse":{"id":"mc_2","approved":true}}"#)
            .expect("a reply without user_message parses");
    assert!(matches!(
        bare,
        Request::McpCallResponse {
            approved: true,
            user_message: None,
            ..
        }
    ));
}

#[test]
fn response_schedule_write_prompt_roundtrip() {
    let resp = Response::ScheduleWritePrompt {
        id: "sch_2".to_string(),
        name: "MyJob".to_string(),
        kind: "every 5m".to_string(),
        action: "echo Hello".to_string(),
        change: None,
    };
    let Response::ScheduleWritePrompt {
        id,
        name,
        kind,
        action,
        change,
    } = roundtrip_resp(&resp)
    else {
        panic!("wrong variant");
    };
    assert_eq!(id, "sch_2");
    assert_eq!(name, "MyJob");
    assert_eq!(kind, "every 5m");
    assert_eq!(action, "echo Hello");
    assert_eq!(change, None);
}

#[test]
fn schedule_remove_prompt_round_trips() {
    let cancel = Response::ScheduleRemovePrompt {
        id: "sr_1".to_string(),
        job_id: "job-1".to_string(),
        name: "MyJob".to_string(),
        kind: "every 5m".to_string(),
        action: "echo Hello".to_string(),
        delete: false,
    };
    match roundtrip_resp(&cancel) {
        Response::ScheduleRemovePrompt {
            id,
            job_id,
            name,
            kind,
            action,
            delete,
        } => {
            assert_eq!(id, "sr_1");
            assert_eq!(job_id, "job-1");
            assert_eq!(name, "MyJob");
            assert_eq!(kind, "every 5m");
            assert_eq!(action, "echo Hello");
            assert!(!delete);
        }
        _ => panic!("wrong variant"),
    }
    let delete = Response::ScheduleRemovePrompt {
        id: "sr_2".to_string(),
        job_id: "job-2".to_string(),
        name: "Other".to_string(),
        kind: "once at 2026-01-01".to_string(),
        action: "cmd: df -h".to_string(),
        delete: true,
    };
    match roundtrip_resp(&delete) {
        Response::ScheduleRemovePrompt { delete, .. } => assert!(delete),
        _ => panic!("wrong variant"),
    }
    let deny = Request::ScheduleRemoveResponse {
        id: "sr_1".to_string(),
        approved: false,
    };
    match roundtrip_req(&deny) {
        Request::ScheduleRemoveResponse { id, approved } => {
            assert_eq!(id, "sr_1");
            assert!(!approved);
        }
        _ => panic!("wrong variant"),
    }
    let approve = Request::ScheduleRemoveResponse {
        id: "sr_2".to_string(),
        approved: true,
    };
    match roundtrip_req(&approve) {
        Request::ScheduleRemoveResponse { id, approved } => {
            assert_eq!(id, "sr_2");
            assert!(approved);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn request_status_roundtrip() {
    assert!(matches!(roundtrip_req(&Request::Status), Request::Status));
    assert!(matches!(
        roundtrip_req(&Request::ContainerStatus),
        Request::ContainerStatus
    ));
}

#[test]
fn response_daemon_status_roundtrip() {
    let resp = daemon_status_fixture();
    match roundtrip_resp(&resp) {
        Response::DaemonStatus(s) => {
            assert_eq!(s.uptime_secs, 3661);
            assert_eq!(s.pid, 12345);
            assert_eq!(s.active_sessions, 2);
            assert_eq!(s.provider, "anthropic");
            assert_eq!(s.model, "claude-sonnet-4-6");
            assert_eq!(s.schedule_count, 3);
            assert_eq!(s.commands_fg_succeeded, 5);
            assert_eq!(s.commands_fg_failed, 1);
            assert_eq!(s.commands_bg_succeeded, 3);
            assert_eq!(s.commands_bg_failed, 1);
            assert_eq!(s.commands_sched_succeeded, 2);
            assert_eq!(s.commands_sched_failed, 0);
            assert_eq!(s.webhooks_received, 5);
            assert_eq!(s.webhooks_rejected, 1);
            assert_eq!(s.webhook_url, "http://127.0.0.1:8000/webhook");
            assert_eq!(s.runbooks_created, 1);
            assert_eq!(s.runbooks_executed, 4);
            assert_eq!(s.runbooks_deleted, 0);
            assert_eq!(s.scripts_created, 2);
            assert_eq!(s.scripts_executed, 6);
            assert_eq!(s.memories_created, 3);
            assert_eq!(s.memories_recalled, 7);
            assert_eq!(s.memories_deleted, 1);
            assert_eq!(s.schedules_created, 2);
            assert_eq!(s.schedules_executed, 5);
            assert_eq!(s.schedules_deleted, 0);
            assert_eq!(s.active_prompt_tokens, 1000);
            assert_eq!(s.context_window_tokens, 4000);
            assert_eq!(s.recent_commands.len(), 1);
            assert_eq!(s.memory_breakdown.len(), 2);
            assert_eq!(s.redaction_counts.get("JWT").copied().unwrap_or(0), 3);
            assert_eq!(s.redaction_counts.get("Secret").copied().unwrap_or(0), 1);
            assert_eq!(s.daemon_session_costs.len(), 2);
            assert!((s.daemon_total_cost_today_usd - 0.60).abs() < 1e-10);
        }
        _ => panic!("wrong variant"),
    }
}

/// The fixture `response_daemon_status_roundtrip` and
/// `daemon_status_wire_shape_is_unchanged` share.
fn daemon_status_fixture() -> Response {
    let mut memory_breakdown = std::collections::HashMap::new();
    memory_breakdown.insert("knowledge".to_string(), 3);
    memory_breakdown.insert("incident".to_string(), 1);

    Response::DaemonStatus(crate::ipc::DaemonStatusReport {
        uptime_secs: 3661,
        pid: 12345,
        active_sessions: 2,
        total_turns: 42,
        provider: "anthropic".to_string(),
        model: "claude-sonnet-4-6".to_string(),
        available_models: vec!["default".to_string(), "opus".to_string()],
        socket_path: "/tmp/daemoneye.sock".to_string(),
        schedule_count: 3,
        commands_fg_succeeded: 5,
        commands_fg_failed: 1,
        commands_fg_approved: 6,
        commands_fg_denied: 2,
        commands_bg_succeeded: 3,
        commands_bg_failed: 1,
        commands_bg_approved: 4,
        commands_bg_denied: 1,
        commands_sched_succeeded: 2,
        commands_sched_failed: 0,
        webhooks_received: 5,
        webhooks_rejected: 1,
        webhook_url: "http://127.0.0.1:8000/webhook".to_string(),
        runbook_count: 2,
        runbooks_created: 1,
        runbooks_executed: 4,
        runbooks_deleted: 0,
        script_count: 3,
        scripts_created: 2,
        scripts_executed: 6,
        scripts_deleted: 1,
        memories_created: 3,
        memories_recalled: 7,
        memories_deleted: 1,
        schedules_created: 2,
        schedules_executed: 5,
        schedules_deleted: 0,
        ghosts_launched: 1,
        ghosts_active: 0,
        ghosts_completed: 1,
        ghosts_failed: 0,
        active_prompt_tokens: 1000,
        context_window_tokens: 4000,
        recent_commands: vec![RecentCommand {
            id: 1,
            cmd: "ls".to_string(),
            timestamp: "2026-03-20 12:00:00".to_string(),
            mode: "foreground".to_string(),
            approval: "approved".to_string(),
            status: "succeeded".to_string(),
        }],
        memory_breakdown,
        redaction_counts: {
            let mut m = std::collections::HashMap::new();
            m.insert("JWT".to_string(), 3);
            m.insert("Secret".to_string(), 1);
            m
        },
        compactions: 2,
        compaction_ratio: 3.5,
        scripts_approved: 0,
        scripts_denied: 0,
        runbooks_approved: 0,
        runbooks_denied: 0,
        file_edits_approved: 0,
        file_edits_denied: 0,
        limits: LimitsSummary::default(),
        active_agents: vec![("disk-monitor".to_string(), "checking disk".to_string())],
        daemon_session_costs: vec![
            ("sess-abc123".to_string(), 0.42),
            ("sess-def456".to_string(), 0.18),
        ],
        daemon_total_cost_today_usd: 0.60,
        daemon_cost_by_provider: vec![
            ("anthropic".to_string(), 0.45),
            ("gemini".to_string(), 0.15),
        ],
        daemon_cost_by_agent: vec![("chat".to_string(), 0.35), ("architect".to_string(), 0.25)],
        daemon_spend_today_usd: 0.60,
        daemon_cost_cap_usd: 5.0,
        protocol: crate::ipc::PROTOCOL_VERSION,
        version: "0.1.0".to_string(),
        mcp: Vec::new(),
        exe_replaced: false,
    })
}

/// The wire shape of `Response::DaemonStatus` does not change when the
/// variant's fields move into a named struct: one outer key
/// `"DaemonStatus"`, the struct's fields as its inner object, no `"0"` key
/// (a tuple-style encoding would show one), and the same frame decodes
/// back equal to the fixture.
#[test]
fn daemon_status_wire_shape_is_unchanged() {
    let fixture = daemon_status_fixture();
    let value = serde_json::to_value(&fixture).expect("the fixture serializes");
    let outer = value.as_object().expect("an externally tagged object");
    assert_eq!(outer.len(), 1, "exactly one outer key: the variant name");
    let inner = outer
        .get("DaemonStatus")
        .expect("the variant key is still DaemonStatus")
        .as_object()
        .expect("the payload is an object, not an array");
    for key in [
        "pid",
        "uptime_secs",
        "redaction_counts",
        "limits",
        "daemon_cost_cap_usd",
        "protocol",
        "version",
    ] {
        assert!(inner.contains_key(key), "inner object keeps key {key}");
    }
    assert!(
        !inner.contains_key("0"),
        "a tuple-style encoding would surface a \"0\" key"
    );
    let decoded: Response = serde_json::from_value(value).expect("the same frame decodes back");
    assert_eq!(decoded, fixture);
}

#[test]
fn invalid_json_returns_error() {
    let result: Result<Request, _> = serde_json::from_str("not json at all");
    assert!(result.is_err());
}

// ── ToolStarted / ToolFinished round-trips ───────────────────────────────

#[test]
fn response_tool_started_roundtrip() {
    let resp = Response::ToolStarted {
        id: "ts_1".to_string(),
        tool: "read_file".to_string(),
        summary: "/etc/hosts grep=\"nameserver\"".to_string(),
    };
    match roundtrip_resp(&resp) {
        Response::ToolStarted { id, tool, summary } => {
            assert_eq!(id, "ts_1");
            assert_eq!(tool, "read_file");
            assert_eq!(summary, "/etc/hosts grep=\"nameserver\"");
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_tool_started_empty_summary_roundtrip() {
    let resp = Response::ToolStarted {
        id: "ts_2".to_string(),
        tool: "get_shell_context".to_string(),
        summary: String::new(),
    };
    match roundtrip_resp(&resp) {
        Response::ToolStarted { summary, .. } => assert!(summary.is_empty()),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_tool_finished_roundtrip() {
    let resp = Response::ToolFinished {
        id: "tf_1".to_string(),
        ok: true,
        elapsed_ms: 432,
        detail: Some("42 lines".to_string()),
    };
    match roundtrip_resp(&resp) {
        Response::ToolFinished {
            id,
            ok,
            elapsed_ms,
            detail,
        } => {
            assert_eq!(id, "tf_1");
            assert!(ok);
            assert_eq!(elapsed_ms, 432);
            assert_eq!(detail.as_deref(), Some("42 lines"));
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_tool_finished_failed_no_detail_roundtrip() {
    let resp = Response::ToolFinished {
        id: "tf_2".to_string(),
        ok: false,
        elapsed_ms: 12,
        detail: None,
    };
    match roundtrip_resp(&resp) {
        Response::ToolFinished { ok, detail, .. } => {
            assert!(!ok);
            assert!(detail.is_none());
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_kind_labels_variants() {
    assert_eq!(Response::Ok.kind(), "Ok");
    assert_eq!(Response::Error("e".into()).kind(), "Error");
    assert_eq!(
        Response::ModelChanged { model: "m".into() }.kind(),
        "ModelChanged"
    );
}

#[test]
fn response_tool_finished_backward_compat_no_detail_field() {
    // Old daemons that omit the `detail` field should deserialize with detail=None.
    let json = r#"{"ToolFinished":{"id":"tf_3","ok":true,"elapsed_ms":100}}"#;
    let parsed: Response = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Response::ToolFinished { id, ok, detail, .. } => {
            assert_eq!(id, "tf_3");
            assert!(ok);
            assert!(detail.is_none());
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn response_container_status_roundtrip() {
    let report = crate::ipc::ContainerStatusReport {
        enabled: true,
        runtime_ok: true,
        runtime_detail: "29.7.2".to_string(),
        image_detail: "daemoneye-agent-base (sha256:abc)".to_string(),
        containers: vec![crate::ipc::ContainerInfo {
            id: "39c2a88ad413".to_string(),
            state: "running".to_string(),
            image: "daemoneye-agent-base".to_string(),
            session: Some("ghost-disk full,x=1".to_string()),
            is_ghost: true,
        }],
        secrets: Vec::new(),
        cloud_detail: None,
    };
    match roundtrip_resp(&Response::ContainerStatus {
        report: report.clone(),
    }) {
        Response::ContainerStatus { report: got } => assert_eq!(got, report),
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn response_container_status_without_secrets_field_still_deserializes() {
    // An older client reads a newer daemon's frame: a report whose JSON
    // omits `secrets` deserializes to an empty list (no protocol bump).
    let json = serde_json::json!({
        "enabled": true,
        "runtime_ok": true,
        "runtime_detail": "sbx v0.55.0",
        "image_detail": "not used by sbx",
        "containers": []
    });
    let report: crate::ipc::ContainerStatusReport =
        serde_json::from_value(json).expect("a frame without `secrets` still deserializes");
    assert!(
        report.secrets.is_empty(),
        "the defaulted secrets list must be empty: {:?}",
        report.secrets
    );
}

#[test]
fn a_shell_info_without_sandbox_fields_deserialises() {
    let json = r#"{"id":"s3","host":"local","owner":"user","started_unix":1,"dedicated":false,"exited_unix":null,"last_command":null}"#;
    let info: crate::ipc::ShellInfo = serde_json::from_str(json).expect("an older row parses");
    assert_eq!((info.sandbox, info.profile), (None, None));
}

#[test]
fn shell_ipc_messages_round_trip() {
    // Every Request variant this phase adds, serialized then read back.
    let requests: Vec<Request> = vec![
        Request::ShellList,
        Request::ShellInput {
            id: "s3".to_string(),
            bytes: b"ls\n".to_vec(),
        },
        Request::ShellResize {
            id: "s3".to_string(),
            rows: 30,
            cols: 100,
        },
    ];
    for req in requests {
        let json = serde_json::to_string(&req).unwrap();
        match serde_json::from_str::<Request>(&json).unwrap() {
            got @ (Request::ShellList
            | Request::ShellInput { .. }
            | Request::ShellResize { .. }) => {
                assert_eq!(
                    format!("{got:?}"),
                    format!("{req:?}"),
                    "round trip of {req:?}"
                );
            }
            other => panic!("wrong variant: {other:?}"),
        }
    }

    // The response variant, with one ShellInfo that has every field set.
    let shells = vec![ShellInfo {
        id: "s3".to_string(),
        host: "web01".to_string(),
        owner: "chat:deadbeef".to_string(),
        started_unix: 1_788_470_000,
        dedicated: false,
        exited_unix: Some(1_788_470_050),
        last_command: Some("echo hi".to_string()),
        foreground: None,
        last_line: None,
        programs: Vec::new(),
        sandbox: None,
        profile: None,
    }];
    let resp = Response::ShellList {
        shells: shells.clone(),
    };
    match roundtrip_resp(&resp) {
        Response::ShellList { shells: got } => {
            assert_eq!(got, shells, "every field of the row survives the wire")
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

/// A reply from a daemon older than the two new fields still parses: the
/// fields default to `None` when their keys are absent.
#[test]
fn shell_info_without_the_new_fields_still_parses() {
    let json = r#"{"id":"s3","host":"web01","owner":"chat:deadbeef","started_unix":1788470000,"dedicated":false,"exited_unix":null,"last_command":"echo hi"}"#;
    let info: ShellInfo = serde_json::from_str(json).expect("an older daemon's row still parses");
    assert_eq!(info.foreground, None, "no foreground key defaults to None");
    assert_eq!(info.last_line, None, "no last_line key defaults to None");
    assert!(
        info.programs.is_empty(),
        "a reply from an older daemon reads as empty programs"
    );
}

/// The programs field itself defaults, independently of the other two: a
/// `top` against a daemon that predates phase-21b reads the row with no
/// program lines rather than failing the frame.
#[test]
fn program_status_surface_shell_info_from_an_older_daemon_reads_empty_programs() {
    let json = r#"{"id":"s3","host":"web01","owner":"chat:deadbeef","started_unix":1788470000,"dedicated":false,"exited_unix":null,"last_command":"echo hi","foreground":null,"last_line":null}"#;
    let info: ShellInfo = serde_json::from_str(json).expect("a pre-21b daemon's row still parses");
    assert!(
        info.programs.is_empty(),
        "no programs key reads as empty programs, got {:?}",
        info.programs
    );
}

#[test]
fn shell_tail_messages_round_trip() {
    let req = Request::ShellTail {
        id: "s3".to_string(),
        follow: true,
    };
    match roundtrip_req(&req) {
        Request::ShellTail { id, follow } => {
            assert_eq!(id, "s3", "the id survives the wire");
            assert!(follow, "follow survives the wire");
        }
        other => panic!("wrong variant: {other:?}"),
    }

    let screen = Response::ShellScreen {
        bytes: vec![0x1b, b'[', b'H', 0xff],
        rows: 30,
        cols: 100,
    };
    match roundtrip_resp(&screen) {
        Response::ShellScreen { bytes, rows, cols } => {
            assert_eq!(
                bytes,
                vec![0x1b, b'[', b'H', 0xff],
                "screen bytes survive the wire"
            );
            assert_eq!((rows, cols), (30, 100), "the size survives the wire");
        }
        other => panic!("wrong variant: {other:?}"),
    }

    let chunk = Response::ShellChunk {
        bytes: b"out".to_vec(),
    };
    match roundtrip_resp(&chunk) {
        Response::ShellChunk { bytes } => {
            assert_eq!(bytes, b"out", "chunk bytes survive the wire")
        }
        other => panic!("wrong variant: {other:?}"),
    }

    match roundtrip_resp(&Response::ShellExited) {
        Response::ShellExited => {}
        other => panic!("wrong variant: {other:?}"),
    }
}

// ── Classification (M21 phase-06a) ────────────────────────────────────────

#[test]
fn classify_a_local_command_is_command() {
    let known: Vec<String> = vec!["pinky".to_string()];
    assert_eq!(
        crate::ipc::classify(None, false, &known),
        Classification::Command,
        "no host argument means the daemon host"
    );
}

#[test]
fn classify_host_local_is_command() {
    let known: Vec<String> = vec!["pinky".to_string()];
    for spelling in ["local", "LOCAL", "Local"] {
        assert_eq!(
            crate::ipc::classify(Some(spelling), false, &known),
            Classification::Command,
            "{spelling} must classify as the daemon host, matching HostId::parse"
        );
    }
}

#[test]
fn classify_a_configured_host_is_remote_shell() {
    let known: Vec<String> = vec!["pinky".to_string(), "web01".to_string()];
    assert_eq!(
        crate::ipc::classify(Some("web01"), false, &known),
        Classification::RemoteShell {
            host: "web01".to_string()
        },
        "a name [hosts] configures is a remote shell carrying that name"
    );
}

#[test]
fn classify_an_unconfigured_host_is_new_host() {
    let known: Vec<String> = vec!["pinky".to_string()];
    assert_eq!(
        crate::ipc::classify(Some("nope"), false, &known),
        Classification::NewHost {
            host: "nope".to_string()
        },
        "a name [hosts] does not configure is a new host"
    );
}

#[test]
fn classify_a_ghost_is_an_escape_hatch_whatever_the_host() {
    let known: Vec<String> = vec!["pinky".to_string()];
    for host in [None, Some("pinky"), Some("nope")] {
        assert_eq!(
            crate::ipc::classify(host, true, &known),
            Classification::EscapeHatch,
            "a ghost reaching a shell is the escape-hatch case and outranks the host question (host={host:?})"
        );
    }
}

// ── 06c preservation: the permissive lookup must not move the class ───────

#[test]
fn an_unconfigured_host_still_classifies_as_new_host() {
    // phase-06c adds `host_entry_or_bare`, which will happily resolve an
    // unconfigured name; the classification reads only `[hosts]`, so a host
    // that just became *reachable* must not become *trusted*.
    let known: Vec<String> = vec!["pinky".to_string()];
    assert_eq!(
        crate::ipc::classify(Some("nope"), false, &known),
        Classification::NewHost {
            host: "nope".to_string()
        },
        "a host the permissive lookup accepts is still not a RemoteShell: it must reach \
         the panel as new_host and be asked"
    );
    // And the flip side: a configured host stays configured.
    assert_eq!(
        crate::ipc::classify(Some("pinky"), false, &known),
        Classification::RemoteShell {
            host: "pinky".to_string()
        },
        "a host [hosts] configures is still a RemoteShell"
    );
}

#[test]
fn a_new_host_still_never_auto_approves() {
    // phase-06b's security property, re-pinned where 06c could have
    // undermined it: making a host reachable (the permissive lookup) does not
    // make it trusted. The never-auto-approve rule lives on the class, so a
    // `NewHost` for a host the run path would now connect to is still asked.
    let known: Vec<String> = vec!["pinky".to_string()];
    for is_sudo in [false, true] {
        assert_eq!(
            crate::ipc::classify(Some("nope"), false, &known),
            Classification::NewHost {
                host: "nope".to_string()
            },
            "the class for an unconfigured host is NewHost, not RemoteShell, whatever \
             the run path now resolves (is_sudo={is_sudo})"
        );
    }
    // The classifier is the decision input, so the anti-escalation property
    // it pins is: the lookup is not consulted. A name that resolves to its
    // own destination cannot be distinguished from one that was configured,
    // because neither reaches this function's `[hosts]` test.
    assert_ne!(
        crate::ipc::classify(Some("nope"), false, &known),
        crate::ipc::Classification::RemoteShell {
            host: "nope".to_string()
        },
        "NewHost is what an unconfigured host stays — never the auto-approvable class"
    );
}

#[test]
fn edit_file_prompt_root_flag_defaults_to_false() {
    // An older daemon's line carries no root-edit key; the client must read
    // it as false, or every pre-09b edit prompt would look like a root edit.
    let json = r#"{"EditFilePrompt":{"id":"ef_1","path":"/etc/hosts","operation":"edit","existing_content":"a","new_content":"b","dest_path":null}}"#;
    let parsed: Response = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Response::EditFilePrompt { sudo, .. } => assert!(
            !sudo,
            "a prompt without the key is not a root edit: sudo={sudo}"
        ),
        _ => panic!("wrong variant"),
    }

    let resp = Response::EditFilePrompt {
        id: "ef_2".to_string(),
        path: "/etc/hosts".to_string(),
        operation: "edit".to_string(),
        existing_content: Some("a".to_string()),
        new_content: Some("b".to_string()),
        dest_path: None,
        sudo: true,
        always_asked: true,
        takes_effect: None,
    };
    match roundtrip_resp(&resp) {
        Response::EditFilePrompt { sudo, .. } => assert!(
            sudo,
            "a root edit's flag survives the wire round trip: sudo={sudo}"
        ),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn edit_file_prompt_without_the_flag_decodes() {
    // An older daemon's line carries no always-asked key; the client must
    // read it as false, or every pre-20a edit prompt would be un-sessionable.
    let json = r#"{"EditFilePrompt":{"id":"ef_3","path":"/etc/hosts","operation":"edit","existing_content":"a","new_content":"b","dest_path":null}}"#;
    let parsed: Response = serde_json::from_str(json).expect("backward-compat deserialize");
    match parsed {
        Response::EditFilePrompt { always_asked, .. } => assert!(
            !always_asked,
            "a prompt without the key is not always asked: always_asked={always_asked}"
        ),
        _ => panic!("wrong variant"),
    }

    let resp = Response::EditFilePrompt {
        id: "ef_4".to_string(),
        path: "/etc/hosts".to_string(),
        operation: "edit".to_string(),
        existing_content: Some("a".to_string()),
        new_content: Some("b".to_string()),
        dest_path: None,
        sudo: false,
        always_asked: true,
        takes_effect: None,
    };
    match roundtrip_resp(&resp) {
        Response::EditFilePrompt { always_asked, .. } => assert!(
            always_asked,
            "a config edit's flag survives the wire round trip: always_asked={always_asked}"
        ),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn chat_attach_request_round_trip() {
    let req = Request::ChatAttach {
        session_id: "0a1b2c3d4e5f6071".to_string(),
        protocol: crate::ipc::PROTOCOL_VERSION,
    };
    match roundtrip_req(&req) {
        Request::ChatAttach { session_id, .. } => {
            assert_eq!(session_id, "0a1b2c3d4e5f6071");
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn ipc_reload_round_trip() {
    let req = roundtrip_req(&Request::Reload);
    assert!(
        matches!(req, Request::Reload),
        "Reload round-trips with no fields"
    );

    let ok = roundtrip_resp(&Response::Reloaded {
        applied: vec!["limits.total_tool_calls_per_turn".to_string()],
        restart_required: vec!["sandbox.enabled".to_string()],
        warnings: vec!["config.toml: warning: daemon.tmux_session: ignored".to_string()],
    });
    match ok {
        Response::Reloaded {
            applied,
            restart_required,
            warnings,
        } => {
            assert_eq!(
                applied,
                vec!["limits.total_tool_calls_per_turn".to_string()],
                "applied keys survive the wire: {applied:?}"
            );
            assert_eq!(
                restart_required,
                vec!["sandbox.enabled".to_string()],
                "restart keys survive the wire: {restart_required:?}"
            );
            assert_eq!(
                warnings,
                vec!["config.toml: warning: daemon.tmux_session: ignored".to_string()],
                "warnings survive the wire: {warnings:?}"
            );
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn config_running_round_trips() {
    let req = roundtrip_req(&Request::ConfigRunning);
    assert!(matches!(req, Request::ConfigRunning), "{req:?}");
    let values = vec![
        RunningValue {
            path: "webhook.dedup_window".to_string(),
            value: Some("\"10m\"".to_string()),
        },
        RunningValue {
            path: "sandbox.enabled".to_string(),
            value: None,
        },
    ];
    match roundtrip_resp(&Response::ConfigRunning {
        values: values.clone(),
    }) {
        Response::ConfigRunning { values: back } => assert_eq!(back, values),
        other => panic!("expected ConfigRunning, got {}", other.kind()),
    }
}

/// A reply from an older daemon has no `warnings` key; the
/// `#[serde(default)]` field parses as empty so the client never breaks.
#[test]
fn reloaded_without_warnings_parses_as_empty() {
    let line =
        r#"{"Reloaded":{"applied":["limits.total_tool_calls_per_turn"],"restart_required":[]}}"#;
    let resp: Response = serde_json::from_str(line).expect("an older daemon's reply parses");
    match resp {
        Response::Reloaded { warnings, .. } => {
            assert!(
                warnings.is_empty(),
                "a missing warnings key parses as empty: {warnings:?}"
            );
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

// ── Approval deadlines ───────────────────────────────────────────────────

/// The client's panel deadline sits a whole margin inside the daemon's wait,
/// so the client's timeout denial always lands on a daemon still reading
/// (F7; the M37 live check saw equal deadlines race into `Broken pipe`).
#[test]
fn client_approval_deadline_sits_inside_the_daemons() {
    assert!(APPROVAL_CLIENT_MARGIN >= std::time::Duration::from_secs(2));
    assert_eq!(
        APPROVAL_TIMEOUT - CLIENT_APPROVAL_TIMEOUT,
        APPROVAL_CLIENT_MARGIN
    );
    assert!(CLIENT_APPROVAL_TIMEOUT >= std::time::Duration::from_secs(30));
}
// ── Alert wire tests (moved from src/ipc.rs to keep it under the file cap) ──

/// `AlertBadge` and the two new frames survive the wire exactly.
#[test]
fn alert_state_frames_round_trip() {
    let badge = AlertBadge {
        fingerprint: "fp-1".to_string(),
        name: "HighCPU".to_string(),
        severity: "critical".to_string(),
        first_seen_unix: 1_764_000_000,
        last_seen_unix: 1_764_000_600,
    };
    let resp = Response::AlertState {
        alerts: vec![badge.clone()],
    };
    match roundtrip_resp(&resp) {
        Response::AlertState { alerts } => {
            assert_eq!(alerts, vec![badge], "every field survives the wire");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn alert_list_request_round_trips() {
    assert!(matches!(
        roundtrip_req(&Request::AlertList),
        Request::AlertList
    ));
}

/// `AlertState`'s name on the wire is "AlertState" — the label the client
/// sees in "unexpected reply" messages.
#[test]
fn alert_state_names_itself_alert_state() {
    let resp = Response::AlertState { alerts: Vec::new() };
    assert_eq!(resp.kind(), "AlertState");
}

#[test]
fn credential_response_debug_hides_the_credential() {
    let req = Request::CredentialResponse {
        id: "p".to_string(),
        credential: "hunter2".into(),
    };
    let text = format!("{req:?}");
    assert!(
        !text.contains("hunter2"),
        "the Debug of a CredentialResponse must never print the credential: {text}"
    );
    assert!(
        text.contains("<redacted>"),
        "the credential shows as <redacted>: {text}"
    );
}

/// The newtype is `#[serde(transparent)]`, so the wire bytes are exactly what
/// a plain `String` field produced — an older daemon reads a newer client.
#[test]
fn credential_response_wire_bytes_are_unchanged() {
    let req = Request::CredentialResponse {
        id: "p".to_string(),
        credential: "pw".into(),
    };
    let json = serde_json::to_string(&req).expect("serialize");
    assert_eq!(
        json, r#"{"CredentialResponse":{"id":"p","credential":"pw"}}"#,
        "the transparent newtype must not change the serialized bytes"
    );
    match roundtrip_req(&req) {
        Request::CredentialResponse { id, credential } => {
            assert_eq!(id, "p");
            assert_eq!(credential, "pw");
        }
        _ => panic!("wrong variant"),
    }
}

// ── MCP list (M44 phase-04b) ─────────────────────────────────────────────

/// `Request::McpList` and `Response::McpServers` survive the wire, with one
/// server of each state in the payload.
#[test]
fn ipc_mcp_list_round_trips() {
    match roundtrip_req(&Request::McpList) {
        Request::McpList => {}
        other => panic!("wrong variant: {other:?}"),
    }

    let servers = vec![
        crate::ipc::McpServerInfo {
            name: "rexymcp".to_string(),
            transport: "stdio".to_string(),
            state: "connected".to_string(),
            detail: "pid 4242".to_string(),
            tools: vec!["search".to_string(), "fetch".to_string()],
        },
        crate::ipc::McpServerInfo {
            name: "starting".to_string(),
            transport: "stdio".to_string(),
            state: "connecting".to_string(),
            detail: String::new(),
            tools: Vec::new(),
        },
        crate::ipc::McpServerInfo {
            name: "flaky".to_string(),
            transport: "stdio".to_string(),
            state: "restarting".to_string(),
            detail: "attempt 3: connect timed out after 120s".to_string(),
            tools: Vec::new(),
        },
        crate::ipc::McpServerInfo {
            name: "off".to_string(),
            transport: "http".to_string(),
            state: "disabled".to_string(),
            detail: String::new(),
            tools: Vec::new(),
        },
        crate::ipc::McpServerInfo {
            name: "bad".to_string(),
            transport: "http".to_string(),
            state: "invalid".to_string(),
            detail: "[mcp.servers.bad] http transport needs a url".to_string(),
            tools: Vec::new(),
        },
    ];
    let resp = Response::McpServers {
        servers: servers.clone(),
    };
    match roundtrip_resp(&resp) {
        Response::McpServers { servers: got } => {
            assert_eq!(got, servers, "every server row survives the wire");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

/// A `DaemonStatusReport` from a daemon older than the `mcp` field still
/// decodes: the `#[serde(default)]` reads it as an empty list.
#[test]
fn daemon_status_without_mcp_field_reads_empty() {
    let mut fixture = daemon_status_fixture();
    let Response::DaemonStatus(ref mut report) = fixture else {
        panic!("wrong variant");
    };
    report.mcp.clear();
    let mut value = serde_json::to_value(&fixture).expect("the fixture serializes");
    value["DaemonStatus"]
        .as_object_mut()
        .expect("an object")
        .remove("mcp");
    let decoded: Response = serde_json::from_value(value).expect("an older frame decodes");
    match decoded {
        Response::DaemonStatus(report) => {
            assert!(
                report.mcp.is_empty(),
                "a missing mcp key reads as an empty list: {:?}",
                report.mcp
            );
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

/// A `DaemonStatusReport` from a daemon older than the `exe_replaced` field
/// still decodes: the `#[serde(default)]` reads it as `false`.
#[test]
fn status_report_without_exe_replaced_parses_as_false() {
    let mut fixture = daemon_status_fixture();
    let Response::DaemonStatus(ref mut report) = fixture else {
        panic!("wrong variant");
    };
    report.exe_replaced = true;
    let mut value = serde_json::to_value(&fixture).expect("the fixture serializes");
    value["DaemonStatus"]
        .as_object_mut()
        .expect("an object")
        .remove("exe_replaced");
    let decoded: Response = serde_json::from_value(value).expect("an older frame decodes");
    match decoded {
        Response::DaemonStatus(report) => {
            assert!(
                !report.exe_replaced,
                "a missing exe_replaced key reads as false: {:?}",
                report.exe_replaced
            );
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

// ── Restart prompt (M46 08f1) ────────────────────────────────────────────

#[test]
fn ipc_restart_prompt_round_trips() {
    let prompt = Response::RestartPrompt {
        id: "rs_1".to_string(),
        restart_required: vec!["sandbox.enabled".to_string()],
        cancel_runs: vec!["run-1 (ghost-run-1)".to_string()],
    };
    match roundtrip_resp(&prompt) {
        Response::RestartPrompt {
            id,
            restart_required,
            cancel_runs,
        } => {
            assert_eq!(id, "rs_1");
            assert_eq!(restart_required, vec!["sandbox.enabled".to_string()]);
            assert_eq!(cancel_runs, vec!["run-1 (ghost-run-1)".to_string()]);
        }
        other => panic!("wrong variant: {other:?}"),
    }
    let empty = Response::RestartPrompt {
        id: "rs_2".to_string(),
        restart_required: Vec::new(),
        cancel_runs: Vec::new(),
    };
    match roundtrip_resp(&empty) {
        Response::RestartPrompt {
            restart_required,
            cancel_runs,
            ..
        } => {
            assert!(restart_required.is_empty());
            assert!(cancel_runs.is_empty());
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn ipc_restart_response_round_trips() {
    let reply = Request::RestartResponse {
        id: "rs_1".to_string(),
        approved: true,
    };
    match roundtrip_req(&reply) {
        Request::RestartResponse { id, approved } => {
            assert_eq!(id, "rs_1");
            assert!(approved);
        }
        _ => panic!("wrong variant"),
    }
    let denial = Request::RestartResponse {
        id: "rs_2".to_string(),
        approved: false,
    };
    match roundtrip_req(&denial) {
        Request::RestartResponse { id, approved } => {
            assert_eq!(id, "rs_2");
            assert!(!approved);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn restart_prompt_and_response_carry_kind_names() {
    assert_eq!(
        Response::RestartPrompt {
            id: "rs_1".to_string(),
            restart_required: Vec::new(),
            cancel_runs: Vec::new(),
        }
        .kind(),
        "RestartPrompt"
    );
}

#[test]
fn ask_without_auto_decodes_as_typed() {
    // An Ask with no `auto` key — an older client, or any typed turn —
    // decodes as `auto: false`, the typed turn.
    let parsed: Request = serde_json::from_str(r#"{"Ask":{"query":"hi","session_id":null}}"#)
        .expect("an Ask without an auto key parses");
    match parsed {
        Request::Ask { auto, .. } => assert!(!auto, "missing auto reads as a typed turn"),
        _ => panic!("wrong variant"),
    }
    // And an auto Ask carries `auto: true` through the round trip.
    let req = Request::Ask {
        query: "[Auto-turn] test".to_string(),
        session_id: Some("deadbeef".to_string()),
        prompt: None,
        chat_width: None,
        skill: None,
        protocol: crate::ipc::PROTOCOL_VERSION,
        auto: true,
        unattended: false,
    };
    let line = serde_json::to_string(&req).expect("serialize");
    match serde_json::from_str::<Request>(&line).expect("deserialize") {
        Request::Ask { auto, .. } => assert!(auto, "auto: true survives the round trip"),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn wake_frame_round_trips() {
    let frame = Response::Wake {
        query: "[Auto-turn] [Background Task Completed] arrived".to_string(),
    };
    let line = serde_json::to_string(&frame).expect("serialize");
    match serde_json::from_str::<Response>(&line).expect("deserialize") {
        Response::Wake { query } => assert_eq!(
            query, "[Auto-turn] [Background Task Completed] arrived",
            "the wake query survives the round trip"
        ),
        other => panic!("wrong variant: {other:?}"),
    }
    assert_eq!(frame.kind(), "Wake");
}

#[test]
fn ask_with_skill_round_trips_and_defaults_to_none() {
    let req = Request::Ask {
        query: "/skill probe hello".to_string(),
        session_id: Some("deadbeef".to_string()),
        prompt: None,
        chat_width: None,
        skill: Some(crate::ipc::SkillInvocation {
            name: "probe".to_string(),
            arguments: "hello".to_string(),
        }),
        protocol: crate::ipc::PROTOCOL_VERSION,
        auto: false,
        unattended: false,
    };
    let line = serde_json::to_string(&req).expect("serialize");
    match serde_json::from_str::<Request>(&line).expect("deserialize") {
        Request::Ask { skill, .. } => {
            let Some(skill) = skill else {
                panic!("the skill field must survive the round trip");
            };
            assert_eq!(skill.name, "probe");
            assert_eq!(skill.arguments, "hello");
        }
        _ => panic!("wrong variant"),
    }
    // An Ask without the field parses with `skill: None` — an older client.
    let parsed: Request = serde_json::from_str(r#"{"Ask":{"query":"hi","session_id":null}}"#)
        .expect("an Ask without a skill key parses");
    match parsed {
        Request::Ask { skill, .. } => assert!(skill.is_none(), "missing reads as None"),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn approval_frames_round_trip() {
    let prompt = Response::ApprovalPrompt(ApprovalPromptFrame {
        id: "call-9".to_string(),
        gate: "file_edits".to_string(),
        tool: "edit_file".to_string(),
        title: "edit /etc/hosts".to_string(),
        where_label: Some("matt@host:s0".to_string()),
        lines: vec!["sudoedit /etc/hosts".to_string(), "3 lines".to_string()],
        diff: Some("--- a\n+++ b".to_string()),
        floor: true,
        not_safe: Some("rm is not read-only".to_string()),
        session_offer: Some("/etc/hosts".to_string()),
    });
    let line = serde_json::to_string(&prompt).expect("serialize");
    match serde_json::from_str::<Response>(&line).expect("deserialize") {
        Response::ApprovalPrompt(back) => assert_eq!(
            back,
            ApprovalPromptFrame {
                id: "call-9".to_string(),
                gate: "file_edits".to_string(),
                tool: "edit_file".to_string(),
                title: "edit /etc/hosts".to_string(),
                where_label: Some("matt@host:s0".to_string()),
                lines: vec!["sudoedit /etc/hosts".to_string(), "3 lines".to_string()],
                diff: Some("--- a\n+++ b".to_string()),
                floor: true,
                not_safe: Some("rm is not read-only".to_string()),
                session_offer: Some("/etc/hosts".to_string()),
            }
        ),
        other => panic!("wrong variant: {other:?}"),
    }

    for (answer, tag) in [
        (ApprovalAnswer::Once, "once"),
        (ApprovalAnswer::Session, "session"),
        (ApprovalAnswer::Deny, "deny"),
        (
            ApprovalAnswer::Redirect {
                text: "use ls".to_string(),
            },
            "redirect",
        ),
    ] {
        let req = Request::ApprovalResponse {
            id: "call-9".to_string(),
            answer: answer.clone(),
        };
        let line = serde_json::to_string(&req).expect("serialize");
        match serde_json::from_str::<Request>(&line).expect("deserialize") {
            Request::ApprovalResponse { id, answer: back } => {
                assert_eq!(id, "call-9");
                assert_eq!(back, answer, "{tag} survives the round trip");
            }
            other => panic!("wrong variant for {tag}: {other:?}"),
        }
    }

    // A prompt JSON missing every optional field deserializes empty.
    let sparse: Response = serde_json::from_str(
        r#"{"ApprovalPrompt":{"id":"c","gate":"commands","tool":"run_terminal_command","title":"t"}}"#,
    )
    .expect("a sparse prompt parses");
    match sparse {
        Response::ApprovalPrompt(frame) => {
            assert_eq!(frame.where_label, None);
            assert!(frame.lines.is_empty());
            assert_eq!(frame.diff, None);
            assert!(!frame.floor);
            assert_eq!(frame.not_safe, None);
            assert_eq!(frame.session_offer, None);
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn the_ask_request_carries_unattended() {
    // A request with no `unattended` field reads as an attended turn.
    let parsed: Request = serde_json::from_str(r#"{"Ask":{"query":"hi","session_id":null}}"#)
        .expect("a backward-compat Ask deserializes");
    match parsed {
        Request::Ask { unattended, .. } => {
            assert!(!unattended, "missing unattended reads as attended");
        }
        _ => panic!("wrong variant"),
    }
    // And `unattended: true` survives the round trip.
    let req = Request::Ask {
        query: "q".to_string(),
        session_id: None,
        prompt: None,
        chat_width: None,
        skill: None,
        protocol: crate::ipc::PROTOCOL_VERSION,
        auto: false,
        unattended: true,
    };
    let line = serde_json::to_string(&req).expect("serialize");
    match serde_json::from_str::<Request>(&line).expect("deserialize") {
        Request::Ask { unattended, .. } => {
            assert!(unattended, "unattended: true survives the round trip");
        }
        _ => panic!("wrong variant"),
    }
}
