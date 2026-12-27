//! The side of the person who tapped: compares the phones and copies.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use heimdall_types::{
    Choice, Comparison, Copied, Direction, Game, LinkState, Obstacle, Peer, Plan, Report, Verdict,
};
use tokio::time::timeout;

use crate::inner::{Inner, Install, Installed, lock};
use crate::ledger::{Record, Records, merge, next_round};
use crate::parcel::{Incoming, Unreceived};
use crate::reach::{Target, Unreached};
use crate::secure::{Connection, Fault, Wire, random};
use crate::turns::LocalTurn;
use crate::view::{Found, View};
use crate::wire::{
    Answer, Ask, FileInfo, Hello, Push, check_catalog, check_files, check_records, clean_message,
};
use crate::{Phone, Result, hex, messages, plan};

/// The last comparison shown, with the exact versions the person saw.
pub struct Planned {
    id: String,
    peer: String,
    comparisons: Vec<(Comparison, Versions)>,
}

/// Fingerprints on both phones. `None` is no save there.
#[derive(Clone, Debug, PartialEq)]
struct Versions {
    here: Option<String>,
    there: Option<String>,
}

impl Versions {
    /// `None` if either phone cannot tell what it has.
    fn read(here: &View, there: &View, save_id: &str) -> Option<Self> {
        let read = |view: &View| match view.look_up(save_id) {
            Found::Exactly(fingerprint) => Some(Some(fingerprint.to_owned())),
            Found::Nothing => Some(None),
            Found::Unknown => None,
        };
        Some(Self {
            here: read(here)?,
            there: read(there)?,
        })
    }

    fn ends(self, direction: Direction) -> (Option<String>, Option<String>) {
        match direction {
            Direction::Send => (self.here, self.there),
            Direction::Receive => (self.there, self.here),
        }
    }
}

/// One save to be copied.
struct Task {
    save_id: String,
    name: String,
    direction: Direction,
    /// What the person saw when deciding.
    seen: Versions,
}

/// Goes back to idle when the operation ends, however it ends.
struct Showing<P: Phone>(Arc<Inner<P>>);

impl<P: Phone> Drop for Showing<P> {
    fn drop(&mut self) {
        self.0.stop_leading();
    }
}

/// Both phones connected, with this one leading and both sides read.
struct Meeting<P: Phone> {
    connection: Connection,
    /// What the other phone said of itself.
    hello: Hello,
    peer: Peer,
    here: View,
    there: View,
    mine: Records,
    theirs: Records,
    is_lost: bool,
    // Dropped in this order: what comes next is shown by whoever gets the turn.
    _showing: Showing<P>,
    turn: Arc<LocalTurn>,
}

