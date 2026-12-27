//! Runs over a temporary phone: the games' folders, a store and a fake `/proc`.

mod adopt;
mod leftovers;
mod parcel;
mod plain;
mod region;
mod shared_store;
mod unchanged;
mod unlock;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use heimdall_types::{Backup, Game, RestoreFailure, Restored, Warning};

use super::disk::{Disk, Step};
use super::failure::Failure;
use super::processes::Processes;
use super::vault::{self, Vault};
use super::{KEPT_PER_SAVE, system};
use crate::saves;

const TERRARIA: &str = "com.and.games505.TerrariaPaid";
const STARDEW: &str = "com.chucklefish.stardewvalley";
const PLAYERS: &str = "data/com.and.games505.TerrariaPaid/Players";
const WORLDS: &str = "data/com.and.games505.TerrariaPaid/Worlds";
const FARMS: &str = "data/com.chucklefish.stardewvalley/files/Saves";
const TOWNS: &str = "data/com.example.tinytown/files/worlds";
const TOWN: &str = "invented/worlds/oak";
const CHARACTER: &str = "terraria/Players/ada.plr";
const WORLD: &str = "terraria/Worlds/earth.wld";
const FARM: &str = "stardew/Saves/Sun_1";

const PENDING: [&str; 4] = [
    ".pending-stardew",
    ".pending-terraria",
    ".pending-theotown",
    ".pending-invented",
];

const SAVED_AT: u64 = 1_700_000_000_123;
const NOW: u64 = 1_800_000_000_000;

fn at(milliseconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(milliseconds)
}

fn now() -> SystemTime {
    at(NOW)
}

fn never_fails(_: Step) -> io::Result<()> {
    Ok(())
}

/// Path and content of each file under a folder.
type Files = BTreeMap<String, String>;

fn files(pairs: &[(&str, &str)]) -> Files {
    pairs
        .iter()
        .map(|(path, data)| ((*path).to_owned(), (*data).to_owned()))
        .collect()
}

/// Deleted at the end.
struct Phone {
    root: PathBuf,
    data: PathBuf,
    store: PathBuf,
    proc: PathBuf,
}

impl Phone {
    fn new(test: &str) -> Self {
        // The folder Cargo gives to integration tests, next to the binaries.
        let target = std::env::current_exe().unwrap();
        let root = target.ancestors().nth(3).unwrap().join("tmp").join(test);
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let phone = Self {
            data: root.join("data"),
            store: root.join("app/backups"),
            proc: root.join("proc"),
            root,
        };
        for folder in [PLAYERS, WORLDS, FARMS, "app"] {
            fs::create_dir_all(phone.root.join(folder)).unwrap();
        }
        phone.process(1, "/system/bin/init\0second_stage");
        phone
    }

    fn write(&self, relative: &str, data: impl AsRef<[u8]>) -> &Self {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(at(SAVED_AT)).unwrap();
        self
    }

    fn process(&self, pid: u32, command: &str) {
        let folder = self.proc.join(pid.to_string());
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("cmdline"), command).unwrap();
    }

    fn processes(&self) -> Processes<'_> {
        Processes {
            proc: &self.proc,
            // Makes every fake process belong to someone else.
            own_uid: fs::metadata(&self.proc).unwrap().uid() + 1,
            first_app_uid: 0,
        }
    }

    fn vault<'a>(&'a self, before: &'a dyn Fn(Step) -> io::Result<()>) -> Vault<'a> {
        Vault {
            root: &self.data,
            store: &self.store,
            processes: self.processes(),
            now: &now,
            disk: Disk { before },
        }
    }

    fn create(&self, save_id: &str) -> String {
        self.vault(&never_fails).create(save_id).unwrap()
    }

    fn restore(&self, id: &str) -> Result<Restored, Failure> {
        self.vault(&never_fails).restore(id)
    }

    fn list(&self) -> Vec<Backup> {
        vault::list(&self.store).unwrap().backups
    }

    fn ids(&self) -> Vec<String> {
        self.list().into_iter().map(|backup| backup.id).collect()
    }

    fn files(&self, relative: &str) -> Files {
        fn walk(base: &Path, folder: &Path, files: &mut Files) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(base, &path, files);
                } else {
                    let name = path.strip_prefix(base).unwrap().to_str().unwrap();
                    let data = String::from_utf8(fs::read(&path).unwrap());
                    let data = data.unwrap_or_else(|e| e.as_bytes().escape_ascii().to_string());
                    files.insert(name.to_owned(), data);
                }
            }
        }
        let mut files = Files::new();
        let base = self.root.join(relative);
        walk(&base, &base, &mut files);
        files
    }

    /// Without Heimdall's own temporary files.
    fn visible(&self, relative: &str) -> Files {
        let mut files = self.files(relative);
        files.retain(|path, _| !path.contains(".heimdall-"));
        files
    }

    /// Whether some listed backup holds exactly these contents.
    fn has_backup_of(&self, version: &Files) -> bool {
        let mut wanted: Vec<_> = version.values().cloned().collect();
        wanted.sort();
        self.ids().iter().any(|id| {
            let mut stored = self.files(&format!("app/backups/{id}"));
            stored.remove("manifest.json").unwrap();
            let mut stored: Vec<_> = stored.into_values().collect();
            stored.sort();
            stored == wanted
        })
    }

    fn pending(&self) -> usize {
        PENDING
            .iter()
            .filter(|name| self.store.join(name).exists())
            .count()
    }

    fn metadata(&self, relative: &str) -> fs::Metadata {
        fs::metadata(self.root.join(relative)).unwrap()
    }

    /// Edits the manifest of a backup.
    fn forge(&self, id: &str, from: &str, to: &str) {
        let path = self.store.join(id).join("manifest.json");
        let manifest = fs::read_to_string(&path).unwrap();
        assert!(manifest.contains(from), "{from} not in {manifest}");
        fs::write(path, manifest.replace(from, to)).unwrap();
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.root) {
            eprintln!("left behind {}: {error}", self.root.display());
        }
    }
}

