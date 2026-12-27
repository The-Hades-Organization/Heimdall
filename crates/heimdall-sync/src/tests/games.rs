//! Phones that do not know the same games. The game that one lacks is the invented one,
//! and 3.0.0 is played by hand, as its code no longer changes.

use std::time::Duration;

use heimdall_types::{Choice, Conflict, Direction, Obstacle, Verdict};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};

use super::phone::{Handset, WORLD, fingerprint};
use super::{pair, synced_pair, verdict};
use crate::courier::{Courier, Delivered};
use crate::messages;
use crate::ready::Ready;
use crate::secure::{self, Connection, Fault};

const TOWN: &str = "invented/worlds/oak";
const LIMIT: Duration = Duration::from_secs(20);

/// Any message with this in it is one that 3.0.0 takes for broken.
const UNHEARD: &str = "invented";

fn hello() -> Value {
    json!({"version": 3, "name": "Bia", "port": 0})
}

/// Fails on what 3.0.0 would not understand. `None` once the other phone hangs up.
async fn hear(connection: &mut Connection) -> Option<Value> {
    match connection.receive::<Value>().await {
        Ok(message) => {
            assert!(!message.to_string().contains(UNHEARD), "{message}");
            Some(message)
        }
        Err(Fault::Lost) => None,
        Err(fault) => panic!("{fault:?}"),
    }
}

/// Bia with 3.0.0, up to the introductions. The list of games may be in what Ana says of
/// herself: 3.0.0 ignores the fields that it does not know.
async fn answer(bia: &Handset, listener: &TcpListener) -> Connection {
    let inner = &bia.link.inner;
    let (mut stream, _) = listener.accept().await.unwrap();
    secure::greet(&mut stream, LIMIT).await.unwrap();
    let ana = inner.paired().unwrap().key;
    let answered = secure::answer(stream, &inner.identity, &ana, LIMIT).await;
    let mut connection = answered.unwrap();
    let ana = connection.receive::<Value>().await.unwrap();
    assert_eq!(ana["version"], 3);
    connection.send(&hello()).await.unwrap();
    connection
}

fn catalog_of_3_0_0(print: &str) -> Value {
    let save = json!({
        "id": WORLD, "game": "terraria", "kind": "world", "name": "Earth",
        "savedAt": 1, "size": 1, "details": null, "warning": null,
    });
    json!({"Catalog": {
        "catalog": {
            "versions": [{"save": save, "fingerprint": fingerprint(print)}],
            "complete": ["stardew", "terraria"],
            "unread": [],
        },
        "records": {},
    }})
}

#[tokio::test]
async fn a_phone_on_3_0_0_never_hears_of_the_game_and_the_others_go_on() {
    let (ana, bia) = pair().await;
    ana.play(WORLD, "one");
    ana.play(TOWN, "town");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    ana.only_knows(listener.local_addr().unwrap());
    let older = async {
        let mut connection = answer(&bia, &listener).await;
        assert_eq!(hear(&mut connection).await, Some(json!("Begin")));
        connection.send(&"Granted").await.unwrap();
        connection.send(&catalog_of_3_0_0("one")).await.unwrap();
        let agreed = hear(&mut connection).await.unwrap();
        assert!(agreed["Agree"]["synced"][WORLD].is_object(), "{agreed}");
        connection.send(&"Done").await.unwrap();
        assert_eq!(hear(&mut connection).await, None);
    };
    let (compared, ()) = tokio::join!(ana.link.compare(), older);
    let mut verdicts: Vec<_> = compared
        .unwrap()
        .comparisons
        .into_iter()
        .map(|comparison| (comparison.save_id, comparison.verdict))
        .collect();
    verdicts.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        verdicts,
        [
            (TOWN.into(), Verdict::Blocked(Obstacle::OutdatedThere)),
            (WORLD.into(), Verdict::Same),
        ]
    );
}

