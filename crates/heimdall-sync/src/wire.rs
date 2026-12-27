//! What the two phones say to each other, and the checks on what arrives.
//!
//! The phone where the person tapped leads: it sends an [`Ask`] and waits for
//! the [`Answer`].

use std::collections::{BTreeSet, HashSet};

use heimdall_types::{Catalog, Game, Save, Version};
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};

use crate::ledger::{Record, Records};
use crate::pack::{BLOCK, MAX_WORKED};
use crate::secure::{Fault, Wire};

/// Of the messages below. Phones with different ones do not sync.
pub const VERSION: u32 = 3;

const MAX_SAVES: usize = 5000;
const MAX_RECORDS: usize = 20_000;
const MAX_ID: usize = 512;
const MAX_SAVE_NAME: usize = 4096;
const MAX_PHONE_NAME: usize = 64;
const MAX_MESSAGE: usize = 600;
const MAX_FINGERPRINT: usize = 128;
/// Of the numbers that JavaScript represents exactly.
const MAX_NUMBER: u64 = (1 << 53) - 1;

const MAX_GAME: usize = 64;

const DIGEST: usize = 64;

const MAX_FILES: usize = 4096;
const MAX_FILE_NAME: usize = 255;
/// Far above any real save, which has at most tens of megabytes.
const MAX_PARCEL: u64 = 512 * 1024 * 1024;

/// Opens every connection, from both sides. Its shape can never change, but for fields
/// that whoever does not know them ignores.
#[derive(Debug, Serialize, Deserialize)]
pub struct Hello {
    pub version: u32,
    pub name: String,
    /// Where it listens. Zero if it does not.
    pub port: u16,
    /// Ids of the games that this phone knows. `None` for the first two alone, as said
    /// by every version before there were others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub games: Option<Vec<String>>,
}

impl Hello {
    pub fn new(name: &str, port: u16) -> Self {
        Self::with_games(name, port, &Game::ALL)
    }

    fn with_games(name: &str, port: u16, games: &[Game]) -> Self {
        let ids = || games.iter().map(|game| game.id().to_owned()).collect();
        Self {
            version: VERSION,
            name: clean_name(name),
            port,
            games: (games != Game::FIRST).then(ids),
        }
    }

    /// A phone that does not know a game takes a message about it for a broken one, and
    /// then nothing syncs. So no other phone hears of a game that it did not say it knows.
    pub fn knows(&self, game: Game) -> bool {
        match &self.games {
            Some(games) => games.iter().any(|id| id == game.id()),
            None => Game::FIRST.contains(&game),
        }
    }

    /// Only what whoever said this can hear.
    pub fn filter(&self, catalog: &mut Catalog, records: &mut Records) {
        catalog.versions.retain(|v| self.knows(v.save.game));
        catalog.untouched.retain(|v| self.knows(v.save.game));
        catalog.complete.retain(|game| self.knows(*game));
        catalog.unread.retain(|game| self.knows(*game));
        records.retain(|id, _| Game::of_save(id).is_some_and(|game| self.knows(game)));
    }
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
    Ready {
        bases: Vec<Base>,
    },
    /// What arrived does not match what was announced: all of it again, as it is.
    Again,
    Received {
        installed: bool,
    },
    /// Comes instead of `Begin`, as many times as needed. Answered as a push without
    /// bases, and nothing is installed.
    Deliver(Delivery),
}

/// A version to wait on the other phone for the person to look.
#[derive(Debug, Serialize, Deserialize)]
pub struct Delivery {
    pub version: Version,
    /// What both had in common, as far as the sender knows.
    pub record: Option<Record>,
    pub files: Vec<FileInfo>,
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
        #[serde(deserialize_with = "known_catalog")]
        catalog: Catalog,
        #[serde(deserialize_with = "known_records")]
        records: Records,
    },
    Ready {
        bases: Vec<Base>,
    },
    /// As in [`Ask::Again`].
    Again,
    Offer {
        files: Vec<FileInfo>,
    },
    Done,
    /// The reason, for the person to read.
    Refused(String),
    /// Only for a delivery: refused, and may work another time.
    Later(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub size: u64,
    /// Once compressed. The same as `size` if that does not make it smaller.
    pub packed: u64,
    /// SHA-256 of the content, in hexadecimal.
    pub digest: String,
}

