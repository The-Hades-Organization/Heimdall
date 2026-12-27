//! A phone whose saves live in memory.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use heimdall_types::{
    Catalog, Direction, Game, LinkState, Parcel, Restored, Save, SaveKind, Version,
};
use tokio::sync::{Semaphore, watch};

use crate::inner::{Limits, lock};
use crate::qr::Ticket;
use crate::store::Paired;
use crate::{Folders, Link, Phone, Result, parcel_folder};

pub const WORLD: &str = "terraria/Worlds/earth.wld";
pub const FARM: &str = "stardew/Saves/Sun_1";

/// Larger than one frame.
const FILLER: usize = 200_000;

/// A save with this in it does not open.
pub const CUT: &str = "cut-short";
pub const UNREADABLE: &str = "the save does not open";
pub const OTHER_SAVE: &str = "a parcel of another save";

#[derive(Default)]
pub struct Android {
    pub saves: BTreeMap<String, String>,
    /// Games whose folder does not exist.
    pub missing: Vec<Game>,
    pub backups: Vec<String>,
    pub announced: Option<(String, u16)>,
    /// What `find` answers.
    pub found: Vec<SocketAddr>,
    /// `find` never answers.
    pub is_deaf: bool,
    pub stage_error: Option<String>,
    /// The parcels carry this save, whichever was asked for.
    pub stages_instead: Option<String>,
    pub install_error: Option<String>,
    /// The install works and nobody hears about it, as when the app dies.
    pub loses_reply: bool,
    /// The install leaves something other than what was sent.
    pub mixes_files: bool,
    pub has_small_files: bool,
    /// A file that is empty in the save of the other phone.
    pub has_map: bool,
    /// When set, each install takes a permit first.
    pub gate: Option<Arc<Semaphore>>,
    /// How many times a save was copied to the outbox.
    pub parcels: u64,
    /// How many times the phone heard of something left here.
    pub arrivals: u64,
    /// How many received parcels were read.
    pub checks: u64,
    /// Of `saves`, those with nothing of the person inside.
    pub untouched: HashSet<String>,
}

pub struct FakePhone {
    name: String,
    android: Arc<Mutex<Android>>,
    states: watch::Sender<Vec<LinkState>>,
    outbox: PathBuf,
    inbox: PathBuf,
}

pub struct Handset {
    pub link: Arc<Link<FakePhone>>,
    pub android: Arc<Mutex<Android>>,
    pub states: watch::Receiver<Vec<LinkState>>,
    pub root: PathBuf,
    name: String,
}

pub fn fingerprint(content: &str) -> String {
    match content.len() {
        0..100 => format!("print-{content}"),
        _ => crate::pack::digest(content.as_bytes()),
    }
}

impl Handset {
    pub fn new(name: &str) -> Self {
        Self::with_limits(name, super::limits())
    }