#[test]
fn a_backup_lists_the_save_as_it_was() {
    let phone = Phone::new("backup-list");
    assert_eq!(phone.list(), []);
    phone
        .write(&format!("{FARMS}/Sun_1/Sun_1"), "main")
        .write(&format!("{FARMS}/Sun_1/Sun_1_old"), "main of yesterday")
        .write(&format!("{FARMS}/Sun_1/SaveGameInfo"), "summary")
        .write(&format!("{PLAYERS}/ada.plr"), "character")
        .write(&format!("{PLAYERS}/ada.plr.bak"), "copy")
        .write(&format!("{PLAYERS}/ada/guid.map"), "map")
        .write(&format!("{PLAYERS}/ada/guid.map.bak"), "copy")
        .write(&format!("{WORLDS}/earth.wld"), "world");
    let saves: Vec<_> = saves::read(&phone.data)
        .games
        .into_iter()
        .flat_map(|game| game.saves)
        .collect();
    let ids = [FARM, CHARACTER, WORLD].map(|id| phone.create(id));

    let list = phone.list();
    let newest_first = list.iter().rev().map(|backup| &backup.id);
    assert!(newest_first.eq(&ids));
    for backup in &list {
        assert!(saves.contains(&backup.save));
        assert_eq!(backup.save.saved_at, SAVED_AT);
    }
    assert_eq!(list[2].created_at, NOW);
    assert!(phone.has_backup_of(&files(&[("a", "main"), ("b", "summary")])));
    assert!(phone.has_backup_of(&files(&[("a", "character"), ("b", "map")])));
    assert!(phone.has_backup_of(&files(&[("a", "world")])));
}

#[test]
fn restoring_brings_the_exact_version_back_as_the_newest() {
    let phone = Phone::new("backup-restore");
    phone
        .write(&format!("{PLAYERS}/ada.plr"), "first")
        .write(&format!("{PLAYERS}/ada/a.map"), "first map");
    let first = phone.create(CHARACTER);
    phone
        .write(&format!("{PLAYERS}/ada.plr"), "second")
        .write(&format!("{PLAYERS}/ada/a.map.bak"), "game copy")
        .write(&format!("{PLAYERS}/ada/b.map"), "second map")
        .write(&format!("{PLAYERS}/bob.plr"), "other");

    let replaced = phone.restore(&first).unwrap().replaced.unwrap();
    assert_eq!(
        phone.files(PLAYERS),
        files(&[
            ("ada.plr", "first"),
            ("ada/a.map", "first map"),
            ("ada/a.map.bak", "game copy"),
            ("bob.plr", "other"),
        ])
    );
    let main = phone.metadata(&format!("{PLAYERS}/ada.plr"));
    assert_eq!(main.modified().unwrap(), now());
    let undone = phone.list().into_iter().find(|b| b.id == replaced).unwrap();
    assert_eq!(undone.save.saved_at, SAVED_AT);

    phone.restore(&replaced).unwrap();
    let files = phone.files(PLAYERS);
    assert_eq!(files["ada.plr"], "second");
    assert_eq!(files["ada/b.map"], "second map");
}

#[test]
fn restoring_recreates_a_deleted_save_open_to_the_game() {
    let phone = Phone::new("backup-recreate");
    phone
        .write(&format!("{FARMS}/Sun_1/Sun_1"), "main")
        .write(&format!("{FARMS}/Sun_1/SaveGameInfo"), "summary");
    let id = phone.create(FARM);
    fs::remove_dir_all(phone.root.join(FARMS).join("Sun_1")).unwrap();

    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    assert_eq!(phone.restore(&id).unwrap().replaced, None);
    let mode = |relative: &str| phone.metadata(&format!("{FARMS}/{relative}")).mode() & 0o777;
    assert_eq!(mode("Sun_1"), 0o777);
    assert_eq!(mode("Sun_1/Sun_1"), 0o666);
    assert_eq!(mode("Sun_1/SaveGameInfo"), 0o666);
    assert_eq!(
        phone.files(FARMS),
        files(&[("Sun_1/Sun_1", "main"), ("Sun_1/SaveGameInfo", "summary")])
    );
}

#[test]
fn a_damaged_save_can_be_backed_up_and_replaced() {
    let phone = Phone::new("backup-damaged-save");
    phone
        .write(&format!("{FARMS}/Sun_1/Sun_1"), "main")
        .write(&format!("{FARMS}/Sun_1/SaveGameInfo"), "summary");
    let id = phone.create(FARM);
    fs::remove_file(phone.root.join(FARMS).join("Sun_1/Sun_1")).unwrap();
    // There is no way back to a save without its main file.
    assert_eq!(phone.restore(&id).unwrap().replaced, None);
    let copy = phone.list().remove(0);
    assert_ne!(copy.id, id);
    assert!(copy.save.warning.is_some_and(|w| w != Warning::Unreadable));
    assert_eq!(phone.files(FARMS)["Sun_1/Sun_1"], "main");
}

#[test]
fn a_backup_without_the_main_file_is_kept_but_never_restored() {
    let phone = Phone::new("backup-without-main");
    phone.write(&format!("{FARMS}/Sun_1/SaveGameInfo"), "summary");
    let id = phone.create(FARM);
    phone.write(&format!("{FARMS}/Sun_1/Sun_1"), "main");
    let before = phone.files("");
    let untouched = |_| panic!("touched the disk");
    let result = phone.vault(&untouched).restore(&id);
    assert!(matches!(result, Err(Failure::IncompleteBackup)));
    assert_eq!(phone.files(""), before);
    assert_eq!(phone.ids(), [id]);
}

