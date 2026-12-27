//! Walks the games' folders and builds the list of saves.

use std::cmp::Reverse;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use heimdall_types::games::{Names, Saves, Unit};
use heimdall_types::{FolderState, Game, GameSaves, Save, SaveKind, Warning};

use super::folder::{EntryKind, Folder, Metadata};
use super::location::{self, Location, Part, TEMPORARY};
use super::{MAX_TEXT, Summary, character, inside, io_warning, region, stardew, world};

const FARM_SUMMARY: &[u8] = b"SaveGameInfo";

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
                    untouched: Vec::new(),
                },
            }
        })
        .collect()
}

fn read_game(game: Game, package: &Folder) -> GameSaves {
    let mut state = FolderState::Missing;
    let mut saves = Vec::new();
    for kind in game.description().saves {
        let (kind_state, found) = read_folder(package, game, kind);
        state = combine(state, kind_state);
        saves.extend(found);
    }
    saves.sort_by_cached_key(|s| (s.kind == SaveKind::World, Reverse(s.saved_at), s.id.clone()));
    let (untouched, saves) = saves.into_iter().partition(Save::is_untouched);
    GameSaves {
        game,
        folder: state,
        // Only who looks at the backups can tell.
        interrupted: false,
        interrupted_saves: Vec::new(),
        saves,
        untouched,
    }
}

/// The folder with every save of this kind.
pub fn open_saves(root: &Path, game: Game, saves: &'static Saves) -> io::Result<Folder> {
    let package = Folder::open(root)?.subfolder(game.package().as_bytes())?;
    open_root(&package, game, saves)
}

