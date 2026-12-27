//! The store: one folder per backup, named after its id. Names starting with a
//! dot are work in progress and never listed.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use heimdall_types::{Backup, Backups, Game, Restored};
use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;

use super::KEPT_PER_SAVE;
use super::disk::{self, Digest, Disk, Look};
use super::failure::{Failure, Result};
use super::fingerprint::{self, Expected};
use super::pending::{has_pieces, is_in_pieces};
use super::processes::Processes;
use super::records::{BackupId, Journal, Manifest, StoredFile, fits};
use super::replace::{Hopeless, Unsettled};
use super::spot::Spot;
use crate::log;
use crate::saves::folder::Folder;
use crate::saves::location::Location;

/// Emptied without asking, so the names must be unmistakably ours.
const INCOMING: &str = ".heimdall-incoming";
pub const OUTGOING: &str = ".heimdall-outgoing";

/// Everything the operations depend on, so tests can replace it.
pub struct Vault<'a> {
    pub root: &'a Path,
    pub store: &'a Path,
    pub processes: Processes<'a>,
    pub now: &'a dyn Fn() -> SystemTime,
    pub disk: Disk<'a>,
}

/// A stored version on its way to replace the one in place.
pub struct Replacement<'a> {
    pub source: Folder,
    pub manifest: Manifest,
    pub location: Location,
    /// Set when it comes from the store, which must then keep it.
    pub id: Option<BackupId>,
    pub expected: Expected<'a>,
}

/// Leaves out whatever is not a whole backup.
pub fn list(store: &Path) -> Result<Backups> {
    match open_store(store) {
        Ok(store) => list_in(&store),
        // The first backup creates it.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Backups::default()),
        Err(_) => Err(Failure::StoreUnavailable),
    }
}

fn list_in(store: &Folder) -> Result<Backups> {
    let backups = read_all(store)?
        .into_iter()
        .map(|(id, manifest)| manifest.into_backup(id))
        .collect();
    Ok(Backups {
        backups,
        ..Backups::default()
    })
}

/// Newest first.
pub fn read_all(store: &Folder) -> io::Result<Vec<(BackupId, Manifest)>> {
    let Found { backups, unread } = find_all(store)?;
    for id in unread {
        log(&format!("backup {id}: cannot be read"));
    }
    Ok(backups)
}

pub struct Found {
    /// Newest first.
    pub backups: Vec<(BackupId, Manifest)>,
    /// The storage refused to say what they are.
    pub unread: Vec<BackupId>,
}

pub fn find_all(store: &Folder) -> io::Result<Found> {
    let (mut backups, mut unread) = (Vec::new(), Vec::new());
    for name in store.names()? {
        let id = String::from_utf8(name?)
            .ok()
            .and_then(|name| BackupId::parse(&name));
        let Some(id) = id else { continue };
        match read_backup(store, id) {
            Ok((manifest, _)) => backups.push((id, manifest)),
            Err(error) if is_refusal(&error) => unread.push(id),
            // It is not a whole backup.
            Err(_) => {}
        }
    }
    backups.sort_by_key(|(id, _)| Reverse(*id));
    Ok(Found { backups, unread })
}

/// Whether it comes from the storage, and not from what is there.
fn is_refusal(error: &io::Error) -> bool {
    error.raw_os_error().is_some_and(|code| {
        ![Errno::NOENT, Errno::NOTDIR, Errno::LOOP].contains(&Errno::from_raw_os_error(code))
    })
}

pub fn read_backup(store: &Folder, id: BackupId) -> io::Result<(Manifest, Location)> {
    Manifest::read(&store.subfolder(id.to_string().as_bytes())?)
}

/// Only the parent may be reached through a link, as `/sdcard` is one.
pub fn split(store: &Path) -> io::Result<(Folder, &str)> {
    let name = store.file_name().and_then(|name| name.to_str());
    let (Some(parent), Some(name)) = (store.parent(), name) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    Ok((Folder::open(parent)?, name))
}

pub fn open_store(store: &Path) -> io::Result<Folder> {
    let (parent, name) = split(store)?;
    parent.subfolder(name.as_bytes())
}

