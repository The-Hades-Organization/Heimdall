//! Versions that the other phone left here while its app was closed.

use std::sync::Arc;

use heimdall_types::Arrival;
use heimdall_view::arrivals::{Failure, used};

use crate::session::{ANSWER, Session, UNKNOWN, Work, caught, within};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arrivals {
    pub list: Vec<Arrival>,
    /// One answer at a time.
    pub is_busy: bool,
    /// The version whose last answer did not work, and why.
    pub failure: Option<Failure>,
}

impl<W: Work> Session<W> {
    /// Best effort: whatever is not shown now waits for the next time.
    pub(crate) fn load_arrivals(self: &Arc<Self>) {
        let session = self.clone();
        self.runtime.spawn(async move {
            if let Ok(list) = within(ANSWER, session.work.arrivals()).await {
                session.change(|state| state.screens.arrivals.list = list);
            }
        });
    }

    pub fn answer_arrival(self: &Arc<Self>, arrival: Arrival, is_wanted: bool) {
        let is_answering = self.change(|state| state.screens.arrivals.is_busy);
        // Using it changes a save.
        if is_answering || (is_wanted && self.is_blocked_by_copy()) {
            return;
        }
        let begins = self.change(|state| {
            let arrivals = &mut state.screens.arrivals;
            let begins = !arrivals.is_busy;
            if begins {
                arrivals.is_busy = true;
                arrivals.failure = None;
            }
            begins
        });
        if !begins {
            return;
        }
        let session = self.clone();
        self.runtime.spawn(async move {
            let answered = if is_wanted {
                // No limit: giving up would not stop it.
                let using = session.work.use_arrival(arrival.clone());
                let copied = caught(UNKNOWN, using).await;
                copied.and_then(|copied| copied.failure.map_or(Ok(()), Err))
            } else {
                let save_id = arrival.comparison.save_id.clone();
                let dropped = session
                    .work
                    .drop_arrival(save_id, arrival.fingerprint.clone());
                within(ANSWER, dropped).await
            };
            let has_worked = answered.is_ok();
            session.change(|state| {
                let arrivals = &mut state.screens.arrivals;
                arrivals.is_busy = false;
                arrivals.failure = answered.err().map(|reason| Failure::new(&arrival, reason));
            });
            if has_worked && is_wanted {
                session.notify(used(&arrival));
            }
            if is_wanted {
                // Even a failed attempt may have created a backup.
                session.reload(false);
            } else {
                session.load_arrivals();
            }
        });
    }
}
