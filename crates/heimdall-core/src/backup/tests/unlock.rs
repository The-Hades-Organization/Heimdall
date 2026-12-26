//! The ways out of a save in pieces: the journal next to it, the word of the person, and
//! what never passes for a good one.

use super::super::fingerprint::Expected;
use super::super::pending::{is_settled, unsettled_saves};
use super::super::records::BackupId;
use super::super::vault::Replacement;
use super::*;

const MOON: &str = "stardew/Saves/Moon_2";
const SEAL: &str = ".heimdall-seal";

fn farm() -> Scenario {
    let [_, farm, ..] = Scenario::all();
    farm
}

/// Runs `work` until it dies at step `at`. `false` once it ends before that.
fn dies_at(phone: &Phone, at: usize, work: impl Fn(&Vault)) -> bool {
    let step = Cell::new(0);
    let died = Cell::new(false);
    let before = |_| {
        if step.replace(step.get() + 1) == at {
            died.set(true);
            resume_unwind(Box::new("killed"));
        }
        Ok(())
    };
    let vault = phone.vault(&before);
    let result = catch_unwind(AssertUnwindSafe(|| work(&vault)));
    assert_eq!(result.is_err(), died.get(), "failed at step {at}");
    died.get()
}

fn forget_seals(phone: &Phone) {
    for path in phone.files("data").keys().filter(|p| p.ends_with(SEAL)) {
        fs::remove_file(phone.data.join(path)).unwrap();
    }
}

/// A farm whose files are of two versions, with neither a journal nor a backup.
fn stuck_farm(test: &str) -> (Phone, Files) {
    let (phone, id) = farm().phone(test, 0);
    kill_in_the_middle(&phone, &id, FARMS);
    fs::remove_dir_all(&phone.store).unwrap();
    forget_seals(&phone);
    let pieces = phone.visible(FARMS);
    assert!(is_interrupted(&phone));
    (phone, pieces)
}

fn is_interrupted(phone: &Phone) -> bool {
    match phone.vault(&never_fails).recover() {
        Ok(()) => false,
        Err(failures) => {
            assert!(
                matches!(failures[..], [Failure::Interrupted(_)]),
                "{failures:?}"
            );
            true
        }
    }
}

fn put_farm_leftovers(phone: &Phone, leftovers: &[(&str, &str)]) {
    phone
        .write(&format!("{FARMS}/Sun_1/SaveGameInfo"), "info")
        .write(&format!("{FARMS}/Sun_1/Sun_1"), "main");
    for (name, data) in leftovers {
        phone.write(&format!("{FARMS}/Sun_1/.heimdall-{name}"), data);
    }
}

#[test]
fn a_restore_killed_at_any_step_ends_even_without_the_backups_folder() {
    let mut mixed = 0;
    for scenario in Scenario::all() {
        for at in 0.. {
            let (phone, id) = scenario.phone("unlock-no-store", 0);
            let died = dies_at(&phone, at, |vault| drop(vault.restore(&id)));
            fs::remove_dir_all(&phone.store).unwrap();
            let visible = phone.visible(scenario.folder);
            if visible != scenario.old && visible != scenario.new {
                mixed += 1;
            }
            let context = format!("{} at step {at}", scenario.name);
            assert!(!is_interrupted(&phone), "{context}");
            let visible = phone.visible(scenario.folder);
            assert!(
                visible == scenario.old || visible == scenario.new,
                "{context}: {visible:?}"
            );
            let left = phone.files(scenario.folder);
            assert!(!left.keys().any(|p| p.ends_with(SEAL)), "{context}");
            if !died {
                break;
            }
        }
    }
    assert!(mixed > 3, "no death left a save in pieces");
}

#[test]
fn settling_from_the_seal_can_die_at_any_step() {
    let farm = farm();
    for at in 0.. {
        let (phone, id) = farm.phone("unlock-seal-dies", 0);
        kill_in_the_middle(&phone, &id, FARMS);
        fs::remove_dir_all(&phone.store).unwrap();
        let died = dies_at(&phone, at, |vault| vault.recover().unwrap());
        assert!(!is_interrupted(&phone), "at {at}");
        assert_eq!(phone.visible(FARMS), farm.old, "at {at}");
        if !died {
            assert!(at > 5, "too few steps");
            break;
        }
    }
}

