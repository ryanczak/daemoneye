//! The skills module: concerns and their test files.

pub mod activate;
pub mod activation;
pub mod audit;
pub mod author;
pub mod catalog;
pub mod index;
pub mod install;
pub mod listing;
pub mod load;
pub mod lock;
pub mod parse;
pub mod readiness;
pub mod readout;
pub mod store;
pub mod validate;

#[cfg(test)]
#[path = "activate_tests.rs"]
mod activate_tests;

#[cfg(test)]
#[path = "activation_tests.rs"]
mod activation_tests;

#[cfg(test)]
#[path = "audit_tests.rs"]
mod audit_tests;

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod catalog_tests;

pub use load::parse_skill;
pub use lock::{LockEntry, LockError, LockFile, LockSource, LockSourceKind, LockStatus, Origin};
pub use parse::Strictness;
pub use readout::Skill;

#[cfg(test)]
#[path = "lock_tests.rs"]
mod lock_tests;

#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;
