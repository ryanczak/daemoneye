//! The one approval gate's daemon helper (M51 04a): decide, audit, prompt,
//! record the grant and return the outcome. Nothing calls it yet — the
//! client panel is phase 04b, and the tools move in phases 05a–05e.

use super::gate::{AllowSource, Decision, GateRequest, decide};
use crate::config::approvals::ApprovalsConfig;
use crate::daemon::approval::safe::NotSafe;
use crate::daemon::executor::client::ToolClient;
use crate::daemon::session::{SessionStore, with_sessions};
use crate::events::log_event;
use crate::ipc::{APPROVAL_TIMEOUT, ApprovalAnswer, ApprovalPromptFrame, Response};

/// One call the gate is asked about.
pub struct GateCall {
    /// The tool call id the prompt echoes back.
    pub id: String,
    /// The tool asking, as the panel and audit name it.
    pub tool: String,
    /// The chat session the call belongs to; audit field only.
    pub session_id: Option<String>,
    /// The request the policy engine decides.
    pub request: GateRequest,
    /// The panel's one-line title.
    pub title: String,
    /// Where the call applies: `user@host:sN`, a host, or a path.
    pub where_label: Option<String>,
    /// Body lines: the command, a summary.
    pub lines: Vec<String>,
    /// A diff, when the call edits.
    pub diff: Option<String>,
    /// The one-line subject the audit records: the command or path.
    pub subject: String,
    /// Whether a person can answer now. The caller decides it: `false` for
    /// an auto-turn nobody is watching and for `daemoneye ask`.
    pub human: bool,
}

/// What the gate decided for one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateOutcome {
    /// Run. The source names who allowed it.
    Approved(ApprovedBy),
    /// Refuse: the tool result text.
    Refused(String),
    /// The user typed a corrective message instead of answering.
    Redirect(String),
}

/// Who allowed the call. `is_human()` is true only for [`ApprovedBy::User`]:
/// only a person's answer keeps a gated call outside the tool-call budget
/// (see [`super::budget`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovedBy {
    /// The `[approvals]` config set the gate to `allow`.
    Config,
    /// A session grant covered the call.
    Session,
    /// The gate's mode is `safe` and the command classified safe.
    Safe,
    /// YOLO is in effect.
    Yolo,
    /// A human answered the prompt.
    User,
}

impl ApprovedBy {
    pub fn is_human(self) -> bool {
        self == ApprovedBy::User
    }
}

impl From<AllowSource> for ApprovedBy {
    fn from(source: AllowSource) -> Self {
        match source {
            AllowSource::Config => ApprovedBy::Config,
            AllowSource::Session => ApprovedBy::Session,
            AllowSource::Safe => ApprovedBy::Safe,
            AllowSource::Yolo => ApprovedBy::Yolo,
        }
    }
}

/// The audit event's fields, built pure so the masking and the first-line
/// cut are tested without the event log. `decision` is `allow`, `deny` or
/// `refused`; `source` is `config`, `session`, `safe`, `yolo`, `no_human` or
/// `budget`.
pub fn audit_fields(
    call: &GateCall,
    decision: &str,
    source: &str,
) -> serde_json::Map<String, serde_json::Value> {
    let first_line = call.subject.lines().next().unwrap_or_default();
    let cut: String = first_line.chars().take(200).collect();
    let mut fields = serde_json::Map::new();
    fields.insert(
        "gate".to_string(),
        serde_json::Value::String(call.request.gate.key().to_string()),
    );
    fields.insert(
        "tool".to_string(),
        serde_json::Value::String(call.tool.clone()),
    );
    fields.insert(
        "session".to_string(),
        serde_json::Value::String(call.session_id.clone().unwrap_or_else(|| "-".into())),
    );
    fields.insert(
        "decision".to_string(),
        serde_json::Value::String(decision.to_string()),
    );
    fields.insert(
        "source".to_string(),
        serde_json::Value::String(source.to_string()),
    );
    fields.insert(
        "subject".to_string(),
        serde_json::Value::String(crate::ai::filter::mask_sensitive(&cut)),
    );
    fields
}

