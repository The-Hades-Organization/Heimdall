//! Saves that go compressed or in part, and what happens when they arrive wrong.

use std::fs;
use std::sync::atomic::Ordering;

use heimdall_types::{Direction, LinkState};
use tokio::net::TcpListener;

use super::cuts::{ENDLESS, Wire};
use super::hostile::{answer_with_catalog, assert_hung_up, impersonate, stand_in};
use super::phone::{CUT, Handset, UNREADABLE, WORLD, fingerprint};
use super::{noise, pair, synced_pair};
use crate::ledger::Record;
use crate::messages;
use crate::pack::tests::steps;
use crate::pack::{self, BLOCK};
use crate::parcel::Outgoing;
use crate::secure::{Connection, MAX_CHUNK};
use crate::wire::{Answer, Ask, Base, FileInfo, Part, Push, Way};

/// Compressed, still large enough for a delta to be tried.
const SIZE: usize = 1 << 21;

fn world() -> String {
    String::from_utf8(noise(1, SIZE)).unwrap()
}

/// The same world after some play: something new, something gone, something else.
fn played(world: &str) -> String {
    let (start, end) = world.split_at(SIZE / 2);
    let mined = &end[..end.len() - 5000];
    format!("{start}a new house{}{mined}", &end[..3000])
}

/// Both with `world()`, and a newer one on the phone that `direction` starts from.
pub async fn played_pair(direction: Direction) -> (Handset, Handset, String) {
    let (ana, bia) = pair().await;
    let old = world();
    ana.play(WORLD, &old);
    bia.play(WORLD, &old);
    ana.link.compare().await.unwrap();
    let new = played(&old);
    source(direction, &ana, &bia).play(WORLD, &new);
    (ana, bia, new)
}

pub fn source<'a>(direction: Direction, ana: &'a Handset, bia: &'a Handset) -> &'a Handset {
    match direction {
        Direction::Send => ana,
        Direction::Receive => bia,
    }
}

fn opposite(direction: Direction) -> Direction {
    match direction {
        Direction::Send => Direction::Receive,
        Direction::Receive => Direction::Send,
    }
}

/// Ana leads over a wire that is cut after `budget` bytes. Returns the bytes used and
/// the failure of the only copy.
pub async fn sync_over(ana: &Handset, bia: &Handset, budget: u64) -> (u64, Option<String>) {
    let wire = Wire::to(bia.address(), budget).await;
    ana.only_knows(wire.address);
    let mut failure = Some("no comparison".into());
    if let Ok(plan) = ana.link.compare().await
        && let Ok(report) = ana.link.sync(&plan.id, &[]).await
    {
        failure = report.copied[0].failure.clone();
    }
    ana.only_knows(bia.address());
    (budget - wire.budget.load(Ordering::Relaxed), failure)
}

