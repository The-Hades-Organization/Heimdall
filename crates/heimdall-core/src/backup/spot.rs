//! A save's place on the phone, open for reading and replacing.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;

use heimdall_types::{Save, SaveKind};

use super::disk::{self, Digest, Disk};
use crate::saves::discovery;
use crate::saves::folder::{EntryKind, Folder, Metadata};
use crate::saves::location::{Location, Part, is_game_copy};

/// Hidden, so neither the listing nor the games take these files for saves.
const TEMPORARY: &str = ".heimdall-";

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
        for folder in self.folders() {
            for name in folder.all_names()?.collect::<io::Result<Vec<_>>>()? {
                if name.starts_with(TEMPORARY.as_bytes()) {
                    disk.remove(folder, &name)?;
                }
            }
        }
        Ok(())
    }

    fn folders(&self) -> impl Iterator<Item = &Folder> {
        self.own.iter().chain([&self.shared])
    }
}

/// The version about to come in, waiting in the same folder.
pub fn incoming(index: usize) -> String {
    format!("{TEMPORARY}{index}.new")
}

/// Says there was no file to go back to. Only a restore can leave it in the
/// game's folder, while anyone can write a journal that claims the same.
pub fn absent(index: usize) -> String {
    format!("{TEMPORARY}{index}.none")
}

/// The version that was there, ready to go back.
pub fn outgoing(index: usize) -> String {
    format!("{TEMPORARY}{index}.old")
}
