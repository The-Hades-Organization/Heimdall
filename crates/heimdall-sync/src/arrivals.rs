//! Versions that the other phone left here while nobody was looking. They wait in the
//! private folder of the app until the person says what to do with each.

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use heimdall_types::{Arrival, Catalog, Conflict, Copied, Direction, Verdict};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use crate::inner::{Inner, Install, lock};
use crate::ledger::{Record, Records, merge, next_round};
use crate::parcel::{Bases, Incoming, Unreceived, in_background};
use crate::secure::{Connection, Fault, Wire};
use crate::turns::LocalTurn;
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
    /// The same, as far as this one knew when it came. Once that changes, a sync decided
    /// about this save, and what waits is from before.
    #[serde(default)]
    known: Option<Record>,
    /// What `known` becomes if an install cut short before it came turns out done, which
    /// decides nothing about it.
    #[serde(default)]
    closing: Option<Record>,
}

/// Why a version was not kept, for the other phone.
pub enum Declined {
    /// It may work another time.
    Later(String),
    Never(String),
}

impl Left {
    /// What it takes, as it is and compressed.
    fn room(&self) -> u64 {
        2 * self.size
    }

    /// Whether no sync decided about the save since it came.
    fn is_current(&self, known: Option<&Record>) -> bool {
        known == self.known.as_ref() || (known.is_some() && known == self.closing.as_ref())
    }

    /// Whether the sender knew of the last time that both had the same: if this phone
    /// knows of a later one, nothing says that the version came after it.
    fn is_after(&self, known: Option<&Record>) -> bool {
        known.is_none_or(|known| {
            let record = self.record.as_ref();
            record.is_some_and(|record| record.round >= known.round)
        })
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
        let _guard = lock(&self.waiting);
        if let Err(message) = self.keep_waiting(&Waiting::default()) {
            eprintln!("{message}");
        }
    }

    fn record_of(&self, peer: &str, save_id: &str) -> Result<Option<Record>> {
        self.with_ledger(peer, |ledger, _| Ok(ledger.records(peer).remove(save_id)))
    }

    /// Receives a version and leaves it waiting. The inner error is for the other phone.
    /// Nothing here gets near the games, nor holds what a person may be waiting for.
    pub async fn take_delivery(
        self: &Arc<Self>,
        connection: &mut Connection,
        peer: &str,
        delivery: Delivery,
    ) -> Wire<std::result::Result<(), Declined>> {
        let fingerprint = check_delivery(&delivery)?.to_owned();
        let Delivery {
            version,
            record,
            files,
        } = delivery;
        let save_id = version.save.id.clone();
        let pairing = self.pairings.load(Ordering::Relaxed);
        // One at a time. What holds it has a limit too.
        let one = timeout(self.limits.reply, self.receiving.clone().lock_owned());
        let Ok(one) = one.await else {
            return Ok(Err(Declined::Later(messages::BUSY.into())));
        };
        let known = self.with_ledger(peer, |ledger, _| {
            let known = ledger.records(peer).remove(&save_id);
            Ok((known, ledger.closing(peer, &save_id)))
        });
        let (known, closing) = match known {
            Ok(known) => known,
            Err(message) => return Ok(Err(Declined::Later(message))),
        };
        let left = Left {
            version,
            fingerprint,
            size: files.iter().map(|file| file.size).sum(),
            record,
            known,
            closing,
        };
        if left.room() > MAX_KEPT {
            return Ok(Err(Declined::Never(messages::TOO_BIG.into())));
        }
        let is_known = |known: &Record| known.fingerprint == left.fingerprint;
        if left.known.as_ref().is_some_and(is_known) {
            return Ok(Ok(()));
        }
        match self.find_room(peer, &save_id, &left) {
            Ok(Room::Taken) => return Ok(Ok(())),
            Ok(Room::Enough) => {}
            Err(message) => return Ok(Err(Declined::Later(message))),
        }

        let incoming = match Incoming::create(&self.folders.inbox, files) {
            Ok(incoming) => incoming,
            Err(message) => return Ok(Err(Declined::Later(message))),
        };
        let received = self.receive_quietly(connection, &incoming, &save_id);
        // Past it, whatever was said is halfway, and only hanging up makes sense.
        let received = timeout(self.limits.delivery, received);
        if let Err(declined) = received.await.map_err(|_| Fault::Lost)?? {
            return Ok(Err(declined));
        }

        let inner = self.clone();
        let peer = peer.to_owned();
        // Goes on to the end even if the connection falls.
        let keep = move || {
            let _one = one;
            Ok(inner.keep_delivery(&incoming, (&peer, pairing), save_id, left))
        };
        let kept = in_background(keep).await.unwrap_or_else(|error| {
            eprintln!("arrived: {error}");
            Err(messages::NOT_RECEIVED.into())
        });
        if kept.is_ok() {
            self.phone.arrived();
        }
        Ok(kept.map_err(Declined::Later))
    }

