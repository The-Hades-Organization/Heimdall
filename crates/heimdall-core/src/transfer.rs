//! Copies saves out of the games to be sent, and puts received ones in place.
//!
//! A parcel is a flat folder in the same format as a stored backup. The app
//! moves parcels between phones without opening them, so nothing in a received
//! one is trusted before being checked here.

use std::path::Path;

use heimdall_types::{Catalog, Parcel, Restored};

/// Both are written by this process and by the app.
pub const OUTBOX: &str = "/sdcard/Android/data/dev.hades.heimdall/files/outbox";
pub const INBOX: &str = "/sdcard/Android/data/dev.hades.heimdall/files/inbox";

/// Never fails as a whole: what could not be read says so inside.
pub fn catalog(_root: &Path) -> Catalog {
    todo!()
}

/// Copies one save to the outbox, clearing older parcels. Refused while the game
/// is open. The error is ready for the person to read.
pub fn stage(_root: &Path, _outbox: &Path, _save_id: &str) -> Result<Parcel, String> {
    todo!()
}

/// Puts the parcel `parcel_id` in place, after backing up the current version.
///
/// `expected` is the fingerprint the person saw on this phone, `None` for no
/// save: anything else there now is an error, and nothing changes.
pub fn install(
    _root: &Path,
    _store: &Path,
    _inbox: &Path,
    _parcel_id: &str,
    _expected: Option<&str>,
) -> Result<Restored, String> {
    todo!()
}
