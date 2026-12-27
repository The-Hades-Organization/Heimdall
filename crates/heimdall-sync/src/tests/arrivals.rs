//! Versions left on the other phone while the app of this one is closed.

use heimdall_types::{Arrival, Choice, Conflict, Direction, LinkState, Verdict, Version};

use super::phone::{CUT, FARM, Handset, WORLD};
use super::ready::prepare;
use super::synced_pair;
use crate::{Courier, Delivered, Ready, Result};

/// What the background job of `from` does with its save.
async fn leave(from: &Handset) -> Result<Delivered> {
    let courier = Courier::open(&from.root.join("private"), "Ana").unwrap();
    let courier = courier.unwrap();
    let version = version(from).await;
    let mut visit = courier.visit().await?;
    let ready = Ready::new(from.root.join("ready"));
    visit.leave(&ready, &version).await
}

async fn version(phone: &Handset) -> Version {
    let versions = phone.link.inner.catalog().await.unwrap().versions;
    versions.into_iter().find(|v| v.save.id == WORLD).unwrap()
}

/// Ana played and closed the app, and what she played was left on Bia's phone.
async fn delivered() -> (Handset, Handset) {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    prepare(&ana).await;
    ana.link.pause().await.await.unwrap();
    assert_eq!(leave(&ana).await, Ok(Delivered::Done));
    (ana, bia)
}

async fn only_arrival(phone: &Handset) -> Arrival {
    let mut arrivals = phone.link.arrivals().await.unwrap();
    assert_eq!(arrivals.len(), 1, "{arrivals:?}");
    arrivals.remove(0)
}

#[tokio::test]
async fn a_version_waits_and_only_the_person_puts_it_in_place() {
    let (ana, bia) = delivered().await;
    assert_eq!(bia.with(|android| android.arrivals), 1);
    assert_eq!(bia.save(WORLD).as_deref(), Some("one"));
    assert!(bia.has_no_parcels());
    let is_quiet = |state: &LinkState| !matches!(state, LinkState::Copying { .. });
    assert!(bia.states.borrow().iter().all(is_quiet));

    // Also after the app closes and opens.
    let bia = bia.restart().await;
    let arrival = only_arrival(&bia).await;
    let verdict = arrival.comparison.verdict;
    assert_eq!(verdict, Verdict::Go(Direction::Receive));
    let copied = bia.link.use_arrival(&arrival).await.unwrap();
    assert_eq!(copied.failure, None);
    assert_eq!(copied.replaced.as_deref(), Some("backup-1"));
    assert_eq!(bia.save(WORLD).as_deref(), Some("two"));
    assert_eq!(bia.with(|android| android.backups.clone()), ["one"]);
    assert!(bia.link.arrivals().await.unwrap().is_empty());
    assert!(bia.has_no_parcels());

    // Ana goes on from there, and nobody has to choose.
    ana.link.resume().await.unwrap();
    ana.only_knows(bia.address());
    ana.play(WORLD, "three");
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(super::verdict(&plan), Verdict::Go(Direction::Send));
}

#[tokio::test]
async fn a_save_that_also_changed_here_is_a_question() {
    let (_ana, bia) = delivered().await;
    bia.play(WORLD, "mine");
    let arrival = only_arrival(&bia).await;
    let verdict = arrival.comparison.verdict;
    assert_eq!(verdict, Verdict::Ask(Conflict::BothChanged));
    // It changed again after the person looked.
    bia.play(WORLD, "mine-2");
    let copied = bia.link.use_arrival(&arrival).await.unwrap();
    assert!(copied.failure.is_some());
    assert_eq!(bia.save(WORLD).as_deref(), Some("mine-2"));
    // Still there, to look again.
    let arrival = only_arrival(&bia).await;
    let copied = bia.link.use_arrival(&arrival).await.unwrap();
    assert_eq!(copied.failure, None);
    assert_eq!(bia.with(|android| android.backups.clone()), ["mine-2"]);
}

#[tokio::test]
async fn what_the_person_refuses_does_not_come_back() {
    let (_ana, bia) = delivered().await;
    let arrival = only_arrival(&bia).await;
    // A tap on what is no longer the newest does nothing to it.
    bia.link.drop_arrival(WORLD, "print-zero").await.unwrap();
    only_arrival(&bia).await;
    let dropped = bia.link.drop_arrival(WORLD, &arrival.fingerprint);
    dropped.await.unwrap();
    assert!(bia.link.arrivals().await.unwrap().is_empty());
    assert!(bia.link.use_arrival(&arrival).await.is_err());
    assert_eq!(bia.save(WORLD).as_deref(), Some("one"));
}

