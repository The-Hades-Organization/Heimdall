//! What the code of 3.0.0 said to other phones and kept about them for the first two
//! games, which has to stay the same byte by byte.
//!
//! The fixture was made by the commit 1d77d50. Never make it again to please a change.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;

use heimdall_types::{Catalog, Survey, Version};
use serde::Serialize;

use crate::ledger::{Record, Records};
use crate::queue::Queue;
use crate::wire::{Answer, Ask, Delivery, FileInfo, Hello, Push};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/unchanged/3.0.0-messages.txt"
);

const CATALOG: &str = r#"{"versions":[
{"save":{"id":"stardew/Saves/Sun_1","game":"stardew","kind":"farm","name":"Sun","savedAt":1700000000123,"size":300,"details":{"kind":"farm","farmer":"Ana","season":"summer","day":7,"year":2,"gold":500,"playedMs":9000},"warning":null},"fingerprint":"aa"},
{"save":{"id":"terraria/Players/ada.plr","game":"terraria","kind":"character","name":"Ada","savedAt":2,"size":3,"details":{"kind":"character","difficulty":"classic","playedMs":5},"warning":null},"fingerprint":"bb"},
{"save":{"id":"terraria/Worlds/earth.wld","game":"terraria","kind":"world","name":"earth.wld","savedAt":2,"size":3,"details":null,"warning":"unknownFormat"},"fingerprint":null}
],"complete":["stardew","terraria"],"unread":["terraria"]}"#;

fn record() -> Record {
    Record {
        fingerprint: "aa".into(),
        round: 4,
    }
}

fn said() -> String {
    let catalog: Catalog = serde_json::from_str(CATALOG).unwrap();
    let records: Records = catalog
        .versions
        .iter()
        .map(|version: &Version| (version.save.id.clone(), record()))
        .collect();
    let gone: BTreeSet<_> = records.keys().cloned().collect();
    let save_id = "terraria/Players/ada.plr".to_owned();
    let files = vec![FileInfo {
        name: "manifest.json".into(),
        size: 10,
        packed: 5,
        digest: "0".repeat(64),
    }];
    let mut queue = Queue::default();
    let survey = Survey {
        catalog: Catalog {
            unread: vec![],
            ..catalog.clone()
        },
        busy: vec![],
    };
    queue.look(1, &survey, |_, _| true);

    let mut text = String::new();
    let mut put = |value: &dyn erased::Json| writeln!(text, "{}", value.json()).unwrap();
    // Only the games there were.
    put(&Hello {
        games: None,
        ..Hello::new("Galaxy da Ana", 7)
    });
    put(&Ask::Begin);
    put(&Ask::Agree {
        synced: records.clone(),
        gone,
    });
    put(&Ask::Push(Push {
        save_id: save_id.clone(),
        name: "Ada".into(),
        expected: Some("bb".into()),
        record: record(),
        files: files.clone(),
    }));
    put(&Ask::Pull {
        save_id,
        record: record(),
    });
    for version in &catalog.versions {
        put(&Ask::Deliver(Delivery {
            version: version.clone(),
            record: Some(record()),
            files: files.clone(),
        }));
    }
    put(&Answer::Catalog { catalog, records });
    put(&queue);
    text
}

mod erased {
    pub trait Json {
        fn json(&self) -> String;
    }

    impl<T: super::Serialize> Json for T {
        fn json(&self) -> String {
            serde_json::to_string(self).unwrap()
        }
    }
}

#[test]
fn what_3_0_0_said_is_still_said() {
    // The list of the games looked at has the later ones. It never leaves the phone.
    let said = said().replace(r#","theotown","invented""#, "");
    assert_eq!(said, fs::read_to_string(FIXTURE).unwrap());
}
