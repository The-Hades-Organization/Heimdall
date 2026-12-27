//! Where each kind of save lives, and which files belong to it, by the description of its
//! game.
//!
//! Ids and part names may come from files anyone can edit, so whatever passes
//! here can only point inside the folders of the games.

use heimdall_types::games::{Main, Names, Role, Saves, Unit};
use heimdall_types::{Game, SaveKind};
use serde::{Deserialize, Serialize};

/// Longest name the file system takes, in bytes.
/// Starts the names of what Heimdall leaves next to a save during a replacement.
pub const TEMPORARY: &str = ".heimdall-";

const MAX_NAME: usize = 255;
/// Folders inside the one of a save, down to a file.
pub const MAX_DEPTH: usize = 8;

/// A save on the phone, whether or not it exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    game: Game,
    saves: &'static Saves,
    /// Of the file, or of the folder.
    name: String,
}

/// One file of a save. The order is the one used to replace them: main last.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// Any other file, by its path in the save's own folder.
    Inside(String),
    /// Map of one world, kept in the character's folder.
    Map(String),
    Summary,
    Main,
}

pub fn id(game: Game, saves: &Saves, name: &str) -> String {
    format!("{}/{}/{name}", game.id(), saves.id)
}

/// Not hidden, which also rules out `.` and `..`.
pub fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('.')
        && !name.contains(['/', '\0'])
}

fn is_plain_path(path: &str) -> bool {
    path.split('/').all(is_plain_name) && path.split('/').count() <= MAX_DEPTH
}

impl Location {
    pub fn parse(id: &str) -> Option<Self> {
        let game = Game::of_save(id)?;
        let rest = id.strip_prefix(game.id())?.strip_prefix('/')?;
        let (saves, name) = game.description().saves.iter().find_map(|saves| {
            let name = rest.strip_prefix(saves.id)?.strip_prefix('/')?;
            Some((saves, name))
        })?;
        Self::new(game, saves, name)
    }

    pub fn new(game: Game, saves: &'static Saves, name: &str) -> Option<Self> {
        let fits = match &saves.unit {
            Unit::File { extension } => name.ends_with(extension),
            Unit::Folder { names, summary, .. } => {
                // Its main file would be the summary itself.
                summary.is_none_or(|summary| !name.eq_ignore_ascii_case(summary))
                    && match names {
                        Names::Any => true,
                        Names::Only(names) => names.iter().any(|(only, _)| *only == name),
                    }
            }
        };
        (fits && is_plain_name(name)).then(|| Self {
            game,
            saves,
            name: name.to_owned(),
        })
    }

    /// The save that has `folder` for its own.
    pub fn around(game: Game, saves: &'static Saves, folder: &str) -> Option<Self> {
        match &saves.unit {
            Unit::Folder { .. } => Self::new(game, saves, folder),
            Unit::File { extension } => {
                saves.inside.as_ref()?;
                Self::new(game, saves, &format!("{folder}{extension}"))
            }
        }
    }

    pub fn id(&self) -> String {
        id(self.game, self.saves, &self.name)
    }

    pub fn game(&self) -> Game {
        self.game
    }

    pub fn saves(&self) -> &'static Saves {
        self.saves
    }

    pub fn kind(&self) -> SaveKind {
        self.saves.kind
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn is_folder(&self) -> bool {
        matches!(self.saves.unit, Unit::Folder { .. })
    }

    fn summary(&self) -> Option<&'static str> {
        match &self.saves.unit {
            Unit::Folder { summary, .. } => *summary,
            Unit::File { .. } => None,
        }
    }

    /// Folder of this save only, next to the main file or around it.
    pub fn own_folder(&self) -> Option<&str> {
        match &self.saves.unit {
            Unit::Folder { .. } => Some(&self.name),
            Unit::File { extension } => {
                self.saves.inside.as_ref()?;
                self.name.strip_suffix(extension)
            }
        }
    }

    pub fn is_in_own_folder(&self, part: &Part) -> bool {
        *part != Part::Main || self.is_folder()
    }

    /// From the shared folder or from the save's own. Only [`Part::Inside`] may have folders
    /// in it.
    pub fn path<'a>(&'a self, part: &'a Part) -> &'a str {
        match part {
            Part::Main => match &self.saves.unit {
                Unit::Folder {
                    main: Main::Named(main),
                    ..
                } => main,
                Unit::Folder { .. } | Unit::File { .. } => &self.name,
            },
            Part::Summary => self.summary().unwrap_or_default(),
            Part::Map(name) | Part::Inside(name) => name,
        }
    }

    pub fn allows(&self, part: &Part) -> bool {
        match part {
            Part::Main => true,
            Part::Summary => self.summary().is_some(),
            Part::Map(name) => is_plain_name(name) && self.takes(Role::Map, name),
            Part::Inside(path) => {
                is_plain_path(path)
                    && self.takes(Role::File, path)
                    && !(self.is_folder() && path.eq_ignore_ascii_case(self.path(&Part::Main)))
            }
        }
    }

    /// A file that is not of the save, and that goes away when another version comes in.
    pub fn is_fallback(&self, part: &Part) -> bool {
        let Part::Inside(path) = part else {
            return false;
        };
        let inside = self.saves.inside.as_ref();
        is_plain_path(path) && inside.is_some_and(|inside| inside.is_fallback(path.as_bytes()))
    }

    fn takes(&self, role: Role, path: &str) -> bool {
        let inside = self.saves.inside.as_ref();
        inside.is_some_and(|inside| inside.role == role && inside.takes(path.as_bytes()))
    }

    /// Whether these files are enough for the save to exist, by the same rule as
    /// the listing. For a folder any is, so that none is left to mix with another version.
    pub fn exists_with<'a>(&self, parts: impl IntoIterator<Item = &'a Part>) -> bool {
        parts
            .into_iter()
            .any(|part| *part == Part::Main || self.is_folder())
    }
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
    fn a_plain_save_takes_only_what_its_description_says() {
        let world = Location::parse("invented/worlds/x").unwrap();
        let inside = |path: &str| Part::Inside(path.into());
        assert_eq!(world.id(), "invented/worlds/x");
        assert_eq!(world.path(&Part::Main), "level.dat");
        for good in ["a", "db/1.ldb", "logs"] {
            assert!(world.allows(&inside(good)), "{good:?}");
        }
        for bad in [
            "",
            "/a",
            "a/",
            "a//b",
            "..",
            "db/../../a",
            ".hidden",
            "db/.heimdall-seal",
            "a\0",
            "logs/1.txt",
            "x.tmp",
            // It is the main one, which has its own name.
            "level.dat",
            "LEVEL.dat",
            "1/2/3/4/5/6/7/8/9",
        ] {
            assert!(!world.allows(&inside(bad)), "{bad:?}");
        }
        assert!(!world.allows(&Part::Map("a".into())));
        assert!(!world.allows(&Part::Summary));
        let character = Location::parse("terraria/Players/a.plr").unwrap();
        assert!(!character.allows(&inside("a.map")));
        // Its folder is not of the save.
        assert_eq!(
            Location::parse("invented/cities/a.city")
                .unwrap()
                .own_folder(),
            None
        );
        assert!(Location::parse("invented/profile/save").is_some());
        assert_eq!(Location::parse("invented/profile/other"), None);
        assert_eq!(Location::parse("unknown/worlds/x"), None);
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
