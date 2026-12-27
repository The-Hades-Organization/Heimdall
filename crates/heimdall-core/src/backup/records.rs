//! The files Heimdall writes about the copies. Others can edit the store, so
//! nothing read here is used before being checked.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, Read};
use std::marker::PhantomData;

use heimdall_types::{Backup, Details, Game, Save, Warning};
use serde::de::{DeserializeOwned, Error as _, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use super::disk::{Digest, Disk, Look};
use super::spot::folders_of;
use crate::saves::folder::{EntryKind, Folder};
use crate::saves::location::{Location, Part};

const VERSION: u32 = 1;
const MANIFEST: &str = "manifest.json";
/// The journal of a restore names the files of both versions, and the folders that they
/// need. See [`fits`].
const MAX_RECORD: u64 = 32 * 1024 * 1024;
/// The rest of the journal is for the other version. See [`fits`].
const MAX_MANIFEST: u64 = MAX_RECORD / 3;
/// Of each version, so that a forged record, which may have many tiny ones, does not take
/// the memory of the phone.
const MAX_FILES: usize = 60_000;
const MAX_CHANGES: usize = 2 * MAX_FILES;
/// Far more than the texts read from a save can take, even escaped.
const MAX_SUMMARY: usize = 64 * 1024;
/// Far beyond any real save. Checking a forged one could take hours.
const MAX_CONTENT: u64 = 1024 * 1024 * 1024;
/// Largest integer JSON readers agree on, and far beyond any real date.
const MAX_DATE: u64 = (1 << 53) - 1;

/// A backup's id is the moment it was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BackupId(u64);

impl BackupId {
    pub fn new(milliseconds: u64) -> Option<Self> {
        (milliseconds <= MAX_DATE).then_some(Self(milliseconds))
    }

    /// Accepts only what `Display` writes.
    pub fn parse(text: &str) -> Option<Self> {
        let id = Self::new(text.parse().ok()?)?;
        (id.to_string() == text).then_some(id)
    }

    pub fn next(self) -> Option<Self> {
        Self::new(self.0 + 1)
    }
}

impl std::fmt::Display for BackupId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredFile {
    pub part: Part,
    #[serde(flatten)]
    pub digest: Digest,
}

/// Each file is stored under its position in [`Manifest::stored`].
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    version: u32,
    pub save: Save,
    #[serde(deserialize_with = "at_most::<_, _, MAX_FILES>")]
    pub files: Vec<StoredFile>,
    /// What the game kept next to the files, for an undo to bring back. Stored after them,
    /// and never in what travels: it is not of the version.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "at_most::<_, _, MAX_FILES>"
    )]
    pub fallbacks: Vec<StoredFile>,
    /// The files may be of two versions, mixed by a restore that died halfway.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_pieces: bool,
}

impl Manifest {
    pub fn new(
        save: Save,
        files: Vec<StoredFile>,
        fallbacks: Vec<StoredFile>,
        in_pieces: bool,
    ) -> Self {
        Self {
            version: VERSION,
            save,
            files,
            fallbacks,
            in_pieces,
        }
    }

    pub fn write(&self, disk: &Disk, folder: &Folder, look: Look) -> io::Result<()> {
        write(disk, folder, MANIFEST, self, look, MAX_MANIFEST)
    }

    /// Checks everything but the content of the files.
    pub fn read(folder: &Folder) -> io::Result<(Self, Location)> {
        let manifest: Self = read(folder, MANIFEST, MAX_MANIFEST)?;
        let location = Location::parse(&manifest.save.id).ok_or_else(|| invalid("save id"))?;
        if manifest.version != VERSION
            || manifest.save.kind != location.kind()
            || manifest.save.game != location.game()
            || manifest.save.saved_at.max(manifest.save.size) > MAX_DATE
            || serde_json::to_vec(&manifest.save)?.len() > MAX_SUMMARY
            || manifest.content_size() > MAX_CONTENT
            || !location.exists_with(manifest.files.iter().map(|file| &file.part))
            || !manifest
                .files
                .iter()
                .all(|file| location.allows(&file.part))
            || !manifest
                .fallbacks
                .iter()
                .all(|file| location.is_fallback(&file.part))
            || !are_valid(manifest.stored().map(|file| &file.part), |_| true)
        {
            return Err(invalid("manifest"));
        }
        for (index, file) in manifest.stored().enumerate() {
            let is_whole = folder
                .metadata(index.to_string().as_bytes())?
                .is_some_and(|m| m.kind == EntryKind::File && m.size == file.digest.size);
            if !is_whole {
                return Err(invalid("stored file"));
            }
        }
        Ok((manifest, location))
    }

