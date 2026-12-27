//! TheoTown, with invented regions.

use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;

use flate2::Compression;
use flate2::write::GzEncoder;
use heimdall_types::{City, Details, GameSaves, Save};

use super::super::parcel::Refusal;
use super::*;
use crate::saves::region::{self, factory};
use crate::transfer;

const REGIONS: &str = "data/info.flowersoft.theotown.theotown/files/regions";
const DEFAULT: &str = "theotown/regions/default";

fn map(id: &str) -> String {
    // What it says of the cities proves nothing.
    format!(
        r#"{{"name":"Theonia","id":"{id}","time":5,"new key":[1],"cities":{{
            "7_4.city":{{"locked":false,"created":true,"sign":"AAAA"}}}}}}"#
    )
}

fn header(id: &str, name: &str, inhabitants: u64, counter: u64, playtime: u64) -> String {
    format!(
        r#"{{"name":"{name}","author":"me","new key":{{"a":[null]}},"habitants":{inhabitants},"#
    ) + &format!(
        r#""id":"{id}","save counter":{counter},"info":{{"winter":false,"playtime":{playtime}}}}}"#
    )
}

/// The length, the header and the gzip.
fn with_header(header: &str) -> Vec<u8> {
    let length = u16::try_from(header.len()).unwrap().to_be_bytes();
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    gzip.write_all(&b"buildings ".repeat(20)).unwrap();
    [&length, header.as_bytes(), &gzip.finish().unwrap()].concat()
}

fn city(id: &str, name: &str, inhabitants: u64, counter: u64, playtime: u64) -> Vec<u8> {
    with_header(&header(id, name, inhabitants, counter, playtime))
}

impl Phone {
    /// As in a new install.
    fn new_install(&self, region: &str, id: &str) -> &Self {
        self.write(&format!("{REGIONS}/{region}/region.json"), map(id));
        for (file, city_id, counter) in factory::cities(region).unwrap() {
            let city = city(city_id, "wild", 0, *counter, 0);
            self.write(&format!("{REGIONS}/{region}/{file}"), city);
        }
        self
    }

