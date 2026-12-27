//! Types exchanged between the core, the Kotlin layer (as JSON) and the interface.

mod cloud;
pub mod games;
mod glance;
mod sync;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use cloud::*;
pub use games::Game;
pub use glance::*;
pub use sync::*;

/// Whether Heimdall works with the app closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ahead {
    pub on: bool,
    /// Also leaves new versions on the other phone. Only counts with `on`.
    pub sends: bool,
    /// Android did not let it turn on Wireless debugging, so nothing is being done.
    pub refused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaveKind {
    Farm,
    Character,
    World,
    /// Of TheoTown: a folder of cities on one map.
    Region,
    /// Of a game whose files Heimdall does not read: there is only a name, a date and a size.
    Plain,
}

impl SaveKind {
    /// Whether the files tell how far the game went, to compare two versions by.
    pub fn has_progress(self) -> bool {
        self != Self::Plain
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Season {
    Spring,
    Summer,
    Fall,
    Winter,
}

/// Terraria character difficulty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Difficulty {
    Classic,
    Mediumcore,
    Hardcore,
    Journey,
}

/// Terraria world mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorldMode {
    Classic,
    Expert,
    Master,
    Journey,
}

/// What was read from inside the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Details {
    Farm {
        farmer: String,
        season: Season,
        day: u32,
        year: u32,
        gold: i64,
        played_ms: u64,
    },
    Character {
        /// `None` when the game uses a value Heimdall does not know.
        difficulty: Option<Difficulty>,
        played_ms: u64,
    },
    World {
        seed: String,
        width: u32,
        height: u32,
        mode: Option<WorldMode>,
        times_saved: u32,
    },
    Region {
        /// Made up by the game with the region, so another one is another region.
        region: String,
        /// Those that the person played, by the name of their file. The others are as they
        /// came with the game.
        cities: BTreeMap<String, City>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct City {
    /// Made up by the game with the city.
    pub id: String,
    pub name: String,
    pub inhabitants: u64,
    pub times_saved: u64,
    /// Only to compare: nobody knows in what unit the game writes it.
    pub played: u64,
}

impl Details {
    /// Whether this has less progress than `old`, as a save restored or made again with the
    /// same name.
    pub fn went_back(&self, old: &Self) -> bool {
        use Details::{Character, Farm, Region, World};
        match (self, old) {
            (Farm { played_ms: new, .. }, Farm { played_ms: old, .. })
            | (Character { played_ms: new, .. }, Character { played_ms: old, .. }) => new < old,
            // Terraria keeps no play time of a world.
            (
                World {
                    seed: new_seed,
                    times_saved: new,
                    ..
                },
                World {
                    seed: old_seed,
                    times_saved: old,
                    ..
                },
            ) => new_seed != old_seed || new < old,
            // One city ahead says nothing for another.
            (
                Region {
                    region: new_region,
                    cities: new,
                },
                Region {
                    region: old_region,
                    cities: old,
                },
            ) => {
                let is_behind = |(file, old): (&String, &City)| {
                    new.get(file).is_none_or(|new| {
                        new.id != old.id
                            || new.times_saved < old.times_saved
                            || new.played < old.played
                    })
                };
                new_region != old_region || old.iter().any(is_behind)
            }
            // The id settles the kind, so both are of the same.
            _ => false,
        }
    }
}

/// Why the details are missing or cannot be trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Warning {
    /// A version or structure Heimdall does not know.
    UnknownFormat,
    /// The file ends too early or part of the save is missing.
    Incomplete,
    /// The system refused the read.
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Save {
    /// Stable across reads and unique across games: `terraria/Worlds/x.wld`.
    pub id: String,
    pub game: Game,
    pub kind: SaveKind,
    /// Name given by the player; without one, the file or folder name.
    pub name: String,
    /// Date of the main file, or of the newest one for [`SaveKind::Region`] and
    /// [`SaveKind::Plain`], in milliseconds since 1970.
    pub saved_at: u64,
    /// Bytes of everything that belongs to the save (no `.bak` or `_old`).
    pub size: u64,
    /// `None` when there is a `warning`, and always for [`SaveKind::Plain`].
    pub details: Option<Details>,
    pub warning: Option<Warning>,
}

impl Save {
    /// Made by the game itself, with nothing of the person inside.
    pub fn is_untouched(&self) -> bool {
        matches!(&self.details, Some(Details::Region { cities, .. }) if cities.is_empty())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderState {
    /// The folder exists and was read, even if empty.
    Read,
    /// The game has not created the folder yet.
    Missing,
    /// The folder exists but could not be opened.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSaves {
    pub game: Game,
    pub folder: FolderState,
    /// A restore of this game died halfway and is still pending.
    #[serde(default)]
    pub interrupted: bool,
    /// Ids of the saves it may have left in pieces. Empty with `interrupted` when nothing
    /// tells which.
    #[serde(default)]
    pub interrupted_saves: Vec<String>,
    /// Newest first, with characters before worlds.
    pub saves: Vec<Save>,
    /// Not for any list. They are only here because a version from elsewhere would replace
    /// them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub untouched: Vec<Save>,
}

/// One complete read of the saves on this phone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    /// Milliseconds since 1970.
    pub taken_at: u64,
    /// One item per game, in `Game::ALL` order.
    pub games: Vec<GameSaves>,
}

/// A copy of a save, kept before something replaced it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    /// Opaque to everyone but the core, which accepts it only if it is listed.
    pub id: String,
    /// When the copy was made, in milliseconds since 1970.
    pub created_at: u64,
    /// The save as it was when copied. `save.id` is the save it goes back to.
    pub save: Save,
}

/// Every backup on this phone, newest copy first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Backups {
    pub backups: Vec<Backup>,
    /// Backups that could not be read to leave the app's own folder, which Android
    /// deletes with the app.
    pub left_behind: u32,
    /// Why the backups of an earlier version are not all here, ready for the person to
    /// read.
    pub not_moved: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Restored {
    /// Backup of the version just replaced; restoring it undoes this restore.
    /// `None` when there is nothing to go back to: the save no longer existed on
    /// the phone, or lacked its main file.
    pub replaced: Option<String>,
}

/// Reply from the privileged process, which cannot throw Rust exceptions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reply<T> {
    Ok(T),
    /// It failed, and the saves are as they were.
    Error(String),
    /// It failed or may still be running, and the save may have changed.
    Unsure(String),
    /// Nothing was done because the game is open on this phone.
    GameOpen {
        game: Game,
        reason: String,
    },
}

