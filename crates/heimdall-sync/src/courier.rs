//! Leaves new versions on the other phone while the app of this one is closed. Has
//! nothing of [`crate::Link`], which may be alive in the same process: it reads what the
//! app stored and changes none of it.

use std::path::Path;

use heimdall_types::Version;

use crate::Result;
use crate::inner::Limits;
use crate::ledger::Ledger;
use crate::messages;
use crate::parcel::{Outgoing, Staged, in_background};
use crate::reach::{Target, introduce, reach};
use crate::ready::Ready;
use crate::secure::{Connection, Fault, Wire};
use crate::store::{Identity, Paired, Store};
use crate::wire::{Answer, Ask, Delivery, Hello, clean_message, clean_name};

/// What this phone needs to go to the other one.
pub struct Courier {
    identity: Identity,
    paired: Paired,
    ledger: Ledger,
    limits: Limits,
    name: String,
}

/// The other phone, reached.
pub struct Visit<'a> {
    courier: &'a Courier,
    connection: Connection,
    /// What the other phone said of itself.
    there: Hello,
}

/// What became of one version.
#[derive(Debug, PartialEq)]
pub enum Delivered {
    /// It is there, waiting for the person, or was no news.
    Done,
    /// The other phone does not want it, and would not later.
    Refused(String),
    /// The other phone could not keep it now.
    Later(String),
    /// This phone no longer has the copy.
    NotReady,
}

impl Courier {
    /// `name` is how this phone introduces itself. `None` without a pair.
    pub fn open(private: &Path, name: &str) -> Result<Option<Self>> {
        if !private.is_dir() {
            return Ok(None);
        }
        let store = Store::open(private.to_owned())?;
        let Some(paired) = store.paired()? else {
            return Ok(None);
        };
        let ledger = Ledger::open(&store)?;
        Ok(Some(Self {
            identity: store.identity()?,
            paired,
            ledger,
            limits: Limits::default(),
            name: clean_name(name),
        }))
    }

    pub fn peer(&self) -> String {
        self.paired.peer().id
    }

    /// Whether the other phone had this version: both did the last time they met, or it
    /// came from there.
    pub fn is_known(&self, save_id: &str, fingerprint: &str) -> bool {
        let peer = self.peer();
        let record = self.ledger.records(&peer).remove(save_id);
        record.is_some_and(|record| record.fingerprint == fingerprint)
            || self.ledger.came(&peer, save_id) == Some(fingerprint)
    }

    /// Only where it was last seen, which each sync renews. Fails while the app of the
    /// other phone is closed.
    pub async fn visit(&self) -> Result<Visit<'_>> {
        let target = Target {
            key: self.paired.key,
            secret: None,
            addresses: self.paired.addresses.clone(),
        };
        let nowhere = async { Ok(Vec::new()) };
        let reached = reach(&self.identity, &self.limits, target, nowhere).await;
        let (mut connection, _) = reached.map_err(|error| format!("{error:?}"))?;
        let hello = Hello::new(&self.name, 0);
        let there = introduce(&mut connection, &hello)
            .await
            .map_err(|fault| fault.message())??;
        Ok(Visit {
            courier: self,
            connection,
            there,
        })
    }
}

impl Visit<'_> {
    /// Sends the copy that `ready` has of `version`. An error is the end of the visit.
    pub async fn leave(&mut self, ready: &Ready, version: &Version) -> Result<Delivered> {
        let sent = self.send(ready, version).await;
        sent.map_err(|fault| fault.message().into())
    }

    async fn send(&mut self, ready: &Ready, version: &Version) -> Wire<Delivered> {
        let Some(fingerprint) = version.fingerprint.clone() else {
            return Ok(Delivered::NotReady);
        };
        if !self.there.knows(version.save.game) {
            return Ok(Delivered::Refused(messages::OUTDATED_FOR_GAME.into()));
        }
        let (ready, id) = (ready.clone(), version.save.id.clone());
        let find = in_background(move || Ok(ready.find(&id, &fingerprint)));
        let Ok(Some(files)) = find.await else {
            return Ok(Delivered::NotReady);
        };
        let Ok(outgoing) = Outgoing::prepare(Staged::made_ahead(files)).await else {
            return Ok(Delivered::NotReady);
        };
        let courier = self.courier;
        let delivery = Delivery {
            version: version.clone(),
            record: courier
                .ledger
                .records(&courier.peer())
                .remove(&version.save.id),
            files: outgoing.infos(),
        };
        let connection = &mut self.connection;
        connection.send(&Ask::Deliver(delivery)).await?;
        let patience = self.courier.limits.patience();
        match connection.receive_within(patience).await? {
            Answer::Ready { bases } if bases.is_empty() => {}
            answer => return ended(answer),
        }
        let mut sent = outgoing.send(connection, Some(&[]), |_| ()).await?;
        let mut answer = connection.receive_within(patience).await?;
        if matches!(answer, Answer::Again) {
            sent = outgoing.send(connection, None, |_| ()).await?;
            answer = connection.receive_within(patience).await?;
        }
        if let Err(message) = sent {
            eprintln!("save made ready: {message}");
            return Ok(Delivered::NotReady);
        }
        ended(answer)
    }
}

fn ended(answer: Answer) -> Wire<Delivered> {
    match answer {
        Answer::Done => Ok(Delivered::Done),
        Answer::Later(message) => Ok(Delivered::Later(clean_message(&message))),
        Answer::Refused(message) => Ok(Delivered::Refused(clean_message(&message))),
        _ => Err(Fault::Garbled("answer to a delivery")),
    }
}