    /// Every file of the backup, each at its position.
    pub fn stored(&self) -> impl Iterator<Item = &StoredFile> {
        self.files.iter().chain(&self.fallbacks)
    }

    /// Without its main file a save does not open, though its copy is still kept.
    pub fn has_main(&self) -> bool {
        self.files.iter().any(|file| file.part == Part::Main)
    }

    fn content_size(&self) -> u64 {
        let sizes = self.stored().map(|file| file.digest.size);
        sizes.fold(0, u64::saturating_add)
    }

    /// Whether `name` is one of the files of the backup.
    pub fn has_stored(&self, name: &[u8]) -> bool {
        name == MANIFEST.as_bytes() || self.stored_names().any(|own| own.as_bytes() == name)
    }

    fn stored_names(&self) -> impl Iterator<Item = String> {
        (0..self.stored().count()).map(|index| index.to_string())
    }

    /// Deletes the backup's files and nothing else. Without the manifest, which
    /// goes first, it is no longer a backup.
    pub fn remove_stored(&self, disk: &Disk, folder: &Folder) -> io::Result<()> {
        disk.remove(folder, MANIFEST.as_bytes())?;
        self.stored_names()
            .try_for_each(|name| disk.remove(folder, name.as_bytes()))
    }

    pub fn into_backup(self, id: BackupId) -> Backup {
        let mut save = self.save;
        if !save.details.as_ref().is_none_or(is_readable) {
            save.details = None;
            save.warning = Some(Warning::UnknownFormat);
        }
        if self.in_pieces {
            save.warning = Some(Warning::Incomplete);
        }
        Backup {
            id: id.to_string(),
            created_at: id.0,
            save,
        }
    }
}

/// Written before a replacement touches the game's folder and removed after it,
/// so that a process killed halfway can be cleaned up after.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journal {
    version: u32,
    save_id: String,
    pub makes_folder: bool,
    /// Those that the version coming in needs inside the save's own.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "at_most::<_, _, MAX_FILES>"
    )]
    pub makes_inside: Vec<String>,
    #[serde(deserialize_with = "at_most::<_, _, MAX_CHANGES>")]
    pub changes: Vec<Change>,
    /// The version coming in is a copy of a save in pieces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_pieces: bool,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub part: Part,
    pub old: Option<Digest>,
    pub new: Option<Digest>,
}

impl Journal {
    pub fn new(
        location: &Location,
        makes_folder: bool,
        makes_inside: Vec<String>,
        changes: Vec<Change>,
        in_pieces: bool,
    ) -> Self {
        Self {
            version: VERSION,
            save_id: location.id(),
            makes_folder,
            makes_inside,
            changes,
            in_pieces,
        }
    }

    fn name(game: Game) -> String {
        format!(".pending-{}", game.id())
    }

    pub fn write(&self, disk: &Disk, store: &Folder, game: Game) -> io::Result<()> {
        const DRAFT: &str = ".pending-draft";
        self.write_as(disk, store, DRAFT)?;
        disk.rename(store, DRAFT, &Self::name(game))?;
        disk.sync(store)
    }

    pub fn write_as(&self, disk: &Disk, folder: &Folder, name: &str) -> io::Result<()> {
        write(disk, folder, name, self, Look::default(), MAX_RECORD)
    }

    pub fn exists(store: &Folder, game: Game) -> io::Result<bool> {
        Ok(store.metadata(Self::name(game).as_bytes())?.is_some())
    }