/// A file of the version that the receiving phone has, to send only what changed.
/// The marks of its blocks follow the message, as data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Base {
    pub name: String,
    pub blocks: u32,
}

/// How one file goes. The message with all of them, in the order they were announced,
/// comes right before the data; an empty one says that the sender gave up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub way: Way,
    /// Bytes to come.
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Way {
    Whole,
    Compressed,
    Delta,
}

/// Something about a game of a newer Heimdall, which is no reason to refuse the rest. One
/// about a known game that does not make sense is.
#[derive(Deserialize)]
#[serde(untagged)]
enum Heard<T, F> {
    Known(T),
    Foreign(F),
}

#[derive(Deserialize)]
struct ForeignVersion {
    #[expect(dead_code)]
    save: ForeignSave,
}

#[derive(Deserialize)]
struct ForeignSave {
    #[expect(dead_code)]
    game: ForeignGame,
}

struct ForeignGame;

impl<'de> Deserialize<'de> for ForeignGame {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if is_foreign(&String::deserialize(deserializer)?) {
            Ok(Self)
        } else {
            Err(D::Error::custom("not a game"))
        }
    }
}

fn is_foreign(game: &str) -> bool {
    (1..=MAX_GAME).contains(&game.len())
        && game.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && Game::from_id(game).is_none()
}

fn known<T, F>(heard: Vec<Heard<T, F>>) -> Vec<T> {
    let known = heard.into_iter().filter_map(|heard| match heard {
        Heard::Known(known) => Some(known),
        Heard::Foreign(_) => None,
    });
    known.collect()
}

fn known_catalog<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Catalog, D::Error> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Whole {
        versions: Vec<Heard<Version, ForeignVersion>>,
        complete: Vec<Heard<Game, ForeignGame>>,
        unread: Vec<Heard<Game, ForeignGame>>,
        untouched: Vec<Heard<Version, ForeignVersion>>,
    }
    let whole = Whole::deserialize(deserializer)?;
    Ok(Catalog {
        versions: known(whole.versions),
        complete: known(whole.complete),
        unread: known(whole.unread),
        untouched: known(whole.untouched),
    })
}

fn known_records<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Records, D::Error> {
    let mut records = Records::deserialize(deserializer)?;
    records.retain(|id, _| !id.split_once('/').is_some_and(|(game, _)| is_foreign(game)));
    Ok(records)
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
    let is_valid = catalog.versions.len() + catalog.untouched.len() <= MAX_SAVES
        && catalog.complete.len() <= Game::ALL.len()
        && catalog.unread.len() <= Game::ALL.len()
        && catalog
            .versions
            .iter()
            .chain(&catalog.untouched)
            .all(|version| {
                ids.insert(version.save.id.as_str())
                    && is_valid_save(&version.save)
                    && version.fingerprint.as_deref().is_none_or(is_fingerprint)
            });
    require(is_valid, "catalog")
}

