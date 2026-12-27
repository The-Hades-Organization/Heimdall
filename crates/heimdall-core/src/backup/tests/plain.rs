//! A game that Heimdall does not read, all by its description. It is an invented one.

use std::collections::BTreeSet;

use heimdall_types::{FolderState, Save, SaveKind};

use super::super::fingerprint;
use super::super::parcel::Refusal;
use super::*;
use crate::transfer;

const TINY: &str = "data/com.example.tinytown";
const CITY: &str = "invented/cities/elm.city";
/// Enough for the journal to be over the 1 MiB that it once had.
const MANY: usize = 1000;
const PROFILE: &str = "invented/profile/save";

impl Phone {
    fn plain(&self) -> (FolderState, Vec<Save>) {
        let games = saves::read(&self.data).games;
        let game = games.into_iter().find(|g| g.game == Game::Invented);
        let game = game.unwrap();
        (game.folder, game.saves)
    }

    fn write_all(&self, folder: &str, version: &[(&str, &str)]) -> &Self {
        for (path, data) in version {
            self.write(&format!("{folder}/{path}"), data);
        }
        self
    }

    fn print(&self, save_id: &str) -> Option<String> {
        let versions = transfer::catalog(&self.data).versions.into_iter();
        let mut found = versions.filter(|version| version.save.id == save_id);
        found.next()?.fingerprint
    }

    fn folders(&self, relative: &str) -> BTreeSet<PathBuf> {
        fn walk(folder: &Path, found: &mut BTreeSet<PathBuf>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                    found.insert(path);
                }
            }
        }
        let mut found = BTreeSet::new();
        walk(&self.root.join(relative), &mut found);
        found
    }
}

#[test]
fn a_save_shows_its_name_date_and_size_and_nothing_else() {
    let phone = Phone::new("plain-list");
    assert_eq!(phone.plain(), (FolderState::Missing, vec![]));
    phone
        .write_all(TOWNS, &OLD_TOWN)
        .write(&format!("{TOWNS}/oak/name.txt"), "Old Oak\r\nmore")
        .write(&format!("{TOWNS}/oak/logs/1.txt"), "a log")
        .write(&format!("{TOWNS}/oak/x.tmp"), "junk")
        .write(&format!("{TOWNS}/loose.txt"), "not a save")
        .write(&format!("{TOWNS}/bare/db/1.ldb"), "no main")
        .write(&format!("{TINY}/files/cities/elm.city"), "city")
        .write(&format!("{TINY}/files/cities/elm/x"), "not of the city")
        .write(&format!("{TINY}/files/save/profile.dat"), "me")
        .write(&format!("{TINY}/files/save/slots/1/a.sav"), "slot")
        .write(&format!("{TINY}/files/save/slots/1/a.old"), "other");
    // An empty folder is no save.
    fs::create_dir_all(phone.root.join(TOWNS).join("empty/db")).unwrap();
    let (state, saves) = phone.plain();
    assert_eq!(state, FolderState::Read);
    let shown: Vec<_> = saves
        .iter()
        .map(|save| {
            (
                save.id.as_str(),
                save.name.as_str(),
                save.size,
                save.warning,
            )
        })
        .collect();
    let size: usize = OLD_TOWN.iter().map(|(_, data)| data.len()).sum();
    let label = "Old Oak\r\nmore".len();
    assert_eq!(
        shown,
        [
            (CITY, "elm", 4, None),
            (PROFILE, "Tiny Town", 6, None),
            ("invented/worlds/bare", "bare", 7, Some(Warning::Incomplete)),
            (TOWN, "Old Oak", (size + label) as u64, None),
        ]
    );
    for save in &saves {
        assert_eq!((save.kind, &save.details), (SaveKind::Plain, &None));
        assert_eq!(save.saved_at, SAVED_AT);
    }
}

