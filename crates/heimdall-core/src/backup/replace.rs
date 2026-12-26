//! Swaps a save for a backup, so that it always ends as one version or the other.
//!
//! Both versions wait in the game's folder under temporary names, and only then
//! are renamed over the save. The journal says what each file was and will be,
//! which is enough to finish or undo after the process dies at any point.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use heimdall_types::Game;

use super::disk::{self, Look, Step};
use super::failure::{Failure, Result};
use super::records::{Change, Journal, Manifest, are_valid};
use super::spot::{Spot, absent, incoming, outgoing};
use super::vault::Vault;
use crate::saves::folder::{Folder, Metadata};
use crate::saves::location::{Location, Part};

/// What to do with a file that is neither the old version nor the new.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stranger {
    /// Something wrote it after the restore, probably the game: it wins.
    Keep,
    Overwrite,
}

/// What to do with a journal whose old version is gone, so nothing can be undone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hopeless {
    /// The person is about to be told, and can then restore the backup made before.
    Forget,
    /// Nobody would hear of it now.
    Leave,
}

impl Vault<'_> {
    /// `current` is the backup of the version in place, if there is one.
    pub fn replace(
        &self,
        store: &Folder,
        source: &Folder,
        backup: &Manifest,
        spot: &mut Spot,
        current: Option<&Manifest>,
    ) -> Result<()> {
        let game = spot.location.game();
        let before = spot.parts()?;
        let journal = plan(spot, backup, current, &before)?;
        let prepared = journal
            .write(&self.disk, store, game)
            .map_err(Failure::from)
            .and_then(|()| self.prepare(source, backup, spot, &journal, &before));
        if let Err(failure) = prepared {
            // Whatever stays behind is hidden, and the next operation clears it.
            self.finish(store, spot, &journal, true).ok();
            return Err(failure);
        }
        if self.swap(spot, &journal).is_ok() {
            // The journal, if left, will show the new version complete.
            self.finish(store, spot, &journal, false).ok();
            return Ok(());
        }

        let stranger = if self.require_closed(game).is_ok() {
            Stranger::Overwrite
        } else {
            Stranger::Keep
        };
        match self.roll_back(spot, &journal, stranger) {
            Ok(true) => {
                self.finish(store, spot, &journal, true).ok();
                Err(Failure::Undone)
            }
            // The journal stays, for the next operation to try again.
            Ok(false) | Err(_) => Err(Failure::NotUndone {
                game,
                has_backup: current.is_some_and(Manifest::has_main),
            }),
        }
    }

    /// Puts both versions next to the save, without touching it.
    fn prepare(
        &self,
        source: &Folder,
        backup: &Manifest,
        spot: &mut Spot,
        journal: &Journal,
        before: &BTreeMap<Part, Metadata>,
    ) -> Result<()> {
        let disk = &self.disk;
        if journal.makes_folder {
            spot.make_own_folder(disk)?;
        }
        spot.sweep(disk)?;
        let now = (self.now)();
        for (index, Change { part, old, new }) in journal.changes.iter().enumerate() {
            let folder = match (old, new) {
                (None, None) => continue,
                _ => spot.folder_of(part)?,
            };
            if let (Some(old), Some(_)) = (old, new) {
                let file = spot.file(part)?;
                let look = Look {
                    shared: true,
                    modified: Some(file.metadata()?.modified()?),
                };
                let limit = old.size.saturating_add(1);
                if disk.copy(file, limit, folder, &outgoing(index), look)? != *old {
                    return Err(Failure::SaveChanged);
                }
            }
            if old.is_none() {
                disk.copy(io::empty(), 0, folder, &absent(index), Look::default())?;
            }
            if let Some(new) = new {
                let stored = backup
                    .files
                    .iter()
                    .position(|file| file.part == *part)
                    .ok_or(Failure::DamagedBackup)?;
                let file = source.file(stored.to_string().as_bytes())?;
                let look = Look {
                    shared: true,
                    modified: Some(now),
                };
                let limit = new.size.saturating_add(1);
                if disk.copy(file, limit, folder, &incoming(index), look)? != *new {
                    return Err(Failure::DamagedBackup);
                }
            }
        }
        spot.sync(disk)?;
        // A change can leave the size and the date as they were.
        for change in &journal.changes {
            if spot.digest(&change.part)? != change.old {
                return Err(Failure::SaveChanged);
            }
        }
        self.require_closed(spot.location.game())?;
        if spot.parts()? == *before {
            Ok(())
        } else {
            Err(Failure::SaveChanged)
        }
    }

    fn swap(&self, spot: &Spot, journal: &Journal) -> io::Result<()> {
        let disk = &self.disk;
        for (index, Change { part, new, .. }) in journal.changes.iter().enumerate() {
            let folder = spot.folder_of(part)?;
            let name = spot.location.file_name(part);
            if new.is_some() {
                disk.rename(folder, &incoming(index), name)?;
            } else {
                disk.rename(folder, name, &outgoing(index))?;
            }
        }
        spot.sync(disk)?;
        (disk.before)(Step::Check)?;
        for change in &journal.changes {
            if spot.digest(&change.part)? != change.new {
                return Err(io::Error::other("the save does not match the backup"));
            }
        }
        Ok(())
    }

    /// `false` when it found a file to keep, and then nothing was changed.
    fn roll_back(&self, spot: &Spot, journal: &Journal, stranger: Stranger) -> io::Result<bool> {
        let disk = &self.disk;
        let mut pending = Vec::new();
        for (index, change) in journal.changes.iter().enumerate() {
            let now = spot.digest(&change.part)?;
            if now == change.old {
                continue;
            }
            if now != change.new && stranger == Stranger::Keep {
                return Ok(false);
            }
            if change.old.is_none() {
                let marker = absent(index);
                let folder = spot.folder_of(&change.part)?;
                if folder.metadata(marker.as_bytes())?.is_none() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            pending.push((index, change));
        }
        for (index, Change { part, old, .. }) in pending {
            let folder = spot.folder_of(part)?;
            let name = spot.location.file_name(part);
            let Some(old) = old else {
                disk.remove(folder, name.as_bytes())?;
                continue;
            };
            let kept = outgoing(index);
            if disk::digest(folder.file(kept.as_bytes())?)? != *old {
                return Err(io::ErrorKind::InvalidData.into());
            }
            disk.rename(folder, &kept, name)?;
        }
        spot.sync(disk)?;
        for change in &journal.changes {
            if spot.digest(&change.part)? != change.old {
                return Err(io::Error::other("the save does not match its old version"));
            }
        }
        Ok(true)
    }

    fn finish(
        &self,
        store: &Folder,
        spot: &Spot,
        journal: &Journal,
        undone: bool,
    ) -> io::Result<()> {
        spot.sweep(&self.disk)?;
        if undone && journal.makes_folder {
            // It stays if the game put something there.
            spot.remove_own_folder(&self.disk).ok();
        }
        Journal::remove(&self.disk, store, spot.location.game())
    }

    /// Finishes or undoes a replacement of this game that died halfway.
    pub fn settle(&self, store: &Folder, game: Game, hopeless: Hopeless) -> Result<()> {
        if !Journal::exists(store, game)? {
            return Ok(());
        }
        self.require_closed(game)?;
        let (journal, location) = match Journal::read(store, game) {
            Ok(found) => found,
            // Heimdall never leaves it half written: someone else changed it, and
            // it says nothing about the save anymore.
            Err(error) if is_damage(&error) => {
                return Ok(Journal::remove(&self.disk, store, game)?);
            }
            Err(error) => return Err(Failure::Pending(game, error)),
        };
        self.finish_or_undo(store, &journal, &location, hopeless)
            .map_err(|failure| match failure {
                Failure::Disk(error) => Failure::Pending(game, error),
                failure => failure,
            })
    }

    fn finish_or_undo(
        &self,
        store: &Folder,
        journal: &Journal,
        location: &Location,
        hopeless: Hopeless,
    ) -> Result<()> {
        let game = location.game();
        let spot = match Spot::open(self.root, location) {
            Ok(spot) => spot,
            // The game's folder is gone, and the save with it.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Journal::remove(&self.disk, store, game)?);
            }
            Err(error) => return Err(error.into()),
        };
        let mut is_new = true;
        for change in &journal.changes {
            is_new &= spot.digest(&change.part)? == change.new;
        }
        if is_new {
            return Ok(self.finish(store, &spot, journal, false)?);
        }
        match self.roll_back(&spot, journal, Stranger::Keep) {
            Ok(undone) => Ok(self.finish(store, &spot, journal, undone)?),
            Err(error) if is_damage(&error) || error.kind() == io::ErrorKind::NotFound => {
                if hopeless == Hopeless::Forget {
                    self.finish(store, &spot, journal, false)?;
                }
                Err(Failure::Interrupted(game))
            }
            Err(error) => Err(error.into()),
        }
    }
}

/// Every file that will change or must be checked, main last.
fn plan(
    spot: &Spot,
    backup: &Manifest,
    current: Option<&Manifest>,
    before: &BTreeMap<Part, Metadata>,
) -> Result<Journal> {
    let mut changes = BTreeMap::new();
    for file in &backup.files {
        // Without a save, files of a deleted one may still be in the way.
        let old = if current.is_none() && before.contains_key(&file.part) {
            spot.digest(&file.part)?
        } else {
            None
        };
        changes.insert(file.part.clone(), (old, Some(file.digest.clone())));
    }
    for file in current.iter().flat_map(|current| &current.files) {
        changes.entry(file.part.clone()).or_default().0 = Some(file.digest.clone());
    }
    let involved: BTreeSet<&Part> = before.keys().chain(changes.keys()).collect();
    if !are_valid(&spot.location, involved.into_iter()) {
        return Err(Failure::NamesCollide);
    }
    let makes_folder = changes.keys().any(|part| spot.lacks_folder_for(part));
    let changes = changes
        .into_iter()
        .map(|(part, (old, new))| Change { part, old, new })
        .collect();
    Ok(Journal::new(&spot.location, makes_folder, changes))
}

pub fn is_damage(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
    )
}