#[test]
fn going_back_and_forth_keeps_every_other_version() {
    let phone = Phone::new("backup-back-and-forth");
    let main = format!("{WORLDS}/earth.wld");
    let made: Vec<_> = (0..KEPT_PER_SAVE)
        .map(|version| {
            phone.write(&main, format!("version {version}"));
            phone.create(WORLD)
        })
        .collect();
    let others = &made[1..KEPT_PER_SAVE - 1];
    let mut target = made[0].clone();
    let last = format!("version {}", KEPT_PER_SAVE - 1);
    for version in ["version 0", &last].repeat(3) {
        let replaced = phone.restore(&target).unwrap().replaced.unwrap();
        assert_eq!(phone.files(WORLDS)["earth.wld"], version);
        let ids = phone.ids();
        assert_eq!(ids.len(), KEPT_PER_SAVE);
        assert!(others.iter().all(|id| ids.contains(id)));
        target = replaced;
    }
}

#[test]
fn a_reused_backup_is_not_the_first_to_go() {
    let phone = Phone::new("backup-reused-is-newest");
    let main = format!("{WORLDS}/earth.wld");
    let made: Vec<_> = (0..KEPT_PER_SAVE)
        .map(|version| {
            phone.write(&main, format!("version {version}"));
            phone.create(WORLD)
        })
        .collect();
    phone.restore(&made[0]).unwrap();
    let replaced = phone.restore(&made[1]).unwrap().replaced.unwrap();
    phone.write(&main, "played");
    phone.create(WORLD);
    assert!(phone.ids().contains(&replaced));
    phone.restore(&replaced).unwrap();
    assert_eq!(phone.files(WORLDS)["earth.wld"], "version 0");
}

#[test]
fn restoring_the_version_in_place_still_makes_it_the_newest() {
    let phone = Phone::new("backup-same-version");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    let replaced = phone.restore(&id).unwrap().replaced;
    let main = phone.metadata(&format!("{WORLDS}/earth.wld"));
    assert_eq!(main.modified().unwrap(), now());
    assert_eq!(phone.ids(), [replaced.unwrap()]);
}

#[test]
fn a_corrupted_backup_does_not_stand_for_the_current_version() {
    let phone = Phone::new("backup-reuse-corrupted");
    phone.write(&format!("{WORLDS}/earth.wld"), "first");
    let first = phone.create(WORLD);
    phone.write(&format!("{WORLDS}/earth.wld"), "other");
    let corrupted = phone.create(WORLD);
    fs::write(phone.store.join(&corrupted).join("0"), "0ther").unwrap();

    let replaced = phone.restore(&first).unwrap().replaced.unwrap();
    assert_ne!(replaced, corrupted);
    phone.restore(&replaced).unwrap();
    assert_eq!(phone.files(WORLDS)["earth.wld"], "other");
}

#[test]
fn a_backup_of_another_save_does_not_stand_for_this_one() {
    let phone = Phone::new("backup-reuse-other-save");
    phone.write(&format!("{WORLDS}/earth.wld"), "first");
    let first = phone.create(WORLD);
    phone
        .write(&format!("{WORLDS}/earth.wld"), "twin")
        .write(&format!("{WORLDS}/mars.wld"), "twin");
    let twin = phone.create("terraria/Worlds/mars.wld");
    let replaced = phone.restore(&first).unwrap().replaced.unwrap();
    assert_ne!(replaced, twin);
    phone.restore(&replaced).unwrap();
    assert_eq!(phone.files(WORLDS)["earth.wld"], "twin");
}

#[test]
fn a_recreated_folder_keeps_the_group_of_the_others() {
    let phone = Phone::new("backup-setgid");
    phone.write(&format!("{FARMS}/Sun_1/Sun_1"), "main");
    let id = phone.create(FARM);
    let farms = phone.root.join(FARMS);
    fs::remove_dir_all(farms.join("Sun_1")).unwrap();
    fs::set_permissions(&farms, fs::Permissions::from_mode(0o2777)).unwrap();
    phone.restore(&id).unwrap();
    let mode = phone.metadata(&format!("{FARMS}/Sun_1")).mode();
    assert_eq!(mode & 0o7777, 0o2777);
}

/// Restores `id` while the storage ignores the change of mode of `path`.
fn restore_ignoring_mode(phone: &Phone, id: &str, path: &str) -> Result<Restored, Failure> {
    let path = phone.root.join(path);
    let before = |step| {
        if step == Step::Check && path.exists() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Ok(())
    };
    phone.vault(&before).restore(id)
}

#[test]
fn a_file_the_game_could_not_open_never_replaces_the_save() {
    let phone = Phone::new("backup-closed-file");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    phone.write(&format!("{WORLDS}/earth.wld"), "newer");
    for name in [".heimdall-0.old", ".heimdall-0.new"] {
        let result = restore_ignoring_mode(&phone, &id, &format!("{WORLDS}/{name}"));
        assert!(matches!(result, Err(Failure::Disk(_))), "{name}");
        assert_eq!(phone.files(WORLDS), files(&[("earth.wld", "newer")]));
        assert_eq!(phone.ids(), [id.as_str()]);
    }
}

#[test]
fn a_folder_the_game_could_not_open_is_not_left_behind() {
    let phone = Phone::new("backup-closed-folder");
    phone.write(&format!("{FARMS}/Sun_1/Sun_1"), "main");
    let id = phone.create(FARM);
    let folder = phone.root.join(FARMS).join("Sun_1");
    fs::remove_dir_all(&folder).unwrap();
    let result = restore_ignoring_mode(&phone, &id, &format!("{FARMS}/Sun_1"));
    assert!(matches!(result, Err(Failure::Disk(_))));
    assert!(!folder.exists());
    assert_eq!(phone.pending(), 0);
}

