//! The engine with a host that is not Tauri, as the contract at the top of the crate says.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use heimdall_types::{Action, Game, GlanceList, LinkState};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::{Engine, Event, Host};

struct FakeHost {
    folder: PathBuf,
    calls: Mutex<Vec<(String, Value)>>,
    events: Mutex<Vec<Event>>,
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
        let answer = match command {
            "phone" => json!({ "name": "Galaxy", "addresses": [] }),
            "takeShortcut" => json!({ "pressed": true }),
            _ => Value::Null,
        };
        serde_json::from_value(answer).map_err(|_| "no answer".into())
    }

    fn tell(&self, event: Event) {
        self.events.lock().unwrap().push(event);
    }
}

fn engine(name: &str) -> Arc<Engine<FakeHost>> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.tmp/heimdall-engine-tests")
        .join(format!("{}-{name}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    Engine::new(FakeHost {
        folder,
        calls: Mutex::default(),
        events: Mutex::default(),
    })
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
