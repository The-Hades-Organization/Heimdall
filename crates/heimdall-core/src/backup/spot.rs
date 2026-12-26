//! A save's place on the phone, open for reading and replacing.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;

use heimdall_types::{Game, Save, SaveKind};

use super::disk::{self, Digest, Disk, Look};
use super::records::Journal;
use super::replace::is_damage;
use crate::log;
use crate::saves::discovery;
use crate::saves::folder::{EntryKind, Folder, Metadata};
use crate::saves::location::{Location, Part, is_game_copy};

/// Hidden, so neither the listing nor the games take these files for saves.
const TEMPORARY: &str = ".heimdall-";
/// The journal under way, once more. Only a restore can leave it in the game's folder,
/// while anyone can write in the store, or delete it.
const SEAL: &str = ".heimdall-seal";
/// The seal being written, when nothing else was done yet.
const SEAL_DRAFT: &str = ".heimdall-seal-draft";
/// The seal, once every file is of the same version and only cleaning is left.
const ENDED: &str = ".heimdall-ended";
/// The save was in pieces before the restore under way, which may fail.
const PIECES: &str = ".heimdall-pieces";
const INCOMING: &str = ".new";
const OUTGOING: &str = ".old";

pub struct Spot {
    pub location: Location,
    /// Folder shared by every save of the kind.
    shared: Folder,
    own: Option<Folder>,
}

impl Spot {
    /// `NotFound` when the game has no saves folder.
    pub fn open(root: &Path, location: &Location) -> io::Result<Self> {
        let shared = discovery::open_kind(root, location.kind)?;
        let own = match location.own_folder() {
            Some(name) => match shared.metadata(name.as_bytes())? {
                Some(metadata) if metadata.kind == EntryKind::Folder => {
                    Some(shared.subfolder(name.as_bytes())?)
                }
                _ => None,
            },
            None => None,
        };
        Ok(Self {
            location: location.clone(),
            shared,
            own,
        })
    }

    pub fn read(&self) -> Option<Save> {
        discovery::read_one(&self.shared, &self.location)
    }

    /// The save's files that exist now.
    pub fn parts(&self) -> io::Result<BTreeMap<Part, Metadata>> {
        let mut parts = BTreeMap::new();
        for part in [Part::Main, Part::Summary] {
            if self.location.allows(&part)
                && let Some(metadata) = self.metadata(&part)?
            {
                parts.insert(part, metadata);
            }
        }
        if self.location.kind == SaveKind::Character
            && let Some(own) = &self.own
        {
            for name in own.names()? {
                // The game names maps after an id; leaving an odd one out in silence
                // would make an incomplete copy.
                let name = String::from_utf8(name?).map_err(io::Error::other)?;
                if is_game_copy(&name) {
                    continue;
                }
                if let Some(metadata) = own.metadata(name.as_bytes())?
                    && metadata.kind == EntryKind::File
                {
                    parts.insert(Part::Map(name), metadata);
                }
            }
        }
        Ok(parts)
    }

    fn metadata(&self, part: &Part) -> io::Result<Option<Metadata>> {
        let Some(folder) = self.folder(part) else {
            return Ok(None);
        };
        let metadata = folder.metadata(self.location.file_name(part).as_bytes())?;
        match metadata {
            Some(metadata) if metadata.kind != EntryKind::File => {
                Err(io::Error::other("something else has the save's name"))
            }
            metadata => Ok(metadata),
        }
    }

    fn folder(&self, part: &Part) -> Option<&Folder> {
        if self.location.is_in_own_folder(part) {
            self.own.as_ref()
        } else {
            Some(&self.shared)
        }
    }

    /// The part's folder, which must exist by now.
    pub fn folder_of(&self, part: &Part) -> io::Result<&Folder> {
        self.folder(part).ok_or(io::ErrorKind::NotFound.into())
    }

    pub fn file(&self, part: &Part) -> io::Result<File> {
        self.folder_of(part)?
            .file(self.location.file_name(part).as_bytes())
    }

