//! The side of the phone that was not tapped: listens, and does what the paired
//! phone asks.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use heimdall_types::{LinkState, Peer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;

use crate::arrivals::Declined;
use crate::inner::{Inner, Install};
use crate::ledger::Record;
use crate::parcel::{Incoming, Unreceived};
use crate::secure::{self, Connection, Fault, Purpose, Wire};
use crate::turns::RemoteTurn;
use crate::view::{Found, View};
use crate::wire::{Answer, Ask, Delivery, Hello, Push, check_push, check_records, is_record};
use crate::{Phone, Result, messages};

/// Connections at once, most of which must be strangers.
const MAX_CONNECTIONS: usize = 16;

/// Before accepting again after the system refused, as when out of files.
const RESPITE: Duration = Duration::from_millis(200);

/// Dropping it stops everything it started.
pub struct Listener {
    pub port: u16,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Sessions>,
}

/// What is left running once the listener stops.
pub struct Sessions {
    tasks: JoinSet<()>,
    is_closing: watch::Sender<bool>,
}

impl Listener {
    /// Prefers the port of the last time, which the paired phone remembers.
    pub async fn start<P: Phone>(inner: &Arc<Inner<P>>) -> Result<Self> {
        let last = inner.port.load(Ordering::Relaxed);
        let (socket, port) = bind(last).await.map_err(|error| {
            eprintln!("listen: {error}");
            messages::NO_LISTENER
        })?;
        if port != last {
            inner.port.store(port, Ordering::Relaxed);
            // Only makes the next search easier.
            if let Err(error) = inner.store.save_port(port) {
                eprintln!("port: {error}");
            }
        }
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(accept(inner.clone(), socket, stopped));
        Ok(Self { port, stop, task })
    }

    pub fn is_running(&self) -> bool {
        !self.task.is_finished()
    }

    /// Frees the port. The sessions go on until dropped or finished.
    pub async fn stop(self) -> Option<Sessions> {
        // If the task ended by itself, there is nothing to stop.
        self.stop.send(()).ok();
        self.task.await.ok()
    }
}

impl Sessions {
    /// Ends those that did not start to compare or copy, and waits for the rest.
    pub async fn finish(mut self) {
        // Without anyone to hear it, there are no sessions.
        self.is_closing.send(true).ok();
        while self.tasks.join_next().await.is_some() {}
    }
}

async fn bind(last: u16) -> std::io::Result<(TcpListener, u16)> {
    let on = async |port| {
        let any = SocketAddr::from((Ipv6Addr::UNSPECIFIED, port));
        match TcpListener::bind(any).await {
            Ok(socket) => Ok(socket),
            // IPv6 may be off.
            Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await,
        }
    };
    let socket = match on(last).await {
        Ok(socket) => socket,
        Err(_) => on(0).await?,
    };
    let port = socket.local_addr()?.port();
    Ok((socket, port))
}

async fn accept<P: Phone>(
    inner: Arc<Inner<P>>,
    socket: TcpListener,
    mut stopped: oneshot::Receiver<()>,
) -> Sessions {
    let is_closing = watch::Sender::new(false);
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            Some(ended) = tasks.join_next() => {
                if let Err(error) = ended {
                    eprintln!("session: {error}");
                }
            }
            accepted = socket.accept() => match accepted {
                Ok((stream, _)) if tasks.len() < MAX_CONNECTIONS => {
                    tasks.spawn(inner.clone().serve(stream, is_closing.subscribe()));
                }
                Ok(_) => eprintln!("too many connections"),
                Err(error) => {
                    eprintln!("accept: {error}");
                    tokio::time::sleep(RESPITE).await;
                }
            },
        }
    }
    Sessions { tasks, is_closing }
}

/// Goes back to what this phone was doing when the session ends.
struct Showing<P: Phone>(Arc<Inner<P>>);

impl<P: Phone> Drop for Showing<P> {
    fn drop(&mut self) {
        self.0.stop_serving();
    }
}

/// The paired phone, leading from the other side.
struct Session<P: Phone> {
    connection: Connection,
    /// What the other phone said of itself.
    hello: Hello,
    peer: Peer,
    number: u64,
    // Dropped in this order: what comes next is shown by whoever gets the turn.
    _showing: Showing<P>,
    turn: Arc<RemoteTurn>,
}

impl<P: Phone> Inner<P> {
    async fn serve(self: Arc<Self>, stream: TcpStream, mut is_closing: watch::Receiver<bool>) {
        let session = tokio::select! {
            session = self.start_session(stream) => session,
            // Closing or gone, it ends the same way.
            _ = is_closing.wait_for(|is_closing| *is_closing) => return,
        };
        let mut session = match session {
            Ok(Some(session)) => session,
            Ok(None) => return,
            Err(fault) => return eprintln!("connection refused: {fault:?}"),
        };
        let number = session.number;
        tokio::select! {
            ended = session.attend(&self) => if let Err(fault) = ended {
                eprintln!("session ended: {fault:?}");
            },
            () = self.turns.superseded(number) => eprintln!("session replaced by a newer one"),
        }
    }

