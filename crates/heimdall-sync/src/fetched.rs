//! Versions that the person brought from elsewhere, such as Drive, and what decides about
//! them: which version each save came after. They wait among the arrivals, and go into
//! place the same way.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use heimdall_cloud::{File, Histories, History, MAX_CONTENT, Package, Relation};
use heimdall_types::games::kind_of;
use heimdall_types::{
    Arrival, Catalog, Conflict, Copied, Direction, Game, Peer, SaveKind, Survey, Verdict, Version,
};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use crate::inner::{Inner, Install, lock};
use crate::ledger::{Record, Records, next_round};
use crate::parcel::{Incoming, Stored, in_background};
use crate::store::{Store, id_of};
use crate::view::{Found, View};
use crate::wire::clean_name;
use crate::{MAX_KEPT, Phone, Result, messages, plan};

const HISTORY: &str = "history.json";
const FILE: &str = "fetched.json";
/// A base that is neither version.
const NEITHER: &str = "-";

type Waiting = BTreeMap<String, Fetched>;

#[derive(Clone, Serialize, Deserialize)]
struct Fetched {
    from: Peer,
    version: Version,
    fingerprint: String,
    ancestors: Vec<String>,
    /// Of its files.
    size: u64,
}

/// Those in use, by folder.
static OPEN: Mutex<BTreeMap<PathBuf, Weak<Mutex<Past>>>> = Mutex::new(BTreeMap::new());

/// Folders of the phones where a save is being replaced by a backup.
static RESTORING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// The end of what [`forget_past`] or [`crate::Link::before_replacing`] began, for whoever
/// has no [`crate::Link`] to tell it to.
pub fn restore_ended(private: &Path) {
    let past = lock(&OPEN).get(private).and_then(Weak::upgrade);
    match past {
        Some(past) => lock(&past).stop_doubting(private),
        None => {
            lock(&RESTORING).remove(private);
        }
    }
}

/// Forgets what every save came after. For whoever is about to replace one and cannot write
/// that down, not even open the connection: less is known then, and the person is asked
/// more. `private` is the folder of [`crate::Folders`]. An error is ready for the person.
pub fn forget_past(private: &Path) -> Result<()> {
    let store = Store::at(private.to_owned());
    // Before anything is forgotten, so that no look in between counts as a certain one.
    lock(&RESTORING).insert(private.to_owned());
    let open = lock(&OPEN);
    let past = open.get(private).and_then(Weak::upgrade);
    let forgotten = match past {
        Some(past) => lock(&past).forget(&store),
        None => store.remove(HISTORY),
    };
    forgotten.map_err(|error| match error.kind() {
        io::ErrorKind::StorageFull => messages::FREE_ROOM.into(),
        _ => format!("O Android respondeu: {error}."),
    })
}

/// Whether a save made again in the same place always shows in the details, even after it
/// went further than the old one. A character has nothing of its own but the name, and the
/// cities that come with TheoTown have the same id in every install. Of those, a version
/// seen in passing may be all that tells: skipping it would make the new one look like
/// what the old one became.
fn tells_a_new_one(save_id: &str) -> bool {
    match kind_of(save_id) {
        Some(SaveKind::Farm | SaveKind::World) => true,
        // Nothing of a plain one is ever compared.
        Some(SaveKind::Plain) => true,
        Some(SaveKind::Character | SaveKind::Region) | None => false,
    }
}

/// The histories, and what changed since each reading of the saves began.
pub struct Past {
    histories: Histories,
    changes: u64,
    changed: HashMap<String, u64>,
    /// A reading from before this says nothing: a save was being replaced.
    since: u64,
}

impl Past {
    /// A damaged file starts over: the person is asked more, and nothing is lost.
    fn open(store: &Store) -> Result<Self> {
        Ok(Self {
            histories: store.read_or_default(HISTORY)?,
            changes: 0,
            changed: HashMap::new(),
            since: 0,
        })
    }

