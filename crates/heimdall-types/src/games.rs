//! One description per game, as data. The engine that finds, copies and replaces saves
//! knows nothing else about a game.
//!
//! What a released description says is in ids, fingerprints and backups that already
//! exist. Its ids and roles can never change, and it can never leave out a file that it
//! took before: backups with that file would stop being read.

use serde::{Deserialize, Serialize};

use crate::SaveKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Game {
    Stardew,
    Terraria,
    Theotown,
    /// No real game: tests use it to go through everything that a new game goes through.
    #[cfg(feature = "invented")]
    Invented,
}

#[cfg(all(feature = "invented", target_os = "android"))]
compile_error!("the invented game is only for tests");

#[derive(Debug, PartialEq, Eq)]
pub struct Description {
    /// Starts the id of every save of the game. The same as the name of the variant in JSON.
    pub id: &'static str,
    pub name: &'static str,
    pub package: &'static str,
    /// Each kind of save the game has, in the order of the list.
    pub saves: &'static [Saves],
}

/// Saves of one kind, all in the same folder.
#[derive(Debug, PartialEq, Eq)]
pub struct Saves {
    pub kind: SaveKind,
    /// Comes after the game in the id of a save. Only a label: the folder may be another.
    pub id: &'static str,
    /// Folders from the package down to the saves, to try in this order. With saves in more
    /// than one, nobody can tell which the game reads, and none is touched.
    pub roots: &'static [&'static [&'static str]],
    pub unit: Unit,
    /// Other files of the save, in the folder that is its own.
    pub inside: Option<Inside>,
    /// The file inside whose first line is the name that the person gave.
    pub label: Option<&'static str>,
    pub limits: Limits,
}

/// What is one save.
#[derive(Debug, PartialEq, Eq)]
pub enum Unit {
    /// A file with this ending. With [`Saves::inside`], also the folder next to it with the
    /// same name, less the ending.
    File { extension: &'static str },
    /// A folder.
    Folder {
        names: Names,
        main: Main,
        /// A small file with a summary, for the readers that need one.
        summary: Option<&'static str>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Names {
    /// Every folder there.
    Any,
    /// Only these, with what to call each one.
    Only(&'static [(&'static str, &'static str)]),
}

/// The file without which the save does not open, right inside its folder.
#[derive(Debug, PartialEq, Eq)]
pub enum Main {
    /// It has the name of the folder.
    SameName,
    Named(&'static str),
}

/// Hidden files never count, whatever the patterns say.
///
/// In a pattern, `*` stands for any text without `/`, and a whole `**` for any number of
/// folders.
#[derive(Debug, PartialEq, Eq)]
pub struct Inside {
    pub include: &'static [&'static str],
    /// Wins over `include`. Neither copied nor deleted.
    pub leave_out: &'static [&'static str],
    /// Older copies that the game keeps next to the files and may open by itself, each with
    /// the name of its file and one more ending. They go only into the backups of this
    /// phone, and are deleted when another version comes in: they are not of that one, and
    /// the game would mix the two.
    pub fallbacks: &'static [&'static str],
    pub role: Role,
}

/// How the files are written in fingerprints and backups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Only for Terraria, whose fingerprints already say so. Folders inside do not count.
    Map,
    File,
}

/// Beyond them the save is not copied at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub files: usize,
    pub bytes: u64,
}

impl Limits {
    /// Of the first two games, which came before any limit here.
    const NONE: Self = Self {
        files: usize::MAX,
        bytes: u64::MAX,
    };
    /// What fits in a backup and between two phones. Through Drive go only 64 MiB.
    pub const MOST: Self = Self {
        files: 4000,
        bytes: 500 * 1024 * 1024,
    };
}

