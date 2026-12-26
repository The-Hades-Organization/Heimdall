//! Restores that died halfway and cannot count on their journal.

use super::super::fingerprint::Expected;
use super::super::pending::{is_settled, unsettled};
use super::super::records::BackupId;
use super::super::replace::Hopeless;
use super::super::vault::Replacement;
use super::*;

const JOURNAL: &str = "app/backups/.pending-stardew";
const SUMMARY: &str = "Sun_1/SaveGameInfo";
const SEAL: &str = "Sun_1/.heimdall-seal";

/// What may happen to a restore that died halfway before Heimdall runs again.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Damage {
    /// Both the one in the store and the one next to the save.
    JournalCut,
    JournalGone,
    /// The journal is fine, but the version to go back to is not.
    OldVersion,
}

const DAMAGES: [Damage; 3] = [Damage::JournalCut, Damage::JournalGone, Damage::OldVersion];

impl Damage {
    fn happen(self, phone: &Phone) {
        let journals = [JOURNAL.to_owned(), format!("{FARMS}/{SEAL}")].map(|j| phone.root.join(j));
        match self {
            Self::JournalCut => {
                for journal in journals {
                    let data = fs::read(&journal).unwrap();
                    fs::write(journal, &data[..data.len() / 2]).unwrap();
                }
            }
            Self::JournalGone => journals.iter().for_each(|j| fs::remove_file(j).unwrap()),
            Self::OldVersion => {
                let kept = phone.root.join(FARMS).join("Sun_1/.heimdall-0.old");
                fs::write(kept, "garbage").unwrap();
            }
        }
    }
}

fn farm() -> Scenario {
    let [_, farm, ..] = Scenario::all();
    farm
}

/// The store is full, the version in place is the oldest backup, and the restore of
/// the newest dies halfway.
fn half_restored_with_a_full_store(test: &str) -> (Phone, Scenario) {
    let farm = farm();
    let phone = Phone::new(test);
    farm.put(&phone, &farm.old);
    phone.create(FARM);
    for n in 2..KEPT_PER_SAVE {
        let data = format!("version {n}");
        farm.put(&phone, &files(&[("Sun_1/Sun_1", &data), (SUMMARY, &data)]));
        phone.create(FARM);
    }
    farm.put(&phone, &farm.new);
    let id = phone.create(FARM);
    farm.put(&phone, &farm.old);
    assert_eq!(phone.ids().len(), KEPT_PER_SAVE);
    kill_in_the_middle(&phone, &id, FARMS);
    (phone, farm)
}

/// A journal that is of no use may take the first attempt.
fn insist(phone: &Phone, version: &Files) {
    for _ in 0..2 {
        let wanted = phone.ids().into_iter().find(|id| {
            let stored = |name| fs::read_to_string(phone.store.join(id).join(name)).unwrap();
            stored("0") == version[SUMMARY] && stored("1") == version["Sun_1/Sun_1"]
        });
        if phone.restore(&wanted.unwrap()).is_ok() {
            return;
        }
    }
    panic!("the way out is closed");
}

#[test]
fn pieces_are_never_taken_for_a_save_and_never_cost_the_version_before() {
    for damage in DAMAGES {
        let (phone, farm) = half_restored_with_a_full_store("left-pieces");
        damage.happen(&phone);
        for _ in 0..2 {
            let failures = phone.vault(&never_fails).recover().unwrap_err();
            assert!(
                matches!(failures[..], [Failure::Interrupted(Game::Stardew)]),
                "{damage:?}: {failures:?}"
            );
        }
        // Each one leaves the pieces, or what came before, as one more backup.
        insist(&phone, &farm.new);
        assert_eq!(phone.files(FARMS), farm.new, "{damage:?}");
        phone.vault(&never_fails).recover().unwrap();
        assert!(phone.has_backup_of(&farm.old), "{damage:?}: lost");
        insist(&phone, &farm.old);
        assert_eq!(phone.files(FARMS), farm.old, "{damage:?}");
    }
}