impl<P: Phone> Inner<P> {
    /// Ends early if the person cancels.
    pub async fn or_cancel<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        let mut cancelled = self.cancelled.subscribe();
        tokio::select! {
            result = work => result,
            // The sender lives in `self`.
            _ = cancelled.changed() => Err(messages::CANCELLED.into()),
        }
    }

    pub async fn compare(self: &Arc<Self>) -> Result<Plan> {
        *lock(&self.plan) = None;
        let meeting = self.or_cancel(self.meet()).await?;
        let synced = merge(&meeting.mine, &meeting.theirs);
        let comparisons = meeting.compare(&synced);
        let id = hex::encode(&random::<16>()?);
        let planned = Planned {
            id: id.clone(),
            peer: meeting.peer.id.clone(),
            comparisons: comparisons
                .iter()
                .filter_map(|comparison| {
                    let versions =
                        Versions::read(&meeting.here, &meeting.there, &comparison.save_id)?;
                    Some((comparison.clone(), versions))
                })
                .collect(),
        };
        *lock(&self.plan) = Some(planned);
        Ok(Plan {
            id,
            peer: meeting.peer.clone(),
            comparisons,
            unread_there: Game::ALL
                .into_iter()
                .filter(|game| meeting.there.catalog().unread.contains(game))
                .collect(),
        })
    }

    pub async fn sync(self: &Arc<Self>, plan_id: &str, choices: &[Choice]) -> Result<Report> {
        let (tasks, peer) = {
            let plan = lock(&self.plan);
            let plan = plan
                .as_ref()
                .filter(|plan| plan.id == plan_id)
                .ok_or(messages::STALE_PLAN)?;
            (plan.tasks(choices)?, plan.peer.clone())
        };
        if tasks.is_empty() {
            return Ok(Report::default());
        }
        let mut meeting = self.or_cancel(self.meet()).await?;
        if meeting.peer.id != peer {
            return Err(messages::STALE_PLAN.into());
        }
        // Until here nothing was copied and the person can try the same plan.
        lock(&self.plan).take_if(|plan| plan.id == plan_id);
        let mut report = Report {
            others_same: meeting.is_same_but_for(&tasks),
            ..Report::default()
        };
        for task in tasks {
            let installed = meeting.copy(self, &task).await;
            report.copied.push(Copied {
                save_id: task.save_id,
                direction: task.direction,
                failure: installed.failure,
                replaced: installed.replaced,
            });
        }
        Ok(report)
    }

    async fn meet(self: &Arc<Self>) -> Result<Meeting<P>> {
        let paired = self.paired().ok_or(messages::NOT_PAIRED)?;
        let limits = &self.limits;
        let turn = timeout(limits.turn, self.turns.ask())
            .await
            .map_err(|_| messages::BUSY)?;
        self.phone.show(LinkState::Searching);
        let showing = Showing(self.clone());

        let target = Target {
            key: paired.key,
            secret: None,
            addresses: paired.addresses.clone(),
        };
        let reached = self.reach(target, Some(&paired.peer().id)).await;
        let (mut connection, address) = reached.map_err(|unreached| match unreached {
            Unreached::Nowhere => messages::not_found(&paired.name),
            Unreached::Refused => messages::NOT_RECOGNIZED.into(),
            Unreached::Failed(message) => message,
        })?;
        let hello = self.introduce(&mut connection).await.map_err(said)??;
        let (now, _) = self
            .describe(&connection, &hello)
            .ok_or(messages::DISCONNECTED)?;
        let peer = now.peer();
        self.learn(&peer, Some(address));

        connection.send(&Ask::Begin).await.map_err(said)?;
        let granted = connection.receive_within(limits.turn + limits.reply).await;
        match granted.map_err(said)? {
            Answer::Granted => {}
            Answer::Busy => return Err(messages::BUSY.into()),
            _ => return Err(messages::GARBLED.into()),
        }
        timeout(limits.turn, turn.confirm())
            .await
            .map_err(|_| messages::BUSY)?;
        self.phone.show(LinkState::Connected { peer: peer.clone() });

        let (stock, answer) = tokio::join!(
            self.take_stock(&peer.id),
            connection.receive_within(limits.patience())
        );
        let (there, theirs) = match answer.map_err(said)? {
            Answer::Catalog { catalog, records } => {
                check_catalog(&catalog).map_err(said)?;
                check_records(&records).map_err(said)?;
                (View::new(catalog), records)
            }
            Answer::Refused(message) => {
                return Err(messages::there(&peer.name, &clean_message(&message)));
            }
            _ => return Err(messages::GARBLED.into()),
        };
        let (here, mine) = stock?;
        let mut meeting = Meeting {
            connection,
            hello,
            peer,
            here,
            there,
            mine,
            theirs,
            is_lost: false,
            _showing: showing,
            turn: Arc::new(turn),
        };
        meeting.agree(self).await?;
        Ok(meeting)
    }
}

impl Planned {
    /// Everything the plan decided and the person chose, in the order shown.
    fn tasks(&self, choices: &[Choice]) -> Result<Vec<Task>> {
        let asked: HashSet<_> = self
            .comparisons
            .iter()
            .filter(|(comparison, _)| matches!(comparison.verdict, Verdict::Ask(_)))
            .map(|(comparison, _)| comparison.save_id.as_str())
            .collect();
        let mut chosen = HashMap::new();
        for choice in choices {
            let is_new = chosen
                .insert(choice.save_id.as_str(), choice.direction)
                .is_none();
            if !is_new || !asked.contains(choice.save_id.as_str()) {
                return Err(messages::STALE_PLAN.into());
            }
        }
        let tasks = self.comparisons.iter().filter_map(|(comparison, seen)| {
            let direction = match comparison.verdict {
                Verdict::Go(direction) => direction,
                Verdict::Ask(_) => *chosen.get(comparison.save_id.as_str())?,
                Verdict::Same | Verdict::Blocked(_) => return None,
            };
            let save = comparison.here.as_ref().or(comparison.there.as_ref())?;
            Some(Task {
                save_id: comparison.save_id.clone(),
                name: save.name.clone(),
                direction,
                seen: seen.clone(),
            })
        });
        Ok(tasks.collect())
    }
}

