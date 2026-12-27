//! Work with the app closed: gets the saves ready to be sent. Runs without Tauri, the
//! interface or the connection with the other phone, and never replaces a save.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use heimdall_adb::{Command, Key, KeyStore, Limits};
use heimdall_core::transfer::{self, AHEAD};
use heimdall_privileged::wire::{self, MAX_REPLY_BYTES};
use heimdall_sync::{Courier, Delivered, MAX_KEPT, Queue, Ready, SETTLE};
use heimdall_types::{Parcel, Reply, Request, Survey, Version};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::time::{Instant, sleep};

use crate::android::KEY_FOLDER;
use crate::connection::{LINK_FOLDER, READY_FOLDER};

const MEGABYTE: u64 = 1024 * 1024;
/// A larger save is copied when the person asks. The program lets nobody else work while
/// it copies one, and whoever waits for it gives up after a few seconds.
pub const MAX_SAVE: u64 = 32 * MEGABYTE;
/// With less than this free on the phone, nothing is kept. What is kept counts as free:
/// deleting it makes room, and it would all be copied again in the next run.
const MIN_FREE: u64 = 1024 * MEGABYTE;
/// For each request to the program.
const REQUEST_LIMIT: Duration = Duration::from_secs(60);

/// For a save that may still be changing to settle. Then it waits for the next run.
const MAX_WAIT: Duration = Duration::from_secs(4 * 60);

type Result<T> = std::result::Result<T, String>;

/// What Kotlin finds out before calling.
#[derive(Debug, Deserialize)]
pub struct Errand {
    /// Private folder of the app.
    pub folder: PathBuf,
    /// Path of the program with the shell uid.
    program: String,
    port: u16,
    /// How this phone introduces itself.
    pub name: String,
    /// The person lets it leave new versions on the other phone.
    sends: bool,
}

/// Whether there is a phone to send to, a way to the saves of this one, and room for
/// copies: `free` is in bytes. If not, those kept are deleted, even if the program can
/// not be reached.
pub fn is_worthwhile(folder: &Path, ahead: &Path, free: u64) -> bool {
    let kept = ready(folder).size();
    let is_worthwhile = heimdall_sync::is_paired(&folder.join(LINK_FOLDER))
        && matches!(key(folder), Ok(Some(_)))
        && free.saturating_add(kept) >= MIN_FREE;
    if !is_worthwhile {
        forget(folder, ahead);
    }
    is_worthwhile
}

/// Deletes every copy made ahead, and what a run cut short left in `ahead`.
pub fn forget(folder: &Path, ahead: &Path) {
    if let Err(error) = ready(folder).retain(|_| false) {
        eprintln!("copies made ahead: {error}");
    }
    heimdall_sync::clear(ahead);
}

fn key(folder: &Path) -> std::result::Result<Option<Key>, heimdall_adb::KeyError> {
    KeyStore::new(folder.join(KEY_FOLDER)).paired()
}

pub fn ready(folder: &Path) -> Ready {
    Ready::new(folder.join(READY_FOLDER))
}

/// What came of a run, for the log.
#[derive(Debug, Default, PartialEq)]
pub struct Done {
    prepared: usize,
    /// Prepared in an earlier run and still good.
    kept: usize,
    /// Left on the other phone.
    sent: usize,
    failures: Vec<String>,
}

/// Runs on its own connection, so that nobody in the app waits for it.
pub async fn run(errand: &Errand) -> Result<Done> {
    let saves = ThisPhone {
        errand,
        program: Program::new(errand)?,
        ready: ready(&errand.folder),
        courier: Courier::open(&errand.folder.join(LINK_FOLDER), &errand.name)?
            .ok_or("not paired with another phone")?,
    };
    work(&saves, errand.sends).await
}