const STARDEW: Description = Description {
    id: "stardew",
    name: "Stardew Valley",
    package: "com.chucklefish.stardewvalley",
    saves: &[Saves {
        kind: SaveKind::Farm,
        id: "Saves",
        roots: &[&["files", "Saves"]],
        unit: Unit::Folder {
            names: Names::Any,
            main: Main::SameName,
            summary: Some("SaveGameInfo"),
        },
        inside: None,
        label: None,
        limits: Limits::NONE,
    }],
};

const TERRARIA: Description = Description {
    id: "terraria",
    name: "Terraria",
    package: "com.and.games505.TerrariaPaid",
    saves: &[
        Saves {
            kind: SaveKind::Character,
            id: "Players",
            roots: &[&["Players"]],
            unit: Unit::File { extension: ".plr" },
            // The map of each world visited.
            inside: Some(Inside {
                include: &["*"],
                leave_out: &["*.bak"],
                fallbacks: &[],
                role: Role::Map,
            }),
            label: None,
            limits: Limits::NONE,
        },
        Saves {
            kind: SaveKind::World,
            id: "Worlds",
            roots: &[&["Worlds"]],
            unit: Unit::File { extension: ".wld" },
            inside: None,
            label: None,
            limits: Limits::NONE,
        },
    ],
};

const THEOTOWN: Description = Description {
    id: "theotown",
    name: "TheoTown",
    package: "info.flowersoft.theotown.theotown",
    saves: &[Saves {
        kind: SaveKind::Region,
        id: "regions",
        roots: &[&["files", "regions"]],
        unit: Unit::Folder {
            names: Names::Any,
            main: Main::Named("region.json"),
            summary: None,
        },
        inside: Some(Inside {
            include: &["*.city"],
            leave_out: &[],
            fallbacks: &["*.city.backup"],
            role: Role::File,
        }),
        label: None,
        limits: Limits::MOST,
    }],
};

#[cfg(feature = "invented")]
const INVENTED: Description = Description {
    id: "invented",
    name: "Tiny Town",
    package: "com.example.tinytown",
    saves: &[
        Saves {
            kind: SaveKind::Plain,
            id: "worlds",
            roots: &[&["files", "games", "worlds"], &["files", "worlds"]],
            unit: Unit::Folder {
                names: Names::Any,
                main: Main::Named("level.dat"),
                summary: None,
            },
            inside: Some(Inside {
                include: &["**"],
                leave_out: &["logs/**", "*.tmp"],
                fallbacks: &[],
                role: Role::File,
            }),
            label: Some("name.txt"),
            limits: Limits {
                files: 20,
                bytes: 10_000,
            },
        },
        Saves {
            kind: SaveKind::Plain,
            id: "cities",
            roots: &[&["files", "cities"]],
            unit: Unit::File { extension: ".city" },
            inside: None,
            label: None,
            limits: Limits::MOST,
        },
        Saves {
            kind: SaveKind::Plain,
            id: "profile",
            roots: &[&["files"]],
            unit: Unit::Folder {
                names: Names::Only(&[("save", "Tiny Town")]),
                main: Main::Named("profile.dat"),
                summary: None,
            },
            inside: Some(Inside {
                include: &["slots/*/*.sav"],
                leave_out: &[],
                fallbacks: &[],
                role: Role::File,
            }),
            label: None,
            limits: Limits::MOST,
        },
    ],
};

impl Game {
    /// Display order of the list.
    pub const ALL: [Self; 3 + cfg!(feature = "invented") as usize] = [
        Self::Stardew,
        Self::Terraria,
        Self::Theotown,
        #[cfg(feature = "invented")]
        Self::Invented,
    ];

    /// The ones that every Heimdall that can sync knows, even those that do not say which
    /// ones they know.
    pub const FIRST: [Self; 2] = [Self::Stardew, Self::Terraria];

