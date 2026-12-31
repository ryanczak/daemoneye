//! A person's stop, as a step at work sees it.

use std::sync::Arc;

use tokio::sync::watch;

/// What a command that a stop ended says.
pub const STOPPED: &str = "a person stopped the run";

/// Set once, for all that wait on it. A copy is the same signal.
#[derive(Clone, Default)]
pub struct StopSignal(Arc<watch::Sender<bool>>);

impl StopSignal {
    pub fn set(&self) {
        self.0.send_replace(true);
    }

    pub fn is_set(&self) -> bool {
        *self.0.borrow()
    }

    /// Ends when it is set.
    pub async fn wait(&self) {
        // The sender lives as long as `self`, so this is no error.
        let _ = self.0.subscribe().wait_for(|set| *set).await;
    }
}