    pub fn read(store: &Folder, game: Game) -> io::Result<(Self, Location)> {
        let (journal, location) = Self::read_as(store, &Self::name(game))?;
        if location.game() == game {
            Ok((journal, location))
        } else {
            Err(invalid("journal"))
        }
    }

    pub fn read_as(folder: &Folder, name: &str) -> io::Result<(Self, Location)> {
        let journal: Self = read(folder, name, MAX_RECORD)?;
        let location = Location::parse(&journal.save_id).ok_or_else(|| invalid("save id"))?;
        if journal.version != VERSION
            || !are_valid(journal.parts(), |part| {
                location.allows(part) || location.is_fallback(part)
            })
            || !journal.makes_only_its_folders()
        {
            return Err(invalid("journal"));
        }
        Ok((journal, location))
    }

    pub fn parts(&self) -> impl Iterator<Item = &Part> {
        self.changes.iter().map(|change| &change.part)
    }

    /// Undoing removes these, so they must be of the files of the save.
    fn makes_only_its_folders(&self) -> bool {
        let folders: BTreeSet<_> = self.parts().flat_map(folders_of).collect();
        let mut makes = self.makes_inside.iter();
        makes.all(|folder| folders.contains(folder.as_str()))
    }

    pub fn remove(disk: &Disk, store: &Folder, game: Game) -> io::Result<()> {
        disk.remove(store, Self::name(game).as_bytes())?;
        disk.sync(store)
    }
}

/// The phone's storage ignores case, so names that differ only by it collide.
pub fn are_valid<'a>(
    mut parts: impl Iterator<Item = &'a Part>,
    is_allowed: impl Fn(&Part) -> bool,
) -> bool {
    let mut seen = BTreeSet::new();
    // Each with the one spelling that it may have.
    let mut folders = BTreeMap::new();
    let mut files = BTreeSet::new();
    parts.all(|part| {
        // First, as it limits what follows.
        if !is_allowed(part) {
            return false;
        }
        let key = match part {
            Part::Map(name) => Part::Map(name.to_lowercase()),
            Part::Inside(path) => {
                files.insert(path.to_lowercase());
                for (end, _) in path.match_indices('/') {
                    let folder = &path[..end];
                    let spelling = folders.entry(folder.to_lowercase()).or_insert(folder);
                    if *spelling != folder {
                        return false;
                    }
                }
                Part::Inside(path.to_lowercase())
            }
            part => part.clone(),
        };
        seen.insert(key)
    }) && !folders.keys().any(|folder| files.contains(folder))
}

/// A single number the screen cannot read would cost it the whole list.
fn is_readable(details: &Details) -> bool {
    match details {
        Details::Farm {
            gold, played_ms, ..
        } => gold.unsigned_abs().max(*played_ms) <= MAX_DATE,
        Details::Character { played_ms, .. } => *played_ms <= MAX_DATE,
        Details::World { .. } => true,
        Details::Region { cities, .. } => cities
            .values()
            .all(|city| city.inhabitants.max(city.times_saved).max(city.played) <= MAX_DATE),
    }
}

/// Whether a restore between a save with these files, by their sizes, and any other that
/// fits too would have room for its journal. A backup that nothing could bring back would
/// be worse than none.
pub fn fits<'a>(
    location: &Location,
    files: impl Iterator<Item = (&'a Part, u64)>,
) -> io::Result<bool> {
    let mut folders = BTreeSet::new();
    let changes = files.map(|(part, size)| {
        folders.extend(folders_of(part).map(str::to_owned));
        let digest = Digest {
            size,
            sha256: "0".repeat(64),
        };
        Change {
            part: part.clone(),
            old: Some(digest.clone()),
            new: Some(digest),
        }
    });
    let changes: Vec<_> = changes.collect();
    if changes.len().max(folders.len()) > MAX_FILES {
        return Ok(false);
    }
    let journal = Journal::new(location, true, folders.into_iter().collect(), changes, true);
    let room = serde_json::to_vec(&journal)?.len() as u64;
    Ok(room <= MAX_MANIFEST)
}