fn is_valid_save(save: &Save) -> bool {
    is_save_id(&save.id)
        && Game::of_save(&save.id) == Some(save.game)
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

/// Returns the fingerprint, which has to be there.
pub fn check_delivery(delivery: &Delivery) -> Wire<&str> {
    let Delivery {
        version,
        record,
        files,
    } = delivery;
    let fingerprint = version.fingerprint.as_deref().unwrap_or_default();
    let is_valid = is_valid_save(&version.save)
        && is_fingerprint(fingerprint)
        && record.as_ref().is_none_or(is_record);
    require(is_valid, "delivery")?;
    check_files(files)?;
    Ok(fingerprint)
}

/// Before anything is created: the names become files in the inbox.
pub fn check_files(files: &[FileInfo]) -> Wire<()> {
    let mut names = HashSet::new();
    let (mut total, mut worked) = (0_u64, 0_u64);
    let is_valid = (1..=MAX_FILES).contains(&files.len())
        && files.iter().all(|file| {
            total = total.saturating_add(file.size);
            if file.packed < file.size {
                worked = worked.saturating_add(file.size);
            }
            // The shared storage of Android ignores case.
            is_plain_name(&file.name)
                && names.insert(file.name.to_lowercase())
                && file.packed <= file.size
                && is_digest(&file.digest)
        })
        && total <= MAX_PARCEL
        && worked <= MAX_WORKED;
    require(is_valid, "files")
}

/// `files` are the ones this phone announced.
pub fn check_bases(bases: &[Base], files: &[FileInfo]) -> Wire<()> {
    let mut names = HashSet::new();
    let mut blocks = 0_u64;
    let is_valid = bases.iter().all(|base| {
        blocks += u64::from(base.blocks);
        base.blocks > 0
            && names.insert(base.name.as_str())
            && files
                .iter()
                .any(|file| file.name == base.name && file.packed < file.size)
    }) && blocks <= MAX_WORKED / BLOCK as u64;
    require(is_valid, "bases")
}

/// `files` were already checked, and `bases` are the ones this phone offered.
pub fn check_parts(parts: &[Part], files: &[FileInfo], bases: &[Base]) -> Wire<()> {
    let is_valid = parts.len() == files.len()
        && parts.iter().zip(files).all(|(part, file)| match part.way {
            Way::Whole => part.size == file.size,
            Way::Compressed => part.size == file.packed && file.packed < file.size,
            Way::Delta => {
                part.size < file.packed && bases.iter().any(|base| base.name == file.name)
            }
        });
    require(is_valid, "parts")
}

fn is_digest(digest: &str) -> bool {
    let is_digit = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    digest.len() == DIGEST && digest.bytes().all(is_digit)
}

/// A single visible name, safe to join to a folder.
pub fn is_plain_name(name: &str) -> bool {
    (1..=MAX_FILE_NAME).contains(&name.len())
        && !name.starts_with('.')
        && !name.contains(|c: char| c == '/' || c == '\\' || c.is_control())
}

fn is_save_id(id: &str) -> bool {
    id.len() <= MAX_ID && !id.contains(char::is_control) && Game::of_save(id).is_some()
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
            packed: size,
            digest: "0".repeat(DIGEST),
        }
    }

    fn part(way: Way, size: u64) -> Part {
        Part { way, size }
    }

    #[test]
    fn the_first_games_are_said_as_before_and_others_only_to_who_knows_them() {
        let first = Hello::with_games("Ana", 7, &Game::FIRST);
        let json = serde_json::to_string(&first).unwrap();
        assert_eq!(json, r#"{"version":3,"name":"Ana","port":7}"#);
        let older: Hello = serde_json::from_str(&json).unwrap();
        let newer = Hello::with_games("Bia", 7, &Game::ALL);
        let json = serde_json::to_string(&newer).unwrap();
        assert!(json.ends_with(r#""games":["stardew","terraria","theotown","invented"]}"#));
        // The shape that 3.0.0 reads.
        #[derive(Deserialize)]
        struct Older {
            version: u32,
        }
        assert_eq!(
            serde_json::from_str::<Older>(&json).unwrap().version,
            VERSION
        );
        for game in Game::FIRST {
            assert!(older.knows(game) && newer.knows(game));
        }
        assert!(newer.knows(Game::Invented) && !older.knows(Game::Invented));
    }

    #[test]
    fn games_of_a_newer_heimdall_are_ignored_and_nonsense_is_not() {
        let version = |id: &str, game: &str, kind: &str| {
            format!(
                r#"{{"save":{{"id":"{id}","game":"{game}","kind":"{kind}","name":"x","savedAt":1,"size":1,"details":null,"warning":null}},"fingerprint":"aa"}}"#
            )
        };
        let read = |versions: &[String], games: &str, records: &str| {
            let versions = versions.join(",");
            let json = format!(
                r#"{{"Catalog":{{"catalog":{{"versions":[{versions}],"complete":{games},"unread":[]}},"records":{records}}}}}"#
            );
            match serde_json::from_str(&json) {
                Ok(Answer::Catalog { catalog, records })
                    if check_catalog(&catalog).is_ok() && check_records(&records).is_ok() =>
                {
                    Some((catalog, records))
                }
                _ => None,
            }
        };
        let world = version("terraria/Worlds/a.wld", "terraria", "world");
        let later = version("later/any/a", "later", "something");
        let record = r#"{"fingerprint":"aa","round":1}"#;
        let records = format!(r#"{{"later/any/a":{record},"terraria/Worlds/a.wld":{record}}}"#);
        let games = r#"["later","terraria"]"#;
        let (catalog, records) = read(&[later.clone(), world.clone()], games, &records).unwrap();
        assert_eq!(catalog.versions.len(), 1);
        assert_eq!(catalog.versions[0].save.game, Game::Terraria);
        assert_eq!(catalog.complete, [Game::Terraria]);
        assert_eq!(
            records.keys().collect::<Vec<_>>(),
            ["terraria/Worlds/a.wld"]
        );

        // A save of a known game may not vanish: this phone would take it for deleted.
        for bad in [
            version("terraria/Worlds/a.wld", "terraria", "something"),
            version("terraria/Worlds/a.wld", "../x", "world"),
            version("later/any/a", "terraria", "world"),
        ] {
            assert!(read(&[bad, world.clone()], games, "{}").is_none());
        }
        assert!(read(&[], r#"[7]"#, "{}").is_none());
        assert!(read(&[], "[]", &format!(r#"{{"nonsense":{record}}}"#)).is_none());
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
            // More than fits in memory once unpacked, and what makes no sense.
            vec![FileInfo {
                packed: 1,
                ..file("a", MAX_WORKED + 1)
            }],
            vec![FileInfo {
                packed: 2,
                ..file("a", 1)
            }],
            vec![FileInfo {
                digest: "A".repeat(DIGEST),
                ..file("a", 1)
            }],
            vec![FileInfo {
                digest: String::new(),
                ..file("a", 1)
            }],
        ] {
            assert!(check_files(&bad).is_err());
        }
    }

    #[test]
    fn a_part_is_never_larger_than_announced() {
        let files = [
            FileInfo {
                packed: 50,
                ..file("a", 100)
            },
            file("b", 10),
        ];
        let base = |name: &str, blocks| Base {
            name: name.into(),
            blocks,
        };
        let bases = [base("a", 1)];
        let whole = part(Way::Whole, 10);
        for good in [
            part(Way::Whole, 100),
            part(Way::Compressed, 50),
            part(Way::Delta, 49),
        ] {
            assert!(check_parts(&[good, whole.clone()], &files, &bases).is_ok());
        }
        for bad in [
            part(Way::Whole, 101),
            part(Way::Compressed, 51),
            part(Way::Compressed, 49),
            part(Way::Delta, 50),
        ] {
            assert!(check_parts(&[bad, whole.clone()], &files, &bases).is_err());
        }
        let delta = [part(Way::Delta, 1), whole.clone()];
        assert!(check_parts(&delta, &files, &[]).is_err());
        assert!(check_parts(&[whole.clone(), part(Way::Compressed, 10)], &files, &bases).is_err());
        assert!(check_parts(&[whole], &files, &bases).is_err());

        assert!(check_bases(&bases, &files).is_ok());
        let most = (MAX_WORKED / BLOCK as u64) as u32;
        assert!(check_bases(&[base("a", most)], &files).is_ok());
        for bad in [
            vec![base("a", 0)],
            vec![base("a", most + 1)],
            vec![base("a", 1), base("a", 1)],
            // Not compressible, so it goes whole, and not announced at all.
            vec![base("b", 1)],
            vec![base("c", 1)],
        ] {
            assert!(check_bases(&bad, &files).is_err());
        }
    }

    #[test]
    fn text_from_the_other_phone_is_one_short_line() {
        assert_eq!(clean_name("  Galaxy\n\0 da  Ana "), "Galaxy da Ana");
        assert_eq!(clean_name("\n"), "Android");
        assert_eq!(clean_name(&"á".repeat(100)).chars().count(), MAX_PHONE_NAME);
    }
}
