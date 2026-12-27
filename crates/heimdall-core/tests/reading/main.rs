//! Full reads over folders built with synthetic saves.

mod fixtures;

use std::os::unix::fs::symlink;
use std::time::{SystemTime, UNIX_EPOCH};

use fixtures::{
    CHARACTERS, Character, FARMS, MAIN_FILE, Root, SAVED_AT, SUMMARY, WORLDS, World, encrypt, text,
};
use heimdall_core::saves;
use heimdall_types::{
    Details, Difficulty, FolderState, Game, Save, SaveKind, Season, Warning, WorldMode,
};

fn read_plr(test: &str, plr: impl AsRef<[u8]>) -> Save {
    let root = Root::new(test);
    root.write(&format!("{CHARACTERS}/file.plr"), plr);
    root.save(Game::Terraria)
}

fn read_wld(test: &str, wld: impl AsRef<[u8]>) -> Save {
    let root = Root::new(test);
    root.write(&format!("{WORLDS}/file.wld"), wld);
    root.save(Game::Terraria)
}

fn read_farm(test: &str, summary: impl AsRef<[u8]>, main_file: &str) -> Save {
    let root = Root::new(test);
    root.write(&format!("{FARMS}/Sun_1/SaveGameInfo"), summary)
        .write(&format!("{FARMS}/Sun_1/Sun_1"), main_file);
    root.save(Game::Stardew)
}

/// Without details, the save still shows file name, date and size.
#[track_caller]
fn assert_only_warning(save: &Save, warning: Warning, name: &str, size: usize) {
    assert_eq!(save.warning, Some(warning));
    assert_eq!(save.details, None);
    assert_eq!(save.name, name);
    assert_eq!(save.saved_at, SAVED_AT);
    assert_eq!(save.size, size as u64);
}

fn states(root: &Root) -> [FolderState; 2] {
    Game::FIRST.map(|game| root.game(game).folder)
}

#[test]
fn reads_a_character_and_adds_its_maps() {
    let root = Root::new("character");
    let plr = Character {
        name: "Zoé".as_bytes(),
        difficulty: 2,
        ticks: 1_575_000_000,
        ..Character::default()
    }
    .plr();
    root.write(&format!("{CHARACTERS}/Zo_.plr"), &plr)
        .write(&format!("{CHARACTERS}/Zo_.plr.bak"), [0; 9])
        .write(&format!("{CHARACTERS}/Zo_/guid.map"), [0; 1000])
        .write(&format!("{CHARACTERS}/Zo_/guid.map.bak"), [0; 1000]);
    assert_eq!(
        root.save(Game::Terraria),
        Save {
            id: "terraria/Players/Zo_.plr".into(),
            game: Game::Terraria,
            kind: SaveKind::Character,
            name: "Zoé".into(),
            saved_at: SAVED_AT,
            size: plr.len() as u64 + 1000,
            details: Some(Details::Character {
                difficulty: Some(Difficulty::Hardcore),
                played_ms: 157_500,
            }),
            warning: None,
        }
    );
}

#[test]
fn reads_a_world() {
    let wld = World {
        mode: 2,
        ..World::default()
    }
    .wld();
    assert_eq!(
        read_wld("world", &wld),
        Save {
            id: "terraria/Worlds/file.wld".into(),
            game: Game::Terraria,
            kind: SaveKind::World,
            name: "Earth".into(),
            saved_at: SAVED_AT,
            size: wld.len() as u64,
            details: Some(Details::World {
                seed: "seed".into(),
                width: 4200,
                height: 1200,
                mode: Some(WorldMode::Master),
                times_saved: 42,
            }),
            warning: None,
        }
    );
}

