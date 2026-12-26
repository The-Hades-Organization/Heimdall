//! Bringing over the store of earlier versions, which went away with the app.

use super::*;

const OLD: &str = "old/backups";
const MARS: &str = "terraria/Worlds/mars.wld";

impl Phone {
    fn old(&self) -> PathBuf {
        self.root.join(OLD)
    }

    fn adopt(&self, before: &dyn Fn(Step) -> io::Result<()>) -> Result<(), Failure> {
        self.vault(before).adopt(&self.old())
    }

    /// Backs up `content` as a world, `now` being when, as an earlier version would.
    fn create_old(&self, save_id: &str, content: &str, now: u64) -> String {
        fs::create_dir_all(self.root.join("old")).unwrap();
        self.create_in(&self.old(), save_id, content, now)
    }

    fn create_new(&self, save_id: &str, content: &str, now: u64) -> String {
        self.create_in(&self.store, save_id, content, now)
    }

    fn create_in(&self, store: &Path, save_id: &str, content: &str, now: u64) -> String {
        let name = save_id.rsplit('/').next().unwrap();
        self.write(&format!("{WORLDS}/{name}"), content);
        let vault = Vault {
            store,
            now: &|| at(now),
            ..self.vault(&never_fails)
        };
        vault.create(save_id).unwrap()
    }

    /// Id and content of every world listed, newest first.
    fn worlds(&self) -> Vec<(String, String)> {
        let content = |id: &String| fs::read_to_string(self.store.join(id).join("0")).unwrap();
        let ids = self.ids().into_iter();
        ids.map(|id| (id.clone(), content(&id))).collect()
    }
}

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(id, content): &(&str, &str)| ((*id).to_owned(), (*content).to_owned());
    pairs.iter().map(owned).collect()
}

#[test]
fn old_backups_move_with_their_ids_and_the_old_folder_goes_away() {
    let phone = Phone::new("adopt-all");
    phone.create_old(WORLD, "first", 100);
    phone.create_old(MARS, "second", 200);
    let old = vault::list(&phone.old()).unwrap();
    fs::create_dir(phone.old().join(".incoming")).unwrap();

    phone.adopt(&never_fails).unwrap();
    assert_eq!(vault::list(&phone.store).unwrap(), old);
    assert_eq!(
        phone.worlds(),
        pairs(&[("200", "second"), ("100", "first")])
    );
    assert!(!phone.old().exists());
    phone.restore("100").unwrap();
    assert_eq!(phone.files(WORLDS)["earth.wld"], "first");
}

#[test]
fn without_old_backups_nothing_is_touched() {
    let phone = Phone::new("adopt-nothing");
    let untouched = |_| panic!("touched the disk");
    phone.adopt(&untouched).unwrap();
    assert!(!phone.store.exists());
}

#[test]
fn both_stores_are_joined_before_the_oldest_go() {
    let phone = Phone::new("adopt-join");
    phone.create_old(MARS, "mars", 1);
    let half = KEPT_PER_SAVE as u64;
    for n in 0..half {
        phone.create_old(WORLD, &format!("old {n}"), 100 + 2 * n);
        phone.create_new(WORLD, &format!("new {n}"), 101 + 2 * n);
    }
    phone.adopt(&never_fails).unwrap();
    let mut wanted: Vec<_> = (100 + half..100 + 2 * half)
        .map(|id| id.to_string())
        .rev()
        .collect();
    wanted.push("1".into());
    assert_eq!(phone.ids(), wanted);
}

#[test]
fn a_taken_id_costs_neither_backup() {
    let phone = Phone::new("adopt-collision");
    phone.create_old(WORLD, "older", 50);
    phone.create_old(WORLD, "old", 100);
    phone.create_new(WORLD, "new", 100);
    phone.write("app/backups/50", "a file of the person");
    phone.adopt(&never_fails).unwrap();
    assert_eq!(
        phone.worlds(),
        pairs(&[("101", "old"), ("100", "new"), ("51", "older")])
    );
    assert_eq!(phone.files("app/backups")["50"], "a file of the person");
}

#[test]
fn an_interruption_at_any_step_neither_loses_nor_repeats_a_backup() {
    let kill = || -> io::Result<()> { resume_unwind(Box::new("killed")) };
    let fail = || Err(io::Error::other("injected"));
    // The last one is a disk that stops working for good.
    let stops: [(&dyn Fn() -> io::Result<()>, bool); 3] =
        [(&kill, false), (&fail, false), (&fail, true)];
    for (stop, for_good) in stops {
        for at in 0.. {
            let phone = Phone::new("adopt-interrupted");
            phone.create_old(WORLD, "first", 100);
            phone.create_old(WORLD, "second", 200);
            phone.create_new(WORLD, "third", 200);
            let step = Cell::new(0);
            let stopped = Cell::new(false);
            let before = |_| {
                let current = step.replace(step.get() + 1);
                if current == at || for_good && current > at {
                    stopped.set(true);
                    return stop();
                }
                Ok(())
            };
            let result = catch_unwind(AssertUnwindSafe(|| phone.adopt(&before)));
            // Until it ends well, whatever is not in the new store is still in the old.
            let mut found: Vec<_> = phone.worlds().into_iter().map(|(_, c)| c).collect();
            if phone.old().exists() {
                for backup in vault::list(&phone.old()).unwrap().backups {
                    let file = phone.old().join(backup.id).join("0");
                    found.push(fs::read_to_string(file).unwrap());
                }
            }
            for content in ["first", "second", "third"] {
                assert!(found.iter().any(|c| c == content), "{content} at {at}");
            }
            if let Ok(Ok(())) = result {
                assert_eq!(phone.ids().len(), 3, "at {at}");
            }

            phone.adopt(&never_fails).unwrap();
            assert_eq!(
                phone.worlds(),
                pairs(&[("201", "second"), ("200", "third"), ("100", "first")]),
                "at {at}"
            );
            assert!(!phone.old().exists(), "at {at}");
            if !stopped.get() {
                assert!(at > 20, "too few steps were injected");
                break;
            }
        }
    }
}

