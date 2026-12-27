//! A phone that has the right keys and breaks the rules, and one without them.

use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::phone::{FARM, Handset, WORLD, fingerprint};
use super::{limits, synced_pair};
use crate::inner::Limits;
use crate::ledger::{Record, Records};
use crate::messages;
use crate::secure::{self, Connection, Fault, MAX_CHUNK, Purpose, Wire};
use crate::wire::{Answer, Ask, Delivery, FileInfo, Hello, Part, Push, VERSION, Way};

const LIMIT: Duration = Duration::from_secs(20);

fn file(name: &str, size: u64) -> FileInfo {
    FileInfo {
        name: name.into(),
        size,
        packed: size,
        digest: "0".repeat(64),
    }
}

fn push(files: Vec<FileInfo>) -> Ask {
    Ask::Push(Push {
        save_id: WORLD.into(),
        name: "Earth".into(),
        expected: Some(fingerprint("one")),
        record: Record {
            fingerprint: fingerprint("two"),
            round: 9,
        },
        files,
    })
}

/// Speaks for Ana, up to the first ask.
async fn arrive(ana: &Handset, bia: &Handset) -> Connection {
    let inner = &ana.link.inner;
    let peer = inner.paired().unwrap();
    let stream = TcpStream::connect(bia.address()).await.unwrap();
    let mut connection = secure::connect(stream, &inner.identity, &peer.key, None, LIMIT)
        .await
        .unwrap();
    inner.introduce(&mut connection).await.unwrap().unwrap();
    connection
}

/// Speaks for Ana, up to where Bia waits for asks.
pub async fn impersonate(ana: &Handset, bia: &Handset) -> Connection {
    let mut connection = arrive(ana, bia).await;
    connection.send(&Ask::Begin).await.unwrap();
    let granted = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(granted, Answer::Granted));
    let catalog = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(catalog, Answer::Catalog { .. }));
    connection
}

pub async fn assert_hung_up(mut connection: Connection) {
    let answer = connection.receive::<Answer>().await;
    assert!(matches!(answer, Err(Fault::Lost)), "{answer:?}");
}

/// Nothing changed, nothing was left behind and the real phone still works.
async fn assert_unharmed(ana: &Handset, bia: &Handset) {
    bia.settle().await;
    assert_eq!(bia.save(WORLD).as_deref(), Some("one"));
    assert!(bia.has_no_parcels());
    let outside: Vec<_> = std::fs::read_dir(&bia.root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !["private", "inbox", "outbox"].contains(&name.as_str()))
        .collect();
    assert!(outside.is_empty(), "{outside:?}");
    ana.link.compare().await.unwrap();
}

#[tokio::test]
async fn bad_file_lists_end_the_session() {
    let (ana, bia) = synced_pair().await;
    for files in [
        vec![file("../evil", 1)],
        vec![file("/evil", 1)],
        vec![file(".evil", 1)],
        vec![file("0", 1), file("0", 1)],
        vec![file("0", u64::MAX), file("1", u64::MAX)],
        vec![],
    ] {
        let mut connection = impersonate(&ana, &bia).await;
        connection.send(&push(files)).await.unwrap();
        assert_hung_up(connection).await;
    }
    assert_unharmed(&ana, &bia).await;
}

#[tokio::test]
async fn a_push_must_match_what_this_phone_has() {
    let (ana, bia) = synced_pair().await;
    for (save_id, expected) in [
        (WORLD, None),
        (WORLD, Some(fingerprint("other"))),
        (FARM, Some(fingerprint("one"))),
    ] {
        let mut connection = impersonate(&ana, &bia).await;
        let Ask::Push(honest) = push(vec![file("0", 1)]) else {
            unreachable!()
        };
        let ask = Ask::Push(Push {
            save_id: save_id.into(),
            expected,
            ..honest
        });
        connection.send(&ask).await.unwrap();
        let answer = connection.receive::<Answer>().await.unwrap();
        assert!(matches!(answer, Answer::Refused(message) if message == messages::CHANGED));
    }
    assert_unharmed(&ana, &bia).await;
}

