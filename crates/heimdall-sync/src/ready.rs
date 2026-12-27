//! Saves copied, checked and compressed ahead of time, each in a folder of its own.
//!
//! Only makes a copy faster. Whatever is missing, cut short, damaged or left by another
//! version of the app counts as not being there, and the usual way goes on.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::parcel::{Leaving, Stored, leave, open_files};
use crate::{hex, pack};

const NOTE: &str = "note.json";
/// Nothing here has this name once whole.
const DRAFT: &str = ".draft";
/// Another version may check a save in another way.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The folder where they are. Only one at a time may add to it; anyone may read it.
#[derive(Clone, Debug)]
pub struct Ready {
    folder: PathBuf,
    /// Copies of another version of the app are good too.
    is_lasting: bool,
}

/// Written last, so that a folder without it is no copy.
#[derive(Serialize, Deserialize)]
struct Note {
    version: String,
    save_id: String,
    fingerprint: String,
    files: Vec<NotedFile>,
}

#[derive(Serialize, Deserialize)]
struct NotedFile {
    name: String,
    size: u64,
    digest: String,
    packed: Option<Packed>,
}

#[derive(Serialize, Deserialize)]
struct Packed {
    size: u64,
    digest: String,
}

/// What is known of a file without working on it again.
pub struct Worked {
    pub digest: String,
    pub packed: Option<Vec<u8>>,
}

impl Ready {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            is_lasting: false,
        }
    }

    /// For what cannot be made again, and is checked again before it is used.
    pub fn lasting(folder: PathBuf) -> Self {
        Self {
            folder,
            is_lasting: true,
        }
    }

    fn folder_of(&self, save_id: &str) -> PathBuf {
        let name = hex::encode(&Sha256::digest(save_id.as_bytes())[..16]);
        self.folder.join(name)
    }

    /// Whether this version was kept. Does not read the files.
    pub fn holds(&self, save_id: &str, fingerprint: &str) -> bool {
        self.read_note(save_id)
            .is_ok_and(|note| note.fingerprint == fingerprint)
    }

    /// Bytes that all of it takes.
    pub fn size(&self) -> u64 {
        let list = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten();
        let files = list(&self.folder).flat_map(|entry| list(&entry.path()));
        let sizes = files.filter_map(|file| Some(file.metadata().ok()?.len()));
        sizes.sum()
    }

    /// Keeps the parcel in `parcel`, already checked, in place of any other version of the
    /// save. The parcel stays where it is.
    pub fn keep(&self, parcel: &Path, save_id: &str, fingerprint: &str) -> io::Result<()> {
        let draft = self.folder.join(DRAFT);
        remove(&draft)?;
        let result = fill(&draft, parcel, save_id, fingerprint).and_then(|()| {
            let folder = self.folder_of(save_id);
            remove(&folder)?;
            fs::rename(&draft, folder)
        });
        if result.is_err() {
            remove(&draft).ok();
        }
        result
    }

    /// Deletes every save that `is_wanted` refuses, and what was cut short. Goes on after
    /// a failure, which the next call finds again.
    pub fn retain(&self, is_wanted: impl Fn(&str) -> bool) -> io::Result<()> {
        let entries = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        let mut result = Ok(());
        for entry in entries {
            let folder = entry?.path();
            let is_kept = self.load_note(&folder).is_ok_and(|note| {
                self.folder_of(&note.save_id) == folder && is_wanted(&note.save_id)
            });
            if !is_kept {
                result = remove(&folder).and(result);
            }
        }
        result
    }

    /// The files of this version, whole and as they were kept.
    pub(crate) fn find(&self, save_id: &str, fingerprint: &str) -> Option<Vec<Stored>> {
        let folder = self.folder_of(save_id);
        let note = self.read_note(save_id).ok()?;
        if note.fingerprint != fingerprint {
            return None;
        }
        let files = note.files.into_iter().enumerate();
        let files = files.map(|(index, file)| open(&folder, index, file));
        match files.collect::<io::Result<_>>() {
            Ok(files) => Some(files),
            Err(error) => {
                eprintln!("{save_id}: the copy made ahead is no good: {error}");
                // Or it would never be made again while the save stays the same.
                self.forget(save_id);
                None
            }
        }
    }

    fn load_note(&self, folder: &Path) -> io::Result<Note> {
        let note: Note = serde_json::from_slice(&fs::read(folder.join(NOTE))?)?;
        if self.is_lasting || note.version == VERSION {
            Ok(note)
        } else {
            Err(io::Error::other("of another version of the app"))
        }
    }

    fn read_note(&self, save_id: &str) -> io::Result<Note> {
        let note = self.load_note(&self.folder_of(save_id))?;
        if note.save_id == save_id {
            Ok(note)
        } else {
            Err(io::Error::other("of another save"))
        }
    }

    pub(crate) fn forget(&self, save_id: &str) {
        if let Err(error) = remove(&self.folder_of(save_id)) {
            eprintln!("{save_id}: the old copy made ahead stays: {error}");
        }
    }
}

fn whole_name(index: usize) -> String {
    index.to_string()
}

fn packed_name(index: usize) -> String {
    format!("{index}.packed")
}

fn fill(draft: &Path, parcel: &Path, save_id: &str, fingerprint: &str) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(draft)?;
    let mut files = Vec::new();
    for (index, leaving) in leave(open_files(parcel)?)?.into_iter().enumerate() {
        let mut from = File::open(parcel.join(&leaving.info.name))?;
        let mut copy = File::create_new(draft.join(whole_name(index)))?;
        io::copy(&mut from, &mut copy)?;
        let Leaving { info, packed, .. } = leaving;
        let packed = match packed {
            Some(content) => {
                fs::write(draft.join(packed_name(index)), &content)?;
                let (size, digest) = (content.len() as u64, pack::digest(&content));
                Some(Packed { size, digest })
            }
            None => None,
        };
        files.push(NotedFile {
            name: info.name,
            size: info.size,
            digest: info.digest,
            packed,
        });
    }
    let note = Note {
        version: VERSION.into(),
        save_id: save_id.into(),
        fingerprint: fingerprint.into(),
        files,
    };
    // Nothing is flushed to the disk: what a power cut loses does not match its digest.
    fs::write(draft.join(NOTE), serde_json::to_vec(&note)?)
}

fn open(folder: &Path, index: usize, noted: NotedFile) -> io::Result<Stored> {
    let NotedFile {
        name,
        size,
        digest,
        packed,
    } = noted;
    let differs = || io::Error::other(format!("{name} is not as it was kept"));
    let file = File::open(folder.join(whole_name(index)))?;
    if file.metadata()?.len() != size || Stored::digest(&file, size)? != digest {
        return Err(differs());
    }
    let packed = match packed {
        Some(noted) => {
            let content = fs::read(folder.join(packed_name(index)))?;
            if content.len() as u64 != noted.size || pack::digest(&content) != noted.digest {
                return Err(differs());
            }
            Some(content)
        }
        None => None,
    };
    Ok(Stored {
        name,
        size,
        file: Arc::new(file),
        known: Some(Worked { digest, packed }),
    })
}

fn remove(path: &Path) -> io::Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