#[test]
fn files_that_differ_only_by_case_are_refused() {
    let phone = Phone::new("backup-case");
    phone
        .write(&format!("{PLAYERS}/ada.plr"), "first")
        .write(&format!("{PLAYERS}/ada/a.map"), "map");
    let id = phone.create(CHARACTER);
    let folder = phone.root.join(PLAYERS);
    fs::rename(folder.join("ada/a.map"), folder.join("ada/A.map")).unwrap();
    let before = phone.files(PLAYERS);
    assert!(matches!(phone.restore(&id), Err(Failure::NamesCollide)));
    assert_eq!(phone.files(PLAYERS), before);
    assert_eq!(phone.ids(), [id.as_str()]);

    // The map of a deleted character is in the way just the same.
    fs::remove_file(folder.join("ada.plr")).unwrap();
    assert!(matches!(phone.restore(&id), Err(Failure::NamesCollide)));
    assert_eq!(phone.files(PLAYERS), files(&[("ada/A.map", "map")]));
}

#[test]
fn keeps_the_newest_backups_of_each_save() {
    let phone = Phone::new("backup-retention");
    phone
        .write(&format!("{WORLDS}/earth.wld"), "world")
        .write(&format!("{WORLDS}/mars.wld"), "other");
    let other = phone.create("terraria/Worlds/mars.wld");
    let made: Vec<_> = (0..KEPT_PER_SAVE + 2)
        .map(|_| phone.create(WORLD))
        .collect();
    let mut kept: Vec<_> = made[2..].to_vec();
    kept.insert(0, other.clone());
    kept.reverse();
    assert_eq!(phone.ids(), kept);

    // Restoring the oldest one adds a backup of a version not kept yet, which pushes
    // out the next oldest.
    phone.write(&format!("{WORLDS}/earth.wld"), "newer");
    let replaced = phone.restore(&made[2]).unwrap().replaced.unwrap();
    let ids = phone.ids();
    assert_eq!(ids.len(), KEPT_PER_SAVE + 1);
    for id in [&other, &made[2], &replaced] {
        assert!(ids.contains(id));
    }
    assert!(!ids.contains(&made[3]));
}

#[test]
fn a_clock_set_back_does_not_reorder_the_backups() {
    let phone = Phone::new("backup-clock");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let first = phone.create(WORLD);
    let vault = Vault {
        now: &|| at(SAVED_AT),
        ..phone.vault(&never_fails)
    };
    let second = vault.create(WORLD).unwrap();
    assert_eq!(phone.ids(), [second, first]);
}

#[test]
fn a_bad_item_neither_hides_the_others_nor_is_restored() {
    let phone = Phone::new("backup-bad-items");
    phone
        .write(&format!("{PLAYERS}/ada.plr"), "character")
        .write(&format!("{PLAYERS}/ada/a.map"), "map");
    let good = phone.create(CHARACTER);
    let id_in_json = format!("\"id\":\"{CHARACTER}\"");
    let forgeries = [
        (
            id_in_json.as_str(),
            "\"id\":\"terraria/Players/../../x.plr\"",
        ),
        (&id_in_json, "\"id\":\"terraria/Worlds/ada.wld\""),
        (&id_in_json, "\"id\":\"/etc/passwd\""),
        ("\"a.map\"", "\"../a.map\""),
        ("\"a.map\"", "\"..\""),
        ("{\"map\":\"a.map\"}", "\"main\""),
        ("{\"map\":\"a.map\"}", "\"summary\""),
        ("\"game\":\"terraria\"", "\"game\":\"stardew\""),
        ("\"version\":1", "\"version\":2"),
        ("\"size\":3,", "\"size\":4,"),
        ("}", ""),
    ];
    for (from, to) in forgeries {
        let id = phone.create(CHARACTER);
        phone.forge(&id, from, to);
        assert_eq!(phone.ids(), [good.as_str()], "{to}");
        let result = phone.restore(&id);
        assert!(matches!(result, Err(Failure::UnknownBackup)), "{to}");
    }
    fs::create_dir(phone.store.join("123")).unwrap();
    fs::write(phone.store.join("124"), "file").unwrap();
    symlink(phone.store.join(&good), phone.store.join("125")).unwrap();
    fs::rename(
        phone.store.join(phone.create(CHARACTER)),
        phone.store.join("007"),
    )
    .unwrap();
    assert_eq!(phone.ids(), [good.as_str()]);
    assert_eq!(phone.visible(PLAYERS)["ada.plr"], "character");
}

#[test]
fn a_backup_with_other_content_is_never_restored() {
    let phone = Phone::new("backup-corrupted");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    phone.write(&format!("{WORLDS}/earth.wld"), "newer");
    fs::write(phone.store.join(&id).join("0"), "w0rld").unwrap();
    assert!(matches!(phone.restore(&id), Err(Failure::DamagedBackup)));
    assert_eq!(phone.files(WORLDS), files(&[("earth.wld", "newer")]));
    assert_eq!(phone.ids(), [id]);
}

#[test]
fn refuses_unknown_ids() {
    let phone = Phone::new("backup-ids");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    let long = "1".repeat(5000);
    for bad in [
        "",
        ".",
        "..",
        "../backups",
        "1/2",
        "1\0",
        "+1",
        "-1",
        "01",
        " 1",
        "42",
        &long,
    ] {
        assert!(matches!(phone.restore(bad), Err(Failure::UnknownBackup)));
    }
    assert!(matches!(
        phone.restore(&format!("{id}/")),
        Err(Failure::UnknownBackup)
    ));
    for bad in ["", "terraria/Worlds/mars.wld", "terraria/Worlds/../x.wld"] {
        let result = phone.vault(&never_fails).create(bad);
        assert!(matches!(result, Err(Failure::SaveNotFound)));
    }
}

