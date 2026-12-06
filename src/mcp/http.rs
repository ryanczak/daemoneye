//! The Streamable HTTP transport: the entry's `url`, its static `headers`,
//! and the bearer token from `bearer_token` — read at connect. Every header
//! value and token is a `Secret`, set sensitive and never appears in an
//! error.

use crate::config::HttpServer;
use anyhow::{Context, Result, anyhow};
use reqwest::header::{HeaderName, HeaderValue};
use rmcp::transport::streamable_http_client::{
    StreamableHttpClientTransport, StreamableHttpClientTransportConfig,
};
use std::collections::HashMap;

/// Headers the client itself owns; a configured name colliding with one is
/// refused (`authorization` belongs to `bearer_token`).
const RESERVED: [&str; 4] = ["accept", "mcp-session-id", "last-event-id", "authorization"];

/// The configured static headers, parsed and marked sensitive.
pub(crate) fn headers(server: &HttpServer) -> Result<HashMap<HeaderName, HeaderValue>> {
    let mut map = HashMap::with_capacity(server.headers.len());
    for (name, secret) in &server.headers {
        let lower = name.to_ascii_lowercase();
        if RESERVED.contains(&lower.as_str()) {
            return Err(anyhow!(
                "header {name} is reserved and cannot be set in headers"
            ));
        }
        let name = HeaderName::from_bytes(name.as_bytes())
            .with_context(|| format!("header name {name:?} is not a valid header name"))?;
        let value = secret.expose();
        if value.is_empty() {
            return Err(match secret.env_name() {
                Some(var) => {
                    anyhow!("header {name}: the environment variable {var} is not set or empty")
                }
                None => anyhow!("header {name}: the value is empty"),
            });
        }
        let mut value = HeaderValue::from_str(&value)
            .with_context(|| format!("header {name}: the value is not a valid header value"))?;
        value.set_sensitive(true);
        map.insert(name, value);
    }
    Ok(map)
}

/// The bearer token for `bearer_token`, read at connect. The variable's
/// value is never named.
pub(crate) fn bearer_token(server: &HttpServer) -> Result<Option<String>> {
    let Some(secret) = &server.bearer_token else {
        return Ok(None);
    };
    let token = secret.expose();
    if token.is_empty() {
        return Err(match secret.env_name() {
            Some(var) => anyhow!(
                "the environment variable {var} is not set or empty — set it to the bearer token"
            ),
            None => anyhow!("the bearer token is empty — set it in the config or its source"),
        });
    }
    Ok(Some(token))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_secret_transport_exposes_values() {
        let server: HttpServer = toml::from_str(
            "url = \"https://x\"\n\
             headers = { X_Api = \"hdr-value-abc\" }\n\
             bearer_token = \"tok-value-abc\"\n",
        )
        .expect("the entry parses");
        let hs = headers(&server).expect("headers");
        let got = hs
            .iter()
            .next()
            .map(|(n, v)| (n.as_str(), v.to_str().expect("ascii")));
        assert_eq!(
            got,
            Some(("x_api", "hdr-value-abc")),
            "headers() sets a literal header's value"
        );
        assert_eq!(
            bearer_token(&server).expect("token"),
            Some("tok-value-abc".to_string()),
            "bearer_token() returns a literal token"
        );

        let var = format!("DE_MCP_SECRET_TEST_{}", std::process::id());
        let env_server: HttpServer = toml::from_str(&format!(
            "url = \"https://x\"\nbearer_token = {{ env = \"{var}\" }}\n"
        ))
        .expect("the entry parses");
        let err = bearer_token(&env_server).expect_err("an unset variable is an error");
        let text = format!("{err:#}");
        assert!(text.contains(&var), "the error names the variable: {text}");
        assert!(
            !text.contains("tok-value"),
            "the error never names a value: {text}"
        );
    }
}
