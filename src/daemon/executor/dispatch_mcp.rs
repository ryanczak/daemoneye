//! `execute_tool_call`'s arm for MCP tool calls (M44 phase 06a): resolve the
//! mangled name through the catalog, find the server's live connection, gate
//! the call (a chat prompt unless the entry's `auto_approve` names the tool; a
//! ghost needs its agent's tool policy to allow the tool by name), run it with
//! the entry's timeout under the client keepalive, and hand the model the
//! masked, capped text. One `mcp_call` event per call — never the arguments
//! or the result. A child module of `src/daemon/executor/mod.rs`.

use super::*;
use crate::agents::policy::ToolPolicy;
use crate::config::McpServerEntry;
use serde_json::Value;

/// The most of a call's arguments the approval prompt shows.
const PROMPT_ARGUMENT_BYTES: usize = 8192;

/// A chat user's answer to an `McpCallPrompt`.
#[derive(Debug, PartialEq)]
pub(super) enum McpReply {
    Approved,
    Declined,
    /// A typed message: the turn is redirected, as `ToolCallResponse` does.
    Redirect(String),
}

/// The reply line to prompt `id`. A reply for another prompt, a reply of
/// another kind and an unparseable line are all declines, never approvals.
pub(super) fn parse_mcp_reply(id: &str, line: &[u8]) -> McpReply {
    match serde_json::from_slice::<Request>(line) {
        Ok(Request::McpCallResponse {
            id: resp_id,
            approved,
            user_message,
        }) if resp_id == id => match user_message {
            Some(text) => McpReply::Redirect(text),
            None if approved => McpReply::Approved,
            None => McpReply::Declined,
        },
        Ok(Request::McpCallResponse { id: resp_id, .. }) => {
            log::warn!(
                "mcp call: reply id {resp_id:?} does not match prompt id {id:?}; \
                 the reply is treated as a denial"
            );
            McpReply::Declined
        }
        _ => McpReply::Declined,
    }
}

/// The call's arguments as the JSON object MCP takes; `null` is `{}`.
pub(super) fn call_arguments(
    name: &str,
    arguments: &Value,
) -> Result<serde_json::Map<String, Value>, String> {
    match arguments {
        Value::Object(map) => Ok(map.clone()),
        Value::Null => Ok(serde_json::Map::new()),
        _ => Err(format!("MCP tool {name} takes a JSON object of arguments")),
    }
}

/// A ghost never prompts: it runs an MCP tool only when its agent's tool
/// policy names the mangled tool in an explicit allow list. A deny list that
/// merely omits it, the `mcp_call` budget bucket, and another tool's name
/// all refuse.
pub(super) fn ghost_gate(name: &str, tool_policy: Option<&ToolPolicy>) -> Result<(), String> {
    if tool_policy.is_some_and(|policy| policy.explicitly_allows(name)) {
        Ok(())
    } else {
        Err(format!(
            "a Ghost Shell may call MCP tool {name} only when its agent's tool policy allows it by name"
        ))
    }
}

/// Whether the entry's `auto_approve` lets `tool` (the server's own tool
/// name) run in a chat without a prompt.
pub(super) fn auto_approved(entry: &McpServerEntry, tool: &str) -> bool {
    entry.auto_approve.iter().any(|t| t == tool || t == "*")
}

/// The chat approval round trip: send the prompt, await the reply under
/// `USER_PROMPT_TIMEOUT`. EOF ends the turn, as every approval read does; a
/// timeout or an oversized reply declines.
async fn ask<C>(
    call: &PendingCall,
    client: &mut C,
    server: &str,
    tool: &str,
    arguments: &Value,
    info: Option<&crate::mcp::McpToolInfo>,
) -> anyhow::Result<McpReply>
where
    C: super::client::ToolClient,
{
    let pretty = serde_json::to_string_pretty(arguments).unwrap_or_else(|_| arguments.to_string());
    let masked = crate::ai::mask_sensitive(&pretty);
    client
        .send(Response::McpCallPrompt {
            id: call.id().to_string(),
            server: server.to_string(),
            tool: tool.to_string(),
            arguments: crate::util::truncate_chars(&masked, PROMPT_ARGUMENT_BYTES).to_string(),
            read_only_hint: info.and_then(|t| t.read_only_hint),
            destructive_hint: info.and_then(|t| t.destructive_hint),
        })
        .await?;
    let mut line = Vec::new();
    let read_result = tokio::time::timeout(USER_PROMPT_TIMEOUT, client.read_reply(&mut line)).await;
    match read_result {
        Ok(Ok(0)) => Err(anyhow::anyhow!("EOF")),
        Ok(Ok(_)) => Ok(parse_mcp_reply(call.id(), &line)),
        _ => Ok(McpReply::Declined),
    }
}