    pub fn with_limits(name: &str, limits: Limits) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.tmp/heimdall-sync-tests")
            .join(format!("{}-{number}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        Self::start(name, root, Arc::default(), limits)
    }

    fn start(name: &str, root: PathBuf, android: Arc<Mutex<Android>>, limits: Limits) -> Self {
        let folders = Folders {
            private: root.join("private"),
            outbox: root.join("outbox"),
            inbox: root.join("inbox"),
            ready: root.join("ready"),
            arrived: root.join("arrived"),
        };
        let (sender, states) = watch::channel(Vec::new());
        let phone = FakePhone {
            name: name.into(),
            android: android.clone(),
            states: sender,
            outbox: folders.outbox.clone(),
            inbox: folders.inbox.clone(),
        };
        Self {
            link: Arc::new(Link::open_with(phone, folders, limits).unwrap()),
            android,
            states,
            root,
            name: name.into(),
        }
    }

    /// The app closed and opened again.
    pub async fn restart(mut self) -> Self {
        self.link.pause().await.await.unwrap();
        let root = std::mem::take(&mut self.root);
        let new = Self::start(&self.name, root, self.android.clone(), super::limits());
        new.link.resume().await.unwrap();
        new
    }

    /// Ends whatever the other phone left going on here.
    pub async fn settle(&self) {
        self.link.pause().await.await.unwrap();
        drop(self.link.inner.turns.ask().await);
        self.link.resume().await.unwrap();
    }

    /// What the QR code being shown says.
    pub fn code(&self) -> String {
        let inner = &self.link.inner;
        let secret = inner.invitations.secret().unwrap();
        let loopback = vec![IpAddr::V4(Ipv4Addr::LOCALHOST)];
        let port = inner.port.load(Ordering::Relaxed);
        Ticket::new(inner.identity.public, secret, loopback, port)
            .unwrap()
            .text()
    }

    pub async fn pair_with(&self, reader: &Self) {
        self.link.invite().await.unwrap();
        let code = self.code();
        let (shown, read) = tokio::join!(self.link.wait_for_peer(), reader.link.accept(&code));
        assert_eq!(shown.unwrap().name, reader.name);
        assert_eq!(read.unwrap().name, self.name);
    }

    pub fn address(&self) -> SocketAddr {
        let port = self.link.inner.port.load(Ordering::Relaxed);
        (Ipv4Addr::LOCALHOST, port).into()
    }

    /// Makes `address` the only way to the other phone.
    pub fn only_knows(&self, address: SocketAddr) {
        let paired = self.link.inner.paired().unwrap();
        let paired = Paired {
            addresses: vec![address],
            ..paired
        };
        self.link.inner.set_paired(Some(paired)).unwrap();
    }

    pub fn play(&self, save_id: &str, content: &str) {
        self.with(|android| android.saves.insert(save_id.into(), content.into()));
    }

    pub fn delete(&self, save_id: &str) {
        self.with(|android| android.saves.remove(save_id));
    }

    pub fn save(&self, save_id: &str) -> Option<String> {
        self.with(|android| android.saves.get(save_id).cloned())
    }

    pub fn with<T>(&self, change: impl FnOnce(&mut Android) -> T) -> T {
        change(&mut lock(&self.android))
    }

    pub fn has_no_parcels(&self) -> bool {
        ["outbox", "inbox"].iter().all(|name| {
            fs::read_dir(self.root.join(name)).map_or(true, |mut entries| entries.next().is_none())
        })
    }

    pub fn copied(&self, direction: Direction) -> bool {
        self.states.borrow().iter().any(|state| {
            matches!(state, LinkState::Copying { direction: shown, done, total, .. }
                if *shown == direction && done == total)
        })
    }
}

impl Drop for Handset {
    fn drop(&mut self) {
        // Moved to another one after a restart.
        if !self.root.as_os_str().is_empty() {
            fs::remove_dir_all(&self.root).ok();
        }
    }
}

impl Phone for FakePhone {
    fn name(&self) -> String {
        self.name.clone()
    }

    async fn catalog(&self) -> Result<Catalog> {
        let android = lock(&self.android);
        let versions = android.saves.iter().map(|(id, content)| {
            let game = Game::of_save(id).unwrap();
            Version {
                save: Save {
                    id: id.clone(),
                    game,
                    kind: SaveKind::World,
                    name: format!("Save {id}"),
                    saved_at: 1,
                    size: 1,
                    details: None,
                    warning: None,
                },
                fingerprint: Some(fingerprint(content)),
            }
        });
        let is_untouched = |version: &Version| android.untouched.contains(&version.save.id);
        let (untouched, versions) = versions.partition(is_untouched);
        let complete = Game::ALL.into_iter();
        Ok(Catalog {
            versions,
            unread: vec![],
            complete: complete
                .filter(|game| !android.missing.contains(game))
                .collect(),
            untouched,
        })
    }