    /// Two cities in the folder of one that has many, to go faster.
    fn small(&self, id: &str, counter: u64) -> &Self {
        self.write(&format!("{REGIONS}/default/region.json"), map(id));
        for file in ["1_1.city", "2_1.city"] {
            let city = city(&format!("{id}{file}"), id, 100 * counter, counter, 9);
            self.write(&format!("{REGIONS}/default/{file}"), city);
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
fn a_region_from_the_factory_is_not_listed_until_somebody_plays() {
    const PLAYED: &str = "7_4.city";
    let phone = Phone::new("region-factory");
    for region in ["default", "flatearth", "tributaries"] {
        phone.new_install(region, region);
        let (file, ..) = factory::cities(region).unwrap()[0];
        let path = format!("{REGIONS}/{region}/{file}.backup");
        phone.write(&path, "it comes with some");
    }
    let shown = || phone.theotown().saves;
    let game = phone.theotown();
    assert_eq!((game.saves.len(), game.untouched.len()), (0, 3));
    let catalog = transfer::catalog(&phone.data);
    assert!(catalog.versions.is_empty() && catalog.complete.contains(&Game::Theotown));
    assert!(catalog.untouched.iter().all(|v| v.fingerprint.is_some()));

    let path = |file: &str| format!("{REGIONS}/default/{file}");
    let all = factory::cities("default").unwrap();
    let (_, id, counter) = all.iter().find(|(file, ..)| *file == PLAYED).unwrap();
    // Where the counter was read too late.
    phone.write(&path(PLAYED), city(id, "a", 0, counter - 3, 0));
    assert_eq!(shown(), []);
    // Nobody saved, or the one who did started over, but somebody played.
    phone.write(&path(PLAYED), city(id, "a", 0, counter - 3, 60));
    assert_eq!(shown().len(), 1);

    phone.write(&path(PLAYED), city(id, "Porto", 68, counter + 2, 180));
    let save = shown().remove(0);
    assert_eq!((shown().len(), save.id.as_str()), (1, DEFAULT));
    assert_eq!((save.name.as_str(), save.warning), ("Theonia", None));
    let only = City {
        id: (*id).into(),
        name: "Porto".into(),
        inhabitants: 68,
        times_saved: counter + 2,
        played: 180,
    };
    assert_eq!(
        save.details,
        Some(Details::Region {
            region: "default".into(),
            cities: [(PLAYED.to_owned(), only)].into(),
        })
    );

    // Whatever is not exactly as in the list is of somebody, or nobody knows.
    let (file, id, counter) = all[0];
    let played = |cities: usize| {
        let save = shown().remove(0);
        match save.details {
            Some(Details::Region { cities: own, .. }) => assert_eq!(own.len(), cities),
            None => assert_eq!((save.warning, cities), (Some(Warning::UnknownFormat), 0)),
            other => panic!("{other:?}"),
        }
    };
    phone.new_install("default", "a");
    assert_eq!(shown(), []);
    for (city, count) in [
        (city(id, "a", 0, counter + 1, 0), 1),
        (city(id, "a", 0, counter - 1, 0), 1),
        (city("other", "a", 0, counter, 0), 1),
        (with_header("no JSON"), 0),
    ] {
        phone.write(&path(file), city);
        played(count);
    }
    phone.new_install("default", "a");
    fs::remove_file(phone.root.join(path(all[1].0))).unwrap();
    played(0);
    phone.new_install("default", "a");
    phone.write(&path("99_99.city"), city("new", "a", 0, 1, 0));
    played(1);
    fs::remove_file(phone.root.join(path("99_99.city"))).unwrap();
    assert_eq!(shown(), []);
    fs::rename(
        phone.root.join(format!("{REGIONS}/default")),
        phone.root.join(format!("{REGIONS}/mine")),
    )
    .unwrap();
    played(all.len());
}

#[test]
fn what_is_not_of_the_region_neither_counts_nor_gets_in_the_way() {
    let phone = Phone::new("region-strangers");
    phone.small("aaaa", 3);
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
fn a_reader_that_fails_only_costs_the_details_and_a_cut_file_is_told() {
    let phone = Phone::new("region-unknown");
    let outbox = phone.root.join("app/outbox");
    let path = |file: &str| format!("{REGIONS}/default/{file}");
    let good = header("a", "a", 1, 1, 1);
    let whole = with_header(&good);
    let longer = [b"\xff\xff", good.as_bytes(), b"\x1f\x8b"].concat();
    let cases = [
        (
            "region.json",
            br#"{"name":"x""#.to_vec(),
            Warning::Incomplete,
        ),
        ("region.json", b"[]".to_vec(), Warning::UnknownFormat),
        ("1_1.city", vec![], Warning::Incomplete),
        ("1_1.city", vec![1], Warning::Incomplete),
        ("1_1.city", b"\0\0\x1f\x8b".to_vec(), Warning::Incomplete),
        ("1_1.city", whole[..60].to_vec(), Warning::Incomplete),
        (
            "1_1.city",
            whole[..2 + good.len()].to_vec(),
            Warning::Incomplete,
        ),
        ("1_1.city", longer, Warning::Incomplete),
        ("1_1.city", with_header(&good[..60]), Warning::UnknownFormat),
        (
            "1_1.city",
            with_header(&good.replace("save counter", "x")),
            Warning::UnknownFormat,
        ),
        (
            "1_1.city",
            with_header(&good.replace("\"playtime\":1", "\"playtime\":-1")),
            Warning::UnknownFormat,
        ),
    ];
    for (number, (file, data, warning)) in cases.into_iter().enumerate() {
        phone.small("aaaa", 3);
        phone.write(&path(file), &data);
        let save = phone.default_region();
        let context = format!("case {number}, {file}");
        assert_eq!(
            (save.warning, save.details),
            (Some(warning), None),
            "{context}"
        );
        assert_eq!(phone.theotown().saves.len(), 1, "{context}");
        // It is still a copy of whatever is there, but a cut one never leaves the phone.
        assert!(phone.default_print().is_some(), "{context}");
        let vault = Vault {
            store: &outbox,
            ..phone.vault(&never_fails)
        };
        match vault.stage(DEFAULT) {
            Ok(_) => assert_eq!(warning, Warning::UnknownFormat, "{context}"),
            Err(refusal) => {
                assert!(
                    matches!(refusal, Refusal::IncompleteSave),
                    "{context}: {refusal:?}"
                );
                assert_eq!(warning, Warning::Incomplete, "{context}");
            }
        }
    }
    phone.small("aaaa", 3);
    let half = good.replace("\"playtime\":1", "\"playtime\":1.5");
    phone.write(&path("1_1.city"), with_header(&half));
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
            phone.small("aaaa", 7);
            // One only in the new version and one in both. Below, one only in the old.
            for file in ["1_1", "2_1"] {
                phone.write(&format!("{REGIONS}/default/{file}.city.backup"), "of aaaa");
            }
            let new = phone.files(REGIONS);
            let id = phone.create(DEFAULT);
            fs::remove_file(
                phone
                    .root
                    .join(format!("{REGIONS}/default/1_1.city.backup")),
            )
            .unwrap();
            phone.write(
                &format!("{REGIONS}/default/0_1.city"),
                city("0", "b", 1, 1, 1),
            );
            phone.write(&format!("{REGIONS}/default/0_1.city.backup"), "of bbbb");
            phone.small("bbbb", 2);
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
    sender.small("aaaa", 7);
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
    phone.new_install("default", "bbbb");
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
    assert_eq!(phone.theotown().saves, []);
    let print = phone.default_print();
    let print = print.as_deref();
    // Whoever thinks that there is nothing here is told no.
    install("", "", None).unwrap_err();
    let refusal = install("2_1.city\"}", "2_1.city.backup\"}", print).unwrap_err();
    assert!(matches!(refusal, Refusal::DamagedParcel), "{refusal:?}");
    // Nor in the list where a backup of this phone has them.
    let sent = outbox.join(&parcel.id).join("3");
    fs::write(&sent, "older").unwrap();
    let kept = r#"}],"fallbacks":[{"part":{"inside":"1_1.city.backup"},"size":5,"sha256":"da925a30e31f7fdaa7044e3e5ba4ae17670de82d677b0e7adf5700428a137a36"}]}"#;
    let refusal = install("}]}", kept, print).unwrap_err();
    assert!(matches!(refusal, Refusal::DamagedParcel), "{refusal:?}");
    fs::remove_file(sent).unwrap();
    assert_eq!(phone.files(REGIONS), before);

    let replaced = install("", "", print).unwrap().replaced.unwrap();
    let now = phone.files(REGIONS);
    assert_eq!(phone.default_print(), Some(parcel.fingerprint.clone()));
    assert!(!now.keys().any(|path| path.ends_with(".backup")), "{now:?}");
    phone.restore(&replaced).unwrap();
    assert_eq!(phone.files(REGIONS), before);
}

#[test]
fn undoing_brings_back_the_copies_that_the_game_kept() {
    let phone = Phone::new("region-undo");
    let copy = format!("{REGIONS}/default/1_1.city.backup");
    phone.small("aaaa", 7);
    let id = phone.create(DEFAULT);
    let new = phone.files(REGIONS);
    phone.small("bbbb", 2).write(&copy, "older");
    let print = phone.default_print();
    let old = phone.files(REGIONS);
    let replaced = phone.restore(&id).unwrap().replaced.unwrap();
    assert_eq!(phone.files(REGIONS), new);
    // It gets another id for being the newest again.
    let id = phone.restore(&replaced).unwrap().replaced.unwrap();
    assert_eq!(phone.files(REGIONS), old);
    // It is of no version.
    phone.write(&copy, "another");
    assert_eq!(phone.default_print(), print);
    // But a backup with other copies is another backup.
    let count = phone.list().len();
    let replaced = phone.restore(&id).unwrap().replaced.unwrap();
    assert_eq!(phone.list().len(), count + 1);
    // One that is changed in the store is noticed.
    let stored = phone.store.join(&replaced).join("3");
    assert_eq!(fs::read_to_string(&stored).unwrap(), "another");
    fs::write(stored, "ANOTHER").unwrap();
    phone.restore(&replaced).unwrap_err();
    assert_eq!(phone.files(REGIONS), new);
}

#[test]
fn a_city_with_only_an_older_copy_left_never_leaves_the_phone() {
    let phone = Phone::new("region-lone");
    phone.small("aaaa", 3);
    let city = phone.root.join(format!("{REGIONS}/default/1_1.city"));
    fs::rename(&city, city.with_extension("city.backup")).unwrap();
    assert_eq!(phone.default_region().warning, Some(Warning::Incomplete));
    let outbox = phone.root.join("app/outbox");
    let vault = Vault {
        store: &outbox,
        ..phone.vault(&never_fails)
    };
    let refusal = vault.stage(DEFAULT).unwrap_err();
    assert!(matches!(refusal, Refusal::IncompleteSave), "{refusal:?}");
    let print = phone.default_print().unwrap();
    vault.is_still(DEFAULT, &print).unwrap_err();
    // What replaces it can be undone.
    let old = phone.files(REGIONS);
    let id = phone.create(DEFAULT);
    phone.small("bbbb", 5);
    phone.restore(&id).unwrap();
    assert_eq!(phone.files(REGIONS), old);
}

#[test]
fn a_city_cut_after_its_header_never_leaves_the_phone() {
    let phone = Phone::new("region-cut");
    let outbox = phone.root.join("app/outbox");
    let whole = city("a", "a", 1, 1, 1);
    let start = 2 + header("a", "a", 1, 1, 1).len();
    let mut zeroed = whole.clone();
    zeroed[start..].fill(0);
    let mut damaged = whole.clone();
    // The checksum is before the size, which is the last thing there.
    let end = damaged.len();
    damaged[end - 8] ^= 1;
    let mut cases: Vec<_> = (start..end).map(|end| whole[..end].to_vec()).collect();
    cases.extend([zeroed, damaged]);
    let vault = Vault {
        store: &outbox,
        ..phone.vault(&never_fails)
    };
    phone.small("aaaa", 3);
    vault.stage(DEFAULT).unwrap();
    for (number, data) in cases.into_iter().enumerate() {
        phone.write(&format!("{REGIONS}/default/2_1.city"), data);
        let refusal = vault.stage(DEFAULT).unwrap_err();
        assert!(matches!(refusal, Refusal::IncompleteSave), "case {number}");
        // The backup of this phone is of whatever is there.
        if number == 0 {
            phone.create(DEFAULT);
        }
    }
}

/// Far more than it says, in a few bytes.
#[test]
fn a_city_is_not_unpacked_beyond_the_limit() {
    let city = city("a", "a", 1, 1, 1);
    let mut room = 500;
    region::check_city(&city[..], &mut room).unwrap();
    assert_eq!(room, 300);
    region::check_city(&city[..], &mut room).unwrap();
    assert_eq!(room, 100);
    let error = region::check_city(&city[..], &mut room).unwrap_err();
    assert_eq!(error, Warning::UnknownFormat);
}

/// A journal has room for two of the largest manifests, and no more.
#[test]
fn a_manifest_that_no_journal_could_hold_is_no_backup() {
    let phone = Phone::new("region-forged");
    phone.small("aaaa", 3);
    let id = phone.create(DEFAULT);
    assert_eq!(phone.ids(), std::slice::from_ref(&id));
    let start = r#"{"version""#;
    phone.forge(&id, start, &(" ".repeat(12 * 1024 * 1024) + start));
    assert_eq!(phone.ids(), [""; 0]);
    phone.restore(&id).unwrap_err();
}
