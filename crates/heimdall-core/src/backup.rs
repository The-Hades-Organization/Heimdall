//! Keeps copies of the saves and puts them back.

mod adopt;
mod disk;
mod failure;
pub(crate) mod fingerprint;
mod parcel;
mod pending;
pub(crate) mod processes;
mod records;
mod replace;
mod spot;
#[cfg(test)]
mod tests;
mod vault;

use std::path::Path;
use std::time::SystemTime;

use heimdall_types::{Backups, Game, RestoreFailure, Restored};

pub(crate) use parcel::{Refusal, check as check_parcel};
pub use pending::{is_settled, unsettled, unsettled_saves};

use crate::log;
use disk::Disk;
use failure::{Failure, still_in_pieces};
use processes::Processes;
use replace::Hopeless;
use vault::Vault;

/// Where the backups live on the phone, out of what uninstalling the app deletes.
/// The person and other apps can change what is in it.
#[cfg(not(feature = "prototype"))]
pub const STORE: &str = "/sdcard/Documents/Heimdall/backups";
#[cfg(feature = "prototype")]
pub const STORE: &str = "/sdcard/Documents/Heimdall-NSH/backups";

/// Where they lived until 0.3.
#[cfg(not(feature = "prototype"))]
pub const OLD_STORE: &str = "/sdcard/Android/data/dev.hades.heimdall/files/backups";
#[cfg(feature = "prototype")]
pub const OLD_STORE: &str = "/sdcard/Android/data/dev.hades.heimdall.nsh/files/backups";

/// Copies kept per save; the oldest goes first.
pub const KEPT_PER_SAVE: usize = 10;

/// What [`adopt_old_store`] could not do.
#[derive(Debug)]
pub struct Unadopted {
    /// Games whose restore was left halfway by an earlier version. Empty when it may be
    /// just under way.
    pub games: Vec<Game>,
    /// Ready for the person to read.
    pub reason: String,
}

/// Moves the backups left by earlier versions in `old`, and a restore left pending, to
/// `store`. Costs next to nothing without them. Returns how many backups cannot be read:
/// those stay in the old folder, and each call tries again.
///
/// To be called before anything else that uses the store. On an error, whatever was not
/// moved is still in the old folder, where nothing else looks: only reading the saves
/// should go on.
pub fn adopt_old_store(root: &Path, store: &Path, old: &Path) -> Result<usize, Unadopted> {
    adopt(root, store, old, Hopeless::Leave)
}

/// As above, before restoring, which is the way out when a journal in `store` that is of
/// no use anymore blocks the one in `old`.
pub fn adopt_to_restore(root: &Path, store: &Path, old: &Path) -> Result<usize, Unadopted> {
    adopt(root, store, old, Hopeless::Forget)
}

fn adopt(root: &Path, store: &Path, old: &Path, hopeless: Hopeless) -> Result<usize, Unadopted> {
    let failure = match system(root, store).adopt(old, hopeless) {
        Ok(left) => return Ok(left),
        Err(failure) => failure,
    };
    log(&format!("adopt: {failure:?}"));
    let games = match failure {
        Failure::Busy => Vec::new(),
        _ => unsettled(root, &[store, old]),
    };
    let mut reason = failure.message_for_adoption();
    if !games.is_empty() {
        reason = still_in_pieces(&reason);
    }
    Err(Unadopted { games, reason })
}

/// The error is ready for the person to read.
pub fn list(store: &Path) -> Result<Backups, String> {
    vault::list(store).map_err(|e| e.message("ler os backups"))
}

/// Copies the save `save_id`, found under `root`, and returns the backup id.
pub fn create(root: &Path, store: &Path, save_id: &str) -> Result<String, String> {
    system(root, store)
        .create(save_id)
        .map_err(|e| e.message("fazer o backup"))
}

/// Puts the backup `id` back in place, after backing up the current version.
pub fn restore(root: &Path, store: &Path, id: &str) -> Result<Restored, RestoreFailure> {
    system(root, store).restore(id).map_err(|failure| {
        let reason = failure.message("restaurar");
        if let Some(game) = failure.open_game() {
            RestoreFailure::GameOpen { game, reason }
        } else if failure.keeps_the_save() {
            RestoreFailure::Unchanged(reason)
        } else {
            RestoreFailure::Unsure(reason)
        }
    })
}

/// Takes the word of the person that the save `save_id`, left in pieces by a restore, is
/// good. Keeps a copy of it first.
pub fn accept(root: &Path, store: &Path, save_id: &str) -> Result<(), RestoreFailure> {
    system(root, store).accept(save_id).map_err(|failure| {
        let reason = failure.message("guardar uma cópia do save");
        // Nothing else here touches the save, so it can be asked for again.
        if let Some(game) = failure.open_game() {
            RestoreFailure::GameOpen { game, reason }
        } else if failure.keeps_the_save() || matches!(failure, Failure::OverPieces(_)) {
            RestoreFailure::Unchanged(reason)
        } else {
            RestoreFailure::Unsure(reason)
        }
    })
}

/// What [`recover`] could not do.
#[derive(Debug)]
pub struct Unrecovered {
    /// Games with a restore still pending. Empty when it may be just under way.
    pub games: Vec<Game>,
    /// For the log, not for the person.
    pub reason: String,
}

/// Finishes or undoes the restores that died halfway, in both games. Touches
/// nothing without one, or while its game may be open: a later call tries again.
pub fn recover(root: &Path, store: &Path) -> Result<(), Unrecovered> {
    system(root, store).recover().map_err(|failures| {
        let reasons: Vec<_> = failures.iter().map(|f| format!("{f:?}")).collect();
        Unrecovered {
            games: failures.iter().filter_map(Failure::pending_game).collect(),
            reason: reasons.join("; "),
        }
    })
}

/// Finishes or undoes a restore of `save_id` that died halfway. Until this
/// succeeds, the files in place may belong to two versions.
pub fn settle(root: &Path, store: &Path, save_id: &str) -> Result<(), RestoreFailure> {
    system(root, store).settle_save(save_id).map_err(|failure| {
        let reason = failure.message("copiar o save");
        match failure.open_game() {
            Some(game) => RestoreFailure::GameOpen { game, reason },
            None => RestoreFailure::Unchanged(reason),
        }
    })
}

pub(crate) fn system<'a>(root: &'a Path, store: &'a Path) -> Vault<'a> {
    Vault {
        root,
        store,
        processes: Processes::system(),
        now: &SystemTime::now,
        disk: Disk {
            before: &|_| Ok(()),
        },
    }
}