#[test]
fn what_is_left_out_is_neither_copied_nor_deleted() {
    let phone = Phone::new("plain-left-out");
    phone
        .write_all(TOWNS, &NEW_TOWN)
        .write(&format!("{TOWNS}/oak/logs/new.txt"), "of the first");
    let with_log = phone.print(TOWN);
    let id = phone.create(TOWN);
    fs::remove_dir_all(phone.root.join(TOWNS)).unwrap();
    phone.write_all(TOWNS, &OLD_TOWN);
    phone
        .write(&format!("{TOWNS}/oak/logs/old.txt"), "log")
        .write(&format!("{TOWNS}/oak/a.tmp"), "junk")
        .write(&format!("{TOWNS}/oak/.hidden"), "hidden");
    phone.restore(&id).unwrap();
    let mut wanted = files(&NEW_TOWN);
    wanted.insert("oak/logs/old.txt".into(), "log".into());
    wanted.insert("oak/a.tmp".into(), "junk".into());
    wanted.insert("oak/.hidden".into(), "hidden".into());
    assert_eq!(phone.files(TOWNS), wanted);
    assert_eq!(phone.print(TOWN), with_log);
}

#[test]
fn a_single_file_and_a_fixed_folder_go_back_and_forth() {
    let phone = Phone::new("plain-units");
    let city = format!("{TINY}/files/cities/elm.city");
    let slot = format!("{TINY}/files/save/slots/1/a.sav");
    phone
        .write(&city, "one")
        .write(&format!("{TINY}/files/save/profile.dat"), "me")
        .write(&slot, "one");
    let ids = [phone.create(CITY), phone.create(PROFILE)];
    phone.write(&city, "two").write(&slot, "two");
    for id in &ids {
        assert!(phone.restore(id).unwrap().replaced.is_some());
    }
    let files = phone.files(TINY);
    assert_eq!(files["files/cities/elm.city"], "one");
    assert_eq!(files["files/save/slots/1/a.sav"], "one");
}

/// Neither the ones made for a version that did not come in, nor any other.
#[test]
fn a_failure_or_a_death_leaves_no_new_folder() {
    let old = [("oak/level.dat", "old"), ("oak/db/1.ldb", "old 1")];
    let kill = || -> io::Result<()> { resume_unwind(Box::new("killed")) };
    let fail = || Err(io::Error::other("injected"));
    for (name, old) in [("over", &old[..]), ("none", &[])] {
        for stop in [&kill as &dyn Fn() -> io::Result<()>, &fail] {
            for at in 0.. {
                let phone = Phone::new(&format!("plain-folders-{name}"));
                phone.write_all(TOWNS, &NEW_TOWN);
                let id = phone.create(TOWN);
                fs::remove_dir_all(phone.root.join(TOWNS)).unwrap();
                fs::create_dir_all(phone.root.join(TOWNS)).unwrap();
                phone.write_all(TOWNS, old);
                let before = phone.folders(TOWNS);
                let step = Cell::new(0);
                let stopped = Cell::new(false);
                let hook = |_| {
                    if step.replace(step.get() + 1) == at {
                        stopped.set(true);
                        return stop();
                    }
                    Ok(())
                };
                let vault = phone.vault(&hook);
                catch_unwind(AssertUnwindSafe(|| vault.restore(&id).ok())).ok();
                phone
                    .vault(&never_fails)
                    .recover()
                    .unwrap_or_else(|f| panic!("{name} at step {at}: {f:?} {:?}", phone.files("")));
                let now = phone.files(TOWNS);
                if now == files(old) {
                    assert_eq!(phone.folders(TOWNS), before, "{name} at step {at}");
                } else {
                    assert_eq!(now, files(&NEW_TOWN), "{name} at step {at}");
                }
                if !stopped.get() {
                    break;
                }
            }
        }
    }
}

