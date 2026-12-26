//! Where each kind of save lives, and which files belong to it.
//!
//! Ids and part names may come from files anyone can edit, so whatever passes
//! here can only point inside the folders of the two games.

use heimdall_types::{Game, SaveKind};
use serde::{Deserialize, Serialize};

pub const FARM_SUMMARY: &str = "SaveGameInfo";

const CHARACTER_EXTENSION: &str = ".plr";
const WORLD_EXTENSION: &str = ".wld";
/// The game's own copies, which are not part of the save.
const GAME_COPY: &str = ".bak";
/// Longest name the file system takes, in bytes.
const MAX_NAME: usize = 255;

/// A save on the phone, whether or not it exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub kind: SaveKind,
    /// The main file for Terraria, the folder for Stardew.
    name: String,
}

/// One file of a save. The order is the one used to replace them: main last.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// Map of one world, kept in the character's folder.
    Map(String),
    Summary,
    Main,
}

pub fn game(kind: SaveKind) -> Game {
    match kind {
        SaveKind::Farm => Game::Stardew,
        SaveKind::Character | SaveKind::World => Game::Terraria,
    }
}

/// Folders from the package down to the saves.
pub fn path(kind: SaveKind) -> &'static [&'static str] {
    match kind {
        SaveKind::Farm => &["files", "Saves"],
        SaveKind::Character => &["Players"],
        SaveKind::World => &["Worlds"],
    }
}

fn prefix(kind: SaveKind) -> &'static str {
    match kind {
        SaveKind::Farm => "stardew/Saves/",
        SaveKind::Character => "terraria/Players/",
        SaveKind::World => "terraria/Worlds/",
    }
}

pub fn id(kind: SaveKind, name: &str) -> String {
    format!("{}{name}", prefix(kind))
}

/// Not hidden, which also rules out `.` and `..`.
pub fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('.')
        && !name.contains(['/', '\0'])
}

impl Location {
    pub fn parse(id: &str) -> Option<Self> {
        let (kind, name) = [SaveKind::Farm, SaveKind::Character, SaveKind::World]
            .into_iter()
            .find_map(|kind| Some((kind, id.strip_prefix(prefix(kind))?)))?;
        let fits = match kind {
            // Its main file would be the summary itself.
            SaveKind::Farm => !name.eq_ignore_ascii_case(FARM_SUMMARY),
            SaveKind::Character => name.ends_with(CHARACTER_EXTENSION),
            SaveKind::World => name.ends_with(WORLD_EXTENSION),
        };
        (fits && is_plain_name(name)).then(|| Self {
            kind,
            name: name.to_owned(),
        })
    }

    /// The save that has `folder` for its own.
    pub fn around(kind: SaveKind, folder: &str) -> Option<Self> {
        match kind {
            SaveKind::Farm => Self::parse(&id(kind, folder)),
            SaveKind::Character => {
                Self::parse(&id(kind, &format!("{folder}{CHARACTER_EXTENSION}")))
            }
            SaveKind::World => None,
        }
    }

    pub fn id(&self) -> String {
        id(self.kind, &self.name)
    }

    pub fn game(&self) -> Game {
        game(self.kind)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Folder of this save only, next to the main file or around it.
    pub fn own_folder(&self) -> Option<&str> {
        match self.kind {
            SaveKind::Farm => Some(&self.name),
            SaveKind::Character => self.name.strip_suffix(CHARACTER_EXTENSION),
            SaveKind::World => None,
        }
    }

    pub fn is_in_own_folder(&self, part: &Part) -> bool {
        *part != Part::Main || self.kind == SaveKind::Farm
    }

    pub fn file_name<'a>(&'a self, part: &'a Part) -> &'a str {
        match part {
            Part::Main => &self.name,
            Part::Summary => FARM_SUMMARY,
            Part::Map(name) => name,
        }
    }

    pub fn allows(&self, part: &Part) -> bool {
        match part {
            Part::Main => true,
            Part::Summary => self.kind == SaveKind::Farm,
            Part::Map(name) => {
                self.kind == SaveKind::Character && is_plain_name(name) && !is_game_copy(name)
            }
        }
    }

    /// Whether these files are enough for the save to exist, by the same rule as
    /// the listing.
    pub fn exists_with<'a>(&self, parts: impl IntoIterator<Item = &'a Part>) -> bool {
        parts
            .into_iter()
            .any(|part| *part == Part::Main || self.kind == SaveKind::Farm)
    }
}

pub fn is_game_copy(name: &str) -> bool {
    name.ends_with(GAME_COPY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for id in [
            "terraria/Players/Zo_.plr",
            "terraria/Worlds/Earth.wld",
            "stardew/Saves/Sun_1",
        ] {
            assert_eq!(Location::parse(id).unwrap().id(), id);
        }
    }

    #[test]
    fn refuses_hostile_ids() {
        let long = format!("terraria/Worlds/{}.wld", "a".repeat(252));
        for id in [
            "",
            "stardew/Saves/",
            "stardew/Saves/.",
            "stardew/Saves/..",
            "stardew/Saves/../../x",
            "stardew/Saves/a/b",
            "stardew/Saves/a\0",
            "stardew/Saves/savegameinfo",
            "/stardew/Saves/a",
            "terraria/Players/a.wld",
            "terraria/Players/.plr",
            "terraria/Players/...plr",
            "terraria/Worlds/../Players/a.wld",
            "terraria/Other/a.wld",
            &long,
        ] {
            assert_eq!(Location::parse(id), None, "{id:?}");
        }
    }

    #[test]
    fn refuses_parts_of_other_kinds_and_hostile_maps() {
        let character = Location::parse("terraria/Players/a.plr").unwrap();
        let world = Location::parse("terraria/Worlds/a.wld").unwrap();
        let map = |name: &str| Part::Map(name.into());
        assert!(character.allows(&map("guid.map")));
        assert!(!world.allows(&map("guid.map")));
        assert!(!character.allows(&Part::Summary));
        for name in ["", "..", "../a", "a/b", "a\0", ".hidden", "guid.map.bak"] {
            assert!(!character.allows(&map(name)), "{name:?}");
        }
    }
}
