//! Sends to Drive what the person played, with the app closed. It only sends: what is there
//! comes to this phone by a tap and in no other way. Runs without a screen and tells nobody
//! when it fails, as it tries again by itself: the screen of Drive says it.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use heimdall_cloud::{File, Histories, MailError, Mailbox, Package, Sent, Shelf, ShelfError};
use heimdall_core::transfer::{self, AHEAD};
use heimdall_sync::{Lineage, Queue, SETTLE};
use heimdall_types::{Reply, Request, Survey, Version, Warning};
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

const NOT_COPIED: &str = "Um save não pôde ser copiado, mesmo tentando mais de uma vez.";
const TRY_BY_HAND: &str = "Abra o Heimdall e toque em Enviar agora.";
const BY_HAND: &str = "Um save é grande demais para ir sozinho. Toque em Enviar agora.";

type Result<T, E = String> = std::result::Result<T, E>;

/// What came of a run, for the log.
#[derive(Debug, Default, PartialEq)]
pub struct Done {
    pub sent: usize,
    pub failures: Vec<String>,
}

/// Of the last run that had something to send.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    failure: Option<String>,
    /// The versions that could not be copied, by save.
    not_taken: BTreeMap<String, NotTaken>,
}

#[derive(Serialize, Deserialize)]
struct NotTaken {
    fingerprint: String,
    times: u32,
}

/// Why a save could not be copied.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// Ready for the person to read.
    Told(String),
    /// For the log.
    Unexplained(String),
}

/// The first times, most likely the save was changing.
const TOLD_AFTER: u32 = 3;

/// Why the last versions did not go, ready for the person to read.
pub fn failure(private: &Path) -> Option<String> {
    state(private).failure
}

/// A damaged one starts over: the person hears of a failure later.
fn state(private: &Path) -> State {
    let data = std::fs::read(private.join(FOLDER).join(STATE));
    let state = data
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok());
    state.unwrap_or_default()
}

/// The person sent what is in `went` by hand, and `is_all` says that nothing failed.
pub fn went_by_hand(private: &Path, went: &[String], is_all: bool) {
    let mut state = state(private);
    let Some(failure) = &state.failure else {
        return;
    };
    let is_of_a_save = failure.starts_with(NOT_COPIED);
    state.not_taken.retain(|save_id, _| !went.contains(save_id));
    let is_solved = if is_of_a_save {
        state.not_taken.values().all(|not| not.times < TOLD_AFTER)
    } else {
        is_all && !went.is_empty()
    };
    if is_solved {
        state.failure = None;
    }
    keep(private, &state);
}

/// Whoever turns it on later starts over, with everything that is not there yet.
pub fn forget(private: &Path) {
    let folder = private.join(FOLDER);
    for name in [STATE, Queue::FILE] {
        std::fs::remove_file(folder.join(name)).ok();
    }
}

fn keep(private: &Path, state: &State) {
    let kept = serde_json::to_vec(state).map_err(std::io::Error::other);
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
    fn take(&self, version: &Version) -> impl Future<Output = Result<Vec<File>, Refusal>>;
}