impl Vault<'_> {
    pub fn create(&self, save_id: &str) -> Result<String> {
        let location = Location::parse(save_id).ok_or(Failure::SaveNotFound)?;
        let store = self.lock()?;
        self.settle(&store, location.game(), Hopeless::Forget)?;
        let spot = Spot::open(self.root, &location).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Failure::SaveNotFound,
            _ => error.into(),
        })?;
        let in_pieces = spot.is_in_pieces()?;
        let (id, _) = self.copy_save(&store, &spot, Look::default(), in_pieces)?;
        self.prune(&store, &location, &[id]);
        Ok(id.to_string())
    }

    pub fn restore(&self, id: &str) -> Result<Restored> {
        let unknown = || {
            // It may have been of any save.
            if Game::ALL.iter().any(|game| has_pieces(self.root, *game)) {
                Failure::OverPieces(Box::new(Failure::UnknownBackup))
            } else {
                Failure::UnknownBackup
            }
        };
        let id = BackupId::parse(id).ok_or_else(unknown)?;
        let store = self.lock()?;
        let (manifest, location) = read_backup(&store, id).map_err(|_| unknown())?;
        if !manifest.has_main() {
            return Err(self.with_pieces_in_mind(&location, Failure::IncompleteBackup));
        }
        let source = store.subfolder(id.to_string().as_bytes())?;
        let replacement = Replacement {
            source,
            manifest,
            location,
            id: Some(id),
            expected: Expected::Anything,
        };
        self.put_in_place(store, replacement)
    }

    /// Takes the store already locked, and backs up the current version first.
    pub fn put_in_place(&self, store: Folder, replacement: Replacement) -> Result<Restored> {
        let location = replacement.location.clone();
        self.settle_and_put(store, replacement)
            .map_err(|failure| self.with_pieces_in_mind(&location, failure))
    }

    /// So that no failure says that nothing changed over a save in pieces.
    pub fn with_pieces_in_mind(&self, location: &Location, failure: Failure) -> Failure {
        if failure.keeps_the_save() && matches!(is_in_pieces(self.root, location), Ok(true)) {
            Failure::OverPieces(Box::new(failure))
        } else {
            failure
        }
    }

    fn settle_and_put(&self, store: Folder, replacement: Replacement) -> Result<Restored> {
        let Replacement {
            source,
            manifest,
            location,
            id,
            expected,
        } = replacement;
        verify(&source, &manifest)?;
        self.require_closed(location.game())?;
        let game = location.game();
        let (settled, unsettled) = self.settle_each(&store, game, |save| {
            // A received save may not take the place of one in pieces. Any other save stays
            // marked, and is no reason to stop.
            if id.is_some() || *save != location {
                Hopeless::Forget
            } else {
                Hopeless::Leave
            }
        });
        for Unsettled { save, failure } in unsettled {
            // The journal of this replacement would take the place of that one.
            let is_in_the_way = !matches!(Journal::exists(&store, game), Ok(false));
            if is_in_the_way || save.as_ref().is_none_or(|save| *save == location) {
                return Err(failure);
            }
            log(&format!("another save is in pieces: {failure:?}"));
        }
        let replacement = Replacement {
            source,
            manifest,
            location,
            id,
            expected,
        };
        self.put_over_one_version(&store, replacement)
            .map_err(|failure| {
                if settled && failure.keeps_the_save() {
                    Failure::Settled(game)
                } else {
                    failure
                }
            })
    }

    /// Once no other replacement is pending.
    fn put_over_one_version(&self, store: &Folder, replacement: Replacement) -> Result<Restored> {
        let Replacement {
            source,
            manifest,
            location,
            id,
            expected,
        } = replacement;
        let mut spot = Spot::open(self.root, &location).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Failure::SavesFolderMissing(location.game()),
            _ => error.into(),
        })?;
        let exists = location.exists_with(spot.parts()?.keys());
        let is_in_pieces = spot.is_in_pieces()?;
        if is_in_pieces {
            // Pieces with no save around them are in nobody's way.
            if id.is_none() && exists {
                return Err(Failure::Interrupted(location.game()));
            }
            // They would not survive the next replacement.
            self.renew_holders(store, &location, &spot.outgoing_digests()?, id)?;
        }
        expected.check(|| fingerprint::in_place(&spot))?;
        let kept = if exists {
            find_copy(store, &spot, is_in_pieces)?
        } else {
            None
        };
        let is_new_copy = exists && kept.is_none();
        let current = if is_new_copy {
            Some(self.copy_save(store, &spot, Look::default(), is_in_pieces)?)
        } else {
            kept
        };
        // An old backup that was reused holds what was replaced last, not first. If this
        // dies halfway, the next ones must not push it out.
        let current = match current {
            Some((kept, manifest)) if !is_new_copy && Some(kept) != id => {
                let renewed = self.renew(store, kept)?;
                self.disk.sync(store)?;
                Some((renewed, manifest))
            }
            current => current,
        };
        let replaced = current.as_ref().map(|(id, _)| *id);

        let files = current.as_ref().map(|(_, manifest)| manifest);
        let copied = || {
            let copied = files.map(|manifest| fingerprint::of(&location, &manifest.files));
            Ok(copied.transpose()?)
        };
        let result = expected.check(copied).and_then(|()| {
            if is_in_pieces {
                spot.remember_pieces(&self.disk)?;
            }
            self.replace(store, &source, &manifest, &mut spot, files)
        });
        if let Err(failure) = result {
            // The save is as it was: keeping this copy would push out an older,
            // different one at each failed attempt.
            if let Some(replaced) = replaced
                && is_new_copy
                && !matches!(failure, Failure::NotUndone { .. })
                && !Journal::exists(store, location.game()).unwrap_or(true)
            {
                // Left behind, it is only a spare copy.
                self.discard(store, replaced).ok();
            }
            return Err(failure);
        }
        // The same one going out and coming in.
        let renewed = replaced.map(|replaced| {
            if Some(replaced) == id {
                self.renew(store, replaced).unwrap_or(replaced)
            } else {
                replaced
            }
        });
        self.prune(
            store,
            &location,
            &[id, renewed].into_iter().flatten().collect::<Vec<_>>(),
        );
        Ok(Restored {
            replaced: current
                .filter(|(_, manifest)| manifest.has_main() && !manifest.in_pieces)
                .and(renewed)
                .map(|id| id.to_string()),
        })
    }

    pub fn recover(&self) -> std::result::Result<(), Vec<Failure>> {
        let mut failures = self.settle_all();
        // Nothing here tells one under way from one that died.
        if failures.iter().any(|f| matches!(f, Failure::Busy)) {
            return Err(failures);
        }
        for game in Game::ALL {
            if failures.iter().all(|f| f.pending_game() != Some(game))
                && has_pieces(self.root, game)
            {
                failures.push(Failure::Interrupted(game));
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures)
        }
    }

    fn settle_all(&self) -> Vec<Failure> {
        let has_journal = match open_store(self.store) {
            Ok(store) => Game::ALL
                .into_iter()
                .any(|game| !matches!(Journal::exists(&store, game), Ok(false))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(_) => return vec![Failure::StoreUnavailable],
        };
        // This runs before every read, which should not hold up a backup for nothing.
        if !has_journal
            && !Game::ALL
                .into_iter()
                .any(|game| self.has_solvable_remains(game, None))
        {
            return Vec::new();
        }
        match self.lock() {
            Ok(store) => Game::ALL
                .into_iter()
                .filter_map(|game| self.settle(&store, game, Hopeless::Leave).err())
                .collect(),
            Err(failure) => vec![failure],
        }
    }

    pub fn require_closed(&self, game: Game) -> Result<()> {
        match self.processes.is_running(game.package()) {
            Ok(false) => Ok(()),
            Ok(true) => Err(Failure::GameOpen(game)),
            Err(_) => Err(Failure::GameUnknown(game)),
        }
    }

    pub fn lock(&self) -> Result<Folder> {
        let store = self
            .make_path(self.store)
            .map_err(|error| match error.kind() {
                io::ErrorKind::StorageFull => error.into(),
                _ => Failure::StoreUnavailable,
            })?;
        hold(&store)?;
        Ok(store)
    }

    /// Creates every missing folder on the way.
    fn make_path(&self, path: &Path) -> io::Result<Folder> {
        let (parent, name) = match split(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.make_path(path.parent().ok_or(error)?)?;
                split(path)?
            }
            found => found?,
        };
        if parent.metadata(name.as_bytes())?.is_none() {
            match self.disk.make_folder(&parent, name, false) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
                // Made just now, by this call or by another.
                _ => self.disk.sync(&parent)?,
            }
        }
        parent.subfolder(name.as_bytes())
    }

    /// The backup only gets its id, and with it a place in the list, once whole. Only what
    /// is to be sent is `look.shared`, and it goes without the older copies of the game.
    pub fn copy_save(
        &self,
        store: &Folder,
        spot: &Spot,
        look: Look,
        in_pieces: bool,
    ) -> Result<(BackupId, Manifest)> {
        self.through_incoming(store, || {
            self.fill_and_publish(store, spot, look, in_pieces)
        })
    }

    fn through_incoming<T>(
        &self,
        store: &Folder,
        fill_and_publish: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let disk = &self.disk;
        disk.remove(store, INCOMING.as_bytes())?;
        let result = fill_and_publish();
        if result.is_err() {
            // The next copy clears it again.
            disk.remove(store, INCOMING.as_bytes()).ok();
        }
        result
    }

    fn fill_and_publish(
        &self,
        store: &Folder,
        spot: &Spot,
        look: Look,
        in_pieces: bool,
    ) -> Result<(BackupId, Manifest)> {
        let disk = &self.disk;
        let before = spot.parts()?;
        let save = spot.read().ok_or(Failure::SaveNotFound)?;
        if !spot.location.exists_with(before.keys()) {
            return Err(Failure::SaveNotFound);
        }
        let fallbacks = if look.shared {
            BTreeMap::new()
        } else {
            spot.fallbacks()?
        };
        let all = || before.iter().chain(&fallbacks);
        if !fits(&spot.location, all().map(|(part, m)| (part, m.size)))? {
            return Err(Failure::TooManyNames);
        }
        let folder = disk.make_folder(store, INCOMING, look.shared)?;
        let mut files = Vec::new();
        for (index, (part, _)) in all().enumerate() {
            let name = index.to_string();
            let digest = disk.copy(spot.file(part)?, u64::MAX, &folder, &name, look)?;
            let part = part.clone();
            files.push(StoredFile { part, digest });
        }
        if spot.parts()? != before || !look.shared && spot.fallbacks()? != fallbacks {
            return Err(Failure::SaveChanged);
        }
        let kept = files.split_off(before.len());
        let manifest = Manifest::new(save, files, kept, in_pieces);
        let id = self.next_id(store)?;
        self.publish(store, &folder, &manifest, id, look)?;
        Ok((id, manifest))
    }

    /// Copies a backup of another store in as `id`, just as it is.
    pub fn copy_backup(
        &self,
        source: &Folder,
        manifest: &Manifest,
        store: &Folder,
        id: BackupId,
    ) -> Result<()> {
        let (disk, look) = (&self.disk, Look::default());
        self.through_incoming(store, || {
            let folder = disk.make_folder(store, INCOMING, look.shared)?;
            for (index, file) in manifest.stored().enumerate() {
                let name = index.to_string();
                let from = source.file(name.as_bytes())?;
                let limit = file.digest.size.saturating_add(1);
                disk.copy(from, limit, &folder, &name, look)?;
            }
            self.publish(store, &folder, manifest, id, look)
        })
    }

    /// `folder` is the one on its way in, with every file but the manifest.
    fn publish(
        &self,
        store: &Folder,
        folder: &Folder,
        manifest: &Manifest,
        id: BackupId,
        look: Look,
    ) -> Result<()> {
        let disk = &self.disk;
        manifest.write(disk, folder, look)?;
        // As the listing will see it: a copy it refused would be of no use.
        if Manifest::read(folder)?.0 != *manifest {
            return Err(io::Error::other("the manifest reads back differently").into());
        }
        disk.sync(folder)?;
        disk.rename(store, INCOMING, &id.to_string())?;
        if let Err(error) = disk.sync(store) {
            // It may not survive a power cut, so it does not count.
            self.discard(store, id).ok();
            return Err(error.into());
        }
        Ok(())
    }

    /// Later than every other, even if the clock went back: retention and the list
    /// follow this order.
    fn next_id(&self, store: &Folder) -> io::Result<BackupId> {
        let now = (self.now)()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let now = u64::try_from(now.as_millis())
            .ok()
            .and_then(BackupId::new)
            .ok_or_else(|| io::Error::other("the clock is out of range"))?;
        let newest = read_all(store)?.first().map(|(id, _)| *id);
        let after = newest.and_then(BackupId::next).map(|id| id.max(now));
        // Nothing fits after the last ids there are, which only a forgery has.
        for start in [after, Some(now)] {
            let mut next = start;
            while let Some(id) = next {
                if store.metadata(id.to_string().as_bytes())?.is_none() {
                    return Ok(id);
                }
                next = id.next();
            }
        }
        Err(io::Error::other("no id is free"))
    }

    /// Makes a backup the newest, for the list and for retention.
    fn renew(&self, store: &Folder, id: BackupId) -> io::Result<BackupId> {
        let new = self.next_id(store)?;
        self.disk.rename(store, &id.to_string(), &new.to_string())?;
        // Lost in a power cut, it only goes back to its old place.
        self.disk.sync(store).ok();
        Ok(new)
    }

    /// Makes the backups that hold any of `digests` the newest of the save, with the best
    /// match on top, so that retention keeps the version they came from. Leaves out
    /// `except`.
    pub fn renew_holders(
        &self,
        store: &Folder,
        location: &Location,
        digests: &[Digest],
        except: Option<BackupId>,
    ) -> io::Result<()> {
        let mut holders: Vec<_> = read_all(store)?
            .into_iter()
            .filter(|(id, manifest)| manifest.save.id == location.id() && Some(*id) != except)
            .map(|(id, manifest)| {
                let held = |file: &&StoredFile| digests.contains(&file.digest);
                (manifest.stored().filter(held).count(), id)
            })
            .filter(|(matches, _)| *matches > 0)
            .collect();
        holders.sort_unstable();
        for (_, id) in holders {
            self.renew(store, id)?;
        }
        self.disk.sync(store)
    }

    /// Failing only leaves more copies than needed, and the next backup tries again.
    pub fn prune(&self, store: &Folder, location: &Location, protected: &[BackupId]) {
        let Ok(Backups { backups, .. }) = list_in(store) else {
            return;
        };
        let save_id = location.id();
        let of_save: Vec<Backup> = backups
            .into_iter()
            .filter(|backup| backup.save.id == save_id)
            .collect();
        let excess = of_save.len().saturating_sub(KEPT_PER_SAVE);
        of_save
            .iter()
            .rev()
            .filter_map(|backup| BackupId::parse(&backup.id))
            .filter(|id| !protected.contains(id))
            .take(excess)
            .for_each(|id| {
                self.discard(store, id).ok();
            });
    }

    /// Leaves the list at once, never half deleted.
    pub fn discard(&self, store: &Folder, id: BackupId) -> io::Result<()> {
        let folder = store.subfolder(id.to_string().as_bytes())?;
        let (manifest, _) = Manifest::read(&folder)?;
        for name in folder.all_names()? {
            if !manifest.has_stored(&name?) {
                // The person put it there.
                return manifest.remove_stored(&self.disk, &folder);
            }
        }
        self.disk.remove(store, OUTGOING.as_bytes())?;
        self.disk.rename(store, &id.to_string(), OUTGOING)?;
        self.disk.remove(store, OUTGOING.as_bytes())
    }
}

