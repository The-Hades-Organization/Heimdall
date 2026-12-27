//! What went wrong, for a card that also offers the way out.

use crate::panel::{Failure, NO_STATUS, PanelAction};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub title: &'static str,
    pub reason: String,
    pub action: PanelAction,
}

impl Problem {
    /// Only when Android did not even answer the status check.
    pub fn status(failure: &Failure) -> Option<Self> {
        match failure {
            Failure::Status(reason) => Some(Self {
                title: NO_STATUS,
                reason: reason.clone(),
                action: PanelAction::Retry,
            }),
            Failure::Read(_) => None,
        }
    }
}
