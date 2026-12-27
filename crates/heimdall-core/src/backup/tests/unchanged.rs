//! What the code of 3.0.0 wrote for the first two games, which has to stay the same byte
//! by byte: other phones, backups and Drive already have it.
//!
//! The fixture was made by the commit 1d77d50. Never make it again to please a change.

use std::cell::RefCell;
use std::fmt::Write as _;

use super::*;
use crate::transfer;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/unchanged/3.0.0-backups.txt"
);
const IDS: [&str; 3] = [FARM, CHARACTER, WORLD];

fn write_saves(phone: &Phone, version: &str) {
    phone
        .write(
            &format!("{FARMS}/Sun_1/Sun_1"),
            &format!("{version}</SaveGame>"),
        )
        .write(&format!("{FARMS}/Sun_1/Sun_1_old"), "main of yesterday")
        .write(
            &format!("{FARMS}/Sun_1/SaveGameInfo"),
            &format!("<Farmer><name>Ana</name><farmName>Sun {version}</farmName><seasonForSaveGame>1</seasonForSaveGame><dayOfMonthForSaveGame>7</dayOfMonthForSaveGame><yearForSaveGame>2</yearForSaveGame><money>500</money><millisecondsPlayed>9000</millisecondsPlayed><gameVersion>1.6.15</gameVersion></Farmer>"),
        )
        .write(
            &format!("{PLAYERS}/ada.plr"),
            &format!("{version:-<32}"),
        )
        .write(&format!("{PLAYERS}/ada.plr.bak"), "copy")
        .write(&format!("{PLAYERS}/ada/guid.map"), &format!("map {version}"))
        .write(&format!("{PLAYERS}/ada/{version}.map"), "only here")
        .write(&format!("{PLAYERS}/ada/guid.map.bak"), "copy")
        .write(&format!("{WORLDS}/earth.wld"), &format!("{version:-<16}"));
}

/// Everything written about both games on the way of a backup, a parcel and a restore.
fn written() -> String {
    let phone = Phone::new("unchanged");
    let mut text = String::new();
    write_saves(&phone, "one");
    let catalog = transfer::catalog(&phone.data);
    for version in &catalog.versions {
        writeln!(text, "version {}", serde_json::to_string(version).unwrap()).unwrap();
    }
    for id in IDS {
        let backup = phone.create(id);
        let path = phone.store.join(&backup).join("manifest.json");
        let manifest = fs::read_to_string(path).unwrap();
        writeln!(text, "backup {backup} {manifest}").unwrap();
        let outbox = phone.root.join("app/outbox");
        let vault = Vault {
            store: &outbox,
            ..phone.vault(&never_fails)
        };
        let parcel = vault.stage(id).unwrap();
        let manifest = fs::read_to_string(outbox.join(&parcel.id).join("manifest.json")).unwrap();
        writeln!(text, "parcel {} {manifest}", parcel.fingerprint).unwrap();
        writeln!(text, "size {}", parcel.size).unwrap();
    }
    write_saves(&phone, "two");
    for backup in phone.list().into_iter().rev().take(IDS.len()) {
        let journals = RefCell::new(BTreeMap::new());
        let look = |_| {
            for name in [".pending-stardew", ".pending-terraria"] {
                if let Ok(journal) = fs::read_to_string(phone.store.join(name)) {
                    journals.borrow_mut().insert(name, journal);
                }
            }
            Ok(())
        };
        phone.vault(&look).restore(&backup.id).unwrap();
        for (name, journal) in journals.into_inner() {
            writeln!(text, "journal {name} {journal}").unwrap();
        }
    }
    text
}

#[test]
fn what_3_0_0_wrote_is_still_written() {
    assert_eq!(written(), fs::read_to_string(FIXTURE).unwrap());
}

#[test]
fn a_backup_made_by_3_0_0_is_restored() {
    let phone = Phone::new("unchanged-restore");
    write_saves(&phone, "one");
    let wanted = [FARMS, PLAYERS, WORLDS].map(|folder| phone.files(folder));
    let ids = IDS.map(|id| phone.create(id));
    let fixture = fs::read_to_string(FIXTURE).unwrap();
    let manifests: Vec<_> = fixture
        .lines()
        .filter_map(|line| line.strip_prefix("backup ")?.split_once(' '))
        .collect();
    assert_eq!(manifests.len(), IDS.len());
    for (id, manifest) in manifests {
        assert!(ids.iter().any(|made| made == id));
        fs::write(phone.store.join(id).join("manifest.json"), manifest).unwrap();
    }
    fs::remove_dir_all(phone.root.join(FARMS).join("Sun_1")).unwrap();
    for (path, content) in [("ada.plr", "changed"), ("ada/guid.map", "changed")] {
        phone.write(&format!("{PLAYERS}/{path}"), content);
    }
    phone.write(&format!("{WORLDS}/earth.wld"), "changed");
    for id in &ids {
        // Each restore gives a new id only to what it replaced.
        phone.restore(id).unwrap();
    }
    let mut now = [FARMS, PLAYERS, WORLDS].map(|folder| phone.files(folder));
    // The copy of the game itself is not part of a save.
    now[0].insert("Sun_1/Sun_1_old".into(), "main of yesterday".into());
    assert_eq!(now, wanted);
}
