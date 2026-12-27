//! Sends versions, says which ones there are and brings them back.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, Weak};

use heimdall_types::{Peer, Save};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, MutexGuard};

use crate::clean::Whole;
use crate::format::{self, Kind, MAX_MANIFEST, Manifest, Name, Package};
use crate::shelf::{Entry, Shelf, ShelfError};

/// Whatever is beyond it counts as unread.
const MAX_VERSIONS: usize = 5000;
const STATE: &str = "sent.json";
/// The version on its way, exactly as it goes, for a repeated upload to be the same.
const CONTENT: &str = "outgoing.content";
const MANIFEST: &str = "outgoing.manifest";
/// Manifests already read. They never change.
const CACHE: &str = "versions";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MailError {
    Shelf(ShelfError),
    /// What is on the shelf is not what its manifest says.
    Damaged,
    TooBig,
    /// It is no longer on the shelf.
    Gone,
    /// This phone could not keep its own notes. For the log.
    Local(String),
}

impl From<ShelfError> for MailError {
    fn from(error: ShelfError) -> Self {
        match error {
            ShelfError::NotFound => Self::Gone,
            error => Self::Shelf(error),
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, MailError>;

/// A version that is whole on the shelf, as far as the list says.
#[derive(Clone, Debug, PartialEq)]
pub struct Offered {
    pub id: String,
    pub phone: Peer,
    /// Grows with each one of the same phone.
    pub number: u64,
    pub save: Save,
    pub fingerprint: String,
    pub ancestors: Vec<String>,
    pub sent_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub versions: Vec<Offered>,
    /// Files of Heimdall that are damaged, or of a newer one.
    pub unread: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Done,
    /// It was the last one that this phone sent.
    Already,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    /// Of the last version.
    number: u64,
    /// The last one sent of each save.
    saves: BTreeMap<String, Last>,
    outgoing: Option<Outgoing>,
    /// Contents that had no version, and when the shelf first showed them so.
    #[serde(default)]
    lost: BTreeMap<String, u64>,
}

/// What the notes of this phone say that has to be on the shelf.
pub(crate) struct Needed {
    /// The id of the last version of each save.
    pub versions: BTreeMap<String, String>,
    /// Of those versions, and of a send that was cut.
    pub contents: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Last {
    fingerprint: String,
    id: String,
    content_id: String,
    packed: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Outgoing {
    save_id: String,
    fingerprint: String,
    tag: String,
    content_id: String,
    version_id: String,
}

pub struct Mailbox {
    phone: Peer,
    /// Private to the app, and of this alone.
    folder: PathBuf,
    /// Only one thing is sent at a time.
    sending: Arc<Mutex<()>>,
}

/// The same one for all in this process that use the folder: the work with the app closed
/// has a mailbox of its own.
fn turn_of(folder: &Path) -> Arc<Mutex<()>> {
    type Turns = BTreeMap<PathBuf, Weak<Mutex<()>>>;
    static TURNS: std::sync::Mutex<Turns> = std::sync::Mutex::new(BTreeMap::new());
    let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
    turns.retain(|_, turn| turn.strong_count() > 0);
    if let Some(turn) = turns.get(folder).and_then(Weak::upgrade) {
        return turn;
    }
    let turn = Arc::default();
    turns.insert(folder.to_owned(), Arc::downgrade(&turn));
    turn
}

impl Mailbox {
    /// `phone` is this one.
    pub fn new(phone: Peer, folder: PathBuf) -> Self {
        Self {
            phone,
            sending: turn_of(&folder),
            folder,
        }
    }

    pub fn phone(&self) -> &Peer {
        &self.phone
    }

    pub(crate) async fn take_turn(&self) -> MutexGuard<'_, ()> {
        self.sending.lock().await
    }

    pub(crate) fn needed(&self) -> Result<Needed> {
        let state = self.state()?;
        let contents = state.saves.values().map(|last| last.content_id.clone());
        let halfway = state.outgoing.map(|outgoing| outgoing.content_id);
        Ok(Needed {
            contents: contents.chain(halfway).collect(),
            versions: state
                .saves
                .into_iter()
                .map(|(save_id, last)| (save_id, last.id))
                .collect(),
        })
    }

    /// Notes that the contents `lost` have no version at the time `now` of the shelf, and
    /// forgets the others. Returns since when each one is known to be so.
    pub(crate) fn note_lost(&self, lost: &[&Entry], now: u64) -> Result<BTreeMap<String, u64>> {
        let mut state = self.state()?;
        let since = |entry: &&Entry| {
            let since = state.lost.get(&entry.id).copied().unwrap_or(now);
            (entry.id.clone(), since)
        };
        let noted: BTreeMap<_, _> = lost.iter().map(since).collect();
        if noted != state.lost {
            state.lost.clone_from(&noted);
            self.keep(&state)?;
        }
        Ok(noted)
    }

    /// Every version there is, of every phone.
    pub async fn list(&self, shelf: &Arc<dyn Shelf>) -> Result<Listing> {
        let mut listing = Listing::default();
        for found in self.read_all(shelf, &mut listing.unread).await? {
            let Whole {
                entry, manifest, ..
            } = found;
            listing.versions.push(Offered {
                id: entry.id,
                phone: manifest.phone,
                number: manifest.number,
                save: manifest.save,
                fingerprint: manifest.fingerprint,
                ancestors: manifest.ancestors,
                sent_at: entry.created_ms,
            });
        }
        Ok(listing)
    }

    /// Each manifest with the content that goes with it.
    async fn read_all(&self, shelf: &Arc<dyn Shelf>, unread: &mut u32) -> Result<Vec<Whole>> {
        self.pair(shelf, &shelf.list().await?, unread).await
    }

    pub(crate) async fn pair(
        &self,
        shelf: &Arc<dyn Shelf>,
        entries: &[Entry],
        unread: &mut u32,
    ) -> Result<Vec<Whole>> {
        let mut contents: BTreeMap<(String, String), Vec<&Entry>> = BTreeMap::new();
        let mut versions = Vec::new();
        for entry in entries {
            match Name::parse(&entry.name) {
                Some(name) if name.kind == Kind::Content => {
                    contents
                        .entry((name.phone, name.tag))
                        .or_default()
                        .push(entry);
                }
                Some(name) => versions.push((entry, name)),
                None => {}
            }
        }
        // The newest first, for those that do not fit to be the oldest.
        versions.sort_by(|(a, _), (b, _)| (b.created_ms, &b.id).cmp(&(a.created_ms, &a.id)));
        *unread += versions.len().saturating_sub(MAX_VERSIONS) as u32;
        versions.truncate(MAX_VERSIONS);
        let mut found = Vec::new();
        for (entry, name) in versions {
            let manifest = match self.read_manifest(shelf, entry, &name).await {
                Ok(manifest) => manifest,
                // Deleted since the list was made.
                Err(MailError::Gone) => continue,
                Err(MailError::Damaged) => {
                    *unread += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let candidates = contents.get(&(name.phone, name.tag));
            let content = candidates.into_iter().flatten().find(|content| {
                content.size == manifest.packed
                    && content
                        .sha256
                        .as_ref()
                        .is_none_or(|sha| *sha == manifest.digest)
            });
            match content {
                Some(&content) => found.push(Whole {
                    entry: entry.clone(),
                    content: content.clone(),
                    manifest,
                }),
                None => *unread += 1,
            }
        }
        Ok(found)
    }

    async fn read_manifest(
        &self,
        shelf: &Arc<dyn Shelf>,
        entry: &Entry,
        name: &Name,
    ) -> Result<Manifest> {
        if entry.size > MAX_MANIFEST {
            return Err(MailError::Damaged);
        }
        let is_it = |data: &[u8]| {
            let digest = entry.sha256.as_ref();
            data.len() as u64 == entry.size
                && digest.is_none_or(|digest| *digest == format::digest(data))
        };
        // The id is not for a path.
        let cached = format!("{CACHE}/{}", format::digest(entry.id.as_bytes()));
        if let Ok(data) = fs::read(self.folder.join(&cached))
            && is_it(&data)
            && let Some(manifest) = format::read(&data, name)
        {
            return Ok(manifest);
        }
        // A failure says nothing of the file, which is small enough.
        let data = shelf.get(&entry.id, MAX_MANIFEST).await?;
        let manifest = Some(&data).filter(|data| is_it(data));
        let manifest = manifest.and_then(|data| format::read(data, name));
        let manifest = manifest.ok_or(MailError::Damaged)?;
        // Without it, it is only read again.
        self.write(&cached, &data).ok();
        Ok(manifest)
    }

    /// Brings a version of [`Self::list`]. Nothing in it is trusted but that each file is
    /// the one that the manifest announced.
    pub async fn fetch(&self, shelf: &Arc<dyn Shelf>, id: &str) -> Result<Package> {
        let found = self.read_all(shelf, &mut 0).await?;
        let found = found.into_iter().find(|found| found.entry.id == id);
        let Whole {
            content, manifest, ..
        } = found.ok_or(MailError::Gone)?;
        let data = shelf.get(&content.id, manifest.packed).await?;
        format::unpack(manifest, &data).ok_or(MailError::Damaged)
    }

    /// The last version that this phone sent of the save, if it still is on the shelf.
    pub async fn is_sent(
        &self,
        shelf: &Arc<dyn Shelf>,
        listing: &Listing,
        save_id: &str,
        fingerprint: &str,
    ) -> Result<bool> {
        let mine = listing
            .versions
            .iter()
            .filter(|version| version.phone.id == self.phone.id && version.save.id == save_id);
        let last = mine.max_by_key(|version| version.number);
        let state = self.state()?;
        let Some(noted) = state.saves.get(save_id) else {
            return Ok(last.is_some_and(|last| last.fingerprint == fingerprint));
        };
        if noted.fingerprint != fingerprint {
            return Ok(false);
        }
        if last.is_some_and(|last| last.id == noted.id) {
            return Ok(true);
        }
        if listing
            .versions
            .iter()
            .any(|version| version.id == noted.id)
        {
            return Ok(false);
        }
        // The list may be late, or somebody deleted it.
        for (id, limit) in [(&noted.id, MAX_MANIFEST), (&noted.content_id, noted.packed)] {
            match shelf.get(id, limit).await {
                Ok(_) => {}
                Err(ShelfError::NotFound) => return Ok(false),
                Err(error) => return Err(error.into()),
            }
        }
        Ok(true)
    }

    /// The content goes first, and the version only exists once the manifest is there. Cut
    /// at any point, it goes on from there the next time.
    pub async fn send(
        &self,
        shelf: &Arc<dyn Shelf>,
        listing: &Listing,
        package: Package,
    ) -> Result<Sent> {
        let _turn = self.take_turn().await;
        let save_id = package.save.id.clone();
        if self
            .is_sent(shelf, listing, &save_id, &package.fingerprint)
            .await?
        {
            return Ok(Sent::Already);
        }
        let halfway = self.state()?.outgoing.filter(|outgoing| {
            outgoing.save_id == save_id && outgoing.fingerprint == package.fingerprint
        });
        if let Some(outgoing) = halfway
            && let (Ok(content), Ok(manifest)) = (self.read(CONTENT), self.read(MANIFEST))
            && is_whole(&content, &manifest)
        {
            match self.upload(shelf, &outgoing, &content, &manifest).await {
                // The shelf has something else with one of the ids, or no longer knows it.
                Err(
                    MailError::Shelf(ShelfError::Other(_)) | MailError::Damaged | MailError::Gone,
                ) => {}
                sent => return sent.map(|()| Sent::Done),
            }
        }
        let outgoing = self.prepare(shelf, listing, package).await?;
        let (content, manifest) = (self.read(CONTENT)?, self.read(MANIFEST)?);
        self.upload(shelf, &outgoing, &content, &manifest).await?;
        Ok(Sent::Done)
    }

    async fn prepare(
        &self,
        shelf: &Arc<dyn Shelf>,
        listing: &Listing,
        package: Package,
    ) -> Result<Outgoing> {
        let mut state = self.state()?;
        let mine = listing.versions.iter();
        let mine = mine.filter(|version| version.phone.id == self.phone.id);
        let last = mine.map(|version| version.number).max().unwrap_or(0);
        state.number = state.number.max(last) + 1;
        let (manifest, content) = format::pack(&package, state.number).ok_or(MailError::TooBig)?;
        let ids = shelf.reserve(2).await?;
        let [content_id, version_id] = <[String; 2]>::try_from(ids)
            .map_err(|_| ShelfError::Other("not the ids asked for".into()))?;
        let mut tag = [0; 16];
        getrandom::fill(&mut tag).map_err(|error| MailError::Local(error.to_string()))?;
        let outgoing = Outgoing {
            save_id: package.save.id,
            fingerprint: package.fingerprint,
            tag: tag.iter().map(|byte| format!("{byte:02x}")).collect(),
            content_id,
            version_id,
        };
        let manifest =
            serde_json::to_vec(&manifest).map_err(|error| MailError::Local(error.to_string()))?;
        // The files before the note that speaks of them.
        state.outgoing = None;
        self.keep(&state)?;
        self.write(CONTENT, &content)?;
        self.write(MANIFEST, &manifest)?;
        state.outgoing = Some(outgoing.clone());
        self.keep(&state)?;
        Ok(outgoing)
    }

    async fn upload(
        &self,
        shelf: &Arc<dyn Shelf>,
        outgoing: &Outgoing,
        content: &[u8],
        manifest: &[u8],
    ) -> Result<()> {
        let name = |kind| Name {
            kind,
            phone: self.phone.id.clone(),
            tag: outgoing.tag.clone(),
        };
        for (kind, id, data) in [
            (Kind::Content, &outgoing.content_id, content),
            (Kind::Version, &outgoing.version_id, manifest),
        ] {
            let entry = shelf.put(id, &name(kind).text(), data).await?;
            let is_it = entry.id == *id
                && entry.size == data.len() as u64
                && entry.sha256.is_none_or(|sha| sha == format::digest(data));
            if !is_it {
                return Err(MailError::Damaged);
            }
        }
        let mut state = self.state()?;
        state.outgoing = None;
        let last = Last {
            fingerprint: outgoing.fingerprint.clone(),
            id: outgoing.version_id.clone(),
            content_id: outgoing.content_id.clone(),
            packed: content.len() as u64,
        };
        state.saves.insert(outgoing.save_id.clone(), last);
        self.keep(&state)?;
        for name in [CONTENT, MANIFEST] {
            fs::remove_file(self.folder.join(name)).ok();
        }
        Ok(())
    }

    /// Damaged notes start over: something may be sent twice, and nothing is lost.
    fn state(&self) -> Result<State> {
        match fs::read(self.folder.join(STATE)) {
            Ok(data) => Ok(serde_json::from_slice(&data).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(State::default()),
            Err(error) => Err(MailError::Local(error.to_string())),
        }
    }

    fn keep(&self, state: &State) -> Result<()> {
        let data = serde_json::to_vec(state);
        self.write(
            STATE,
            &data.map_err(|error| MailError::Local(error.to_string()))?,
        )
    }

    fn read(&self, name: &str) -> Result<Vec<u8>> {
        fs::read(self.folder.join(name)).map_err(|error| MailError::Local(error.to_string()))
    }

    /// Whole or not at all.
    fn write(&self, name: &str, data: &[u8]) -> Result<()> {
        let path = self.folder.join(name);
        let write = || {
            let folder = path.parent().unwrap_or(&self.folder);
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true).mode(0o700).create(folder)?;
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let draft = self.folder.join(format!(".draft-{number}"));
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true).mode(0o600);
            let mut file = options.open(&draft)?;
            file.write_all(data)?;
            file.sync_all()?;
            fs::rename(draft, &path)
        };
        write().map_err(|error: io::Error| MailError::Local(error.to_string()))
    }
}

fn is_whole(content: &[u8], manifest: &[u8]) -> bool {
    let manifest = serde_json::from_slice::<Manifest>(manifest);
    manifest.is_ok_and(|manifest| {
        manifest.packed == content.len() as u64 && manifest.digest == format::digest(content)
    })
}
