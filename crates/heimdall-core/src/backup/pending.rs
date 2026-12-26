//! Whether a save may still be in the pieces a dead restore left.

use std::io;
use std::path::Path;

use super::failure::{Failure, Result};
use super::records::Journal;
use super::replace::Hopeless;
use super::vault::{Vault, hold, open_store};
use crate::saves::folder::Folder;
use crate::saves::location::Location;

/// When `false`, the files in place may belong to two versions. In doubt, `false`.
pub fn is_settled(store: &Path, save_id: &str) -> bool {
    let Some(location) = Location::parse(save_id) else {
        return false;
    };
    match open_store(store) {
        Ok(store) => is_untouched(&store, &location),
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

fn is_untouched(store: &Folder, location: &Location) -> bool {
    match Journal::exists(store, location.game()) {
        Ok(false) => true,
        Ok(true) => {
            Journal::read(store, location.game()).is_ok_and(|(_, pending)| pending != *location)
        }
        Err(_) => false,
    }
}

impl Vault<'_> {
    pub fn settle_save(&self, save_id: &str) -> Result<()> {
        let location = Location::parse(save_id).ok_or(Failure::SaveNotFound)?;
        let store = match open_store(self.store) {
            Ok(store) => store,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(Failure::StoreUnavailable),
        };
        hold(&store)?;
        if is_untouched(&store, &location) {
            return Ok(());
        }
        // Forgotten, the pieces would pass for a good save at the next copy.
        self.settle(&store, location.game(), Hopeless::Leave)
    }
}