#[tokio::test]
async fn more_data_than_announced_ends_the_session() {
    let (ana, bia) = synced_pair().await;
    let mut connection = impersonate(&ana, &bia).await;
    connection.send(&push(vec![file("0", 10)])).await.unwrap();
    let ready = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(ready, Answer::Ready { bases } if bases.is_empty()));
    let part = Part {
        way: Way::Whole,
        size: 10,
    };
    connection.send(&[part]).await.unwrap();
    connection.send_data(&[7; 11]).await.unwrap();
    assert_hung_up(connection).await;
    assert_unharmed(&ana, &bia).await;
}

#[tokio::test]
async fn false_agreements_and_misplaced_asks_end_the_session() {
    let (ana, bia) = synced_pair().await;
    let record = Record {
        fingerprint: fingerprint("lie"),
        round: 99,
    };
    for ask in [
        Ask::Agree {
            synced: Records::from([(WORLD.into(), record)]),
            gone: [].into(),
        },
        Ask::Agree {
            synced: Records::new(),
            gone: [WORLD.into()].into(),
        },
        Ask::Received { installed: true },
        Ask::Begin,
    ] {
        let mut connection = impersonate(&ana, &bia).await;
        connection.send(&ask).await.unwrap();
        assert_hung_up(connection).await;
    }
    assert_unharmed(&ana, &bia).await;
}

#[tokio::test]
async fn a_delivery_that_makes_no_sense_or_has_no_end_is_not_kept() {
    let (ana, bia) = synced_pair().await;
    let versions = ana.link.inner.catalog().await.unwrap().versions;
    let delivery = |change: &dyn Fn(&mut Delivery)| {
        let mut delivery = Delivery {
            version: versions[0].clone(),
            record: None,
            files: vec![file("0", 1)],
        };
        delivery.version.fingerprint = Some(fingerprint("two"));
        change(&mut delivery);
        Ask::Deliver(delivery)
    };
    for bad in [
        delivery(&|it| it.version.save.id = "../../etc".into()),
        delivery(&|it| it.version.fingerprint = None),
        delivery(&|it| it.files = vec![file("../0", 1)]),
        delivery(&|it| it.files.clear()),
    ] {
        let mut connection = arrive(&ana, &bia).await;
        connection.send(&bad).await.unwrap();
        assert_hung_up(connection).await;
    }

    // Refused before a byte of it comes.
    let mut connection = arrive(&ana, &bia).await;
    let huge = delivery(&|it| it.files = vec![file("0", crate::MAX_KEPT)]);
    connection.send(&huge).await.unwrap();
    let answer = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(answer, Answer::Refused(_)), "{answer:?}");

    // Falls halfway.
    connection.send(&delivery(&|_| ())).await.unwrap();
    let answer = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(answer, Answer::Ready { .. }), "{answer:?}");
    drop(connection);
    bia.settle().await;
    assert!(bia.link.arrivals().await.unwrap().is_empty());
    assert_unharmed(&ana, &bia).await;
}

const LATE: [(&str, &str); 2] = [("manifest.json", WORLD), ("0", "late")];

async fn finish_delivery(mut connection: Connection) -> Wire<Answer> {
    let parts = LATE.map(|(_, content)| Part {
        way: Way::Whole,
        size: content.len() as u64,
    });
    connection.send(&parts).await?;
    for (_, content) in LATE {
        connection.send_data(content.as_bytes()).await?;
    }
    connection.receive().await
}

/// Starts to leave a version on Bia's phone, and stops before the files.
async fn begin_delivery(ana: &Handset, bia: &Handset) -> Connection {
    let versions = ana.link.inner.catalog().await.unwrap().versions;
    let mut version = versions[0].clone();
    version.fingerprint = Some(fingerprint("late"));
    let mut connection = arrive(ana, bia).await;
    let files = LATE.map(|(name, content)| FileInfo {
        digest: crate::hex::encode(&Sha256::digest(content)),
        ..file(name, content.len() as u64)
    });
    let (record, files) = (None, files.into());
    let delivery = Delivery {
        version,
        record,
        files,
    };
    connection.send(&Ask::Deliver(delivery)).await.unwrap();
    let answer = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(answer, Answer::Ready { .. }), "{answer:?}");
    connection
}