fn assert_progress_makes_sense(phone: &Handset) {
    let states = phone.states.borrow();
    let steps: Vec<_> = states
        .iter()
        .filter_map(|state| match state {
            LinkState::Copying { done, total, .. } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    let (_, total) = steps[0];
    assert!(total > SIZE as u64 / 2, "the size of the save: {total}");
    assert!(steps.iter().all(|step| step.1 == total));
    assert!(steps.is_sorted());
    assert_eq!(steps.first(), Some(&(0, total)));
    assert_eq!(steps.last(), Some(&(total, total)));
}

#[tokio::test]
async fn only_what_changed_goes_through_the_wire() {
    for direction in [Direction::Send, Direction::Receive] {
        let (ana, bia, new) = played_pair(direction).await;
        let (used, failure) = sync_over(&ana, &bia, ENDLESS).await;
        assert_eq!(failure, None);
        assert!(used < 100_000, "{used} bytes");
        for phone in [&ana, &bia] {
            assert!(phone.save(WORLD).unwrap() == new);
            // One to send, and one to know what changed.
            assert_eq!(phone.with(|android| android.parcels), 1);
            assert!(phone.has_no_parcels());
            assert_progress_makes_sense(phone);
        }
    }
}

#[tokio::test]
async fn without_a_base_the_save_goes_compressed() {
    for direction in [Direction::Send, Direction::Receive] {
        let (ana, bia, new) = played_pair(direction).await;
        let destination = source(opposite(direction), &ana, &bia);
        destination.with(|android| android.stage_error = Some("no space for a copy".into()));
        let (used, failure) = sync_over(&ana, &bia, ENDLESS).await;
        assert_eq!(failure, None);
        assert!(
            (500_000..SIZE as u64 * 3 / 4).contains(&used),
            "{used} bytes"
        );
        assert!(destination.save(WORLD).unwrap() == new);
        assert_progress_makes_sense(destination);
    }
}

#[tokio::test]
async fn a_small_save_is_not_worth_a_look_at_the_one_in_place() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    let (_, failure) = sync_over(&ana, &bia, ENDLESS).await;
    assert_eq!(failure, None);
    assert_eq!(bia.with(|bia| bia.parcels), 0);
}

#[tokio::test]
async fn a_cut_in_the_middle_of_a_delta_loses_nothing() {
    for direction in [Direction::Send, Direction::Receive] {
        let (ana, bia, new) = played_pair(direction).await;
        let (whole, _) = sync_over(&ana, &bia, ENDLESS).await;
        for point in 1..8 {
            let (ana, bia, _) = played_pair(direction).await;
            let budget = whole * point / 8;
            sync_over(&ana, &bia, budget).await;
            for phone in [&ana, &bia] {
                phone.settle().await;
                assert!(phone.has_no_parcels(), "cut at {budget}");
                let save = phone.save(WORLD).unwrap();
                assert!(save == new || save == world(), "cut at {budget}");
            }
            let (_, failure) = sync_over(&ana, &bia, ENDLESS).await;
            assert_eq!(failure, None, "cut at {budget}");
            assert!(ana.save(WORLD).unwrap() == new && bia.save(WORLD).unwrap() == new);
        }
    }
}

#[tokio::test]
async fn an_empty_file_takes_the_place_of_a_full_one() {
    for direction in [Direction::Send, Direction::Receive] {
        let (ana, bia, new) = played_pair(direction).await;
        let destination = source(opposite(direction), &ana, &bia);
        destination.with(|android| android.has_map = true);
        let (used, failure) = sync_over(&ana, &bia, ENDLESS).await;
        assert_eq!(failure, None);
        assert!(used < 100_000, "{used} bytes");
        assert!(destination.save(WORLD).unwrap() == new);
    }
}

/// It does not open on the other phone either, but only a second copy, as it is, proves
/// that what came in parts is not to blame.
#[tokio::test]
async fn a_save_that_does_not_open_comes_whole_once_and_is_not_installed() {
    for direction in [Direction::Send, Direction::Receive] {
        for size in [10, SIZE] {
            let (ana, bia) = pair().await;
            let old = String::from_utf8(noise(1, size)).unwrap();
            ana.play(WORLD, &old);
            bia.play(WORLD, &old);
            ana.link.compare().await.unwrap();
            source(direction, &ana, &bia).play(WORLD, &format!("{old}{CUT}"));
            let (used, failure) = sync_over(&ana, &bia, ENDLESS).await;
            let expected = match direction {
                Direction::Send => messages::there("Bia", UNREADABLE),
                Direction::Receive => messages::here(UNREADABLE),
            };
            assert_eq!(failure, Some(expected));
            assert!(
                used > size as u64 && used < 2 * size as u64 + 300_000,
                "{used} bytes"
            );
            let destination = source(opposite(direction), &ana, &bia);
            assert_eq!(destination.with(|android| android.checks), 2);
            assert!(destination.save(WORLD).unwrap() == old);
            assert!(destination.with(|android| android.backups.is_empty()));
            assert!(ana.has_no_parcels() && bia.has_no_parcels());
        }
    }
}

/// What a phone may send in place of the honest parts, up to the end of the data.
#[derive(Clone, Copy, Debug)]
enum Trick {
    WrongBytes,
    CompressionBomb,
    NotCompressed,
    BlockThatIsNot,
    DeltaBomb,
    DeltaTooShort,
    DeltaOfAnotherSave,
}

const TRICKS: [Trick; 7] = [
    Trick::WrongBytes,
    Trick::CompressionBomb,
    Trick::NotCompressed,
    Trick::BlockThatIsNot,
    Trick::DeltaBomb,
    Trick::DeltaTooShort,
    Trick::DeltaOfAnotherSave,
];

impl Trick {
    fn load(self, blocks: u32) -> (Way, Vec<u8>) {
        match self {
            Self::WrongBytes => (Way::Whole, Vec::new()),
            Self::CompressionBomb => (Way::Compressed, pack::compress(&vec![0; 32 * SIZE])),
            Self::NotCompressed => (Way::Compressed, Vec::new()),
            Self::BlockThatIsNot => (Way::Delta, steps(&[(blocks, 1, 0, b"")])),
            Self::DeltaBomb => {
                let zeros = vec![0; 32 * SIZE];
                (Way::Delta, steps(&[(0, 0, zeros.len() as u32, &zeros)]))
            }
            Self::DeltaTooShort => (Way::Delta, steps(&[(0, 1, 0, b"")])),
            Self::DeltaOfAnotherSave => (Way::Delta, steps(&[(0, blocks, 11, b"another save")])),
        }
    }

    /// Everything honest but the world itself.
    async fn send(self, connection: &mut Connection, outgoing: &Outgoing, bases: &[Base]) {
        let blocks: u32 = bases.iter().map(|base| base.blocks).sum();
        let of_the_world = bases.iter().find(|base| base.name == "0").unwrap().blocks;
        let mut marks = 0;
        while marks < blocks as usize * pack::MARK {
            let crate::secure::Chunk::Data(chunk) = connection.receive_data().await.unwrap() else {
                panic!("no marks");
            };
            marks += chunk.len();
        }
        let infos = outgoing.infos();
        let (way, mut load) = self.load(of_the_world);
        let load_of = |info: &FileInfo| match info.name.as_str() {
            "0" => {
                // The ones that go by a size already announced have to fill it.
                match way {
                    Way::Whole => load.resize(info.size as usize, b'!'),
                    Way::Compressed => load.resize(info.packed as usize, 0xff),
                    Way::Delta => {}
                }
                (way, std::mem::take(&mut load))
            }
            "manifest.json" => (Way::Whole, WORLD.into()),
            "1" => (
                Way::Compressed,
                pack::compress(&vec![7; info.size as usize]),
            ),
            _ => (Way::Whole, Vec::new()),
        };
        let loads: Vec<_> = infos.iter().map(load_of).collect();
        send_loads(connection, &loads).await;
    }
}

async fn send_loads(connection: &mut Connection, loads: &[(Way, Vec<u8>)]) {
    let part = |(way, load): &(Way, Vec<u8>)| Part {
        way: *way,
        size: load.len() as u64,
    };
    let parts: Vec<_> = loads.iter().map(part).collect();
    connection.send(&parts).await.unwrap();
    for (_, load) in loads {
        for chunk in load.chunks(MAX_CHUNK) {
            connection.send_data(chunk).await.unwrap();
        }
    }
}

fn whole_loads(infos: &[FileInfo], world: Vec<u8>) -> Vec<(Way, Vec<u8>)> {
    let content = |info: &FileInfo| match info.name.as_str() {
        "0" => world.clone(),
        "manifest.json" => WORLD.into(),
        "1" => vec![7; info.size as usize],
        _ => Vec::new(),
    };
    infos
        .iter()
        .map(|info| (Way::Whole, content(info)))
        .collect()
}

/// Ana, with a changed world, up to where Bia says what she already has.
async fn start_push(ana: &Handset, bia: &Handset, new: &str) -> (Connection, Outgoing, Vec<Base>) {
    let mut connection = impersonate(ana, bia).await;
    let new = fingerprint(new);
    let outgoing = ana.link.inner.prepare(WORLD, &new).await.unwrap();
    let push = Push {
        save_id: WORLD.into(),
        name: "Earth".into(),
        expected: Some(fingerprint(&world())),
        record: Record {
            fingerprint: new,
            round: 9,
        },
        files: outgoing.infos(),
    };
    connection.send(&Ask::Push(push)).await.unwrap();
    let Answer::Ready { bases } = connection.receive_within(LIMIT).await.unwrap() else {
        panic!("not ready");
    };
    (connection, outgoing, bases)
}

const LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

#[tokio::test]
async fn whatever_arrives_wrong_is_asked_for_again_as_it_is() {
    for trick in TRICKS {
        let (ana, bia, new) = played_pair(Direction::Send).await;
        let (mut connection, outgoing, bases) = start_push(&ana, &bia, &new).await;
        trick.send(&mut connection, &outgoing, &bases).await;
        let answer = connection.receive::<Answer>().await.unwrap();
        assert!(matches!(answer, Answer::Again), "{trick:?}: {answer:?}");
        assert!(bia.save(WORLD).unwrap() == world(), "{trick:?}");
        assert_eq!(bia.with(|bia| bia.checks), 0);

        let sent = outgoing.send(&mut connection, None, |_| {}).await.unwrap();
        assert_eq!(sent, Ok(()));
        let answer = connection.receive::<Answer>().await.unwrap();
        assert!(matches!(answer, Answer::Done), "{trick:?}: {answer:?}");
        assert!(bia.save(WORLD).unwrap() == new, "{trick:?}");
    }
}

#[tokio::test]
async fn wrong_twice_is_a_failure_that_changes_nothing() {
    let (ana, bia, new) = played_pair(Direction::Send).await;
    let (mut connection, outgoing, bases) = start_push(&ana, &bia, &new).await;
    Trick::DeltaTooShort
        .send(&mut connection, &outgoing, &bases)
        .await;
    let answer = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(answer, Answer::Again));
    let wrong = whole_loads(&outgoing.infos(), vec![b'!'; new.len()]);
    send_loads(&mut connection, &wrong).await;
    let answer = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(answer, Answer::Refused(message) if message == messages::NOT_WHOLE));
    drop((connection, outgoing));

    bia.settle().await;
    assert!(bia.save(WORLD).unwrap() == world());
    assert!(bia.with(|bia| bia.backups.is_empty() && bia.checks == 0));
    assert!(ana.has_no_parcels() && bia.has_no_parcels());
    // The honest phone still gets it there.
    assert_eq!(sync_over(&ana, &bia, ENDLESS).await.1, None);
}