#[test]
fn saves_in_two_places_are_not_touched() {
    let phone = Phone::new("plain-roots");
    let other = format!("{TINY}/files/games/worlds");
    // Empty, it is not where the game keeps them.
    fs::create_dir_all(phone.root.join(&other)).unwrap();
    phone.write_all(TOWNS, &OLD_TOWN);
    let id = phone.create(TOWN);
    assert_eq!(phone.plain().1.len(), 1);

    phone.write(&format!("{other}/pine/level.dat"), "other");
    let before = phone.files("data");
    assert_eq!(phone.plain(), (FolderState::Failed, vec![]));
    let catalog = transfer::catalog(&phone.data);
    assert_eq!(catalog.unread, [Game::Invented]);
    phone.restore(&id).unwrap_err();
    phone.vault(&never_fails).create(TOWN).unwrap_err();
    assert_eq!(phone.files("data"), before);

    // Empty both, nothing says which of them the game reads.
    for folder in [&other[..], TOWNS] {
        fs::remove_dir_all(phone.root.join(folder)).unwrap();
        fs::create_dir_all(phone.root.join(folder)).unwrap();
    }
    assert_eq!(phone.plain().1, []);
    let refusal = phone.restore(&id).unwrap_err();
    assert!(
        matches!(refusal, Failure::SavesFolderMissing(_)),
        "{refusal:?}"
    );
    assert_eq!(phone.files("data"), files(&[]));
}

/// The other place is empty, and so may this one look in the middle of a swap.
#[test]
fn a_restore_killed_at_any_step_is_settled_where_it_was() {
    for (name, old) in [("none", &[][..]), ("over", &[("oak/level.dat", "old")])] {
        let mut ended = [0, 0];
        for at in 0.. {
            let phone = Phone::new(&format!("plain-roots-{name}"));
            phone.write_all(TOWNS, &[("oak/level.dat", "new"), ("oak/a", "new a")]);
            let new = phone.files(TOWNS);
            let id = phone.create(TOWN);
            fs::remove_dir_all(phone.root.join(TOWNS).join("oak")).unwrap();
            // Another save shows where, until it is gone too.
            phone
                .write_all(TOWNS, old)
                .write_all(TOWNS, &[("elm/level.dat", "elm")]);
            fs::create_dir_all(phone.root.join(format!("{TINY}/files/games/worlds"))).unwrap();
            let step = Cell::new(0);
            let stopped = Cell::new(false);
            let hook = |_| {
                if step.replace(step.get() + 1) == at {
                    stopped.set(true);
                    resume_unwind(Box::new("killed"));
                }
                Ok(())
            };
            let vault = phone.vault(&hook);
            catch_unwind(AssertUnwindSafe(|| vault.restore(&id).ok())).ok();
            fs::remove_dir_all(phone.root.join(TOWNS).join("elm")).unwrap();
            phone.vault(&never_fails).recover().unwrap();
            let now = phone.files(TOWNS);
            assert!(
                now == files(old) || now == new,
                "{name} at step {at}: {now:?}"
            );
            ended[usize::from(now == new)] += 1;
            assert_eq!(phone.pending(), 0, "{name} at step {at}");
            assert_eq!(
                phone.files(&format!("{TINY}/files/games/worlds")),
                files(&[])
            );
            if !stopped.get() {
                break;
            }
        }
        assert!(ended.iter().all(|count| *count > 0), "{name}: {ended:?}");
    }
}

#[test]
fn a_save_at_the_limit_of_files_comes_back_over_a_completely_different_one() {
    let phone = Phone::new("plain-many");
    let write = |version: &str, count: usize| {
        let save = phone.root.join(TINY).join("files/save");
        fs::remove_dir_all(&save).ok();
        // With the name of the version in the paths, no file is in both.
        for number in 0..count {
            let folder = save.join("slots").join(format!("{version}{number:0>200}"));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(format!("{number:0>190}.sav")), version).unwrap();
        }
        fs::write(save.join("profile.dat"), version).unwrap();
    };
    write("a", MANY - 1);
    let id = phone.create(PROFILE);
    let first = phone.print(PROFILE).unwrap();
    write("b", MANY - 1);
    let replaced = phone.restore(&id).unwrap().replaced.unwrap();
    assert_eq!(phone.print(PROFILE), Some(first));
    phone.restore(&replaced).unwrap();
    assert_eq!(phone.files(TINY)["files/save/profile.dat"], "b");
}

