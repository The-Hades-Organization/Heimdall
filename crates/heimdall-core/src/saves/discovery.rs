//! Walks the games' folders and builds the list of saves.

use std::cmp::Reverse;
use std::fs::File;
use std::io;
use std::path::Path;

use heimdall_types::{FolderState, Game, GameSaves, Save, SaveKind, Warning};

use super::folder::{EntryKind, Folder, Metadata};
use super::location::{self, Location};
use super::{Summary, character, io_warning, stardew, world};

const FARM_SUMMARY: &[u8] = location::FARM_SUMMARY.as_bytes();

pub fn read_games(root: &Path) -> Vec<GameSaves> {
    let root = Folder::open(root);
    Game::ALL
        .into_iter()
        .map(|game| {
            let package = match &root {
                Ok(root) => root.subfolder(game.package().as_bytes()),
                Err(error) => Err(error.kind().into()),
            };
            match package {
                Ok(package) => read_game(game, &package),
                Err(error) => GameSaves {
                    game,
                    folder: state_from(&error),
                    interrupted: false,
                    interrupted_saves: Vec::new(),
                    saves: Vec::new(),
                },
            }
        })
        .collect()
}

fn read_game(game: Game, package: &Folder) -> GameSaves {
    let (state, mut saves) = match game {
        Game::Stardew => read_folder(package, SaveKind::Farm),
        Game::Terraria => {
            let (characters, mut saves) = read_folder(package, SaveKind::Character);
            let (worlds, others) = read_folder(package, SaveKind::World);
            saves.extend(others);
            (combine(characters, worlds), saves)
        }
    };
    saves.sort_by_cached_key(|s| (s.kind == SaveKind::World, Reverse(s.saved_at), s.id.clone()));
    GameSaves {
        game,
        folder: state,
        // Only who looks at the backups can tell.
        interrupted: false,
        interrupted_saves: Vec::new(),
        saves,
    }
}

/// The folder with every save of this kind.
pub fn open_kind(root: &Path, kind: SaveKind) -> io::Result<Folder> {
    let package = Folder::open(root)?.subfolder(location::game(kind).package().as_bytes())?;
    open_path(&package, location::path(kind))
}

/// `None` when `folder` does not have this save.
pub fn read_one(folder: &Folder, location: &Location) -> Option<Save> {
    read_save(folder, location.kind, location.name().as_bytes())
}

fn read_save(folder: &Folder, kind: SaveKind, name: &[u8]) -> Option<Save> {
    match kind {
        SaveKind::Farm => read_farm(folder, name),
        SaveKind::Character => read_character(folder, name),
        SaveKind::World => read_world(folder, name),
    }
}

/// Reads each name in the folder. If listing fails midway, what was already read
/// still counts.
fn read_folder(package: &Folder, kind: SaveKind) -> (FolderState, Vec<Save>) {
    let mut saves = Vec::new();
    let result = open_path(package, location::path(kind)).and_then(|folder| {
        for name in folder.names()? {
            saves.extend(read_save(&folder, kind, &name?));
        }
        Ok(())
    });
    let state = result.map_or_else(|error| state_from(&error), |()| FolderState::Read);
    (state, saves)
}

fn open_path(package: &Folder, path: &[&str]) -> io::Result<Folder> {
    let (first, rest) = path.split_first().ok_or(io::ErrorKind::InvalidInput)?;
    rest.iter()
        .try_fold(package.subfolder(first.as_bytes())?, |folder, name| {
            folder.subfolder(name.as_bytes())
        })
}

fn state_from(error: &io::Error) -> FolderState {
    if error.kind() == io::ErrorKind::NotFound {
        FolderState::Missing
    } else {
        FolderState::Failed
    }
}

/// Terraria creates its two folders at different times: one is enough.
fn combine(a: FolderState, b: FolderState) -> FolderState {
    match (a, b) {
        (FolderState::Failed, _) | (_, FolderState::Failed) => FolderState::Failed,
        (FolderState::Read, _) | (_, FolderState::Read) => FolderState::Read,
        (FolderState::Missing, FolderState::Missing) => FolderState::Missing,
    }
}

fn read_character(folder: &Folder, name: &[u8]) -> Option<Save> {
    let stem = name.strip_suffix(b".plr")?;
    let metadata = find(folder, name, EntryKind::File)?;
    let summary = summarize(folder, name, character::read);
    let (maps, maps_warning) = match maps_size(folder, stem) {
        Ok(size) => (size, None),
        Err(error) => (0, Some(io_warning(error))),
    };
    Some(Save {
        id: location::id(SaveKind::Character, &name_text(name)),
        game: Game::Terraria,
        kind: SaveKind::Character,
        name: name_or(summary.name, stem),
        saved_at: metadata.saved_at,
        size: metadata.size.saturating_add(maps),
        details: summary.details,
        warning: summary.warning.or(maps_warning),
    })
}

