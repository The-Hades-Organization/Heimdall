//! Sends to Drive what the person played, with the app closed. It only sends: what is there
//! comes to this phone by a tap and in no other way. Runs without a screen and tells nobody
//! when it fails, as it tries again by itself: the screen of Drive says it.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use heimdall_cloud::{File, Histories, MailError, Mailbox, Package, Sent, Shelf, ShelfError};
use heimdall_core::transfer::{self, AHEAD};
use heimdall_sync::{Lineage, Queue, SETTLE};
use heimdall_types::{Request, Survey, Version, Warning};
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, sleep};

pub use crate::background::Errand;
use crate::background::{MAX_SAVE, Program, now};
use crate::cloud::{FOLDER, explain};
use crate::connection::LINK_FOLDER;

/// For a save that may still be changing to settle. Then it waits for the next run.
const MAX_WAIT: Duration = Duration::from_secs(2 * 60);
/// Whom the queue is for, in the place of another phone.
const DRIVE: &str = "drive";
const STATE: &str = "auto.json";

const BY_HAND: &str = "Um save é grande demais para ir sozinho. Toque em Enviar agora.";

type Result<T> = std::result::Result<T, String>;

/// What came of a run, for the log.
#[derive(Debug, Default, PartialEq)]
pub struct Done {
    pub sent: usize,
    pub failures: Vec<String>,
}

/// Of the last run that had something to send.
#[derive(Default, Serialize, Deserialize)]
struct State {
    failure: Option<String>,
}

/// Why the last versions did not go, ready for the person to read.
pub fn failure(private: &Path) -> Option<String> {
    let data = std::fs::read(private.join(FOLDER).join(STATE)).ok()?;
    serde_json::from_slice::<State>(&data).ok()?.failure
}

/// Whoever turns it on later starts over, with everything that is not there yet.
pub fn forget(private: &Path) {
    let folder = private.join(FOLDER);
    for name in [STATE, Queue::FILE] {
        std::fs::remove_file(folder.join(name)).ok();
    }
}

fn keep(private: &Path, failure: Option<String>) {
    let kept = serde_json::to_vec(&State { failure }).map_err(std::io::Error::other);
    let path = private.join(FOLDER).join(STATE);
    if let Err(error) = kept.and_then(|data| std::fs::write(path, data)) {
        eprintln!("drive: {error}");
    }
}

/// Android may end it at any moment, and so may the person by opening the app.
pub async fn run(errand: &Errand, shelf: Arc<dyn Shelf>) -> Result<Done> {
    let lineage = Lineage::open(&errand.folder.join(LINK_FOLDER))?;
    let work = Work {
        mailbox: Mailbox::new(lineage.me(&errand.name), errand.folder.join(FOLDER)),
        folder: errand.folder.clone(),
        lineage,
        shelf,
    };
    work.run(&Program::new(errand)?).await
}

/// The saves of this phone. The errors are for the log.
pub trait Saves {
    fn survey(&self) -> impl Future<Output = Result<Survey>>;
    /// Copies of the files of the version, if it is still in place.
    fn take(&self, version: &Version) -> impl Future<Output = Result<Vec<File>>>;
}

impl Saves for Program<'_> {
    async fn survey(&self) -> Result<Survey> {
        self.ask(&Request::Survey).await
    }

    async fn take(&self, version: &Version) -> Result<Vec<File>> {
        let save_id = version.save.id.clone();
        let request = Request::Prepare {
            save_id: save_id.clone(),
        };
        let parcel: heimdall_types::Parcel = self.ask(&request).await?;
        let ahead = Path::new(AHEAD);
        let folder = heimdall_sync::parcel_folder(ahead, &parcel.id).ok_or("not a parcel")?;
        let found = transfer::identify(ahead, &save_id, &parcel.id);
        let files = found.and_then(|found| {
            if version.fingerprint.as_ref() != Some(&found) {
                return Err("the save is changing".into());
            }
            read(&folder).map_err(|error| error.to_string())
        });
        // The next copy clears it too.
        if let Err(error) = std::fs::remove_dir_all(&folder) {
            eprintln!("copy for drive: {error}");
        }
        files
    }
}

fn read(folder: &PathBuf) -> std::io::Result<Vec<File>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().into_string();
        files.push(File {
            name: name.map_err(|_| std::io::ErrorKind::InvalidData)?,
            content: std::fs::read(entry.path())?,
        });
    }
    Ok(files)
}

struct Work {
    folder: PathBuf,
    lineage: Lineage,
    mailbox: Mailbox,
    shelf: Arc<dyn Shelf>,
}