    /// `None` when there is nothing else to do.
    async fn start_session(self: &Arc<Self>, mut stream: TcpStream) -> Wire<Option<Session<P>>> {
        let limits = &self.limits;
        match secure::greet(&mut stream, limits.connect).await? {
            Purpose::Pairing => {
                self.pair(stream).await?;
                return Ok(None);
            }
            Purpose::Session => {}
        }
        let Some(paired) = self.paired() else {
            return Ok(None);
        };
        let mut connection =
            secure::answer(stream, &self.identity, &paired.key, limits.reply).await?;
        let hello = self.be_introduced(&mut connection).await?;
        connection.send(&self.hello()).await?;
        let (now, address) = self
            .describe(&connection, &hello)
            .ok_or(Fault::Garbled("introduction"))?;
        let peer = now.peer();
        self.learn(&peer, address);
        match connection.receive().await? {
            Ask::Begin => {}
            Ask::Deliver(delivery) => {
                self.receive_deliveries(connection, &peer, delivery).await?;
                return Ok(None);
            }
            _ => return Err(Fault::Garbled("ask out of place")),
        }

        let number = self.turns.arrive();
        let is_senior = paired.key > self.identity.public;
        let turn = tokio::select! {
            turn = timeout(limits.turn, self.turns.admit(number, is_senior)) => turn,
            () = self.turns.superseded(number) => return Ok(None),
        };
        let Ok(turn) = turn else {
            connection.send(&Answer::Busy).await?;
            return Ok(None);
        };
        self.start_serving(peer.clone());
        Ok(Some(Session {
            connection,
            hello,
            peer,
            number,
            _showing: Showing(self.clone()),
            turn: Arc::new(turn),
        }))
    }

    /// Without a turn, as they touch no save: a person syncing meanwhile does not wait.
    async fn receive_deliveries(
        self: &Arc<Self>,
        mut connection: Connection,
        peer: &Peer,
        mut delivery: Delivery,
    ) -> Wire<()> {
        loop {
            let taken = self.take_delivery(&mut connection, &peer.id, delivery);
            let answer = match taken.await? {
                Ok(()) => Answer::Done,
                Err(Declined::Later(message)) => Answer::Later(message),
                Err(Declined::Never(message)) => Answer::Refused(message),
            };
            connection.send(&answer).await?;
            delivery = match connection.receive().await {
                Ok(Ask::Deliver(next)) => next,
                Ok(_) => return Err(Fault::Garbled("ask out of place")),
                Err(Fault::Lost) => return Ok(()),
                Err(fault) => return Err(fault),
            };
        }
    }
}

impl<P: Phone> Session<P> {
    /// Until the other phone hangs up, which is how it always ends.
    async fn attend(&mut self, inner: &Arc<Inner<P>>) -> Wire<()> {
        self.connection.send(&Answer::Granted).await?;
        let (view, records) = match inner.take_stock(&self.peer.id).await {
            Ok(stock) => stock,
            Err(message) => return self.connection.send(&Answer::Refused(message)).await,
        };
        let (mut catalog, mut records) = (view.catalog().clone(), records);
        self.hello.filter(&mut catalog, &mut records);
        let answer = Answer::Catalog { catalog, records };
        self.connection.send(&answer).await?;
        // Between asks, the other phone may be putting a save in place.
        let patience = inner.limits.patience();
        loop {
            let answer = match self.connection.receive_within(patience).await {
                Ok(Ask::Agree { synced, gone }) => {
                    check_records(&synced)?;
                    let is_true = synced.iter().all(|(save_id, record)| {
                        view.look_up(save_id) == Found::Exactly(&record.fingerprint)
                    }) && gone
                        .iter()
                        .all(|save_id| view.look_up(save_id) == Found::Nothing);
                    if !is_true {
                        return Err(Fault::Garbled("agreement"));
                    }
                    inner.with_ledger(&self.peer.id, |ledger, store| {
                        ledger.record(store, &self.peer.id, &synced)?;
                        ledger.drop(store, &self.peer.id, &gone)
                    })
                }
                Ok(Ask::Push(push)) => {
                    check_push(&push)?;
                    self.take(inner, &view, push).await?
                }
                Ok(Ask::Pull { save_id, record }) => {
                    if !is_record(&record) {
                        return Err(Fault::Garbled("pull"));
                    }
                    self.give(inner, &view, &save_id, &record).await?
                }
                Ok(
                    Ask::Begin
                    | Ask::Ready { .. }
                    | Ask::Again
                    | Ask::Received { .. }
                    | Ask::Deliver(_),
                ) => {
                    return Err(Fault::Garbled("ask out of place"));
                }
                Err(Fault::Lost) => return Ok(()),
                Err(fault) => return Err(fault),
            };
            let answer = answer.map_or_else(Answer::Refused, |()| Answer::Done);
            self.connection.send(&answer).await?;
            let peer = self.peer.clone();
            inner.phone.show(LinkState::Connected { peer });
        }
    }