/// The refusal text when no human can answer an `ask`: it names the gate and
/// says how to allow it. A floor gate is always asked, so it gets no allow
/// hint.
fn no_human_text(call: &GateCall, floor: bool) -> String {
    let key = call.request.gate.key();
    if floor {
        return format!(
            "Error: {tool} is refused because the {key} gate is always asked and \
             nobody is there to answer.",
            tool = call.tool,
        );
    }
    // A one-shot `daemoneye ask` has no session, and a chat's `/approvals`
    // cannot reach it — name only the config setting there.
    let chat_hint = call
        .session_id
        .as_ref()
        .map(|_| format!(" Allow it with `/approvals {key} on` in a chat, or set "));
    match chat_hint {
        Some(hint) => format!(
            "Error: {tool} is refused because the {key} gate asks and nobody is \
             there to answer.{hint}[approvals] {key} = \"allow\" in the config.",
            tool = call.tool,
        ),
        None => format!(
            "Error: {tool} is refused because the {key} gate asks and nobody is \
             there to answer. Set [approvals] {key} = \"allow\" in the config.",
            tool = call.tool,
        ),
    }
}

/// The refusal text when the tool-call budget is spent and nobody can
/// answer: an auto-approval is withheld past a cap.
fn budget_spent_text(call: &GateCall) -> String {
    format!(
        "Error: {tool} is refused: the tool-call budget for this turn or session is \
         spent ([limits]), and only a person can approve more calls.",
        tool = call.tool,
    )
}

/// The refusal text for a config `deny`.
fn deny_text(call: &GateCall) -> String {
    let key = call.request.gate.key();
    format!(
        "Error: {tool} is refused because [approvals] {key} = \"deny\".",
        tool = call.tool,
    )
}

/// The `[A]` label the prompt offers: "this session" for a whole-gate
/// request, else the scope. `None` when the gate offers no grant — not
/// `grantable()`, a floor ask other than the sandbox escape (whose prompt
/// offers a session grant), or a floor ask of a gate that is not
/// grantable at all.
fn session_offer(call: &GateCall, floor: bool) -> Option<String> {
    let gate = call.request.gate;
    if floor && !gate.session_grantable_floor() {
        return None;
    }
    if !gate.grantable() {
        return None;
    }
    Some(
        call.request
            .scope
            .clone()
            .unwrap_or_else(|| "this session".to_string()),
    )
}

/// Run one call through the gate: decide, audit every decision that does
/// not open a prompt, and when a human can answer and the decision is ask,
/// send one `ApprovalPrompt` and read one `ApprovalResponse`.
pub async fn run_gate<C: ToolClient>(
    cfg: &ApprovalsConfig,
    sessions: &SessionStore,
    call: &GateCall,
    client: &mut C,
) -> anyhow::Result<GateOutcome> {
    let grants = with_sessions(sessions, |store| {
        store
            .get(call.session_id.as_deref().unwrap_or_default())
            .map(|e| e.approvals.clone())
            .unwrap_or_default()
    });

    match decide(cfg, &grants, &call.request) {
        Decision::Allow(source) => {
            // A spent tool-call budget withholds every auto-approval: only
            // a person's answer runs the call (phase 06b).
            if super::budget::budget_spent() {
                if !call.human {
                    log_event(
                        "approval",
                        serde_json::Value::Object(audit_fields(call, "refused", "budget")),
                    );
                    return Ok(GateOutcome::Refused(budget_spent_text(call)));
                }
                return prompt_and_read(cfg, sessions, call, client, false, None).await;
            }
            super::budget::note_auto_approved();
            log_event(
                "approval",
                serde_json::Value::Object(audit_fields(call, "allow", allow_source(source))),
            );
            send_approved(call, source, client).await;
            Ok(GateOutcome::Approved(source.into()))
        }
        Decision::Deny => {
            log_event(
                "approval",
                serde_json::Value::Object(audit_fields(call, "deny", "config")),
            );
            Ok(GateOutcome::Refused(deny_text(call)))
        }
        Decision::Ask { floor, not_safe } => {
            if !call.human {
                log_event(
                    "approval",
                    serde_json::Value::Object(audit_fields(call, "refused", "no_human")),
                );
                return Ok(GateOutcome::Refused(no_human_text(call, floor)));
            }
            prompt_and_read(cfg, sessions, call, client, floor, not_safe).await
        }
    }
}

