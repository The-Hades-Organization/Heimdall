//! The backups of this phone, and the dialog that puts one back. It lives here and not in
//! the screen, which may go away in the middle of a restore.

use std::sync::Arc;
use std::time::Duration;

use heimdall_types::{Backup, Backups, RestoreFailure};
use heimdall_view::outlook::WAIT_FOR_COPY;
use heimdall_view::restore::{Errand, Request, Stage};
use tokio::time::timeout;

use super::outside::Cover;
use super::{ANSWER, Note, Session, Work, within};

/// Longer than the limits of the engine, whose own message says more.
const RESTORE: Duration = Duration::from_secs(600);
pub(crate) const UNKNOWN: &str = "O Heimdall ficou sem resposta e não sabe se terminou. Confira o save na \
     lista antes de abrir o jogo.";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    /// `None` until the first read that works.
    pub backups: Option<Arc<Vec<Backup>>>,
    /// How many old ones Android would delete with the app.
    pub left_behind: u32,
    /// Why some old ones are not in the list.
    pub not_moved: Option<String>,
    pub failure: Option<String>,
    /// The person asked for a reload and they have not arrived yet.
    pub is_busy: bool,
    /// What it asks is fixed when it opens, so a reload cannot change it midway.
    pub dialog: Option<(Request, Stage)>,
}

impl Shelf {
    pub fn list(&self) -> &[Backup] {
        self.backups.as_deref().map_or(&[], Vec::as_slice)
    }

    pub fn count_of(&self, save_id: &str) -> usize {
        let of_save = |backup: &&Backup| backup.save.id == save_id;
        self.list().iter().filter(of_save).count()
    }

    /// Nothing may close the dialog, nor compete with it for the saves.
    pub fn is_running(&self) -> bool {
        let stage = self.dialog.as_ref().map(|(_, stage)| stage);
        stage.is_some_and(Stage::is_running)
    }

    /// Returns whether it opened: one dialog at a time.
    pub fn ask(&mut self, request: Request) -> bool {
        let is_free = self.dialog.is_none();
        if is_free {
            self.dialog = Some((request, Stage::Asking));
        }
        is_free
    }

    pub fn dismiss(&mut self) {
        if !self.is_running() {
            self.dialog = None;
        }
    }

    /// What to do now that the person said yes. Never twice, and never again after a
    /// failure that may have changed the save.
    pub fn confirm(&mut self) -> Option<Request> {
        let (request, stage) = self.dialog.as_mut()?;
        if stage.is_running() || !stage.can_run() {
            return None;
        }
        *stage = Stage::Running;
        Some(request.clone())
    }

    fn receive(&mut self, answer: Result<Backups, String>) {
        match answer {
            Ok(Backups {
                backups,
                left_behind,
                not_moved,
            }) => {
                self.backups = Some(Arc::new(backups));
                self.left_behind = left_behind;
                self.not_moved = not_moved;
                self.failure = None;
            }
            Err(reason) => self.failure = Some(reason),
        }
    }
}

impl<W: Work> Session<W> {
    /// Part of the read with this number, and only shown while it is the last.
    pub(super) async fn read_backups(self: Arc<Self>, request: u32, by_user: bool) {
        let backups = within(ANSWER, self.work.backups()).await;
        let is_news = self.change(|state| {
            if state.request != request {
                return false;
            }
            state.shelf.is_busy = false;
            state.shelf.receive(backups);
            by_user && state.shelf.failure.is_none() && state.outside.cover == Cover::Backups
        });
        if is_news {
            self.tell(Note::Spoken("Backups atualizados"));
        }
    }

    /// Opens the dialog, which has to be answered. A copy uses the same saves.
    pub fn ask_restore(&self, request: Request) {
        if !self.is_blocked_by_copy() {
            self.change(|state| state.shelf.ask(request));
        }
    }

    pub fn dismiss_restore(&self) {
        self.change(|state| state.shelf.dismiss());
    }

    /// The restore found the game open. Closing it is a question of its own, which takes
    /// the place of this one.
    pub fn close_game_of_restore(&self) {
        let game = self.change(|state| {
            let (_, stage) = state.shelf.dialog.as_ref()?;
            let game = stage.open_game()?;
            state.shelf.dismiss();
            Some(game)
        });
        if let Some(game) = game {
            self.ask_close_game(game);
        }
    }

    /// The tap on what offers to undo is already the answer.
    pub fn undo_restore(self: &Arc<Self>, request: Request) {
        if !self.is_blocked_by_copy() && self.change(|state| state.shelf.ask(request)) {
            self.confirm_restore();
        }
    }

    /// The person said yes.
    pub fn confirm_restore(self: &Arc<Self>) {
        let begun = self.change(|state| {
            if state.shelf.is_running() {
                return Ok(None);
            }
            if state.is_moving_saves() {
                return Err(());
            }
            let Some(request) = state.shelf.confirm() else {
                return Ok(None);
            };
            let save_id = request.save_id(state.shelf.list()).map(ToOwned::to_owned);
            if let (Some(record), Some(id)) = (&mut state.outside.record, save_id) {
                record.touch(&id);
            }
            Ok(Some(request))
        });
        let request = match begun {
            Ok(Some(request)) => request,
            Ok(None) => return,
            Err(()) => return self.notify(WAIT_FOR_COPY),
        };
        self.keep_now();
        let session = self.clone();
        // Of its own, so that neither a panic nor the end of the wait stops it halfway.
        let working = self.runtime.spawn({
            let (session, errand) = (self.clone(), request.errand.clone());
            async move {
                match errand {
                    Errand::Restore(id) => session.work.restore(id).await.map(|r| r.replaced),
                    Errand::Accept(id) => session.work.accept(id).await.map(|()| None),
                }
            }
        });
        self.runtime.spawn(async move {
            let result = match timeout(RESTORE, working).await {
                Ok(Ok(result)) => result,
                Ok(Err(_)) | Err(_) => Err(RestoreFailure::Unsure(UNKNOWN.into())),
            };
            session.end_restore(request, result);
        });
    }

    fn end_restore(
        self: &Arc<Self>,
        request: Request,
        result: Result<Option<String>, RestoreFailure>,
    ) {
        let replaced = self.change(|state| match result {
            Ok(replaced) => {
                state.shelf.dialog = None;
                Some(replaced)
            }
            Err(failure) => {
                state.shelf.dialog = Some((request.clone(), Stage::Failed(failure)));
                None
            }
        });
        if let Some(replaced) = replaced {
            self.tell(Note::Done {
                text: request.done(),
                undo: request.undo(replaced),
            });
        }
        // Even a failed attempt may have created a backup.
        self.reload(false);
    }
}
