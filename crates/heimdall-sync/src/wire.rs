//! What the two phones say to each other, and the checks on what arrives.
//!
//! The phone where the person tapped leads: it sends an [`Ask`] and waits for
//! the [`Answer`].

use std::collections::{BTreeSet, HashSet};

use heimdall_types::{Catalog, Game, Save};
use serde::{Deserialize, Serialize};

use crate::ledger::{Record, Records};
use crate::secure::{Fault, Wire};
use crate::view::game_of;

/// Of the messages below. Phones with different ones do not sync.
pub const VERSION: u32 = 1;

const MAX_SAVES: usize = 5000;
const MAX_RECORDS: usize = 20_000;
const MAX_ID: usize = 512;
const MAX_SAVE_NAME: usize = 4096;
const MAX_PHONE_NAME: usize = 64;
const MAX_MESSAGE: usize = 600;
const MAX_FINGERPRINT: usize = 128;
/// Of the numbers that JavaScript represents exactly.
const MAX_NUMBER: u64 = (1 << 53) - 1;

const MAX_FILES: usize = 4096;
const MAX_FILE_NAME: usize = 255;
/// Far above any real save, which has at most tens of megabytes.
const MAX_PARCEL: u64 = 512 * 1024 * 1024;

/// Opens every connection, from both sides. Its shape can never change.
#[derive(Debug, Serialize, Deserialize)]
pub struct Hello {
    pub version: u32,
    pub name: String,
    /// Where it listens. Zero if it does not.
    pub port: u16,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Ask {
    /// Waits for the turn, and then for the catalog.
    Begin,
    /// Both have the versions in `synced`, and neither has the saves in `gone`.
    Agree {
        synced: Records,
        gone: BTreeSet<String>,
    },
    /// The files follow once the answer is `Ready`.
    Push(Push),
    /// The answer `Offer` is followed by `Ready`, the files and `Received`, or
    /// just by `Received` if they are not wanted after all.
    Pull {
        save_id: String,
        record: Record,
    },
    Ready,
    Received {
        installed: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Push {
    pub save_id: String,
    pub name: String,
    /// What the destination had when compared.
    pub expected: Option<String>,
    pub record: Record,
    pub files: Vec<FileInfo>,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Answer {
    Granted,
    Busy,
    Catalog {
        catalog: Catalog,
        records: Records,
    },
    Ready,
    Offer {
        files: Vec<FileInfo>,
    },
    Done,
    /// The reason, for the person to read.
    Refused(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub size: u64,
}

/// One line without control characters.
fn clean(text: &str, limit: usize) -> String {
    text.split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

pub fn clean_name(name: &str) -> String {
    let name = clean(name, MAX_PHONE_NAME);
    if name.is_empty() {
        "Android".into()
    } else {
        name
    }
}

pub fn clean_message(message: &str) -> String {
    clean(message, MAX_MESSAGE)
}

pub fn check_catalog(catalog: &Catalog) -> Wire<()> {
    let mut ids = HashSet::new();
    let is_valid = catalog.versions.len() <= MAX_SAVES
        && catalog.complete.len() <= Game::ALL.len()
        && catalog.unread.len() <= Game::ALL.len()
        && catalog.versions.iter().all(|version| {
            ids.insert(version.save.id.as_str())
                && is_valid_save(&version.save)
                && version.fingerprint.as_deref().is_none_or(is_fingerprint)
        });
    require(is_valid, "catalog")
}

fn is_valid_save(save: &Save) -> bool {
    is_save_id(&save.id)
        && game_of(&save.id) == Some(save.game)
        && save.name.len() <= MAX_SAVE_NAME
        && save.saved_at.max(save.size) <= MAX_NUMBER
}

pub fn check_records(records: &Records) -> Wire<()> {
    let is_valid = records.len() <= MAX_RECORDS
        && records
            .iter()
            .all(|(save_id, record)| is_save_id(save_id) && is_record(record));
    require(is_valid, "records")
}

pub fn check_push(push: &Push) -> Wire<()> {
    let is_valid = is_save_id(&push.save_id)
        && push.name.len() <= MAX_SAVE_NAME
        && is_record(&push.record)
        && push.expected.as_deref().is_none_or(is_fingerprint);
    require(is_valid, "push")?;
    check_files(&push.files)
}

/// Before anything is created: the names become files in the inbox.
pub fn check_files(files: &[FileInfo]) -> Wire<()> {
    let mut names = HashSet::new();
    let mut total = 0_u64;
    let is_valid = (1..=MAX_FILES).contains(&files.len())
        && files.iter().all(|file| {
            total = total.saturating_add(file.size);
            // The shared storage of Android ignores case.
            is_plain_name(&file.name) && names.insert(file.name.to_lowercase())
        })
        && total <= MAX_PARCEL;
    require(is_valid, "files")
}

/// A single visible name, safe to join to a folder.
pub fn is_plain_name(name: &str) -> bool {
    (1..=MAX_FILE_NAME).contains(&name.len())
        && !name.starts_with('.')
        && !name.contains(|c: char| c == '/' || c == '\\' || c.is_control())
}

fn is_save_id(id: &str) -> bool {
    id.len() <= MAX_ID && !id.contains(char::is_control) && game_of(id).is_some()
}

fn is_fingerprint(fingerprint: &str) -> bool {
    (1..=MAX_FINGERPRINT).contains(&fingerprint.len())
        && fingerprint.bytes().all(|byte| byte.is_ascii_graphic())
}

pub fn is_record(record: &Record) -> bool {
    is_fingerprint(&record.fingerprint) && record.round <= MAX_NUMBER
}

fn require(is_valid: bool, what: &'static str) -> Wire<()> {
    if is_valid {
        Ok(())
    } else {
        Err(Fault::Garbled(what))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64) -> FileInfo {
        FileInfo {
            name: name.into(),
            size,
        }
    }

    #[test]
    fn only_plain_names_become_files() {
        let long = "a".repeat(256);
        for bad in [
            "", ".", "..", ".hidden", "a/b", "/etc", "..\\a", "a\0", "a\n", &long,
        ] {
            assert!(!is_plain_name(bad), "{bad:?}");
        }
        for good in ["0", "manifest.json", "maçã 1", &long[..255]] {
            assert!(is_plain_name(good), "{good:?}");
        }
    }

    #[test]
    fn a_parcel_has_limits() {
        assert!(check_files(&[file("a", MAX_PARCEL - 1), file("b", 1)]).is_ok());
        for bad in [
            vec![],
            vec![file("a", MAX_PARCEL), file("b", 1)],
            vec![file("a", u64::MAX), file("b", u64::MAX)],
            vec![file("a", 1), file("A", 1)],
            (0..=MAX_FILES).map(|i| file(&i.to_string(), 0)).collect(),
        ] {
            assert!(check_files(&bad).is_err());
        }
    }

    #[test]
    fn text_from_the_other_phone_is_one_short_line() {
        assert_eq!(clean_name("  Galaxy\n\0 da  Ana "), "Galaxy da Ana");
        assert_eq!(clean_name("\n"), "Android");
        assert_eq!(clean_name(&"á".repeat(100)).chars().count(), MAX_PHONE_NAME);
    }
}