#[tokio::test]
async fn a_phone_on_3_0_0_that_asks_is_told_only_of_its_games() {
    let (ana, bia) = pair().await;
    for phone in [&ana, &bia] {
        phone.play(WORLD, "one");
        phone.play(TOWN, "town");
    }
    // So that there are records of both.
    ana.link.compare().await.unwrap();
    let inner = &bia.link.inner;
    let key = inner.paired().unwrap().key;
    let stream = TcpStream::connect(ana.address()).await.unwrap();
    let connected = secure::connect(stream, &inner.identity, &key, None, LIMIT).await;
    let mut connection = connected.unwrap();
    connection.send(&hello()).await.unwrap();
    connection.receive::<Value>().await.unwrap();
    connection.send(&"Begin").await.unwrap();
    assert_eq!(hear(&mut connection).await, Some(json!("Granted")));
    let told = hear(&mut connection).await.unwrap();
    let catalog = &told["Catalog"]["catalog"];
    assert_eq!(catalog["versions"].as_array().unwrap().len(), 1);
    assert_eq!(catalog["complete"], json!(["stardew", "terraria"]));
    assert!(told["Catalog"]["records"][WORLD].is_object());
}

#[tokio::test]
async fn nothing_of_the_game_is_left_on_a_phone_on_3_0_0() {
    let (ana, bia) = synced_pair().await;
    ana.play(TOWN, "town");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    ana.only_knows(listener.local_addr().unwrap());
    let private = ana.root.join("private");
    let courier = Courier::open(&private, "Ana").unwrap().unwrap();
    let ready = Ready::new(ana.root.join("ready"));
    let catalog = ana.link.inner.catalog().await.unwrap();
    let town = catalog.versions.iter().find(|v| v.save.id == TOWN).unwrap();
    let older = async {
        let mut connection = answer(&bia, &listener).await;
        assert_eq!(hear(&mut connection).await, None);
    };
    let leave = async {
        let mut visit = courier.visit().await.unwrap();
        visit.leave(&ready, town).await.unwrap()
    };
    let (left, ()) = tokio::join!(leave, older);
    // For good, so that it does not hold those of the other games.
    assert_eq!(left, Delivered::Refused(messages::OUTDATED_FOR_GAME.into()));
}

#[tokio::test]
async fn a_game_without_a_reader_syncs_and_every_difference_is_a_question() {
    let (ana, bia) = pair().await;
    ana.play(TOWN, "one");
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Go(Direction::Send));
    let report = ana.link.sync(&plan.id, &[]).await.unwrap();
    assert_eq!(report.copied[0].failure, None);
    assert_eq!(bia.save(TOWN).as_deref(), Some("one"));

    // Only one of them changed, and still the person chooses.
    ana.play(TOWN, "two");
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Ask(Conflict::NoProgress));
    let report = ana.link.sync(&plan.id, &[]).await.unwrap();
    assert!(report.copied.is_empty());
    assert_eq!(bia.save(TOWN).as_deref(), Some("one"));
    let plan = ana.link.compare().await.unwrap();
    let choice = Choice {
        save_id: TOWN.into(),
        direction: Direction::Send,
    };
    ana.link.sync(&plan.id, &[choice]).await.unwrap();
    assert_eq!(bia.save(TOWN).as_deref(), Some("two"));
    assert_eq!(verdict(&ana.link.compare().await.unwrap()), Verdict::Same);

    ana.delete(TOWN);
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Ask(Conflict::DeletedHere));
    ana.link.sync(&plan.id, &[]).await.unwrap();
    assert_eq!(bia.save(TOWN).as_deref(), Some("two"));
}

#[tokio::test]
async fn a_region_that_nobody_touched_is_in_the_way_and_the_person_is_asked() {
    const REGION: &str = "theotown/regions/default";
    let (ana, bia) = pair().await;
    for phone in [&ana, &bia] {
        phone.with(|android| android.untouched.insert(REGION.into()));
    }
    ana.play(REGION, "wild-here");
    bia.play(REGION, "wild-there");
    assert!(ana.link.compare().await.unwrap().comparisons.is_empty());

    ana.with(|android| android.untouched.clear());
    ana.play(REGION, "played");
    for leader in [&ana, &bia] {
        let plan = leader.link.compare().await.unwrap();
        assert_eq!(verdict(&plan), Verdict::Ask(Conflict::NeverSynced));
        leader.link.sync(&plan.id, &[]).await.unwrap();
        assert_eq!(bia.save(REGION).as_deref(), Some("wild-there"));
    }
    let plan = ana.link.compare().await.unwrap();
    let choice = Choice {
        save_id: REGION.into(),
        direction: Direction::Send,
    };
    let report = ana.link.sync(&plan.id, &[choice]).await.unwrap();
    assert_eq!(report.copied[0].failure, None);
    assert_eq!(bia.save(REGION).as_deref(), Some("played"));
}