#[test]
fn a_missing_saves_folder_is_a_clear_error() {
    let phone = Phone::new("backup-no-folder");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    fs::remove_dir_all(phone.root.join(WORLDS)).unwrap();
    let failure = phone.restore(&id).unwrap_err();
    assert!(matches!(
        failure,
        Failure::SavesFolderMissing(Game::Terraria)
    ));
    assert!(failure.message("restaurar").contains("Terraria"));
    assert!(!phone.root.join(WORLDS).exists());
}

#[test]
fn an_open_game_blocks_the_restore() {
    let phone = Phone::new("backup-open-game");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    phone.write(&format!("{WORLDS}/earth.wld"), "newer");
    phone.process(20, &format!("{STARDEW}\0"));
    phone.process(21, &format!("{TERRARIA}.other\0"));
    assert!(!phone.processes().is_running(TERRARIA).unwrap());
    for command in [
        TERRARIA.to_owned(),
        format!("{TERRARIA}\0\0\0"),
        format!("{TERRARIA}:push\0"),
    ] {
        phone.process(22, &command);
        assert!(matches!(
            phone.restore(&id),
            Err(Failure::GameOpen(Game::Terraria))
        ));
    }
    assert_eq!(phone.files(WORLDS)["earth.wld"], "newer");
    assert_eq!(phone.ids(), [id]);
}

#[test]
fn a_game_opened_before_the_swap_blocks_it() {
    let phone = Phone::new("backup-game-opens");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    phone.write(&format!("{WORLDS}/earth.wld"), "newer");
    let incoming = phone.root.join(WORLDS).join(".heimdall-0.new");
    let before = |_| {
        if incoming.exists() {
            phone.process(22, TERRARIA);
        }
        Ok(())
    };
    let result = phone.vault(&before).restore(&id);
    assert!(matches!(result, Err(Failure::GameOpen(Game::Terraria))));
    assert_eq!(phone.files(WORLDS), files(&[("earth.wld", "newer")]));
    assert_eq!(phone.ids(), [id]);
}

#[test]
fn hidden_processes_do_not_count_as_a_closed_game() {
    let phone = Phone::new("backup-hidden");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    let own_uid = fs::metadata(&phone.proc).unwrap().uid();
    let restore = |processes| {
        let vault = Vault {
            processes,
            ..phone.vault(&never_fails)
        };
        vault.restore(&id)
    };
    let only_own = Processes {
        own_uid,
        ..phone.processes()
    };
    assert!(matches!(restore(only_own), Err(Failure::GameUnknown(_))));

    // An app whose name cannot be read could be the game; a system process, not.
    fs::create_dir_all(phone.proc.join("30/cmdline")).unwrap();
    let app = phone.processes();
    assert!(matches!(restore(app), Err(Failure::GameUnknown(_))));
    let system_process = Processes {
        first_app_uid: own_uid + 1,
        ..app
    };
    assert!(restore(system_process).is_ok());
}

#[test]
fn this_system_shows_the_processes_of_others() {
    let vault = system(Path::new("/"), Path::new("/"));
    assert!(!vault.processes.is_running(STARDEW).unwrap());
}

#[test]
fn a_second_call_waits_its_turn() {
    let phone = Phone::new("backup-lock");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    let tried = Cell::new(false);
    let before = |_| {
        tried.set(true);
        assert!(matches!(phone.restore(&id), Err(Failure::Busy)));
        let second = phone.vault(&never_fails).create(WORLD);
        assert!(matches!(second, Err(Failure::Busy)));
        assert_eq!(phone.ids().len(), 1);
        Ok(())
    };
    phone.vault(&before).restore(&id).unwrap();
    assert!(tried.get());
}

#[test]
fn the_store_cannot_be_a_link() {
    let phone = Phone::new("backup-store-link");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    fs::create_dir(phone.root.join("elsewhere")).unwrap();
    symlink(phone.root.join("elsewhere"), &phone.store).unwrap();
    assert!(vault::list(&phone.store).is_err());
    let result = phone.vault(&never_fails).create(WORLD);
    assert!(matches!(result, Err(Failure::StoreUnavailable)));
    assert_eq!(phone.files("elsewhere"), Files::new());
}

#[test]
fn a_save_that_changes_during_the_copy_is_not_kept() {
    let phone = Phone::new("backup-changing");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let before = |step| {
        if step == Step::Check {
            fs::write(phone.root.join(WORLDS).join("earth.wld"), "changed").unwrap();
        }
        Ok(())
    };
    let result = phone.vault(&before).create(WORLD);
    assert!(matches!(result, Err(Failure::SaveChanged)));
    assert_eq!(phone.list(), []);
}

#[test]
fn a_full_disk_says_so() {
    let phone = Phone::new("backup-full");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let before = |step| match step {
        Step::Write => Err(io::ErrorKind::StorageFull.into()),
        _ => Ok(()),
    };
    let failure = phone.vault(&before).create(WORLD).unwrap_err();
    assert!(failure.message("fazer o backup").contains("Falta espaço"));
}

/// Two versions of a game without a reader, with files that come, change and go at every
/// depth.
const OLD_TOWN: [(&str, &str); 4] = [
    ("oak/level.dat", "old"),
    ("oak/db/1.ldb", "old 1"),
    ("oak/db/2.ldb", "old 2"),
    ("oak/old/deep/x", "old x"),
];
const NEW_TOWN: [(&str, &str); 4] = [
    ("oak/level.dat", "new"),
    ("oak/db/1.ldb", "new 1"),
    ("oak/db/3.ldb", "new 3"),
    ("oak/new/deep/x", "new x"),
];

