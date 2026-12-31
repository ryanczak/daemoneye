//! Unified AI tool definitions, schema rendering, typed args, and dispatch.
//! Split across submodules in phase-07; the public surface is re-exported here.

mod args;
mod defs;
mod dispatch;
mod dynamic;
pub(crate) mod schema;

pub(crate) use args::lenient_flag;
pub use defs::{APPROVAL_GATED_TOOLS, TOOLS};
pub use dispatch::{
    dispatch_tool_event, invalid_args_event, invalid_args_log_line, malformed_args_event,
};
pub use dynamic::{
    DynamicTool, Provider, RESULT_TOOL_NAMES, STEP_TOOL_NAMES, ToolSelection, clean_schema,
    dynamic_catalog_lines,
};
pub use schema::{
    Category, ParamDef, ParamTy, ToolDef, category_of, deferred_catalog_text,
    get_gemini_tool_definition, get_openai_tool_definition, get_tool_definition, render_gemini,
    select_tools, tools_in_group,
};