impl<P: Phone> Meeting<P> {
    fn compare(&self, synced: &Records) -> Vec<Comparison> {
        let mut comparisons = plan::compare(&self.here, &self.there, synced);
        for comparison in &mut comparisons {
            let game = comparison.here.as_ref().map(|save| save.game);
            if game.is_some_and(|game| !self.hello.knows(game)) {
                comparison.verdict = Verdict::Blocked(Obstacle::OutdatedThere);
            }
        }
        comparisons
    }

    fn is_same_but_for(&self, tasks: &[Task]) -> bool {
        let is_whole = |view: &View| view.catalog().unread.is_empty();
        let synced = merge(&self.mine, &self.theirs);
        is_whole(&self.here)
            && is_whole(&self.there)
            && self.compare(&synced).iter().all(|comparison| {
                comparison.verdict == Verdict::Same
                    || tasks.iter().any(|task| task.save_id == comparison.save_id)
            })
    }

    /// Writes down, on both phones, the saves that are already equal, and forgets
    /// those that neither has.
    async fn agree(&mut self, inner: &Inner<P>) -> Result<()> {
        let mut synced = Records::new();
        for version in &self.here.catalog().versions {
            let save_id = version.save.id.as_str();
            let Some(fingerprint) = &version.fingerprint else {
                continue;
            };
            if self.there.look_up(save_id) != Found::Exactly(fingerprint) {
                continue;
            }
            let (mine, theirs) = (self.mine.get(save_id), self.theirs.get(save_id));
            let is_known = mine.is_some_and(|record| record.fingerprint == *fingerprint);
            if !is_known || mine != theirs {
                let record = Record {
                    fingerprint: fingerprint.clone(),
                    round: next_round(&self.mine, &self.theirs, save_id),
                };
                synced.insert(save_id.into(), record);
            }
        }
        let is_gone = |save_id: &&String| {
            self.here.look_up(save_id) == Found::Nothing
                && self.there.look_up(save_id) == Found::Nothing
        };
        let known = self.mine.keys().chain(self.theirs.keys());
        let gone: BTreeSet<_> = known.filter(is_gone).cloned().collect();
        if synced.is_empty() && gone.is_empty() {
            return Ok(());
        }

        let ask = Ask::Agree {
            synced: synced.clone(),
            gone: gone.clone(),
        };
        self.connection.send(&ask).await.map_err(said)?;
        match self.connection.receive().await.map_err(said)? {
            Answer::Done => {}
            Answer::Refused(message) => {
                return Err(messages::there(&self.peer.name, &clean_message(&message)));
            }
            _ => return Err(messages::GARBLED.into()),
        }
        inner.with_ledger(&self.peer.id, |ledger, store| {
            ledger.record(store, &self.peer.id, &synced)?;
            ledger.drop(store, &self.peer.id, &gone)
        })
    }

    /// Never fails as a whole, so that the next saves still get their turn.
    async fn copy(&mut self, inner: &Arc<Inner<P>>, task: &Task) -> Installed {
        if self.is_lost {
            return Installed::failed(messages::DISCONNECTED);
        }
        let now = Versions::read(&self.here, &self.there, &task.save_id);
        let Some(now) = now else {
            return Installed::failed(messages::CHANGED);
        };
        if now.here.is_some() && now.here == now.there {
            // The other phone also synced since the comparison.
            return Installed::default();
        }
        if task.seen != now {
            return Installed::failed(messages::CHANGED);
        }
        let (source, destination) = now.ends(task.direction);
        let Some(fingerprint) = source else {
            return Installed::failed(messages::NO_SOURCE);
        };
        let record = Record {
            fingerprint,
            round: next_round(&self.mine, &self.theirs, &task.save_id),
        };
        let copied = match task.direction {
            Direction::Send => self.push(inner, task, record, destination).await,
            Direction::Receive => self.pull(inner, task, record, destination).await,
        };
        copied.unwrap_or_else(|fault| {
            self.is_lost = true;
            Installed::failed(match fault {
                Fault::Lost => messages::UNCONFIRMED,
                Fault::Garbled(_) => fault.message(),
            })
        })
    }

