//! Brings over the store of earlier versions.
//!
//! The two may be on different mounts, so everything is copied, and leaves the
//! old store only once whole in the new one. Dying at any point loses nothing: the
//! next call finds what was already copied and goes on.

use std::io;
use std::path::Path;

use heimdall_types::Game;

use super::disk::{self, Digest};
use super::failure::{Failure, Result};
use super::records::{BackupId, Journal, Manifest};
use super::replace::is_damage;
use super::vault::{OUTGOING, Vault, hold, open_store, read_all, read_backup, split};
use crate::saves::folder::Folder;
use crate::saves::location::Location;

/// Work in progress of a dead process, mostly under the names used back then.
const LEFTOVERS: [&str; 4] = [".incoming", ".outgoing", ".pending-draft", OUTGOING];

impl Vault<'_> {
    /// What is not a whole backup was never listed, and stays where it is.
    pub fn adopt(&self, old_path: &Path) -> Result<()> {
        let old = match open_store(old_path) {
            Ok(old) => old,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        if has_something(&old)? {
            let store = self.lock()?;
            hold(&old)?;
            self.adopt_all(&old, &store)?;
        }
        let (parent, name) = split(old_path)?;
        // It stays if there is anything else in it.
        self.disk.remove_empty_folder(&parent, name.as_bytes()).ok();
        Ok(())
    }

    fn adopt_all(&self, old: &Folder, store: &Folder) -> Result<()> {
        // First, as without its journal a save in pieces passes for a good one.
        for game in Game::ALL {
            self.adopt_journal(old, store, game)?;
        }
        for name in LEFTOVERS {
            self.disk.remove(old, name.as_bytes())?;
        }
        let mut saves = Vec::new();
        let mut failure = None;
        for (id, manifest) in read_all(old)? {
            match self.adopt_backup(old, store, id, &manifest) {
                Ok(()) => saves.extend(Location::parse(&manifest.save.id)),
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        if let Some(failure) = failure {
            return Err(failure);
        }
        saves.sort_by_key(Location::id);
        saves.dedup();
        for save in saves {
            // The person may be about to need the version from before the restore.
            if matches!(Journal::exists(store, save.game()), Ok(false)) {
                self.prune(store, &save, &[]);
            }
        }
        Ok(())
    }

    fn adopt_journal(&self, old: &Folder, store: &Folder, game: Game) -> Result<()> {
        if !Journal::exists(old, game)? {
            return Ok(());
        }
        let pending = |error| Failure::Pending(game, error);
        let journal = match Journal::read(old, game) {
            Ok((journal, _)) => journal,
            // It says nothing about the save anymore.
            Err(error) if is_damage(&error) => {
                return Journal::remove(&self.disk, old, game).map_err(pending);
            }
            Err(error) => return Err(pending(error)),
        };
        if !Journal::exists(store, game)? {
            journal.write(&self.disk, store, game).map_err(pending)?;
        } else if Journal::read(store, game).is_ok_and(|(other, _)| other == journal) {
            // Whoever copied it may have died before this.
            self.disk.sync(store).map_err(pending)?;
        } else {
            // Once that one is settled, this one can come.
            return Err(pending(io::Error::other("another one is in its place")));
        }
        Journal::remove(&self.disk, old, game).map_err(pending)
    }

    fn adopt_backup(
        &self,
        old: &Folder,
        store: &Folder,
        id: BackupId,
        manifest: &Manifest,
    ) -> Result<()> {
        let source = old.subfolder(id.to_string().as_bytes())?;
        let mut place = id;
        while store.metadata(place.to_string().as_bytes())?.is_some() {
            if is_copy(&source, manifest, store, place) {
                // Whoever copied it may have died before this.
                self.disk.sync(store)?;
                return Ok(self.discard(old, id)?);
            }
            place = place
                .next()
                .ok_or_else(|| io::Error::other("no id is free"))?;
        }
        self.copy_backup(&source, manifest, store, place)?;
        Ok(self.discard(old, id)?)
    }
}

fn has_something(old: &Folder) -> io::Result<bool> {
    for name in LEFTOVERS {
        if old.metadata(name.as_bytes())?.is_some() {
            return Ok(true);
        }
    }
    for game in Game::ALL {
        if Journal::exists(old, game)? {
            return Ok(true);
        }
    }
    Ok(!read_all(old)?.is_empty())
}

/// Compares the content itself, as either side may not match its manifest.
fn is_copy(source: &Folder, manifest: &Manifest, store: &Folder, id: BackupId) -> bool {
    let Ok((other, _)) = read_backup(store, id) else {
        return false;
    };
    let Ok(copy) = store.subfolder(id.to_string().as_bytes()) else {
        return false;
    };
    let digest = |folder: &Folder, index: usize| -> io::Result<Digest> {
        disk::digest(folder.file(index.to_string().as_bytes())?)
    };
    other == *manifest
        && (0..manifest.files.len()).all(|index| {
            digest(source, index)
                .is_ok_and(|wanted| digest(&copy, index).is_ok_and(|found| found == wanted))
        })
}