    /// The same one for all in this process that use the folder: the work with the app
    /// closed may run while a connection is alive, and neither may undo what the other wrote.
    pub fn shared(store: &Store) -> Result<Arc<Mutex<Self>>> {
        let mut open = lock(&OPEN);
        open.retain(|_, past| past.strong_count() > 0);
        if let Some(past) = open.get(store.folder()).and_then(Weak::upgrade) {
            return Ok(past);
        }
        let past = Arc::new(Mutex::new(Self::open(store)?));
        open.insert(store.folder().to_owned(), Arc::downgrade(&past));
        Ok(past)
    }

    /// `open` are the games that are open.
    fn observe(
        &mut self,
        store: &Store,
        catalog: &Catalog,
        open: &[Game],
        mark: u64,
    ) -> Result<()> {
        if mark < self.since {
            return Ok(());
        }
        // What is seen now may be replaced in a moment, also when nothing was known of it.
        let is_restoring = lock(&RESTORING).contains(store.folder());
        let view = View::new(catalog.clone());
        // One that is as it came with the game is nothing of the person, and what they play
        // from there does not come after what was here.
        let is_gone = |save_id: &str| view.version(save_id).is_none() || view.is_untouched(save_id);
        let known = self.histories.keys().cloned();
        let listed = catalog.versions.iter();
        let mut save_ids: Vec<_> = listed.map(|version| version.save.id.clone()).collect();
        save_ids.extend(known.filter(|save_id| is_gone(save_id)));
        save_ids.retain(|save_id| {
            view.look_up(save_id) != Found::Unknown
                && self.changed.get(save_id).is_none_or(|at| *at <= mark)
        });
        self.change(store, &save_ids, |save_id, history| {
            let now = match view.look_up(save_id) {
                Found::Exactly(_) if view.is_untouched(save_id) => None,
                Found::Exactly(now) => Some(now),
                Found::Nothing => None,
                Found::Unknown => return,
            };
            let is_open = Game::of_save(save_id).is_some_and(|game| open.contains(&game));
            if is_open && tells_a_new_one(save_id) {
                history.observe_open(now);
            } else {
                history.observe(now);
            }
            if is_restoring {
                history.doubt();
            }
        })
    }

    /// What is in place may be replaced now by something that came after nothing. If that
    /// cannot be written, everything known is forgotten, which says less and never lies.
    fn doubt(&mut self, store: &Store) -> Result<()> {
        lock(&RESTORING).insert(store.folder().to_owned());
        let save_ids: Vec<_> = self.histories.keys().cloned().collect();
        let noted = self.change(store, &save_ids, |_, history| history.doubt());
        noted.or_else(|message| self.forget(store).map_err(|_| message))
    }

    /// Whatever was being replaced surely no longer is.
    fn stop_doubting(&mut self, private: &Path) {
        lock(&RESTORING).remove(private);
        self.changes += 1;
        self.since = self.changes;
    }

    fn forget(&mut self, store: &Store) -> io::Result<()> {
        store.remove(HISTORY)?;
        self.changes += 1;
        for save_id in std::mem::take(&mut self.histories).into_keys() {
            self.changed.insert(save_id, self.changes);
        }
        Ok(())
    }

    /// To be taken before reading the saves.
    pub fn mark(&self) -> u64 {
        self.changes
    }

    fn get(&self, save_id: &str) -> History {
        self.histories.get(save_id).cloned().unwrap_or_default()
    }

    /// In memory only once it is on the disk.
    fn change(
        &mut self,
        store: &Store,
        save_ids: &[String],
        change: impl Fn(&str, &mut History),
    ) -> Result<()> {
        let mut histories = self.histories.clone();
        for save_id in save_ids {
            change(save_id, histories.entry(save_id.clone()).or_default());
        }
        if histories == self.histories {
            return Ok(());
        }
        store.write(HISTORY, &histories)?;
        self.histories = histories;
        self.changes += 1;
        for save_id in save_ids {
            self.changed.insert(save_id.clone(), self.changes);
        }
        Ok(())
    }
}

/// What the versions in place came after, for the work with the app closed. It has nothing
/// of [`crate::Link`], which may be alive in the same process.
pub struct Lineage {
    store: Store,
    past: Arc<Mutex<Past>>,
    id: String,
}

impl Lineage {
    /// `private` is the folder of [`crate::Folders`].
    pub fn open(private: &Path) -> Result<Self> {
        let store = Store::open(private.to_owned())?;
        Ok(Self {
            past: Past::shared(&store)?,
            id: id_of(&store.identity()?.public),
            store,
        })
    }

