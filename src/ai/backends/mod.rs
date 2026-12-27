pub mod anthropic;
pub mod gemini;
pub mod openai;

use anyhow::Result;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::ai::tools::{
    dispatch_tool_event, invalid_args_event, invalid_args_log_line, malformed_args_event,
};
use crate::ai::types::{AiEvent, TokenBreakdown};

/// How a drain error that arrives before the first token should be retried.
/// Each class has its own budget: a transport error never falls through into
/// the stall budget, and a fatal error is never retried (C12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DrainErrorClass {
    /// A `reqwest` transport/body failure: up to 3 retries with backoff.
    Transport,
    /// A stall (the synthetic first-token timeout) or a transient provider
    /// condition: up to 2 retries without backoff.
    Stall,
    /// Retrying cannot fix it: a provider error frame, an unrecoverable
    /// malformed call, the SSE buffer overflow, any other handler error.
    Fatal,
}

/// Marker an `SseFrameHandler` wraps its error in when the error must be
/// classed as a stall rather than fatal — a transient provider error frame
/// (`retry_class::is_transient` returned true) that a retry can fix.
#[derive(Debug)]
pub(crate) struct TransientProviderError(pub(crate) anyhow::Error);

impl std::fmt::Display for TransientProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for TransientProviderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.0.as_ref())
    }
}

/// Classify a drain error by its type or marker — never by message text.
/// The SSE buffer overflow and any other handler error carry no marker, so
/// they land in the fatal default.
pub(crate) fn classify_drain_error(e: &anyhow::Error) -> DrainErrorClass {
    if e.downcast_ref::<reqwest::Error>().is_some() {
        DrainErrorClass::Transport
    } else if e.downcast_ref::<TransientProviderError>().is_some()
        || e.downcast_ref::<crate::ai::StallError>().is_some()
    {
        DrainErrorClass::Stall
    } else {
        DrainErrorClass::Fatal
    }
}

/// Provider-specific SSE JSON frame handler driven by [`drive_sse_stream`].
pub(crate) trait SseFrameHandler {
    /// Human-readable provider name for malformed-frame warning logs.
    fn provider_name(&self) -> &'static str;

    /// Process one parsed JSON `data:` payload from the SSE stream.
    /// Sets `*first_token_seen = true` when the frame carries real output.
    fn on_frame(
        &mut self,
        v: &Value,
        tx: &UnboundedSender<AiEvent>,
        first_token_seen: &mut bool,
        usage: &mut TokenBreakdown,
    ) -> Result<()>;

    /// Called once when the stream closes cleanly, before `AiEvent::Done(usage)`
    /// is sent. Used by providers that accumulate tool-call fragments across
    /// frames (Anthropic, OpenAI) to flush any buffered tool calls.
    fn on_stream_end(&mut self, _tx: &UnboundedSender<AiEvent>) {}
}

/// Dispatch a parsed tool-call `args` JSON [`Value`], emitting either the
/// typed tool event, an `InvalidToolArgs` event for schema mismatches, or a
/// `Notice` when the model called an unknown tool name.
///
/// Returns `true` when a valid tool call event was dispatched (`dispatch_tool_event`
/// returned `Some`), which callers like Gemini use to mark `first_token_seen`.
pub(crate) fn emit_tool_call_value(
    tx: &UnboundedSender<AiEvent>,
    tool_id: &str,
    tool_name: &str,
    args: &Value,
    thought_sig: Option<String>,
) -> bool {
    if let Some(ev) = dispatch_tool_event(tool_id, tool_name, args, thought_sig.clone()) {
        let _ = tx.send(ev);
        true
    } else if let Some(ev) = invalid_args_event(tool_id, tool_name, args, thought_sig) {
        log::warn!("{}", invalid_args_log_line(tool_name, args));
        let _ = tx.send(ev);
        false
    } else {
        log::warn!("model called unknown tool '{tool_name}' — call dropped");
        let _ = tx.send(AiEvent::Notice(format!(
            "the model called unknown tool '{tool_name}' — the call was dropped"
        )));
        false
    }
}