/// Stops at the first one too many, before the memory for the rest is asked for.
fn at_most<'de, D, T, const MOST: usize>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Few<T, const MOST: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const MOST: usize> Visitor<'de> for Few<T, MOST> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a list of at most {MOST}")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Vec<T>, A::Error> {
            let mut found = Vec::new();
            while let Some(item) = list.next_element()? {
                if found.len() == MOST {
                    return Err(A::Error::invalid_length(MOST + 1, &self));
                }
                found.push(item);
            }
            Ok(found)
        }
    }

    deserializer.deserialize_seq(Few::<T, MOST>(PhantomData))
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("invalid {what}"))
}

fn write(
    disk: &Disk,
    folder: &Folder,
    name: &str,
    record: &impl Serialize,
    look: Look,
    most: u64,
) -> io::Result<()> {
    let data = serde_json::to_vec(record)?;
    if data.len() as u64 > most {
        return Err(invalid("record size"));
    }
    disk.copy(&data[..], most, folder, name, look)?;
    Ok(())
}

fn read<T: DeserializeOwned>(folder: &Folder, name: &str, most: u64) -> io::Result<T> {
    let mut data = Vec::new();
    folder
        .file(name.as_bytes())?
        .take(most + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > most {
        return Err(invalid("record size"));
    }
    Ok(serde_json::from_slice(&data)?)
}

#[cfg(test)]
mod tests {
    use heimdall_types::games::Limits;

    use super::*;

    fn journal(count: usize, length: usize) -> (Location, Journal) {
        let location = Location::parse("invented/profile/save").unwrap();
        let digest = Digest {
            size: Limits::MOST.bytes,
            sha256: "f".repeat(64),
        };
        let mut folders = Vec::new();
        // The two versions have nothing in common.
        let changes = (0..2 * count).map(|number| {
            let folder = format!("slots/{number:0>width$}", width = length / 2);
            let part = Part::Inside(format!(
                "{folder}/{number:0>width$}.sav",
                width = length / 2
            ));
            folders.push(folder);
            let is_new = number % 2 == 0;
            Change {
                part,
                old: (!is_new).then(|| digest.clone()),
                new: is_new.then(|| digest.clone()),
            }
        });
        let changes = changes.collect();
        let journal = Journal::new(&location, true, folders, changes, true);
        (location, journal)
    }

    fn half_fits((location, journal): &(Location, Journal)) -> bool {
        let coming = journal.changes.iter().filter(|change| change.new.is_some());
        let files = coming.map(|change| (&change.part, Limits::MOST.bytes));
        fits(location, files).unwrap()
    }

    #[test]
    fn whatever_fits_can_be_written_down_with_another_as_large() {
        // Every save inside the limits, with the longest names that a disk takes.
        for length in [400, 500] {
            let largest = journal(Limits::MOST.files, length);
            assert!(half_fits(&largest), "{length}");
            let room = serde_json::to_vec(&largest.1).unwrap().len() as u64;
            assert!(room > 1024 * 1024 && room <= MAX_RECORD, "{length}: {room}");
        }
        assert!(!half_fits(&journal(3 * Limits::MOST.files, 500)));
        assert!(!half_fits(&journal(MAX_FILES + 1, 4)));
    }

    /// Many tiny things in few bytes, which take much more in memory.
    #[test]
    fn a_forged_record_stops_at_the_first_one_too_many() {
        let list = |item: &str, count: usize| vec![item; count].join(",");
        let journal = |changes: usize, folders: usize| {
            let changes = list(r#"{"part":"main","old":null,"new":null}"#, changes);
            let folders = list(r#""""#, folders);
            let text = format!(
                r#"{{"version":1,"saveId":"","makesFolder":false,"makesInside":[{folders}],"changes":[{changes}]}}"#
            );
            serde_json::from_str::<Journal>(&text)
        };
        assert!(journal(MAX_CHANGES, MAX_FILES).is_ok());
        for forged in [journal(MAX_CHANGES + 1, 0), journal(0, MAX_FILES + 1)] {
            let error = forged.unwrap_err().to_string();
            assert!(error.contains("a list of at most"), "{error}");
        }
    }
}