impl<T> From<Result<T, String>> for Reply<T> {
    fn from(result: Result<T, String>) -> Self {
        result.map_or_else(Self::Error, Self::Ok)
    }
}

impl<T> From<Result<T, RestoreFailure>> for Reply<T> {
    fn from(result: Result<T, RestoreFailure>) -> Self {
        match result {
            Ok(value) => Self::Ok(value),
            Err(RestoreFailure::Unchanged(reason)) => Self::Error(reason),
            Err(RestoreFailure::Unsure(reason)) => Self::Unsure(reason),
            Err(RestoreFailure::GameOpen { game, reason }) => Self::GameOpen { game, reason },
        }
    }
}

/// Why a restore did not finish, in words ready for the person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestoreFailure {
    /// The save is as it was.
    Unchanged(String),
    /// The save may have changed, or be about to.
    Unsure(String),
    /// The save is as it was, because the game is open on this phone.
    GameOpen { game: Game, reason: String },
}

/// Heimdall as an ADB client of this same phone. Known by the app, not by Kotlin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Access {
    /// The phone accepted the key once. It may have forgotten it since.
    pub paired: bool,
    /// The phone answered during this check.
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledGame {
    pub game: Game,
    /// The game's system icon, as `data:image/png;base64,...`.
    pub icon: Option<String>,
}

/// What is known without opening any save.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub access: Access,
    pub developer_options: bool,
    /// `None` when Android does not let us read it.
    pub wireless_debugging: Option<bool>,
    /// Wireless debugging only works on a Wi-Fi network.
    pub on_wifi: bool,
    /// Installed games only.
    pub games: Vec<InstalledGame>,
}

pub const SETUP_STEPS: usize = 3;

impl Status {
    /// Developer options, Wireless debugging and pairing. A connection proves
    /// all three.
    pub fn setup_steps(&self) -> [bool; SETUP_STEPS] {
        let Access { paired, connected } = self.access;
        let debugging = self.developer_options && self.wireless_debugging == Some(true);
        [
            connected || self.developer_options,
            connected || debugging,
            connected || paired,
        ]
    }