    async fn push(
        &mut self,
        inner: &Arc<Inner<P>>,
        task: &Task,
        record: Record,
        expected: Option<String>,
    ) -> Wire<Installed> {
        let outgoing = match inner.prepare(&task.save_id, &record.fingerprint).await {
            Ok(outgoing) => outgoing,
            Err(message) => return Ok(Installed::failed(messages::here(&message))),
        };
        let ask = Ask::Push(Push {
            save_id: task.save_id.clone(),
            name: task.name.clone(),
            expected,
            record: record.clone(),
            files: outgoing.infos(),
        });
        self.connection.send(&ask).await?;
        // It may copy the version it has first.
        let patience = inner.limits.patience();
        let bases = match self.connection.receive_within(patience).await? {
            Answer::Ready { bases } => bases,
            answer => return self.refusal(answer),
        };
        let names = (task.save_id.as_str(), task.name.as_str());
        let connection = &mut self.connection;
        let mut sent = inner
            .send_parcel(connection, &outgoing, Some(&bases), names)
            .await?;
        let mut answer = connection.receive_within(patience).await?;
        if matches!(answer, Answer::Again) {
            sent = inner
                .send_parcel(connection, &outgoing, None, names)
                .await?;
            answer = connection.receive_within(patience).await?;
        }
        if let Err(message) = sent {
            return Ok(Installed::failed(messages::here(&message)));
        }
        match answer {
            Answer::Done => {
                inner.record(&self.peer.id, &task.save_id, &record);
                Ok(Installed::default())
            }
            answer => self.refusal(answer),
        }
    }

    async fn pull(
        &mut self,
        inner: &Arc<Inner<P>>,
        task: &Task,
        record: Record,
        expected: Option<String>,
    ) -> Wire<Installed> {
        let ask = Ask::Pull {
            save_id: task.save_id.clone(),
            record: record.clone(),
        };
        self.connection.send(&ask).await?;
        let patience = inner.limits.patience();
        let files = match self.connection.receive_within(patience).await? {
            Answer::Offer { files } => files,
            answer => return self.refusal(answer),
        };
        check_files(&files)?;
        // The rest is what the person chose over the one here.
        let synced = merge(&self.mine, &self.theirs);
        let base = synced.get(&task.save_id).map(|record| &record.fingerprint);
        let follows = expected.is_none() || base == expected.as_ref();
        let installed = match self.fetch(inner, task, expected.as_deref(), files).await? {
            Ok(incoming) => {
                let install = Install {
                    peer: Some(self.peer.id.clone()),
                    save_id: task.save_id.clone(),
                    expected,
                    record,
                    incoming,
                    is_common: true,
                    follows,
                    ancestors: Vec::new(),
                };
                let mut installed = inner.install(install, self.turn.clone()).await;
                installed.failure = installed.failure.map(|message| messages::here(&message));
                installed
            }
            Err(message) => Installed::failed(message),
        };
        // This save is settled: from here on, only the next ones can fail.
        let is_installed = installed.failure.is_none();
        self.is_lost = self.confirm(is_installed).await.is_err();
        Ok(installed)
    }

    async fn fetch(
        &mut self,
        inner: &Inner<P>,
        task: &Task,
        expected: Option<&str>,
        files: Vec<FileInfo>,
    ) -> Wire<Result<Incoming>> {
        let bases = inner.bases(&task.save_id, expected, &files).await;
        let incoming = match Incoming::create(&inner.folders.inbox, files) {
            Ok(incoming) => incoming,
            Err(message) => return Ok(Err(messages::here(&message))),
        };
        let connection = &mut self.connection;
        let ready = Ask::Ready {
            bases: bases.infos(),
        };
        connection.send(&ready).await?;
        bases.send_marks(connection).await?;
        let names = (task.save_id.as_str(), task.name.as_str());
        let mut received = inner
            .receive_parcel(connection, &incoming, Some(bases), names)
            .await?;
        if received == Err(Unreceived::Unverified) {
            connection.send(&Ask::Again).await?;
            received = inner
                .receive_parcel(connection, &incoming, None, names)
                .await?;
        }
        Ok(match received {
            Ok(()) => Ok(incoming),
            Err(Unreceived::Aborted) => Err(messages::there(&self.peer.name, messages::NOT_SENT)),
            Err(Unreceived::Unverified) => Err(messages::here(messages::NOT_WHOLE)),
            Err(Unreceived::Failed(message)) => Err(messages::here(&message)),
        })
    }

    async fn confirm(&mut self, installed: bool) -> Wire<()> {
        self.connection.send(&Ask::Received { installed }).await?;
        match self.connection.receive().await? {
            Answer::Done => Ok(()),
            _ => Err(Fault::Garbled("answer out of place")),
        }
    }

    fn refusal(&self, answer: Answer) -> Wire<Installed> {
        match answer {
            Answer::Refused(message) => {
                let message = messages::there(&self.peer.name, &clean_message(&message));
                Ok(Installed::failed(message))
            }
            _ => Err(Fault::Garbled("answer out of place")),
        }
    }
}

fn said(fault: Fault) -> String {
    fault.message().into()
}