/// The future that ends the in-flight call when the run is cancelled. With
/// no signal it never resolves, leaving only the entry's timeout. The
/// signal is cloned because `cancelled` takes `&mut self` and the future
/// must own it across the await.
pub(super) fn cancel_future(
    cancel: Option<&crate::daemon::run::RunCancelSignal>,
) -> impl Future<Output = ()> + use<> {
    let mut cancel = cancel.cloned();
    async move {
        match cancel.as_mut() {
            Some(sig) => {
                sig.cancelled().await;
            }
            None => std::future::pending::<()>().await,
        }
    }
}

/// Run one `CallKind::Mcp` call. Every refusal is a plain result the model
/// reads; this arm sends no `ToolResult` frame (`Mcp` is a feedback tool).
pub(super) async fn dispatch<C>(
    call: &PendingCall,
    name: &str,
    arguments: &Value,
    client: &mut C,
    ctx: SessionCtx<'_>,
    is_ghost: bool,
    tool_policy: &Option<ToolPolicy>,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let started = Instant::now();
    let session = ctx.session_id;
    let event = |server: &str, tool: &str, outcome: &str| {
        crate::daemon::utils::log_event(
            "mcp_call",
            serde_json::json!({
                "session": session,
                "server": server,
                "tool": tool,
                "outcome": outcome,
                "elapsed_ms": started.elapsed().as_millis() as u64,
            }),
        );
    };

    let catalog = ctx.mcp.catalog();
    let Some((server, tool)) = catalog.resolve(name) else {
        event("", name, "unknown");
        return Ok(ToolCallOutcome::Result(format!(
            "unknown MCP tool {name}: load its group with load_tools, or check daemoneye mcp list"
        )));
    };
    let (server, tool) = (server.to_string(), tool.to_string());

    let args = match call_arguments(name, arguments) {
        Ok(args) => args,
        Err(msg) => {
            event(&server, &tool, "refused");
            return Ok(ToolCallOutcome::Result(msg));
        }
    };

    let config = crate::config::current();
    let (Some(entry), Some(conn)) = (config.mcp.servers.get(&server), ctx.mcp.connection(&server))
    else {
        event(&server, &tool, "not_connected");
        return Ok(ToolCallOutcome::Result(format!(
            "MCP server {server} is not connected — see daemoneye mcp list"
        )));
    };

    if is_ghost {
        if let Err(msg) = ghost_gate(name, tool_policy.as_ref()) {
            event(&server, &tool, "refused");
            return Ok(ToolCallOutcome::Result(msg));
        }
    } else if !auto_approved(entry, &tool) {
        let info = conn.tools().iter().find(|t| t.name == tool);
        match ask(call, client, &server, &tool, arguments, info).await? {
            McpReply::Approved => {}
            McpReply::Redirect(text) => {
                event(&server, &tool, "declined");
                return Ok(ToolCallOutcome::UserMessage(text));
            }
            McpReply::Declined => {
                event(&server, &tool, "declined");
                return Ok(ToolCallOutcome::Result(format!(
                    "the user declined MCP tool {name}"
                )));
            }
        }
    }

    let timeout = entry.timeout.get().max(Duration::from_secs(1));
    let outcome = super::client::with_keepalive_client(
        client,
        conn.call(&tool, args, timeout, cancel_future(ctx.cancel)),
    )
    .await?;
    event(&server, &tool, outcome.event_outcome());
    Ok(ToolCallOutcome::Result(
        outcome.to_text(name, timeout.as_secs()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mcp_call(name: &str) -> PendingCall {
        PendingCall {
            id: "mc-1".to_string(),
            thought_signature: None,
            kind: CallKind::Mcp {
                name: name.to_string(),
                arguments: serde_json::json!({"text": "hi"}),
            },
        }
    }

    #[tokio::test]
    async fn an_unknown_mcp_tool_is_named() {
        let (_guard, _home) = crate::test_home();
        let store = SessionStore::new();
        let (mut daemon_tx, mut client_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_rx = std::io::Cursor::new(Vec::new());
        let call = mcp_call("mcp__srv__echo");
        let outcome = {
            let mut client =
                super::super::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
            dispatch(
                &call,
                "mcp__srv__echo",
                &serde_json::json!({"text": "hi"}),
                &mut client,
                SessionCtx {
                    session_id: Some("chat-1"),
                    sessions: &store,
                    shells: crate::shell::registry(),
                    bus: crate::bus::global(),
                    sandboxes: &super::super::ghost_sandbox::SandboxState::default(),
                    mcp: &crate::mcp::McpSupervisor::new(),
                    cancel: None,
                    runs: &crate::daemon::run::RunRegistry::default(),
                    human: true,
                },
                false,
                &None,
            )
            .await
            .expect("an unknown tool is a result, not an error")
        };
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a result");
        };
        assert!(
            text.starts_with("unknown MCP tool mcp__srv__echo"),
            "{text}"
        );
        drop(daemon_tx);
        let mut raw = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut client_rx, &mut raw)
            .await
            .expect("read the client half");
        assert!(raw.is_empty(), "no prompt and no frame for an unknown tool");
    }

    #[test]
    fn non_object_arguments_are_refused() {
        assert!(call_arguments("mcp__srv__echo", &serde_json::json!({"a": 1})).is_ok());
        assert_eq!(
            call_arguments("mcp__srv__echo", &Value::Null).expect("null is {}"),
            serde_json::Map::new()
        );
        for bad in [
            serde_json::json!([1, 2]),
            serde_json::json!("text"),
            serde_json::json!(3),
        ] {
            let err = call_arguments("mcp__srv__echo", &bad).expect_err("not an object");
            assert_eq!(
                err,
                "MCP tool mcp__srv__echo takes a JSON object of arguments"
            );
        }
    }

    #[test]
    fn a_ghost_without_an_allowing_policy_is_refused() {
        assert!(ghost_gate("mcp__srv__echo", None).is_err(), "no policy");
        let deny_only = ToolPolicy {
            allow: None,
            deny: Some(vec!["read_shell".to_string()]),
        };
        assert!(
            deny_only.permits("mcp__srv__echo"),
            "permits would let it through"
        );
        let err = ghost_gate("mcp__srv__echo", Some(&deny_only)).expect_err("not allowed by name");
        assert!(err.contains("mcp__srv__echo"), "{err}");
    }

    #[test]
    fn a_ghost_policy_must_name_the_tool_exactly() {
        for allow in [vec!["mcp_call"], vec!["mcp__srv__other"], vec!["mcp:srv"]] {
            let policy = ToolPolicy {
                allow: Some(allow.iter().map(|s| s.to_string()).collect()),
                deny: None,
            };
            assert!(
                ghost_gate("mcp__srv__echo", Some(&policy)).is_err(),
                "{allow:?} must not allow mcp__srv__echo"
            );
        }
        let exact = ToolPolicy {
            allow: Some(vec!["mcp__srv__echo".to_string()]),
            deny: None,
        };
        assert!(ghost_gate("mcp__srv__echo", Some(&exact)).is_ok());
    }

    #[test]
    fn a_declined_prompt_and_a_typed_message() {
        let reply = |approved: bool, id: &str, msg: Option<&str>| {
            serde_json::to_vec(&Request::McpCallResponse {
                id: id.to_string(),
                approved,
                user_message: msg.map(str::to_string),
            })
            .expect("serialize")
        };
        assert_eq!(
            parse_mcp_reply("mc-1", &reply(true, "mc-1", None)),
            McpReply::Approved
        );
        assert_eq!(
            parse_mcp_reply("mc-1", &reply(false, "mc-1", None)),
            McpReply::Declined
        );
        assert_eq!(
            parse_mcp_reply("mc-1", &reply(false, "mc-1", Some("try fetch"))),
            McpReply::Redirect("try fetch".to_string())
        );
        assert_eq!(
            parse_mcp_reply("mc-1", &reply(true, "mc-other", None)),
            McpReply::Declined,
            "an approval for another prompt is a denial"
        );
        let wrong_kind = serde_json::to_vec(&Request::GhostSpawnResponse {
            id: "mc-1".to_string(),
            approved: true,
        })
        .expect("serialize");
        assert_eq!(parse_mcp_reply("mc-1", &wrong_kind), McpReply::Declined);
        assert_eq!(parse_mcp_reply("mc-1", b"not json"), McpReply::Declined);
    }

    #[test]
    fn auto_approve_names_the_servers_own_tool_or_star() {
        let mut entry = McpServerEntry::default();
        assert!(!auto_approved(&entry, "echo"));
        entry.auto_approve = vec!["echo".to_string()];
        assert!(auto_approved(&entry, "echo"));
        assert!(!auto_approved(&entry, "fail"));
        assert!(
            !auto_approved(&entry, "mcp__srv__echo"),
            "auto_approve names the server's own tool, not the mangled name"
        );
        entry.auto_approve = vec!["*".to_string()];
        assert!(auto_approved(&entry, "fail"));
    }

    #[tokio::test]
    async fn cancel_future_follows_the_run_signal() {
        let (handle, sig) = crate::daemon::run::RunCancelSignal::new();
        tokio::time::pause();

        let with_signal = cancel_future(Some(&sig));
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), with_signal)
                .await
                .is_err(),
            "still pending before the run is cancelled"
        );
        tokio::time::advance(std::time::Duration::from_millis(1)).await;
        handle.cancel(crate::daemon::run::CancelReason::UserStop);
        let resolved =
            tokio::time::timeout(std::time::Duration::from_secs(1), cancel_future(Some(&sig)))
                .await;
        assert!(
            resolved.is_ok(),
            "the future resolves once the run is cancelled"
        );

        let no_signal = cancel_future(None);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), no_signal)
                .await
                .is_err(),
            "no signal means only the entry timeout ends the call"
        );

        let (dropped_handle, dropped_sig) = crate::daemon::run::RunCancelSignal::new();
        drop(dropped_handle);
        let orphan = cancel_future(Some(&dropped_sig));
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), orphan)
                .await
                .is_err(),
            "a dropped handle without a cancel never flips the signal"
        );
    }
}