/// The one place where the game keeps these saves. An empty folder in another place is
/// nothing, but with saves in two there is no telling which ones the game reads. With
/// nothing in either it is `NotFound`, until the game shows which one it uses.
fn open_root(package: &Folder, game: Game, saves: &'static Saves) -> io::Result<Folder> {
    let mut found = Vec::new();
    for root in saves.roots {
        match open_path(package, root) {
            Ok(folder) => found.push(folder),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    if found.len() > 1 {
        let mut used = Vec::new();
        for folder in found {
            // A replacement cut short may have left nothing else that shows.
            if !list(&folder, game, saves)?.is_empty() || has_traces(&folder)? {
                used.push(folder);
            }
        }
        found = used;
    }
    let folder = found.pop().ok_or(io::ErrorKind::NotFound)?;
    if found.is_empty() {
        Ok(folder)
    } else {
        Err(io::Error::other("saves in more than one place"))
    }
}

/// Whether Heimdall was in the middle of something here, or in the folder of a save.
fn has_traces(folder: &Folder) -> io::Result<bool> {
    let is_trace = |name: &[u8]| name.starts_with(TEMPORARY.as_bytes());
    for name in folder.all_names()? {
        let name = name?;
        if is_trace(&name) {
            return Ok(true);
        }
        let metadata = folder.metadata(&name)?;
        if metadata.is_none_or(|metadata| metadata.kind != EntryKind::Folder) {
            continue;
        }
        for name in folder.subfolder(&name)?.all_names()? {
            if is_trace(&name?) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// `None` when `folder` does not have this save.
pub fn read_one(folder: &Folder, location: &Location) -> Option<Save> {
    let name = location.name().as_bytes();
    read_save(folder, location.game(), location.saves(), name)
}

fn read_save(folder: &Folder, game: Game, saves: &'static Saves, name: &[u8]) -> Option<Save> {
    let id = location::id(game, saves, &name_text(name));
    match saves.kind {
        SaveKind::Farm => read_farm(folder, id, name),
        SaveKind::Character => read_character(folder, id, name),
        SaveKind::World => read_world(folder, id, name),
        SaveKind::Region => read_region(folder, id, game, saves, name),
        SaveKind::Plain => read_plain(folder, id, game, saves, name),
    }
}

/// Reads each name in the folder. If listing fails midway, what was already read
/// still counts.
fn read_folder(package: &Folder, game: Game, kind: &'static Saves) -> (FolderState, Vec<Save>) {
    let mut saves = Vec::new();
    let result = open_root(package, game, kind)
        .and_then(|folder| list_into(&folder, game, kind, &mut saves));
    let state = result.map_or_else(|error| state_from(&error), |()| FolderState::Read);
    (state, saves)
}

fn list(folder: &Folder, game: Game, kind: &'static Saves) -> io::Result<Vec<Save>> {
    let mut saves = Vec::new();
    list_into(folder, game, kind, &mut saves)?;
    Ok(saves)
}

fn list_into(
    folder: &Folder,
    game: Game,
    kind: &'static Saves,
    saves: &mut Vec<Save>,
) -> io::Result<()> {
    if let Unit::Folder {
        names: Names::Only(names),
        ..
    } = &kind.unit
    {
        let names = names.iter().map(|(name, _)| name.as_bytes());
        saves.extend(names.filter_map(|name| read_save(folder, game, kind, name)));
        return Ok(());
    }
    for name in folder.names()? {
        saves.extend(read_save(folder, game, kind, &name?));
    }
    Ok(())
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

/// A game may create its folders at different times: one is enough.
fn combine(a: FolderState, b: FolderState) -> FolderState {
    match (a, b) {
        (FolderState::Failed, _) | (_, FolderState::Failed) => FolderState::Failed,
        (FolderState::Read, _) | (_, FolderState::Read) => FolderState::Read,
        (FolderState::Missing, FolderState::Missing) => FolderState::Missing,
    }
}

/// Of a game without a reader: what can be told from outside the files.
fn read_plain(
    folder: &Folder,
    id: String,
    game: Game,
    saves: &'static Saves,
    name: &[u8],
) -> Option<Save> {
    let (kind, fallback) = match &saves.unit {
        Unit::File { extension } => (EntryKind::File, name.strip_suffix(extension.as_bytes())?),
        Unit::Folder { .. } => (EntryKind::Folder, name),
    };
    let metadata = find(folder, name, kind)?;
    let location = str::from_utf8(name)
        .ok()
        .and_then(|name| Location::new(game, saves, name));
    let parts = match &location {
        Some(location) => plain_parts(folder, location),
        // Its files could not be told apart from those of another one.
        None => Err(io::ErrorKind::InvalidData.into()),
    };
    let label = match &saves.unit {
        Unit::Folder {
            names: Names::Only(names),
            ..
        } => names
            .iter()
            .find(|(only, _)| only.as_bytes() == name)
            .map(|(_, label)| (*label).to_owned()),
        Unit::Folder { .. } | Unit::File { .. } => saves
            .label
            .and_then(|label| read_label(folder, name, label)),
    };
    let (saved_at, size, warning) = match parts {
        Ok(parts) if parts.is_empty() => return None,
        Ok(parts) => {
            let has_main = parts
                .iter()
                .any(|(part, m)| *part == Part::Main && m.size > 0);
            let sizes = parts.iter().map(|(_, metadata)| metadata.size);
            (
                parts.iter().map(|(_, m)| m.saved_at).max().unwrap_or(0),
                sizes.fold(0, u64::saturating_add),
                (!has_main).then_some(Warning::Incomplete),
            )
        }
        Err(_) => (metadata.saved_at, metadata.size, Some(Warning::Unreadable)),
    };
    Some(Save {
        id,
        game,
        kind: saves.kind,
        name: name_or(label, fallback),
        saved_at,
        size,
        details: None,
        warning,
    })
}

/// The files as those of any other game, and from inside them what tells how far it went.
fn read_region(
    folder: &Folder,
    id: String,
    game: Game,
    saves: &'static Saves,
    name: &[u8],
) -> Option<Save> {
    let mut save = read_plain(folder, id, game, saves, name)?;
    if save.warning.is_some() {
        return Some(save);
    }
    let location = Location::new(game, saves, str::from_utf8(name).ok()?)?;
    let summary = folder
        .subfolder(name)
        .map_err(io_warning)
        .and_then(|own| summarize_region(&own, &location))
        .unwrap_or_else(Summary::from);
    save.name = name_or(summary.name, name);
    save.details = summary.details;
    save.warning = summary.warning;
    Some(save)
}

fn summarize_region(own: &Folder, location: &Location) -> Result<Summary, Warning> {
    let main = location.path(&Part::Main).as_bytes();
    let map = region::read(&mut own.file(main).map_err(io_warning)?)?;
    let played = inside::fallbacks(own, location.saves()).map_err(io_warning)?;
    let is_there = |file: &str| {
        let metadata = own.metadata(file.as_bytes()).map_err(io_warning)?;
        Ok(metadata.is_some_and(|metadata| metadata.kind == EntryKind::File))
    };
    // The game only makes an older copy of a city that the person has saved.
    let mut created = map.created;
    for copy in played.keys() {
        if let Some(file) = copy.strip_suffix(".backup")
            && is_there(file)?
        {
            created.insert(file.to_owned());
        }
    }
    let open = |file: &str| {
        own.file(file.as_bytes())
            .map_err(|error| match error.kind() {
                // The map and the files do not agree, and nobody knows why.
                io::ErrorKind::NotFound => Warning::UnknownFormat,
                _ => io_warning(error),
            })
    };
    let details = region::details(map.id, created, open);
    Ok(Summary {
        name: map.name,
        warning: details.as_ref().err().copied(),
        details: details.ok(),
    })
}

fn plain_parts(shared: &Folder, location: &Location) -> io::Result<Vec<(Part, Metadata)>> {
    let own = match location.own_folder() {
        Some(name) => match shared.metadata(name.as_bytes())? {
            Some(metadata) if metadata.kind == EntryKind::Folder => {
                Some(shared.subfolder(name.as_bytes())?)
            }
            _ => None,
        },
        None => None,
    };
    let folder = if location.is_in_own_folder(&Part::Main) {
        own.as_ref()
    } else {
        Some(shared)
    };
    let main = location.path(&Part::Main).as_bytes();
    let main = match folder
        .map(|folder| folder.metadata(main))
        .transpose()?
        .flatten()
    {
        Some(main) if main.kind != EntryKind::File => {
            return Err(io::Error::other("something else has the save's name"));
        }
        main => main,
    };
    let mut parts = inside_parts(own.as_ref(), location)?;
    parts.extend(main.map(|main| (Part::Main, main)));
    inside::check(parts.iter().map(|(_, m)| m), location.saves().limits)?;
    Ok(parts)
}

/// The files of a save but the main one and the summary.
pub fn inside_parts(
    own: Option<&Folder>,
    location: &Location,
) -> io::Result<Vec<(Part, Metadata)>> {
    let Some(own) = own else {
        return Ok(Vec::new());
    };
    let mut files = inside::files(own, location.saves())?;
    if location.is_in_own_folder(&Part::Main) {
        // It has a role of its own.
        files.remove(location.path(&Part::Main));
    }
    let parts = files.into_iter().map(|(path, metadata)| {
        let part = Part::Inside(path);
        if location.allows(&part) {
            Ok((part, metadata))
        } else {
            Err(io::Error::other("a name that no backup takes"))
        }
    });
    parts.collect()
}

fn read_label(folder: &Folder, name: &[u8], label: &str) -> Option<String> {
    let file = folder.subfolder(name).ok()?.file(label.as_bytes()).ok()?;
    let mut text = Vec::new();
    file.take(MAX_TEXT as u64).read_to_end(&mut text).ok()?;
    let text = String::from_utf8_lossy(&text);
    let line = text.lines().next()?;
    Some(line.chars().filter(|c| !c.is_control()).collect())
}

fn read_character(folder: &Folder, id: String, name: &[u8]) -> Option<Save> {
    let stem = name.strip_suffix(b".plr")?;
    let metadata = find(folder, name, EntryKind::File)?;
    let summary = summarize(folder, name, character::read);
    let (maps, maps_warning) = match maps_size(folder, stem) {
        Ok(size) => (size, None),
        Err(error) => (0, Some(io_warning(error))),
    };
    Some(Save {
        id,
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

fn read_world(folder: &Folder, id: String, name: &[u8]) -> Option<Save> {
    let stem = name.strip_suffix(b".wld")?;
    let metadata = find(folder, name, EntryKind::File)?;
    let summary = summarize(folder, name, world::read);
    Some(Save {
        id,
        game: Game::Terraria,
        kind: SaveKind::World,
        name: name_or(summary.name, stem),
        saved_at: metadata.saved_at,
        size: metadata.size,
        details: summary.details,
        warning: summary.warning,
    })
}

fn read_farm(farms: &Folder, id: String, name: &[u8]) -> Option<Save> {
    let metadata = find(farms, name, EntryKind::Folder)?;
    let (files, summary) = match farms.subfolder(name) {
        Ok(folder) => read_farm_files(&folder, name)?,
        Err(error) => (Vec::new(), io_warning(error).into()),
    };
    Some(Save {
        id,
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
