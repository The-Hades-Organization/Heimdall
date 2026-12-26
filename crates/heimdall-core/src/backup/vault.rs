//! The store: one folder per backup, named after its id. Names starting with a
//! dot are work in progress and never listed.

use std::cmp::Reverse;
use std::io::{self, Read};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use heimdall_types::{Backup, Backups, Game, Restored};
use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;

use super::KEPT_PER_SAVE;
use super::disk::{self, Disk, Look};
use super::failure::{Failure, Result};
use super::fingerprint::{self, Expected};
use super::processes::Processes;
use super::records::{BackupId, Journal, Manifest, StoredFile};
use super::replace::Hopeless;
use super::spot::Spot;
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
    Ok(Backups { backups })
}

/// Newest first.
pub fn read_all(store: &Folder) -> io::Result<Vec<(BackupId, Manifest)>> {
    let mut found = Vec::new();
    for name in store.names()? {
        let id = String::from_utf8(name?)
            .ok()
            .and_then(|name| BackupId::parse(&name));
        if let Some(id) = id
            && let Ok((manifest, _)) = read_backup(store, id)
        {
            found.push((id, manifest));
        }
    }
    found.sort_by_key(|(id, _)| Reverse(*id));
    Ok(found)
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
        let (id, _) = self.copy_save(&store, &spot, Look::default())?;
        self.prune(&store, &location, &[id]);
        Ok(id.to_string())
    }

    pub fn restore(&self, id: &str) -> Result<Restored> {
        let id = BackupId::parse(id).ok_or(Failure::UnknownBackup)?;
        let store = self.lock()?;
        let (manifest, location) = read_backup(&store, id).map_err(|_| Failure::UnknownBackup)?;
        if !manifest.has_main() {
            return Err(Failure::IncompleteBackup);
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
        let Replacement {
            source,
            manifest,
            location,
            id,
            expected,
        } = replacement;
        verify(&source, &manifest)?;
        self.require_closed(location.game())?;
        // A received save may not be the one in pieces, which would then pass for a good one.
        let hopeless = if id.is_some() {
            Hopeless::Forget
        } else {
            Hopeless::Leave
        };
        self.settle(&store, location.game(), hopeless)?;

        let mut spot = Spot::open(self.root, &location).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Failure::SavesFolderMissing(location.game()),
            _ => error.into(),
        })?;
        let exists = location.exists_with(spot.parts()?.keys());
        expected.check(|| fingerprint::in_place(&spot))?;
        let kept = if exists {
            find_copy(&store, &spot)?
        } else {
            None
        };
        let is_new_copy = exists && kept.is_none();
        let current = if is_new_copy {
            Some(self.copy_save(&store, &spot, Look::default())?)
        } else {
            kept
        };
        let replaced = current.as_ref().map(|(id, _)| *id);

        let files = current.as_ref().map(|(_, manifest)| manifest);
        let copied = || {
            let copied = files.map(|manifest| fingerprint::of(&location, &manifest.files));
            Ok(copied.transpose()?)
        };
        let result = expected
            .check(copied)
            .and_then(|()| self.replace(&store, &source, &manifest, &mut spot, files));
        if let Err(failure) = result {
            // The save is as it was: keeping this copy would push out an older,
            // different one at each failed attempt.
            if let Some(replaced) = replaced
                && is_new_copy
                && !matches!(failure, Failure::NotUndone { .. })
                && !Journal::exists(&store, location.game()).unwrap_or(true)
            {
                // Left behind, it is only a spare copy.
                self.discard(&store, replaced).ok();
            }
            return Err(failure);
        }
        // An old backup that was reused holds what was replaced last, not first.
        let renewed = replaced.map(|id| {
            if is_new_copy {
                id
            } else {
                self.renew(&store, id).unwrap_or(id)
            }
        });
        self.prune(
            &store,
            &location,
            &[id, renewed].into_iter().flatten().collect::<Vec<_>>(),
        );
        Ok(Restored {
            replaced: current
                .filter(|(_, manifest)| manifest.has_main())
                .and(renewed)
                .map(|id| id.to_string()),
        })
    }

    pub fn recover(&self) -> std::result::Result<(), Vec<Failure>> {
        let store = match open_store(self.store) {
            Ok(store) => store,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(vec![Failure::StoreUnavailable]),
        };
        // This runs before every read, which should not hold up a backup for nothing.
        if Game::ALL
            .into_iter()
            .all(|game| matches!(Journal::exists(&store, game), Ok(false)))
        {
            return Ok(());
        }
        hold(&store).map_err(|failure| vec![failure])?;
        let failures: Vec<_> = Game::ALL
            .into_iter()
            .filter_map(|game| self.settle(&store, game, Hopeless::Leave).err())
            .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures)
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

    /// The backup only gets its id, and with it a place in the list, once whole.
    pub fn copy_save(
        &self,
        store: &Folder,
        spot: &Spot,
        look: Look,
    ) -> Result<(BackupId, Manifest)> {
        self.through_incoming(store, || self.fill_and_publish(store, spot, look))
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
    ) -> Result<(BackupId, Manifest)> {
        let disk = &self.disk;
        let before = spot.parts()?;
        let save = spot.read().ok_or(Failure::SaveNotFound)?;
        if !spot.location.exists_with(before.keys()) {
            return Err(Failure::SaveNotFound);
        }
        let folder = disk.make_folder(store, INCOMING, look.shared)?;
        let mut files = Vec::new();
        for (index, part) in before.keys().enumerate() {
            let name = index.to_string();
            let digest = disk.copy(spot.file(part)?, u64::MAX, &folder, &name, look)?;
            let part = part.clone();
            files.push(StoredFile { part, digest });
        }
        if spot.parts()? != before {
            return Err(Failure::SaveChanged);
        }
        let manifest = Manifest::new(save, files);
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
            for (index, file) in manifest.files.iter().enumerate() {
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

    /// Failing only leaves more copies than needed, and the next backup tries again.
    pub fn prune(&self, store: &Folder, location: &Location, protected: &[BackupId]) {
        let Ok(Backups { backups }) = list_in(store) else {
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
/// forth between two versions does not push out the others.
fn find_copy(store: &Folder, spot: &Spot) -> Result<Option<(BackupId, Manifest)>> {
    let before = spot.parts()?;
    let sizes: Vec<_> = before.iter().map(|(part, m)| (part, m.size)).collect();
    let mut candidates = read_all(store)?;
    candidates.retain(|(_, manifest)| {
        let files = manifest.files.iter().map(|f| (&f.part, f.digest.size));
        manifest.save.id == spot.location.id() && files.collect::<Vec<_>>() == sizes
    });
    if candidates.is_empty() {
        return Ok(None);
    }
    let mut files = Vec::new();
    for part in before.keys() {
        files.push(StoredFile {
            part: part.clone(),
            digest: spot.digest(part)?.ok_or(Failure::SaveChanged)?,
        });
    }
    if spot.parts()? != before {
        return Err(Failure::SaveChanged);
    }
    Ok(candidates.into_iter().find(|(id, manifest)| {
        manifest.files == files
            && store
                .subfolder(id.to_string().as_bytes())
                .is_ok_and(|source| verify(&source, manifest).is_ok())
    }))
}

fn verify(source: &Folder, manifest: &Manifest) -> Result<()> {
    for (index, file) in manifest.files.iter().enumerate() {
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
