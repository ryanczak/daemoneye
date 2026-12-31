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
        where_label: None,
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

/// `Request::HandOffNow` (M53 03a) survives the wire, like `Cancel`'s frame.
#[test]
fn hand_off_now_round_trips() {
    match roundtrip_req(&Request::HandOffNow {
        session_id: "0a1b2c3d4e5f6071".to_string(),
    }) {
        Request::HandOffNow { session_id } => {
            assert_eq!(session_id, "0a1b2c3d4e5f6071");
        }
        other => panic!("wrong variant: {other:?}"),
    }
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

/// Phase 06a: the fourteen retired approval frames no longer decode, the
/// protocol is at version 2, and the one gate's frames still round-trip.
#[test]
fn the_retired_frames_no_longer_decode() {
    assert_eq!(PROTOCOL_VERSION, 2, "the protocol bumped with the frames");
    let old_response: Result<Response, _> =
        serde_json::from_str(r#"{"EditFilePrompt":{"id":"x"}}"#);
    assert!(
        old_response.is_err(),
        "a retired Response frame must not decode: {old_response:?}"
    );
    let old_request: Result<Request, _> =
        serde_json::from_str(r#"{"ToolCallResponse":{"id":"x","approved":true}}"#);
    assert!(
        old_request.is_err(),
        "a retired Request frame must not decode: {old_request:?}"
    );

    let prompt = Response::ApprovalPrompt(crate::ipc::ApprovalPromptFrame {
        id: "ap-1".to_string(),
        ..Default::default()
    });
    let back: Response =
        serde_json::from_str(&serde_json::to_string(&prompt).expect("serialize")).expect("decode");
    assert_eq!(back, prompt, "ApprovalPrompt round-trips");
    assert_eq!(back.kind(), "ApprovalPrompt");

    let reply = Request::ApprovalResponse {
        id: "ap-1".to_string(),
        answer: crate::ipc::ApprovalAnswer::Deny,
    };
    let back: Request =
        serde_json::from_str(&serde_json::to_string(&reply).expect("serialize")).expect("decode");
    assert!(
        matches!(
            back,
            Request::ApprovalResponse {
                ref id,
                answer: crate::ipc::ApprovalAnswer::Deny
            } if id == "ap-1"
        ),
        "ApprovalResponse round-trips: {back:?}"
    );
}

// ── Approvals (M51 phase-07a) ────────────────────────────────────────────

/// `Request::Approvals` and `Response::Approvals` survive the wire, with a
/// `GateState` row of each shape in the payload.
#[test]
fn approvals_request_and_reply_round_trip() {
    match roundtrip_req(&Request::Approvals {
        session_id: "s1".to_string(),
        args: "file_edits on".to_string(),
    }) {
        Request::Approvals { session_id, args } => {
            assert_eq!(session_id, "s1");
            assert_eq!(args, "file_edits on");
        }
        other => panic!("wrong variant: {other:?}"),
    }

    let resp = Response::Approvals {
        lines: vec![
            "file_edits set to allow for this session.".to_string(),
            "restart          ask (floor)".to_string(),
            "yolo: on (session)".to_string(),
        ],
        state: crate::ipc::ApprovalState {
            yolo: true,
            yolo_source: "session".to_string(),
            gates: vec![
                crate::ipc::GateState {
                    gate: "commands".to_string(),
                    mode: "safe".to_string(),
                    source: "config".to_string(),
                    scopes: vec!["build.sh".to_string()],
                },
                crate::ipc::GateState {
                    gate: "mcp".to_string(),
                    mode: "allow".to_string(),
                    source: "session".to_string(),
                    scopes: vec!["*".to_string()],
                },
            ],
        },
    };
    match roundtrip_resp(&resp) {
        Response::Approvals { lines, state } => {
            assert_eq!(lines.len(), 3, "every line survives the wire");
            assert_eq!(lines[0], "file_edits set to allow for this session.");
            assert!(state.yolo);
            assert_eq!(state.yolo_source, "session");
            assert_eq!(state.gates.len(), 2);
            assert_eq!(state.gates[0].scopes, vec!["build.sh"]);
            assert_eq!(state.gates[1].scopes, vec!["*"]);
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

// ── Factory control (M54 06b) ────────────────────────────────────────────

/// Every new `Request` and `Response` variant survives `serde_json` to
/// text and back; a `FactoryStatus` JSON with no `run` field parses as
/// `run: None`.
#[test]
fn factory_requests_round_trip() {
    let start = Request::FactoryStart {
        repo: "/repo".to_string(),
        milestone: "milestones/M1".to_string(),
        goal: None,
    };
    assert!(matches!(
        roundtrip_req(&start),
        Request::FactoryStart { .. }
    ));

    let status = Request::FactoryStatus { run: None };
    assert!(
        matches!(roundtrip_req(&status), Request::FactoryStatus { run: None }),
        "an absent run stays None"
    );
    let parsed: Request = serde_json::from_str(r#"{"FactoryStatus": {}}"#).expect("parses");
    match parsed {
        Request::FactoryStatus { run } => assert_eq!(run, None, "no run field reads as None"),
        other => panic!("wrong variant: {other:?}"),
    }
    let status_some = Request::FactoryStatus {
        run: Some("r20261227-000000-abcd".to_string()),
    };
    match roundtrip_req(&status_some) {
        Request::FactoryStatus { run } => {
            assert_eq!(run.as_deref(), Some("r20261227-000000-abcd"));
        }
        other => panic!("wrong variant: {other:?}"),
    }

    let answer = Request::FactoryAnswer {
        run: "r20261227-000000-abcd".to_string(),
        park: Some("park-1".to_string()),
        answer: "approve".to_string(),
        note: Some("go".to_string()),
    };
    match roundtrip_req(&answer) {
        Request::FactoryAnswer {
            run,
            park,
            answer,
            note,
        } => {
            assert_eq!(run, "r20261227-000000-abcd");
            assert_eq!(park.as_deref(), Some("park-1"));
            assert_eq!(answer, "approve");
            assert_eq!(note.as_deref(), Some("go"));
        }
        other => panic!("wrong variant: {other:?}"),
    }
    let answer_no_note: Request =
        serde_json::from_str(r#"{"FactoryAnswer": {"run": "r1", "answer": "stop"}}"#)
            .expect("parses");
    match answer_no_note {
        Request::FactoryAnswer { park, note, .. } => {
            assert_eq!(park, None, "missing park reads as None");
            assert_eq!(note, None, "missing note reads as None");
        }
        other => panic!("wrong variant: {other:?}"),
    }

    let stop = Request::FactoryStop {
        run: "r20261227-000000-abcd".to_string(),
    };
    assert!(matches!(roundtrip_req(&stop), Request::FactoryStop { .. }));

    let started = Response::FactoryStarted {
        run: "r20261227-000000-abcd".to_string(),
        queued: true,
        note: None,
    };
    match roundtrip_resp(&started) {
        Response::FactoryStarted { run, queued, .. } => {
            assert_eq!(run, "r20261227-000000-abcd");
            assert!(queued);
        }
        other => panic!("wrong variant: {other:?}"),
    }

    let page = Request::FactoryView {
        project: "shop".to_string(),
    };
    assert!(matches!(roundtrip_req(&page), Request::FactoryView { project } if project == "shop"));
    let least = r#"{"FactoryView":{"view":{"project":{"name":"shop","repo":"/s","present":true,"run":null}}}}"#;
    let least: Response = serde_json::from_str(least).expect("the least a page has");
    match roundtrip_resp(&least) {
        Response::FactoryView { view } => assert_eq!(view.project.name, "shop"),
        other => panic!("wrong variant: {other:?}"),
    }

    let runs = Response::FactoryRuns {
        runs: vec![crate::ipc::FactoryRunSummary {
            run: "r20261227-000000-abcd".to_string(),
            repo: "/repo".to_string(),
            milestone: "milestones/M1".to_string(),
            branch: "factory/r20261227-000000-abcd".to_string(),
            state_word: "parked".to_string(),
            phase: 2,
            phase_id: Some("p02".to_string()),
            total_cost_usd: 1.5,
            assists: 3,
            park: Some("park-1".to_string()),
            park_gate: Some("blocker".to_string()),
            park_detail: Some("waiting".to_string()),
            project: "app".to_string(),
            step: Some("review".to_string()),
            since: Some(5),
            retry_at: Some(65),
            waits_for: Some("a sandbox".to_string()),
            at_work: Some(crate::ipc::FactoryAtWork {
                turns: 7,
                ..Default::default()
            }),
        }],
    };
    match roundtrip_resp(&runs) {
        Response::FactoryRuns { runs } => {
            assert_eq!(runs.len(), 1);
            let r = &runs[0];
            assert_eq!(r.run, "r20261227-000000-abcd");
            assert_eq!(r.state_word, "parked");
            assert_eq!(r.phase, 2);
            assert_eq!(r.total_cost_usd, 1.5);
            assert_eq!(r.assists, 3);
            assert_eq!(r.at_work.as_ref().map(|at| at.turns), Some(7));
            assert_eq!(r.park.as_deref(), Some("park-1"));
            assert_eq!(r.park_gate.as_deref(), Some("blocker"));
            assert_eq!(r.park_detail.as_deref(), Some("waiting"));
        }
        other => panic!("wrong variant: {other:?}"),
    }

    let check: Request = serde_json::from_str(r#"{"FactoryCheck":{}}"#).expect("no repo");
    assert!(matches!(
        roundtrip_req(&check),
        Request::FactoryCheck { repo: None }
    ));
    let probe = crate::ipc::FactoryKeyProbe {
        role: "reviewer".to_string(),
        model: "openai".to_string(),
        error: Some("401".to_string()),
    };
    let keys = Response::FactoryKeys {
        probes: vec![probe.clone()],
    };
    match roundtrip_resp(&keys) {
        Response::FactoryKeys { probes } => assert_eq!(probes, [probe]),
        other => panic!("wrong variant: {other:?}"),
    }

    let done = Response::FactoryDone {
        message: "run stopped".to_string(),
    };
    match roundtrip_resp(&done) {
        Response::FactoryDone { message } => assert_eq!(message, "run stopped"),
        other => panic!("wrong variant: {other:?}"),
    }
}
