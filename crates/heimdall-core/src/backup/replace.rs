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
use super::spot::{self, Spot, incoming, outgoing};
use super::vault::Vault;
use crate::log;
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

/// How a replacement ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// The new version is in place.
    New,
    /// The old one is back.
    Old,
    /// Something else wrote the save later, and was left alone.
    Kept,
}

/// A replacement that could not be finished or undone.
pub struct Unsettled {
    /// `None` when its journal could not be read.
    pub save: Option<Location>,
    pub failure: Failure,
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
            self.finish(store, spot, &journal, End::Old).ok();
            return Err(failure);
        }
        if self.swap(spot, &journal).is_ok() {
            // The journal, if left, will show the new version complete.
            self.finish(store, spot, &journal, End::New).ok();
            return Ok(());
        }

        let stranger = if self.require_closed(game).is_ok() {
            Stranger::Overwrite
        } else {
            Stranger::Keep
        };
        match self.roll_back(spot, &journal, stranger) {
            Ok(true) => {
                self.finish(store, spot, &journal, End::Old).ok();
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
        spot.put_seal(disk, journal)?;
        spot.make_folders(disk, &journal.makes_inside)?;
        let now = (self.now)();
        for (index, Change { part, old, new }) in journal.changes.iter().enumerate() {
            let folder = match (old, new) {
                (None, None) => continue,
                _ => spot.waiting_room(part)?,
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
            if let Some(new) = new {
                let stored = backup
                    .stored()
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
            let waiting = spot.waiting_room(part)?;
            if new.is_some() {
                let (folder, name) = spot.place(part)?;
                disk.move_to(waiting, &incoming(index), &folder, name)?;
            } else {
                let (folder, name) = spot.place(part)?;
                disk.move_to(&folder, name, waiting, &outgoing(index))?;
            }
        }
        spot.sync_with(disk, journal.parts())?;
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
            pending.push((index, change));
        }
        // Without an old version to compare, only the seal proves that there was none.
        if pending.iter().any(|(_, change)| change.old.is_none())
            && spot.is_sealed_by(journal)? != Some(true)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // All of them before any change, as one that is lost leaves nothing to go back to.
        for (index, change) in &pending {
            let Some(old) = &change.old else { continue };
            let kept = spot
                .waiting_room(&change.part)?
                .file(outgoing(*index).as_bytes())
                .and_then(disk::digest)
                .map_err(|error| {
                    log(&format!("version before a restore: {error}"));
                    // What cannot be read is as good as gone.
                    io::Error::from(io::ErrorKind::NotFound)
                })?;
            if kept != *old {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        for (index, Change { part, old, .. }) in pending {
            let (folder, name) = spot.place(part)?;
            if old.is_some() {
                disk.move_to(spot.waiting_room(part)?, &outgoing(index), &folder, name)?;
            } else {
                disk.remove(&folder, name.as_bytes())?;
            }
        }
        spot.sync_with(disk, journal.parts())?;
        for change in &journal.changes {
            if spot.digest(&change.part)? != change.old {
                return Err(io::Error::other("the save does not match its old version"));
            }
        }
        Ok(true)
    }

    fn finish(&self, store: &Folder, spot: &Spot, journal: &Journal, end: End) -> io::Result<()> {
        if journal.in_pieces && end != End::Old {
            // While the seal still tells.
            spot.remember_pieces(&self.disk)?;
        }
        spot.mark_ended(&self.disk)?;
        if !journal.in_pieces && end == End::New {
            spot.forget_pieces(&self.disk)?;
        }
        spot.sweep(&self.disk)?;
        // Back after a power cut, they would have no journal.
        spot.sync(&self.disk)?;
        if end == End::Old {
            spot.remove_folders(&self.disk, &journal.makes_inside);
        }
        if end == End::Old && journal.makes_folder {
            // It stays if the game put something there.
            spot.remove_own_folder(&self.disk).ok();
        }
        self.drop_journal(store, journal, spot.location.game())
    }

    /// The one in the store may be of another save.
    fn drop_journal(&self, store: &Folder, journal: &Journal, game: Game) -> io::Result<()> {
        match Journal::read(store, game) {
            Ok((other, _)) if other != *journal => Ok(()),
            _ => Journal::remove(&self.disk, store, game),
        }
    }

    /// Finishes or undoes the replacements of this game that died halfway. `false` when
    /// there was none.
    pub fn settle(&self, store: &Folder, game: Game, hopeless: Hopeless) -> Result<bool> {
        let (found, unsettled) = self.settle_each(store, game, |_| hopeless);
        match unsettled.into_iter().next() {
            Some(Unsettled { failure, .. }) => Err(failure),
            None => Ok(found),
        }
    }

    /// As above, whatever happens to each. The journal in the store comes first, and then
    /// the ones sealed next to the saves, for when that one was lost.
    ///
    /// A journal that is of no use is dropped, and what is left in the game's folder
    /// goes on telling that the save is in pieces.
    pub fn settle_each(
        &self,
        store: &Folder,
        game: Game,
        hopeless: impl Fn(&Location) -> Hopeless,
    ) -> (bool, Vec<Unsettled>) {
        let mut unsettled = Vec::new();
        let mut found = true;
        match self.pending_journal(store, game) {
            Ok(Some((journal, location))) => {
                let result = self.settle_one(store, &journal, &location, hopeless(&location));
                unsettled.extend(result.err().map(|failure| Unsettled {
                    save: Some(location),
                    failure,
                }));
            }
            Ok(None) => found = false,
            Err(failure) => unsettled.push(Unsettled {
                save: None,
                failure,
            }),
        }
        for remains in spot::remains(self.root, game) {
            let location = remains.spot.location.clone();
            if unsettled.iter().any(|u| u.save.as_ref() == Some(&location)) {
                continue;
            }
            let result = match &remains.journal {
                Some(journal) => self
                    .require_closed(game)
                    .and_then(|()| self.settle_one(store, journal, &location, hopeless(&location))),
                None if is_surely_whole(&remains.spot) => self
                    .require_closed(game)
                    .and_then(|()| Ok(remains.spot.clear(&self.disk)?))
                    .map_err(|failure| as_pending(game, failure)),
                None => continue,
            };
            found = true;
            unsettled.extend(result.err().map(|failure| Unsettled {
                save: Some(location),
                failure,
            }));
        }
        (found, unsettled)
    }

    /// Whether [`Self::settle_each`] would find anything next to this game's saves.
    pub fn has_solvable_remains(&self, game: Game, only: Option<&Location>) -> bool {
        spot::remains(self.root, game).iter().any(|remains| {
            only.is_none_or(|save| *save == remains.spot.location)
                && (remains.journal.is_some() || is_surely_whole(&remains.spot))
        })
    }

    fn pending_journal(&self, store: &Folder, game: Game) -> Result<Option<(Journal, Location)>> {
        if !Journal::exists(store, game)? {
            return Ok(None);
        }
        self.require_closed(game)?;
        match Journal::read(store, game) {
            Ok(found) => Ok(Some(found)),
            // Heimdall never leaves it half written: someone else changed it, and
            // it says nothing about the save anymore.
            Err(error) if is_damage(&error) => {
                Journal::remove(&self.disk, store, game)
                    .map_err(|error| Failure::Pending(game, error))?;
                Ok(None)
            }
            Err(error) => Err(Failure::Pending(game, error)),
        }
    }

    fn settle_one(
        &self,
        store: &Folder,
        journal: &Journal,
        location: &Location,
        hopeless: Hopeless,
    ) -> Result<()> {
        self.finish_or_undo(store, journal, location, hopeless)
            .map_err(|failure| as_pending(location.game(), failure))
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
                return Ok(self.drop_journal(store, journal, game)?);
            }
            Err(error) => return Err(error.into()),
        };
        if spot.is_sealed_by(journal)? == Some(false) {
            return Ok(self.drop_journal(store, journal, game)?);
        }
        let mut is_new = true;
        for change in &journal.changes {
            is_new &= spot.digest(&change.part)? == change.new;
        }
        if is_new {
            return Ok(self.finish(store, &spot, journal, End::New)?);
        }
        match self.roll_back(&spot, journal, Stranger::Keep) {
            Ok(true) => Ok(self.finish(store, &spot, journal, End::Old)?),
            Ok(false) => Ok(self.finish(store, &spot, journal, End::Kept)?),
            Err(error) if is_damage(&error) || error.kind() == io::ErrorKind::NotFound => {
                if hopeless == Hopeless::Forget {
                    let old = journal.changes.iter().filter_map(|c| c.old.clone());
                    self.renew_holders(store, location, &old.collect::<Vec<_>>(), None)?;
                    // In this order, something always tells.
                    spot.remember_pieces(&self.disk)?;
                    spot.drop_seal(&self.disk)?;
                    self.drop_journal(store, journal, game)?;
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
    for file in backup.stored() {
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
    // They go away, unless they were there with the version that comes in.
    for part in spot.fallbacks()?.into_keys() {
        let old = spot.digest(&part)?;
        changes.entry(part).or_default().0 = old;
    }
    let involved: BTreeSet<&Part> = before.keys().chain(changes.keys()).collect();
    let is_known = |part: &Part| spot.location.allows(part) || spot.location.is_fallback(part);
    if !are_valid(involved.into_iter(), is_known) {
        return Err(Failure::NamesCollide);
    }
    let makes_folder = changes.keys().any(|part| spot.lacks_folder_for(part))
        // Where the mark goes.
        || backup.in_pieces && spot.lacks_own_folder();
    let coming = changes.iter().filter(|(_, (_, new))| new.is_some());
    let makes_inside = spot.missing_folders(coming.map(|(part, _)| part))?;
    let changes = changes
        .into_iter()
        .map(|(part, (old, new))| Change { part, old, new })
        .collect();
    Ok(Journal::new(
        &spot.location,
        makes_folder,
        makes_inside,
        changes,
        backup.in_pieces,
    ))
}

/// Nothing can be said of the save when the disk refuses to settle it.
fn as_pending(game: Game, failure: Failure) -> Failure {
    match failure {
        Failure::Disk(error) => Failure::Pending(game, error),
        failure => failure,
    }
}

fn is_surely_whole(spot: &Spot) -> bool {
    spot.is_surely_whole().unwrap_or(false)
}

pub fn is_damage(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
    )
}