/// The game keeps the map of each visited world in a folder named after the
/// character's file.
fn maps_size(folder: &Folder, stem: &[u8]) -> io::Result<u64> {
    match folder.metadata(stem)? {
        Some(metadata) if metadata.kind == EntryKind::Folder => {}
        _ => return Ok(0),
    }
    let maps = folder.subfolder(stem)?;
    let mut total = 0_u64;
    for name in maps.names()? {
        let name = name?;
        if name.ends_with(b".bak") {
            continue;
        }
        if let Some(metadata) = maps.metadata(&name)?
            && metadata.kind == EntryKind::File
        {
            total = total.saturating_add(metadata.size);
        }
    }
    Ok(total)
}

fn read_world(folder: &Folder, name: &[u8]) -> Option<Save> {
    let stem = name.strip_suffix(b".wld")?;
    let metadata = find(folder, name, EntryKind::File)?;
    let summary = summarize(folder, name, world::read);
    Some(Save {
        id: location::id(SaveKind::World, &name_text(name)),
        game: Game::Terraria,
        kind: SaveKind::World,
        name: name_or(summary.name, stem),
        saved_at: metadata.saved_at,
        size: metadata.size,
        details: summary.details,
        warning: summary.warning,
    })
}

fn read_farm(farms: &Folder, name: &[u8]) -> Option<Save> {
    let metadata = find(farms, name, EntryKind::Folder)?;
    let (files, summary) = match farms.subfolder(name) {
        Ok(folder) => read_farm_files(&folder, name)?,
        Err(error) => (Vec::new(), io_warning(error).into()),
    };
    Some(Save {
        id: location::id(SaveKind::Farm, &name_text(name)),
        game: Game::Stardew,
        kind: SaveKind::Farm,
        name: name_or(summary.name, name),
        saved_at: files.first().unwrap_or(&metadata).saved_at,
        size: files
            .iter()
            .fold(0, |total, file| total.saturating_add(file.size)),
        details: summary.details,
        warning: summary.warning,
    })
}

/// Returns the files found, main file before summary, and what was read from
/// them. `None` when the folder has neither.
fn read_farm_files(folder: &Folder, name: &[u8]) -> Option<(Vec<Metadata>, Summary)> {
    let main_file = find(folder, name, EntryKind::File);
    let summary_file = find(folder, FARM_SUMMARY, EntryKind::File);
    if main_file.is_none() && summary_file.is_none() {
        return None;
    }

    let mut summary = if summary_file.is_some() {
        summarize(folder, FARM_SUMMARY, stardew::read_summary)
    } else {
        Warning::Incomplete.into()
    };
    if summary.warning.is_none() {
        summary.warning = if main_file.is_some() {
            check_main(folder, name).err()
        } else {
            Some(Warning::Incomplete)
        };
    }
    Some((main_file.into_iter().chain(summary_file).collect(), summary))
}

fn check_main(folder: &Folder, name: &[u8]) -> Result<(), Warning> {
    let mut file = folder.file(name).map_err(io_warning)?;
    if stardew::main_is_whole(&mut file)? {
        Ok(())
    } else {
        Err(Warning::Incomplete)
    }
}

/// `None` when the item does not exist or is of another kind. If the system
/// refuses even the metadata, the save still shows up, without date or size:
/// opening it fails for the same reason and produces the warning.
fn find(folder: &Folder, name: &[u8], kind: EntryKind) -> Option<Metadata> {
    match folder.metadata(name) {
        Ok(metadata) => metadata.filter(|m| m.kind == kind),
        Err(_) => Some(Metadata {
            kind,
            size: 0,
            saved_at: 0,
        }),
    }
}

fn summarize(
    folder: &Folder,
    name: &[u8],
    read: fn(&mut File) -> Result<Summary, Warning>,
) -> Summary {
    folder
        .file(name)
        .map_err(io_warning)
        .and_then(|mut file| read(&mut file))
        .unwrap_or_else(Summary::from)
}

fn name_or(from_file: Option<String>, fallback: &[u8]) -> String {
    from_file
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| name_text(fallback))
}

/// Names outside UTF-8 are escaped, not replaced with `\u{fffd}`, so that two
/// different files never end up with the same id.
fn name_text(name: &[u8]) -> String {
    std::str::from_utf8(name).map_or_else(|_| name.escape_ascii().to_string(), str::to_owned)
}
