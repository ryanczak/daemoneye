//! M51's one approval gate.
//!
//! Everything DaemonEye asks the user about is decided here. The gate's
//! inputs arrive one piece at a time: this phase ships the read-only
//! command classifier ([`safe`]), the `[approvals]` config table landed in
//! phase 02, the policy engine ([`gate`]) in phase 03 and the prompt frame
//! plus its helper ([`ask`]) in phase 04a; later phases draw the client
//! panel and route the tools through it.

pub mod ask;
pub mod budget;
pub mod command;
pub mod gate;
pub mod safe;
mod safe_words;
pub mod view;
