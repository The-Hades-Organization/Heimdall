//! What the main screen shows.

use heimdall_types::{Save, Snapshot, Status};
use heimdall_view::backups;
use heimdall_view::outlook::{Outlook, any_version};
use heimdall_view::panel::{self, Failure, Panel};
use heimdall_view::problem::Problem;

use crate::Shelf;

use crate::screens::Screens;

/// All that is known of this phone and of the other one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub status: Option<Status>,
    pub snapshot: Option<Snapshot>,
    pub failure: Option<Failure>,
    /// `None` when no phone is paired, or it is not known yet.
    pub outlook: Option<Outlook>,
    /// It is certain that no phone is paired.
    pub is_unpaired: bool,
    /// Why it is not known whether there is a paired phone.
    pub peer_failure: Option<String>,
    /// The person waits for the saves to be read again.
    pub is_busy: bool,
    pub shelf: Shelf,
    pub screens: Screens,
}

impl Reading {
    /// The saves of this phone could be read the last time.
    pub fn is_readable(&self) -> bool {
        self.failure.is_none() && self.status.as_ref().is_none_or(Status::is_ready)
    }

    /// What keeps the list of backups from being true.
    pub fn backups_problem(&self) -> Option<Problem> {
        backups::problem(
            self.status.as_ref(),
            self.failure.as_ref(),
            self.shelf.failure.as_deref(),
        )
    }

    pub fn panel(&self) -> Panel {
        let base = panel::panel(
            self.status.as_ref(),
            self.snapshot.as_ref(),
            self.failure.as_ref(),
        );
        match &self.outlook {
            Some(outlook) => outlook.panel(
                base,
                self.is_readable(),
                self.snapshot.as_ref().is_some_and(panel::all_folders_read),
            ),
            None if self.is_unpaired => base.offering_to_pair(),
            None => base.without_peer(self.peer_failure.as_deref()),
        }
    }

    /// The version on this phone, or the only one there is.
    pub fn save(&self, id: &str) -> Option<Save> {
        let own = self
            .snapshot
            .iter()
            .flat_map(|snapshot| &snapshot.games)
            .flat_map(|game| &game.saves)
            .find(|save| save.id == id);
        own.or_else(|| any_version(self.outlook.as_ref()?.comparison(id)?))
            .cloned()
    }
}