    fn find_room(&self, peer: &str, save_id: &str, left: &Left) -> Result<Room> {
        let _guard = lock(&self.waiting);
        let mut waiting = self.waiting(peer)?;
        let before = waiting.saves.remove(save_id);
        if before.is_some_and(|before| before.fingerprint == left.fingerprint) {
            return Ok(Room::Taken);
        }
        let taken: u64 = waiting.saves.values().map(Left::room).sum();
        if waiting.saves.len() >= MAX_WAITING || taken + left.room() > MAX_KEPT {
            return Err(messages::NO_ROOM.into());
        }
        Ok(Room::Enough)
    }

    /// Puts what came on the list, if nothing changed while it was coming.
    fn keep_delivery(
        &self,
        incoming: &Incoming,
        (peer, pairing): (&str, u64),
        save_id: String,
        left: Left,
    ) -> Result<()> {
        // Unpairing waits for this, and then deletes it.
        let _guard = lock(&self.waiting);
        if self.pairings.load(Ordering::Relaxed) != pairing {
            return Err(messages::NOT_PAIRED.into());
        }
        if !left.is_current(self.record_of(peer, &save_id)?.as_ref()) {
            return Err(messages::CHANGED.into());
        }
        let mut waiting = self.waiting(peer)?;
        let kept = self
            .arrived
            .keep(incoming.path(), &save_id, &left.fingerprint);
        kept.map_err(|error| {
            eprintln!("arrived: {error}");
            messages::NOT_RECEIVED
        })?;
        waiting.saves.insert(save_id, left);
        self.keep_waiting(&waiting)
    }

    /// As any other save, but with nothing on the screen.
    async fn receive_quietly(
        &self,
        connection: &mut Connection,
        incoming: &Incoming,
        save_id: &str,
    ) -> Wire<std::result::Result<(), Declined>> {
        connection.send(&Answer::Ready { bases: vec![] }).await?;
        let mut bases = Some(Bases::default());
        loop {
            let may_ask_again = bases.is_some();
            let received = incoming.receive(connection, bases.take(), |_| ()).await?;
            let declined = match received {
                Ok(()) => {
                    let check = self.phone.check(save_id, &incoming.id);
                    match timeout(self.limits.check, check).await {
                        Ok(Ok(())) => return Ok(Ok(())),
                        // Also when the check itself could not be done.
                        Ok(Err(message)) => Declined::Later(message),
                        Err(_) => return Ok(Err(Declined::Later(messages::TOO_SLOW.into()))),
                    }
                }
                Err(Unreceived::Unverified) => Declined::Later(messages::NOT_WHOLE.into()),
                Err(Unreceived::Aborted) => {
                    return Ok(Err(Declined::Later(messages::NOT_SENT.into())));
                }
                Err(Unreceived::Failed(message)) => return Ok(Err(Declined::Later(message))),
            };
            if !may_ask_again {
                return Ok(Err(declined));
            }
            connection.send(&Answer::Again).await?;
        }
    }

    /// What waits for the person, compared with what this phone has now by the rules of
    /// any sync. Whatever is no longer news is forgotten.
    ///
    /// Only a version that surely came after the one here is to be received; any other is
    /// a question. One that cannot be used now is here too, to be discarded.
    pub async fn arrivals(&self) -> Result<Vec<Arrival>> {
        let mut arrivals = self.left_here().await?;
        for fetched in self.fetched_arrivals().await? {
            // Both ways brought the same.
            let is_same = |arrival: &Arrival| {
                arrival.fingerprint == fetched.fingerprint
                    && arrival.comparison.save_id == fetched.comparison.save_id
            };
            if !arrivals.iter().any(is_same) {
                arrivals.push(fetched);
            }
        }
        Ok(arrivals)
    }

    /// Those of the paired phone.
    async fn left_here(&self) -> Result<Vec<Arrival>> {
        let Some(peer) = self.paired().map(|paired| paired.peer().id) else {
            return Ok(Vec::new());
        };
        let waiting = self.list_waiting(&peer)?;
        if waiting.is_empty() {
            return Ok(Vec::new());
        }
        // Without settling what was cut short, which takes the turn.
        let here = View::new(self.catalog().await?);
        let mine = self.with_ledger(&peer, |ledger, _| Ok(ledger.records(&peer)))?;
        let there = View::new(Catalog {
            versions: waiting.values().map(|left| left.version.clone()).collect(),
            ..Catalog::default()
        });
        let mut old = Vec::new();
        let mut arrivals = Vec::new();
        for mut comparison in plan::compare(&here, &there, &merge(&mine, &records_of(&waiting))) {
            let Some(left) = waiting.get(&comparison.save_id) else {
                continue;
            };
            let known = mine.get(&comparison.save_id);
            if !left.is_current(known) || comparison.verdict == Verdict::Same {
                old.push((comparison.save_id, left.fingerprint.clone()));
                continue;
            }
            let is_in_doubt = match comparison.verdict {
                Verdict::Go(Direction::Receive) => {
                    comparison.here.is_some() && !left.is_after(known)
                }
                Verdict::Go(Direction::Send) => true,
                Verdict::Same | Verdict::Ask(_) | Verdict::Blocked(_) => false,
            };
            if is_in_doubt {
                comparison.verdict = Verdict::Ask(Conflict::NeverSynced);
            }
            let version = here.version(&comparison.save_id);
            arrivals.push(Arrival {
                from: None,
                fingerprint: left.fingerprint.clone(),
                expected: version.and_then(|version| version.fingerprint.clone()),
                comparison,
            });
        }
        for (save_id, fingerprint) in old {
            self.drop_left(&save_id, &fingerprint)?;
        }
        Ok(arrivals)
    }

