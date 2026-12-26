//! Keeps copies of the saves and puts them back.

use std::path::Path;

use heimdall_types::{Backups, Restored};

/// Where the backups live on the phone. The app creates the parent folder.
pub const STORE: &str = "/sdcard/Android/data/dev.hades.heimdall/files/backups";

/// Copies kept per save; the oldest goes first.
pub const KEPT_PER_SAVE: usize = 10;

/// The error is ready for the person to read.
pub fn list(_store: &Path) -> Result<Backups, String> {
    todo!()
}

/// Copies the save `save_id`, found under `root`, and returns the backup id.
pub fn create(_root: &Path, _store: &Path, _save_id: &str) -> Result<String, String> {
    todo!()
}

/// Puts the backup `id` back in place, after backing up the current version.
pub fn restore(_root: &Path, _store: &Path, _id: &str) -> Result<Restored, String> {
    todo!()
}