    pub fn digest(&self, part: &Part) -> io::Result<Option<Digest>> {
        match self.metadata(part)? {
            Some(_) => disk::digest(self.file(part)?).map(Some),
            None => Ok(None),
        }
    }

    pub fn lacks_folder_for(&self, part: &Part) -> bool {
        self.folder(part).is_none()
    }

    /// `false` for a world, which never has one.
    pub fn lacks_own_folder(&self) -> bool {
        self.own.is_none() && self.location.own_folder().is_some()
    }

    pub fn make_own_folder(&mut self, disk: &Disk) -> io::Result<()> {
        if let Some(name) = self.location.own_folder() {
            self.own = Some(disk.make_folder(&self.shared, name, true)?);
        }
        Ok(())
    }

    /// Fails, keeping the folder, if anything is in it.
    pub fn remove_own_folder(&self, disk: &Disk) -> io::Result<()> {
        match self.location.own_folder() {
            Some(name) if self.own.is_some() => {
                disk.remove_empty_folder(&self.shared, name.as_bytes())
            }
            _ => Ok(()),
        }
    }

    pub fn sync(&self, disk: &Disk) -> io::Result<()> {
        self.folders().try_for_each(|folder| disk.sync(folder))
    }

    /// Only safe while no replacement is under way in this game.
    pub fn sweep(&self, disk: &Disk) -> io::Result<()> {
        self.folders()
            .try_for_each(|folder| sweep_folder(disk, folder))
    }

    /// Before anything else is left here, so that the journal is known for ours, and is
    /// still at hand if the store is lost.
    pub fn put_seal(&self, disk: &Disk, journal: &Journal) -> io::Result<()> {
        let folder = self.own.as_ref().unwrap_or(&self.shared);
        journal.write_as(disk, folder, SEAL_DRAFT)?;
        disk.rename(folder, SEAL_DRAFT, SEAL)?;
        disk.sync(folder)
    }