/// A restore over an existing save, or over nothing.
struct Scenario {
    name: &'static str,
    save_id: &'static str,
    folder: &'static str,
    old: Files,
    new: Files,
}

impl Scenario {
    fn all() -> [Self; 6] {
        let farm = files(&[("Sun_1/Sun_1", "new"), ("Sun_1/SaveGameInfo", "new info")]);
        [
            Self {
                name: "character",
                save_id: CHARACTER,
                folder: PLAYERS,
                old: files(&[
                    ("ada.plr", "old"),
                    ("ada/a.map", "old a"),
                    ("ada/b.map", "old b"),
                    ("ada/same.map", "same"),
                ]),
                new: files(&[
                    ("ada.plr", "new"),
                    ("ada/a.map", "new a"),
                    ("ada/c.map", "new c"),
                    ("ada/same.map", "same"),
                ]),
            },
            Self {
                name: "farm",
                save_id: FARM,
                folder: FARMS,
                old: files(&[("Sun_1/Sun_1", "old"), ("Sun_1/SaveGameInfo", "old info")]),
                new: farm.clone(),
            },
            Self {
                name: "world",
                save_id: WORLD,
                folder: WORLDS,
                old: files(&[("earth.wld", "old")]),
                new: files(&[("earth.wld", "new")]),
            },
            Self {
                name: "deleted-farm",
                save_id: FARM,
                folder: FARMS,
                old: Files::new(),
                new: farm,
            },
            Self {
                name: "town",
                save_id: TOWN,
                folder: TOWNS,
                old: files(&OLD_TOWN),
                new: files(&NEW_TOWN),
            },
            Self {
                name: "deleted-town",
                save_id: TOWN,
                folder: TOWNS,
                old: Files::new(),
                new: files(&NEW_TOWN),
            },
        ]
    }

    /// The old version in place, and the new one in the returned backup, made after
    /// `others`.
    fn phone(&self, test: &str, others: usize) -> (Phone, String) {
        let phone = Phone::new(&format!("backup-{test}-{}", self.name));
        self.put(&phone, &self.new);
        for _ in 0..others {
            phone.create(self.save_id);
        }
        let id = phone.create(self.save_id);
        self.put(&phone, &self.old);
        (phone, id)
    }

    fn put(&self, phone: &Phone, version: &Files) {
        let folder = phone.root.join(self.folder);
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        for (path, data) in version {
            phone.write(&format!("{}/{path}", self.folder), data);
        }
    }

    /// Restores with `stop` called at step number `at`, and `false` once there are
    /// fewer steps than that.
    fn run(
        &self,
        phone: &Phone,
        id: &str,
        reached: impl Fn(usize) -> bool,
        stop: &dyn Fn() -> io::Result<()>,
    ) -> (std::thread::Result<Result<Restored, Failure>>, bool) {
        let step = Cell::new(0);
        let stopped = Cell::new(false);
        let before = |_| {
            let current = step.replace(step.get() + 1);
            if reached(current) {
                stopped.set(true);
                return stop();
            }
            Ok(())
        };
        let vault = phone.vault(&before);
        let result = catch_unwind(AssertUnwindSafe(|| vault.restore(id)));
        (result, stopped.get())
    }
}

#[test]
fn a_failure_at_any_step_leaves_one_whole_version() {
    for scenario in Scenario::all() {
        // `plain` does the same to it, without the time that a full store takes.
        if scenario.name == "deleted-town" {
            continue;
        }
        for at in 0.. {
            let (phone, id) = scenario.phone("failure", KEPT_PER_SAVE - 1);
            let ids = phone.ids();
            let fail = || Err(io::Error::other("injected"));
            let (result, stopped) = scenario.run(&phone, &id, |step| step == at, &fail);
            let context = format!("{} at step {at}", scenario.name);
            let visible = phone.visible(scenario.folder);
            match result.unwrap() {
                Ok(_) => assert_eq!(visible, scenario.new, "{context}"),
                Err(failure) => {
                    assert_eq!(visible, scenario.old, "{context}");
                    assert!(!matches!(failure, Failure::NotUndone { .. }), "{context}");
                    assert_eq!(phone.ids(), ids, "{context}");
                }
            }
            phone.restore(&id).unwrap();
            assert_eq!(phone.files(scenario.folder), scenario.new, "{context}");
            assert_eq!(phone.ids().len(), KEPT_PER_SAVE, "{context}");
            if !stopped {
                assert!(at > 10, "too few steps were injected");
                break;
            }
        }
    }
}

#[test]
fn a_reused_backup_survives_a_failure_or_a_death_at_any_step() {
    for scenario in Scenario::all() {
        if scenario.old.is_empty() {
            continue;
        }
        let kill = || -> io::Result<()> { resume_unwind(Box::new("killed")) };
        let fail = || Err(io::Error::other("injected"));
        for stop in [&kill as &dyn Fn() -> io::Result<()>, &fail] {
            for at in 0.. {
                let (phone, id) = scenario.phone("reused", KEPT_PER_SAVE - 2);
                phone.create(scenario.save_id);
                let reused = phone.ids()[0].clone();
                let others = || {
                    let mut ids = phone.ids();
                    assert_eq!(ids.len(), KEPT_PER_SAVE);
                    // Reusing a backup makes it the newest, with another id.
                    ids.retain(|other| *other != id && *other < reused);
                    ids
                };
                let before = others();
                assert_eq!(before.len(), KEPT_PER_SAVE - 2);
                let (_, stopped) = scenario.run(&phone, &id, |step| step == at, stop);
                let context = format!("{} at step {at}", scenario.name);
                assert_eq!(others(), before, "{context}");
                assert!(phone.has_backup_of(&scenario.old), "{context}");
                phone.vault(&never_fails).recover().unwrap();
                let files = phone.files(scenario.folder);
                assert!(files == scenario.old || files == scenario.new, "{context}");
                phone.restore(&id).unwrap();
                assert_eq!(phone.files(scenario.folder), scenario.new, "{context}");
                assert_eq!(others(), before, "{context}");
                if !stopped {
                    break;
                }
            }
        }
    }
}