#[tokio::test]
async fn a_slow_delivery_holds_nobody() {
    let (ana, bia) = synced_pair().await;
    let slow = begin_delivery(&ana, &bia).await;
    let quick = Duration::from_secs(5);
    let listed = tokio::time::timeout(quick, bia.link.arrivals()).await;
    assert_eq!(listed.unwrap().unwrap(), []);
    bia.play(WORLD, "two");
    let synced = tokio::time::timeout(quick, async {
        let plan = ana.link.compare().await.unwrap();
        ana.link.sync(&plan.id, &[]).await.unwrap()
    });
    assert_eq!(synced.await.unwrap().copied[0].failure, None);
    assert_eq!(ana.save(WORLD).as_deref(), Some("two"));

    // Nobody knows if it came before or after what was just decided.
    let answer = finish_delivery(slow).await;
    assert!(!matches!(answer, Ok(Answer::Done)), "{answer:?}");
    assert_eq!(bia.link.arrivals().await.unwrap(), []);
}

/// So that the refusals above are for the reason they say.
#[tokio::test]
async fn an_honest_delivery_by_the_same_means_is_kept() {
    let (ana, bia) = synced_pair().await;
    let answer = finish_delivery(begin_delivery(&ana, &bia).await).await;
    assert!(matches!(answer, Ok(Answer::Done)), "{answer:?}");
    assert_eq!(bia.link.arrivals().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_delivery_has_a_time_limit() {
    let short = Limits {
        delivery: Duration::from_millis(200),
        ..limits()
    };
    let (ana, bia) = (Handset::new("Ana"), Handset::with_limits("Bia", short));
    ana.play(WORLD, "one");
    ana.pair_with(&bia).await;
    let slow = begin_delivery(&ana, &bia).await;
    assert_hung_up(slow).await;
    assert!(bia.link.arrivals().await.unwrap().is_empty());
    assert!(bia.has_no_parcels());
}

#[tokio::test]
async fn unpairing_during_a_delivery_leaves_nothing() {
    let (ana, bia) = synced_pair().await;
    let inner = bia.link.inner.clone();
    let slow = begin_delivery(&ana, &bia).await;
    // Even if the same phone is paired again meanwhile.
    let paired = inner.paired();
    inner.set_paired(None).unwrap();
    inner.set_paired(paired).unwrap();
    let answer = finish_delivery(slow).await;
    assert!(!matches!(answer, Ok(Answer::Done)), "{answer:?}");
    bia.settle().await;
    assert!(bia.link.arrivals().await.unwrap().is_empty());
    let left = std::fs::read_dir(bia.root.join("arrived"));
    assert_eq!(left.map_or(0, Iterator::count), 0);
}

#[tokio::test]
async fn a_message_without_end_is_cut() {
    let (ana, bia) = synced_pair().await;
    let mut connection = impersonate(&ana, &bia).await;
    // One message, larger than any allowed: this side's own limit is bypassed.
    let mut is_cut = false;
    for _ in 0..200 {
        if connection.send_part(&[b' '; MAX_CHUNK]).await.is_err() {
            is_cut = true;
            break;
        }
    }
    assert!(is_cut, "read far more than the limit");
    assert_unharmed(&ana, &bia).await;
}

#[tokio::test]
async fn noise_from_a_stranger_is_dropped() {
    let (ana, bia) = synced_pair().await;
    let endless_handshake = [b"HDL1S".as_slice(), &[0xff; 300]].concat();
    let wrong_key = [b"HDL1S".as_slice(), &[0, 48], &[1; 48]].concat();
    for bytes in [
        b"GET / HTTP/1.1\r\n\r\n".as_slice(),
        b"HDL1X",
        &endless_handshake,
        &wrong_key,
        b"HDL1P\x00\x30",
    ] {
        let mut stream = TcpStream::connect(bia.address()).await.unwrap();
        stream.write_all(bytes).await.unwrap();
        let mut answer = Vec::new();
        // Closed either way, sometimes abruptly.
        stream.read_to_end(&mut answer).await.ok();
        assert!(answer.is_empty(), "{answer:?}");
    }
    assert_unharmed(&ana, &bia).await;
}

/// Listens in the place of Bia and hands over one session, after the catalog.
pub async fn stand_in(bia: &Handset, listener: TcpListener) -> Connection {
    let inner = &bia.link.inner;
    let peer = inner.paired().unwrap();
    let (mut stream, _) = listener.accept().await.unwrap();
    let purpose = secure::greet(&mut stream, LIMIT).await.unwrap();
    assert_eq!(purpose, Purpose::Session);
    let mut connection = secure::answer(stream, &inner.identity, &peer.key, LIMIT)
        .await
        .unwrap();
    inner.be_introduced(&mut connection).await.unwrap();
    connection.send(&inner.hello()).await.unwrap();
    assert!(matches!(connection.receive().await.unwrap(), Ask::Begin));
    connection
}

pub async fn answer_with_catalog(connection: &mut Connection, bia: &Handset) {
    let (view, records) = {
        let inner = &bia.link.inner;
        let peer = inner.paired().unwrap().peer().id;
        inner.take_stock(&peer).await.unwrap()
    };
    connection.send(&Answer::Granted).await.unwrap();
    let catalog = view.catalog().clone();
    connection
        .send(&Answer::Catalog { catalog, records })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_offer_of_bad_files_changes_nothing() {
    let (ana, bia) = synced_pair().await;
    bia.play(WORLD, "two");
    let plan = ana.link.compare().await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    ana.with(|a| a.found = vec![listener.local_addr().unwrap()]);
    bia.link.pause().await.await.unwrap();

    let hostile = async {
        let mut connection = stand_in(&bia, listener).await;
        answer_with_catalog(&mut connection, &bia).await;
        assert!(matches!(connection.receive().await, Ok(Ask::Pull { .. })));
        let files = vec![file("../../evil", 1)];
        connection.send(&Answer::Offer { files }).await.unwrap();
        assert!(connection.receive::<Ask>().await.is_err());
    };
    let (report, ()) = tokio::join!(ana.link.sync(&plan.id, &[]), hostile);
    let failure = report.unwrap().copied[0].failure.clone();
    assert_eq!(failure.as_deref(), Some(messages::GARBLED));
    assert_eq!(ana.save(WORLD).as_deref(), Some("one"));
    assert!(ana.has_no_parcels());
}

#[tokio::test]
async fn a_phone_that_goes_silent_does_not_hold_the_other() {
    let short = Limits {
        reply: Duration::from_millis(200),
        turn: Duration::from_millis(200),
        ..limits()
    };
    let (ana, bia) = (Handset::with_limits("Ana", short), Handset::new("Bia"));
    ana.pair_with(&bia).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    ana.only_knows(listener.local_addr().unwrap());
    let (compared, silent) = tokio::join!(ana.link.compare(), stand_in(&bia, listener));
    drop(silent);
    assert_eq!(compared, Err(messages::DISCONNECTED.into()));
}

/// The wire of a phone that vanished is still open on the other side.
#[tokio::test]
async fn a_new_session_replaces_one_that_was_left_open() {
    let (ana, bia) = synced_pair().await;
    let left_open = impersonate(&ana, &bia).await;
    ana.link.compare().await.unwrap();
    assert_hung_up(left_open).await;
}

#[tokio::test]
async fn different_versions_do_not_sync() {
    let (ana, bia) = synced_pair().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    ana.only_knows(listener.local_addr().unwrap());
    let newer = async {
        let inner = &bia.link.inner;
        let (mut stream, _) = listener.accept().await.unwrap();
        secure::greet(&mut stream, LIMIT).await.unwrap();
        let ana = inner.paired().unwrap().key;
        let mut connection = secure::answer(stream, &inner.identity, &ana, LIMIT)
            .await
            .unwrap();
        let hello = Hello {
            version: VERSION + 1,
            ..inner.hello()
        };
        assert!(connection.receive::<Hello>().await.is_ok());
        connection.send(&hello).await.unwrap();
        assert!(connection.receive::<Ask>().await.is_err());
    };
    let (compared, ()) = tokio::join!(ana.link.compare(), newer);
    assert_eq!(compared, Err(messages::OUTDATED.into()));
}