fn allow_source(source: AllowSource) -> &'static str {
    match source {
        AllowSource::Config => "config",
        AllowSource::Session => "session",
        AllowSource::Safe => "safe",
        AllowSource::Yolo => "yolo",
    }
}

/// Tell the client who approved the call without anyone being asked. A
/// failed send is logged at debug and the call still runs: the frame is
/// display-only.
async fn send_approved<C: ToolClient>(call: &GateCall, source: AllowSource, client: &mut C) {
    let frame = Response::ToolApproved {
        id: call.id.clone(),
        source: allow_source(source).to_string(),
        where_label: call.where_label.clone(),
        lines: call.lines.clone(),
    };
    if let Err(e) = client.send(frame).await {
        log::debug!("ToolApproved frame not sent: {e}");
    }
}

/// Build the frame from the call and the decision, send it, and read one
/// reply. The session grant on a `Session` answer is recorded under the
/// store's lock, which is never held across the `.await`s.
async fn prompt_and_read<C: ToolClient>(
    _cfg: &ApprovalsConfig,
    sessions: &SessionStore,
    call: &GateCall,
    client: &mut C,
    floor: bool,
    not_safe: Option<NotSafe>,
) -> anyhow::Result<GateOutcome> {
    let offer = session_offer(call, floor);
    let frame = ApprovalPromptFrame {
        id: call.id.clone(),
        gate: call.request.gate.key().to_string(),
        tool: call.tool.clone(),
        title: call.title.clone(),
        where_label: call.where_label.clone(),
        lines: call.lines.clone(),
        diff: call.diff.clone(),
        floor,
        not_safe: not_safe.map(|r| r.to_string()),
        session_offer: offer.clone(),
    };
    client.send(Response::ApprovalPrompt(frame)).await?;

    let mut line = Vec::new();
    let read = tokio::time::timeout(APPROVAL_TIMEOUT, client.read_reply(&mut line)).await;
    if matches!(read, Ok(Ok(0))) {
        return Err(anyhow::anyhow!(
            "client closed while the approval prompt was open"
        ));
    }
    let answer = match read {
        Ok(Ok(_)) => match serde_json::from_slice::<crate::ipc::Request>(&line) {
            Ok(crate::ipc::Request::ApprovalResponse { id, answer }) if id == call.id => {
                Some(answer)
            }
            _ => None,
        },
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Ok(GateOutcome::Refused(format!(
                "approval reply line too large ({e}); the call was not executed"
            )));
        }
        _ => None,
    };

    match answer {
        Some(ApprovalAnswer::Once) => Ok(GateOutcome::Approved(ApprovedBy::User)),
        None => Ok(GateOutcome::Refused(format!(
            "Error: {} was not approved: the reply never arrived or answered another prompt.",
            call.tool
        ))),
        Some(ApprovalAnswer::Deny) => Ok(GateOutcome::Refused(format!(
            "Error: {} was denied by the user.",
            call.tool
        ))),
        Some(ApprovalAnswer::Redirect { text }) => Ok(GateOutcome::Redirect(text)),
        Some(ApprovalAnswer::Session) => {
            // A `Session` answer when no offer was made counts as `Once`,
            // with no grant.
            // The grant takes the request's scope (`None` = the whole
            // gate); the offer label is only what the panel showed.
            if offer.is_some() {
                let session_id = call.session_id.clone().unwrap_or_default();
                let gate = call.request.gate;
                let scope = call.request.scope.clone();
                with_sessions(sessions, |store| {
                    if let Some(entry) = store.get_mut(&session_id) {
                        let _ = entry.approvals.grant(gate, scope);
                    }
                });
            }
            Ok(GateOutcome::Approved(ApprovedBy::User))
        }
    }
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;