/// The lock lasts as long as the folder stays open, so it ends with the process
/// even if killed.
pub fn hold(store: &Folder) -> Result<()> {
    match flock(store, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(()),
        Err(Errno::WOULDBLOCK) => Err(Failure::Busy),
        Err(_) => Err(Failure::StoreUnavailable),
    }
}

/// The newest whole backup with exactly the version in place, so that going back and
/// forth between two versions does not push out the others. One of a save in pieces never
/// stands for a good one, nor the other way around.
pub fn find_copy(
    store: &Folder,
    spot: &Spot,
    in_pieces: bool,
) -> Result<Option<(BackupId, Manifest)>> {
    let before = (spot.parts()?, spot.fallbacks()?);
    let all = || before.0.iter().chain(&before.1);
    let sizes: Vec<_> = all().map(|(part, m)| (part, m.size)).collect();
    let mut candidates = read_all(store)?;
    candidates.retain(|(_, manifest)| {
        let files = manifest.stored().map(|f| (&f.part, f.digest.size));
        manifest.in_pieces == in_pieces
            && manifest.save.id == spot.location.id()
            && files.collect::<Vec<_>>() == sizes
    });
    if candidates.is_empty() {
        return Ok(None);
    }
    let mut files = Vec::new();
    for (part, _) in all() {
        files.push(StoredFile {
            part: part.clone(),
            digest: spot.digest(part)?.ok_or(Failure::SaveChanged)?,
        });
    }
    if (spot.parts()?, spot.fallbacks()?) != before {
        return Err(Failure::SaveChanged);
    }
    Ok(candidates.into_iter().find(|(id, manifest)| {
        manifest.stored().eq(&files)
            && store
                .subfolder(id.to_string().as_bytes())
                .is_ok_and(|source| verify(&source, manifest).is_ok())
    }))
}

pub fn verify(source: &Folder, manifest: &Manifest) -> Result<()> {
    for (index, file) in manifest.stored().enumerate() {
        let is_whole = source
            .file(index.to_string().as_bytes())
            // Others can make it grow meanwhile.
            .and_then(|stored| disk::digest(stored.take(file.digest.size.saturating_add(1))))
            .is_ok_and(|digest| digest == file.digest);
        if !is_whole {
            return Err(Failure::DamagedBackup);
        }
    }
    Ok(())
}