    pub fn description(self) -> &'static Description {
        match self {
            Self::Stardew => &STARDEW,
            Self::Terraria => &TERRARIA,
            Self::Theotown => &THEOTOWN,
            #[cfg(feature = "invented")]
            Self::Invented => &INVENTED,
        }
    }

    pub fn id(self) -> &'static str {
        self.description().id
    }

    pub fn name(self) -> &'static str {
        self.description().name
    }

    pub fn package(self) -> &'static str {
        self.description().package
    }

    /// `None` for a game of a newer Heimdall.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|game| game.id() == id)
    }

    /// Saves are named after their game: `terraria/Worlds/x.wld`.
    pub fn of_save(save_id: &str) -> Option<Self> {
        Self::from_id(save_id.split_once('/')?.0)
    }
}

/// By what the description says of the id, whatever the save itself says.
pub fn kind_of(save_id: &str) -> Option<SaveKind> {
    let game = Game::of_save(save_id)?;
    let kind = save_id.split('/').nth(1)?;
    let mut saves = game.description().saves.iter();
    saves.find(|saves| saves.id == kind).map(|saves| saves.kind)
}

impl Inside {
    /// `path` is relative to the folder of the save.
    pub fn takes(&self, path: &[u8]) -> bool {
        let is_in = |patterns: &[&str]| patterns.iter().any(|pattern| matches(pattern, path));
        is_in(self.include) && !is_in(self.leave_out)
    }

    pub fn is_fallback(&self, path: &[u8]) -> bool {
        self.fallbacks.iter().any(|pattern| matches(pattern, path)) && !self.takes(path)
    }

    /// Whether nothing in the folder `path` can count, so that it need not be opened.
    pub fn leaves_out_folder(&self, path: &[u8]) -> bool {
        let folders = self.leave_out.iter().filter_map(|p| p.strip_suffix("/**"));
        folders.into_iter().any(|folder| matches(folder, path))
    }
}

/// Whether any of the patterns can stand for something inside the folder `path`.
pub fn reach_into(patterns: &[&str], path: &[u8]) -> bool {
    let path: Vec<_> = path.split(|byte| *byte == b'/').collect();
    patterns.iter().any(|pattern| {
        let pattern: Vec<_> = pattern.split('/').map(str::as_bytes).collect();
        let (last, folders) = pattern.split_last().expect("split gives at least one");
        let any = folders.iter().chain([last]).position(|name| *name == b"**");
        let fixed = any.unwrap_or(folders.len());
        (any.is_some() || path.len() <= fixed)
            && path
                .iter()
                .zip(&pattern[..fixed])
                .all(|(name, pattern)| matches_name(pattern, name))
    })
}

fn matches(pattern: &str, path: &[u8]) -> bool {
    let pattern: Vec<_> = pattern.split('/').map(str::as_bytes).collect();
    let path: Vec<_> = path.split(|byte| *byte == b'/').collect();
    matches_folders(&pattern, &path)
}

fn matches_folders(pattern: &[&[u8]], path: &[&[u8]]) -> bool {
    match (pattern.split_first(), path.split_first()) {
        (None, None) => true,
        (Some((first, rest)), _) if *first == b"**" => {
            // At the end it stands for what is in the folder, and not for the folder.
            let least = usize::from(rest.is_empty());
            (least..=path.len()).any(|n| matches_folders(rest, &path[n..]))
        }
        (Some((first, pattern)), Some((name, path))) => {
            matches_name(first, name) && matches_folders(pattern, path)
        }
        _ => false,
    }
}

