//! Copies saves out of the games to be sent, and puts received ones in place.
//!
//! A parcel is a flat folder in the same format as a stored backup. The app
//! moves parcels between phones without opening them, so nothing in a received
//! one is trusted before being checked here.

use std::path::Path;

use heimdall_types::{Catalog, FolderState, Parcel, RestoreFailure, Restored, Version};

use crate::{backup, saves};

/// Both are written by this process and by the app.
pub const OUTBOX: &str = "/sdcard/Android/data/dev.hades.heimdall/files/outbox";
pub const INBOX: &str = "/sdcard/Android/data/dev.hades.heimdall/files/inbox";

/// Never fails as a whole: what could not be read says so inside.
pub fn catalog(root: &Path) -> Catalog {
    let mut catalog = Catalog::default();
    for game in saves::read(root).games {
        match game.folder {
            FolderState::Read => catalog.complete.push(game.game),
            FolderState::Failed => catalog.unread.push(game.game),
            FolderState::Missing => {}
        }
        catalog.versions.extend(game.saves.into_iter().map(|save| {
            let fingerprint = backup::fingerprint::of_listed(root, &save);
            Version { save, fingerprint }
        }));
    }
    catalog
}

/// Copies one save to the outbox, clearing older parcels. Refused while the game
/// is open. The error is ready for the person to read.
///
/// The caller must call [`backup::settle`] first.
pub fn stage(root: &Path, outbox: &Path, save_id: &str) -> Result<Parcel, RestoreFailure> {
    backup::system(root, outbox)
        .stage(save_id)
        .map_err(|refusal| {
            let reason = refusal.message_for_stage();
            match refusal.open_game() {
                Some(game) => RestoreFailure::GameOpen { game, reason },
                None => RestoreFailure::Unchanged(reason),
            }
        })
}

/// Whether the parcel `parcel_id` is a whole save, by the same checks that [`install`]
/// makes first. Needs no access to the games. The error is for the person.
pub fn check(inbox: &Path, save_id: &str, parcel_id: &str) -> Result<(), String> {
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
