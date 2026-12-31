use super::PendingCall;
use super::wire::TokenBreakdown;

/// What a person reads when a reply was cut off.
pub const TRUNCATED_NOTICE: &str =
    "response truncated: the model hit its max_tokens limit — the answer may be incomplete";

#[derive(Debug)]
pub enum AiEvent {
    Token(String),
    /// `run_terminal_command`: carried separately because chat and ghost
    /// loops route `wait` and `interactive` into `CallKind::Foreground`,
    /// `CallKind::Background`, or `CallKind::InvalidArgs`.
    ToolCall {
        id: String,
        cmd: String,
        wait: Option<bool>,
        interactive: bool,
        thought_signature: Option<String>,
        shell: Option<String>,
        host: Option<String>,
        timeout_secs: Option<u64>,
    },
    /// Every other parsed tool call (including `CallKind::InvalidArgs` for
    /// a call to a known tool whose arguments failed schema validation).
    Tool(PendingCall),
    Done(TokenBreakdown),
    /// The reply was cut off at the model's output limit (`max_tokens`). Not
    /// terminal: the calls that arrived whole and `Done` still follow. The
    /// chat shows [`TRUNCATED_NOTICE`].
    Truncated,
    Error(String),
    /// Non-terminal advisory the user should see (truncation, refusal,
    /// dropped/unknown tool call, malformed provider frames). Forwarded to the
    /// chat client as a SystemMsg; log-and-ignore in non-interactive consumers.
    Notice(String),
}