    /// Finished steps are not enough: the phone may have forgotten the key.
    pub fn is_ready(&self) -> bool {
        self.access.connected
    }
}

/// What the interface may ask of the Kotlin layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    OpenAboutPhone,
    OpenWirelessDebugging,
    /// The screen of Android where the person can stop the game.
    OpenGameInfo(Game),
}

impl Action {
    /// Command name in the Kotlin plugin.
    pub fn command(self) -> &'static str {
        match self {
            Self::OpenAboutPhone => "openAboutPhone",
            Self::OpenWirelessDebugging => "openWirelessDebugging",
            Self::OpenGameInfo(_) => "openGameInfo",
        }
    }
}

/// The only things the program with the shell uid does. No variant takes a
/// path: ids are looked up in lists the program makes itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Request {
    /// Answers `Reply<Snapshot>`.
    ReadSaves,
    /// Answers `Reply<Backups>`.
    Backups,
    /// Answers `Reply<Restored>`.
    Restore { backup_id: String },
    /// The person says that a save left in pieces is good. Answers `Reply<()>`.
    Accept { save_id: String },
    /// Answers `Reply<Catalog>`.
    Catalog,
    /// Copies a save to the outbox. Answers `Reply<Parcel>`.
    Stage { save_id: String },
    /// The same, unless the version in place is still `known`, by the checks that a new
    /// copy would go through. Answers `Reply<Option<Parcel>>`.
    StageUnless { save_id: String, known: String },
    /// Looks at the saves and changes nothing, not even one left in pieces. Answers
    /// `Reply<Survey>`.
    Survey,
    /// As `Stage`, to the folder of what is made ahead of time. Gives way to any other
    /// request, and settles nothing. Answers `Reply<Parcel>`.
    Prepare { save_id: String },
    /// Puts a parcel from the inbox in place if the current version still has
    /// the fingerprint `expected`; `None` stands for no save. Answers
    /// `Reply<Restored>`.
    Install {
        save_id: String,
        parcel_id: String,
        expected: Option<String>,
    },
    /// Stops a game, only when the person asks. Answers `Reply<()>`.
    CloseGame { game: Game },
}

/// Material roles (`primary`, `on-primary-container`, ...) as `#rrggbb`, per
/// theme. Empty before Android 12.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    pub light: BTreeMap<String, String>,
    pub dark: BTreeMap<String, String>,
}

/// Why something with the Google Drive of the person did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriveTrouble {
    /// It was allowed before, and only the person can go on.
    NeedsPerson,
    /// The person closed the screen of Google, or did not allow.
    Refused,
    NoServices,
    Offline,
    /// Google does not know this package with this certificate.
    NotSetUp,
    /// Ready for the person to read.
    Told(String),
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_completes_every_step() {
        let connected = Status {
            access: Access {
                paired: true,
                connected: true,
            },
            ..Status::default()
        };
        assert_eq!(connected.setup_steps(), [true; SETUP_STEPS]);
        assert!(connected.is_ready());
    }

    #[test]
    fn a_paired_phone_that_does_not_answer_is_not_ready() {
        let silent = Status {
            access: Access {
                paired: true,
                connected: false,
            },
            developer_options: true,
            wireless_debugging: Some(true),
            ..Status::default()
        };
        assert_eq!(silent.setup_steps(), [true; SETUP_STEPS]);
        assert!(!silent.is_ready());
    }

    #[test]
    fn wireless_debugging_needs_the_developer_options() {
        let odd = Status {
            wireless_debugging: Some(true),
            ..Status::default()
        };
        assert_eq!(odd.setup_steps(), [false; SETUP_STEPS]);
    }

    #[test]
    fn request_json_names_the_operation() {
        let request = Request::Stage {
            save_id: "a".into(),
        };
        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            r#"{"stage":{"saveId":"a"}}"#
        );
    }

    #[test]
    fn details_json_carries_the_kind() {
        let details = Details::Character {
            difficulty: Some(Difficulty::Classic),
            played_ms: 5,
        };
        assert_eq!(
            serde_json::to_string(&details).unwrap(),
            r#"{"kind":"character","difficulty":"classic","playedMs":5}"#
        );
    }
}