    /// This phone, as the other ones know it.
    pub fn me(&self, name: &str) -> Peer {
        Peer {
            id: self.id.clone(),
            name: clean_name(name),
        }
    }

    /// To be taken before reading the saves.
    pub fn mark(&self) -> u64 {
        lock(&self.past).mark()
    }

    /// Unlike for a connection, an error matters: whoever sends would say too little.
    pub fn observe(&self, survey: &Survey, mark: u64) -> Result<Histories> {
        let mut past = lock(&self.past);
        past.observe(&self.store, &survey.catalog, &survey.busy, mark)?;
        Ok(past.histories.clone())
    }
}

impl<P: Phone> Inner<P> {
    pub fn me(&self) -> Peer {
        Peer {
            id: id_of(&self.identity.public),
            name: clean_name(&self.phone.name()),
        }
    }

    /// Writes down which versions are in place. What changed after `mark` was already
    /// newer than this reading.
    pub fn observe(&self, catalog: &Catalog, mark: u64) {
        let observed = lock(&self.past).observe(&self.store, catalog, &[], mark);
        if let Err(message) = observed {
            // The next reading finds the same, or asks more.
            eprintln!("history: {message}");
        }
    }

    pub fn expect(
        &self,
        save_id: &str,
        fingerprint: &str,
        ancestors: &[String],
        follows: bool,
    ) -> Result<()> {
        lock(&self.past).change(&self.store, &[save_id.into()], |_, history| {
            history.expect(fingerprint, ancestors, follows);
        })
    }

    pub fn doubt(&self) -> Result<()> {
        lock(&self.past).doubt(&self.store)
    }

    pub async fn trust(&self) -> Result<()> {
        // What is in place now, first.
        let catalog = self.catalog().await;
        let mut past = lock(&self.past);
        past.stop_doubting(self.store.folder());
        let view = View::new(catalog?);
        let mut save_ids: Vec<_> = past.histories.keys().cloned().collect();
        // What could not be read may be the one that was replaced.
        save_ids.retain(|save_id| view.look_up(save_id) != Found::Unknown);
        past.change(&self.store, &save_ids, |_, history| history.trust())
    }

    pub fn learn_past(&self, save_id: &str, fingerprint: &str, ancestors: &[String]) -> Result<()> {
        lock(&self.past).change(&self.store, &[save_id.into()], |_, history| {
            history.learn(fingerprint, ancestors);
        })
    }

    pub async fn histories(&self) -> Result<(Catalog, Histories)> {
        let catalog = self.catalog().await?;
        Ok((catalog, lock(&self.past).histories.clone()))
    }

    pub async fn take_out(&self, save_id: &str, fingerprint: &str) -> Result<Vec<File>> {
        // The copy goes to the outbox, which any other copy clears.
        let _turn = self.take_turn().await?;
        let copy = self.phone.stage(save_id, None);
        let staged = self.stage(save_id, fingerprint, None, copy).await?;
        if staged.files.iter().map(|file| file.size).sum::<u64>() > MAX_CONTENT {
            return Err(messages::TOO_BIG.into());
        }
        let read = in_background(move || {
            let read = |stored: &Stored| {
                Ok(File {
                    name: stored.name.clone(),
                    content: Stored::read(&stored.file, stored.size)?,
                })
            };
            staged.files.iter().map(read).collect()
        });
        read.await.map_err(|error: io::Error| {
            eprintln!("copy to be sent: {error}");
            messages::NOT_SENT.into()
        })
    }

    /// Of those that are whole.
    fn fetched(&self) -> Result<Waiting> {
        let mut waiting: Waiting = self.store.read_or_default(FILE)?;
        waiting.retain(|save_id, fetched| self.fetched.holds(save_id, &fetched.fingerprint));
        Ok(waiting)
    }

    fn keep_list(&self, waiting: &Waiting) -> Result<()> {
        self.store.write(FILE, waiting)?;
        let retained = self.fetched.retain(|id| waiting.contains_key(id));
        retained.map_err(|error| {
            eprintln!("fetched: {error}");
            messages::NOT_SAVED.into()
        })
    }

