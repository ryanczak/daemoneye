//! One transient/permanent rule for provider errors, shared by the
//! HTTP-status path (`send_with_retry_inner`) and the in-stream error-frame
//! path (`drive_sse_stream`'s handlers).

use serde_json::Value;

/// Codes that a retry can never fix — quota, billing and spend limits. A 429
/// carrying one of these is still permanent.
const PERMANENT_CODES: &[&str] = &[
    "insufficient_quota",
    "credit_balance_exhausted",
    "organization_spend_limit_exceeded",
    "project_spend_limit_exceeded",
    "organization_usage_limit_exceeded",
    "billing_error",
    "quota_exceeded",
    "payment_required",
    "enforced_spend_limit_reached",
];

/// Codes the providers' own guides name as transient.
const TRANSIENT_CODES: &[&str] = &[
    // Anthropic
    "overloaded_error",
    "api_error",
    "timeout_error",
    "rate_limit_error",
    // OpenAI
    "server_error",
    "rate_limit_exceeded",
    "rate_limit_reached",
    "slow_down",
    "server_is_overloaded",
    "service_unavailable_error",
    // Gemini, newer shape
    "service_unavailable",
    "too_many_requests",
    "deadline_exceeded",
    // Gemini, classic shape
    "UNAVAILABLE",
    "INTERNAL",
    "DEADLINE_EXCEEDED",
    "RESOURCE_EXHAUSTED",
];

/// The code fields of a provider error object: `error.type`, `error.code`
/// (when it is a string), `error.status` and `error.details.error_code`.
/// `error.message` is never read.
fn code_fields(error: &Value) -> Vec<&str> {
    let mut fields = Vec::new();
    if let Some(t) = error.get("type").and_then(Value::as_str) {
        fields.push(t);
    }
    if let Some(c) = error.get("code")
        && let Some(s) = c.as_str()
    {
        fields.push(s);
    }
    if let Some(s) = error.get("status").and_then(Value::as_str) {
        fields.push(s);
    }
    if let Some(c) = error
        .get("details")
        .and_then(|d| d.get("error_code"))
        .and_then(Value::as_str)
    {
        fields.push(c);
    }
    fields
}

/// Whether a non-success provider response should be retried.
///
/// - `status`: the HTTP status, when the error arrived as a response status
///   (absent for an in-stream error frame).
/// - `error`: the body's or frame's `error` object, when it could be parsed.
/// - `should_retry`: the parsed `x-should-retry` header, which decides by
///   itself when present.
pub(crate) fn is_transient(
    status: Option<u16>,
    error: Option<&Value>,
    should_retry: Option<bool>,
) -> bool {
    if let Some(b) = should_retry {
        return b;
    }
    if let Some(error) = error {
        let codes = code_fields(error);
        if codes.iter().any(|c| PERMANENT_CODES.iter().any(|p| p == c)) {
            return false;
        }
        if codes.iter().any(|c| TRANSIENT_CODES.iter().any(|t| t == c)) {
            return true;
        }
    }
    match status.or_else(|| {
        error
            .and_then(|e| e.get("code"))
            .and_then(Value::as_i64)
            .and_then(|c| u16::try_from(c).ok())
    }) {
        Some(s) => s == 408 || s == 429 || s == 529 || matches!(s, 500..=599),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn transient_statuses_are_retried() {
        for status in [408u16, 429, 500, 503, 529] {
            assert!(is_transient(Some(status), None, None), "{status}");
        }
        for status in [400u16, 401, 403, 404, 409] {
            assert!(!is_transient(Some(status), None, None), "{status}");
        }
    }

    #[test]
    fn quota_and_billing_codes_are_never_retried() {
        let cases = [
            json!({"type": "insufficient_quota", "code": "insufficient_quota"}),
            json!({"code": "organization_spend_limit_exceeded"}),
            json!({"code": "quota_exceeded"}),
            json!({"type": "billing_error"}),
            json!({"type": "rate_limit_error", "details": {"error_code": "enforced_spend_limit_reached"}}),
        ];
        for case in &cases {
            assert!(
                !is_transient(Some(429), Some(case), None),
                "a permanent code must not be retried even on a 429: {case}"
            );
        }
    }

    #[test]
    fn provider_transient_codes_are_retried() {
        let cases = [
            json!({"type": "overloaded_error"}),
            json!({"type": "api_error"}),
            json!({"type": "timeout_error"}),
            json!({"type": "rate_limit_error"}),
            json!({"type": "server_error"}),
            json!({"code": "rate_limit_exceeded"}),
            json!({"code": 503, "status": "UNAVAILABLE"}),
            json!({"code": "service_unavailable"}),
        ];
        for case in &cases {
            assert!(
                is_transient(None, Some(case), None),
                "a transient provider code must be retried: {case}"
            );
        }
        assert!(!is_transient(
            None,
            Some(&json!({"message": "quota exceeded"})),
            None
        ));
        assert!(!is_transient(
            None,
            Some(&json!({"type": "invalid_request_error"})),
            None
        ));
    }

    #[test]
    fn should_retry_header_decides() {
        assert!(!is_transient(Some(503), None, Some(false)));
        assert!(is_transient(Some(409), None, Some(true)));
        assert!(is_transient(
            Some(429),
            Some(&json!({"type": "billing_error"})),
            Some(true)
        ));
    }

    #[test]
    fn message_text_is_never_read() {
        assert!(!is_transient(
            None,
            Some(
                &json!({"type": "invalid_request_error", "message": "overloaded server_error rate_limit_exceeded"})
            ),
            None
        ));
        assert!(is_transient(
            None,
            Some(&json!({"type": "overloaded_error", "message": "insufficient_quota"})),
            None
        ));
    }
}
