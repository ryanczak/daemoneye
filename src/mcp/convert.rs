//! `rmcp` model types into DaemonEye's own: a listed tool, a call result.

use super::{McpBlock, McpCallResult, McpToolInfo};
use rmcp::model::{CallToolResult, ContentBlock, ResourceContents, Tool};
use serde_json::Value;

pub(crate) fn tool_info(tool: &Tool) -> McpToolInfo {
    let hints = tool.annotations.as_ref();
    McpToolInfo {
        name: tool.name.to_string(),
        description: tool.description.as_deref().unwrap_or_default().to_string(),
        input_schema: Value::Object((*tool.input_schema).clone()),
        read_only_hint: hints.and_then(|a| a.read_only_hint),
        destructive_hint: hints.and_then(|a| a.destructive_hint),
    }
}

pub(crate) fn call_result(result: CallToolResult) -> McpCallResult {
    McpCallResult {
        is_error: result.is_error.unwrap_or(false),
        structured: result.structured_content,
        blocks: result.content.into_iter().map(block).collect(),
    }
}

fn block(block: ContentBlock) -> McpBlock {
    let other = |kind: &str, note: String| McpBlock::Other {
        kind: kind.to_string(),
        note,
    };
    match block {
        ContentBlock::Text(t) => McpBlock::Text(t.text),
        ContentBlock::Image(i) => other(
            "image",
            format!("{}, {} base64 bytes", i.mime_type, i.data.len()),
        ),
        ContentBlock::Audio(a) => other(
            "audio",
            format!("{}, {} base64 bytes", a.mime_type, a.data.len()),
        ),
        ContentBlock::Resource(r) => other("resource", resource_uri(&r.resource)),
        ContentBlock::ResourceLink(link) => other("resource_link", link.uri),
        _ => other(
            "unknown",
            "a content block this client does not know".to_string(),
        ),
    }
}

fn resource_uri(contents: &ResourceContents) -> String {
    match contents {
        ResourceContents::TextResourceContents { uri, .. } => uri.clone(),
        ResourceContents::BlobResourceContents { uri, .. } => uri.clone(),
        #[allow(unreachable_patterns)]
        _ => "a resource of an unknown shape".to_string(),
    }
}
