//! M51's one approval gate.
//!
//! Everything DaemonEye asks the user about is decided here. The gate's
//! inputs arrive one piece at a time: this phase ships the read-only
//! command classifier ([`safe`]), later phases add the `[approvals]`
//! config table, the policy engine and the prompt frame.

pub mod safe;
mod safe_words;
