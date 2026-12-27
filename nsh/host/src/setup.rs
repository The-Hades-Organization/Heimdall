//! The steps that let Heimdall reach the saves of this phone.

use std::sync::Arc;
use std::time::Duration;

use heimdall_types::{Action, SETUP_STEPS, Status};
use heimdall_view::panel::{self, AccessGap, Step};
use heimdall_view::setup::{self as view, CodePairing};

use crate::screens::Screens;
use crate::session::{BROKE, Session, Work, caught};

/// If the request only opened a dialog, the app never hides and no event signals the
/// return.
const RETURN_WAIT: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    /// It is the only way forward, with nothing under it.
    pub is_root: bool,
    /// It is over the list, to get the access back.
    pub is_open: bool,
    /// The person says that Wireless debugging is on, because Android does not tell.
    pub has_confirmed_wifi: bool,
    /// The step that was done and no longer is.
    pub undone: Option<usize>,
    pub code: CodePairing,
    /// A request opened another app or dialog and the person has not come back yet.
    pub is_away: bool,
}

impl Setup {
    pub fn is_shown(&self) -> bool {
        self.is_root || self.is_open
    }

    pub fn steps(&self, status: Option<&Status>) -> [bool; SETUP_STEPS] {
        status.map_or([false; SETUP_STEPS], |status| {
            panel::steps(status, self.has_confirmed_wifi)
        })
    }

    pub fn step(&self, n: usize, status: Option<&Status>) -> Step {
        let unknown = Status::default();
        panel::step(n, status.unwrap_or(&unknown), self.undone == Some(n))
    }

    pub fn gap(&self, status: Option<&Status>) -> Option<AccessGap> {
        view::gap(status)
    }

    pub fn current(&self, status: Option<&Status>) -> Option<usize> {
        view::current_step(self.gap(status), &self.code, self.steps(status))
    }
}

impl Screens {
    /// Whatever came back, the person did, and the check that follows a pairing ended.
    pub(crate) fn status_answered(&mut self) {
        self.setup.is_away = false;
        if self.setup.code == CodePairing::Checking {
            self.setup.code = CodePairing::Idle;
        }
    }

    pub(crate) fn receive_status(&mut self, before: Option<&Status>, now: &Status) {
        let setup = &mut self.setup;
        if panel::needs_setup(now) {
            setup.is_root = true;
            self.closing = None;
            self.unpairing = None;
        }
        let after = setup.steps(Some(now));
        let undone = before.and_then(|_| panel::undone(setup.steps(before), after));
        if undone.is_some() {
            setup.undone = undone;
        } else if setup.undone.is_some_and(|n| after[n]) {
            setup.undone = None;
        }
        if now.is_ready() {
            // The steps opened over the list no longer make sense.
            setup.is_open = false;
        }
    }
}

impl<W: Work> Session<W> {
    pub fn open_setup(&self) {
        self.change(|state| state.screens.setup.is_open = true);
    }

    pub fn close_setup(&self) {
        self.change(|state| state.screens.setup.is_open = false);
    }

    /// The person is done with the setup, or leaves it for later.
    pub fn show_saves(&self) {
        self.change(|state| {
            state.screens.setup.is_root = false;
            state.screens.setup.is_open = false;
        });
    }

    pub fn confirm_wifi(&self) {
        self.change(|state| state.screens.setup.has_confirmed_wifi = true);
    }

    /// Opens a screen of Android. Coming back reads everything again.
    pub fn perform(self: &Arc<Self>, action: Action) {
        self.change(|state| state.screens.setup.is_away = true);
        let session = self.clone();
        self.runtime.spawn(async move {
            if let Err(reason) = caught(BROKE, session.work.perform(action)).await {
                session.change(|state| state.screens.setup.is_away = false);
                session.notify(reason);
                return;
            }
            session.after(RETURN_WAIT, |session| {
                if session.change(|state| state.screens.setup.is_away && state.is_shown) {
                    session.reload(false);
                }
            });
        });
    }

    /// From the list, straight to the step that gives the access back.
    pub fn pair_this_phone(self: &Arc<Self>) {
        self.change(|state| {
            let setup = &mut state.screens.setup;
            setup.is_open = !setup.is_root;
        });
        self.pair_with_code();
    }

    /// Has to start before the person leaves for the settings: it is what looks for the
    /// window with the code and shows the notification that takes it.
    pub fn pair_with_code(self: &Arc<Self>) {
        let begins = self.change(|state| {
            let code = &mut state.screens.setup.code;
            let begins = !code.is_running();
            if begins {
                *code = CodePairing::Preparing;
            }
            begins
        });
        if !begins {
            return;
        }
        let set = |session: &Self, now| session.change(|state| state.screens.setup.code = now);
        let session = self.clone();
        self.runtime.spawn(async move {
            if let Err(reason) = caught(BROKE, session.work.prepare_pairing()).await {
                return set(&session, CodePairing::Failed(reason));
            }
            set(&session, CodePairing::Waiting);
            // No limit here: the code comes from the person, and the engine has one.
            let next = match caught(BROKE, session.work.pair()).await {
                Ok(true) => CodePairing::Checking,
                Ok(false) => return set(&session, CodePairing::Idle),
                Err(reason) => CodePairing::Failed(reason),
            };
            set(&session, next);
            session.reload(false);
        });
    }
}