#[tokio::test]
async fn the_second_time_only_the_whole_save_will_do() {
    let (ana, bia, new) = played_pair(Direction::Send).await;
    let (mut connection, outgoing, bases) = start_push(&ana, &bia, &new).await;
    Trick::DeltaTooShort
        .send(&mut connection, &outgoing, &bases)
        .await;
    let answer = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(answer, Answer::Again));
    outgoing.send(&mut connection, Some(&[]), |_| {}).await.ok();
    assert_hung_up(connection).await;
    bia.settle().await;
    assert!(bia.save(WORLD).unwrap() == world());
    assert!(bia.has_no_parcels());
}

/// Whoever leads is the one receiving, and hears it from a phone that sends rubbish.
#[tokio::test]
async fn a_pulled_save_that_arrives_wrong_is_asked_for_again_once() {
    for is_right_in_the_end in [true, false] {
        let (ana, bia, new) = played_pair(Direction::Receive).await;
        let plan = ana.link.compare().await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        ana.with(|ana| ana.found = vec![listener.local_addr().unwrap()]);
        bia.link.pause().await.await.unwrap();

        let hostile = async {
            let mut connection = stand_in(&bia, listener).await;
            answer_with_catalog(&mut connection, &bia).await;
            assert!(matches!(connection.receive().await, Ok(Ask::Pull { .. })));
            let inner = &bia.link.inner;
            let outgoing = inner.prepare(WORLD, &fingerprint(&new)).await.unwrap();
            let files = outgoing.infos();
            connection.send(&Answer::Offer { files }).await.unwrap();
            let Ask::Ready { bases } = connection.receive_within(LIMIT).await.unwrap() else {
                panic!("not ready");
            };
            Trick::BlockThatIsNot
                .send(&mut connection, &outgoing, &bases)
                .await;
            assert!(matches!(connection.receive().await, Ok(Ask::Again)));
            let world = match is_right_in_the_end {
                true => new.clone().into_bytes(),
                false => vec![b'!'; new.len()],
            };
            send_loads(&mut connection, &whole_loads(&outgoing.infos(), world)).await;
            let Ask::Received { installed } = connection.receive().await.unwrap() else {
                panic!("asked for it a third time");
            };
            assert_eq!(installed, is_right_in_the_end);
            connection.send(&Answer::Done).await.unwrap();
        };
        let (report, ()) = tokio::join!(ana.link.sync(&plan.id, &[]), hostile);
        let failure = report.unwrap().copied[0].failure.clone();
        if is_right_in_the_end {
            assert_eq!(failure, None);
            assert!(ana.save(WORLD).unwrap() == new);
        } else {
            assert_eq!(failure, Some(messages::here(messages::NOT_WHOLE)));
            assert!(ana.save(WORLD).unwrap() == world());
            assert!(ana.with(|ana| ana.backups.is_empty()));
        }
        assert!(ana.has_no_parcels());
    }
}