/// Parse a raw JSON string of tool arguments (defaulting empty/whitespace to
/// `"{}"`) and dispatch the tool call via [`emit_tool_call_value`], or surface
/// malformed JSON as an `InvalidToolArgs` event (for known tools) / `Notice`
/// (for unknown tools).
pub(crate) fn emit_tool_call_raw_json(
    tx: &UnboundedSender<AiEvent>,
    tool_id: &str,
    tool_name: &str,
    raw_args: &str,
    thought_sig: Option<String>,
) {
    let args_str = if raw_args.trim().is_empty() {
        "{}"
    } else {
        raw_args
    };
    match serde_json::from_str::<Value>(args_str) {
        Ok(args) => {
            emit_tool_call_value(tx, tool_id, tool_name, &args, thought_sig);
        }
        Err(e) => {
            log::warn!("model emitted malformed JSON arguments for tool '{tool_name}': {e}");
            match malformed_args_event(tool_id, tool_name, raw_args, &e.to_string(), thought_sig) {
                Some(ev) => {
                    let _ = tx.send(ev);
                }
                None => {
                    log::warn!("model called unknown tool '{tool_name}' — malformed call dropped");
                    let _ = tx.send(AiEvent::Notice(format!(
                        "the model called unknown tool '{tool_name}' — the call was dropped"
                    )));
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A local server that reads the whole request (headers plus the
    /// `Content-Length` body) before answering with `raw` and closing the
    /// socket; `hits` counts requests. Every call binds its own port, so each
    /// test has its own circuit breaker.
    pub(crate) async fn serve_raw(raw: String) -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let counter = counter.clone();
                let raw = raw.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let headers = String::from_utf8_lossy(&request).to_string();
                    let content_length = headers
                        .split("\r\n")
                        .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                        .and_then(|l| {
                            l.split_once(':')
                                .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    let split = request
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                        .map(|p| p + 4)
                        .unwrap_or(request.len());
                    let mut body = request[split..].to_vec();
                    while body.len() < content_length {
                        match sock.read(&mut chunk).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => body.extend_from_slice(&chunk[..n]),
                        }
                    }
                    counter.fetch_add(1, Ordering::SeqCst);
                    let _ = sock.write_all(raw.as_bytes()).await;
                    let _ = sock.flush().await;
                });
            }
        });
        (format!("http://{addr}"), hits)
    }

    /// An SSE `200` response wrapping `frames` (each already a `data:` payload
    /// string), with an exact `Content-Length` and `Connection: close`.
    pub(crate) fn sse_response(frames: &[&str]) -> String {
        let mut body = String::new();
        for frame in frames {
            body.push_str("data: ");
            body.push_str(frame);
            body.push_str("\n\n");
        }
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }
}

/// Drain one HTTP SSE response byte stream through `handler`, enforcing the
/// two-phase (first-token / stream-idle) timeout budgets and reassembling lines
/// with [`crate::ai::SseBuffer`].
async fn drain_sse_response<H: SseFrameHandler>(
    response: reqwest::Response,
    handler: &mut H,
    tx: &UnboundedSender<AiEvent>,
    first_token_seen: &mut bool,
    usage: &mut TokenBreakdown,
    malformed_frames: &mut u32,
) -> Result<()> {
    let mut stream = response.bytes_stream();
    let mut sse = crate::ai::SseBuffer::new();
    let timeouts = crate::ai::stream_timeouts();

    loop {
        let timeout = crate::ai::select_timeout(*first_token_seen, timeouts);
        match crate::ai::stream_next_with_timeout(&mut stream, timeout, *first_token_seen).await {
            Some(Ok(bytes)) => {
                sse.push(&bytes)?;
                while let Some(data) = sse.next_data() {
                    if data == "[DONE]" {
                        return Ok(());
                    }
                    match serde_json::from_str::<Value>(&data) {
                        Ok(v) => handler.on_frame(&v, tx, first_token_seen, usage)?,
                        Err(_e) => {
                            *malformed_frames += 1;
                            if *malformed_frames == 1 {
                                log::warn!(
                                    "malformed SSE frame from {}: {}",
                                    handler.provider_name(),
                                    crate::util::truncate_chars(&data, 120)
                                );
                            }
                        }
                    }
                }
            }
            Some(Err(e)) => return Err(e),
            None => return Ok(()),
        }
    }
}

