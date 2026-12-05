//! The Streamable HTTP transport: the entry's `url`, its static `headers`,
//! and the bearer token from `bearer_token_env` — read at connect. Every
//! header value is set sensitive and never appears in an error.

use crate::config::HttpServer;
use anyhow::{Context, Result, anyhow};
use reqwest::header::{HeaderName, HeaderValue};
use rmcp::transport::streamable_http_client::{
    StreamableHttpClientTransport, StreamableHttpClientTransportConfig,
};
use std::collections::HashMap;

/// Headers the client itself owns; a configured name colliding with one is
/// refused (`authorization` belongs to `bearer_token_env`).
const RESERVED: [&str; 4] = ["accept", "mcp-session-id", "last-event-id", "authorization"];

/// The configured static headers, parsed and marked sensitive.
pub(crate) fn headers(server: &HttpServer) -> Result<HashMap<HeaderName, HeaderValue>> {
    let mut map = HashMap::with_capacity(server.headers.len());
    for (name, value) in &server.headers {
        let lower = name.to_ascii_lowercase();
        if RESERVED.contains(&lower.as_str()) {
            return Err(anyhow!(
                "header {name} is reserved and cannot be set in headers"
            ));
        }
        let name = HeaderName::from_bytes(name.as_bytes())
            .with_context(|| format!("header name {name:?} is not a valid header name"))?;
        let mut value = HeaderValue::from_str(value)
            .with_context(|| format!("header {name}: the value is not a valid header value"))?;
        value.set_sensitive(true);
        map.insert(name, value);
    }
    Ok(map)
}

/// The bearer token for `bearer_token_env`, read at connect. The variable's
/// value is never named.
pub(crate) fn bearer_token(server: &HttpServer) -> Result<Option<String>> {
    let Some(var) = &server.bearer_token_env else {
        return Ok(None);
    };
    match std::env::var(var) {
        Ok(token) if !token.is_empty() => Ok(Some(token)),
        Ok(_) => Err(anyhow!(
            "the environment variable {var} is set but empty — set it to the bearer token"
        )),
        Err(_) => Err(anyhow!(
            "the environment variable {var} is not set — set it to the bearer token"
        )),
    }
}

/// The rmcp transport for `server`: the url, the static headers and the
/// bearer token.
pub(crate) fn transport(
    server: &HttpServer,
) -> Result<StreamableHttpClientTransport<reqwest::Client>> {
    let url = server.url.as_str();
    anyhow::ensure!(!url.is_empty(), "an http server needs a url");
    let mut config = StreamableHttpClientTransportConfig::with_uri(url.to_string());
    if let Some(token) = bearer_token(server)? {
        config = config.auth_header(token);
    }
    let headers = headers(server)?;
    if !headers.is_empty() {
        config = config.custom_headers(headers);
    }
    Ok(StreamableHttpClientTransport::with_client(
        reqwest::Client::new(),
        config,
    ))
}
