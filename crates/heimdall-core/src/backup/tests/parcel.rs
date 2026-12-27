//! Saves going from one phone to another, through the outbox and the inbox.

use super::super::fingerprint;
use super::super::parcel::Refusal;
use super::super::pending::is_settled;
use super::*;
use crate::transfer;

const BOXES: &str = "app/inbox";
const NAME: &str = "received";

/// Contents the games' readers take for an unknown version, not for a cut file.
fn main_of_farm(data: &str) -> String {
    format!("{data}</SaveGame>")
}

fn farm_info(data: &str) -> String {
    format!("<other>{data}</other>")
}

fn character(data: &str) -> String {
    format!("{data:-<32}")
}

fn world(data: &str) -> String {
    format!("{data:-<8}")
}

fn owned<const N: usize>(pairs: [(&str, String); N]) -> Files {
    pairs.map(|(path, data)| (path.to_owned(), data)).into()
}

fn farm(data: &str) -> Files {
    owned([
        ("Sun_1/Sun_1", main_of_farm(data)),
        ("Sun_1/SaveGameInfo", farm_info(data)),
    ])
}

fn scenarios() -> [Scenario; 6] {
    let map = |data: &str| data.to_owned();
    [
        Scenario {
            name: "character",
            save_id: CHARACTER,
            folder: PLAYERS,
            old: owned([
                ("ada.plr", character("old")),
                ("ada/a.map", map("old a")),
                ("ada/b.map", map("old b")),
                ("ada/same.map", map("same")),
            ]),
            new: owned([
                ("ada.plr", character("new")),
                ("ada/a.map", map("new a")),
                ("ada/c.map", map("new c")),
                ("ada/same.map", map("same")),
            ]),
        },
        Scenario {
            name: "farm",
            save_id: FARM,
            folder: FARMS,
            old: farm("old"),
            new: farm("new"),
        },
        Scenario {
            name: "world",
            save_id: WORLD,
            folder: WORLDS,
            old: owned([("earth.wld", world("old"))]),
            new: owned([("earth.wld", world("new"))]),
        },
        Scenario {
            name: "deleted-farm",
            save_id: FARM,
            folder: FARMS,
            old: Files::new(),
            new: farm("new"),
        },
        Scenario {
            name: "town",
            save_id: TOWN,
            folder: TOWNS,
            old: super::files(&OLD_TOWN),
            new: super::files(&NEW_TOWN),
        },
        Scenario {
            name: "deleted-town",
            save_id: TOWN,
            folder: TOWNS,
            old: Files::new(),
            new: super::files(&NEW_TOWN),
        },
    ]
}

impl Phone {
    fn outbox(&self) -> PathBuf {
        self.root.join("app/outbox")
    }

    fn inbox(&self) -> PathBuf {
        self.root.join(BOXES)
    }

    fn stage(&self, save_id: &str) -> Result<heimdall_types::Parcel, Refusal> {
        self.stage_with(&never_fails, save_id)
    }

    fn stage_with(
        &self,
        before: &dyn Fn(Step) -> io::Result<()>,
        save_id: &str,
    ) -> Result<heimdall_types::Parcel, Refusal> {
        let outbox = self.outbox();
        let vault = Vault {
            store: &outbox,
            ..self.vault(before)
        };
        vault.stage(save_id)
    }

    fn install(&self, save_id: &str, expected: Option<&str>) -> Result<Restored, Refusal> {
        self.vault(&never_fails)
            .install(&self.inbox(), save_id, NAME, expected)
    }

    fn check(&self, save_id: &str) -> Result<(), Refusal> {
        super::super::parcel::check(&self.inbox(), save_id, NAME).map(|_| ())
    }

    fn fingerprint(&self, save_id: &str) -> Option<String> {
        transfer::catalog(&self.data)
            .versions
            .into_iter()
            .find(|version| version.save.id == save_id)?
            .fingerprint
    }