#[test]
fn a_disk_that_stops_working_never_loses_the_old_version() {
    for scenario in Scenario::all() {
        for at in 0.. {
            let (phone, id) = scenario.phone("dead-disk", 0);
            let fail = || Err(io::Error::other("injected"));
            let (result, stopped) = scenario.run(&phone, &id, |step| step >= at, &fail);
            let context = format!("{} from step {at}", scenario.name);
            let visible = phone.visible(scenario.folder);
            match result.unwrap() {
                Ok(_) => assert_eq!(visible, scenario.new, "{context}"),
                Err(Failure::NotUndone { has_backup, .. }) => {
                    assert_eq!(has_backup, !scenario.old.is_empty(), "{context}");
                    assert!(
                        !has_backup || phone.has_backup_of(&scenario.old),
                        "{context}"
                    );
                }
                Err(_) => assert_eq!(visible, scenario.old, "{context}"),
            }
            phone.restore(&id).unwrap();
            assert_eq!(phone.files(scenario.folder), scenario.new, "{context}");
            if !stopped {
                break;
            }
        }
    }
}

#[test]
fn a_process_killed_at_any_step_is_cleaned_up_after() {
    for scenario in Scenario::all() {
        for at in 0.. {
            let (phone, id) = scenario.phone("killed", 0);
            // Unwinding runs no cleanup here: nothing in the module does it on drop.
            let kill = || resume_unwind(Box::new("killed"));
            let (_, stopped) = scenario.run(&phone, &id, |step| step == at, &kill);
            let context = format!("{} at step {at}", scenario.name);

            let visible = phone.visible(scenario.folder);
            for (path, data) in &visible {
                let versions = [scenario.old.get(path), scenario.new.get(path)];
                assert!(versions.contains(&Some(data)), "{context}: {path}");
            }
            for path in scenario
                .old
                .keys()
                .filter(|p| scenario.new.contains_key(*p))
            {
                assert!(visible.contains_key(path), "{context}: {path} vanished");
            }
            assert!(
                visible == scenario.old
                    || scenario.old.is_empty()
                    || phone.has_backup_of(&scenario.old),
                "{context}: old version lost"
            );
            assert!(phone.ids().contains(&id), "{context}");

            let ids = phone.ids();
            phone.vault(&never_fails).recover().unwrap();
            let files = phone.files(scenario.folder);
            assert!(files == scenario.old || files == scenario.new, "{context}");
            assert_eq!(phone.pending(), 0, "{context}");
            assert_eq!(phone.ids(), ids, "{context}");
            phone.restore(&id).unwrap();
            assert_eq!(phone.files(scenario.folder), scenario.new, "{context}");
            if !stopped {
                break;
            }
        }
    }
}

/// Dies right after the first file of the save is replaced.
fn kill_in_the_middle(phone: &Phone, id: &str, folder: &str) {
    let first = phone.root.join(folder).join("Sun_1/SaveGameInfo");
    let before = |_| {
        if fs::read_to_string(&first).unwrap() == "new info" {
            resume_unwind(Box::new("killed"));
        }
        Ok(())
    };
    let vault = phone.vault(&before);
    catch_unwind(AssertUnwindSafe(|| vault.restore(id))).unwrap_err();
    let mixed = [("Sun_1/Sun_1", "old"), ("Sun_1/SaveGameInfo", "new info")];
    assert_eq!(phone.visible(folder), files(&mixed));
}

#[test]
fn a_disk_error_while_settling_never_says_nothing_changed() {
    let [_, farm, ..] = Scenario::all();
    for at in 0.. {
        let (phone, id) = farm.phone("settle-disk", 0);
        kill_in_the_middle(&phone, &id, FARMS);
        let step = Cell::new(0);
        let stopped = Cell::new(false);
        let before = |_| {
            if step.replace(step.get() + 1) == at {
                stopped.set(true);
                return Err(io::Error::other("injected"));
            }
            Ok(())
        };
        let result = phone.vault(&before).recover();
        if !stopped.get() {
            assert!(at > 3, "too few steps were injected");
            result.unwrap();
            break;
        }
        let failures = result.unwrap_err();
        let [failure @ Failure::Pending(Game::Stardew, _)] = &failures[..] else {
            panic!("{failures:?} at step {at}");
        };
        assert!(!failure.keeps_the_save());
        assert_eq!(failure.pending_game(), Some(Game::Stardew));
        assert!(!failure.message("restaurar").contains("Nada foi alterado"));
        phone.vault(&never_fails).recover().unwrap();
        assert_eq!(phone.files(FARMS), farm.old);
    }
}

#[test]
fn an_unreadable_journal_never_says_nothing_changed() {
    let phone = Phone::new("backup-unreadable-journal");
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let id = phone.create(WORLD);
    fs::create_dir(phone.store.join(".pending-terraria")).unwrap();
    let result = phone.restore(&id);
    assert!(matches!(result, Err(Failure::Pending(Game::Terraria, _))));
}

#[test]
fn only_a_restore_that_kept_the_save_says_so() {
    let phone = Phone::new("backup-certainty");
    phone.write(&format!("{FARMS}/Sun_1/Sun_1"), "main");
    let id = phone.create(FARM);
    let restore = |id: &str| super::restore(&phone.data, &phone.store, id);
    assert!(matches!(restore("42"), Err(RestoreFailure::Unchanged(_))));
    fs::create_dir(phone.store.join(".pending-stardew")).unwrap();
    assert!(matches!(restore(&id), Err(RestoreFailure::Unsure(_))));
}

