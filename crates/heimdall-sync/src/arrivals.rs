//! Versions that the other phone left here while nobody was looking. They wait in the
//! private folder of the app until the person says what to do with each.

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use heimdall_types::{Arrival, Catalog, Copied, Direction, Verdict};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use crate::inner::{Inner, Install};
use crate::ledger::{Record, Records, merge, next_round};
use crate::parcel::{Bases, Incoming, Unreceived, in_background};
use crate::secure::{Connection, Wire};
use crate::view::View;
use crate::wire::{Answer, Delivery, check_delivery};
use crate::{MAX_KEPT, Phone, Result, messages, plan};

const FILE: &str = "arrived.json";
/// More than anyone plays between two visits to the app.
const MAX_WAITING: usize = 50;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Waiting {
    /// The phone that left them.
    peer: String,
    saves: BTreeMap<String, Left>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Left {
    version: heimdall_types::Version,
    fingerprint: String,
    /// Of its files.
    size: u64,
    /// What both had in common, as far as the other phone knows.
    record: Option<Record>,
}

impl Left {
    /// What it takes, as it is and compressed.
    fn room(&self) -> u64 {
        2 * self.size
    }
}

impl<P: Phone> Inner<P> {
    /// Of the phone that is still the paired one, and whole.
    fn waiting(&self, peer: &str) -> Result<Waiting> {
        let mut waiting: Waiting = self.store.read_or_default(FILE)?;
        if waiting.peer != peer {
            waiting = Waiting {
                peer: peer.into(),
                saves: BTreeMap::new(),
            };
        }
        let is_whole = |id: &String, left: &mut Left| self.arrived.holds(id, &left.fingerprint);
        waiting.saves.retain(is_whole);
        Ok(waiting)
    }

    /// The list goes last when one is added, and first when one is removed. Either way,
    /// whatever a killed app leaves halfway counts as nothing.
    fn keep_waiting(&self, waiting: &Waiting) -> Result<()> {
        self.store.write(FILE, waiting)?;
        let is_listed = |id: &str| waiting.saves.contains_key(id);
        self.arrived.retain(is_listed).map_err(|error| {
            eprintln!("arrived: {error}");
            messages::NOT_SAVED.into()
        })
    }

    pub fn forget_arrivals(&self) {
        if let Err(message) = self.keep_waiting(&Waiting::default()) {
            eprintln!("{message}");
        }
    }

    /// Receives a version and leaves it waiting. The inner error is for the other phone.
    /// Nothing here gets near the games.
    pub async fn take_delivery(
        self: &Arc<Self>,
        connection: &mut Connection,
        peer: &str,
        delivery: Delivery,
    ) -> Wire<Result<()>> {
        let fingerprint = check_delivery(&delivery)?.to_owned();
        let Delivery {
            version,
            record,
            files,
        } = delivery;
        let save_id = version.save.id.clone();
        let left = Left {
            version,
            fingerprint,
            size: files.iter().map(|file| file.size).sum(),
            record,
        };

        // One at a time: they share what is on the disk.
        let guard = self.delivering.clone().lock_owned().await;
        let records = match self.with_ledger(peer, |ledger, _| Ok(ledger.records(peer))) {
            Ok(records) => records,
            Err(message) => return Ok(Err(message)),
        };
        let mut waiting = match self.waiting(peer) {
            Ok(waiting) => waiting,
            Err(message) => return Ok(Err(message)),
        };
        let is_known = |known: Option<&String>| known == Some(&left.fingerprint);
        if is_known(records.get(&save_id).map(|record| &record.fingerprint))
            || is_known(waiting.saves.get(&save_id).map(|left| &left.fingerprint))
        {
            return Ok(Ok(()));
        }
        let others = waiting.saves.iter().filter(|(id, _)| **id != save_id);
        let (count, taken) = others.fold((0, 0), |(count, taken), (_, left)| {
            (count + 1, taken + left.room())
        });
        if count >= MAX_WAITING || taken + left.room() > MAX_KEPT {
            return Ok(Err(messages::NO_ROOM.into()));
        }

        let incoming = match Incoming::create(&self.folders.inbox, files) {
            Ok(incoming) => incoming,
            Err(message) => return Ok(Err(message)),
        };
        connection.send(&Answer::Ready { bases: vec![] }).await?;
        let mut received = self
            .receive_quietly(connection, &incoming, Some(Bases::default()), &save_id)
            .await?;
        if received == Err(Unreceived::Unverified) {
            connection.send(&Answer::Again).await?;
            received = self
                .receive_quietly(connection, &incoming, None, &save_id)
                .await?;
        }
        match received {
            Ok(()) => {}
            Err(Unreceived::Aborted) => return Ok(Err(messages::NOT_SENT.into())),
            Err(Unreceived::Unverified) => return Ok(Err(messages::NOT_WHOLE.into())),
            Err(Unreceived::Failed(message)) => return Ok(Err(message)),
        }

        let inner = self.clone();
        let peer = peer.to_owned();
        // Goes on to the end even if the connection falls.
        let keep = move || {
            let _guard = guard;
            let kept = inner
                .arrived
                .keep(incoming.path(), &save_id, &left.fingerprint);
            // The pairing may have ended meanwhile.
            let is_paired = inner.paired().is_some_and(|known| known.peer().id == peer);
            waiting.saves.insert(save_id, left);
            Ok(match kept {
                Ok(()) if is_paired => inner.keep_waiting(&waiting),
                Ok(()) => {
                    inner.forget_arrivals();
                    Err(messages::NOT_PAIRED.into())
                }
                Err(error) => {
                    eprintln!("arrived: {error}");
                    Err(messages::NOT_RECEIVED.into())
                }
            })
        };
        let kept = in_background(keep).await.unwrap_or_else(|error| {
            eprintln!("arrived: {error}");
            Err(messages::NOT_RECEIVED.into())
        });
        if kept.is_ok() {
            self.phone.arrived();
        }
        Ok(kept)
    }

    /// As any other save, but with nothing on the screen.
    async fn receive_quietly(
        &self,
        connection: &mut Connection,
        incoming: &Incoming,
        bases: Option<Bases>,
        save_id: &str,
    ) -> Wire<std::result::Result<(), Unreceived>> {
        let may_ask_again = bases.is_some();
        let received = incoming.receive(connection, bases, |_| ()).await?;
        if received.is_err() {
            return Ok(received);
        }
        let check = timeout(self.limits.check, self.phone.check(save_id, &incoming.id));
        Ok(match check.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) if may_ask_again => Err(Unreceived::Unverified),
            Ok(Err(message)) => Err(Unreceived::Failed(message)),
            Err(_) => Err(Unreceived::Failed(messages::TOO_SLOW.into())),
        })
    }

    /// What waits for the person, compared with what this phone has now by the rules of
    /// any sync. Whatever is no longer news is forgotten.
    pub async fn arrivals(&self) -> Result<Vec<Arrival>> {
        let Some(peer) = self.paired().map(|paired| paired.peer().id) else {
            return Ok(Vec::new());
        };
        let waiting = {
            let _guard = self.delivering.lock().await;
            self.waiting(&peer)?.saves
        };
        if waiting.is_empty() {
            return Ok(Vec::new());
        }
        // Without settling what was cut short, which takes the turn.
        let here = View::new(self.catalog().await?);
        let mine = self.with_ledger(&peer, |ledger, _| Ok(ledger.records(&peer)))?;
        let theirs = records_of(&waiting);
        let there = View::new(Catalog {
            versions: waiting.values().map(|left| left.version.clone()).collect(),
            ..Catalog::default()
        });
        let mut old = Vec::new();
        let mut arrivals = Vec::new();
        for comparison in plan::compare(&here, &there, &merge(&mine, &theirs)) {
            let Some(left) = waiting.get(&comparison.save_id) else {
                continue;
            };
            let is_base = mine
                .get(&comparison.save_id)
                .is_some_and(|record| record.fingerprint == left.fingerprint);
            if is_base || comparison.verdict == Verdict::Same {
                old.push((comparison.save_id, left.fingerprint.clone()));
                continue;
            }
            let is_usable = matches!(
                comparison.verdict,
                Verdict::Go(Direction::Receive) | Verdict::Ask(_)
            );
            // Stays for when this phone can say what it has.
            if is_usable {
                let version = here.version(&comparison.save_id);
                arrivals.push(Arrival {
                    fingerprint: left.fingerprint.clone(),
                    expected: version.and_then(|version| version.fingerprint.clone()),
                    comparison,
                });
            }
        }
        for (save_id, fingerprint) in old {
            self.drop_arrival(&save_id, &fingerprint).await?;
        }
        Ok(arrivals)
    }

    /// Forgets it, unless a newer one came in its place.
    pub async fn drop_arrival(&self, save_id: &str, fingerprint: &str) -> Result<()> {
        let _guard = self.delivering.lock().await;
        let Some(peer) = self.paired().map(|paired| paired.peer().id) else {
            return Ok(());
        };
        let mut waiting = self.waiting(&peer)?;
        let is_it = |left: &Left| left.fingerprint == fingerprint;
        if waiting.saves.get(save_id).is_some_and(is_it) {
            waiting.saves.remove(save_id);
            self.keep_waiting(&waiting)?;
        }
        Ok(())
    }

    /// Puts it in place, as the person asked after seeing `arrival`. The version replaced
    /// becomes a backup, and anything that changed since is an error, as in any sync.
    pub async fn use_arrival(self: &Arc<Self>, arrival: &Arrival) -> Result<Copied> {
        let save_id = arrival.comparison.save_id.as_str();
        let turn = timeout(self.limits.turn, async {
            let turn = self.turns.ask().await;
            turn.confirm().await;
            turn
        });
        let turn = turn.await.map_err(|_| messages::BUSY)?;
        let peer = self.paired().ok_or(messages::NOT_PAIRED)?.peer().id;
        let waiting = {
            let _guard = self.delivering.lock().await;
            self.waiting(&peer)?.saves
        };
        let left = waiting
            .get(save_id)
            .filter(|left| left.fingerprint == arrival.fingerprint)
            .ok_or(messages::NO_LONGER_HERE)?;
        let arrived = self.arrived.clone();
        let (id, print) = (save_id.to_owned(), left.fingerprint.clone());
        let inbox = self.folders.inbox.clone();
        let put = in_background(move || {
            let files = arrived.find(&id, &print).ok_or(io::ErrorKind::NotFound)?;
            Incoming::copy_of(&inbox, &files)
        });
        let incoming = put.await.map_err(|error| {
            eprintln!("{save_id}: arrived: {error}");
            messages::NOT_RECEIVED
        })?;

        let mine = self.with_ledger(&peer, |ledger, _| Ok(ledger.records(&peer)))?;
        let record = Record {
            fingerprint: left.fingerprint.clone(),
            round: next_round(&mine, &records_of(&waiting), save_id),
        };
        let install = Install {
            peer,
            save_id: save_id.into(),
            expected: arrival.expected.clone(),
            record,
            incoming,
        };
        // Checks everything again, and does not count on anyone waiting for it.
        let installed = self.install(install, turn).await;
        if installed.failure.is_none()
            && let Err(message) = self.drop_arrival(save_id, &arrival.fingerprint).await
        {
            // The next look finds that it is already in place.
            eprintln!("{save_id}: {message}");
        }
        Ok(Copied {
            save_id: save_id.into(),
            direction: Direction::Receive,
            failure: installed.failure,
            replaced: installed.replaced,
        })
    }
}

fn records_of(waiting: &BTreeMap<String, Left>) -> Records {
    let known = waiting
        .iter()
        .filter_map(|(id, left)| Some((id.clone(), left.record.clone()?)));
    known.collect()
}