/// This phone, as seen from outside the app. The errors are for the log.
trait Saves {
    async fn survey(&self) -> Result<Survey>;
    /// Copies the save to where the app can take it.
    async fn copy(&self, save_id: &str) -> Result<Parcel>;
    /// Checks the copy and keeps it. Either way, it is gone from where it was.
    async fn keep(&self, save_id: &str, parcel: &Parcel) -> Result<()>;
    fn holds(&self, save_id: &str, fingerprint: &str) -> bool;
    fn retain(&self, wanted: &[&str]) -> Result<()>;
    /// Milliseconds since 1970.
    fn now(&self) -> u64;
    fn queue(&self) -> Result<Queue>;
    fn save_queue(&self, queue: &Queue) -> Result<()>;
    /// Whether the other phone may not have this version yet.
    fn is_news(&self, save_id: &str, fingerprint: &str) -> bool;
    /// Leaves the prepared copies on the other phone, saying what became of each. An error
    /// is of the connection.
    async fn deliver(
        &self,
        versions: &[&Version],
        on_end: impl FnMut(&str, Delivered) -> Result<()>,
    ) -> Result<()>;
}

/// Prepares what settled, waiting a little for what has not, and then sends it.
async fn work(saves: &impl Saves, sends: bool) -> Result<Done> {
    let mut queue = saves.queue()?;
    if !sends {
        queue.stop_sending();
    }
    let started = Instant::now();
    let mut done = Done::default();
    let survey = loop {
        let survey = saves.survey().await?;
        let is_news = |id: &str, print: &str| sends && saves.is_news(id, print);
        let may_settle = queue.look(saves.now(), &survey, is_news);
        saves.save_queue(&queue)?;
        prepare(saves, &survey, &queue, &mut done).await?;
        if !may_settle || started.elapsed() + SETTLE > MAX_WAIT {
            break survey;
        }
        sleep(SETTLE).await;
    };
    if queue.is_due(saves.now()) {
        send(saves, &survey, &mut queue, &mut done).await?;
    }
    Ok(done)
}

async fn send(
    saves: &impl Saves,
    survey: &Survey,
    queue: &mut Queue,
    done: &mut Done,
) -> Result<()> {
    let is_ready = |version: &&Version| {
        let print = version.fingerprint.as_deref();
        print.is_some_and(|print| saves.holds(&version.save.id, print))
    };
    let versions: Vec<_> = queue
        .ready_to_go(survey)
        .into_iter()
        .filter(is_ready)
        .collect();
    if versions.is_empty() {
        return Ok(());
    }
    let mut is_put_off = false;
    let delivered = saves.deliver(&versions, |id, delivered| {
        match delivered {
            Delivered::Done => done.sent += 1,
            Delivered::Refused(reason) => done.failures.push(format!("{id}: {reason}")),
            Delivered::Later(reason) => {
                done.failures.push(format!("{id}, later: {reason}"));
                is_put_off = true;
                return Ok(());
            }
            // It is made again in the next run.
            Delivered::NotReady => return Ok(()),
        }
        // One by one, or a run cut short would send it again after the person refused it.
        queue.done(id);
        saves.save_queue(queue)
    });
    match delivered.await {
        Ok(()) if is_put_off => queue.missed(saves.now()),
        Ok(()) => queue.met(),
        Err(error) => {
            done.failures.push(error);
            queue.missed(saves.now());
        }
    }
    saves.save_queue(queue)
}

async fn prepare(
    saves: &impl Saves,
    survey: &Survey,
    queue: &Queue,
    done: &mut Done,
) -> Result<()> {
    let wanted = choose(survey);
    done.kept = 0;
    // Without the folder of a game, nobody knows which of its saves are gone. They stay
    // until it can be read, as their fingerprints say whether they are still good.
    if survey.catalog.unread.is_empty() {
        let ids: Vec<_> = wanted.iter().map(|(id, _)| *id).collect();
        saves.retain(&ids)?;
    }
    for (save_id, version) in wanted {
        let Some(fingerprint) = &version.fingerprint else {
            continue;
        };
        if saves.holds(save_id, fingerprint) {
            done.kept += 1;
        } else if queue.is_settled(save_id, fingerprint)
            && !survey.busy.contains(&version.save.game)
        {
            match prepare_one(saves, save_id, fingerprint).await {
                Ok(()) => done.prepared += 1,
                Err(error) => done.failures.push(format!("{save_id}: {error}")),
            }
        }
    }
    Ok(())
}