#[tokio::test]
async fn a_base_that_changes_midway_costs_only_the_whole_save() {
    for is_gone in [true, false] {
        let (ana, bia, new) = played_pair(Direction::Send).await;
        let (mut connection, outgoing, bases) = start_push(&ana, &bia, &new).await;
        // Between the marks and the delta made from them.
        let parcel = fs::read_dir(bia.root.join("outbox")).unwrap().next();
        let base = parcel.unwrap().unwrap().path().join("0");
        let size = if is_gone { 0 } else { SIZE };
        fs::write(base, vec![b'x'; size]).unwrap();

        let sent = outgoing.send(&mut connection, Some(&bases), |_| {}).await;
        assert_eq!(sent.unwrap(), Ok(()));
        let answer = connection.receive::<Answer>().await.unwrap();
        assert!(matches!(answer, Answer::Again), "{answer:?}");
        let sent = outgoing.send(&mut connection, None, |_| {}).await;
        assert_eq!(sent.unwrap(), Ok(()));
        let answer = connection.receive::<Answer>().await.unwrap();
        assert!(matches!(answer, Answer::Done), "{answer:?}");
        assert!(bia.save(WORLD).unwrap() == new);
    }
}

/// The save in place, and not only the copy of it.
#[tokio::test]
async fn a_save_that_changes_midway_is_never_replaced() {
    let (ana, bia, new) = played_pair(Direction::Send).await;
    let (mut connection, outgoing, bases) = start_push(&ana, &bia, &new).await;
    bia.play(WORLD, "played meanwhile");
    let sent = outgoing.send(&mut connection, Some(&bases), |_| {}).await;
    assert_eq!(sent.unwrap(), Ok(()));
    let answer = connection.receive::<Answer>().await.unwrap();
    assert!(matches!(answer, Answer::Refused(_)), "{answer:?}");
    assert_eq!(bia.save(WORLD).as_deref(), Some("played meanwhile"));
}

