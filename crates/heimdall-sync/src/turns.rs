//! One sync at a time between the two phones, even when both people tap at once.
//!
//! A phone that starts a sync first asks for its own turn and then for the
//! other's. When both ask at the same moment, the one with the higher key goes
//! first, and the other serves it before going on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use tokio::sync::{Mutex, OwnedMutexGuard, watch};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Holder {
    Nobody,
    /// This phone wants to start and does not have the other's turn yet.
    Asking,
    Local,
    Remote(u64),
}

pub struct Turns {
    holder: watch::Sender<Holder>,
    /// Number of the last session that asked for a turn. An older one is a
    /// connection that fell without this phone noticing.
    newest: watch::Sender<u64>,
    next: AtomicU64,
    one_local: Arc<Mutex<()>>,
    is_local_waiting: AtomicBool,
}

impl Turns {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            holder: watch::Sender::new(Holder::Nobody),
            newest: watch::Sender::new(0),
            next: AtomicU64::new(1),
            one_local: Arc::default(),
            is_local_waiting: AtomicBool::new(false),
        })
    }

    pub async fn ask(self: &Arc<Self>) -> LocalTurn {
        let only = self.one_local.clone().lock_owned().await;
        self.is_local_waiting.store(true, Ordering::Relaxed);
        // From here on, dropping it undoes whatever was reached.
        let turn = LocalTurn {
            turns: self.clone(),
            _only: only,
        };
        self.take(Holder::Asking, |holder| holder == Holder::Nobody)
            .await;
        turn
    }

    /// Serves the other phone. `is_senior`: its key is the higher one.
    pub async fn admit(self: &Arc<Self>, number: u64, is_senior: bool) -> RemoteTurn {
        self.take(Holder::Remote(number), |holder| match holder {
            Holder::Nobody => true,
            Holder::Asking => is_senior,
            Holder::Local | Holder::Remote(_) => false,
        })
        .await;
        RemoteTurn {
            turns: self.clone(),
            number,
        }
    }

    /// Ends the older sessions of the other phone, which starts one at a time.
    pub fn arrive(&self) -> u64 {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        self.newest
            .send_modify(|newest| *newest = number.max(*newest));
        number
    }

    pub async fn superseded(&self, number: u64) {
        // The sender lives in `self`.
        self.newest
            .subscribe()
            .wait_for(|newest| *newest > number)
            .await
            .ok();
    }

    pub fn is_local_waiting(&self) -> bool {
        self.is_local_waiting.load(Ordering::Relaxed)
    }

    pub fn stop_waiting(&self) {
        self.is_local_waiting.store(false, Ordering::Relaxed);
    }

    async fn take(&self, new: Holder, can_take: impl Fn(Holder) -> bool) {
        let mut changes = self.holder.subscribe();
        loop {
            let is_taken = self.holder.send_if_modified(|holder| {
                let can_take = can_take(*holder);
                if can_take {
                    *holder = new;
                }
                can_take
            });
            if is_taken {
                return;
            }
            // The sender lives in `self`.
            changes.wait_for(|holder| can_take(*holder)).await.ok();
        }
    }

    fn free(&self, is_mine: impl Fn(Holder) -> bool) {
        self.holder.send_if_modified(|holder| {
            let is_mine = is_mine(*holder);
            if is_mine {
                *holder = Holder::Nobody;
            }
            is_mine
        });
    }
}

pub struct LocalTurn {
    turns: Arc<Turns>,
    _only: OwnedMutexGuard<()>,
}

impl LocalTurn {
    /// To be called once the other phone gave its turn. Waits if this one gave
    /// its own to the other in the meantime.
    pub async fn confirm(&self) {
        self.turns
            .take(Holder::Local, |holder| {
                matches!(holder, Holder::Nobody | Holder::Asking)
            })
            .await;
        self.turns.is_local_waiting.store(false, Ordering::Relaxed);
    }
}

impl Drop for LocalTurn {
    fn drop(&mut self) {
        self.turns.is_local_waiting.store(false, Ordering::Relaxed);
        self.turns
            .free(|holder| matches!(holder, Holder::Asking | Holder::Local));
    }
}

pub struct RemoteTurn {
    turns: Arc<Turns>,
    number: u64,
}

impl Drop for RemoteTurn {
    fn drop(&mut self) {
        let mine = Holder::Remote(self.number);
        self.turns.free(|holder| holder == mine);
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::task::Poll;

    use super::*;

    async fn is_waiting(future: impl Future) -> bool {
        let mut future = pin!(future);
        std::future::poll_fn(|context| Poll::Ready(future.as_mut().poll(context).is_pending()))
            .await
    }

    #[tokio::test]
    async fn the_senior_phone_goes_first_when_both_ask() {
        let turns = Turns::new();
        let local = turns.ask().await;
        let first = turns.arrive();
        assert!(is_waiting(turns.admit(first, false)).await);
        let remote = turns.admit(first, true).await;
        assert!(is_waiting(local.confirm()).await);
        assert!(turns.is_local_waiting());
        drop(remote);
        local.confirm().await;
        assert!(!turns.is_local_waiting());
        assert!(is_waiting(turns.admit(first, true)).await);
        drop(local);
        turns.admit(first, false).await;
    }

    #[tokio::test]
    async fn giving_up_does_not_take_the_turn_from_the_other() {
        let turns = Turns::new();
        let local = turns.ask().await;
        let remote = turns.admit(turns.arrive(), true).await;
        drop(local);
        assert!(is_waiting(turns.ask()).await);
        drop(remote);
        turns.ask().await;
    }

    #[tokio::test]
    async fn a_new_session_ends_the_older_ones() {
        let turns = Turns::new();
        let old = turns.arrive();
        assert!(is_waiting(turns.superseded(old)).await);
        let new = turns.arrive();
        turns.superseded(old).await;
        assert!(is_waiting(turns.superseded(new)).await);
    }
}
