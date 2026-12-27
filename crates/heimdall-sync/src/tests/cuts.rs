//! The connection falls at every point of a sync, and doing it again fixes it.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use heimdall_types::{Conflict, Direction, Verdict};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use super::phone::{Handset, WORLD};
use super::{synced_pair, verdict};

/// Passes bytes along until `budget` ends, and then drops every connection.
pub struct Wire {
    pub address: SocketAddr,
    pub budget: Arc<AtomicU64>,
    task: JoinHandle<()>,
}

pub const ENDLESS: u64 = u64::MAX / 2;

impl Wire {
    pub async fn to(target: SocketAddr, budget: u64) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let budget = Arc::new(AtomicU64::new(budget));
        let left = budget.clone();
        let task = tokio::spawn(async move {
            loop {
                let (near, _) = listener.accept().await.unwrap();
                let far = TcpStream::connect(target).await.unwrap();
                let (near_in, near_out) = near.into_split();
                let (far_in, far_out) = far.into_split();
                let left = left.clone();
                tokio::spawn(async move {
                    // Either ending closes both.
                    tokio::select! {
                        () = pass(near_in, far_out, &left) => {}
                        () = pass(far_in, near_out, &left) => {}
                    }
                });
            }
        });
        Self {
            address,
            budget,
            task,
        }
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn pass(mut from: OwnedReadHalf, mut to: OwnedWriteHalf, left: &AtomicU64) {
    let mut buffer = [0; 1024];
    while let Ok(length @ 1..) = from.read(&mut buffer).await {
        let take = |left: u64| Some(left.saturating_sub(length as u64));
        let before = left
            .try_update(Ordering::Relaxed, Ordering::Relaxed, take)
            .unwrap();
        let allowed = before.min(length as u64) as usize;
        if to.write_all(&buffer[..allowed]).await.is_err() || allowed < length {
            return;
        }
    }
}

/// Bia changed a synced save, or Ana did, and Ana leads the sync over a wire
/// that is cut after `budget` bytes. Returns the bytes used.
async fn cut_sync(direction: Direction, budget: u64) -> (Handset, Handset, u64) {
    let (ana, bia) = synced_pair().await;
    for phone in [&ana, &bia] {
        phone.with(|android| android.has_small_files = true);
    }
    match direction {
        Direction::Send => ana.play(WORLD, "two"),
        Direction::Receive => bia.play(WORLD, "two"),
    }
    let wire = Wire::to(bia.address(), budget).await;
    ana.only_knows(wire.address);
    if let Ok(plan) = ana.link.compare().await {
        ana.link.sync(&plan.id, &[]).await.ok();
    }
    let used = budget - wire.budget.load(Ordering::Relaxed);
    for phone in [&ana, &bia] {
        phone.settle().await;
    }
    ana.only_knows(bia.address());
    (ana, bia, used)
}

/// Cuts all along the sync, and closer together at the end, where each phone
/// may already have finished without the other knowing.
async fn for_each_cut(direction: Direction, check: impl AsyncFn(Handset, Handset, u64)) {
    const ALONG: u64 = 8;
    const END: u64 = 120;
    let (_, _, whole) = cut_sync(direction, ENDLESS).await;
    let along = (0..ALONG).map(|point| whole * point / ALONG);
    let end = (1..=END).step_by(14).map(|left| whole - left);
    for budget in along.chain(end) {
        let (ana, bia, _) = cut_sync(direction, budget).await;
        check(ana, bia, budget).await;
    }
}

#[tokio::test]
async fn repeating_after_a_cut_finishes_the_sync() {
    for direction in [Direction::Send, Direction::Receive] {
        for_each_cut(direction, async |ana, bia, cut| {
            let plan = ana.link.compare().await.unwrap();
            let verdict = verdict(&plan);
            assert!(
                matches!(verdict, Verdict::Same | Verdict::Go(_)),
                "{verdict:?} after a cut at {cut}"
            );
            let report = ana.link.sync(&plan.id, &[]).await.unwrap();
            assert!(report.copied.iter().all(|copied| copied.failure.is_none()));
            for phone in [&ana, &bia] {
                assert_eq!(phone.save(WORLD).as_deref(), Some("two"), "cut at {cut}");
                assert!(phone.has_no_parcels(), "cut at {cut}");
                assert!(phone.with(|a| a.backups.len()) <= 1, "cut at {cut}");
            }
        })
        .await;
    }
}

/// The hard case: one phone recorded the sync, the other did not, and someone
/// plays before they talk again.
#[tokio::test]
async fn playing_after_a_cut_never_makes_up_a_conflict() {
    for direction in [Direction::Send, Direction::Receive] {
        for_each_cut(direction, async |ana, bia, cut| {
            let (source, destination) = match direction {
                Direction::Send => (&ana, &bia),
                Direction::Receive => (&bia, &ana),
            };
            source.play(WORLD, "three");
            let plan = ana.link.compare().await.unwrap();
            assert_eq!(verdict(&plan), Verdict::Go(direction), "cut at {cut}");

            // The other way around, it is only a conflict if nothing arrived.
            source.play(WORLD, "two");
            let arrived = destination.save(WORLD).as_deref() == Some("two");
            destination.play(WORLD, "three");
            let plan = ana.link.compare().await.unwrap();
            let expected = match (arrived, direction) {
                (false, _) => Verdict::Ask(Conflict::BothChanged),
                (true, Direction::Send) => Verdict::Go(Direction::Receive),
                (true, Direction::Receive) => Verdict::Go(Direction::Send),
            };
            assert_eq!(verdict(&plan), expected, "cut at {cut}");
        })
        .await;
    }
}

#[tokio::test]
async fn an_app_that_dies_after_the_install_finds_out_on_its_own() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    bia.with(|b| b.loses_reply = true);
    let plan = ana.link.compare().await.unwrap();
    let report = ana.link.sync(&plan.id, &[]).await.unwrap();
    assert!(report.copied[0].failure.is_some());

    let _bia = bia.restart().await;
    ana.play(WORLD, "three");
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Go(Direction::Send));
}