    /// `None` when nothing here tells.
    pub fn is_sealed_by(&self, journal: &Journal) -> io::Result<Option<bool>> {
        let mut answer = None;
        for folder in self.folders() {
            for name in [SEAL, ENDED] {
                match Journal::read_as(folder, name) {
                    Ok((seal, _)) if seal == *journal => return Ok(Some(true)),
                    Ok(_) => answer = Some(false),
                    Err(error) if is_damage(&error) => answer = Some(false),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        if answer.is_none() && self.has_unsealed_leftovers()? {
            answer = Some(false);
        }
        Ok(answer)
    }

    /// Once what is left cannot be solved by its journal, which would only fail again.
    pub fn drop_seal(&self, disk: &Disk) -> io::Result<()> {
        self.folders()
            .try_for_each(|folder| disk.remove(folder, SEAL.as_bytes()))
    }

    /// The seal comes before them, so they are of some other restore.
    fn has_unsealed_leftovers(&self) -> io::Result<bool> {
        let Some(own) = &self.own else {
            return Ok(false);
        };
        Ok(leftovers(own)?.iter().any(|name| {
            ![PIECES, SEAL_DRAFT]
                .iter()
                .any(|own| own.as_bytes() == name)
        }))
    }

    /// From here on the leftovers do not mean a save in pieces.
    pub fn mark_ended(&self, disk: &Disk) -> io::Result<()> {
        for folder in self.folders() {
            if folder.metadata(SEAL.as_bytes())?.is_some() {
                disk.rename(folder, SEAL, ENDED)?;
                disk.sync(folder)?;
            }
        }
        Ok(())
    }

    /// Whether the files may be of two versions, when no journal can tell.
    pub fn is_in_pieces(&self) -> io::Result<bool> {
        self.own.as_ref().map_or(Ok(false), are_pieces)
    }

    /// Whether what is left proves that no file is of another version than the rest.
    ///
    /// Files are swapped in order, so one still waiting at the first place means that none
    /// was. The other proof is a copy of the version before equal to each file. The main
    /// file of a character is in the shared folder, where a later restore of another one
    /// may have left the same names, so it is no proof of anything.
    pub fn is_surely_whole(&self) -> io::Result<bool> {
        let Some(own) = &self.own else {
            return Ok(false);
        };
        let names = leftovers(own)?;
        let has = |wanted: &str| names.iter().any(|name| name == wanted.as_bytes());
        if has(PIECES) {
            return Ok(false);
        }
        let mut before = BTreeMap::new();
        for name in &names {
            if [SEAL, SEAL_DRAFT].iter().any(|own| own.as_bytes() == name) {
                continue;
            }
            match index_of(name) {
                Some((index, OUTGOING)) => {
                    before.insert(index, disk::digest(own.file(name)?)?);
                }
                Some((_, INCOMING)) => {}
                _ => return Ok(false),
            }
        }
        let mut in_place = Vec::new();
        for part in self.parts()?.keys() {
            if self.location.is_in_own_folder(part) {
                in_place.extend(self.digest(part)?);
            }
        }
        if before.values().eq(&in_place) {
            return Ok(true);
        }
        let mut in_place = in_place.iter();
        Ok(has(&incoming(0)) && before.values().all(|old| in_place.any(|now| now == old)))
    }

    /// Declares the files in place to be of one version, and clears what is left of any
    /// other from the save's own folder.
    pub fn clear(&self, disk: &Disk) -> io::Result<()> {
        let Some(own) = &self.own else {
            return Ok(());
        };
        if own.metadata(SEAL.as_bytes())?.is_some() {
            disk.rename(own, SEAL, ENDED)?;
        } else {
            disk.copy(io::empty(), 0, own, ENDED, Look::default())?;
        }
        disk.sync(own)?;
        disk.remove(own, PIECES.as_bytes())?;
        sweep_folder(disk, own)?;
        disk.sync(own)
    }

    /// Keeps [`Self::is_in_pieces`] true whatever happens to the next restore. A world is
    /// never in pieces, and has nowhere to say so.
    pub fn remember_pieces(&self, disk: &Disk) -> io::Result<()> {
        let mark = |own: &Folder| {
            disk.copy(io::empty(), 0, own, PIECES, Look::default())?;
            disk.sync(own)
        };
        match (&self.own, self.location.own_folder()) {
            (Some(own), _) => mark(own),
            (None, Some(name)) if self.metadata(&Part::Main)?.is_some() => {
                mark(&disk.make_folder(&self.shared, name, true)?)?;
                disk.sync(&self.shared)
            }
            _ => Ok(()),
        }
    }

    pub fn forget_pieces(&self, disk: &Disk) -> io::Result<()> {
        match &self.own {
            Some(own) => disk.remove(own, PIECES.as_bytes()),
            None => Ok(()),
        }
    }

    /// What is left of the version before a restore.
    pub fn outgoing_digests(&self) -> io::Result<Vec<Digest>> {
        let mut digests = Vec::new();
        for folder in self.folders() {
            for name in leftovers(folder)? {
                if !name.ends_with(OUTGOING.as_bytes()) {
                    continue;
                }
                match folder.file(&name).and_then(disk::digest) {
                    Ok(digest) => digests.push(digest),
                    // Whatever it was, it must not keep the person from restoring.
                    Err(error) => log(&format!("version before a restore: {error}")),
                }
            }
        }
        Ok(digests)
    }

    fn folders(&self) -> impl Iterator<Item = &Folder> {
        self.own.iter().chain([&self.shared])
    }
}

/// A save with something left by a restore that did not end.
pub struct Remains {
    pub spot: Spot,
    /// The one of the seal, which only counts next to the save it names.
    pub journal: Option<Journal>,
    /// A world never is: it has a single file.
    pub is_in_pieces: bool,
}

/// What restores left in the folders of a game. What cannot be read is left out, as the
/// list of saves says so.
pub fn remains(root: &Path, game: Game) -> Vec<Remains> {
    let kinds: &[SaveKind] = match game {
        Game::Stardew => &[SaveKind::Farm],
        Game::Terraria => &[SaveKind::Character, SaveKind::World],
    };
    let mut found = Vec::new();
    for kind in kinds {
        if let Err(error) = find_remains(root, *kind, &mut found)
            && error.kind() != io::ErrorKind::NotFound
        {
            log(&format!("leftovers of {kind:?}: {error}"));
        }
    }
    found
}

fn find_remains(root: &Path, kind: SaveKind, found: &mut Vec<Remains>) -> io::Result<()> {
    let shared = discovery::open_kind(root, kind)?;
    if let Some((journal, location)) = read_seal(&shared)
        && location.kind == kind
    {
        found.push(Remains {
            spot: Spot::open(root, &location)?,
            journal: Some(journal),
            is_in_pieces: false,
        });
    }
    for name in shared.names()? {
        let Some(location) = String::from_utf8(name?)
            .ok()
            .and_then(|name| Location::around(kind, &name))
        else {
            continue;
        };
        match remains_of(root, &location) {
            Ok(remains) => found.extend(remains),
            Err(error) => log(&format!("leftovers of {}: {error}", location.id())),
        }
    }
    Ok(())
}

fn remains_of(root: &Path, location: &Location) -> io::Result<Option<Remains>> {
    let spot = Spot::open(root, location)?;
    let Some(own) = &spot.own else {
        return Ok(None);
    };
    let journal = read_seal(own)
        .filter(|(_, sealed)| sealed == location)
        .map(|(journal, _)| journal);
    // Pieces with no save around them are in nobody's way.
    let is_in_pieces = are_pieces(own)? && location.exists_with(spot.parts()?.keys());
    Ok((journal.is_some() || is_in_pieces).then_some(Remains {
        spot,
        journal,
        is_in_pieces,
    }))
}

fn read_seal(folder: &Folder) -> Option<(Journal, Location)> {
    match Journal::read_as(folder, SEAL) {
        Ok(found) => Some(found),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            log(&format!("seal: {error}"));
            None
        }
    }
}

fn sweep_folder(disk: &Disk, folder: &Folder) -> io::Result<()> {
    for name in leftovers(folder)? {
        if name != ENDED.as_bytes() && name != PIECES.as_bytes() {
            disk.remove(folder, &name)?;
        }
    }
    // The last one, as without it the others would mean a save in pieces.
    disk.remove(folder, ENDED.as_bytes())
}

fn are_pieces(own: &Folder) -> io::Result<bool> {
    let names = leftovers(own)?;
    let has = |wanted: &str| names.iter().any(|name| name == wanted.as_bytes());
    let is_half_done = names.iter().any(|name| name != SEAL_DRAFT.as_bytes()) && !has(ENDED);
    Ok(has(PIECES) || is_half_done)
}

fn leftovers(folder: &Folder) -> io::Result<Vec<Vec<u8>>> {
    let mut names = folder.all_names()?.collect::<io::Result<Vec<_>>>()?;
    names.retain(|name| name.starts_with(TEMPORARY.as_bytes()));
    Ok(names)
}

/// The place in the journal, and whether it is the version before or the new one.
fn index_of(name: &[u8]) -> Option<(usize, &'static str)> {
    let name = str::from_utf8(name).ok()?.strip_prefix(TEMPORARY)?;
    [INCOMING, OUTGOING]
        .into_iter()
        .find_map(|end| Some((name.strip_suffix(end)?.parse().ok()?, end)))
}

/// The version about to come in, waiting in the same folder.
pub fn incoming(index: usize) -> String {
    format!("{TEMPORARY}{index}{INCOMING}")
}

/// The version that was there, ready to go back.
pub fn outgoing(index: usize) -> String {
    format!("{TEMPORARY}{index}{OUTGOING}")
}
