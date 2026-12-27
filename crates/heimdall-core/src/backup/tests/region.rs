//! TheoTown, with invented regions.

use std::os::unix::ffi::OsStrExt as _;

use heimdall_types::{City, Details, GameSaves, Save};

use super::super::parcel::Refusal;
use super::*;
use crate::transfer;

const REGIONS: &str = "data/info.flowersoft.theotown.theotown/files/regions";
const DEFAULT: &str = "theotown/regions/default";

fn map(id: &str, created: &[&str]) -> String {
    let city = |file: &str| {
        let is_created = created.contains(&file);
        format!(r#""{file}":{{"locked":false,"created":{is_created},"sign":"AAAA"}}"#)
    };
    let cities = ["1_1.city", "2_1.city"].map(city).join(",");
    format!(r#"{{"name":"Theonia","id":"{id}","time":5,"new key":[1],"cities":{{{cities}}}}}"#)
}

/// The end is no JSON, as the binary part of a real one.
fn city(name: &str, inhabitants: u64, counter: u64, playtime: u64) -> String {
    format!(
        r#"{{"name":"{name}","author":"me","new key":{{"a":[null]}},"habitants":{inhabitants},"#
    ) + &format!(
        r#""save counter":{counter},"info":{{"winter":false,"playtime":{playtime}}},"data":"#
    ) + "\u{1}\u{2}{{"
}

impl Phone {
    fn region(&self, id: &str, created: &[&str], counter: u64) -> &Self {
        self.write(&format!("{REGIONS}/default/region.json"), &map(id, created));
        for file in ["1_1.city", "2_1.city"] {
            let text = if created.contains(&file) {
                city(&format!("{id} {file}"), 100 * counter, counter, 9)
            } else {
                city("wild", 0, 0, 0)
            };
            self.write(&format!("{REGIONS}/default/{file}"), &text);
        }
        self
    }

    fn theotown(&self) -> GameSaves {
        let games = saves::read(&self.data).games;
        games
            .into_iter()
            .find(|g| g.game == Game::Theotown)
            .unwrap()
    }

    fn default_region(&self) -> Save {
        let game = self.theotown();
        let mut saves = game.saves.into_iter().chain(game.untouched);
        saves.find(|save| save.id == DEFAULT).unwrap()
    }

    fn default_print(&self) -> Option<String> {
        let catalog = transfer::catalog(&self.data);
        let mut all = catalog.versions.into_iter().chain(catalog.untouched);
        all.find(|v| v.save.id == DEFAULT)?.fingerprint
    }
}

#[test]
fn only_regions_with_a_city_of_the_person_are_listed() {
    let phone = Phone::new("region-list");
    phone.region("aaaa", &[], 0);
    let game = phone.theotown();
    assert_eq!((game.saves.len(), game.untouched.len()), (0, 1));
    let catalog = transfer::catalog(&phone.data);
    assert!(catalog.versions.is_empty() && catalog.complete.contains(&Game::Theotown));
    assert!(catalog.untouched[0].fingerprint.is_some());

    phone.region("aaaa", &["2_1.city"], 20);
    let save = phone.default_region();
    assert_eq!(phone.theotown().saves, std::slice::from_ref(&save));
    assert_eq!((save.name.as_str(), save.warning), ("Theonia", None));
    let only = City {
        name: "aaaa 2_1.city".into(),
        inhabitants: 2000,
        times_saved: 20,
        played: 9,
    };
    assert_eq!(
        save.details,
        Some(Details::Region {
            region: "aaaa".into(),
            cities: [("2_1.city".to_owned(), only)].into(),
        })
    );

    // The map says that nothing was created, but the game made a copy of what it replaced.
    phone.region("aaaa", &[], 0);
    phone.write(&format!("{REGIONS}/default/1_1.city.backup"), "older");
    assert_eq!(phone.theotown().saves.len(), 1);
}

#[test]
fn what_is_not_of_the_region_neither_counts_nor_gets_in_the_way() {
    let phone = Phone::new("region-strangers");
    phone.region("aaaa", &["1_1.city"], 3);
    let before = (phone.default_region(), phone.default_print());
    let region = format!("{REGIONS}/default");
    phone
        .write(&format!("{region}/.nomedia"), "")
        .write(&format!("{region}/1_1.city.backup"), "older")
        .write(&format!("{region}/notes.txt"), "x")
        .write(&format!("{region}/1/2/3/4/5/6/7/8/9/x.city"), "x");
    let folder = phone.root.join(&region);
    let odd = std::ffi::OsStr::from_bytes(b"odd\xff");
    fs::create_dir_all(folder.join(odd).join("x")).unwrap();
    fs::write(folder.join("1").join(odd), "x").unwrap();
    std::os::unix::fs::symlink("/etc", folder.join("link")).unwrap();
    assert_eq!((phone.default_region(), phone.default_print()), before);
    phone.create(DEFAULT);
}

#[test]
fn a_reader_that_fails_only_costs_the_details() {
    let phone = Phone::new("region-unknown");
    let path = |file: &str| format!("{REGIONS}/default/{file}");
    let good = city("a", 1, 1, 1);
    let cases = [
        (
            "region.json",
            r#"{"name":"x""#.to_owned(),
            Warning::Incomplete,
        ),
        ("region.json", "[]".into(), Warning::UnknownFormat),
        (
            "region.json",
            r#"{"id":"a","cities":{"1_1.city":{}}}"#.into(),
            Warning::UnknownFormat,
        ),
        (
            "region.json",
            map("a", &["1_1.city"]).replace("1_1", "7_7"),
            Warning::UnknownFormat,
        ),
        ("1_1.city", good[..60].into(), Warning::Incomplete),
        ("1_1.city", String::new(), Warning::Incomplete),
        ("1_1.city", "BINARY".into(), Warning::UnknownFormat),
        (
            "1_1.city",
            good.replace("save counter", "x"),
            Warning::UnknownFormat,
        ),
        (
            "1_1.city",
            good.replace("\"playtime\":1", "\"playtime\":-1"),
            Warning::UnknownFormat,
        ),
        // Never looks for it in the whole file.
        (
            "1_1.city",
            good.replace(
                "\"author\"",
                &format!("\"long\":\"{}\",\"a\"", "x".repeat(300_000)),
            ),
            Warning::UnknownFormat,
        ),
    ];
    for (file, text, warning) in cases {
        phone.region("aaaa", &["1_1.city"], 3);
        phone.write(&path(file), &text);
        let save = phone.default_region();
        let start: String = text.chars().take(80).collect();
        assert_eq!(
            (save.warning, save.details),
            (Some(warning), None),
            "{file}: {start}"
        );
        assert_eq!(phone.theotown().saves.len(), 1, "{file}: {start}");
        // It is still a copy of whatever is there.
        assert!(phone.default_print().is_some(), "{file}: {start}");
    }
    phone.write(
        &path("1_1.city"),
        &good.replace("\"playtime\":1", "\"playtime\":1.5"),
    );
    phone.write(&path("region.json"), &map("a", &["1_1.city"]));
    assert_eq!(phone.default_region().warning, None);
}

/// The copy that the game kept of the version before would be opened as if it were of the
/// one that came in.
#[test]
fn no_older_copy_of_the_replaced_region_stays_wherever_it_stops() {
    let kill = || -> io::Result<()> { resume_unwind(Box::new("killed")) };
    let fail = || Err(io::Error::other("injected"));
    for stop in [&kill as &dyn Fn() -> io::Result<()>, &fail] {
        let mut ended = [0, 0];
        for at in 0.. {
            let phone = Phone::new("region-fallback");
            phone.region("aaaa", &["1_1.city"], 7);
            let new = phone.files(REGIONS);
            let id = phone.create(DEFAULT);
            phone.region("bbbb", &["2_1.city"], 2);
            phone.write(
                &format!("{REGIONS}/default/2_1.city.backup"),
                "older of bbbb",
            );
            let old = phone.files(REGIONS);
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
            phone.vault(&never_fails).recover().unwrap();
            let now = phone.files(REGIONS);
            assert!(now == old || now == new, "at step {at}: {now:?}");
            ended[usize::from(now == new)] += 1;
            if !stopped.get() {
                break;
            }
        }
        assert!(ended.iter().all(|count| *count > 0), "{ended:?}");
    }
}

#[test]
fn a_region_over_one_that_nobody_touched_leaves_a_backup_of_it() {
    let sender = Phone::new("region-sender");
    sender.region("aaaa", &["1_1.city"], 7);
    sender.write(
        &format!("{REGIONS}/default/1_1.city.backup"),
        "older of aaaa",
    );
    let outbox = sender.root.join("app/outbox");
    let vault = Vault {
        store: &outbox,
        ..sender.vault(&never_fails)
    };
    let parcel = vault.stage(DEFAULT).unwrap();
    let phone = Phone::new("region-untouched");
    phone.region("bbbb", &[], 0);
    let before = phone.files(REGIONS);
    let inbox = phone.root.join("app/inbox");
    let install = |from: &str, to: &str, expected: Option<&str>| {
        let folder = inbox.join("p");
        fs::create_dir_all(&folder).unwrap();
        for entry in fs::read_dir(outbox.join(&parcel.id)).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), folder.join(entry.file_name())).unwrap();
        }
        let manifest = fs::read_to_string(folder.join("manifest.json")).unwrap();
        assert!(!manifest.contains("backup") && manifest.contains(from));
        fs::write(folder.join("manifest.json"), manifest.replacen(from, to, 1)).unwrap();
        phone
            .vault(&never_fails)
            .install(&inbox, DEFAULT, "p", expected)
    };
    let print = phone.default_print();
    let print = print.as_deref();
    // Whoever thinks that there is nothing here is told no.
    install("", "", None).unwrap_err();
    let refusal = install("2_1.city\"}", "2_1.city.backup\"}", print).unwrap_err();
    assert!(matches!(refusal, Refusal::DamagedParcel), "{refusal:?}");
    assert_eq!(phone.files(REGIONS), before);

    let replaced = install("", "", print).unwrap().replaced.unwrap();
    let now = phone.files(REGIONS);
    assert_eq!(phone.default_print(), Some(parcel.fingerprint.clone()));
    assert!(!now.keys().any(|path| path.ends_with(".backup")), "{now:?}");
    phone.restore(&replaced).unwrap();
    assert_eq!(phone.files(REGIONS), before);
}

#[test]
fn an_empty_city_is_never_sent() {
    let phone = Phone::new("region-empty-city");
    phone.region("aaaa", &["1_1.city"], 7);
    phone.write(&format!("{REGIONS}/default/2_1.city"), "");
    let outbox = phone.root.join("app/outbox");
    let vault = Vault {
        store: &outbox,
        ..phone.vault(&never_fails)
    };
    let refusal = vault.stage(DEFAULT).unwrap_err();
    assert!(matches!(refusal, Refusal::IncompleteSave), "{refusal:?}");
}