impl Saves for Program<'_> {
    async fn survey(&self) -> Result<Survey> {
        self.ask(&Request::Survey).await
    }

    async fn take(&self, version: &Version) -> Result<Vec<File>, Refusal> {
        let save_id = version.save.id.clone();
        let request = Request::Prepare {
            save_id: save_id.clone(),
        };
        let reply = self.reply(&request).await.map_err(Refusal::Unexplained)?;
        let parcel: heimdall_types::Parcel = match reply {
            Reply::Ok(parcel) => parcel,
            Reply::Error(reason) | Reply::Unsure(reason) | Reply::GameOpen { reason, .. } => {
                return Err(Refusal::Told(reason));
            }
        };
        let ahead = Path::new(AHEAD);
        let folder = heimdall_sync::parcel_folder(ahead, &parcel.id);
        let folder = folder.ok_or_else(|| Refusal::Unexplained("not a parcel".into()))?;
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
        files.map_err(Refusal::Unexplained)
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
            let histories = self.lineage.observe(&survey, mark)?;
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
        let mut state = state(&self.folder);
        state.not_taken.retain(|id, not_taken| {
            let mut found = survey.catalog.versions.iter();
            found.any(|version| {
                version.save.id == *id
                    && version.fingerprint.as_ref() == Some(&not_taken.fingerprint)
            })
        });
        let ended = self
            .send(
                saves, &versions, &histories, &mut queue, &mut state, &mut done,
            )
            .await;
        if let Err(reason) = &ended {
            done.failures.push(reason.clone());
        }
        // One that cannot be copied waits longer each time too.
        if done.failures.is_empty() {
            queue.met();
        } else {
            queue.missed(now());
        }
        queue.save(&folder)?;
        state.failure = ended.unwrap_or_else(Some);
        keep(&self.folder, &state);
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
        state: &mut State,
        done: &mut Done,
    ) -> Result<Option<String>> {
        let listing = self.mailbox.list(&self.shelf).await.map_err(explain)?;
        let mut sent = Vec::new();
        let mut ended = Ok(());
        // Trying again would not help, so it does not count as a failure of the run.
        let mut too_big = Ok(());
        let mut not_copied = None;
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
                Err(refusal) => {
                    let not_taken = state.not_taken.entry(save.id.clone());
                    let not_taken = not_taken.or_insert(NotTaken {
                        fingerprint: fingerprint.clone(),
                        times: 0,
                    });
                    not_taken.times += 1;
                    let (reason, told) = match refusal {
                        Refusal::Told(reason) => (reason.clone(), reason),
                        Refusal::Unexplained(reason) => (reason, TRY_BY_HAND.into()),
                    };
                    if not_taken.times >= TOLD_AFTER {
                        not_copied = Some(format!("{NOT_COPIED} {told}"));
                    }
                    done.failures.push(reason);
                    continue;
                }
            };
            state.not_taken.remove(&save.id);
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
        Ok(not_copied.or(too_big.err()))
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
    use heimdall_types::{Catalog, City, Details, Game, Save, SaveKind};

    use super::*;

    const WORLD: &str = "terraria/Worlds/earth.wld";

    struct Fake {
        root: PathBuf,
        /// The one that this phone has.
        save: Save,
        folder: Arc<FolderShelf>,
        content: RefCell<String>,
        is_open: Cell<bool>,
        /// As it came with the game.
        is_untouched: Cell<bool>,
        takes: Cell<usize>,
        refusal: RefCell<Option<Refusal>>,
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
                is_untouched: Cell::new(false),
                takes: Cell::new(0),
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
                refusal: RefCell::default(),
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
            let progress = self.content.borrow().parse().unwrap();
            let details = match self.save.kind {
                SaveKind::World => Some(Details::World {
                    seed: "seed".into(),
                    width: 1,
                    height: 1,
                    mode: None,
                    times_saved: u32::try_from(progress).unwrap(),
                }),
                SaveKind::Character => Some(Details::Character {
                    difficulty: None,
                    played_ms: progress,
                }),
                SaveKind::Region => {
                    let city = City {
                        id: "c".into(),
                        name: "Porto".into(),
                        inhabitants: 1,
                        times_saved: progress,
                        played: progress,
                    };
                    Some(Details::Region {
                        region: "r".into(),
                        cities: [("7_4.city".into(), city)].into(),
                    })
                }
                _ => None,
            };
            let version = Version {
                save: Save {
                    details,
                    ..self.save.clone()
                },
                fingerprint: Some(self.content.borrow().clone()),
            };
            let (untouched, versions) =
                [version].into_iter().partition(|_| self.is_untouched.get());
            Ok(Survey {
                catalog: Catalog {
                    versions,
                    untouched,
                    complete: vec![self.save.game],
                    ..Catalog::default()
                },
                busy: self
                    .is_open
                    .get()
                    .then_some(self.save.game)
                    .into_iter()
                    .collect(),
            })
        }

        async fn take(&self, version: &Version) -> Result<Vec<File>, Refusal> {
            self.takes.set(self.takes.get() + 1);
            if let Some(refusal) = self.refusal.take() {
                return Err(refusal);
            }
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

    /// What a long session goes through is never sent, and does not hold the cleanup.
    #[tokio::test(start_paused = true)]
    async fn looks_with_the_game_open_leave_no_gap() {
        let fake = Fake::new("session");
        for closed in [10, 20, 30, 40, 50] {
            fake.is_open.set(true);
            for content in [closed - 2, closed - 1] {
                fake.play(&content.to_string());
                assert_eq!(fake.run().await, Done::default());
            }
            fake.is_open.set(false);
            assert_eq!(play_and_run(&fake, &closed.to_string()).await.sent, 1);
        }
        let versions = fake.listing().await.versions;
        let prints: Vec<_> = versions.iter().map(|v| v.fingerprint.as_str()).collect();
        assert_eq!(prints, ["30", "40", "50"]);
    }

    /// It went further than the old one before it was ever sent, and only a look with the
    /// game open tells that it is not what the old one became.
    #[tokio::test(start_paused = true)]
    async fn one_made_again_and_seen_with_the_game_open_keeps_the_old_one() {
        let character = (
            "terraria/Players/ana.plr",
            Game::Terraria,
            SaveKind::Character,
        );
        let region = ("theotown/regions/default", Game::Theotown, SaveKind::Region);
        for (saved, is_untouched) in [(character, false), (region, false), (region, true)] {
            let mut fake = Fake::new("made-again");
            (fake.save.id, fake.save.game, fake.save.kind) = (saved.0.into(), saved.1, saved.2);
            assert_eq!(play_and_run(&fake, "50").await.sent, 1);
            fake.is_open.set(true);
            fake.is_untouched.set(is_untouched);
            fake.play("1");
            assert_eq!(fake.run().await, Done::default());
            fake.is_open.set(false);
            fake.is_untouched.set(false);
            for content in ["60", "70", "80", "90"] {
                assert_eq!(play_and_run(&fake, content).await.sent, 1);
            }
            let versions = fake.listing().await.versions;
            let prints: Vec<_> = versions.iter().map(|v| v.fingerprint.as_str()).collect();
            // Of the new one, those that are old still leave.
            assert_eq!(prints, ["50", "70", "80", "90"], "{saved:?}");
            let is_told = versions[1].ancestors.contains(&"50".to_owned());
            assert_eq!(is_told, !is_untouched);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_plain_save_goes_like_the_others_and_all_of_it_stays() {
        let mut fake = Fake::new("plain");
        fake.save.id = "invented/worlds/oak".into();
        fake.save.game = Game::Invented;
        fake.save.kind = SaveKind::Plain;
        for content in ["1", "2", "3", "4", "5"] {
            assert_eq!(play_and_run(&fake, content).await.sent, 1);
            assert_eq!(fake.run().await, Done::default());
        }
        let versions = fake.listing().await.versions;
        assert_eq!(versions.len(), 5);
        assert_eq!(versions[4].ancestors, ["4", "3", "2", "1"]);
        // And not with its game open.
        fake.is_open.set(true);
        assert_eq!(play_and_run(&fake, "6").await.sent, 0);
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

    #[tokio::test(start_paused = true)]
    async fn one_that_cannot_be_copied_waits_longer_and_is_told() {
        let fake = Fake::new("refused");
        let refuse = |refusal| *fake.refusal.borrow_mut() = Some(refusal);
        let due = || {
            let queue = std::fs::read_to_string(fake.root.join(FOLDER).join(Queue::FILE));
            let queue: serde_json::Value = serde_json::from_str(&queue.unwrap()).unwrap();
            (
                queue["tries"].as_u64().unwrap(),
                queue["due"].as_u64().unwrap(),
            )
        };
        refuse(Refusal::Unexplained("changing".into()));
        assert_eq!(play_and_run(&fake, "2").await.failures, ["changing"]);
        assert_eq!(due().0, 1);
        assert!(due().1 > now());
        // Not before that.
        fake.run().await;
        assert_eq!(fake.takes.get(), 1);
        for tries in 2..=3 {
            assert_eq!(failure(&fake.root), None);
            settle(&fake);
            refuse(Refusal::Told("Falta espaço.".into()));
            fake.run().await;
            assert_eq!(due().0, tries);
        }
        let told = failure(&fake.root).unwrap();
        assert!(told.starts_with(NOT_COPIED) && told.ends_with("Falta espaço."));

        // By hand, it went; another one did not.
        went_by_hand(&fake.root, &["other".into()], false);
        assert_eq!(failure(&fake.root), Some(told));
        went_by_hand(&fake.root, &[WORLD.into()], false);
        assert_eq!(failure(&fake.root), None);

        // Another version counts from the start.
        refuse(Refusal::Unexplained("changing".into()));
        play_and_run(&fake, "3").await;
        assert_eq!(failure(&fake.root), None);
        settle(&fake);
        assert_eq!(fake.run().await.sent, 1);
        assert_eq!(failure(&fake.root), None);
        assert_eq!(due(), (0, 0));
    }
}
