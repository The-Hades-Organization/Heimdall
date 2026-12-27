//! The engine with a host that is not Tauri, as the contract at the top of the crate says.

use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use heimdall_cloud::{Account, AccountState, FolderShelf, Shelf, ShelfError, Work};
use heimdall_sync::Lineage;
use heimdall_types::{
    Action, Catalog, CloudState, Direction, Game, GlanceList, LinkState, Request, Save, SaveKind,
    Survey, Version,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::{sleep, timeout};

use crate::access::Failure;
use crate::android::key_store;
use crate::cloud::to_send;
use crate::{Engine, Event, Host};

struct FakeHost {
    folder: PathBuf,
    calls: Mutex<Vec<(String, Value)>>,
    events: Mutex<Vec<Event>>,
    /// The command that Android only answers when the test says so.
    slow: Option<&'static str>,
    answer: Notify,
}

impl Host for FakeHost {
    fn private_folder(&self) -> Result<PathBuf, String> {
        Ok(self.folder.clone())
    }

    fn package(&self) -> String {
        "some.package".into()
    }

    fn runtime(&self) -> Handle {
        Handle::current()
    }

    async fn call<T: DeserializeOwned + Send>(
        &self,
        command: &str,
        payload: impl Serialize + Send,
    ) -> Result<T, String> {
        let payload = serde_json::to_value(payload).unwrap();
        self.calls.lock().unwrap().push((command.into(), payload));
        if self.slow == Some(command) {
            self.answer.notified().await;
        }
        let answer = match command {
            "phone" => json!({ "name": "Galaxy", "addresses": [] }),
            "privilegedProgram" => json!({ "path": "/data/app/program" }),
            "findAdb" => json!({ "port": 1 }),
            "takeShortcut" => json!({ "pressed": true }),
            _ => Value::Null,
        };
        serde_json::from_value(answer).map_err(|_| "no answer".into())
    }

    fn tell(&self, event: Event) {
        self.events.lock().unwrap().push(event);
    }
}

impl FakeHost {
    fn has_heard(&self, command: &str) -> bool {
        let calls = self.calls.lock().unwrap();
        calls.iter().any(|(name, _)| name == command)
    }

    async fn hear(&self, command: &str) {
        let heard = async {
            while !self.has_heard(command) {
                sleep(Duration::from_millis(5)).await;
            }
        };
        let limit = Duration::from_secs(10);
        assert!(timeout(limit, heard).await.is_ok(), "no {command}");
    }
}

fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.tmp/heimdall-engine-tests")
        .join(format!("{}-{name}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn engine(name: &str) -> Arc<Engine<FakeHost>> {
    slow_engine(name, None)
}

fn slow_engine(name: &str, slow: Option<&'static str>) -> Arc<Engine<FakeHost>> {
    Engine::new(FakeHost {
        folder: folder(name),
        calls: Mutex::default(),
        events: Mutex::default(),
        slow,
        answer: Notify::new(),
    })
}

fn engine_with_account(name: &str, account: Arc<Drive>) -> Arc<Engine<FakeHost>> {
    let host = FakeHost {
        folder: folder(name),
        calls: Mutex::default(),
        events: Mutex::default(),
        slow: None,
        answer: Notify::new(),
    };
    Engine::with_account(host, Some(account))
}

struct Drive {
    shelf: Arc<FolderShelf>,
    is_in: AtomicBool,
}

impl Account for Drive {
    fn state(&self) -> Work<'_, AccountState> {
        Box::pin(async {
            Ok(if self.is_in.load(Ordering::Relaxed) {
                AccountState::SignedIn
            } else {
                AccountState::SignedOut
            })
        })
    }

    fn sign_in(&self) -> Work<'_, ()> {
        Box::pin(async {
            self.is_in.store(true, Ordering::Relaxed);
            Ok(())
        })
    }

    fn sign_out(&self) -> Work<'_, ()> {
        Box::pin(async {
            self.is_in.store(false, Ordering::Relaxed);
            Ok(())
        })
    }

    fn shelf(&self) -> Arc<dyn Shelf> {
        self.shelf.clone()
    }
}

