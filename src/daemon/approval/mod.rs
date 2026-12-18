//! M51's one approval gate.
//!
//! Everything DaemonEye asks the user about is decided here. The gate's
//! inputs arrive one piece at a time: this phase ships the read-only
//! command classifier ([`safe`]), the `[approvals]` config table landed in
//! phase 02, and the policy engine ([`gate`]) in phase 03; later phases
//! add the prompt frame and route the tools through it.

pub mod gate;
pub mod safe;
mod safe_words;