fn matches_name(pattern: &[u8], name: &[u8]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some((b'*', rest)) => (0..=name.len()).any(|n| matches_name(rest, &name[n..])),
        Some((byte, rest)) => name
            .split_first()
            .is_some_and(|(first, name)| first == byte && matches_name(rest, name)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn is_plain(name: &str) -> bool {
        !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0'])
    }

    /// What a contributed description could get wrong.
    #[test]
    fn every_description_is_sound() {
        let mut packages = HashSet::new();
        for game in Game::ALL {
            let description = game.description();
            let json = serde_json::to_string(&game).unwrap();
            assert_eq!(json, format!("\"{}\"", description.id));
            assert_eq!(Game::from_id(description.id), Some(game));
            assert!(is_plain(description.id) && !description.saves.is_empty());
            let is_package = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
            assert!(description.package.contains('.'));
            assert!(description.package.chars().all(is_package));
            assert!(packages.insert(description.package));

            let mut ids = HashSet::new();
            for saves in description.saves {
                assert!(is_plain(saves.id) && ids.insert(saves.id), "{saves:?}");
                assert!(!saves.roots.is_empty(), "{saves:?}");
                for root in saves.roots {
                    assert!(!root.is_empty(), "{saves:?}");
                    assert!(root.iter().all(|name| is_plain(name)), "{saves:?}");
                }
                match &saves.unit {
                    Unit::File { extension } => {
                        assert!(extension.starts_with('.') && extension.len() > 1);
                        assert!(is_plain(&extension[1..]), "{saves:?}");
                    }
                    Unit::Folder { names, main, .. } => {
                        if let Main::Named(main) = main {
                            assert!(is_plain(main), "{saves:?}");
                        }
                        if let Names::Only(names) = names {
                            assert!(!names.is_empty(), "{saves:?}");
                            assert!(names.iter().all(|(name, _)| is_plain(name)));
                        }
                    }
                }
                let is_first = Game::FIRST.contains(&game);
                if let Some(inside) = &saves.inside {
                    let patterns = inside.include.iter().chain(inside.leave_out);
                    for pattern in patterns {
                        assert!(pattern.split('/').all(is_plain), "{pattern}");
                    }
                    assert!(!inside.include.is_empty(), "{saves:?}");
                    assert!(is_first || inside.role == Role::File, "{saves:?}");
                }
                if let Some(label) = saves.label {
                    assert!(is_plain(label), "{saves:?}");
                    assert!(matches!(saves.unit, Unit::Folder { .. }), "{saves:?}");
                }
                let Limits { files, bytes } = saves.limits;
                let fits = files <= Limits::MOST.files && bytes <= Limits::MOST.bytes;
                assert!(is_first || (fits && files > 0 && bytes > 0), "{saves:?}");
            }
        }
    }

    #[test]
    fn only_folders_that_a_pattern_gets_to_are_opened() {
        for (pattern, folder, is_reached) in [
            ("*.city", "x", false),
            ("*.city", "x.city", false),
            ("**", "a/b", true),
            ("db/**", "db", true),
            ("db/**", "db/a/b", true),
            ("db/**", "other", false),
            ("slots/*/*.sav", "slots", true),
            ("slots/*/*.sav", "slots/1", true),
            ("slots/*/*.sav", "slots/1/x", false),
            ("a/**/x", "a/b/c", true),
        ] {
            let reached = reach_into(&[pattern], folder.as_bytes());
            assert_eq!(reached, is_reached, "{pattern} into {folder}");
        }
    }

    #[test]
    fn patterns_match_whole_paths() {
        for (pattern, path, expected) in [
            ("**", "a", true),
            ("**", "a/b/c", true),
            ("*", "a/b", false),
            ("*.bak", "a.bak", true),
            ("*.bak", ".bak", true),
            ("*.bak", "a.bak.old", false),
            ("**/*.log", "x.log", true),
            ("**/*.log", "a/b/x.log", true),
            ("db/**", "db/1/2", true),
            ("db/**", "dbs/1", false),
            ("db/**", "db", false),
            ("**/a/**", "a/b", true),
            ("slots/*/*.sav", "slots/1/a.sav", true),
            ("slots/*/*.sav", "slots/a.sav", false),
            ("a*b*c", "aXbYc", true),
            ("a*b*c", "acb", false),
        ] {
            assert_eq!(
                matches(pattern, path.as_bytes()),
                expected,
                "{pattern} {path}"
            );
        }
    }
}