#[tokio::test]
async fn the_account_is_optional_and_its_troubles_are_told() {
    let alone = engine("no-account");
    assert_eq!(alone.cloud_state().await, Ok(CloudState::Unavailable));
    assert!(alone.cloud_sign_in().await.is_err());
    assert!(alone.cloud_send(None).await.is_err());
    assert!(alone.cloud_list().await.is_err());
    assert!(alone.arrivals().await.is_ok());

    let shelf = Arc::new(FolderShelf::new(alone.host.folder.join("shelf")));
    let account = Arc::new(Drive {
        shelf: shelf.clone(),
        is_in: AtomicBool::new(false),
    });
    let engine = engine_with_account("account", account);
    assert_eq!(engine.cloud_state().await, Ok(CloudState::SignedOut));
    engine.cloud_sign_in().await.unwrap();
    assert_eq!(engine.cloud_state().await, Ok(CloudState::SignedIn));
    shelf.fail_after(0, ShelfError::NeedsPerson, false);
    let failure = engine.cloud_list().await.unwrap_err();
    assert!(failure.contains("permissão"), "{failure}");
    shelf.work_again();
    let failure = engine.cloud_fetch("other".into()).await.unwrap_err();
    assert!(failure.contains("não está mais"), "{failure}");
    engine.cloud_sign_out().await.unwrap();
    assert_eq!(engine.cloud_state().await, Ok(CloudState::SignedOut));
    for engine in [alone, engine] {
        fs::remove_dir_all(&engine.host.folder).unwrap();
    }
}