async fn prepare_one(saves: &impl Saves, save_id: &str, fingerprint: &str) -> Result<()> {
    let parcel = saves.copy(save_id).await?;
    if parcel.fingerprint != fingerprint {
        // Not the one seen a moment ago: the game may still be writing.
        return Err("the save is changing".into());
    }
    saves.keep(save_id, &parcel).await
}

/// The newest saves that fit, each with its id. One that the program could not identify
/// is here too, so that what is kept of it stays.
fn choose(survey: &Survey) -> Vec<(&str, &Version)> {
    let mut versions: Vec<_> = survey.catalog.versions.iter().collect();
    versions.sort_by_key(|version| Reverse(version.save.saved_at));
    let mut room = MAX_KEPT;
    versions.retain(|version| {
        let size = version.save.size;
        let fits = size <= MAX_SAVE && 2 * size <= room;
        if fits {
            room -= 2 * size;
        }
        fits
    });
    versions
        .into_iter()
        .map(|version| (version.save.id.as_str(), version))
        .collect()
}

struct ThisPhone<'a> {
    errand: &'a Errand,
    program: Program<'a>,
    ready: Ready,
    courier: Courier,
}

/// The program with the shell uid, on a connection of its own.
pub struct Program<'a> {
    errand: &'a Errand,
    key: Key,
}

impl<'a> Program<'a> {
    pub fn new(errand: &'a Errand) -> Result<Self> {
        let key = key(&errand.folder).map_err(|error| error.to_string())?;
        Ok(Self {
            errand,
            key: key.ok_or("not paired with this phone")?,
        })
    }

    pub async fn ask<T: DeserializeOwned>(&self, request: &Request) -> Result<T> {
        match self.reply(request).await? {
            Reply::Ok(value) => Ok(value),
            Reply::Error(reason) | Reply::Unsure(reason) | Reply::GameOpen { reason, .. } => {
                Err(reason)
            }
        }
    }

    /// The reasons inside are for the person, and the errors for the log.
    pub async fn reply<T: DeserializeOwned>(&self, request: &Request) -> Result<Reply<T>> {
        let Errand { program, port, .. } = self.errand;
        let command = Command::program(program, &wire::encode(request))
            .map_err(|error| format!("{program}: {error}"))?;
        let limits = Limits {
            time: REQUEST_LIMIT,
            stdout: MAX_REPLY_BYTES,
        };
        let output = heimdall_adb::run(*port, &self.key, &command, limits)
            .await
            .map_err(|error| error.to_string())?;
        serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())
    }
}

impl Saves for ThisPhone<'_> {
    async fn survey(&self) -> Result<Survey> {
        self.program.ask(&Request::Survey).await
    }

    async fn copy(&self, save_id: &str) -> Result<Parcel> {
        let request = Request::Prepare {
            save_id: save_id.into(),
        };
        self.program.ask(&request).await
    }

    async fn keep(&self, save_id: &str, parcel: &Parcel) -> Result<()> {
        take(&self.ready, Path::new(AHEAD), save_id, parcel)
    }

    fn holds(&self, save_id: &str, fingerprint: &str) -> bool {
        self.ready.holds(save_id, fingerprint)
    }

    fn retain(&self, wanted: &[&str]) -> Result<()> {
        let retained = self.ready.retain(|id| wanted.contains(&id));
        retained.map_err(|error| error.to_string())
    }

    fn now(&self) -> u64 {
        now()
    }

    fn queue(&self) -> Result<Queue> {
        Queue::open(&self.errand.folder.join(LINK_FOLDER), &self.courier.peer())
    }

    fn save_queue(&self, queue: &Queue) -> Result<()> {
        queue.save(&self.errand.folder.join(LINK_FOLDER))
    }

    fn is_news(&self, save_id: &str, fingerprint: &str) -> bool {
        !self.courier.is_known(save_id, fingerprint)
    }

    async fn deliver(
        &self,
        versions: &[&Version],
        mut on_end: impl FnMut(&str, Delivered) -> Result<()>,
    ) -> Result<()> {
        let mut visit = self.courier.visit().await?;
        for version in versions {
            let delivered = visit.leave(&self.ready, version).await?;
            on_end(&version.save.id, delivered)?;
        }
        Ok(())
    }
}

