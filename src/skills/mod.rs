//! The M47 skills module: one `SKILL.md` file's text becomes a [`Skill`]
//! plus a list of diagnostics. Pure — nothing here reads the filesystem.

pub mod parse;
pub mod readiness;
pub mod validate;

pub use parse::Strictness;
