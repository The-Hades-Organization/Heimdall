//! Read-only access to folders, without following symbolic links.
//!
//! Each step opens relative to the previous folder's descriptor, so swapping a
//! folder for a link mid-read cannot lead the privileged process elsewhere.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;

use rustix::fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, Stat, fstat, openat, statat};

const OPEN_FOLDER: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC);

pub struct Folder(OwnedFd);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
    /// Symbolic links, devices and the like, which are never opened.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub kind: EntryKind,
    pub size: u64,
    /// Milliseconds since 1970.
    pub saved_at: u64,
}

impl Folder {
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self(openat(CWD, path, OPEN_FOLDER, Mode::empty())?))
    }

    pub fn subfolder(&self, name: &[u8]) -> io::Result<Self> {
        let flags = OPEN_FOLDER | OFlags::NOFOLLOW;
        Ok(Self(openat(&self.0, name, flags, Mode::empty())?))
    }

    /// Names inside the folder, except hidden ones: no save starts with a dot, and
    /// Android uses such names for pending and trashed files.
    pub fn names(&self) -> io::Result<impl Iterator<Item = io::Result<Vec<u8>>>> {
        Ok(self
            .all_names()?
            .filter(|name| !matches!(name, Ok(name) if name.starts_with(b"."))))
    }

    pub fn all_names(&self) -> io::Result<impl Iterator<Item = io::Result<Vec<u8>>>> {
        let names = Dir::read_from(&self.0)?.filter_map(|entry| match entry {
            Ok(e) => {
                let name = e.file_name().to_bytes();
                (name != b"." && name != b"..").then(|| Ok(name.to_vec()))
            }
            Err(error) => Some(Err(error.into())),
        });
        Ok(names)
    }

    /// `None` when it does not exist.
    pub fn metadata(&self, name: &[u8]) -> io::Result<Option<Metadata>> {
        match statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => Ok(Some(Metadata::from_stat(&stat))),
            Err(rustix::io::Errno::NOENT) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn file(&self, name: &[u8]) -> io::Result<File> {
        // NONBLOCK: opening a FIFO put in the file's place would hang the read.
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let fd = openat(&self.0, name, flags, Mode::empty())?;
        if Metadata::from_stat(&fstat(&fd)?).kind != EntryKind::File {
            return Err(io::Error::other("not a regular file"));
        }
        Ok(File::from(fd))
    }
}

impl AsFd for Folder {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl Metadata {
    fn from_stat(stat: &Stat) -> Self {
        let kind = match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => EntryKind::File,
            FileType::Directory => EntryKind::Folder,
            _ => EntryKind::Other,
        };
        // i128: these fields have different types on desktop Linux and Android.
        let milliseconds =
            i128::from(stat.st_mtime) * 1000 + i128::from(stat.st_mtime_nsec) / 1_000_000;
        Self {
            kind,
            size: u64::try_from(i128::from(stat.st_size)).unwrap_or(0),
            // Dates before 1970 do not fit the contract.
            saved_at: u64::try_from(milliseconds).unwrap_or(0),
        }
    }
}