    /// Receives a save. The inner error is for the person on the other phone.
    async fn take(&mut self, inner: &Arc<Inner<P>>, view: &View, push: Push) -> Wire<Result<()>> {
        // The other phone only names the save; what is here is known from here.
        let expected = push.expected.as_deref();
        if view.look_up(&push.save_id) != expected.map_or(Found::Nothing, Found::Exactly) {
            return Ok(Err(messages::CHANGED.into()));
        }
        let bases = inner.bases(&push.save_id, expected, &push.files).await;
        let incoming = match Incoming::create(&inner.folders.inbox, push.files) {
            Ok(incoming) => incoming,
            Err(message) => return Ok(Err(message)),
        };
        let connection = &mut self.connection;
        let ready = Answer::Ready {
            bases: bases.infos(),
        };
        connection.send(&ready).await?;
        bases.send_marks(connection).await?;
        let names = (push.save_id.as_str(), push.name.as_str());
        let mut received = inner
            .receive_parcel(connection, &incoming, Some(bases), names)
            .await?;
        if received == Err(Unreceived::Unverified) {
            connection.send(&Answer::Again).await?;
            received = inner
                .receive_parcel(connection, &incoming, None, names)
                .await?;
        }
        match received {
            Ok(()) => {}
            Err(Unreceived::Aborted) => return Ok(Err(messages::NOT_SENT.into())),
            Err(Unreceived::Unverified) => return Ok(Err(messages::NOT_WHOLE.into())),
            Err(Unreceived::Failed(message)) => return Ok(Err(message)),
        }
        let peer = self.peer.id.as_str();
        let known = inner.with_ledger(peer, |ledger, _| {
            Ok(ledger.records(peer).remove(&push.save_id))
        });
        // The rest is what the person chose over the one here.
        let base = known.ok().flatten().map(|record| record.fingerprint);
        let follows = push.expected.is_none() || base == push.expected;
        let install = Install {
            peer: Some(self.peer.id.clone()),
            save_id: push.save_id,
            expected: push.expected,
            record: push.record,
            is_common: true,
            follows,
            ancestors: Vec::new(),
            incoming,
        };
        let installed = inner.install(install, self.turn.clone()).await;
        Ok(installed.failure.map_or(Ok(()), Err))
    }

    /// Sends a save. The inner error is for the person on the other phone.
    async fn give(
        &mut self,
        inner: &Arc<Inner<P>>,
        view: &View,
        save_id: &str,
        record: &Record,
    ) -> Wire<Result<()>> {
        // This session may have outlived the pairing.
        if let Err(message) = inner.with_ledger(&self.peer.id, |_, _| Ok(())) {
            return Ok(Err(message));
        }
        let version = view
            .version(save_id)
            .filter(|version| version.fingerprint.as_ref() == Some(&record.fingerprint));
        let Some(version) = version else {
            return Ok(Err(messages::CHANGED.into()));
        };
        let outgoing = match inner.prepare(save_id, &record.fingerprint).await {
            Ok(outgoing) => outgoing,
            Err(message) => return Ok(Err(message)),
        };
        let files = outgoing.infos();
        self.connection.send(&Answer::Offer { files }).await?;
        let connection = &mut self.connection;
        // It may copy the version it has first.
        let patience = inner.limits.patience();
        let bases = match connection.receive_within(patience).await? {
            Ask::Ready { bases } => bases,
            Ask::Received { installed: false } => return Ok(Ok(())),
            _ => return Err(Fault::Garbled("ask out of place")),
        };
        let names = (save_id, version.save.name.as_str());
        let mut sent = inner
            .send_parcel(connection, &outgoing, Some(&bases), names)
            .await?;
        let mut ask = connection.receive_within(patience).await?;
        if matches!(ask, Ask::Again) {
            sent = inner
                .send_parcel(connection, &outgoing, None, names)
                .await?;
            ask = connection.receive_within(patience).await?;
        }
        // The other phone hears about a failure and tells the person.
        if let Err(message) = sent {
            eprintln!("save asked for: {message}");
        }
        match ask {
            Ask::Received { installed } => {
                if installed {
                    inner.record(&self.peer.id, save_id, record);
                }
                Ok(Ok(()))
            }
            _ => Err(Fault::Garbled("ask out of place")),
        }
    }
}