impl Work {
    async fn run(&self, saves: &impl Saves) -> Result<Done> {
        let folder = self.folder.join(FOLDER);
        let mut queue = Queue::open(&folder, DRIVE)?.from_nothing();
        let started = Instant::now();
        let (survey, histories) = loop {
            let mark = self.lineage.mark();
            let survey = saves.survey().await?;
            let histories = self.lineage.observe(&survey.catalog, mark)?;
            // Drive says which are there: it may be another account now.
            let may_settle = queue.look(now(), &survey, |_, _| true);
            queue.save(&folder)?;
            if !may_settle || started.elapsed() + SETTLE > MAX_WAIT {
                break (survey, histories);
            }
            sleep(SETTLE).await;
        };
        let mut done = Done::default();
        if !queue.is_due(now()) {
            return Ok(done);
        }
        let mut versions = queue.ready_to_go(&survey);
        versions.retain(|version| !survey.busy.contains(&version.save.game));
        if versions.is_empty() {
            return Ok(done);
        }
        let ended = self
            .send(saves, &versions, &histories, &mut queue, &mut done)
            .await;
        match &ended {
            Ok(_) => queue.met(),
            Err(reason) => {
                done.failures.push(reason.clone());
                queue.missed(now());
            }
        }
        queue.save(&folder)?;
        keep(&self.folder, ended.unwrap_or_else(Some));
        Ok(done)
    }

    /// An error is of Drive, ready for the person to read, and is tried again. What comes
    /// without one is what the person has to know even so.
    async fn send(
        &self,
        saves: &impl Saves,
        versions: &[&Version],
        histories: &Histories,
        queue: &mut Queue,
        done: &mut Done,
    ) -> Result<Option<String>> {
        let listing = self.mailbox.list(&self.shelf).await.map_err(explain)?;
        let mut sent = Vec::new();
        let mut ended = Ok(());
        // Trying again would not help, so it does not count as a failure of the run.
        let mut too_big = Ok(());
        for version in versions {
            let save = &version.save;
            let is_whole = !matches!(
                save.warning,
                Some(Warning::Incomplete | Warning::Unreadable)
            );
            let Some(fingerprint) = version.fingerprint.clone().filter(|_| is_whole) else {
                queue.done(&save.id);
                continue;
            };
            let is_there = self
                .mailbox
                .is_sent(&self.shelf, &listing, &save.id, &fingerprint);
            match is_there.await {
                Ok(true) => {
                    queue.done(&save.id);
                    continue;
                }
                Ok(false) => {}
                Err(error) => {
                    ended = Err(explain(error));
                    break;
                }
            }
            // The program would let nobody else work for too long.
            if save.size > MAX_SAVE {
                queue.done(&save.id);
                too_big = Err(BY_HAND.into());
                continue;
            }
            let files = match saves.take(version).await {
                Ok(files) => files,
                // Most likely it changed, and is a new version in the next run.
                Err(reason) => {
                    done.failures.push(reason);
                    continue;
                }
            };
            let history = histories.get(&save.id);
            let package = Package {
                phone: self.mailbox.phone().clone(),
                save: save.clone(),
                fingerprint,
                ancestors: history.map_or_else(Vec::new, |history| history.ancestors().to_vec()),
                files,
            };
            match self.mailbox.send(&self.shelf, &listing, package).await {
                Ok(told) => {
                    queue.done(&save.id);
                    if told == Sent::Done {
                        sent.push(save.id.clone());
                    }
                }
                Err(MailError::TooBig) => {
                    queue.done(&save.id);
                    too_big = Err(explain(MailError::TooBig));
                }
                Err(error) => {
                    let is_shelf = matches!(error, MailError::Shelf(ShelfError::Other(_)));
                    ended = Err(explain(error));
                    if !is_shelf {
                        break;
                    }
                }
            }
            // One by one, or a run cut short would do it all again.
            queue.save(&self.folder.join(FOLDER))?;
        }
        done.sent = sent.len();
        if !sent.is_empty() {
            clean(&self.mailbox, &self.shelf, &sent).await;
        }
        ended?;
        Ok(too_big.err())
    }
}