    pub async fn keep_fetched(self: &Arc<Self>, package: Package) -> Result<Arrival> {
        let Package {
            phone,
            save,
            fingerprint,
            ancestors,
            files,
        } = package;
        let size = files.iter().map(|file| file.content.len() as u64).sum();
        let save_id = save.id.clone();
        let inbox = self.folders.inbox.clone();
        let put = in_background(move || Incoming::of(&inbox, files));
        let incoming = put.await.map_err(|error| {
            eprintln!("fetched: {error}");
            messages::NOT_RECEIVED
        })?;
        let identified = self.phone.identify(&save_id, &incoming.id);
        let identified = timeout(self.limits.check, identified).await;
        // What it says of itself was never worth anything.
        if identified.map_err(|_| messages::TOO_SLOW)?? != fingerprint {
            return Err(messages::NOT_THE_ONE.into());
        }
        let new = Fetched {
            from: phone,
            version: Version {
                save,
                fingerprint: Some(fingerprint.clone()),
            },
            fingerprint,
            ancestors,
            size,
        };
        let inner = self.clone();
        let (id, kept) = (save_id.clone(), new.clone());
        let keep = in_background(move || Ok(inner.keep_new(&incoming, &id, kept)));
        keep.await.map_err(|error| {
            eprintln!("fetched: {error}");
            messages::NOT_RECEIVED
        })??;
        let here = View::new(self.catalog().await?);
        Ok(self.offer(&here, &save_id, &new))
    }

    fn keep_new(&self, incoming: &Incoming, save_id: &str, new: Fetched) -> Result<()> {
        let _guard = lock(&self.waiting);
        let mut waiting = self.fetched()?;
        waiting.remove(save_id);
        let taken: u64 = waiting.values().map(|fetched| 2 * fetched.size).sum();
        if taken + 2 * new.size > MAX_KEPT {
            return Err(messages::NO_ROOM_HERE.into());
        }
        let kept = self
            .fetched
            .keep(incoming.path(), save_id, &new.fingerprint);
        kept.map_err(|error| {
            eprintln!("fetched: {error}");
            messages::NOT_RECEIVED
        })?;
        waiting.insert(save_id.into(), new);
        self.keep_list(&waiting)
    }

    pub async fn fetched_arrivals(&self) -> Result<Vec<Arrival>> {
        let waiting = {
            let _guard = lock(&self.waiting);
            self.fetched()?
        };
        if waiting.is_empty() {
            return Ok(Vec::new());
        }
        let here = View::new(self.catalog().await?);
        let mut arrivals = Vec::new();
        for (save_id, fetched) in &waiting {
            let arrival = self.offer(&here, save_id, fetched);
            if arrival.comparison.verdict == Verdict::Same {
                self.drop_fetched(save_id, &fetched.fingerprint)?;
            } else {
                arrivals.push(arrival);
            }
        }
        Ok(arrivals)
    }

    /// By the rules of any sync, with what each version came after in place of what both
    /// phones had the last time. Only one that surely came after the one here is not a
    /// question.
    fn offer(&self, here: &View, save_id: &str, fetched: &Fetched) -> Arrival {
        let now = here.version(save_id);
        let now = now.and_then(|version| version.fingerprint.clone());
        let history = lock(&self.past).get(save_id);
        let relation = history.relation(&fetched.fingerprint, &fetched.ancestors);
        let base = match relation {
            Relation::After => now.clone(),
            Relation::Same | Relation::New => None,
            Relation::Before | Relation::Left | Relation::Gone => Some(NEITHER.to_owned()),
            Relation::Apart => {
                let is_known = |old: &String| fetched.ancestors.contains(old);
                let has_common = history.ancestors().iter().any(is_known);
                has_common.then(|| NEITHER.to_owned())
            }
        };
        let base = base.map(|fingerprint| {
            let record = Record {
                fingerprint,
                round: 0,
            };
            (save_id.to_owned(), record)
        });
        let there = View::new(Catalog {
            versions: vec![fetched.version.clone()],
            ..Catalog::default()
        });
        let compared = plan::compare(here, &there, &base.into_iter().collect());
        let comparison = compared.into_iter().find(|found| found.save_id == save_id);
        // It is there, so it is always found.
        let mut comparison = comparison.unwrap_or(heimdall_types::Comparison {
            save_id: save_id.into(),
            here: None,
            there: Some(fetched.version.save.clone()),
            verdict: Verdict::Ask(Conflict::NeverSynced),
        });
        let is_old = matches!(relation, Relation::Before | Relation::Left);
        if is_old && matches!(comparison.verdict, Verdict::Ask(_)) {
            comparison.verdict = Verdict::Ask(Conflict::WentBack);
        }
        if comparison.verdict == Verdict::Go(Direction::Send) {
            comparison.verdict = Verdict::Ask(Conflict::NeverSynced);
        }
        Arrival {
            comparison,
            fingerprint: fetched.fingerprint.clone(),
            expected: now,
            from: Some(fetched.from.clone()),
        }
    }

