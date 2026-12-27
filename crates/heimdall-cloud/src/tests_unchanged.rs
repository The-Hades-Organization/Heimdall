//! What the code of 3.0.0 left on Drive for the first two games, which has to stay the
//! same byte by byte.
//!
//! The fixture was made by the commit 1d77d50. Never make it again to please a change.

use std::fmt::Write as _;
use std::fs;

use heimdall_types::{Peer, Save};

use crate::format::{Kind, Name, digest, pack, read};
use crate::{File, Package};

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