#[test]
fn reads_a_farm_from_direct_children_of_the_root_only() {
    assert_eq!(
        read_farm("farm", SUMMARY, MAIN_FILE),
        Save {
            id: "stardew/Saves/Sun_1".into(),
            game: Game::Stardew,
            kind: SaveKind::Farm,
            name: "Sun & Sea".into(),
            saved_at: SAVED_AT,
            size: (SUMMARY.len() + MAIN_FILE.len()) as u64,
            details: Some(Details::Farm {
                farmer: "Zoé".into(),
                season: Season::Summer,
                day: 28,
                year: 3,
                gold: -5,
                played_ms: 90_000,
            }),
            warning: None,
        }
    );
}

#[test]
fn character_cut_in_the_header_is_incomplete() {
    let character = Character::default();
    let plr = character.plr();
    let header_blocks = character.header().len().next_multiple_of(16);
    for cut in 0..header_blocks {
        let save = read_plr("plr-header", &plr[..cut]);
        assert_only_warning(&save, Warning::Incomplete, "file", cut);
    }
}

#[test]
fn character_cut_inside_a_block_keeps_its_details() {
    let plr = Character::default().plr();
    let save = read_plr("plr-block", &plr[..plr.len() - 1]);
    assert_eq!(save.warning, Some(Warning::Incomplete));
    assert_eq!(save.name, "Ada");
    assert!(save.details.is_some());
}

#[test]
fn world_cut_anywhere_is_incomplete() {
    let world = World::default();
    let wld = world.wld();
    let header = world.header().len();
    for cut in 0..wld.len() {
        let save = read_wld("wld-cuts", &wld[..cut]);
        if cut < header {
            assert_only_warning(&save, Warning::Incomplete, "file", cut);
        } else {
            assert_eq!(save.warning, Some(Warning::Incomplete), "cut at {cut}");
            assert_eq!(save.name, "Earth");
        }
    }
}

#[test]
fn farm_summary_cut_anywhere_is_incomplete() {
    for cut in 0..SUMMARY.len() {
        let save = read_farm("summary-cuts", &SUMMARY.as_bytes()[..cut], MAIN_FILE);
        assert_only_warning(&save, Warning::Incomplete, "Sun_1", cut + MAIN_FILE.len());
    }
}

#[test]
fn farm_with_cut_main_file_keeps_its_details() {
    for cut in 0..MAIN_FILE.len() {
        let save = read_farm("main-cuts", SUMMARY, &MAIN_FILE[..cut]);
        assert_eq!(save.warning, Some(Warning::Incomplete), "cut at {cut}");
        assert!(save.details.is_some());
    }
}

#[test]
fn farm_missing_one_part_is_incomplete() {
    let root = Root::new("farm-parts");
    root.write(&format!("{FARMS}/A_1/SaveGameInfo"), SUMMARY)
        .write(&format!("{FARMS}/B_2/B_2"), MAIN_FILE);
    let saves = root.game(Game::Stardew).saves;
    assert_eq!(saves.len(), 2);
    assert_eq!(saves[0].warning, Some(Warning::Incomplete));
    assert!(saves[0].details.is_some());
    assert_only_warning(&saves[1], Warning::Incomplete, "B_2", MAIN_FILE.len());
}

#[test]
fn only_the_verified_format_range_is_interpreted() {
    for (format, warning) in [
        (i32::MIN, Some(Warning::UnknownFormat)),
        (224, Some(Warning::UnknownFormat)),
        (225, None),
        (329, None),
        (330, Some(Warning::UnknownFormat)),
        (i32::MAX, Some(Warning::UnknownFormat)),
    ] {
        let plr = Character {
            format,
            ..Character::default()
        };
        let wld = World {
            format,
            ..World::default()
        };
        assert_eq!(
            read_plr("plr-format", plr.plr()).warning,
            warning,
            "{format}"
        );
        assert_eq!(
            read_wld("wld-format", wld.wld()).warning,
            warning,
            "{format}"
        );
    }
}

