//! Copies saves out of the games to be sent, and puts received ones in place.
//!
//! A parcel is a flat folder in the same format as a stored backup. The app
//! moves parcels between phones without opening them, so nothing in a received
//! one is trusted before being checked here.

use std::path::Path;

use heimdall_types::{Catalog, FolderState, Game, Parcel, RestoreFailure, Restored, Version};

use crate::backup::Refusal;
use crate::backup::processes::Processes;
use crate::{backup, saves};

/// Both are written by this process and by the app.
#[cfg(not(feature = "prototype"))]
pub const OUTBOX: &str = "/sdcard/Android/data/dev.hades.heimdall/files/outbox";
#[cfg(feature = "prototype")]
pub const OUTBOX: &str = "/sdcard/Android/data/dev.hades.heimdall.nsh/files/outbox";
#[cfg(not(feature = "prototype"))]
pub const INBOX: &str = "/sdcard/Android/data/dev.hades.heimdall/files/inbox";
#[cfg(feature = "prototype")]
pub const INBOX: &str = "/sdcard/Android/data/dev.hades.heimdall.nsh/files/inbox";
/// Where saves copied ahead of time wait for the app to take them. Apart from the outbox,
/// which each copy to be sent clears.
#[cfg(not(feature = "prototype"))]
pub const AHEAD: &str = "/sdcard/Android/data/dev.hades.heimdall/files/ahead";
#[cfg(feature = "prototype")]
pub const AHEAD: &str = "/sdcard/Android/data/dev.hades.heimdall.nsh/files/ahead";

/// Never fails as a whole: what could not be read says so inside.
pub fn catalog(root: &Path) -> Catalog {
    let mut catalog = Catalog::default();
    for game in saves::read(root).games {
        match game.folder {
            FolderState::Read => catalog.complete.push(game.game),
            FolderState::Failed => catalog.unread.push(game.game),
            FolderState::Missing => {}
        }
        let version = |save| {
            let fingerprint = backup::fingerprint::of_listed(root, &save);
            Version { save, fingerprint }
        };
        catalog.versions.extend(game.saves.into_iter().map(version));
        let untouched = game.untouched.into_iter().map(version);
        catalog.untouched.extend(untouched);
    }
    catalog
}

/// Games that are open, or that nobody can tell.
pub fn open_games() -> Vec<Game> {
    let processes = Processes::system();
    let is_open = |game: &Game| !matches!(processes.is_running(game.package()), Ok(false));
    Game::ALL.into_iter().filter(is_open).collect()
}

/// Copies one save to the outbox, clearing older parcels. Refused while the game
/// is open. The error is ready for the person to read.
///
/// The caller must call [`backup::settle`] first.
pub fn stage(root: &Path, outbox: &Path, save_id: &str) -> Result<Parcel, RestoreFailure> {
    let staged = backup::system(root, outbox).stage(save_id);
    staged.map_err(|refusal| explain(&refusal))
}

/// Whether the save in place is still the version `known`, copied before by [`stage`].
/// Refused in the same cases. The caller must call [`backup::settle`] first too.
pub fn is_still(root: &Path, save_id: &str, known: &str) -> Result<bool, RestoreFailure> {
    // Only the saves are looked at.
    let found = backup::system(root, Path::new("")).is_still(save_id, known);
    found.map_err(|refusal| explain(&refusal))
}

fn explain(refusal: &Refusal) -> RestoreFailure {
    let reason = refusal.message_for_stage();
    match refusal.open_game() {
        Some(game) => RestoreFailure::GameOpen { game, reason },
        None => RestoreFailure::Unchanged(reason),
    }
}

/// Whether the parcel `parcel_id` is a whole save, by the same checks that [`install`]
/// makes first. Needs no access to the games. The error is for the person.
pub fn check(inbox: &Path, save_id: &str, parcel_id: &str) -> Result<(), String> {
    identify(inbox, save_id, parcel_id).map(|_| ())
}

/// The same check. Gives the fingerprint that the save will have once in place.
pub fn identify(inbox: &Path, save_id: &str, parcel_id: &str) -> Result<String, String> {
    backup::check_parcel(inbox, save_id, parcel_id).map_err(|refusal| refusal.message_for_install())
}

/// Puts the parcel `parcel_id` in place, after backing up the current version.
/// Refused if it carries any save other than `save_id`.
/// The parcel is deleted either way, unless another operation is under way.
///
/// `expected` is the fingerprint the person saw on this phone, `None` for no
/// save: anything else there now is an error, and nothing changes.
pub fn install(
    root: &Path,
    store: &Path,
    inbox: &Path,
    save_id: &str,
    parcel_id: &str,
    expected: Option<&str>,
) -> Result<Restored, RestoreFailure> {
    backup::system(root, store)
        .install(inbox, save_id, parcel_id, expected)
        .map_err(|refusal| {
            let message = refusal.message_for_install();
            if let Some(game) = refusal.open_game() {
                RestoreFailure::GameOpen {
                    game,
                    reason: message,
                }
            } else if refusal.keeps_the_save() {
                RestoreFailure::Unchanged(message)
            } else {
                RestoreFailure::Unsure(message)
            }
        })
}