#[test]
fn a_save_over_the_limits_or_with_a_link_is_never_copied() {
    let phone = Phone::new("plain-limits");
    let refuse = |context: &str| {
        let saves = phone.plain().1;
        assert_eq!(saves[0].warning, Some(Warning::Unreadable), "{context}");
        assert_eq!(phone.print(TOWN), None, "{context}");
        phone.vault(&never_fails).create(TOWN).unwrap_err();
        assert_eq!(phone.list(), [], "{context}");
    };
    phone.write_all(TOWNS, &OLD_TOWN);
    let big = format!("{TOWNS}/oak/db/big.ldb");
    phone.write(&big, &"x".repeat(10_001));
    refuse("bytes");
    phone.write(&big, "");
    assert!(phone.print(TOWN).is_some());
    for number in 0..20 {
        phone.write(&format!("{TOWNS}/oak/many/{number}"), "x");
    }
    refuse("files");
    fs::remove_dir_all(phone.root.join(TOWNS).join("oak/many")).unwrap();
    phone.write(&format!("{TOWNS}/oak/1/2/3/4/5/6/7/8/x"), "deep");
    refuse("depth");
    fs::remove_dir_all(phone.root.join(TOWNS).join("oak/1")).unwrap();
    assert!(phone.print(TOWN).is_some());
    symlink("/etc", phone.root.join(TOWNS).join("oak/link")).unwrap();
    refuse("link");
    fs::remove_file(phone.root.join(TOWNS).join("oak/link")).unwrap();
    // Two names that are one on the disk of a phone.
    let twin = format!("{TOWNS}/oak/LEVEL.dat");
    phone.write(&twin, "x");
    refuse("name");
    fs::remove_file(phone.root.join(&twin)).unwrap();
    // Hidden ones are of nobody, even a link.
    symlink("/etc", phone.root.join(TOWNS).join("oak/.link")).unwrap();
    assert!(phone.print(TOWN).is_some());

    // The folder of a file of the save turned into a link after the backup was made.
    phone.write_all(TOWNS, &OLD_TOWN);
    let id = phone.create(TOWN);
    let away = phone.root.join("away");
    fs::create_dir(&away).unwrap();
    fs::remove_dir_all(phone.root.join(TOWNS).join("oak/db")).unwrap();
    symlink(&away, phone.root.join(TOWNS).join("oak/db")).unwrap();
    phone.restore(&id).unwrap_err();
    assert_eq!(fs::read_dir(&away).unwrap().count(), 0);
}