#[test]
fn unexpected_world_structure_is_unknown_format() {
    for (case, world) in [
        (
            "file type",
            World {
                file_type: 3,
                ..World::default()
            },
        ),
        (
            "no sections",
            World {
                sections: 0,
                ..World::default()
            },
        ),
        (
            "too many sections",
            World {
                sections: 65,
                ..World::default()
            },
        ),
        (
            "offset",
            World {
                section_offset: 1,
                ..World::default()
            },
        ),
        (
            "zero height",
            World {
                height: 0,
                ..World::default()
            },
        ),
        (
            "negative height",
            World {
                height: -1,
                ..World::default()
            },
        ),
        (
            "UTF-8",
            World {
                name: b"\xff\xfe",
                ..World::default()
            },
        ),
    ] {
        let wld = world.wld();
        let save = read_wld("wld-structure", &wld);
        assert_eq!(save.warning, Some(Warning::UnknownFormat), "{case}");
        assert_only_warning(&save, Warning::UnknownFormat, "file", wld.len());
    }
}

#[test]
fn unexpected_character_structure_is_unknown_format() {
    let long = [b'a'; 1025];
    for (case, plr) in [
        ("not encrypted", vec![0x55; 64]),
        (
            "UTF-8",
            Character {
                name: b"\xc3\x28",
                ..Character::default()
            }
            .plr(),
        ),
        (
            "long name",
            Character {
                name: &long,
                ..Character::default()
            }
            .plr(),
        ),
        (
            "negative time",
            Character {
                ticks: -1,
                ..Character::default()
            }
            .plr(),
        ),
    ] {
        let save = read_plr("plr-structure", &plr);
        assert_eq!(save.warning, Some(Warning::UnknownFormat), "{case}");
        assert_only_warning(&save, Warning::UnknownFormat, "file", plr.len());
    }
}

#[test]
fn declared_length_beyond_the_file_is_incomplete() {
    let mut data = Character::default().header();
    let name = data.len() - text(b"Ada").len() - 9;
    data.truncate(name);
    data.extend([0xff, 0x07]);
    data.resize(data.len().next_multiple_of(16), 0);
    let save = read_plr("plr-length", encrypt(data));
    assert_eq!(save.warning, Some(Warning::Incomplete));
}

#[test]
fn texts_at_the_cap_are_read_whole() {
    let name = [b'a'; 1024];
    let plr = Character {
        name: &name,
        ..Character::default()
    }
    .plr();
    let wld = World {
        name: &name,
        sections: 64,
        ..World::default()
    }
    .wld();
    for save in [read_plr("plr-cap", plr), read_wld("wld-cap", wld)] {
        assert_eq!(save.warning, None);
        assert_eq!(save.name.len(), name.len());
    }
}

#[test]
fn unknown_difficulty_or_mode_does_not_hide_the_rest() {
    let plr = Character {
        difficulty: 4,
        ..Character::default()
    }
    .plr();
    let wld = World {
        mode: 4,
        ..World::default()
    }
    .wld();
    let character = read_plr("plr-difficulty", plr);
    let world = read_wld("wld-mode", wld);
    assert_eq!((character.warning, world.warning), (None, None));
    assert!(matches!(
        character.details,
        Some(Details::Character {
            difficulty: None,
            ..
        })
    ));
    assert!(matches!(
        world.details,
        Some(Details::World { mode: None, .. })
    ));
}

