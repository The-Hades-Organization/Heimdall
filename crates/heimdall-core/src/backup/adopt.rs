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
use super::pending::is_in_pieces;
use super::records::{BackupId, Journal, Manifest};
use super::replace::{Hopeless, is_damage};
use super::spot::Spot;
use super::vault::{Found, OUTGOING, Vault, find_all, hold, open_store, read_backup, split};
use crate::log;
use crate::saves::folder::Folder;
use crate::saves::location::Location;

/// Work in progress of a dead process, mostly under the names used back then.
const LEFTOVERS: [&str; 4] = [".incoming", ".outgoing", ".pending-draft", OUTGOING];

impl Vault<'_> {
    /// What is not a whole backup was never listed, and stays where it is. So does what
    /// cannot be read, and the number of those is returned.
    ///
    /// `hopeless` is for a journal in the new store that is in the way of the old one.
    pub fn adopt(&self, old_path: &Path, hopeless: Hopeless) -> Result<usize> {
        let old = match open_store(old_path) {
            Ok(old) => old,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        let Found { backups, unread } = find_all(&old)?;
        let mut left = unread.len();
        if !backups.is_empty() || has_work(&old)? {
            let store = self.lock()?;
            hold(&old)?;
            left += self.adopt_all(&old, &store, backups, hopeless)?;
        }
        let (parent, name) = split(old_path)?;
        // It stays if there is anything else in it.
        self.disk.remove_empty_folder(&parent, name.as_bytes()).ok();
        Ok(left)
    }

    fn adopt_all(
        &self,
        old: &Folder,
        store: &Folder,
        backups: Vec<(BackupId, Manifest)>,
        hopeless: Hopeless,
    ) -> Result<usize> {
        // First, as without its journal a save in pieces passes for a good one.
        for game in Game::ALL {
            self.adopt_journal(old, store, game, hopeless)?;
        }
        for name in LEFTOVERS {
            // Nothing depends on it being gone, and the next call tries again.
            if let Err(error) = self.disk.remove(old, name.as_bytes()) {
                log(&format!("adopt: {name} stays: {error}"));
            }
        }
        let mut saves = Vec::new();
        let mut left = 0;
        let mut failure = None;
        for (id, manifest) in backups {
            if !is_readable(old, id, &manifest) {
                left += 1;
                continue;
            }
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
            if matches!(Journal::exists(store, save.game()), Ok(false))
                && matches!(is_in_pieces(self.root, &save), Ok(false))
            {
                self.prune(store, &save, &[]);
            }
        }
        Ok(left)
    }

    fn adopt_journal(
        &self,
        old: &Folder,
        store: &Folder,
        game: Game,
        hopeless: Hopeless,
    ) -> Result<()> {
        if !Journal::exists(old, game)? {
            return Ok(());
        }
        let pending = |error| Failure::Pending(game, error);
        let (journal, location) = match Journal::read(old, game) {
            Ok(found) => found,
            // It says nothing about the save anymore.
            Err(error) if is_damage(&error) => {
                return Journal::remove(&self.disk, old, game).map_err(pending);
            }
            Err(error) => return Err(pending(error)),
        };
        let is_there = || Journal::read(store, game).is_ok_and(|(other, _)| other == journal);
        if hopeless == Hopeless::Forget && !is_there() {
            match self.settle(store, game, hopeless) {
                Ok(_) | Err(Failure::Interrupted(_)) => {}
                Err(failure) => return Err(failure),
            }
        }
        if !Journal::exists(store, game)? {
            self.seal(&journal, &location).map_err(pending)?;
            journal.write(&self.disk, store, game).map_err(pending)?;
        } else if is_there() {
            // Whoever copied it may have died before this.
            self.disk.sync(store).map_err(pending)?;
        } else {
            // Once that one is settled, this one can come.
            return Err(pending(io::Error::other("another one is in its place")));
        }
        Journal::remove(&self.disk, old, game).map_err(pending)
    }

    /// Earlier versions left no seal, but only Heimdall could write in their store.
    fn seal(&self, journal: &Journal, location: &Location) -> io::Result<()> {
        match Spot::open(self.root, location) {
            Ok(spot) => spot.put_seal(&self.disk, journal),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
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

/// Besides the backups.
fn has_work(old: &Folder) -> io::Result<bool> {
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
    Ok(false)
}

/// Whether the storage gives every file, right or wrong.
fn is_readable(old: &Folder, id: BackupId, manifest: &Manifest) -> bool {
    let read = || -> io::Result<()> {
        let folder = old.subfolder(id.to_string().as_bytes())?;
        for index in 0..manifest.stored().count() {
            disk::digest(folder.file(index.to_string().as_bytes())?)?;
        }
        Ok(())
    };
    read()
        .inspect_err(|error| log(&format!("adopt: backup {id} stays: {error}")))
        .is_ok()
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
        && (0..manifest.stored().count()).all(|index| {
            digest(source, index)
                .is_ok_and(|wanted| digest(&copy, index).is_ok_and(|found| found == wanted))
        })
}
