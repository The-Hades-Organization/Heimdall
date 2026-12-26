//! The store is in a folder that the person and other apps can change.

use super::*;

fn world(phone: &Phone, content: &str) -> String {
    phone.write(&format!("{WORLDS}/earth.wld"), content);
    phone.create(WORLD)
}

#[test]
fn the_first_backup_creates_every_folder_down_to_the_store() {
    let mut phone = Phone::new("store-parents");
    phone.store = phone.root.join("Documents/Heimdall/backups");
    assert_eq!(phone.list(), []);
    let id = world(&phone, "world");
    assert_eq!(phone.ids(), [id]);
}

#[test]
fn a_new_installation_goes_on_from_the_backups_it_finds() {
    let phone = Phone::new("store-reinstall");
    let made: Vec<_> = (0..KEPT_PER_SAVE).map(|_| world(&phone, "old")).collect();
    let strangers = [
        ("app/backups/notes.txt", "notes"),
        ("app/backups/photos/1.jpg", "photo"),
        ("app/backups/2024", "numbers"),
        ("app/backups/.incoming/0", "hidden"),
    ];
    for (path, data) in strangers {
        phone.write(path, data);
    }
    let new = world(&phone, "new");
    let ids = phone.ids();
    assert_eq!(ids.len(), KEPT_PER_SAVE);
    assert_eq!(ids[0], new);
    assert!(!ids.contains(&made[0]));
    for (path, data) in strangers {
        assert_eq!(fs::read_to_string(phone.root.join(path)).unwrap(), data);
    }
}

#[test]
fn a_file_put_inside_a_backup_outlives_it() {
    let phone = Phone::new("store-file-inside");
    let first = world(&phone, "first");
    phone.write(&format!("app/backups/{first}/notes.txt"), "notes");
    for _ in 0..KEPT_PER_SAVE {
        world(&phone, "other");
    }
    assert!(!phone.ids().contains(&first));
    let left = phone.files(&format!("app/backups/{first}"));
    assert_eq!(left, files(&[("notes.txt", "notes")]));
}

#[test]
fn names_that_are_only_numbers_do_not_date_the_backups() {
    let phone = Phone::new("store-numbers");
    fs::create_dir_all(phone.store.join("20261225120000")).unwrap();
    fs::write(phone.store.join(NOW.to_string()), "taken").unwrap();
    let id = world(&phone, "world");
    assert_eq!(id, (NOW + 1).to_string());
}

#[test]
fn a_backup_from_the_end_of_time_does_not_block_the_next_ones() {
    let phone = Phone::new("store-last-id");
    let forged = world(&phone, "forged");
    let last = (1_u64 << 53) - 1;
    fs::rename(
        phone.store.join(forged),
        phone.store.join((last - 1).to_string()),
    )
    .unwrap();
    for content in ["a", "b", "c"] {
        world(&phone, content);
    }
    assert_eq!(phone.ids().len(), 4);
}

#[test]
fn an_absurd_backup_does_not_spoil_the_list() {
    let phone = Phone::new("store-absurd");
    let good = world(&phone, "good");
    let field = "\"name\":\"earth\"";
    let long = format!("\"name\":\"{}\"", "a".repeat(100_000));
    let id = world(&phone, "long name");
    phone.forge(&id, field, &long);
    let id = world(&phone, "date");
    phone.forge(&id, "\"savedAt\":1", "\"savedAt\":10000000");
    let id = world(&phone, "huge");
    let huge = 1_u64 << 40;
    phone.forge(
        &id,
        "\"size\":4,\"sha256\"",
        &format!("\"size\":{huge},\"sha256\""),
    );
    let file = File::options()
        .write(true)
        .open(phone.store.join(&id).join("0"));
    file.unwrap().set_len(huge).unwrap();
    let id = world(&phone, "manifest");
    let manifest = phone.store.join(&id).join("manifest.json");
    let file = File::options().write(true).open(manifest);
    file.unwrap().set_len(huge).unwrap();
    assert_eq!(phone.ids(), [good]);
}

#[test]
fn numbers_the_screen_cannot_read_only_cost_the_details() {
    let phone = Phone::new("store-details");
    let id = world(&phone, "world");
    let details = r#""details":{"kind":"character","difficulty":null,"playedMs":18000000000000000000},"warning":null"#;
    let path = phone.store.join(&id).join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let forged: serde_json::Value = serde_json::from_str(&format!("{{{details}}}")).unwrap();
    manifest["save"]["details"] = forged["details"].clone();
    manifest["save"]["warning"] = forged["warning"].clone();
    fs::write(path, manifest.to_string()).unwrap();
    let backup = phone.list().remove(0);
    assert_eq!(backup.save.details, None);
    assert!(backup.save.warning.is_some());
}

#[test]
fn a_forged_journal_never_deletes_a_save() {
    let phone = Phone::new("store-forged-journal");
    phone
        .write(&format!("{FARMS}/Sun_1/Sun_1"), "main")
        .write(&format!("{FARMS}/Sun_1/SaveGameInfo"), "summary");
    let id = phone.create(FARM);
    // Whoever reads the backups knows what the save in place looks like.
    let manifest = fs::read(phone.store.join(id).join("manifest.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    let files = manifest["files"].as_array().unwrap();
    let digest = |part: &str| files.iter().find(|file| file["part"] == part).unwrap();
    let journal = serde_json::json!({
        "version": 1, "saveId": FARM, "makesFolder": false,
        "changes": [
            {"part": "summary", "old": digest("summary"), "new": null},
            {"part": "main", "old": null, "new": digest("main")},
        ],
    });
    phone.write("app/backups/.pending-stardew", &journal.to_string());
    let before = phone.files(FARMS);
    let failures = phone.vault(&never_fails).recover().unwrap_err();
    assert!(matches!(failures[..], [Failure::Interrupted(_)]));
    assert_eq!(phone.files(FARMS), before);
}
