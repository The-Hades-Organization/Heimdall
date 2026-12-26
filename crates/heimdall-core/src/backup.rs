//! Keeps copies of the saves and puts them back.

mod adopt;
mod disk;
mod failure;
pub(crate) mod fingerprint;
mod parcel;
mod pending;
mod processes;
mod records;
mod replace;
mod spot;
#[cfg(test)]
mod tests;
mod vault;

use std::path::Path;
use std::time::SystemTime;

use heimdall_types::{Backups, Game, RestoreFailure, Restored};

pub use pending::is_settled;

use disk::Disk;
use failure::Failure;
use processes::Processes;
use vault::Vault;

/// Where the backups live on the phone, out of what uninstalling the app deletes.
/// The person and other apps can change what is in it.
pub const STORE: &str = "/sdcard/Documents/Heimdall/backups";

/// Where they lived until 0.3.
const OLD_STORE: &str = "/sdcard/Android/data/dev.hades.heimdall/files/backups";

/// Copies kept per save; the oldest goes first.
pub const KEPT_PER_SAVE: usize = 10;

/// Moves the backups left by earlier versions, and a restore left pending, to
/// [`STORE`]. Costs next to nothing without them.
///
/// To be called before anything else that uses the store. On an error, ready for
/// the person to read, whatever was not moved is still in the old folder, where
/// nothing else looks: only reading the saves should go on.
pub fn adopt_old_store() -> Result<(), String> {
    system(Path::new(crate::saves::ROOT), Path::new(STORE))
        .adopt(Path::new(OLD_STORE))
        .map_err(|failure| {
            eprintln!("adopt: {failure:?}");
            failure.message_for_adoption()
        })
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
        if failure.keeps_the_save() {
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
pub fn settle(root: &Path, store: &Path, save_id: &str) -> Result<(), String> {
    system(root, store)
        .settle_save(save_id)
        .map_err(|e| e.message("copiar o save"))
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