/// After a send that ended well. Nobody waits for it, and what fails is tried after the
/// next one.
pub async fn clean(mailbox: &Mailbox, shelf: &Arc<dyn Shelf>, sent: &[String]) {
    match mailbox.clean(shelf, sent).await {
        Ok(cleaned) => eprintln!("drive: {cleaned:?}"),
        Err(error) => eprintln!("drive: cleaning ended early: {error:?}"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use heimdall_cloud::{FolderShelf, Listing};
    use heimdall_types::{Catalog, Game, Save, SaveKind};

    use super::*;

    const WORLD: &str = "terraria/Worlds/earth.wld";

    struct Fake {
        root: PathBuf,
        folder: Arc<FolderShelf>,
        content: RefCell<String>,
        is_open: Cell<bool>,
        takes: Cell<usize>,
    }

    impl Fake {
        fn new(name: &str) -> Self {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../.tmp/heimdall-engine-tests")
                .join(format!("{}-auto-{name}", std::process::id()));
            Self {
                folder: Arc::new(FolderShelf::new(root.join("shelf"))),
                content: RefCell::new("1".into()),
                is_open: Cell::new(false),
                takes: Cell::new(0),
                root,
            }
        }

        fn play(&self, content: &str) {
            *self.content.borrow_mut() = content.into();
        }

        /// As a new process does.
        async fn run(&self) -> Done {
            let lineage = Lineage::open(&self.root.join(LINK_FOLDER)).unwrap();
            let work = Work {
                mailbox: Mailbox::new(lineage.me("Ana"), self.root.join(FOLDER)),
                folder: self.root.clone(),
                lineage,
                shelf: self.folder.clone(),
            };
            work.run(self).await.unwrap()
        }

        async fn listing(&self) -> Listing {
            let shelf: Arc<dyn Shelf> = self.folder.clone();
            let lineage = Lineage::open(&self.root.join(LINK_FOLDER)).unwrap();
            let reader = Mailbox::new(lineage.me("Ana"), self.root.join("reader"));
            let mut listing = reader.list(&shelf).await.unwrap();
            listing.versions.sort_by_key(|version| version.number);
            listing
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).ok();
        }
    }

    impl Saves for Fake {
        async fn survey(&self) -> Result<Survey> {
            let version = Version {
                save: Save {
                    id: WORLD.into(),
                    game: Game::Terraria,
                    kind: SaveKind::World,
                    name: "Earth".into(),
                    saved_at: 1,
                    size: 1,
                    details: None,
                    warning: None,
                },
                fingerprint: Some(self.content.borrow().clone()),
            };
            Ok(Survey {
                catalog: Catalog {
                    versions: vec![version],
                    complete: vec![Game::Terraria],
                    unread: vec![],
                },
                busy: self
                    .is_open
                    .get()
                    .then_some(Game::Terraria)
                    .into_iter()
                    .collect(),
            })
        }

        async fn take(&self, version: &Version) -> Result<Vec<File>> {
            self.takes.set(self.takes.get() + 1);
            let content = self.content.borrow().clone();
            assert_eq!(version.fingerprint.as_ref(), Some(&content));
            Ok(vec![File {
                name: "0".into(),
                content: content.into(),
            }])
        }
    }

    // The queue looks at the clock of the phone, which the tests do not move: they change
    // what it wrote.
    fn settle(fake: &Fake) {
        let path = fake.root.join(FOLDER).join(Queue::FILE);
        let text = std::fs::read_to_string(&path).unwrap();
        let mut queue: serde_json::Value = serde_json::from_str(&text).unwrap();
        for sighting in queue["unsettled"].as_object_mut().unwrap().values_mut() {
            sighting["since"] = 0.into();
        }
        queue["due"] = 0.into();
        std::fs::write(path, queue.to_string()).unwrap();
    }

    async fn play_and_run(fake: &Fake, content: &str) -> Done {
        fake.play(content);
        fake.run().await;
        settle(fake);
        fake.run().await
    }

    #[tokio::test(start_paused = true)]
    async fn what_was_played_goes_once_and_old_ones_leave() {
        let fake = Fake::new("played");
        for content in ["1", "2", "3", "4", "5", "6"] {
            assert_eq!(play_and_run(&fake, content).await.sent, 1);
            assert_eq!(fake.run().await, Done::default());
        }
        let versions = fake.listing().await.versions;
        let prints: Vec<_> = versions.iter().map(|v| v.fingerprint.as_str()).collect();
        assert_eq!(prints, ["4", "5", "6"]);
        // Each one says what it came after, with no app open in between.
        assert_eq!(versions[2].ancestors, ["5", "4", "3", "2", "1"]);
        assert_eq!(failure(&fake.root), None);
    }

    #[tokio::test(start_paused = true)]
    async fn never_with_the_game_open() {
        let fake = Fake::new("open");
        fake.is_open.set(true);
        assert_eq!(play_and_run(&fake, "2").await, Done::default());
        assert_eq!(fake.takes.get(), 0);
        fake.is_open.set(false);
        fake.run().await;
        // It settled, and then the game was opened again.
        settle(&fake);
        fake.is_open.set(true);
        assert_eq!(fake.run().await.sent, 0);
        assert_eq!(fake.takes.get(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_waits_longer_and_is_told_until_one_goes() {
        let fake = Fake::new("failure");
        fake.folder.fail_after(0, ShelfError::NeedsPerson, false);
        assert_eq!(play_and_run(&fake, "2").await.sent, 0);
        assert!(failure(&fake.root).unwrap().contains("permissão"));
        // Not due yet, so nothing is asked of Drive nor of the saves.
        fake.folder.work_again();
        assert_eq!(fake.run().await, Done::default());
        settle(&fake);
        assert_eq!(fake.run().await.sent, 1);
        assert_eq!(failure(&fake.root), None);

        // Turned off and on again, what is there does not go twice.
        forget(&fake.root);
        assert_eq!(play_and_run(&fake, "2").await.sent, 0);
        assert_eq!(fake.takes.get(), 1);
        // With another account, or with Drive emptied, it goes.
        fake.folder.remove_all("");
        forget(&fake.root);
        assert_eq!(play_and_run(&fake, "2").await.sent, 1);
        assert_eq!(fake.listing().await.versions.len(), 1);
    }
}