#[test]
fn a_backup_in_use_is_safe_from_pruning_before_the_swap() {
    let (phone, farm) = half_restored_with_a_full_store("left-renewed");
    let newest = phone.ids().remove(0);
    let main = phone.store.join(newest).join("1");
    assert_eq!(fs::read_to_string(main).unwrap(), farm.old["Sun_1/Sun_1"]);
}

#[test]
fn a_forged_journal_does_not_delete_what_was_played() {
    let [.., deleted] = Scenario::all();
    let (phone, id) = deleted.phone("left-forged", 0);
    let main = phone.root.join(FARMS).join("Sun_1/Sun_1");
    let before = |_| {
        if main.exists() {
            resume_unwind(Box::new("killed"));
        }
        Ok(())
    };
    let vault = phone.vault(&before);
    catch_unwind(AssertUnwindSafe(|| vault.restore(&id))).unwrap_err();
    phone.write(&format!("{FARMS}/Sun_1/Sun_1"), "played");
    let path = phone.root.join(JOURNAL);
    let mut journal: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let played = super::super::disk::digest(&b"played"[..]).unwrap();
    let summary = journal["changes"][0]["new"].take();
    journal["changes"][0]["old"] = summary;
    journal["changes"][1]["new"] = serde_json::to_value(played).unwrap();
    phone.write(JOURNAL, &journal.to_string());
    phone.vault(&never_fails).recover().ok();
    assert_eq!(phone.files(FARMS)["Sun_1/Sun_1"], "played");
}

#[test]
fn playing_after_a_restore_that_ended_is_not_an_interruption() {
    let [character, ..] = Scenario::all();
    let mut played = 0;
    for at in 0.. {
        let (phone, id) = character.phone("left-played", 0);
        let kill = || resume_unwind(Box::new("killed"));
        let (_, stopped) = character.run(&phone, &id, |step| step == at, &kill);
        if phone.visible(PLAYERS) == character.new {
            played += 1;
            phone.write(&format!("{PLAYERS}/ada.plr"), "played");
            phone.vault(&never_fails).recover().unwrap();
            assert_eq!(phone.files(PLAYERS)["ada.plr"], "played", "at {at}");
            assert_eq!(phone.pending(), 0, "at {at}");
        }
        if !stopped {
            break;
        }
    }
    assert!(played > 3, "the swap never ended before the death");
}

#[test]
fn without_a_journal_only_a_whole_save_passes_for_one() {
    for scenario in Scenario::all() {
        let mut ended = 0;
        for at in 0.. {
            let (phone, id) = scenario.phone("left-no-journal", 0);
            let kill = || resume_unwind(Box::new("killed"));
            let (_, stopped) = scenario.run(&phone, &id, |step| step == at, &kill);
            for name in [".pending-stardew", ".pending-terraria"] {
                fs::remove_file(phone.store.join(name)).ok();
            }
            for path in phone.files("data").keys().filter(|p| p.ends_with("-seal")) {
                fs::remove_file(phone.data.join(path)).unwrap();
            }
            let context = format!("{} at step {at}", scenario.name);
            let visible = phone.visible(scenario.folder);
            match phone.vault(&never_fails).recover() {
                Ok(()) => {
                    assert!(
                        visible == scenario.old || visible == scenario.new,
                        "{context}: {visible:?}"
                    );
                    if visible == scenario.new && phone.files(scenario.folder) != visible {
                        ended += 1;
                    }
                }
                Err(failures) => assert!(
                    matches!(failures[..], [Failure::Interrupted(_)]),
                    "{context}: {failures:?}"
                ),
            }
            phone.restore(&id).unwrap();
            assert_eq!(phone.files(scenario.folder), scenario.new, "{context}");
            phone.vault(&never_fails).recover().unwrap();
            if !stopped {
                break;
            }
        }
        assert!(ended > 0, "{}: ended and still in the way", scenario.name);
    }
}