    fn list_waiting(&self, peer: &str) -> Result<BTreeMap<String, Left>> {
        let _guard = lock(&self.waiting);
        Ok(self.waiting(peer)?.saves)
    }

    /// Forgets it, unless a newer one came in its place.
    pub fn drop_arrival(&self, save_id: &str, fingerprint: &str) -> Result<()> {
        self.drop_fetched(save_id, fingerprint)?;
        self.drop_left(save_id, fingerprint)
    }

    fn drop_left(&self, save_id: &str, fingerprint: &str) -> Result<()> {
        let _guard = lock(&self.waiting);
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

    pub async fn take_turn(&self) -> Result<LocalTurn> {
        let turn = timeout(self.limits.turn, async {
            let turn = self.turns.ask().await;
            turn.confirm().await;
            turn
        });
        turn.await.map_err(|_| messages::BUSY.into())
    }

    /// Puts it in place, as the person asked after seeing `arrival`. The version replaced
    /// becomes a backup, and anything that changed since is an error, as in any sync.
    pub async fn use_arrival(self: &Arc<Self>, arrival: &Arrival) -> Result<Copied> {
        let save_id = arrival.comparison.save_id.as_str();
        if matches!(arrival.comparison.verdict, Verdict::Blocked(_)) {
            return Err(messages::NOT_NOW.into());
        }
        if arrival.from.is_some() {
            return self.use_fetched(arrival).await;
        }
        let peer = self.paired().ok_or(messages::NOT_PAIRED)?.peer().id;
        // Before the turn, so that no sync waits for whatever holds the list.
        let mut waiting = self.list_waiting(&peer)?;
        let left = waiting
            .remove(save_id)
            .filter(|left| left.fingerprint == arrival.fingerprint)
            .ok_or(messages::NO_LONGER_HERE)?;
        let turn = self.take_turn().await?;
        let known = self.record_of(&peer, save_id)?;
        if !left.is_current(known.as_ref()) {
            // A sync decided about it in the meantime.
            return Err(messages::NO_LONGER_HERE.into());
        }
        let arrived = self.arrived.clone();
        let (id, print) = (save_id.to_owned(), left.fingerprint.clone());
        let inbox = self.folders.inbox.clone();
        let put = in_background(move || {
            let files = arrived.find(&id, &print).ok_or(io::ErrorKind::NotFound)?;
            Incoming::copy_of(&inbox, &files)
        });
        let incoming = put.await.map_err(|error| {
            eprintln!("arrived: copy: {error}");
            if error.kind() == io::ErrorKind::NotFound {
                messages::NO_LONGER_HERE
            } else {
                messages::NOT_RECEIVED
            }
        })?;

        let records = |record: Option<Record>| -> Records {
            record
                .map(|record| (save_id.to_owned(), record))
                .into_iter()
                .collect()
        };
        let (mine, theirs) = (records(known), records(left.record.clone()));
        let base = merge(&mine, &theirs).remove(save_id);
        let base = base.map(|record| record.fingerprint);
        let is_common = base == arrival.expected
            && (arrival.expected.is_none() || left.is_after(mine.get(save_id)));
        let record = Record {
            fingerprint: left.fingerprint.clone(),
            round: next_round(&mine, &theirs, save_id),
        };
        let install = Install {
            peer: Some(peer),
            follows: is_common,
            ancestors: Vec::new(),
            save_id: save_id.into(),
            expected: arrival.expected.clone(),
            record,
            is_common,
            incoming,
        };
        // Checks everything again, and does not count on anyone waiting for it.
        let installed = self.install(install, turn).await;
        if installed.failure.is_none()
            && let Err(message) = self.drop_left(save_id, &arrival.fingerprint)
        {
            // The next look finds that it is already in place.
            eprintln!("arrived: used, but still listed: {message}");
        }
        Ok(Copied {
            save_id: save_id.into(),
            direction: Direction::Receive,
            failure: installed.failure,
            replaced: installed.replaced,
        })
    }
}

enum Room {
    Enough,
    /// By this same version.
    Taken,
}

fn records_of(waiting: &BTreeMap<String, Left>) -> Records {
    let known = waiting
        .iter()
        .filter_map(|(id, left)| Some((id.clone(), left.record.clone()?)));
    known.collect()
}