#[tokio::test]
async fn parts_that_were_not_announced_end_the_session() {
    let world = |way, size| Part { way, size };
    for bad in [
        world(Way::Whole, u64::MAX),
        world(Way::Compressed, SIZE as u64),
        world(Way::Delta, SIZE as u64),
    ] {
        let (ana, bia, new) = played_pair(Direction::Send).await;
        let (mut connection, outgoing, bases) = start_push(&ana, &bia, &new).await;
        let base = bases.iter().find(|base| base.name == "0").unwrap();
        assert_eq!(base.blocks as usize, SIZE / BLOCK);
        let parts = outgoing
            .infos()
            .into_iter()
            .map(|info| match &info.name[..] {
                "0" => bad.clone(),
                _ => Part {
                    way: Way::Whole,
                    size: info.size,
                },
            });
        let parts: Vec<_> = parts.collect();
        connection.send(&parts).await.unwrap();
        // The marks are still on the way.
        while connection.receive_data().await.is_ok() {}
        bia.settle().await;
        assert!(bia.save(WORLD).unwrap() == self::world());
        assert!(bia.has_no_parcels());
    }
}

#[tokio::test]
async fn a_sender_that_gives_up_says_so() {
    let (ana, bia, new) = played_pair(Direction::Send).await;
    let (mut connection, _outgoing, _) = start_push(&ana, &bia, &new).await;
    connection.send(&Vec::<Part>::new()).await.unwrap();
    while connection.receive_data().await.is_ok() {}
    drop(connection);
    bia.settle().await;
    assert!(bia.save(WORLD).unwrap() == world());
    assert!(bia.has_no_parcels());
}