    /// Does the job of the app and the network.
    fn carry(&self, from: &Path) {
        let to = self.inbox().join(NAME);
        if to.exists() {
            fs::remove_dir_all(&to).unwrap();
        }
        fs::create_dir_all(&to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }

    fn forge_parcel(&self, from: &str, to: &str) {
        let path = self.inbox().join(NAME).join("manifest.json");
        let manifest = fs::read_to_string(&path).unwrap();
        assert!(manifest.contains(from), "{from} not in {manifest}");
        fs::write(path, manifest.replace(from, to)).unwrap();
    }
}

impl Scenario {
    /// The old version in place and the new one in the inbox, sent by the returned
    /// second phone. Also returns the fingerprint of the old one.
    fn received(&self, test: &str) -> (Phone, Phone, Option<String>) {
        let sender = Phone::new(&format!("parcel-{test}-{}-sender", self.name));
        self.put(&sender, &self.new);
        sender.stage(self.save_id).unwrap();
        let phone = Phone::new(&format!("parcel-{test}-{}", self.name));
        self.put(&phone, &self.old);
        let expected = phone.fingerprint(self.save_id);
        assert_eq!(expected.is_none(), self.old.is_empty());
        self.send(&sender, &phone);
        (phone, sender, expected)
    }

    fn send(&self, sender: &Phone, phone: &Phone) {
        let [parcel] = &entries(&sender.outbox())[..] else {
            panic!("not one parcel");
        };
        phone.carry(&sender.outbox().join(parcel));
    }

    fn run_install(
        &self,
        phone: &Phone,
        expected: Option<&str>,
        reached: impl Fn(usize) -> bool,
        stop: &dyn Fn() -> io::Result<()>,
    ) -> (std::thread::Result<Result<Restored, Refusal>>, bool) {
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
        let inbox = phone.inbox();
        let install = || vault.install(&inbox, self.save_id, NAME, expected);
        let result = catch_unwind(AssertUnwindSafe(install));
        (result, stopped.get())
    }