    pub fn drop_fetched(&self, save_id: &str, fingerprint: &str) -> Result<()> {
        let _guard = lock(&self.waiting);
        let mut waiting = self.fetched()?;
        let is_it = |fetched: &Fetched| fetched.fingerprint == fingerprint;
        if waiting.get(save_id).is_some_and(is_it) {
            waiting.remove(save_id);
            self.keep_list(&waiting)?;
        }
        Ok(())
    }

    /// As with any other arrival: the version replaced becomes a backup, and anything that
    /// changed since the person saw it is an error.
    pub async fn use_fetched(self: &Arc<Self>, arrival: &Arrival) -> Result<Copied> {
        let save_id = arrival.comparison.save_id.as_str();
        let turn = self.take_turn().await?;
        let waiting = {
            let _guard = lock(&self.waiting);
            self.fetched()?
        };
        let fetched = waiting
            .get(save_id)
            .filter(|fetched| fetched.fingerprint == arrival.fingerprint)
            .ok_or(messages::NO_LONGER_HERE)?;
        let here = View::new(self.catalog().await?);
        let now = self.offer(&here, save_id, fetched);
        if now.expected != arrival.expected
            || now.comparison.verdict != arrival.comparison.verdict
            || now.from != arrival.from
        {
            return Err(messages::CHANGED.into());
        }
        let history = lock(&self.past).get(save_id);
        let relation = history.relation(&fetched.fingerprint, &fetched.ancestors);
        let follows = matches!(relation, Relation::New | Relation::After);

        let kept = self.fetched.clone();
        let (id, print) = (save_id.to_owned(), fetched.fingerprint.clone());
        let inbox = self.folders.inbox.clone();
        let put = in_background(move || {
            let files = kept.find(&id, &print).ok_or(io::ErrorKind::NotFound)?;
            Incoming::copy_of(&inbox, &files)
        });
        let incoming = put.await.map_err(|error| {
            eprintln!("fetched: copy: {error}");
            if error.kind() == io::ErrorKind::NotFound {
                messages::NO_LONGER_HERE
            } else {
                messages::NOT_RECEIVED
            }
        })?;

        let peer = self.paired().map(|paired| paired.peer().id);
        let is_common = follows && peer.as_ref() == Some(&fetched.from.id);
        // Of a third phone, and newer than the one here, it is to the paired one as if the
        // person had played.
        let peer = peer.filter(|_| is_common || !follows);
        let mine = match &peer {
            Some(peer) => self.with_ledger(peer, |ledger, _| Ok(ledger.records(peer)))?,
            None => Records::new(),
        };
        let install = Install {
            save_id: save_id.into(),
            expected: arrival.expected.clone(),
            record: Record {
                fingerprint: fetched.fingerprint.clone(),
                round: next_round(&mine, &Records::new(), save_id),
            },
            peer,
            is_common,
            follows,
            ancestors: fetched.ancestors.clone(),
            incoming,
        };
        let installed = self.install(install, turn).await;
        if installed.failure.is_none()
            && let Err(message) = self.drop_fetched(save_id, &arrival.fingerprint)
        {
            // The next look finds that it is already in place.
            eprintln!("fetched: used, but still listed: {message}");
        }
        Ok(Copied {
            save_id: save_id.into(),
            direction: Direction::Receive,
            failure: installed.failure,
            replaced: installed.replaced,
        })
    }
}