#[tokio::test]
async fn only_the_newest_version_of_a_save_waits() {
    let (ana, bia) = delivered().await;
    // Again, as when the answer was lost.
    assert_eq!(leave(&ana).await, Ok(Delivered::Done));
    assert_eq!(bia.with(|android| android.arrivals), 1);
    ana.play(WORLD, "three");
    prepare(&ana).await;
    assert_eq!(leave(&ana).await, Ok(Delivered::Done));
    let arrival = only_arrival(&bia).await;
    bia.link.use_arrival(&arrival).await.unwrap();
    assert_eq!(bia.save(WORLD).as_deref(), Some("three"));
}

#[tokio::test]
async fn a_sync_makes_what_waits_old_news() {
    let (ana, bia) = delivered().await;
    ana.link.resume().await.unwrap();
    let plan = ana.link.compare().await.unwrap();
    ana.link.sync(&plan.id, &[]).await.unwrap();
    assert_eq!(bia.save(WORLD).as_deref(), Some("two"));
    assert!(bia.link.arrivals().await.unwrap().is_empty());
    // Neither does it go back to a version that both already had.
    bia.play(WORLD, "three");
    assert_eq!(leave(&ana).await, Ok(Delivered::Done));
    assert!(bia.link.arrivals().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_version_that_does_not_open_is_not_kept() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, CUT);
    prepare(&ana).await;
    let left = leave(&ana).await;
    assert!(matches!(left, Ok(Delivered::Refused(_))), "{left:?}");
    assert!(bia.link.arrivals().await.unwrap().is_empty());
    assert!(bia.has_no_parcels());
}

#[tokio::test]
async fn without_the_other_app_open_nothing_is_left() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    prepare(&ana).await;
    bia.link.pause().await.await.unwrap();
    assert!(leave(&ana).await.is_err());
    bia.link.resume().await.unwrap();
    ana.only_knows(bia.address());
    // Without the copy, there is nothing to leave.
    ana.play(WORLD, "three");
    assert_eq!(leave(&ana).await, Ok(Delivered::NotReady));
}

#[tokio::test]
async fn unpairing_forgets_what_was_left() {
    let (ana, bia) = delivered().await;
    bia.link.forget().unwrap();
    assert!(bia.link.arrivals().await.unwrap().is_empty());
    let left = std::fs::read_dir(bia.root.join("arrived")).unwrap();
    assert_eq!(left.count(), 0);
    ana.link.resume().await.unwrap();
    ana.pair_with(&bia).await;
    assert!(bia.link.arrivals().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_phone_without_a_pair_has_nowhere_to_go() {
    let alone = Handset::new("Ana");
    for folder in ["private", "no"] {
        let courier = Courier::open(&alone.root.join(folder), "Ana");
        assert!(courier.unwrap().is_none());
    }
    let (ana, _bia) = synced_pair().await;
    let courier = Courier::open(&ana.root.join("private"), "Ana");
    let courier = courier.unwrap().unwrap();
    assert!(courier.is_synced(WORLD, "print-one"));
    assert!(!courier.is_synced(WORLD, "print-two") && !courier.is_synced(FARM, "print-one"));
}

/// Everything decided, with this answer to the only question, if there is one.
async fn sync(leader: &Handset, other: &Handset, answer: Direction) {
    leader.only_knows(other.address());
    let plan = leader.link.compare().await.unwrap();
    let choices = match super::verdict(&plan) {
        Verdict::Ask(_) => vec![Choice {
            save_id: WORLD.into(),
            direction: answer,
        }],
        _ => vec![],
    };
    let report = leader.link.sync(&plan.id, &choices).await.unwrap();
    assert_eq!(report.copied[0].failure, None);
}

#[tokio::test]
async fn a_version_that_a_sync_went_past_is_not_offered() {
    let (ana, bia) = delivered().await;
    ana.link.resume().await.unwrap();
    ana.play(WORLD, "three");
    sync(&ana, &bia, Direction::Send).await;
    assert_eq!(bia.save(WORLD).as_deref(), Some("three"));
    assert_eq!(bia.link.arrivals().await.unwrap(), []);
}

#[tokio::test]
async fn a_version_refused_in_a_conflict_is_not_offered() {
    let (ana, bia) = delivered().await;
    ana.link.resume().await.unwrap();
    bia.play(WORLD, "mine");
    sync(&ana, &bia, Direction::Receive).await;
    assert_eq!(ana.save(WORLD).as_deref(), Some("mine"));
    assert_eq!(bia.link.arrivals().await.unwrap(), []);
}