#[test]
fn an_interrupted_restore_does_not_undo_what_the_game_wrote_later() {
    let [_, farm, ..] = Scenario::all();
    let (phone, id) = farm.phone("played-later", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    phone.write(&format!("{FARMS}/Sun_1/Sun_1"), "played");
    phone.vault(&never_fails).recover().unwrap();
    let kept = files(&[
        ("Sun_1/Sun_1", "played"),
        ("Sun_1/SaveGameInfo", "new info"),
    ]);
    assert_eq!(phone.files(FARMS), kept);
}

#[test]
fn an_interrupted_restore_waits_for_the_game_to_close() {
    let [_, farm, ..] = Scenario::all();
    let (phone, id) = farm.phone("settle-open", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    let mixed = phone.files(FARMS);
    phone.process(40, STARDEW);
    let result = phone.vault(&never_fails).create(FARM);
    assert!(matches!(result, Err(Failure::GameOpen(Game::Stardew))));
    let failures = phone.vault(&never_fails).recover().unwrap_err();
    assert!(matches!(failures[..], [Failure::GameOpen(Game::Stardew)]));
    assert_eq!(failures[0].pending_game(), Some(Game::Stardew));
    let blind = Vault {
        processes: Processes {
            own_uid: fs::metadata(&phone.proc).unwrap().uid(),
            ..phone.processes()
        },
        ..phone.vault(&never_fails)
    };
    fs::remove_dir_all(phone.proc.join("40")).unwrap();
    let failures = blind.recover().unwrap_err();
    assert!(matches!(
        failures[..],
        [Failure::GameUnknown(Game::Stardew)]
    ));
    assert_eq!(phone.files(FARMS), mixed);
    assert_eq!(phone.pending(), 1);
    // The other game goes on as usual.
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    phone.create(WORLD);
    phone.vault(&never_fails).recover().unwrap();
    assert_eq!(phone.files(FARMS), farm.old);
}

#[test]
fn an_interrupted_restore_that_cannot_be_undone_warns_once() {
    let [_, farm, ..] = Scenario::all();
    let (phone, id) = farm.phone("settle-damaged", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    let kept = phone.root.join(FARMS).join("Sun_1/.heimdall-0.old");
    fs::write(kept, "garbage").unwrap();
    // Only logged, so it must not use up the warning.
    let failures = phone.vault(&never_fails).recover().unwrap_err();
    assert!(matches!(
        failures[..],
        [Failure::Interrupted(Game::Stardew)]
    ));
    assert_eq!(phone.pending(), 1);
    assert!(matches!(
        phone.restore(&id),
        Err(Failure::Interrupted(Game::Stardew))
    ));
    assert!(phone.has_backup_of(&farm.old));
    phone.restore(&id).unwrap();
    assert_eq!(phone.files(FARMS), farm.new);
}

#[test]
fn recovering_without_a_journal_touches_nothing() {
    let phone = Phone::new("backup-nothing-to-recover");
    let untouched = |_| panic!("touched the disk");
    phone.vault(&untouched).recover().unwrap();
    assert!(!phone.store.exists());

    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    phone.create(WORLD);
    phone.write(&format!("{WORLDS}/.heimdall-0.new"), "leftover");
    phone.process(40, TERRARIA);
    let before = phone.files("");
    phone.vault(&untouched).recover().unwrap();
    assert_eq!(phone.files(""), before);
}

#[test]
fn recovering_never_joins_a_restore_under_way() {
    let [_, farm, ..] = Scenario::all();
    let (phone, id) = farm.phone("recover-busy", 0);
    let refused = Cell::new(0);
    let before = |_| {
        if phone.pending() == 1 {
            let failures = phone.vault(&never_fails).recover().unwrap_err();
            assert!(matches!(failures[..], [Failure::Busy]));
            assert_eq!(failures[0].pending_game(), None);
            refused.set(refused.get() + 1);
        }
        Ok(())
    };
    phone.vault(&before).restore(&id).unwrap();
    assert!(refused.get() > 0);
    assert_eq!(phone.files(FARMS), farm.new);
}

#[test]
fn a_forged_journal_reaches_nothing() {
    let phone = Phone::new("backup-forged-journal");
    phone
        .write(&format!("{WORLDS}/earth.wld"), "world")
        .write("data/victim.wld", "victim");
    phone.create(WORLD);
    for id in ["terraria/Worlds/../../victim.wld", "stardew/Saves/Sun_1"] {
        let journal = format!(
            r#"{{"version":1,"saveId":"{id}","makesFolder":true,"changes":[{{"part":"main","old":null,"new":null}}]}}"#
        );
        fs::write(phone.store.join(".pending-terraria"), journal).unwrap();
        phone.create(WORLD);
        assert!(!phone.store.join(".pending-terraria").exists());
    }
    assert_eq!(phone.files("data")["victim.wld"], "victim");
}

#[test]
fn content_that_changes_after_the_swap_is_rolled_back() {
    let [_, farm, ..] = Scenario::all();
    let (phone, id) = farm.phone("bad-swap", 0);
    let main = phone.root.join(FARMS).join("Sun_1/Sun_1");
    let before = |step| {
        if step == Step::Check && fs::read_to_string(&main).unwrap() == "new" {
            fs::write(&main, "bad").unwrap();
        }
        Ok(())
    };
    let result = phone.vault(&before).restore(&id);
    assert!(matches!(result, Err(Failure::Undone)));
    assert_eq!(phone.files(FARMS), farm.old);
    let modified = phone.metadata(&format!("{FARMS}/Sun_1/Sun_1")).modified();
    assert_eq!(modified.unwrap(), at(SAVED_AT));
}