#[test]
fn a_hostile_parcel_reaches_nothing() {
    let sender = Phone::new("plain-hostile-sender");
    sender.write_all(TOWNS, &NEW_TOWN);
    let outbox = sender.root.join("app/outbox");
    let vault = Vault {
        store: &outbox,
        ..sender.vault(&never_fails)
    };
    let parcel = vault.stage(TOWN).unwrap();
    let phone = Phone::new("plain-hostile");
    phone.write_all(TOWNS, &OLD_TOWN);
    let expected = phone.print(TOWN);
    let inbox = phone.root.join("app/inbox");
    let install = |from: &str, to: &str| {
        let folder = inbox.join("p");
        fs::create_dir_all(&folder).unwrap();
        for entry in fs::read_dir(outbox.join(&parcel.id)).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), folder.join(entry.file_name())).unwrap();
        }
        let manifest = fs::read_to_string(folder.join("manifest.json")).unwrap();
        assert!(manifest.contains(from), "{from}");
        fs::write(folder.join("manifest.json"), manifest.replace(from, to)).unwrap();
        phone
            .vault(&never_fails)
            .install(&inbox, TOWN, "p", expected.as_deref())
    };
    for to in [
        "../x",
        "db/../../x",
        "/etc/x",
        "db//x",
        "db/.heimdall-seal",
        "logs/x",
        "x.tmp",
        "level.dat",
        // Only one of each can be there, as the storage ignores case.
        "db/1.LDB",
        "DB/9.ldb",
        "db",
        "db/1.ldb/x",
        "1/2/3/4/5/6/7/8/9",
    ] {
        let refusal = install("\"db/3.ldb\"", &format!("\"{to}\"")).unwrap_err();
        assert!(
            matches!(refusal, Refusal::DamagedParcel),
            "{to}: {refusal:?}"
        );
        assert_eq!(phone.files(TOWNS), files(&OLD_TOWN), "{to}");
    }
    install("\"db/3.ldb\"", "\"db/3.ldb\"").unwrap();
    assert_eq!(phone.files(TOWNS), files(&NEW_TOWN));
    assert_eq!(phone.print(TOWN), Some(parcel.fingerprint));
}

#[test]
fn a_backup_of_a_game_of_a_newer_heimdall_hides_no_other() {
    let phone = Phone::new("plain-unknown");
    phone.write_all(TOWNS, &OLD_TOWN);
    phone.write(&format!("{WORLDS}/earth.wld"), "world");
    let ids = [phone.create(TOWN), phone.create(WORLD)];
    // As a phone that never heard of the game sees it.
    phone.forge(&ids[0], "\"game\":\"invented\"", "\"game\":\"later\"");
    phone.forge(&ids[0], TOWN, "later/worlds/oak");
    phone.forge(&ids[0], "\"kind\":\"plain\"", "\"kind\":\"later\"");
    fs::write(phone.store.join(".pending-later"), "{}").unwrap();
    let stored = phone.files(&format!("app/backups/{}", ids[0]));

    assert_eq!(phone.ids(), [ids[1].clone()]);
    phone.vault(&never_fails).recover().unwrap();
    for version in 0..=KEPT_PER_SAVE {
        phone.write(&format!("{WORLDS}/earth.wld"), &format!("{version}"));
        phone.create(WORLD);
    }
    assert_eq!(phone.ids().len(), KEPT_PER_SAVE);
    phone.restore(&phone.ids()[3]).unwrap();
    assert!(matches!(
        phone.restore(&ids[0]),
        Err(Failure::UnknownBackup)
    ));
    // It waits, whole, for the version that knows it.
    assert_eq!(phone.files(&format!("app/backups/{}", ids[0])), stored);
    assert!(phone.store.join(".pending-later").exists());
}

/// Once released, a change here makes every phone see every save as different.
#[test]
fn the_fingerprint_of_a_plain_save_is_fixed() {
    let phone = Phone::new("plain-fingerprint");
    phone
        .write(&format!("{TOWNS}/oak/level.dat"), "main")
        .write(&format!("{TOWNS}/oak/db/1"), "one");
    let location = crate::saves::location::Location::parse(TOWN).unwrap();
    let spot = super::super::spot::Spot::open(&phone.data, &location).unwrap();
    let print = fingerprint::in_place(&spot).unwrap().unwrap();
    let field = |text: &str| [&(text.len() as u64).to_be_bytes()[..], text.as_bytes()].concat();
    let digest = |text: &str| super::super::disk::digest(text.as_bytes()).unwrap().sha256;
    let data = ["heimdall save 1", TOWN, "file", "db/1", "3", &digest("one")]
        .into_iter()
        .chain(["main", "", "4", &digest("main")])
        .flat_map(field)
        .collect::<Vec<_>>();
    assert_eq!(print, super::super::disk::digest(&data[..]).unwrap().sha256);
}