#[test]
fn a_seal_waits_for_the_game_to_close() {
    let farm = farm();
    let (phone, id) = farm.phone("unlock-open", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    fs::remove_dir_all(&phone.store).unwrap();
    let before = phone.files(FARMS);
    phone.process(40, STARDEW);
    let failures = phone.vault(&never_fails).recover().unwrap_err();
    assert!(matches!(failures[..], [Failure::GameOpen(Game::Stardew)]));
    let refused = phone.vault(&never_fails).settle_save(FARM).unwrap_err();
    assert!(!refused.message("copiar").contains("Nada foi alterado"));
    assert_eq!(phone.files(FARMS), before);
    assert_eq!(unsettled_saves(&phone.data, &[&phone.store]), [FARM]);
    fs::remove_dir_all(phone.proc.join("40")).unwrap();
    phone.vault(&never_fails).settle_save(FARM).unwrap();
    assert_eq!(phone.files(FARMS), farm.old);
}

#[test]
fn a_seal_only_counts_next_to_the_save_it_names() {
    let farm = farm();
    let (phone, id) = farm.phone("unlock-copied", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    for (path, data) in phone.files(&format!("{FARMS}/Sun_1")) {
        let path = path.replace("Sun_1", "Moon_2");
        phone.write(&format!("{FARMS}/Moon_2/{path}"), &data);
    }
    let copied = phone.files(&format!("{FARMS}/Moon_2"));
    fs::remove_dir_all(&phone.store).unwrap();
    assert!(is_interrupted(&phone));
    assert_eq!(phone.files(&format!("{FARMS}/Moon_2")), copied);
    assert_eq!(phone.files(FARMS)["Sun_1/SaveGameInfo"], "old info");
    assert_eq!(unsettled_saves(&phone.data, &[&phone.store]), [MOON]);
}

#[test]
fn leftovers_that_prove_that_nothing_was_swapped_are_cleared() {
    let harmless: [&[(&str, &str)]; 4] = [
        &[("0.old", "info"), ("1.old", "main")],
        &[("0.old", "info"), ("0.new", "new info"), ("1.old", "main")],
        &[("0.new", "new info"), ("1.old", "main"), ("1.new", "new")],
        &[("seal", "cut"), ("0.old", "info"), ("1.old", "main")],
    ];
    for leftovers in harmless {
        for at in 0.. {
            let phone = Phone::new("unlock-harmless");
            put_farm_leftovers(&phone, leftovers);
            let save = phone.visible(FARMS);
            let died = dies_at(&phone, at, |vault| vault.recover().unwrap());
            assert!(!is_interrupted(&phone), "{leftovers:?} at {at}");
            assert_eq!(phone.visible(FARMS), save);
            if !died {
                assert_eq!(phone.files(FARMS), save);
                break;
            }
        }
    }
}

#[test]
fn leftovers_with_any_sign_of_a_swap_are_not_cleared() {
    let doubtful: [&[(&str, &str)]; 7] = [
        // The summary went in, and the main file did not.
        &[("0.old", "old info"), ("1.old", "main"), ("1.new", "new")],
        // The same, with nothing to compare: it was not there before.
        &[("1.old", "main"), ("1.new", "new")],
        &[("1.new", "new")],
        &[("0.old", "info")],
        &[("0.old", "main"), ("1.old", "info")],
        &[("0.old", "info"), ("1.old", "main"), ("pieces", "")],
        &[("0.old", "info"), ("1.old", "main"), ("0.none", "")],
    ];
    for leftovers in doubtful {
        let phone = Phone::new("unlock-doubtful");
        put_farm_leftovers(&phone, leftovers);
        let before = phone.files(FARMS);
        assert!(is_interrupted(&phone), "{leftovers:?}");
        assert_eq!(phone.files(FARMS), before);
    }
}

/// Maps equal in both versions, and one that only came in.
#[test]
fn a_map_that_was_only_added_is_a_sign_of_a_swap() {
    let mut whole = 0;
    let versions = [("main", "main"), ("main", "new main")];
    for (old_main, new_main) in versions {
        let scenario = Scenario {
            name: "added-map",
            save_id: CHARACTER,
            folder: PLAYERS,
            old: files(&[("ada.plr", old_main), ("ada/a.map", "a")]),
            new: files(&[
                ("ada.plr", new_main),
                ("ada/a.map", "a"),
                ("ada/b.map", "b"),
            ]),
        };
        for at in 0.. {
            let (phone, id) = scenario.phone("unlock-added", 0);
            let died = dies_at(&phone, at, |vault| drop(vault.restore(&id)));
            fs::remove_dir_all(&phone.store).unwrap();
            forget_seals(&phone);
            // Another character reuses the names next to the main files.
            for index in 0..3 {
                for end in ["old", "new"] {
                    let name = format!("{PLAYERS}/.heimdall-{index}.{end}");
                    fs::remove_file(phone.root.join(name)).ok();
                }
            }
            if !is_interrupted(&phone) {
                let visible = phone.visible(PLAYERS);
                assert!(
                    visible == scenario.old || visible == scenario.new,
                    "at {at}: {visible:?}"
                );
                whole += 1;
            }
            if !died {
                break;
            }
        }
    }
    assert!(whole > 0);
}

#[test]
fn the_word_of_the_person_frees_the_save_and_can_die_at_any_step() {
    for at in 0.. {
        let (phone, pieces) = stuck_farm("unlock-accept");
        phone.write(&format!("{FARMS}/Moon_2/Moon_2"), "moon");
        phone.write(&format!("{FARMS}/Moon_2/.heimdall-pieces"), "");
        let died = dies_at(&phone, at, |vault| vault.accept(FARM).unwrap());
        assert_eq!(phone.files(FARMS)["Sun_1/Sun_1"], pieces["Sun_1/Sun_1"]);
        if is_settled(&phone.data, &phone.store, FARM) {
            assert!(phone.has_backup_of(&pieces), "cleared before the copy");
        }
        phone.vault(&never_fails).accept(FARM).unwrap();
        assert!(is_settled(&phone.data, &phone.store, FARM), "at {at}");
        let copies = phone.list();
        assert_eq!(copies.len(), 1, "at {at}");
        assert_ne!(copies[0].save.warning, Some(Warning::Unreadable));
        assert!(phone.has_backup_of(&pieces), "at {at}");
        // The other one still waits for an answer.
        assert_eq!(unsettled_saves(&phone.data, &[&phone.store]), [MOON]);
        let mut visible = phone.visible(FARMS);
        visible.remove("Moon_2/Moon_2").unwrap();
        assert_eq!(visible, pieces, "at {at}");
        if !died {
            assert!(at > 10, "too few steps");
            assert!(!phone.files(FARMS).keys().any(|p| p.starts_with("Sun_1/.")));
            break;
        }
    }
}

#[test]
fn accepting_first_tries_to_settle() {
    let farm = farm();
    let (phone, id) = farm.phone("unlock-accept-settles", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    let ids = phone.ids();
    phone.vault(&never_fails).accept(FARM).unwrap();
    assert_eq!(phone.files(FARMS), farm.old);
    assert_eq!(phone.ids(), ids);
}

#[test]
fn accepting_frees_a_save_whose_old_version_is_lost() {
    let (phone, id) = farm().phone("unlock-accept-hopeless", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    let pieces = phone.visible(FARMS);
    phone.write(&format!("{FARMS}/Sun_1/.heimdall-0.old"), "garbage");
    assert!(is_interrupted(&phone));
    phone.vault(&never_fails).accept(FARM).unwrap();
    assert!(!is_interrupted(&phone));
    assert_eq!(phone.files(FARMS), pieces);
    assert!(phone.has_backup_of(&pieces));
}

#[test]
fn accepting_is_refused_with_the_game_open_or_without_the_main_file() {
    let (phone, _) = stuck_farm("unlock-accept-refused");
    let accept = || super::super::accept(&phone.data, &phone.store, FARM);
    phone.process(40, STARDEW);
    let before = phone.files(FARMS);
    let Err(RestoreFailure::Unchanged(reason)) =
        phone.vault(&never_fails).accept(FARM).map_err(|failure| {
            assert!(
                matches!(&failure, Failure::OverPieces(f) if matches!(**f, Failure::GameOpen(_)))
            );
            RestoreFailure::Unchanged(failure.message("guardar"))
        })
    else {
        panic!("accepted");
    };
    assert!(!reason.contains("Nada foi alterado"), "{reason}");
    assert_eq!(phone.files(FARMS), before);
    fs::remove_dir_all(phone.proc.join("40")).unwrap();

    fs::remove_file(phone.root.join(FARMS).join("Sun_1/Sun_1")).unwrap();
    let refused = phone.vault(&never_fails).accept(FARM);
    assert!(matches!(refused, Err(Failure::OverPieces(_))));
    assert!(is_interrupted(&phone));
    assert_eq!(phone.list(), []);
    // The public door tells the two apart by itself.
    assert!(accept().is_err());
}

/// The pieces, and the copy made of them when another version came over them.
fn with_a_marked_copy(test: &str) -> (Phone, Files, String) {
    let farm = farm();
    let (phone, id) = farm.phone(test, 0);
    kill_in_the_middle(&phone, &id, FARMS);
    fs::remove_file(phone.store.join(".pending-stardew")).unwrap();
    forget_seals(&phone);
    let pieces = phone.visible(FARMS);
    // There is nothing good to go back to.
    assert_eq!(phone.restore(&id).unwrap().replaced, None);
    assert!(!is_interrupted(&phone));
    let marked = phone.list().into_iter().find(|backup| {
        let stored = fs::read_to_string(phone.store.join(&backup.id).join("1")).unwrap();
        let summary = fs::read_to_string(phone.store.join(&backup.id).join("0")).unwrap();
        stored == pieces["Sun_1/Sun_1"] && summary == pieces["Sun_1/SaveGameInfo"]
    });
    let marked = marked.unwrap();
    assert_eq!(marked.save.warning, Some(Warning::Incomplete));
    (phone, pieces, marked.id)
}

#[test]
fn a_copy_of_pieces_never_becomes_a_good_save_wherever_the_restore_dies() {
    for without_store in [false, true] {
        for at in 0.. {
            let (phone, pieces, marked) = with_a_marked_copy("unlock-marked");
            let died = dies_at(&phone, at, |vault| drop(vault.restore(&marked)));
            if without_store {
                fs::remove_dir_all(&phone.store).unwrap();
            }
            let interrupted = is_interrupted(&phone);
            let visible = phone.visible(FARMS);
            assert!(visible == pieces || visible == farm().new, "at {at}");
            assert_eq!(interrupted, visible == pieces, "at {at}");
            assert_eq!(!interrupted, is_settled(&phone.data, &phone.store, FARM));
            if !died {
                assert!(interrupted);
                break;
            }
        }
    }
}

#[test]
fn a_marked_character_without_maps_stays_marked() {
    let phone = Phone::new("unlock-marked-character");
    phone.write(&format!("{PLAYERS}/ada.plr"), "pieces");
    let id = phone.create(CHARACTER);
    phone.forge(&id, "\"version\":1", "\"inPieces\":true,\"version\":1");
    phone.write(&format!("{PLAYERS}/ada.plr"), "good");
    let good = phone.restore(&id).unwrap().replaced.unwrap();
    assert!(is_interrupted(&phone));
    phone.restore(&good).unwrap();
    assert!(!is_interrupted(&phone));
    assert_eq!(phone.files(PLAYERS), files(&[("ada.plr", "good")]));
}

#[test]
fn neither_kind_of_copy_stands_for_the_other() {
    let (phone, pieces, marked) = with_a_marked_copy("unlock-kinds");
    phone.restore(&marked).unwrap();
    phone.vault(&never_fails).accept(FARM).unwrap();
    let warnings = |phone: &Phone| {
        let list = phone.list().into_iter();
        let of_pieces = list.filter(|b| {
            fs::read_to_string(phone.store.join(&b.id).join("1")).unwrap() == pieces["Sun_1/Sun_1"]
                && fs::read_to_string(phone.store.join(&b.id).join("0")).unwrap()
                    == pieces["Sun_1/SaveGameInfo"]
        });
        let manifest = |b: Backup| {
            fs::read_to_string(phone.store.join(b.id).join("manifest.json"))
                .unwrap()
                .contains("inPieces")
        };
        let mut marks: Vec<_> = of_pieces.map(manifest).collect();
        marks.sort_unstable();
        marks
    };
    assert_eq!(warnings(&phone), [false, true]);
    // Now that it is good, going away from it can be undone.
    let other = phone.list().into_iter().find(|b| {
        fs::read_to_string(phone.store.join(&b.id).join("1")).unwrap() == farm().new["Sun_1/Sun_1"]
    });
    let replaced = phone.restore(&other.unwrap().id).unwrap().replaced.unwrap();
    phone.restore(&replaced).unwrap();
    assert!(!is_interrupted(&phone));
    assert_eq!(warnings(&phone), [false, true]);
}

#[test]
fn an_old_version_that_cannot_be_read_does_not_block_the_restore() {
    for has_journal in [false, true] {
        let farm = farm();
        let (phone, id) = farm.phone("unlock-unreadable", 0);
        kill_in_the_middle(&phone, &id, FARMS);
        if !has_journal {
            fs::remove_file(phone.store.join(".pending-stardew")).unwrap();
            forget_seals(&phone);
        }
        let old = phone.root.join(FARMS).join("Sun_1/.heimdall-0.old");
        // Like a bad sector: root would still read it.
        fs::set_permissions(old, fs::Permissions::from_mode(0o000)).unwrap();
        if has_journal {
            // The first attempt gives up on the journal, and says so.
            let failure = phone.restore(&id).unwrap_err();
            assert!(matches!(failure, Failure::Interrupted(_)), "{failure:?}");
        }
        phone.restore(&id).unwrap();
        assert_eq!(phone.files(FARMS), farm.new);
        assert!(!is_interrupted(&phone));
    }
}

#[test]
fn no_failure_over_pieces_says_that_nothing_changed() {
    let (phone, _) = stuck_farm("unlock-texts");
    phone.write(&format!("{FARMS}/Moon_2/Moon_2"), "moon");
    let pieces = phone.vault(&never_fails);
    let store = pieces.lock().unwrap();
    drop(store);
    let full = |step| match step {
        Step::Write => Err(io::ErrorKind::StorageFull.into()),
        _ => Ok(()),
    };
    let backup = {
        let good = farm();
        let other = Phone::new("unlock-texts-source");
        good.put(&other, &good.new);
        let id = other.create(FARM);
        fs::rename(other.store.join(&id), phone.store.join(&id)).unwrap();
        id
    };
    let mut failures = vec![
        phone.vault(&full).restore(&backup).unwrap_err(),
        phone.restore("42").unwrap_err(),
    ];
    phone.process(40, STARDEW);
    failures.push(phone.restore(&backup).unwrap_err());
    for failure in failures {
        assert!(!failure.keeps_the_save(), "{failure:?}");
        let message = failure.message("restaurar");
        assert!(!message.contains("Nada foi alterado"), "{message}");
        assert!(message.contains("continua incompleto"), "{message}");
    }
}

/// Puts the backup `id` in place as if it came from the other phone.
fn receive(phone: &Phone, id: &str) -> Result<Restored, Failure> {
    let vault = phone.vault(&never_fails);
    let store = vault.lock().unwrap();
    let (manifest, location) = vault::read_backup(&store, BackupId::parse(id).unwrap()).unwrap();
    let received = Replacement {
        source: store.subfolder(id.as_bytes()).unwrap(),
        manifest,
        location,
        id: None,
        expected: Expected::Anything,
    };
    vault.put_in_place(store, received)
}

#[test]
fn a_useless_journal_of_one_save_does_not_stop_another_from_arriving() {
    let (phone, id) = farm().phone("unlock-install", 0);
    phone.write(&format!("{FARMS}/Moon_2/Moon_2"), "moon");
    let moon = phone.create(MOON);
    kill_in_the_middle_of(&phone, &id);
    phone.write(&format!("{FARMS}/Sun_1/.heimdall-0.old"), "garbage");
    receive(&phone, &moon).unwrap();
    assert_eq!(phone.pending(), 0);
    assert_eq!(unsettled_saves(&phone.data, &[&phone.store]), [FARM]);
    // The one in pieces still takes only a backup.
    let refused = receive(&phone, &id);
    assert!(matches!(refused, Err(Failure::Interrupted(_))));
}

/// As [`kill_in_the_middle`], with other saves around.
fn kill_in_the_middle_of(phone: &Phone, id: &str) {
    let first = phone.root.join(FARMS).join("Sun_1/SaveGameInfo");
    let before = |_| {
        if fs::read_to_string(&first).unwrap() == "new info" {
            resume_unwind(Box::new("killed"));
        }
        Ok(())
    };
    let vault = phone.vault(&before);
    catch_unwind(AssertUnwindSafe(|| vault.restore(id))).unwrap_err();
}

#[test]
fn a_character_that_lost_its_folder_is_marked_before_its_journal_goes() {
    let phone = Phone::new("unlock-no-folder");
    phone
        .write(&format!("{PLAYERS}/ada.plr"), "x")
        .write(&format!("{WORLDS}/earth.wld"), "world");
    let world = phone.create(WORLD);
    phone.write(
        "app/backups/.pending-terraria",
        r#"{"version":1,"saveId":"terraria/Players/ada.plr","makesFolder":false,"changes":[
            {"part":{"map":"a.map"},"old":{"size":1,"sha256":""},"new":null},
            {"part":"main","old":{"size":1,"sha256":"2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881"},"new":{"size":1,"sha256":""}}]}"#,
    );
    receive(&phone, &world).unwrap();
    assert_eq!(phone.pending(), 0);
    assert_eq!(unsettled_saves(&phone.data, &[&phone.store]), [CHARACTER]);
    phone.vault(&never_fails).accept(CHARACTER).unwrap();
    assert!(!is_interrupted(&phone));
}