#[test]
fn unexpected_farm_summary_is_unknown_format() {
    let long = format!("<name>{}<", "a".repeat(1025));
    for (from, to) in [
        ("<name>Zoé<", long.as_str()),
        ("1.6.15.3", "1.7.0"),
        ("<gameVersion>1.6.15.3</gameVersion>", ""),
        ("<seasonForSaveGame>1<", "<seasonForSaveGame>4<"),
        ("<dayOfMonthForSaveGame>28<", "<dayOfMonthForSaveGame>29<"),
        ("<yearForSaveGame>3<", "<yearForSaveGame>0<"),
        ("<money>-5<", "<money>plenty<"),
        ("<money>-5<", "<money>9007199254740992<"),
        ("<money>-5<", "<money>-9007199254740992<"),
        (
            "<millisecondsPlayed>90000<",
            "<millisecondsPlayed>9007199254740992<",
        ),
        ("&amp;", "&bogus;"),
        ("</friend>", "</pal>"),
        ("Farmer", "Else"),
    ] {
        assert!(SUMMARY.contains(from));
        let summary = SUMMARY.replace(from, to);
        let save = read_farm("summary-structure", &summary, MAIN_FILE);
        assert_eq!(save.warning, Some(Warning::UnknownFormat), "{from}");
        assert_eq!((save.details, save.name.as_str()), (None, "Sun_1"));
    }
}

#[test]
fn farm_summary_with_invalid_utf8_is_unknown_format() {
    let mut summary = SUMMARY.as_bytes().to_vec();
    let name = SUMMARY.find("Zoé").unwrap();
    summary[name] = 0xff;
    let save = read_farm("summary-utf8", summary, MAIN_FILE);
    assert_eq!(save.warning, Some(Warning::UnknownFormat));
}

#[test]
fn blank_name_falls_back_to_the_file_name() {
    let plr = Character {
        name: b" ",
        ..Character::default()
    }
    .plr();
    let summary = SUMMARY.replace("<farmName>Sun &amp; Se&#97;</farmName>", "<farmName />");
    let character = read_plr("plr-no-name", plr);
    let farm = read_farm("farm-no-name", summary, MAIN_FILE);
    assert_eq!((character.name.as_str(), character.warning), ("file", None));
    assert_eq!((farm.name.as_str(), farm.warning), ("Sun_1", None));
}

#[test]
fn ignores_what_is_not_a_save() {
    let root = Root::new("ignored");
    let plr = Character::default().plr();
    root.write(&format!("{CHARACTERS}/a.plr.bak"), &plr)
        .write(&format!("{CHARACTERS}/.trashed-1-a.plr"), &plr)
        .write(&format!("{CHARACTERS}/a.plr.tmp"), &plr)
        .write(&format!("{CHARACTERS}/.plr"), &plr)
        .folder(&format!("{CHARACTERS}/folder.plr"))
        .write(&format!("{WORLDS}/a.wld.bak"), World::default().wld())
        .write(&format!("{FARMS}/steam_autocloud.vdf"), "x")
        .write(&format!("{FARMS}/Sun_1/Sun_1_old"), MAIN_FILE)
        .write(&format!("{FARMS}/Sun_1/SaveGameInfo_old"), SUMMARY)
        .folder(&format!("{FARMS}/Empty_2"));
    for game in Game::FIRST {
        let read = root.game(game);
        assert_eq!((read.folder, read.saves), (FolderState::Read, vec![]));
    }
}

#[test]
fn old_farm_copies_do_not_count_towards_the_size() {
    let root = Root::new("farm-old");
    root.write(&format!("{FARMS}/Sun_1/SaveGameInfo"), SUMMARY)
        .write(&format!("{FARMS}/Sun_1/Sun_1"), MAIN_FILE)
        .write(&format!("{FARMS}/Sun_1/SaveGameInfo_old"), SUMMARY)
        .write(&format!("{FARMS}/Sun_1/Sun_1_old"), MAIN_FILE);
    let size = (SUMMARY.len() + MAIN_FILE.len()) as u64;
    assert_eq!(root.save(Game::Stardew).size, size);
}