/// Milliseconds since 1970.
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as u64)
}

/// By the same check that a received save goes through.
fn take(ready: &Ready, ahead: &Path, save_id: &str, parcel: &Parcel) -> Result<()> {
    let folder = heimdall_sync::parcel_folder(ahead, &parcel.id).ok_or("not a parcel")?;
    let kept = transfer::check(ahead, save_id, &parcel.id).and_then(|()| {
        let kept = ready.keep(&folder, save_id, &parcel.fingerprint);
        kept.map_err(|error| error.to_string())
    });
    // The next copy clears it too.
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        eprintln!("copy made ahead: {error}");
    }
    kept
}

/// What `Background.kt` calls. It may be the only thing of this library that runs.
#[cfg(target_os = "android")]
#[allow(non_snake_case)] // Android looks for these names.
pub mod kotlin {
    use std::panic::catch_unwind;
    use std::path::Path;
    use std::sync::LazyLock;
    use std::time::Duration;

    use heimdall_core::transfer::AHEAD;
    use jni::JNIEnv;
    use jni::objects::{JObject, JString};
    use jni::sys::{jboolean, jlong, jstring};
    use tokio::sync::watch;
    use tokio::time::timeout;

    /// Android gives a job ten minutes.
    const RUN_LIMIT: Duration = Duration::from_secs(9 * 60);

    /// The last run that Kotlin asked to stop, which may not have started yet.
    static STOPPED: LazyLock<watch::Sender<i64>> = LazyLock::new(watch::Sender::default);

