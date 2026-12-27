//! Every change to the disk goes through here, so tests can stop at any of them.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::time::SystemTime;

use rustix::fs::{
    AtFlags, Mode, OFlags, fchmod, fstat, fsync, mkdirat, openat, renameat, unlinkat,
};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::saves::folder::{EntryKind, Folder};

/// Levels removed inside a folder. Heimdall itself never nests.
const MAX_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Create,
    Write,
    Sync,
    /// About to look at what was done.
    Check,
    Rename,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Digest {
    pub size: u64,
    pub sha256: String,
}

/// How a copy should look once written.
#[derive(Clone, Copy, Default)]
pub struct Look {
    /// Open to every user, whatever the umask: the game runs as another one.
    pub shared: bool,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Copy)]
pub struct Disk<'a> {
    pub before: &'a dyn Fn(Step) -> io::Result<()>,
}

impl Disk<'_> {
    /// Writes `name` in `to`, on disk and read back. What it returns describes both
    /// sides. Reads at most `limit` bytes.
    pub fn copy(
        &self,
        from: impl Read,
        limit: u64,
        to: &Folder,
        name: &str,
        look: Look,
    ) -> io::Result<Digest> {
        self.remove(to, name.as_bytes())?;
        (self.before)(Step::Create)?;
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut file = File::from(openat(to, name, flags, Mode::from_raw_mode(0o666))?);
        (self.before)(Step::Write)?;
        let written = pump(from.take(limit), &mut file)?;
        if look.shared {
            fchmod(&file, Mode::from_raw_mode(0o666))?;
        }
        if let Some(modified) = look.modified {
            file.set_modified(modified)?;
        }
        (self.before)(Step::Sync)?;
        file.sync_all()?;
        drop(file);
        (self.before)(Step::Check)?;
        let copy = to.file(name.as_bytes())?;
        if look.shared {
            require_shared(&copy)?;
        }
        if digest(copy)? == written {
            Ok(written)
        } else {
            Err(io::Error::other("the copy does not match what was written"))
        }
    }

    pub fn make_folder(&self, parent: &Folder, name: &str, shared: bool) -> io::Result<Folder> {
        (self.before)(Step::Create)?;
        mkdirat(parent, name, Mode::from_raw_mode(0o777))?;
        let folder = parent.subfolder(name.as_bytes())?;
        if shared && let Err(error) = self.share_folder(&folder) {
            // Left behind, the next restore would take it as the game's own.
            self.remove_empty_folder(parent, name.as_bytes()).ok();
            return Err(error);
        }
        Ok(folder)
    }

    fn share_folder(&self, folder: &Folder) -> io::Result<()> {
        // Android gives the files inside the right group through the set-group-ID bit.
        let special = mode_of(folder)? & Mode::from_raw_mode(0o7000);
        fchmod(folder, special | Mode::from_raw_mode(0o777))?;
        (self.before)(Step::Check)?;
        require_shared(folder)
    }

    /// Replaces `to` if it exists.
    pub fn rename(&self, folder: &Folder, from: &str, to: &str) -> io::Result<()> {
        self.move_to(folder, from, folder, to)
    }

    /// The same, between two folders of the same storage.
    pub fn move_to(&self, from: &Folder, old: &str, to: &Folder, new: &str) -> io::Result<()> {
        (self.before)(Step::Rename)?;
        Ok(renameat(from, old, to, new)?)
    }

    pub fn sync(&self, folder: &Folder) -> io::Result<()> {
        (self.before)(Step::Sync)?;
        match fsync(folder) {
            // Not every emulated storage can sync a folder.
            Ok(()) | Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// Fine if it does not exist.
    pub fn remove(&self, folder: &Folder, name: &[u8]) -> io::Result<()> {
        self.remove_up_to(folder, name, MAX_DEPTH)
    }

    fn remove_up_to(&self, folder: &Folder, name: &[u8], depth: usize) -> io::Result<()> {
        let Some(metadata) = folder.metadata(name)? else {
            return Ok(());
        };
        if metadata.kind != EntryKind::Folder {
            (self.before)(Step::Remove)?;
            return Ok(unlinkat(folder, name, AtFlags::empty())?);
        }
        let depth = depth
            .checked_sub(1)
            .ok_or_else(|| io::Error::other("too many nested folders"))?;
        let inside = folder.subfolder(name)?;
        for name in inside.all_names()?.collect::<io::Result<Vec<_>>>()? {
            self.remove_up_to(&inside, &name, depth)?;
        }
        self.remove_empty_folder(folder, name)
    }

    pub fn remove_empty_folder(&self, folder: &Folder, name: &[u8]) -> io::Result<()> {
        (self.before)(Step::Remove)?;
        Ok(unlinkat(folder, name, AtFlags::REMOVEDIR)?)
    }
}

fn mode_of(file: impl AsFd) -> io::Result<Mode> {
    Ok(Mode::from_raw_mode(fstat(file)?.st_mode))
}

/// Some storages accept a change of mode and ignore it, and then the game could not
/// open the save.
fn require_shared(file: impl AsFd) -> io::Result<()> {
    if mode_of(file)?.contains(Mode::from_raw_mode(0o666)) {
        Ok(())
    } else {
        Err(io::Error::other(
            "the storage did not open it to every user",
        ))
    }
}

pub fn digest(from: impl Read) -> io::Result<Digest> {
    pump(from, io::sink())
}

fn pump(mut from: impl Read, mut to: impl Write) -> io::Result<Digest> {
    let mut hash = Sha256::new();
    let mut size = 0_u64;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let data = &buffer[..read];
        hash.update(data);
        to.write_all(data)?;
        size += read as u64;
    }
    let sha256 = hash
        .finalize()
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").expect("writing to a String never fails");
            text
        });
    Ok(Digest { size, sha256 })
}
