//! Closing a game that is open on this phone, only after the person says so.

use std::sync::Arc;

use heimdall_types::{Action, Game};
use heimdall_view::closing::{Closing, closed};
use heimdall_view::outlook::WAIT_FOR_COPY;

use crate::session::{ANSWER, Session, Work, within};

impl<W: Work> Session<W> {
    /// Asks first.
    pub fn ask_close_game(&self, game: Game) {
        if !self.is_blocked_by_copy() {
            self.change(|state| state.screens.closing = Some((game, Closing::Asking)));
        }
    }

    pub fn cancel_close_game(&self) {
        self.change(|state| state.screens.closing = None);
    }

    /// The person answered the dialog. After a failure, the way out is in the settings
    /// of Android.
    pub fn go_on_closing(self: &Arc<Self>) {
        enum Next {
            Nothing,
            Wait,
            Close(Game),
            Open(Game),
        }
        let is_moving = self.change(|state| state.is_moving_saves());
        let next = self.change(|state| match &mut state.screens.closing {
            // It began after the question.
            Some((_, Closing::Asking)) if is_moving => Next::Wait,
            Some((game, stage @ Closing::Asking)) => {
                *stage = Closing::Running;
                Next::Close(*game)
            }
            Some((game, Closing::Failed(_))) => {
                let game = *game;
                state.screens.closing = None;
                Next::Open(game)
            }
            Some((_, Closing::Running)) | None => Next::Nothing,
        });
        match next {
            Next::Nothing => {}
            Next::Wait => self.notify(WAIT_FOR_COPY),
            Next::Close(game) => self.close_game(game),
            Next::Open(game) => self.perform(Action::OpenGameInfo(game)),
        }
    }

    /// What the person was doing is not repeated: they may want to look first.
    fn close_game(self: &Arc<Self>, game: Game) {
        let session = self.clone();
        self.runtime.spawn(async move {
            let result = within(ANSWER, session.work.close_game(game)).await;
            let running = Some((game, Closing::Running));
            match result {
                Ok(()) => {
                    session.change(|state| {
                        state
                            .screens
                            .closing
                            .take_if(|now| Some(&*now) == running.as_ref());
                    });
                    session.notify(closed(game));
                }
                Err(reason) => {
                    let is_open = session.change(|state| {
                        let is_open = state.screens.closing == running;
                        if is_open {
                            let failed = Closing::Failed(reason.clone());
                            state.screens.closing = Some((game, failed));
                        }
                        is_open
                    });
                    if !is_open {
                        session.notify(reason);
                    }
                }
            }
            // The game may have saved on its way out.
            session.reload(false);
        });
    }
}
