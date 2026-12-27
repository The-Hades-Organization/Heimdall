//! What the listening and the leading sides share.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use heimdall_types::{Catalog, Direction, LinkState, Parcel, Peer};
use tokio::sync::watch;
use tokio::time::timeout;

use crate::fetched::Past;
use crate::invitation::Invitations;
use crate::lead::Planned;
use crate::ledger::{Ledger, Record, Records};
use crate::parcel::{Bases, Incoming, Outgoing, Staged, Unreceived, in_background};
use crate::ready::Ready;
use crate::secure::{Connection, Wire};
use crate::store::{Identity, Paired, Store, id_of};
use crate::turns::Turns;
use crate::view::{Found, View};
use crate::wire::{Base, FileInfo, Hello, VERSION, clean_name};
use crate::{CALL_LIMIT, Folders, Phone, Result, messages, qr};

/// Addresses remembered for the paired phone.
const MAX_ADDRESSES: usize = 4;

/// How long to wait for each thing.
#[derive(Clone)]
pub struct Limits {
    pub invitation: Duration,
    /// For Android to look for the other phone or say something about this one.
    pub search: Duration,
    /// To open a connection, and again to agree on its keys.
    pub connect: Duration,
    /// For each frame to come or go.
    pub reply: Duration,
    /// For one call to the privileged process, which may copy a whole save.
    pub work: Duration,
    /// For this process to read a received save as a whole.
    pub check: Duration,
    /// For everything that a version left here takes to come.
    pub delivery: Duration,
    /// For a sync that is already going on.
    pub turn: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            invitation: Duration::from_secs(5 * 60),
            search: Duration::from_secs(12),
            connect: Duration::from_secs(5),
            reply: Duration::from_secs(20),
            work: CALL_LIMIT,
            check: Duration::from_secs(60),
            delivery: Duration::from_secs(3 * 60),
            turn: Duration::from_secs(2 * 60),
        }
    }
}

impl Limits {
    /// For the other phone to do its part of a copy: the check of what arrived, an
    /// install, the reading after it, and the answer.
    pub fn patience(&self) -> Duration {
        self.check + 2 * self.work + self.reply
    }
}

pub struct Inner<P> {
    pub phone: P,
    pub folders: Folders,
    ready: Ready,
    /// What the other phone left here. See [`crate::arrivals`].
    pub arrived: Ready,
    /// Held for as long as a version takes to come.
    pub receiving: Arc<tokio::sync::Mutex<()>>,
    /// Held to read or change the list of what waits, never while waiting for anyone.
    pub waiting: Mutex<()>,
    /// Counts the changes of pair.
    pub pairings: AtomicU64,
    pub limits: Limits,
    pub identity: Identity,
    pub store: Store,
    pub turns: Arc<Turns>,
    pub invitations: Invitations,
    pub plan: Mutex<Option<Planned>>,
    /// Counts the cancellations, so that each only ends what was under way.
    pub cancelled: watch::Sender<u64>,
    pub port: AtomicU16,
    paired: Mutex<Option<Paired>>,
    ledger: Mutex<Ledger>,
    /// What the versions in place came after. See [`crate::fetched`].
    pub past: Mutex<Past>,
    /// What was brought by the person from elsewhere.
    pub fetched: Ready,
    /// The other phone leads. This one may be waiting for its turn meanwhile.
    is_serving: Mutex<bool>,
}

/// What became of a parcel handed to the privileged process.
#[derive(Debug, Default, PartialEq)]
pub struct Installed {
    pub failure: Option<String>,
    /// Set even with a failure, if something was replaced.
    pub replaced: Option<String>,
}

impl Installed {
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            failure: Some(message.into()),
            replaced: None,
        }
    }
}

/// One save on its way in.
pub struct Install {
    /// The paired phone, when this says something of what both have.
    pub peer: Option<String>,
    pub save_id: String,
    pub expected: Option<String>,
    pub record: Record,
    /// Whether it is fair to say that both phones had this version, and that whatever
    /// the other one has now came after it.
    pub is_common: bool,
    /// Whether it surely came after the version in place.
    pub follows: bool,
    /// What else it came after.
    pub ancestors: Vec<String>,
    pub incoming: Incoming,
}