    /// As a sync repeated from the start: compare, send and install.
    fn sync_again(&self, sender: &Phone, phone: &Phone, context: &str) {
        self.send(sender, phone);
        let expected = phone.fingerprint(self.save_id);
        phone
            .install(self.save_id, expected.as_deref())
            .unwrap_or_else(|error| panic!("{context}: {error:?}"));
        assert_eq!(phone.files(self.folder), self.new, "{context}");
        assert_eq!(
            phone.fingerprint(self.save_id),
            sender.fingerprint(self.save_id),
            "{context}"
        );
    }
}

fn entries(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

/// Also before it is in place, for whoever got it from someone else than its sender.
#[test]
fn the_check_says_which_version_the_parcel_carries() {
    for scenario in scenarios() {
        let (phone, sender, _) = scenario.received("identify");
        let found = transfer::identify(&phone.inbox(), scenario.save_id, NAME).unwrap();
        assert_eq!(Some(found), sender.fingerprint(scenario.save_id));
    }
}

#[test]
fn a_parcel_replaces_the_save_on_the_other_phone() {
    for scenario in scenarios() {
        let (phone, sender, expected) = scenario.received("copy");
        let restored = phone
            .install(scenario.save_id, expected.as_deref())
            .unwrap();
        assert_eq!(phone.files(scenario.folder), scenario.new);
        assert_eq!(restored.replaced.is_none(), scenario.old.is_empty());
        assert!(scenario.old.is_empty() || phone.has_backup_of(&scenario.old));
        assert_eq!(
            phone.fingerprint(scenario.save_id),
            sender.fingerprint(scenario.save_id)
        );
        assert_eq!(entries(&phone.inbox()), Vec::<String>::new());

        if let Some(replaced) = restored.replaced {
            phone.restore(&replaced).unwrap();
            assert_eq!(phone.files(scenario.folder), scenario.old);
            assert_eq!(phone.fingerprint(scenario.save_id), expected);
        }
    }
}

#[test]
fn a_parcel_describes_what_it_carries_and_is_open_to_the_app() {
    let phone = Phone::new("parcel-stage");
    phone
        .write(&format!("{WORLDS}/earth.wld"), &world("one"))
        .write(&format!("{WORLDS}/mars.wld"), &world("two"));
    phone.stage("terraria/Worlds/mars.wld").unwrap();
    fs::write(phone.outbox().join(".leftover"), "x").unwrap();

    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let parcel = phone.stage(WORLD).unwrap();
    assert_eq!(entries(&phone.outbox()), std::slice::from_ref(&parcel.id));
    assert_eq!(Some(parcel.fingerprint), phone.fingerprint(WORLD));
    let folder = format!("app/outbox/{}", parcel.id);
    let size: usize = phone.files(&folder).values().map(String::len).sum();
    assert_eq!(parcel.size, size as u64);

    let mode = |path: &str| phone.metadata(path).mode() & 0o777;
    assert_eq!(mode(&folder), 0o777);
    for file in ["0", "manifest.json"] {
        assert_eq!(mode(&format!("{folder}/{file}")), 0o666);
    }
}

#[test]
fn a_new_outbox_is_open_to_the_app() {
    let phone = Phone::new("parcel-outbox");
    phone.write(&format!("{WORLDS}/earth.wld"), &world("one"));
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    phone.stage(WORLD).unwrap();
    assert_eq!(phone.metadata("app/outbox").mode() & 0o777, 0o777);
}

#[test]
fn a_stage_that_fails_leaves_the_save_and_no_parcel() {
    for scenario in scenarios() {
        if scenario.old.is_empty() {
            continue;
        }
        for at in 0.. {
            let phone = Phone::new(&format!("parcel-stage-failure-{}", scenario.name));
            scenario.put(&phone, &scenario.old);
            let step = Cell::new(0);
            let before = |_| {
                if step.replace(step.get() + 1) == at {
                    return Err(io::Error::other("injected"));
                }
                Ok(())
            };
            let result = phone.stage_with(&before, scenario.save_id);
            let context = format!("{} at step {at}", scenario.name);
            assert_eq!(phone.files(scenario.folder), scenario.old, "{context}");
            let listed = vault::list(&phone.outbox()).unwrap().backups.len();
            assert_eq!(listed, usize::from(result.is_ok()), "{context}");
            phone.stage(scenario.save_id).unwrap();
            assert_eq!(entries(&phone.outbox()).len(), 1, "{context}");
            if step.get() <= at {
                break;
            }
        }
    }
}

#[test]
fn neither_side_copies_with_the_game_open() {
    let [_, farm, ..] = scenarios();
    let (phone, sender, expected) = farm.received("open-game");
    phone.process(20, STARDEW);
    sender.process(20, STARDEW);
    let refusal = phone.install(FARM, expected.as_deref()).unwrap_err();
    assert!(matches!(
        refusal,
        Refusal::Failed(Failure::GameOpen(Game::Stardew))
    ));
    assert!(refusal.message_for_install().contains("Stardew Valley"));
    let refusal = sender.stage(FARM).unwrap_err();
    assert!(matches!(
        refusal,
        Refusal::Failed(Failure::GameOpen(Game::Stardew))
    ));
    assert_eq!(phone.files(FARMS), farm.old);
    assert_eq!(phone.list(), []);
}

#[test]
fn a_game_opened_while_staging_refuses_the_parcel() {
    let phone = Phone::new("parcel-stage-opens");
    phone.write(&format!("{WORLDS}/earth.wld"), &world("one"));
    let before = |step| {
        if step == Step::Rename {
            phone.process(22, TERRARIA);
        }
        Ok(())
    };
    let result = phone.stage_with(&before, WORLD);
    assert!(matches!(
        result,
        Err(Refusal::Failed(Failure::GameOpen(Game::Terraria)))
    ));
    assert_eq!(entries(&phone.outbox()), Vec::<String>::new());
}

#[test]
fn a_save_other_than_expected_is_never_replaced() {
    for scenario in scenarios() {
        let (phone, sender, expected) = scenario.received("expected");
        let wrong = match expected {
            Some(_) => None,
            None => sender.fingerprint(scenario.save_id),
        };
        for expected in [wrong.as_deref(), Some("other")] {
            scenario.send(&sender, &phone);
            let refusal = phone.install(scenario.save_id, expected).unwrap_err();
            assert!(matches!(refusal, Refusal::Failed(Failure::SaveChanged)));
            assert_eq!(phone.files(scenario.folder), scenario.old);
            assert_eq!(phone.list(), []);
        }
    }
}

/// With the same size and date, only the content tells them apart.
#[test]
fn a_save_changed_at_any_step_before_the_swap_is_kept() {
    let [character, ..] = scenarios();
    // This map leaves with the old version, so it is not copied aside.
    let changed = format!("{PLAYERS}/ada/b.map");
    for at in 0.. {
        let (phone, _sender, expected) = character.received("changing");
        let step = Cell::new(0);
        let is_before_swap = Cell::new(false);
        let before = |kind| {
            let main = phone.root.join(PLAYERS).join("ada/a.map");
            let is_swapping = kind == Step::Rename && phone.pending() == 1;
            if step.replace(step.get() + 1) == at
                && !is_swapping
                && fs::read_to_string(main).unwrap() == "old a"
            {
                is_before_swap.set(true);
                phone.write(&changed, "OLD b");
            }
            Ok(())
        };
        let vault = phone.vault(&before);
        let result = vault.install(&phone.inbox(), CHARACTER, NAME, expected.as_deref());
        if !is_before_swap.get() {
            assert!(at > 10, "too few steps were changed");
            result.unwrap();
            break;
        }
        assert!(
            matches!(result, Err(Refusal::Failed(Failure::SaveChanged))),
            "step {at}: {result:?}"
        );
        assert_eq!(phone.files(PLAYERS)["ada/b.map"], "OLD b", "step {at}");
        assert_eq!(phone.files(PLAYERS)["ada.plr"], character.old["ada.plr"]);
        assert_eq!(phone.list(), [], "step {at}");
    }
}

#[test]
fn a_forged_or_damaged_parcel_changes_nothing() {
    let [character, farm, ..] = scenarios();
    let id = format!("\"id\":\"{CHARACTER}\"");
    let forgeries = [
        (id.as_str(), "\"id\":\"terraria/Players/../../x.plr\""),
        (&id, "\"id\":\"/etc/passwd\""),
        (&id, "\"id\":\"terraria/Worlds/ada.wld\""),
        ("\"a.map\"", "\"../a.map\""),
        ("\"a.map\"", "\"C.map\""),
        ("\"version\":1", "\"version\":2"),
        ("\"sha256\":\"", "\"sha256\":\"0"),
        ("\"size\":5", "\"size\":6"),
        ("}", ""),
    ];
    let (phone, sender, expected) = character.received("forged");
    let refuse = |context: &str| {
        let refusal = phone.install(CHARACTER, expected.as_deref()).unwrap_err();
        let message = refusal.message_for_install();
        assert!(message.contains("danificado"), "{context}: {message}");
        assert_eq!(phone.files("data"), before_data(&character), "{context}");
        assert_eq!(phone.list(), [], "{context}");
        assert_eq!(entries(&phone.inbox()), Vec::<String>::new(), "{context}");
    };
    for (from, to) in forgeries {
        character.send(&sender, &phone);
        phone.forge_parcel(from, to);
        refuse(to);
    }
    character.send(&sender, &phone);
    let map = phone.inbox().join(NAME).join("0");
    fs::write(&map, "NEW a").unwrap();
    refuse("other content");

    character.send(&sender, &phone);
    fs::remove_file(&map).unwrap();
    symlink("/etc/hostname", &map).unwrap();
    refuse("a link");

    // Whole by its manifest, but not as a save.
    let (phone, _sender, expected) = farm.received("cut");
    let folder = phone.inbox().join(NAME);
    let manifest = fs::read_to_string(folder.join("manifest.json")).unwrap();
    let stored: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    let files = stored["files"].as_array().unwrap();
    let cut = "cut";
    let digest = super::super::disk::digest(cut.as_bytes()).unwrap();
    let main = files
        .iter()
        .position(|file| file["part"] == "main")
        .unwrap();
    fs::write(folder.join(main.to_string()), cut).unwrap();
    let mut forged = stored.clone();
    forged["files"][main]["size"] = digest.size.into();
    forged["files"][main]["sha256"] = digest.sha256.into();
    fs::write(folder.join("manifest.json"), forged.to_string()).unwrap();
    let result = phone.install(FARM, expected.as_deref());
    assert!(matches!(result, Err(Refusal::DamagedParcel)));
    assert_eq!(phone.files(FARMS), farm.old);
}

#[test]
fn a_whole_parcel_of_another_save_changes_nothing() {
    let [character, farm, world, ..] = scenarios();
    let (phone, sender, expected) = character.received("other-save");
    let refuse = |sent_for: &str, expected: Option<&str>, context: &str| {
        let refusal = phone.install(sent_for, expected).unwrap_err();
        assert!(matches!(refusal, Refusal::OtherSave), "{context}");
        assert_eq!(phone.files("data"), before_data(&character), "{context}");
        assert_eq!(phone.list(), [], "{context}");
        assert_eq!(entries(&phone.inbox()), Vec::<String>::new(), "{context}");
    };
    // The one it carries exists here, and would be replaced.
    for sent_for in [farm.save_id, world.save_id, "", "terraria/Players/ADA.plr"] {
        for expected in [None, expected.as_deref()] {
            character.send(&sender, &phone);
            refuse(sent_for, expected, sent_for);
        }
    }
    // The one it carries does not, and would be created.
    character.send(&sender, &phone);
    phone.forge_parcel(CHARACTER, "terraria/Players/bob.plr");
    refuse(CHARACTER, expected.as_deref(), "bob");
}

fn before_data(scenario: &Scenario) -> Files {
    let folder = scenario.folder.strip_prefix("data/").unwrap();
    let old = scenario.old.iter();
    old.map(|(path, data)| (format!("{folder}/{path}"), data.clone()))
        .collect()
}

#[test]
fn a_forged_summary_is_never_used() {
    let [_, farm, ..] = scenarios();
    let (phone, _sender, expected) = farm.received("summary");
    phone.forge_parcel("\"name\":\"Sun_1\"", "\"name\":\"forged\"");
    phone.install(FARM, expected.as_deref()).unwrap();
    let catalog = transfer::catalog(&phone.data);
    assert_eq!(catalog.versions[0].save.name, "Sun_1");
    assert!(phone.list().iter().all(|b| b.save.name == "Sun_1"));
}

#[test]
fn refuses_parcel_names_that_are_not_plain() {
    let phone = Phone::new("parcel-names");
    phone.write(&format!("{WORLDS}/earth.wld"), &world("one"));
    fs::create_dir(phone.inbox()).unwrap();
    let before = phone.files("data");
    for bad in ["", ".", "..", "../backups", "a/b", "a\0", "gone"] {
        let result = phone
            .vault(&never_fails)
            .install(&phone.inbox(), WORLD, bad, None);
        assert!(matches!(result, Err(Refusal::MissingParcel)), "{bad:?}");
    }
    assert_eq!(phone.files("data"), before);
    assert!(phone.inbox().exists() && phone.store.exists());
}

#[test]
fn an_incomplete_save_is_not_sent() {
    let phone = Phone::new("parcel-incomplete");
    phone
        .write(&format!("{FARMS}/Sun_1/Sun_1"), "cut")
        .write(&format!("{FARMS}/Sun_1/SaveGameInfo"), &farm_info("info"));
    assert!(phone.fingerprint(FARM).is_some());
    assert!(matches!(phone.stage(FARM), Err(Refusal::IncompleteSave)));
    assert_eq!(entries(&phone.outbox()), Vec::<String>::new());
    fs::remove_file(phone.root.join(FARMS).join("Sun_1/Sun_1")).unwrap();
    assert!(matches!(phone.stage(FARM), Err(Refusal::IncompleteSave)));
}

#[test]
fn a_failure_at_any_step_of_an_install_leaves_one_whole_version() {
    for scenario in scenarios() {
        for at in 0.. {
            let (phone, sender, expected) = scenario.received("failure");
            let fail = || Err(io::Error::other("injected"));
            let (result, stopped) =
                scenario.run_install(&phone, expected.as_deref(), |step| step == at, &fail);
            let context = format!("{} at step {at}", scenario.name);
            let visible = phone.visible(scenario.folder);
            match result.unwrap() {
                Ok(_) => assert_eq!(visible, scenario.new, "{context}"),
                Err(refusal) => {
                    assert_eq!(visible, scenario.old, "{context}");
                    let undone = !matches!(refusal, Refusal::Failed(Failure::NotUndone { .. }));
                    assert!(undone, "{context}");
                    assert_eq!(phone.list(), [], "{context}");
                }
            }
            scenario.sync_again(&sender, &phone, &context);
            if !stopped {
                assert!(at > 10, "too few steps were injected");
                break;
            }
        }
    }
}

#[test]
fn an_install_on_a_disk_that_stops_working_never_loses_the_old_version() {
    for scenario in scenarios() {
        for at in 0.. {
            let (phone, sender, expected) = scenario.received("dead-disk");
            let fail = || Err(io::Error::other("injected"));
            let (result, stopped) =
                scenario.run_install(&phone, expected.as_deref(), |step| step >= at, &fail);
            let context = format!("{} from step {at}", scenario.name);
            let visible = phone.visible(scenario.folder);
            match result.unwrap() {
                Ok(_) => assert_eq!(visible, scenario.new, "{context}"),
                Err(refusal @ Refusal::Failed(Failure::NotUndone { has_backup, .. })) => {
                    assert_eq!(has_backup, !scenario.old.is_empty(), "{context}");
                    assert!(
                        !has_backup || phone.has_backup_of(&scenario.old),
                        "{context}"
                    );
                    let message = refusal.message_for_install();
                    assert!(!message.contains("Nada foi alterado"), "{context}");
                }
                Err(_) => assert_eq!(visible, scenario.old, "{context}"),
            }
            phone.vault(&never_fails).recover().unwrap();
            scenario.sync_again(&sender, &phone, &context);
            if !stopped {
                break;
            }
        }
    }
}

#[test]
fn an_install_killed_at_any_step_is_cleaned_up_after() {
    for scenario in scenarios() {
        for at in 0.. {
            let (phone, sender, expected) = scenario.received("killed");
            let kill = || resume_unwind(Box::new("killed"));
            let (_, stopped) =
                scenario.run_install(&phone, expected.as_deref(), |step| step == at, &kill);
            let context = format!("{} at step {at}", scenario.name);

            let visible = phone.visible(scenario.folder);
            assert!(
                visible == scenario.old
                    || scenario.old.is_empty()
                    || phone.has_backup_of(&scenario.old),
                "{context}: old version lost"
            );
            assert!(
                visible == scenario.old
                    || visible == scenario.new
                    || !is_settled(&phone.data, &phone.store, scenario.save_id),
                "{context}: pieces taken for a save"
            );

            phone.vault(&never_fails).recover().unwrap();
            let files = phone.files(scenario.folder);
            assert!(files == scenario.old || files == scenario.new, "{context}");
            assert!(
                is_settled(&phone.data, &phone.store, scenario.save_id),
                "{context}"
            );
            scenario.sync_again(&sender, &phone, &context);
            if !stopped {
                break;
            }
        }
    }
}

#[test]
fn a_save_in_pieces_is_not_settled_until_it_can_be_undone() {
    let [_, farm, ..] = Scenario::all();
    let (phone, id) = farm.phone("parcel-pieces", 0);
    kill_in_the_middle(&phone, &id, FARMS);
    assert!(!is_settled(&phone.data, &phone.store, FARM));
    assert!(is_settled(
        &phone.data,
        &phone.store,
        "stardew/Saves/Moon_2"
    ));
    let vault = phone.vault(&never_fails);
    vault.settle_save("stardew/Saves/Moon_2").unwrap();
    assert_eq!(phone.pending(), 1);

    let kept = phone.root.join(FARMS).join("Sun_1/.heimdall-0.old");
    let old = fs::read(&kept).unwrap();
    fs::write(&kept, "garbage").unwrap();
    for _ in 0..2 {
        let result = vault.settle_save(FARM);
        assert!(matches!(result, Err(Failure::Interrupted(Game::Stardew))));
    }
    fs::write(&kept, old).unwrap();
    vault.settle_save(FARM).unwrap();
    assert_eq!(phone.files(FARMS), farm.old);
    assert!(is_settled(&phone.data, &phone.store, FARM));
}

#[test]
fn the_fingerprint_covers_names_and_contents_but_not_dates() {
    let phone = Phone::new("parcel-fingerprint");
    let plr = format!("{PLAYERS}/ada.plr");
    let map = |name: &str| format!("{PLAYERS}/ada/{name}");
    phone.write(&plr, "main").write(&map("a.map"), "map");
    let original = phone.fingerprint(CHARACTER).unwrap();

    let file = File::options().write(true).open(phone.root.join(&plr));
    file.unwrap().set_modified(now()).unwrap();
    phone.write(&map("a.map.bak"), "game copy");
    assert_eq!(phone.fingerprint(CHARACTER).unwrap(), original);

    let mut seen = vec![original];
    let mut is_new = |phone: &Phone| {
        let fingerprint = phone.fingerprint(CHARACTER).unwrap();
        assert!(!seen.contains(&fingerprint));
        seen.push(fingerprint);
    };
    phone.write(&map("a.map"), "mop");
    is_new(&phone);
    fs::rename(phone.root.join(map("a.map")), phone.root.join(map("b.map"))).unwrap();
    is_new(&phone);
    // The same two contents, in each other's place.
    phone.write(&plr, "mop").write(&map("b.map"), "main");
    is_new(&phone);
    fs::remove_dir_all(phone.root.join(PLAYERS).join("ada")).unwrap();
    is_new(&phone);
}

/// Two versions of Heimdall must agree, so a change here needs a new format.
#[test]
fn the_fingerprint_is_fixed_and_ignores_the_order() {
    use super::super::records::StoredFile;
    use crate::saves::location::{Location, Part};

    let location = Location::parse(CHARACTER).unwrap();
    let mut files: Vec<_> = [Part::Main, Part::Map("a.map".into())]
        .into_iter()
        .map(|part| StoredFile {
            part,
            digest: super::super::disk::digest(&b"data"[..]).unwrap(),
        })
        .collect();
    let one = fingerprint::of(&location, &files).unwrap();
    files.reverse();
    assert_eq!(fingerprint::of(&location, &files).unwrap(), one);
    assert_eq!(
        one,
        "97afe15b3f562423dc17df895431a7cf8cfd75f99caf348134f08ab50863bcec"
    );
}

#[test]
fn the_catalog_tells_which_games_were_read_and_what_was_not() {
    let phone = Phone::new("parcel-catalog");
    phone
        .write(&format!("{WORLDS}/earth.wld"), &world("one"))
        .write(&format!("{PLAYERS}/ada.plr"), &character("ada"));
    symlink("/etc", phone.root.join(PLAYERS).join("ada")).unwrap();
    fs::remove_dir_all(phone.root.join(FARMS)).unwrap();
    let catalog = transfer::catalog(&phone.data);
    assert_eq!(catalog.complete, [Game::Terraria]);
    assert_eq!(catalog.versions.len(), 2);
    assert!(phone.fingerprint(WORLD).is_some());

    // A map that cannot be opened.
    fs::remove_file(phone.root.join(PLAYERS).join("ada")).unwrap();
    phone.write(&format!("{PLAYERS}/ada/a.map"), "map");
    assert!(phone.fingerprint(CHARACTER).is_some());
    let map = phone.root.join(PLAYERS).join("ada/a.map");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o000);
    fs::set_permissions(&map, mode).unwrap();
    assert_eq!(phone.fingerprint(CHARACTER), None);
    assert!(phone.fingerprint(WORLD).is_some());

    let nothing = transfer::catalog(&phone.root.join("nowhere"));
    assert_eq!(nothing, heimdall_types::Catalog::default());
}

#[test]
fn a_folder_that_cannot_be_read_is_not_taken_for_a_missing_one() {
    let phone = Phone::new("parcel-unread");
    fs::remove_dir_all(phone.root.join(WORLDS)).unwrap();
    fs::remove_dir_all(phone.root.join(FARMS)).unwrap();
    phone.write(WORLDS, "not a folder");
    let catalog = crate::transfer::catalog(&phone.data);
    assert_eq!(catalog.unread, [Game::Terraria]);
    assert_eq!(catalog.complete, []);
}

/// The contents of the scenarios are of formats that the readers do not know, except for
/// the ends that tell a whole file from a cut one.
#[test]
fn a_received_parcel_is_checked_without_touching_anything() {
    for scenario in scenarios() {
        let (phone, sender, expected) = scenario.received("check");
        let received = phone.files(BOXES);
        phone.check(scenario.save_id).unwrap();
        assert_eq!(phone.files(BOXES), received);

        let other = if scenario.save_id == WORLD {
            FARM
        } else {
            WORLD
        };
        assert!(matches!(phone.check(other), Err(Refusal::OtherSave)));

        // Another content of the same size, and then a file cut short.
        let main = phone.inbox().join(NAME).join("0");
        let content = fs::read(&main).unwrap();
        let mut touched = content.clone();
        touched[0] ^= 1;
        for damaged in [&touched[..], &content[1..], b""] {
            fs::write(&main, damaged).unwrap();
            let refusal = phone.check(scenario.save_id).unwrap_err();
            assert!(refusal.keeps_the_save(), "{refusal:?}");
        }
        fs::remove_file(&main).unwrap();
        assert!(phone.check(scenario.save_id).is_err());

        assert_eq!(phone.files(scenario.folder), scenario.old);
        assert_eq!(phone.fingerprint(scenario.save_id), expected);
        scenario.sync_again(&sender, &phone, scenario.name);
    }
}

/// Every hash in it is right: only reading it tells.
#[test]
fn a_parcel_that_matches_and_does_not_open_is_refused() {
    let sender = Phone::new("check-cut-sender");
    sender.write(&format!("{FARMS}/Sun_1/Sun_1"), "<SaveGame>");
    sender.write(&format!("{FARMS}/Sun_1/SaveGameInfo"), &farm_info("x"));
    let id = sender.create(FARM);
    let phone = Phone::new("check-cut");
    phone.carry(&sender.store.join(id));
    assert!(matches!(phone.check(FARM), Err(Refusal::DamagedParcel)));
}

#[test]
fn a_version_is_still_there_only_by_the_rules_of_a_new_copy() {
    for scenario in scenarios().into_iter().filter(|s| !s.old.is_empty()) {
        let phone = Phone::new(&format!("parcel-still-{}", scenario.name));
        scenario.put(&phone, &scenario.old);
        let known = phone.stage(scenario.save_id).unwrap().fingerprint;
        let vault = phone.vault(&never_fails);
        let is_still = || vault.is_still(scenario.save_id, &known);
        assert!(is_still().unwrap());

        let package = crate::saves::location::Location::parse(scenario.save_id)
            .unwrap()
            .game()
            .package();
        phone.process(20, package);
        assert!(matches!(
            is_still(),
            Err(Refusal::Failed(Failure::GameOpen(_)))
        ));
        fs::remove_dir_all(phone.root.join("proc/20")).unwrap();
        assert!(is_still().unwrap());

        scenario.put(&phone, &scenario.new);
        assert!(!is_still().unwrap(), "{}", scenario.name);
    }
}