#[test]
fn a_restore_that_fails_or_dies_over_pieces_does_not_hide_them() {
    let kill = || -> io::Result<()> { resume_unwind(Box::new("killed")) };
    let fail = || Err(io::Error::other("injected"));
    for stop in [&kill as &dyn Fn() -> io::Result<()>, &fail] {
        for at in 0.. {
            let farm = farm();
            let (phone, id) = farm.phone("left-again", 0);
            kill_in_the_middle(&phone, &id, FARMS);
            Damage::JournalGone.happen(&phone);
            let pieces = phone.visible(FARMS);
            let (_, stopped) = farm.run(&phone, &id, |step| step == at, stop);
            let recovered = phone.vault(&never_fails).recover();
            let visible = phone.visible(FARMS);
            assert!(visible == pieces || visible == farm.new, "at {at}");
            assert_eq!(recovered.is_ok(), visible == farm.new, "at {at}");
            assert!(phone.has_backup_of(&farm.old), "at {at}");
            phone.restore(&id).unwrap();
            assert_eq!(phone.files(FARMS), farm.new, "at {at}");
            phone.vault(&never_fails).recover().unwrap();
            if !stopped {
                break;
            }
        }
    }
}

#[test]
fn pieces_are_neither_sent_nor_replaced_by_another_phone() {
    let farm = farm();
    let (phone, _) = farm.phone("left-refused", 0);
    let id = phone.ids().remove(0);
    kill_in_the_middle(&phone, &id, FARMS);
    Damage::JournalGone.happen(&phone);
    let vault = phone.vault(&never_fails);
    assert!(!is_settled(&phone.data, &phone.store, FARM));
    assert_eq!(unsettled(&phone.data, &[&phone.store]), [Game::Stardew]);
    let sent = vault.settle_save(FARM);
    assert!(matches!(sent, Err(Failure::Interrupted(Game::Stardew))));
    let store = vault.lock().unwrap();
    let (manifest, location) = vault::read_backup(&store, BackupId::parse(&id).unwrap()).unwrap();
    let received = Replacement {
        source: store.subfolder(id.as_bytes()).unwrap(),
        manifest,
        location,
        id: None,
        expected: Expected::Anything,
    };
    let result = vault.put_in_place(store, received);
    assert!(matches!(result, Err(Failure::Interrupted(Game::Stardew))));
    // The other saves go on.
    assert!(is_settled(&phone.data, &phone.store, WORLD));
    vault.settle_save("stardew/Saves/Moon_2").unwrap();
}

#[test]
fn a_failure_after_settling_another_restore_is_not_unchanged() {
    let farm = farm();
    let (phone, id) = farm.phone("left-settled", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    let full = |step| match step {
        // Settling only renames and deletes.
        Step::Write => Err(io::ErrorKind::StorageFull.into()),
        _ => Ok(()),
    };
    let failure = phone.vault(&full).restore(&id).unwrap_err();
    assert!(matches!(failure, Failure::Settled(Game::Stardew)));
    assert!(!failure.keeps_the_save());
    assert!(!failure.message("restaurar").contains("Nada foi alterado"));
    assert_eq!(phone.files(FARMS), farm.old);
}

#[test]
fn restoring_is_possible_even_with_a_useless_journal_in_each_store() {
    let (phone, farm) = half_restored_with_a_full_store("left-two-journals");
    Damage::OldVersion.happen(&phone);
    let journal =
        r#"{"version":1,"saveId":"stardew/Saves/Moon_2","makesFolder":false,"changes":[]}"#;
    phone.write("old/backups/.pending-stardew", journal);
    let old = phone.root.join("old/backups");
    let vault = phone.vault(&never_fails);
    let blocked = vault.adopt(&old, Hopeless::Leave);
    assert!(matches!(blocked, Err(Failure::Pending(Game::Stardew, _))));
    vault.adopt(&old, Hopeless::Forget).unwrap();
    assert!(!old.exists());
    insist(&phone, &farm.new);
    assert_eq!(phone.files(FARMS), farm.new);
    vault.recover().unwrap();
    assert!(phone.has_backup_of(&farm.old));
}
