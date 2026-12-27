//! Work with the app closed: gets the saves ready to be sent. Runs without Tauri, the
//! interface or the connection with the other phone, and never replaces a save.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::time::Duration;

use heimdall_adb::{Command, Key, KeyStore, Limits};
use heimdall_core::transfer::{self, AHEAD};
use heimdall_privileged::wire::{self, MAX_REPLY_BYTES};
use heimdall_sync::Ready;
use heimdall_types::{Parcel, Reply, Request, Survey, Version};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::android::KEY_FOLDER;
use crate::connection::{LINK_FOLDER, READY_FOLDER};

const MEGABYTE: u64 = 1024 * 1024;
/// A larger save is copied when the person asks. The program lets nobody else work while
/// it copies one, and whoever waits for it gives up after a few seconds.
const MAX_SAVE: u64 = 32 * MEGABYTE;
/// Of what is kept, counting each save twice: as it is and compressed.
const MAX_KEPT: u64 = 128 * MEGABYTE;
/// With less than this free on the phone, nothing is kept. What is kept counts as free:
/// deleting it makes room, and it would all be copied again in the next run.
const MIN_FREE: u64 = 1024 * MEGABYTE;
/// For each request to the program.
const REQUEST_LIMIT: Duration = Duration::from_secs(60);

type Result<T> = std::result::Result<T, String>;

/// What Kotlin finds out before calling.
#[derive(Debug, Deserialize)]
pub struct Errand {
    /// Private folder of the app.
    folder: PathBuf,
    /// Path of the program with the shell uid.
    program: String,
    port: u16,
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
    failures: Vec<String>,
}

/// Runs on its own connection, so that nobody in the app waits for it.
pub async fn run(errand: &Errand) -> Result<Done> {
    let key = key(&errand.folder).map_err(|error| error.to_string())?;
    let saves = ThisPhone {
        errand,
        key: key.ok_or("not paired with this phone")?,
        ready: ready(&errand.folder),
    };
    prepare(&saves).await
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
}

async fn prepare(saves: &impl Saves) -> Result<Done> {
    let survey = saves.survey().await?;
    let wanted = choose(&survey);
    // Without the folder of a game, nobody knows which of its saves are gone. They stay
    // until it can be read, as their fingerprints say whether they are still good.
    if survey.catalog.unread.is_empty() {
        let ids: Vec<_> = wanted.iter().map(|(id, _)| *id).collect();
        saves.retain(&ids)?;
    }
    let mut done = Done::default();
    for (save_id, version) in wanted {
        let Some(fingerprint) = &version.fingerprint else {
            continue;
        };
        if saves.holds(save_id, fingerprint) {
            done.kept += 1;
        } else if !survey.busy.contains(&version.save.game) {
            match prepare_one(saves, save_id, fingerprint).await {
                Ok(()) => done.prepared += 1,
                Err(error) => done.failures.push(format!("{save_id}: {error}")),
            }
        }
    }
    Ok(done)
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
    key: Key,
    ready: Ready,
}

impl ThisPhone<'_> {
    async fn ask<T: DeserializeOwned>(&self, request: &Request) -> Result<T> {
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
        match serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())? {
            Reply::Ok(value) => Ok(value),
            Reply::Error(reason) | Reply::Unsure(reason) | Reply::GameOpen { reason, .. } => {
                Err(reason)
            }
        }
    }
}

impl Saves for ThisPhone<'_> {
    async fn survey(&self) -> Result<Survey> {
        self.ask(&Request::Survey).await
    }

    async fn copy(&self, save_id: &str) -> Result<Parcel> {
        let request = Request::Prepare {
            save_id: save_id.into(),
        };
        self.ask(&request).await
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
mod kotlin {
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
    const RUN_LIMIT: Duration = Duration::from_secs(5 * 60);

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
        let mut stopped = STOPPED.subscribe();
        let errand = match serde_json::from_str(errand) {
            Ok(errand) => errand,
            Err(error) => return error.to_string(),
        };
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
                done = timeout(RUN_LIMIT, super::run(&errand)) => format!("{done:?}"),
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
    }

    async fn run(fake: &Fake) -> Done {
        prepare(fake).await.unwrap()
    }

    #[tokio::test]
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

    #[tokio::test]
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

    #[tokio::test]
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

    #[tokio::test]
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
        let json = r#"{"folder":"/data/app","program":"/lib/p.so","port":40001}"#;
        let errand: Errand = serde_json::from_str(json).unwrap();
        assert_eq!(errand.port, 40_001);
    }
}