/// Whatever comes back would pass for what came after the version it replaces.
#[tokio::test]
async fn nothing_is_restored_without_a_note_of_it() {
    let engine = engine("no-note");
    fs::write(engine.host.folder.join("link"), "not a folder").unwrap();
    let restored = engine.restore("7".into()).await;
    assert!(matches!(
        restored,
        Err(heimdall_types::RestoreFailure::Unchanged(_))
    ));
    assert!(!engine.host.has_heard("privilegedProgram"));
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

/// Forgetting what was known is enough, and needs no connection.
#[tokio::test]
async fn a_damaged_identity_does_not_keep_backups_from_coming_back() {
    let engine = engine("no-identity");
    let link = engine.host.folder.join("link");
    fs::create_dir(&link).unwrap();
    fs::write(link.join("identity.json"), "damaged").unwrap();
    fs::write(link.join("history.json"), "{}").unwrap();
    engine.before_restoring().await.unwrap();
    assert!(!link.join("history.json").exists());

    // When not even that works, the reason is the one that Android gave.
    fs::create_dir_all(link.join("history.json/full")).unwrap();
    let reason = engine.before_restoring().await.unwrap_err();
    assert!(reason.contains("os error"), "{reason}");
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

/// What was known goes on being in doubt after a restore that nobody saw the end of, and
/// only until the program shows that it is over.
#[tokio::test]
async fn the_doubt_of_a_lost_restore_ends_with_a_later_request() {
    let engine = engine("lost-restore");
    let ok = Ok(r#"{"ok":{"anything":[]}}"#.to_owned());
    let taken = Ok(r#"{"error":"another one"}"#.to_owned());
    let lost = Err(Failure::Unsure("?".into()));
    engine.before_restoring().await.unwrap();
    engine.doubt_restore();
    let lineage = Lineage::open(&engine.host.folder.join("link")).unwrap();
    let is_followed = |times: u32| {
        let see = |content: u32| {
            let survey = world_as(&format!("print{content}"));
            let mark = lineage.mark();
            let histories = lineage.observe(&survey, mark).unwrap();
            histories.values().next().unwrap().ancestors().len()
        };
        see(times * 2);
        see(times * 2 + 1) > 0
    };
    assert!(!is_followed(1));

    let since = engine.unsure_restore().unwrap();
    let later = since + Duration::from_secs(60);
    for (request, asked, answer) in [
        // It may not have begun yet.
        (Request::Catalog, since, &ok),
        (Request::Catalog, later, &taken),
        (Request::Backups, later, &lost),
        // Answered even in the middle of a restore.
        (Request::ReadSaves, later, &ok),
        (Request::Survey, later, &ok),
    ] {
        engine.hear(&request, asked, answer);
        sleep(Duration::from_millis(50)).await;
        assert_eq!(engine.unsure_restore(), Some(since), "{request:?}");
    }
    assert!(!is_followed(2));

    // Another restore that did not begin says nothing of the first.
    engine.restore("7".into()).await.unwrap_err();
    assert!(engine.unsure_restore().is_some());
    assert!(!is_followed(3));

    // Not while another one goes on.
    let turn = engine.restore_turn().await;
    let since = engine.unsure_restore().unwrap();
    let later = since + Duration::from_secs(60);
    engine.hear(&Request::Backups, later, &ok);
    sleep(Duration::from_millis(50)).await;
    assert_eq!(engine.unsure_restore(), Some(since));
    drop(turn);
    let ended = async {
        // The first of the two is the one that is in place.
        let mut times = 4;
        while !is_followed(times) {
            times += 1;
            sleep(Duration::from_millis(20)).await;
        }
    };
    let limit = Duration::from_secs(30);
    assert!(timeout(limit, ended).await.is_ok());
    assert_eq!(engine.unsure_restore(), None);
    drop(lineage);
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

fn world_as(fingerprint: &str) -> Survey {
    let save = Save {
        id: "terraria/Worlds/earth.wld".into(),
        game: Game::Terraria,
        kind: SaveKind::World,
        name: "Earth".into(),
        saved_at: 1,
        size: 1,
        details: None,
        warning: None,
    };
    Survey {
        catalog: Catalog {
            versions: vec![Version {
                save,
                fingerprint: Some(fingerprint.into()),
            }],
            complete: vec![Game::Terraria],
            ..Catalog::default()
        },
        busy: vec![],
    }
}

/// As if it had been paired with another phone in an earlier run.
fn pair_with_another(engine: &Engine<FakeHost>) {
    let link = engine.host.folder.join("link");
    fs::create_dir_all(&link).unwrap();
    let peer = json!({ "key": "07".repeat(32), "name": "Moto", "addresses": [] });
    fs::write(link.join("peer.json"), peer.to_string()).unwrap();
}

/// Whether the other phone gets in, which is how a save is installed here.
async fn lets_in(port: u16) -> bool {
    TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .is_ok()
}

#[tokio::test]
async fn the_other_phone_cannot_get_in_with_the_app_closed() {
    let engine = engine("closed");
    pair_with_another(&engine);
    // The process is there for the work ahead, a widget or the tile.
    engine.start(false);
    sleep(Duration::from_millis(300)).await;
    assert!(engine.host.calls.lock().unwrap().is_empty());

    engine.set_on_screen(true);
    engine.host.hear("announce").await;
    let calls = engine.host.calls.lock().unwrap().clone();
    let announced = calls.iter().find(|(name, _)| name == "announce").unwrap();
    let port = u16::try_from(announced.1["port"].as_u64().unwrap()).unwrap();
    assert!(lets_in(port).await);

    engine.set_on_screen(false);
    engine.host.hear("stopNetwork").await;
    assert!(!lets_in(port).await);
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

#[tokio::test]
async fn starting_again_changes_nothing() {
    let engine = engine("twice");
    let tasks = || Handle::current().metrics().num_alive_tasks();
    engine.start(false);
    let once = tasks();
    assert!(once > 0);
    engine.start(true);
    assert_eq!(tasks(), once);
    sleep(Duration::from_millis(100)).await;
    assert!(engine.host.calls.lock().unwrap().is_empty());
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

/// A screen that is gone must not leave the work halfway.
#[tokio::test]
async fn what_changes_something_goes_on_without_whoever_asked() {
    for (name, slow, next) in [
        ("pair", "awaitPairingCode", "endPairing"),
        ("restore", "privilegedProgram", "findAdb"),
        ("accept", "privilegedProgram", "findAdb"),
        ("close", "privilegedProgram", "findAdb"),
    ] {
        let engine = slow_engine(name, Some(slow));
        let store = key_store(&engine.host).unwrap();
        store.confirm(&store.for_pairing().unwrap()).unwrap();
        let asked = tokio::spawn({
            let engine = engine.clone();
            async move {
                match name {
                    "pair" => drop(engine.pair().await),
                    "restore" => drop(engine.restore("7".into()).await),
                    "accept" => drop(engine.accept("Worlds/a.wld".into()).await),
                    _ => drop(engine.close_game(Game::Terraria).await),
                }
            }
        });
        engine.host.hear(slow).await;
        asked.abort();
        assert!(asked.await.unwrap_err().is_cancelled());
        assert!(!engine.host.has_heard(next));
        engine.host.answer.notify_one();
        engine.host.hear(next).await;
        fs::remove_dir_all(&engine.host.folder).unwrap();
    }
}

/// Hosts run these in tasks.
#[tokio::test]
async fn every_operation_can_move_between_threads() {
    fn assert_send(_: impl Send) {}
    let engine = engine("send");
    let arrival = || unreachable!();
    assert_send(engine.status());
    assert_send(engine.prepare_pairing());
    assert_send(engine.pair());
    assert_send(engine.read_saves());
    assert_send(engine.backups());
    assert_send(engine.restore(String::new()));
    assert_send(engine.accept(String::new()));
    assert_send(engine.close_game(Game::Stardew));
    assert_send(engine.peer());
    assert_send(engine.invite());
    assert_send(engine.wait_for_peer());
    assert_send(engine.scan_invitation());
    assert_send(engine.cancel_link());
    assert_send(engine.forget_peer());
    assert_send(engine.compare(true));
    assert_send(engine.sync(String::new(), vec![]));
    assert_send(engine.arrivals());
    assert_send(async { engine.use_arrival(arrival()).await });
    assert_send(engine.drop_arrival(String::new(), String::new()));
    assert_send(engine.set_works_ahead(true, true));
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

#[tokio::test]
async fn what_it_keeps_is_in_the_folder_that_the_host_gives() {
    let engine = engine("folder");
    assert_eq!(engine.peer().await, Ok(None));
    engine.prepare_pairing().await.unwrap();
    let mut kept: Vec<_> = fs::read_dir(&engine.host.folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    kept.sort();
    assert_eq!(kept, ["adb", "link"]);
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

#[tokio::test]
async fn a_press_waits_for_an_interface_that_missed_the_event() {
    let engine = engine("press");
    engine.set_on_screen(true);
    while engine.host.events.lock().unwrap().is_empty() {
        tokio::task::yield_now().await;
    }
    assert_eq!(*engine.host.events.lock().unwrap(), [Event::Shortcut]);
    assert_eq!(engine.take_shortcut().await, Ok(true));
    // The second came from Kotlin again, not from what was kept.
    let calls = || engine.host.calls.lock().unwrap().len();
    assert_eq!(calls(), 1);
    engine.take_shortcut().await.unwrap();
    assert_eq!(calls(), 2);
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

#[tokio::test]
async fn kotlin_hears_the_names_and_arguments_it_knows() {
    let engine = engine("names");
    assert_eq!(engine.link_state(), LinkState::Idle);
    engine.keep_list(GlanceList::default());
    let action = Action::OpenGameInfo(Game::Terraria);
    engine.perform(action).await.unwrap();
    engine.set_works_ahead(true, true).await.unwrap();
    let calls = engine.host.calls.lock().unwrap().clone();
    let expected = [
        ("openGameInfo", json!({ "game": Game::Terraria })),
        ("setWorksAhead", json!({ "on": true, "sends": true })),
    ];
    assert_eq!(calls, expected.map(|(name, value)| (name.into(), value)));
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

fn announced_port(engine: &Engine<FakeHost>) -> u16 {
    let calls = engine.host.calls.lock().unwrap();
    let announced = calls.iter().find(|(name, _)| name == "announce").unwrap();
    u16::try_from(announced.1["port"].as_u64().unwrap()).unwrap()
}

/// Android may lose the camera or the permission with its screen.
#[tokio::test]
async fn a_request_that_android_lost_does_not_keep_the_phone_listening() {
    for (name, slow) in [("camera", "scan"), ("permission", "allowLocalNetwork")] {
        let engine = slow_engine(name, Some(slow));
        pair_with_another(&engine);
        engine.start(true);
        engine.host.hear("announce").await;
        let port = announced_port(&engine);
        let asked = tokio::spawn({
            let engine = engine.clone();
            async move {
                match name {
                    "camera" => engine.scan_invitation().await.is_ok(),
                    _ => engine.invite().await.is_ok(),
                }
            }
        });
        engine.host.hear(slow).await;
        // The person leaves the pairing, and then the app.
        engine.cancel_link().await.unwrap();
        engine.set_on_screen(false);
        engine.host.hear("stopNetwork").await;
        assert!(!lets_in(port).await, "{name}");
        // Leaving the camera is no failure.
        let answer = timeout(Duration::from_secs(1), asked).await;
        assert_eq!(answer.expect("still asking").unwrap(), name == "camera");
        fs::remove_dir_all(&engine.host.folder).unwrap();
    }
}

#[tokio::test]
async fn no_game_is_closed_during_a_copy() {
    let engine = engine("copying");
    let store = key_store(&engine.host).unwrap();
    store.confirm(&store.for_pairing().unwrap()).unwrap();
    let copying = LinkState::Copying {
        leads: false,
        save_id: "a".into(),
        name: "a".into(),
        direction: Direction::Receive,
        done: 0,
        total: 1,
    };
    engine
        .connection
        .copies()
        .observe(&copying, || engine.connection.presence().cover());
    let refused = engine.close_game(Game::Terraria).await.unwrap_err();
    assert!(refused.contains("cópia"), "{refused}");
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_press_is_forgotten_when_nobody_takes_it() {
    let engine = engine("old-press");
    engine.set_on_screen(true);
    while engine.host.events.lock().unwrap().is_empty() {
        sleep(Duration::from_millis(1)).await;
    }
    let calls = || engine.host.calls.lock().unwrap().len();
    let before = calls();
    sleep(Duration::from_secs(3600)).await;
    engine.take_shortcut().await.unwrap();
    // It had to ask Kotlin, which knows of newer ones.
    assert_eq!(calls(), before + 1);
    fs::remove_dir_all(&engine.host.folder).unwrap();
}

#[test]
fn a_send_of_nothing_is_an_error_and_unread_games_are_told() {
    let version = Version {
        save: Save {
            id: "a".into(),
            game: Game::Terraria,
            kind: SaveKind::World,
            name: "a".into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning: None,
        },
        fingerprint: Some("one".into()),
    };
    let empty = Catalog::default();
    let unread = Catalog {
        unread: vec![Game::Stardew],
        ..Catalog::default()
    };
    let partial = Catalog {
        versions: vec![version],
        ..unread.clone()
    };
    let none = to_send(empty, None).unwrap_err();
    let failed = to_send(unread, None).unwrap_err();
    assert_ne!(none, failed);
    let (versions, unread) = to_send(partial.clone(), None).unwrap();
    assert_eq!((versions.len(), unread), (1, vec![Game::Stardew]));
    let (_, unread) = to_send(partial.clone(), Some("a")).unwrap();
    assert_eq!(unread, []);
    assert!(to_send(partial, Some("b")).is_err());
}