    async fn stage(&self, save_id: &str, known: Option<&str>) -> Result<Option<Parcel>> {
        let mut android = lock(&self.android);
        if let Some(error) = &android.stage_error {
            return Err(error.clone());
        }
        let content = android.saves.get(save_id).ok_or("no such save")?.clone();
        if known == Some(fingerprint(&content).as_str()) {
            return Ok(None);
        }
        android.parcels += 1;
        let id = android.parcels.to_string();
        let folder = parcel_folder(&self.outbox, &id).unwrap();
        crate::parcel::clear(&self.outbox);
        fs::create_dir_all(&folder).unwrap();
        let carried = android.stages_instead.as_deref().unwrap_or(save_id);
        fs::write(folder.join("manifest.json"), carried).unwrap();
        fs::write(folder.join("0"), &content).unwrap();
        let filler = if android.has_small_files { 10 } else { FILLER };
        fs::write(folder.join("1"), vec![7; filler]).unwrap();
        let map = if android.has_map { FILLER } else { 0 };
        fs::write(folder.join("2"), vec![7; map]).unwrap();
        Ok(Some(Parcel {
            id,
            fingerprint: fingerprint(&content),
            size: filler as u64,
        }))
    }

    async fn check(&self, save_id: &str, parcel_id: &str) -> Result<()> {
        lock(&self.android).checks += 1;
        let folder = parcel_folder(&self.inbox, parcel_id).unwrap();
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        if read("manifest.json") != save_id {
            return Err(OTHER_SAVE.into());
        }
        if read("0").contains(CUT) {
            return Err(UNREADABLE.into());
        }
        Ok(())
    }

    async fn identify(&self, save_id: &str, parcel_id: &str) -> Result<String> {
        self.check(save_id, parcel_id).await?;
        let folder = parcel_folder(&self.inbox, parcel_id).unwrap();
        Ok(fingerprint(&fs::read_to_string(folder.join("0")).unwrap()))
    }

    async fn install(
        &self,
        save_id: &str,
        parcel_id: &str,
        expected: Option<&str>,
    ) -> Result<Restored> {
        let gate = lock(&self.android).gate.clone();
        if let Some(gate) = gate {
            gate.acquire().await.unwrap().forget();
        }
        let folder = parcel_folder(&self.inbox, parcel_id).unwrap();
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        let (carried, mut content) = (read("manifest.json"), read("0"));
        let filler = fs::read(folder.join("1")).unwrap();
        assert!(filler.iter().all(|byte| *byte == 7));
        assert_eq!(read("2"), "");
        assert_is_open_to_all(&folder);
        fs::remove_dir_all(&folder).unwrap();

        let mut android = lock(&self.android);
        assert_eq!(
            filler.len(),
            if android.has_small_files { 10 } else { FILLER }
        );
        if let Some(error) = &android.install_error {
            return Err(error.clone());
        }
        if carried != save_id {
            return Err(OTHER_SAVE.into());
        }
        let current = android.saves.get(save_id).cloned();
        if current.as_deref().map(fingerprint).as_deref() != expected {
            return Err("changed since the comparison".into());
        }
        if android.mixes_files {
            content.push_str("-and-more");
        }
        android.saves.insert(carried, content);
        let replaced = current.map(|content| {
            android.backups.push(content);
            format!("backup-{}", android.backups.len())
        });
        if android.loses_reply {
            return Err("the app is gone".into());
        }
        Ok(Restored { replaced })
    }

    async fn announce(&self, id: &str, port: u16) -> Result<()> {
        lock(&self.android).announced = Some((id.into(), port));
        Ok(())
    }

    async fn find(&self, _: &str) -> Result<Vec<SocketAddr>> {
        if lock(&self.android).is_deaf {
            std::future::pending::<()>().await;
        }
        Ok(lock(&self.android).found.clone())
    }

    async fn addresses(&self) -> Result<Vec<IpAddr>> {
        Ok(vec![Ipv4Addr::LOCALHOST.into()])
    }

    fn arrived(&self) {
        lock(&self.android).arrivals += 1;
    }

    fn show(&self, state: LinkState) {
        self.states.send_modify(|states| states.push(state));
    }
}

fn assert_is_open_to_all(folder: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(folder), 0o777);
    assert_eq!(mode(&folder.join("0")), 0o666);
}