#[test]
fn symbolic_links_are_not_followed() {
    let root = Root::new("links");
    root.write("outside/a.plr", Character::default().plr())
        .write("outside/saves/Sun_1/SaveGameInfo", SUMMARY)
        .write("outside/saves/Sun_1/Sun_1", MAIN_FILE)
        .folder(CHARACTERS)
        .folder("com.chucklefish.stardewvalley/files");
    symlink(
        root.path("outside/a.plr"),
        root.path(&format!("{CHARACTERS}/a.plr")),
    )
    .unwrap();
    symlink(root.path("outside/saves"), root.path(FARMS)).unwrap();
    assert_eq!(root.game(Game::Terraria).saves, []);
    let stardew = root.game(Game::Stardew);
    assert_eq!(
        (stardew.folder, stardew.saves),
        (FolderState::Failed, vec![])
    );
}

#[test]
fn bad_save_does_not_affect_its_neighbors() {
    let root = Root::new("neighbors");
    root.write(
        &format!("{CHARACTERS}/good.plr"),
        Character::default().plr(),
    )
    .write(&format!("{CHARACTERS}/bad.plr"), [0; 5])
    .write(&format!("{WORLDS}/bad.wld"), [0xff; 500])
    .write(&format!("{FARMS}/Bad_1/SaveGameInfo"), [0xff; 500])
    .write(&format!("{FARMS}/Sun_1/SaveGameInfo"), SUMMARY)
    .write(&format!("{FARMS}/Sun_1/Sun_1"), MAIN_FILE);
    let good = |game| {
        let saves = root.game(game).saves;
        let good = saves.iter().filter(|s| s.warning.is_none()).count();
        (good, saves.len())
    };
    assert_eq!(good(Game::Terraria), (1, 3));
    assert_eq!(good(Game::Stardew), (1, 2));
}

/// Does not hold for root, which can read everything.
#[test]
fn denied_access_warns_on_a_file_and_fails_on_a_folder() {
    let root = Root::new("permissions");
    let plr = Character::default().plr();
    let locked = format!("{CHARACTERS}/locked.plr");
    root.write(&locked, &plr)
        .permissions(&locked, 0)
        .folder(FARMS)
        .permissions(FARMS, 0);
    let save = root.save(Game::Terraria);
    let states = states(&root);
    root.permissions(FARMS, 0o700);
    assert_only_warning(&save, Warning::Unreadable, "locked", plr.len());
    assert_eq!(states, [FolderState::Failed, FolderState::Read]);
}

#[test]
fn failed_folder_does_not_hide_the_other_one_of_the_same_game() {
    let root = Root::new("half-failure");
    root.write(&format!("{CHARACTERS}/a.plr"), Character::default().plr())
        .write(WORLDS, "a file in the folder's place");
    let terraria = root.game(Game::Terraria);
    assert_eq!(terraria.folder, FolderState::Failed);
    assert_eq!(terraria.saves.len(), 1);
}

#[test]
fn absent_folder_is_missing() {
    let root = Root::new("missing");
    assert_eq!(states(&root), [FolderState::Missing; 2]);
    root.folder("com.chucklefish.stardewvalley/files")
        .folder(WORLDS);
    assert_eq!(states(&root), [FolderState::Missing, FolderState::Read]);

    let missing = saves::read(&root.path("bogus"));
    assert_eq!(missing.games.len(), Game::ALL.len());
    assert!(
        missing
            .games
            .iter()
            .all(|g| g.folder == FolderState::Missing)
    );
}

#[test]
fn sorts_characters_first_then_newest_to_oldest() {
    let root = Root::new("order");
    for (path, date) in [
        (format!("{WORLDS}/new.wld"), 9000),
        (format!("{CHARACTERS}/old.plr"), 1000),
        (format!("{CHARACTERS}/b.plr"), 2000),
        (format!("{CHARACTERS}/a.plr"), 2000),
    ] {
        root.write_at(&path, [], date);
    }
    let names: Vec<_> = root
        .game(Game::Terraria)
        .saves
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(names, ["a", "b", "old", "new"]);
}

#[test]
fn taken_at_uses_the_system_clock() {
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    };
    let root = Root::new("clock");
    let before = now();
    let taken_at = saves::read(&root.path("")).taken_at;
    assert!((before..=now()).contains(&taken_at));
}
