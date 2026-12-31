//! Configuration: `~/.daemoneye/etc/config.toml` parsing, FHS path helpers,
//! and first-run asset seeding. Split across submodules in phase-09; the
//! public surface is re-exported here.

pub mod approvals;
pub mod chat;
pub mod diagnostic;
pub mod edit;
pub mod explain;
mod factory;
mod factory_repo;
mod factory_rexymcp;
pub mod fit_apply;
pub mod fit_drafts;
pub mod fit_grants;
pub mod glyphs;
mod handle;
mod key_changes;
pub mod kits;
mod lifecycle;
mod load;
pub mod mcp;
mod models;
pub mod models_effort;
pub mod path_audit;
pub mod prompt_seed;
pub mod reference;
pub mod roles;
mod runtime_tree;
mod sandbox;
mod sandbox_chat;
pub mod sandbox_env;
mod sandbox_factory;
pub mod sandbox_limits;
pub mod sandbox_mount;
pub mod sandbox_ports;
pub mod sandbox_shell_lines;
pub mod sandbox_template;
pub mod schema;
pub mod secret;
mod secret_mask;
pub mod secret_store;
mod seeds;
mod shells;
pub mod show;
mod skills;
mod types;
pub mod units;
pub mod unknown_key;

pub use approvals::*;
pub use chat::*;
pub use diagnostic::{Diagnostic, KeyPath, Segment, Severity};
pub use edit::masked_text;
pub use factory::{
    FactoryConfig, FactoryExecutor, FactoryRoles, FactorySandboxes, WORKS_ON_HOST,
    code_is_written_on_host, factory_diagnostics,
};
pub use factory_repo::{
    RepoConfig, RepoPreset, detect_preset, load_factory_repo, resolve_factory_repo,
};
pub use factory_rexymcp::{
    RexymcpImport, generate_factory_toml, generate_rexymcp_toml, import_rexymcp_toml,
};
pub use handle::*;
pub use kits::*;
pub use lifecycle::*;
pub use load::*;
pub use mcp::*;
pub use models::*;
pub use prompt_seed::{SeedState, seed_state};
pub use reference::config_reference;
pub use roles::{
    BASE_PROMPT, BUILTIN_ROLES, DeletePlan, MAX_ROLE_BYTES, RoleRow, atomic_write, builtin_role_of,
    check_role_content, check_role_name, delete_plan, role_file, role_names, role_rows, role_text,
    system_prompt, system_prompt_for_text,
};
pub use runtime_tree::*;
pub use sandbox::*;
pub use sandbox_chat::*;
pub use sandbox_factory::*;
pub use sandbox_mount::*;
pub use schema::config_schema;
pub use secret::Secret;
pub use seeds::*;
pub use shells::*;
pub use skills::*;
pub use types::*;
pub use units::{ByteSize, ConfigDuration};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
