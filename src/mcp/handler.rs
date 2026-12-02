//! The `rmcp::ClientHandler` DaemonEye answers server requests with: it
//! declares the roots capability and answers `roots/list` from config.
#![allow(
    deprecated,
    reason = "rmcp 3.12 marks roots deprecated (SEP-2577), but servers such as rexyMCP still check them"
)]

use rmcp::ClientHandler;
use rmcp::ErrorData;
use rmcp::model::{
    ClientCapabilities, ClientConfig, Implementation, InitializeRequestParams, ListRootsResult,
    Root, RootsCapabilities,
};
use rmcp::service::{RequestContext, RoleClient};
use std::path::PathBuf;

/// The client side of one connection: its `roots` come from the entry.
#[derive(Debug, Clone)]
pub(crate) struct DaemonEyeClient {
    roots: Vec<PathBuf>,
}

impl DaemonEyeClient {
    pub(crate) fn new(roots: Vec<PathBuf>) -> Self {
        Self { roots }
    }
}

impl ClientHandler for DaemonEyeClient {
    fn get_info(&self) -> ClientConfig {
        let mut caps = ClientCapabilities::default();
        caps.roots = Some(RootsCapabilities::default());
        InitializeRequestParams::new(
            caps,
            Implementation::new("daemoneye", env!("CARGO_PKG_VERSION")),
        )
    }

    async fn list_roots(
        &self,
        _context: RequestContext<RoleClient>,
    ) -> Result<ListRootsResult, ErrorData> {
        let roots = self
            .roots
            .iter()
            .filter_map(|p| reqwest::Url::from_file_path(p).ok())
            .map(|uri| Root::new(uri.to_string()))
            .collect();
        Ok(ListRootsResult::new(roots))
    }
}