    fn text(env: &mut JNIEnv, text: &JString) -> String {
        env.get_string(text).map(Into::into).unwrap_or_default()
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_hades_heimdall_bridge_Native_isWorthwhile(
        mut env: JNIEnv,
        _: JObject,
        folder: JString,
        free: jlong,
    ) -> jboolean {
        let folder = text(&mut env, &folder);
        let free = free.try_into().unwrap_or(0);
        catch_unwind(|| super::is_worthwhile(Path::new(&folder), Path::new(AHEAD), free))
            .unwrap_or(false)
            .into()
    }

    /// Blocks until the work ends or is stopped. Returns what to write in the log.
    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_hades_heimdall_bridge_Native_prepare(
        mut env: JNIEnv,
        _: JObject,
        run: jlong,
        errand: JString,
    ) -> jstring {
        let errand = text(&mut env, &errand);
        let told = catch_unwind(|| start(run, &errand)).unwrap_or_else(|_| "panicked".into());
        env.new_string(told)
            .map_or(std::ptr::null_mut(), JString::into_raw)
    }

    #[unsafe(no_mangle)]
    extern "system" fn Java_dev_hades_heimdall_bridge_Native_stop(
        _: JNIEnv,
        _: JObject,
        run: jlong,
    ) {
        STOPPED.send_modify(|stopped| *stopped = run.max(*stopped));
    }

    fn start(run: i64, errand: &str) -> String {
        match serde_json::from_str(errand) {
            Ok(errand) => until_stopped(run, RUN_LIMIT, async move {
                format!("{:?}", super::run(&errand).await)
            }),
            Err(error) => error.to_string(),
        }
    }

    /// Blocks until `work` ends or Kotlin stops this run. Returns what to write in the log.
    pub fn until_stopped(run: i64, limit: Duration, work: impl Future<Output = String>) -> String {
        let mut stopped = STOPPED.subscribe();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let runtime = match runtime {
            Ok(runtime) => runtime,
            Err(error) => return error.to_string(),
        };
        runtime.block_on(async {
            tokio::select! {
                biased;
                _ = stopped.wait_for(|stopped| *stopped >= run) => "stopped".into(),
                done = timeout(limit, work) => {
                    done.unwrap_or_else(|_| "took too long".into())
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use heimdall_types::{Catalog, Game, Save, SaveKind};

    use super::*;

    fn version(id: &str, saved_at: u64, size: u64) -> Version {
        Version {
            save: Save {
                id: id.into(),
                game: Game::Terraria,
                kind: SaveKind::World,
                name: id.into(),
                saved_at,
                size,
                details: None,
                warning: None,
            },
            fingerprint: Some(format!("{id}-{saved_at}")),
        }
    }

    #[derive(Default)]
    struct Fake {
        survey: RefCell<Survey>,
        kept: RefCell<BTreeMap<String, String>>,
        copies: Cell<usize>,
        /// The game writes between the look and the copy.
        is_writing: Cell<bool>,
        is_damaged: Cell<bool>,
        queue: RefCell<Queue>,
        /// What both phones had the last time.
        synced: RefCell<Vec<String>>,
        is_away: Cell<bool>,
        /// The other phone has no room.
        is_full: Cell<bool>,
        /// The connection falls after this many.
        falls_after: Cell<Option<usize>>,
        delivered: RefCell<Vec<String>>,
        clock: Cell<Option<Instant>>,
        /// Between runs, in milliseconds.
        later: Cell<u64>,
    }

    impl Fake {
        fn with(versions: Vec<Version>) -> Self {
            let fake = Self::default();
            fake.survey.borrow_mut().catalog.versions = versions;
            fake
        }

        fn kept(&self) -> Vec<String> {
            self.kept.borrow().values().cloned().collect()
        }
    }

    impl Saves for Fake {
        async fn survey(&self) -> Result<Survey> {
            Ok(self.survey.borrow().clone())
        }

        async fn copy(&self, save_id: &str) -> Result<Parcel> {
            self.copies.set(self.copies.get() + 1);
            let survey = self.survey.borrow();
            let mut versions = survey.catalog.versions.iter();
            let found = versions.find(|version| version.save.id == save_id).unwrap();
            let mut fingerprint = found.fingerprint.clone().unwrap();
            if self.is_writing.get() {
                fingerprint.push_str("-more");
            }
            Ok(Parcel {
                fingerprint,
                ..Parcel::default()
            })
        }

        async fn keep(&self, save_id: &str, parcel: &Parcel) -> Result<()> {
            if self.is_damaged.get() {
                return Err("damaged".into());
            }
            let mut kept = self.kept.borrow_mut();
            kept.insert(save_id.into(), parcel.fingerprint.clone());
            Ok(())
        }

        fn holds(&self, save_id: &str, fingerprint: &str) -> bool {
            self.kept.borrow().get(save_id).map(String::as_str) == Some(fingerprint)
        }

        fn retain(&self, wanted: &[&str]) -> Result<()> {
            let mut kept = self.kept.borrow_mut();
            kept.retain(|id, _| wanted.contains(&id.as_str()));
            Ok(())
        }

        fn now(&self) -> u64 {
            let start = self.clock.get().unwrap_or_else(Instant::now);
            self.clock.set(Some(start));
            self.later.get() + start.elapsed().as_millis() as u64
        }

        fn queue(&self) -> Result<Queue> {
            Ok(self.queue.borrow().clone())
        }

        fn save_queue(&self, queue: &Queue) -> Result<()> {
            *self.queue.borrow_mut() = queue.clone();
            Ok(())
        }

        fn is_news(&self, _: &str, fingerprint: &str) -> bool {
            !self
                .synced
                .borrow()
                .iter()
                .any(|print| print == fingerprint)
        }

        async fn deliver(
            &self,
            versions: &[&Version],
            mut on_end: impl FnMut(&str, Delivered) -> Result<()>,
        ) -> Result<()> {
            if self.is_away.get() {
                return Err("away".into());
            }
            for (count, version) in versions.iter().enumerate() {
                if self.falls_after.get() == Some(count) {
                    return Err("fell".into());
                }
                let print = version.fingerprint.clone().unwrap();
                assert!(self.holds(&version.save.id, &print));
                if self.is_full.get() {
                    on_end(&version.save.id, Delivered::Later("full".into()))?;
                    continue;
                }
                self.delivered.borrow_mut().push(print);
                on_end(&version.save.id, Delivered::Done)?;
            }
            Ok(())
        }
    }

    async fn run(fake: &Fake) -> Done {
        work(fake, false).await.unwrap()
    }

    /// Tells the phone apart from the one of the run before, by an hour.
    async fn run_and_send(fake: &Fake) -> Done {
        fake.later.set(fake.later.get() + 3_600_000);
        work(fake, true).await.unwrap()
    }

    fn change(fake: &Fake, at: usize, version: Version) {
        fake.survey.borrow_mut().catalog.versions[at] = version;
    }

    #[tokio::test(start_paused = true)]
    async fn only_new_versions_are_sent_and_once() {
        let fake = Fake::with(vec![version("a", 1, 5), version("b", 1, 5)]);
        // What was already there is for a sync.
        assert_eq!(run_and_send(&fake).await.sent, 0);
        change(&fake, 0, version("a", 2, 5));
        assert_eq!(run_and_send(&fake).await.sent, 1);
        assert_eq!(run_and_send(&fake).await.sent, 0);
        // One that came from the other phone does not go back.
        fake.synced.borrow_mut().push("b-2".into());
        change(&fake, 1, version("b", 2, 5));
        assert_eq!(run_and_send(&fake).await.sent, 0);
        assert_eq!(*fake.delivered.borrow(), ["a-2"]);
    }

    #[tokio::test(start_paused = true)]
    async fn without_the_permission_nothing_is_sent_not_even_what_was_waiting() {
        let fake = Fake::with(vec![version("a", 1, 5)]);
        run_and_send(&fake).await;
        fake.is_away.set(true);
        change(&fake, 0, version("a", 2, 5));
        assert_eq!(run_and_send(&fake).await.failures, ["away"]);
        fake.is_away.set(false);
        assert_eq!(run(&fake).await.kept, 1);
        assert_eq!(run_and_send(&fake).await.sent, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn what_was_not_sent_goes_in_a_later_run_in_its_newest_version() {
        let fake = Fake::with(vec![version("a", 1, 5), version("b", 1, 5)]);
        run_and_send(&fake).await;
        fake.is_away.set(true);
        change(&fake, 0, version("a", 2, 5));
        change(&fake, 1, version("b", 2, 5));
        run_and_send(&fake).await;
        change(&fake, 0, version("a", 3, 5));
        run_and_send(&fake).await;
        fake.is_away.set(false);
        fake.falls_after.set(Some(1));
        assert_eq!(run_and_send(&fake).await.failures, ["fell"]);
        fake.falls_after.set(None);
        // After two failures, an hour is too soon.
        assert_eq!(run_and_send(&fake).await.sent, 0);
        assert_eq!(run_and_send(&fake).await.sent, 1);
        let mut delivered = fake.delivered.borrow().clone();
        delivered.sort_unstable();
        assert_eq!(delivered, ["a-3", "b-2"]);
    }

    #[tokio::test(start_paused = true)]
    async fn what_the_other_phone_has_no_room_for_goes_later() {
        let fake = Fake::with(vec![version("a", 1, 5)]);
        run_and_send(&fake).await;
        fake.is_full.set(true);
        change(&fake, 0, version("a", 2, 5));
        assert_eq!(run_and_send(&fake).await.failures, ["a, later: full"]);
        assert_eq!(run_and_send(&fake).await.failures, ["a, later: full"]);
        fake.is_full.set(false);
        // With the same waits as for a phone that is away.
        assert_eq!(run_and_send(&fake).await.sent, 0);
        assert_eq!(run_and_send(&fake).await.sent, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_save_that_keeps_changing_waits_for_the_next_run() {
        let fake = Fake::with(vec![version("a", 1, 5)]);
        run_and_send(&fake).await;
        let copies = fake.copies.get();
        change(&fake, 0, version("a", 2, 5));
        let writing = async {
            for at in 3..1000 {
                sleep(SETTLE / 2).await;
                change(&fake, 0, version("a", at, 5));
            }
        };
        let started = Instant::now();
        tokio::select! {
            done = run_and_send(&fake) => assert_eq!((done.prepared, done.sent), (0, 0)),
            () = writing => panic!("still waiting"),
        }
        assert!(started.elapsed() <= MAX_WAIT);
        assert_eq!(fake.copies.get(), copies);
        assert_eq!(run_and_send(&fake).await.sent, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn only_what_changed_is_copied_again() {
        let fake = Fake::with(vec![version("a", 1, 5), version("b", 1, 5)]);
        assert_eq!(run(&fake).await.prepared, 2);
        let again = run(&fake).await;
        assert_eq!((again.prepared, again.kept), (0, 2));
        assert_eq!(fake.copies.get(), 2);

        fake.survey.borrow_mut().catalog.versions[0] = version("a", 2, 5);
        assert_eq!(run(&fake).await.prepared, 1);
        assert_eq!(fake.kept(), ["a-2", "b-1"]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_game_or_a_save_being_written_is_left_for_later() {
        let fake = Fake::with(vec![version("a", 1, 5)]);
        fake.survey.borrow_mut().busy = vec![Game::Terraria];
        assert_eq!(run(&fake).await, Done::default());
        assert_eq!(fake.copies.get(), 0);

        fake.survey.borrow_mut().busy.clear();
        fake.is_writing.set(true);
        assert_eq!(run(&fake).await.failures.len(), 1);
        fake.is_writing.set(false);
        fake.is_damaged.set(true);
        assert_eq!(run(&fake).await.failures.len(), 1);
        assert!(fake.kept().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_save_that_is_gone_is_forgotten_unless_its_folder_could_not_be_read() {
        let fake = Fake::with(vec![version("a", 1, 5)]);
        run(&fake).await;
        *fake.survey.borrow_mut() = Survey {
            catalog: Catalog {
                unread: vec![Game::Terraria],
                ..Catalog::default()
            },
            ..Survey::default()
        };
        run(&fake).await;
        assert_eq!(fake.kept(), ["a-1"]);
        fake.survey.borrow_mut().catalog.unread.clear();
        run(&fake).await;
        assert!(fake.kept().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn the_newest_saves_take_the_room_there_is() {
        let quarter = MAX_KEPT / 8;
        let mut versions: Vec<_> = (0..6)
            .map(|at| version(&format!("s{at}"), at, quarter))
            .collect();
        versions.push(version("huge", 9, MAX_SAVE + 1));
        let fake = Fake::with(versions);
        assert_eq!(run(&fake).await.prepared, 4);
        assert_eq!(fake.kept(), ["s2-2", "s3-3", "s4-4", "s5-5"]);
    }

    /// A phone paired with itself and with another, and a copy of 3 MB made ahead.
    fn full_phone(test: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("heimdall-{test}-{}", std::process::id()));
        for folder in [LINK_FOLDER, "parcel", "ahead/cut-short"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let peer = serde_json::json!({ "key": "00".repeat(32), "name": "Bia", "addresses": [] });
        std::fs::write(root.join(LINK_FOLDER).join("peer.json"), peer.to_string()).unwrap();
        let store = KeyStore::new(root.join(KEY_FOLDER));
        store.confirm(&store.for_pairing().unwrap()).unwrap();
        std::fs::write(root.join("parcel/0"), vec![7; 3 * MEGABYTE as usize]).unwrap();
        ready(&root).keep(&root.join("parcel"), "a", "a-1").unwrap();
        let ahead = root.join("ahead");
        (root, ahead)
    }

    fn is_empty(folder: &Path) -> bool {
        std::fs::read_dir(folder).unwrap().next().is_none()
    }

    #[test]
    fn what_is_kept_counts_as_free_so_that_it_is_not_made_again_and_again() {
        let (root, ahead) = full_phone("full");
        // Deleting it would leave enough free for the next run to copy it again.
        for free in [MIN_FREE, MIN_FREE - 3 * MEGABYTE] {
            assert!(is_worthwhile(&root, &ahead, free));
            assert!(ready(&root).holds("a", "a-1"));
        }
        assert!(!is_worthwhile(&root, &ahead, MIN_FREE - 4 * MEGABYTE));
        assert!(is_empty(&root.join(READY_FOLDER)) && is_empty(&ahead));
        // And what that freed is not enough to start over.
        assert!(!is_worthwhile(&root, &ahead, MIN_FREE - MEGABYTE));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn without_a_pair_nothing_stays() {
        let (root, ahead) = full_phone("unpaired");
        std::fs::write(root.join(LINK_FOLDER).join("peer.json"), "null").unwrap();
        assert!(!is_worthwhile(&root, &ahead, MIN_FREE));
        assert!(is_empty(&root.join(READY_FOLDER)) && is_empty(&ahead));
        assert!(!is_worthwhile(
            Path::new("/nowhere/at/all"),
            &ahead,
            MIN_FREE
        ));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// With the copy that the program really makes, and nobody waiting for it.
    #[test]
    fn only_a_copy_that_passes_the_check_is_kept() {
        const WORLD: &str = "terraria/Worlds/earth.wld";
        let root = std::env::temp_dir().join(format!("heimdall-ahead-{}", std::process::id()));
        let saves = root.join("saves");
        let worlds = saves.join("com.and.games505.TerrariaPaid/Worlds");
        std::fs::create_dir_all(&worlds).unwrap();
        std::fs::write(worlds.join("earth.wld"), "first").unwrap();
        let (ahead, ready) = (root.join("ahead"), ready(&root));

        for is_damaged in [true, false] {
            let parcel = transfer::stage(&saves, &ahead, WORLD).unwrap();
            let folder = heimdall_sync::parcel_folder(&ahead, &parcel.id).unwrap();
            if is_damaged {
                for file in std::fs::read_dir(&folder).unwrap() {
                    let path = file.unwrap().path();
                    if std::fs::read(&path).unwrap() == b"first" {
                        std::fs::write(path, "worse").unwrap();
                    }
                }
            }
            let taken = take(&ready, &ahead, WORLD, &parcel);
            assert_eq!(taken.is_err(), is_damaged, "{taken:?}");
            assert_eq!(ready.holds(WORLD, &parcel.fingerprint), !is_damaged);
            assert!(!folder.exists());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn kotlin_says_where_everything_is() {
        let json = r#"{"folder":"/data/app","program":"/lib/p.so","port":40001,"name":"Ana","sends":true}"#;
        let errand: Errand = serde_json::from_str(json).unwrap();
        assert_eq!((errand.port, errand.sends), (40_001, true));
    }
}