/// Nothing here panics while holding one of these, and all of it stays valid.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<P: Phone> Inner<P> {
    pub fn open(phone: P, folders: Folders, limits: Limits) -> Result<Self> {
        let store = Store::open(folders.private.clone())?;
        crate::parcel::clear(&folders.inbox);
        crate::parcel::clear(&folders.outbox);
        Ok(Self {
            phone,
            limits,
            identity: store.identity()?,
            turns: Turns::new(),
            invitations: Invitations::default(),
            plan: Mutex::default(),
            cancelled: watch::Sender::new(0),
            port: AtomicU16::new(store.port()?),
            paired: Mutex::new(store.paired()?),
            ledger: Mutex::new(Ledger::open(&store)?),
            is_serving: Mutex::default(),
            past: Mutex::new(Past::open(&store)?),
            fetched: Ready::lasting(folders.private.join("fetched")),
            ready: Ready::new(folders.ready.clone()),
            arrived: Ready::lasting(folders.arrived.clone()),
            receiving: Arc::default(),
            waiting: Mutex::default(),
            pairings: AtomicU64::new(0),
            folders,
            store,
        })
    }

    pub fn paired(&self) -> Option<Paired> {
        lock(&self.paired).clone()
    }

    pub fn set_paired(&self, new: Option<Paired>) -> Result<()> {
        let mut paired = lock(&self.paired);
        self.store.save_paired(new.as_ref())?;
        *paired = new;
        drop(paired);
        self.pairings.fetch_add(1, Ordering::Relaxed);
        *lock(&self.plan) = None;
        self.forget_arrivals();
        Ok(())
    }

    /// Remembers where the paired phone was found, for when Android does not
    /// find it by itself.
    pub fn learn(&self, peer: &Peer, address: Option<SocketAddr>) {
        let mut paired = lock(&self.paired);
        let Some(known) = paired.as_mut().filter(|known| known.peer().id == peer.id) else {
            return;
        };
        let mut new = known.clone();
        new.name.clone_from(&peer.name);
        if let Some(address) = address.and_then(lasting) {
            new.addresses.retain(|known| *known != address);
            new.addresses.insert(0, address);
            new.addresses.truncate(MAX_ADDRESSES);
        }
        if new != *known {
            // Only makes the next search easier.
            if let Err(error) = self.store.save_paired(Some(&new)) {
                eprintln!("address of the other phone: {error}");
            }
            *known = new;
        }
    }

    pub fn hello(&self) -> Hello {
        Hello {
            version: VERSION,
            name: clean_name(&self.phone.name()),
            port: self.port.load(Ordering::Relaxed),
        }
    }

    /// What the phone at the other end of `connection` says about itself.
    pub fn describe(
        &self,
        connection: &Connection,
        hello: &Hello,
    ) -> Option<(Paired, Option<SocketAddr>)> {
        let ip = connection.remote_address().ok()?.ip().to_canonical();
        let address = (hello.port != 0).then(|| SocketAddr::new(ip, hello.port));
        let paired = Paired {
            key: connection.remote_key()?,
            name: clean_name(&hello.name),
            addresses: address.and_then(lasting).into_iter().collect(),
        };
        Some((paired, address))
    }

    pub async fn announce(&self) -> Result<()> {
        let id = id_of(&self.identity.public);
        let port = self.port.load(Ordering::Relaxed);
        timeout(self.limits.search, self.phone.announce(&id, port))
            .await
            .unwrap_or_else(|_| Err(messages::NO_NETWORK.into()))
    }

    pub async fn catalog(&self) -> Result<Catalog> {
        let mark = lock(&self.past).mark();
        let catalog = timeout(self.limits.work, self.phone.catalog())
            .await
            .unwrap_or_else(|_| Err(messages::TOO_SLOW.into()))?;
        self.observe(&catalog, mark);
        Ok(catalog)
    }

    /// Reads this phone's side, and closes the installs that were cut short.
    pub async fn take_stock(&self, peer: &str) -> Result<(View, Records)> {
        let view = View::new(self.catalog().await?);
        let records = self.with_ledger(peer, |ledger, store| {
            ledger.settle(store, peer, &view)?;
            Ok(ledger.records(peer))
        })?;
        Ok((view, records))
    }

    /// Refused if that phone is no longer the paired one.
    pub fn with_ledger<T>(
        &self,
        peer: &str,
        change: impl FnOnce(&mut Ledger, &Store) -> Result<T>,
    ) -> Result<T> {
        let paired = lock(&self.paired);
        if paired.as_ref().is_none_or(|known| known.peer().id != peer) {
            return Err(messages::NOT_PAIRED.into());
        }
        change(&mut lock(&self.ledger), &self.store)
    }

    /// Both phones have this version. Failing to write it down is not a failure
    /// of the copy: the next comparison finds out by itself.
    pub fn record(&self, peer: &str, save_id: &str, record: &Record) {
        let synced = Records::from([(save_id.to_owned(), record.clone())]);
        if let Err(error) =
            self.with_ledger(peer, |ledger, store| ledger.record(store, peer, &synced))
        {
            eprintln!("a save was synced but not recorded: {error}");
        }
    }

    /// Copies a save to the outbox and gets it ready to go, if it is still the one with
    /// `fingerprint`.
    pub async fn prepare(&self, save_id: &str, fingerprint: &str) -> Result<Outgoing> {
        let ahead = self.made_ahead(save_id, fingerprint).await;
        let known = ahead.is_some().then_some(fingerprint);
        let copy = self.phone.stage(save_id, known);
        Outgoing::prepare(self.stage(save_id, fingerprint, ahead, copy).await?).await
    }

    /// The version in place, for the other phone to send only what changed. Asks the
    /// privileged process for a copy, so only when that can make a difference: without
    /// it, the save still comes, compressed.
    pub async fn bases(&self, save_id: &str, expected: Option<&str>, files: &[FileInfo]) -> Bases {
        let Some(fingerprint) = expected.filter(|_| Bases::pay_off(files)) else {
            return Bases::default();
        };
        let ahead = self.made_ahead(save_id, fingerprint).await;
        let known = ahead.is_some().then_some(fingerprint);
        let copy = self.phone.stage_base(save_id, known);
        let bases = match self.stage(save_id, fingerprint, ahead, copy).await {
            Ok(staged) => Bases::of(staged, files).await,
            Err(message) => Err(message),
        };
        bases.unwrap_or_else(|message| {
            eprintln!("no base for a delta: {message}");
            Bases::default()
        })
    }

    async fn made_ahead(&self, save_id: &str, fingerprint: &str) -> Option<Staged> {
        let ready = self.ready.clone();
        let (save_id, fingerprint) = (save_id.to_owned(), fingerprint.to_owned());
        let find = move || Ok(ready.find(&save_id, &fingerprint));
        in_background(find).await.ok()?.map(Staged::made_ahead)
    }

    /// `ahead` is only good if the phone, asked for a copy, says that it would be the same.
    pub async fn stage(
        &self,
        save_id: &str,
        fingerprint: &str,
        ahead: Option<Staged>,
        copy: impl Future<Output = Result<Option<Parcel>>>,
    ) -> Result<Staged> {
        let parcel = timeout(self.limits.work, copy)
            .await
            .unwrap_or_else(|_| Err(messages::TOO_SLOW.into()))?;
        let Some(parcel) = parcel else {
            return ahead.ok_or_else(|| messages::NOT_SENT.into());
        };
        if ahead.is_some() {
            self.ready.forget(save_id);
        }
        let staged = Staged::open(&self.folders.outbox, &parcel.id).await?;
        if parcel.fingerprint == fingerprint {
            Ok(staged)
        } else {
            Err(messages::CHANGED.into())
        }
    }

    /// Goes on to the end even if whoever called is dropped, because half an
    /// install would be left without a record. `turn` is kept until then.
    pub async fn install(
        self: &Arc<Self>,
        install: Install,
        turn: impl Send + Sync + 'static,
    ) -> Installed {
        let inner = self.clone();
        let task = tokio::spawn(async move {
            let installed = inner.install_now(install).await;
            drop(turn);
            installed
        });
        task.await.unwrap_or_else(|error| {
            eprintln!("install: {error}");
            Installed::failed(messages::UNCHECKED)
        })
    }

    async fn install_now(&self, install: Install) -> Installed {
        let Install {
            peer,
            save_id,
            expected,
            record,
            is_common,
            follows,
            ancestors,
            incoming,
        } = install;
        let installing = Records::from([(save_id.clone(), record.clone())]);
        if let Some(peer) = &peer
            && let Err(message) = self.with_ledger(peer, |ledger, store| {
                ledger.expect(store, peer, &installing, is_common)
            })
        {
            return Installed::failed(message);
        }
        if let Err(message) = self.expect(&save_id, &record.fingerprint, &ancestors, follows) {
            return Installed::failed(message);
        }
        let call = self
            .phone
            .install(&save_id, &incoming.id, expected.as_deref());
        let replaced = match timeout(self.limits.work, call).await {
            Ok(Ok(restored)) => restored.replaced,
            Ok(Err(message)) => return Installed::failed(message),
            Err(_) => return Installed::failed(messages::INSTALL_TOO_SLOW),
        };
        drop(incoming);
        let failure = match self.catalog().await.map(View::new) {
            Ok(view) => match view.look_up(&save_id) {
                Found::Exactly(now) if now == record.fingerprint => None,
                Found::Exactly(_) | Found::Nothing => Some(messages::DIFFERENT.into()),
                Found::Unknown => Some(messages::UNCHECKED.into()),
            },
            Err(_) => Some(messages::UNCHECKED.into()),
        };
        if failure.is_none()
            && let Some(peer) = &peer
        {
            self.record(peer, &save_id, &record);
        }
        Installed { failure, replaced }
    }

    pub fn start_serving(&self, peer: Peer) {
        let mut is_serving = lock(&self.is_serving);
        *is_serving = true;
        self.phone.show(LinkState::Connected { peer });
    }

    /// Goes back to what this phone was doing. The lock keeps the last state shown
    /// right when both roles end together.
    pub fn stop_serving(&self) {
        let mut is_serving = lock(&self.is_serving);
        *is_serving = false;
        self.phone.show(if self.turns.is_local_waiting() {
            LinkState::Searching
        } else {
            LinkState::Idle
        });
    }

    /// Giving up on a turn does not end what the other phone is doing here.
    pub fn stop_leading(&self) {
        let is_serving = lock(&self.is_serving);
        self.turns.stop_waiting();
        if !*is_serving {
            self.phone.show(LinkState::Idle);
        }
    }

    /// Shows the progress of one save, at most once per percent.
    pub fn progress(
        &self,
        save_id: &str,
        name: &str,
        direction: Direction,
        total: u64,
    ) -> impl FnMut(u64) + Send {
        // While serving, this phone does not have the turn to lead.
        let leads = !*lock(&self.is_serving);
        let show = move |done| {
            self.phone.show(LinkState::Copying {
                leads,
                save_id: save_id.into(),
                name: name.into(),
                direction,
                done,
                total,
            });
        };
        show(0);
        let mut shown = 0;
        move |done| {
            let percent = done.saturating_mul(100) / total.max(1);
            if percent > shown {
                shown = percent;
                show(done);
            }
        }
    }

    /// The error `Unverified` is for asking for all of it again. Without `bases`, it
    /// already is the second time, and has to come as it is.
    pub async fn receive_parcel(
        &self,
        connection: &mut Connection,
        incoming: &Incoming,
        bases: Option<Bases>,
        (save_id, name): (&str, &str),
    ) -> Wire<std::result::Result<(), Unreceived>> {
        let may_ask_again = bases.is_some();
        let progress = self.progress(save_id, name, Direction::Receive, incoming.total());
        let received = incoming.receive(connection, bases, progress).await?;
        if received.is_err() {
            return Ok(received);
        }
        let Ok(checked) = timeout(self.limits.check, self.phone.check(save_id, &incoming.id)).await
        else {
            return Ok(Err(Unreceived::Failed(messages::TOO_SLOW.into())));
        };
        Ok(checked.map_err(|message| {
            // Every file is the one announced, so most likely it is like this on the other
            // phone too. The save is worth being sure of it.
            if may_ask_again {
                eprintln!("a save does not look whole, asking for all of it: {message}");
                Unreceived::Unverified
            } else {
                Unreceived::Failed(message)
            }
        }))
    }

    /// Without `bases`, everything goes as it is.
    pub async fn send_parcel(
        &self,
        connection: &mut Connection,
        outgoing: &Outgoing,
        bases: Option<&[Base]>,
        (save_id, name): (&str, &str),
    ) -> Wire<Result<()>> {
        let progress = self.progress(save_id, name, Direction::Send, outgoing.total());
        outgoing.send(connection, bases, progress).await
    }
}

/// The address, if it will still mean the same later.
fn lasting(address: SocketAddr) -> Option<SocketAddr> {
    qr::is_reachable(&address.ip()).then_some(address)
}