/// Execute an SSE streaming AI request with pre-first-token transport and
/// stall retries, circuit-breaker accounting, malformed-frame notices, and
/// final `AiEvent::Done(usage)` delivery.
pub(crate) async fn drive_sse_stream<F, M, H>(
    build_request: F,
    mut make_handler: M,
    tx: UnboundedSender<AiEvent>,
) -> Result<()>
where
    F: Fn() -> reqwest::RequestBuilder,
    M: FnMut() -> H,
    H: SseFrameHandler,
{
    const MAX_FIRST_TOKEN_RETRIES: u32 = 2;
    const MAX_STREAM_RETRIES: u32 = 3;
    let mut first_token_seen = false;
    let mut stall_retries: u32 = 0;
    let mut transport_retries: u32 = 0;

    // One breaker outcome per call: the permit is acquired once and held
    // across every internal retry, so its resolution — not the header
    // exchange — is what the breaker records. Retries run under this same
    // permit and never re-enter `send_with_retry`, which would be refused
    // by the probe's own breaker in half-open (bug-03-1 §4).
    let (mut response, mut permit) = crate::ai::send_with_retry(&build_request).await?;

    loop {
        let mut handler = make_handler();
        let mut usage = TokenBreakdown::default();
        let mut malformed_frames: u32 = 0;

        let drain = drain_sse_response(
            response,
            &mut handler,
            &tx,
            &mut first_token_seen,
            &mut usage,
            &mut malformed_frames,
        )
        .await;

        match drain {
            Ok(()) => {
                permit.record_success();
                if malformed_frames > 0 {
                    let _ = tx.send(AiEvent::Notice(format!(
                        "provider sent {malformed_frames} malformed stream frame(s) — the response may be incomplete"
                    )));
                }
                handler.on_stream_end(&tx);
                let _ = tx.send(AiEvent::Done(usage));
                return Ok(());
            }
            Err(e) => {
                if !first_token_seen {
                    match classify_drain_error(&e) {
                        DrainErrorClass::Transport if transport_retries < MAX_STREAM_RETRIES => {
                            transport_retries += 1;
                            log::warn!(
                                "AI stream transport error before first token (attempt {transport_retries}/{MAX_STREAM_RETRIES}): {e}"
                            );
                            tokio::time::sleep(crate::ai::stream_retry_backoff(transport_retries))
                                .await;
                            response = crate::ai::send_under_permit(&build_request, &mut permit)
                                .await
                                .inspect_err(|_| {
                                    permit.record_failure();
                                })?;
                            continue;
                        }
                        DrainErrorClass::Stall if stall_retries < MAX_FIRST_TOKEN_RETRIES => {
                            stall_retries += 1;
                            log::warn!(
                                "AI stream failed before first token (attempt {stall_retries}/{MAX_FIRST_TOKEN_RETRIES}): {e}"
                            );
                            response = crate::ai::send_under_permit(&build_request, &mut permit)
                                .await
                                .inspect_err(|_| {
                                    permit.record_failure();
                                })?;
                            continue;
                        }
                        _ => {}
                    }
                }
                permit.record_failure();
                return Err(e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::SseBuffer;
    use std::time::Duration;

    /// The classifier must separate the three classes the retry branch
    /// budgets apart (C12): a scrubbed `reqwest` error is transport; the
    /// synthetic first-token stall error from `stream_next_with_timeout` is
    /// stall; a handler-raised provider error frame and the SSE buffer
    /// overflow are fatal.
    #[tokio::test(start_paused = true)]
    async fn stream_errors_are_classified_apart() {
        let transport = {
            // A genuine reqwest body error of the kind a dropped socket
            // produces, built the way the drain loop's timeout helper scrubs
            // it: wrap a failing body stream and collect the surfaced error.
            use futures_util::StreamExt;
            let body = reqwest::Body::wrap_stream(futures_util::stream::once(async {
                Err::<Vec<u8>, std::io::Error>(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "connection reset",
                ))
            }));
            let result: reqwest::Result<()> = async {
                let resp = reqwest::Client::new()
                    .post("http://127.0.0.1:1/")
                    .body(body)
                    .send()
                    .await?;
                let mut bs = std::pin::pin!(resp.bytes_stream());
                while let Some(chunk) = bs.next().await {
                    chunk?;
                }
                Ok(())
            }
            .await;
            crate::ai::test_scrub_transport_error(result.unwrap_err())
        };
        assert_eq!(classify_drain_error(&transport), DrainErrorClass::Transport);

        let stall = {
            // The exact synthetic error `stream_next_with_timeout` raises
            // before the first token: a pending stream and a short budget,
            // with the elapsed wall time collapsed by a paused clock.
            let mut stream = futures_util::stream::pending::<reqwest::Result<Vec<u8>>>();
            crate::ai::stream_next_with_timeout(&mut stream, Duration::from_millis(100), false)
                .await
                .expect("stall must produce a result, not None")
                .expect_err("stall must produce an Err")
        };
        assert_eq!(classify_drain_error(&stall), DrainErrorClass::Stall);

        let provider_frame = anyhow::anyhow!("AI stream returned an error: quota exceeded");
        assert_eq!(
            classify_drain_error(&provider_frame),
            DrainErrorClass::Fatal
        );

        let transient = anyhow::Error::new(TransientProviderError(anyhow::anyhow!("overloaded")));
        assert_eq!(classify_drain_error(&transient), DrainErrorClass::Stall);

        let overflow = SseBuffer::new()
            .push(&vec![b'x'; (1 << 20) + 1])
            .expect_err("buffer over 1 MiB must error");
        assert_eq!(classify_drain_error(&overflow), DrainErrorClass::Fatal);
    }
}