#[test]
fn one_that_cannot_be_copied_stays_and_is_reported_without_stopping_the_others() {
    let phone = Phone::new("adopt-one-fails");
    phone.create_old(WORLD, "first", 100);
    phone.create_old(WORLD, "second", 200);
    let failed = Cell::new(false);
    let before = |step| {
        if step == Step::Write && !failed.replace(true) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        Ok(())
    };
    let failure = phone.adopt(&before).unwrap_err();
    let message = failure.message_for_adoption();
    assert!(message.contains("Falta espaço"), "{message}");
    assert_eq!(phone.ids(), ["100"]);
    assert_eq!(vault::list(&phone.old()).unwrap().backups[0].id, "200");
}

#[test]
fn a_backup_already_damaged_moves_as_it_is() {
    let phone = Phone::new("adopt-damaged");
    phone.create_old(WORLD, "world", 100);
    fs::write(phone.old().join("100/0"), "w0rld").unwrap();
    phone.adopt(&never_fails).unwrap();
    assert_eq!(phone.worlds(), pairs(&[("100", "w0rld")]));
    assert!(matches!(phone.restore("100"), Err(Failure::DamagedBackup)));
}

#[test]
fn what_is_not_a_backup_stays_in_the_old_folder() {
    let phone = Phone::new("adopt-strange");
    phone.create_old(WORLD, "world", 100);
    phone
        .write(&format!("{OLD}/notes.txt"), "notes")
        .write(&format!("{OLD}/300/0"), "no manifest");
    phone.adopt(&never_fails).unwrap();
    assert_eq!(phone.ids(), ["100"]);
    let left = files(&[("notes.txt", "notes"), ("300/0", "no manifest")]);
    assert_eq!(phone.files(OLD), left);
    // It is asked for before every operation.
    let untouched = |step| match step {
        Step::Remove => Ok(()),
        step => panic!("{step:?}"),
    };
    phone.adopt(&untouched).unwrap();
}

/// A farm restored halfway from the old store.
fn half_restored(test: &str) -> (Phone, Scenario) {
    let [_, farm, ..] = Scenario::all();
    let (phone, id) = farm.phone(test, 0);
    kill_in_the_middle(&phone, &id, FARMS);
    fs::create_dir(phone.root.join("old")).unwrap();
    fs::rename(&phone.store, phone.old()).unwrap();
    (phone, farm)
}

#[test]
fn a_restore_left_pending_in_the_old_store_is_undone_from_the_new_one() {
    for at in 0..8 {
        let (phone, farm) = half_restored("adopt-pending");
        let step = Cell::new(0);
        let kill = |_| {
            if step.replace(step.get() + 1) == at {
                resume_unwind(Box::new("killed"));
            }
            Ok(())
        };
        catch_unwind(AssertUnwindSafe(|| phone.adopt(&kill))).unwrap_err();
        phone.adopt(&never_fails).unwrap();
        assert_eq!(phone.pending(), 1);
        assert!(!phone.old().exists());
        phone.vault(&never_fails).recover().unwrap();
        assert_eq!(phone.files(FARMS), farm.old);
        assert!(phone.has_backup_of(&farm.old));
    }
}

#[test]
fn a_journal_never_replaces_a_different_one() {
    let (phone, farm) = half_restored("adopt-two-journals");
    let journal =
        r#"{"version":1,"saveId":"stardew/Saves/Moon_2","makesFolder":false,"changes":[]}"#;
    phone.write("app/backups/.pending-stardew", journal);
    let result = phone.adopt(&never_fails);
    assert!(matches!(result, Err(Failure::Pending(Game::Stardew, _))));
    assert_eq!(phone.files("app/backups")[".pending-stardew"], journal);
    assert!(phone.old().join(".pending-stardew").exists());

    phone.vault(&never_fails).recover().unwrap();
    phone.adopt(&never_fails).unwrap();
    assert_eq!(phone.pending(), 1);
    assert!(phone.has_backup_of(&farm.old));
}

#[test]
fn a_store_in_use_is_left_alone() {
    let phone = Phone::new("adopt-busy");
    phone.create_old(WORLD, "old", 100);
    let id = phone.create_new(WORLD, "new", 200);
    let tried = Cell::new(false);
    let before = |_| {
        tried.set(true);
        assert!(matches!(phone.adopt(&never_fails), Err(Failure::Busy)));
        Ok(())
    };
    phone.vault(&before).restore(&id).unwrap();
    assert!(tried.get());
    assert!(phone.old().join("100").exists());
}

#[test]
fn a_file_in_place_of_the_store_costs_nothing() {
    let phone = Phone::new("adopt-blocked");
    phone.create_old(WORLD, "old", 100);
    fs::write(&phone.store, "a file of the person").unwrap();
    let failure = phone.adopt(&never_fails).unwrap_err();
    assert!(matches!(failure, Failure::StoreUnavailable));
    assert!(phone.old().join("100").exists());
    assert_eq!(fs::read(&phone.store).unwrap(), b"a file of the person");
}
