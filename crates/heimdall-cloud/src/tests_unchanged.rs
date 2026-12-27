//! What the code of 3.0.0 left on Drive for the first two games, which has to stay the
//! same byte by byte.
//!
//! The fixture was made by the commit 1d77d50. Never make it again to please a change.

use std::fmt::Write as _;
use std::fs;
use std::sync::Arc;

use heimdall_types::{Peer, Save};

use crate::format::{Kind, Name, digest, pack, read};
use crate::{File, FolderShelf, Mailbox, Package, Shelf};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/unchanged/3.0.0-drive.txt"
);

const SAVES: [&str; 3] = [
    r#"{"id":"stardew/Saves/Sun_1","game":"stardew","kind":"farm","name":"Sun","savedAt":1700000000123,"size":300,"details":{"kind":"farm","farmer":"Ana","season":"summer","day":7,"year":2,"gold":500,"playedMs":9000},"warning":null}"#,
    r#"{"id":"terraria/Players/ada.plr","game":"terraria","kind":"character","name":"Ada","savedAt":2,"size":3,"details":{"kind":"character","difficulty":"classic","playedMs":5},"warning":null}"#,
    r#"{"id":"terraria/Worlds/earth.wld","game":"terraria","kind":"world","name":"earth.wld","savedAt":2,"size":3,"details":null,"warning":"unknownFormat"}"#,
];

fn left() -> String {
    let mut text = String::new();
    for (number, save) in SAVES.iter().enumerate() {
        let save: Save = serde_json::from_str(save).unwrap();
        let package = Package {
            phone: Peer {
                id: "ab".into(),
                name: "Galaxy da Ana".into(),
            },
            save,
            fingerprint: "ff".into(),
            ancestors: vec!["ee".into(), "dd".into()],
            files: ["0", "1", "manifest.json"]
                .map(|name| File {
                    name: name.into(),
                    content: name.repeat(100).into_bytes(),
                })
                .into(),
        };
        let (manifest, content) = pack(&package, number as u64 + 1).unwrap();
        let manifest = serde_json::to_string(&manifest).unwrap();
        writeln!(text, "{} {manifest}", digest(&content)).unwrap();
    }
    text
}

#[test]
fn what_3_0_0_left_on_drive_is_still_left_and_read() {
    let fixture = fs::read_to_string(FIXTURE).unwrap();
    assert_eq!(left(), fixture);
    let name = Name {
        kind: Kind::Version,
        phone: "ab".into(),
        tag: "cd".into(),
    };
    for line in fixture.lines() {
        let (_, manifest) = line.split_once(' ').unwrap();
        assert!(read(manifest.as_bytes(), &name).is_some());
    }
}

/// As a phone sees what one with a newer Heimdall left. 3.0.0 does the same.
#[tokio::test]
async fn a_game_of_a_newer_heimdall_hides_no_other() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.tmp/heimdall-cloud-tests")
        .join(format!("{}-newer", std::process::id()));
    let shelf: Arc<dyn Shelf> = Arc::new(FolderShelf::new(root.join("shelf")));
    let manifests = left();
    let lines: Vec<_> = manifests
        .lines()
        .map(|l| l.split_once(' ').unwrap().1)
        .collect();
    let later = lines[2]
        .replace("terraria/Worlds/earth.wld", "later/any/earth")
        .replace(
            r#""game":"terraria","kind":"world""#,
            r#""game":"later","kind":"other""#,
        );
    assert!(later.contains("later/any") && later.contains(r#""kind":"other""#));
    let content = {
        let texts = ["0", "1", "manifest.json"].map(|name| name.repeat(100));
        let mut packer =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(4));
        std::io::Write::write_all(&mut packer, texts.concat().as_bytes()).unwrap();
        packer.finish().unwrap()
    };
    for (number, manifest) in [&later, lines[0], lines[1]].into_iter().enumerate() {
        for (kind, data) in [
            (Kind::Content, &content[..]),
            (Kind::Version, manifest.as_bytes()),
        ] {
            let name = Name {
                kind,
                phone: "ab".into(),
                tag: format!("c{number}"),
            };
            let id = shelf.reserve(1).await.unwrap().remove(0);
            shelf.put(&id, &name.text(), data).await.unwrap();
        }
    }
    let phone = Peer {
        id: "ee".into(),
        name: "Bia".into(),
    };
    let listing = Mailbox::new(phone, root.join("bia")).list(&shelf).await;
    let listing = listing.unwrap();
    let mut ids: Vec<_> = listing
        .versions
        .iter()
        .map(|v| v.save.id.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["stardew/Saves/Sun_1", "terraria/Players/ada.plr"]);
    // Counted, so that nobody takes the list for whole and cleans up by it.
    assert_eq!(listing.unread, 1);
    fs::remove_dir_all(root).ok();
}
