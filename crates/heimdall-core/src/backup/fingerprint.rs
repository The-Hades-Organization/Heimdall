//! Identifies the exact content of a save, the same way on every phone.

use std::io;
use std::path::Path;

use heimdall_types::Save;

use super::disk;
use super::failure::{Failure, Result};
use super::records::StoredFile;
use super::spot::Spot;
use crate::saves::location::{Location, Part};

/// Changing anything below makes two versions of Heimdall see every save as
/// different, so it must come with a new number.
const FORMAT: &str = "heimdall save 1";

/// The version in place that a replacement was decided against.
#[derive(Clone, Copy)]
pub enum Expected<'a> {
    Anything,
    /// `None` for no save at all.
    Exactly(Option<&'a str>),
}

impl Expected<'_> {
    pub fn check(self, found: impl FnOnce() -> Result<Option<String>>) -> Result<()> {
        match self {
            Self::Anything => Ok(()),
            Self::Exactly(expected) if found()?.as_deref() == expected => Ok(()),
            Self::Exactly(_) => Err(Failure::SaveChanged),
        }
    }
}

/// The order of `files` does not matter.
pub fn of(location: &Location, files: &[StoredFile]) -> io::Result<String> {
    let mut files: Vec<_> = files.iter().collect();
    files.sort_by(|a, b| a.part.cmp(&b.part));

    let mut data = Vec::new();
    // The length in front keeps one field from passing for the next.
    let mut put = |field: &str| {
        data.extend((field.len() as u64).to_be_bytes());
        data.extend(field.as_bytes());
    };
    put(FORMAT);
    put(&location.id());
    for StoredFile { part, digest } in files {
        let (role, name) = match part {
            Part::Inside(path) => ("file", path.as_str()),
            Part::Map(name) => ("map", name.as_str()),
            Part::Summary => ("summary", ""),
            Part::Main => ("main", ""),
        };
        put(role);
        put(name);
        put(&digest.size.to_string());
        put(&digest.sha256);
    }
    Ok(disk::digest(&data[..])?.sha256)
}

/// `None` when there is no save, by the same rule as the listing.
pub fn in_place(spot: &Spot) -> Result<Option<String>> {
    let before = spot.parts()?;
    if !spot.location.exists_with(before.keys()) {
        return Ok(None);
    }
    let mut files = Vec::new();
    for part in before.keys() {
        let digest = spot.digest(part)?.ok_or(Failure::SaveChanged)?;
        let part = part.clone();
        files.push(StoredFile { part, digest });
    }
    if spot.parts()? != before {
        return Err(Failure::SaveChanged);
    }
    Ok(Some(of(&spot.location, &files)?))
}

/// `None` when some file could not be read, or when `save` is no longer what is
/// there.
pub fn of_listed(root: &Path, save: &Save) -> Option<String> {
    let spot = Spot::open(root, &Location::parse(&save.id)?).ok()?;
    let fingerprint = in_place(&spot).ok()??;
    (spot.read().as_ref() == Some(save)).then_some(fingerprint)
}
