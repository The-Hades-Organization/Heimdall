//! With a Kotlin side, an engine and another phone that are not there.

pub mod keeper;

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use heimdall_engine::{Engine, Event, Host};
use heimdall_types::{
    Access, Choice, Colors, Comparison, Conflict, Copied, Direction, Game, LinkState, Peer, Plan,
    Report, Save, SaveKind, Snapshot, Status, Verdict,
};
use heimdall_view::outlook::{Decision, Phase, Pick};
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc};
use tokio::time::sleep;

use crate::{Kotlin, Phone, Reading, Session, Waiting, Work};

struct FakeKotlin {
    folder: PathBuf,
    waiting: Arc<Waiting>,
    calls: Arc<Mutex<Vec<(i64, String, String)>>>,
}

impl Kotlin for FakeKotlin {
    fn private_folder(&self) -> PathBuf {
        self.folder.clone()
    }

    fn package(&self) -> String {
        "some.package".into()
    }

    /// Answers from another thread, as Android does. `find` gets no answer by itself.
    fn send(&self, id: i64, command: &str, payload: &str) -> Result<(), String> {
        let call = (id, command.into(), payload.into());
        self.calls.lock().unwrap().push(call);
        let answer = match command {
            "find" => return Ok(()),
            "announce" => return Err("no such class".into()),
            "colors" => Ok("{}".into()),
            "scan" => Err("A câmera não abriu.".into()),
            "phone" => Ok(json!({ "name": "Galaxy", "addresses": [] }).to_string()),
            "worksAhead" => Ok(json!({ "on": true, "sends": false, "refused": false }).to_string()),
            "takeShortcut" => Ok(json!({ "pressed": true }).to_string()),
            _ => Ok("null".into()),
        };
        let waiting = self.waiting.clone();
        std::thread::spawn(move || waiting.answer(id, answer));
        Ok(())
    }
}

type Events = mpsc::UnboundedReceiver<Event>;

fn phone(name: &str) -> (Phone<FakeKotlin>, Arc<Waiting>, Events) {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.tmp/heimdall-host-tests")
        .join(format!("{}-{name}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let waiting = Arc::new(Waiting::default());
    let kotlin = FakeKotlin {
        folder,
        waiting: waiting.clone(),
        calls: Arc::default(),
    };
    let (sender, events) = mpsc::unbounded_channel();
    let phone = Phone::new(kotlin, waiting.clone(), Handle::current(), sender);
    (phone, waiting, events)
}

#[tokio::test]
async fn each_answer_reaches_who_asked_in_any_order() {
    let (phone, waiting, _events) = phone("order");
    let phone = Arc::new(phone);
    let ask = |id: &'static str| {
        let phone = phone.clone();
        tokio::spawn(async move { phone.call::<String>("find", json!({ "id": id })).await })
    };
    let (first, second) = (ask("a"), ask("b"));
    let calls = loop {
        let calls = phone.kotlin().calls.lock().unwrap().clone();
        if calls.len() == 2 {
            break calls;
        }
        tokio::task::yield_now().await;
    };
    for (id, _, payload) in calls.iter().rev() {
        let answer = if payload.contains("\"a\"") {
            "\"for a\""
        } else {
            "\"for b\""
        };
        waiting.answer(*id, Ok(answer.into()));
        // The second answer to the same call has nowhere to go.
        waiting.answer(*id, Err("late".into()));
    }
    assert_eq!(first.await.unwrap(), Ok("for a".into()));
    assert_eq!(second.await.unwrap(), Ok("for b".into()));
    fs::remove_dir_all(phone.private_folder().unwrap()).unwrap();
}

#[tokio::test]
async fn a_failure_is_ready_for_the_person_to_read() {
    let (phone, _, _events) = phone("failure");
    let scan = phone.call::<()>("scan", ()).await;
    assert_eq!(scan, Err("A câmera não abriu.".into()));
    // Neither what was never sent nor what is not a `Peer` is a success.
    let unsent = phone.call::<()>("announce", ()).await.unwrap_err();
    let unreadable = phone.call::<Peer>("colors", ()).await.unwrap_err();
    assert_eq!(unsent, unreadable);
    assert!(unsent.starts_with("O Heimdall não conseguiu falar com o Android."));
    assert_eq!(phone.call::<()>("stopNetwork", ()).await, Ok(()));
    let payloads: Vec<_> = phone.kotlin().calls.lock().unwrap().clone();
    assert!(payloads.iter().all(|(_, _, payload)| payload == "null"));
    fs::remove_dir_all(phone.private_folder().unwrap()).unwrap();
}

#[tokio::test]
async fn the_engine_runs_on_this_host() {
    let (phone, _, mut events) = phone("engine");
    let folder = phone.private_folder().unwrap();
    let engine = Engine::new(phone);
    assert_eq!(engine.peer().await, Ok(None));
    assert!(folder.join("link").is_dir());
    engine.set_on_screen(true);
    assert_eq!(events.recv().await, Some(Event::Shortcut));
    assert_eq!(engine.take_shortcut().await, Ok(true));
    fs::remove_dir_all(folder).unwrap();
}

/// Heimdall finds what it kept until 1.5, and the prototype beside it touches none of it.
#[test]
fn each_app_keeps_its_own_in_its_own_folders() {
    use heimdall_core::{backup, transfer};
    let config: serde_json::Value = serde_json::from_str(include_str!("../../nsh.json")).unwrap();
    // `prototype.sh` may have changed the file already.
    let id = config["id"].as_str().unwrap().trim_end_matches(".nsh");
    assert_eq!(id, "dev.hades.heimdall");
    let suffix = if cfg!(feature = "prototype") {
        ".nsh"
    } else {
        ""
    };
    let id = format!("{id}{suffix}");
    let own = format!("/sdcard/Android/data/{id}/files/");
    for (path, name) in [
        (transfer::OUTBOX, "outbox"),
        (transfer::INBOX, "inbox"),
        (transfer::AHEAD, "ahead"),
        // Backups from here would be moved to the store of this app.
        (backup::OLD_STORE, "backups"),
    ] {
        assert_eq!(path, format!("{own}{name}"));
    }
    // What the screen says is where they are.
    let store = format!("/sdcard/Documents/{}/backups", crate::BACKUPS_FOLDER);
    assert_eq!(backup::STORE, store);
}

/// A wrong name here is only noticed by a phone.
#[test]
fn kotlin_and_rust_agree_on_the_bridge() {
    let kotlin = include_str!("../../android/src/main/java/dev/hades/heimdall/bridge/NshBridge.kt");
    let rust = include_str!("../../src/bridge.rs");
    for function in ["answer", "screen"] {
        assert!(kotlin.contains(&format!("external fun {function}(")));
        let native = format!("fn Java_dev_hades_heimdall_bridge_NshBridge_{function}(");
        assert!(rust.contains(&native), "missing {native}");
    }
    for (name, state) in [
        ("STOPPED", 0),
        ("STARTED", 1),
        ("PAUSED", 2),
        ("RESUMED", 3),
    ] {
        assert!(kotlin.contains(&format!("const val {name} = {state}\n")));
        assert!(rust.contains(&format!("const {name}: jint = {state};")));
    }
}

/// What the fake Drive answers.
#[derive(Default)]
pub struct FakeDrive {
    pub state: Mutex<Option<heimdall_types::CloudState>>,
    pub sign_in: Mutex<Option<heimdall_types::DriveTrouble>>,
    pub failing: Mutex<Vec<String>>,
    pub unread: Mutex<Vec<Game>>,
    pub lists: AtomicU32,
    pub auto: Mutex<heimdall_types::CloudAuto>,
    /// A send waits for the test.
    pub is_slow: AtomicBool,
}

/// An engine that does what the test says.
#[derive(Default)]
pub struct FakeWork {
    pub screens: crate::tests_screens::FakeScreens,
    pub drive: FakeDrive,
    plans: Mutex<VecDeque<Plan>>,
    synced: Mutex<Vec<(String, Vec<Choice>)>>,
    pub compared: Mutex<Vec<bool>>,
    /// A sync waits for it.
    pub may_end: Notify,
    breaks: Mutex<Option<&'static str>>,
    pub keeps: keeper::Keeps,
}

impl Work for FakeWork {
    async fn status(&self) -> Result<Status, String> {
        let status = self.screens.status.lock().unwrap().clone();
        Ok(status.unwrap_or_else(ready))
    }

    async fn read_saves(&self) -> Result<Snapshot, String> {
        Ok(self.keeps.snapshot.lock().unwrap().clone())
    }

    async fn peer(&self) -> Result<Option<Peer>, String> {
        let peer = self.screens.peer.lock().unwrap().clone();
        Ok(peer.unwrap_or_else(|| Some(other())))
    }

    async fn compare(&self, may_ask: bool) -> Result<Plan, String> {
        self.compared.lock().unwrap().push(may_ask);
        let plan = self.plans.lock().unwrap().pop_front();
        // Longer for the first, so that its answer comes after that of the second.
        let wait = match plan.as_ref().map(|plan| &*plan.id) {
            Some("slow") => 50,
            Some("lost") => 1_000_000_000,
            _ => 1,
        };
        sleep(Duration::from_millis(wait)).await;
        plan.ok_or_else(|| "Não achei o outro celular.".into())
    }

    async fn sync(&self, plan_id: String, choices: Vec<Choice>) -> Result<Report, String> {
        self.synced.lock().unwrap().push((plan_id, choices));
        self.may_end.notified().await;
        match *self.breaks.lock().unwrap() {
            Some("panic") => panic!("the sync broke"),
            Some(reason) => return Err(reason.into()),
            None => {}
        }
        Ok(Report {
            copied: vec![copied("farm"), copied("hero")],
            others_same: true,
            open_here: None,
        })
    }

    fn link_state(&self) -> LinkState {
        LinkState::Idle
    }

    async fn colors(&self) -> Result<Colors, String> {
        Err("no colors".into())
    }

    async fn take_shortcut(&self) -> Result<bool, String> {
        Ok(std::mem::take(&mut *self.keeps.is_pressed.lock().unwrap()))
    }

    fn set_on_screen(&self, _on_screen: bool) {}
}

pub fn ready() -> Status {
    Status {
        access: Access {
            paired: true,
            connected: true,
        },
        developer_options: true,
        wireless_debugging: Some(true),
        on_wifi: true,
        games: vec![],
    }
}

pub fn other() -> Peer {
    Peer {
        id: "other".into(),
        name: "Moto".into(),
    }
}

pub fn copied(id: &str) -> Copied {
    Copied {
        save_id: id.into(),
        direction: Direction::Send,
        failure: None,
        replaced: None,
    }
}

/// One save to send and one that asks.
pub fn plan(id: &str, saved_at: u64) -> Plan {
    let comparison = |id: &str, verdict| {
        let save = Save {
            id: id.into(),
            game: Game::Terraria,
            kind: SaveKind::Character,
            name: id.into(),
            saved_at,
            size: 1,
            details: None,
            warning: None,
        };
        Comparison {
            save_id: id.into(),
            here: Some(save.clone()),
            there: Some(save),
            verdict,
        }
    };
    Plan {
        id: id.into(),
        peer: other(),
        comparisons: vec![
            comparison("farm", Verdict::Go(Direction::Send)),
            comparison("hero", Verdict::Ask(Conflict::BothChanged)),
        ],
        unread_there: vec![],
    }
}

pub fn session(plans: impl IntoIterator<Item = Plan>) -> Arc<Session<FakeWork>> {
    let work = FakeWork {
        plans: Mutex::new(plans.into_iter().collect()),
        ..FakeWork::default()
    };
    Session::new(work, Handle::current())
}

fn phase(reading: &Reading) -> Option<&Phase> {
    Some(&reading.outlook.as_ref()?.phase)
}

pub async fn until(session: &Arc<Session<FakeWork>>, is_it: impl Fn(&Phase) -> bool) -> Reading {
    let mut reading = session.follow();
    let reading = reading.wait_for(|reading| phase(reading).is_some_and(&is_it));
    tokio::time::timeout(Duration::from_secs(3600), reading)
        .await
        .expect("it never got there")
        .unwrap()
        .clone()
}

pub fn is_planned(id: &str) -> impl Fn(&Phase) -> bool {
    move |phase| matches!(phase, Phase::Planned(plan) if plan.id == id)
}

/// The question of the plans with that `saved_at`.
fn hero(saved_at: u64) -> Comparison {
    let comparisons = plan("any", saved_at).comparisons;
    let mut heroes = comparisons.into_iter().filter(|c| c.save_id == "hero");
    heroes.next().unwrap()
}

const KEEP_THIS: Decision = Decision::Copy(Direction::Send);

#[tokio::test(start_paused = true)]
async fn opening_reads_and_compares_and_a_sync_takes_the_answers_once() {
    let session = session([plan("one", 1)]);
    // Nothing to answer yet, and nothing to copy.
    session.decide(&hero(1), KEEP_THIS);
    session.sync();
    session.set_shown(true);
    let reading = until(&session, is_planned("one")).await;
    assert_eq!(reading.panel().title, "Qual hero vale?");
    assert_eq!(*session.work().compared.lock().unwrap(), [false]);
    session.decide(&hero(1), KEEP_THIS);
    session.sync();
    session.sync();
    until(&session, |phase| matches!(phase, Phase::Syncing { .. })).await;
    session.work().may_end.notify_one();
    let done = until(&session, |phase| matches!(phase, Phase::Finished { .. })).await;
    assert_eq!(done.panel().title, "Tudo igual nos dois");
    let choice = Choice {
        save_id: "hero".into(),
        direction: Direction::Send,
    };
    assert_eq!(
        *session.work().synced.lock().unwrap(),
        [("one".into(), vec![choice])]
    );
}

#[tokio::test(start_paused = true)]
async fn a_question_without_an_answer_is_never_copied() {
    let session = session([plan("one", 1), plan("two", 1)]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    session.sync();
    until(&session, |phase| matches!(phase, Phase::Syncing { .. })).await;
    session.work().may_end.notify_one();
    // What is left is asked again, in a new plan.
    until(&session, is_planned("two")).await;
    assert_eq!(
        *session.work().synced.lock().unwrap(),
        [("one".into(), vec![])]
    );
}

#[tokio::test(start_paused = true)]
async fn an_older_comparison_changes_nothing() {
    let session = session([plan("slow", 1), plan("new", 2)]);
    session.set_shown(true);
    while session.work().compared.lock().unwrap().is_empty() {
        sleep(Duration::from_millis(1)).await;
    }
    session.reload(true);
    until(&session, is_planned("new")).await;
    sleep(Duration::from_secs(1)).await;
    let reading = session.follow().borrow().clone();
    assert!(phase(&reading).is_some_and(is_planned("new")));
    assert_eq!(*session.work().compared.lock().unwrap(), [false, true]);
}

#[tokio::test(start_paused = true)]
async fn an_answer_holds_only_while_the_save_is_the_same() {
    for (saved_at, holds) in [(1, true), (2, false)] {
        let session = session([plan("one", 1), plan("two", saved_at)]);
        session.set_shown(true);
        until(&session, is_planned("one")).await;
        session.decide(&hero(1), KEEP_THIS);
        session.reload(true);
        let reading = until(&session, is_planned("two")).await;
        assert_eq!(!reading.outlook.unwrap().decisions.is_empty(), holds);
    }
}

#[tokio::test(start_paused = true)]
async fn a_sync_that_breaks_or_goes_silent_is_never_a_success() {
    for (breaks, answers) in [("panic", true), ("O jogo está aberto.", true), ("", false)] {
        let session = session([plan("one", 1)]);
        *session.work().breaks.lock().unwrap() = Some(breaks);
        session.set_shown(true);
        until(&session, is_planned("one")).await;
        session.sync();
        if answers {
            session.work().may_end.notify_one();
        }
        let reading = until(&session, |phase| matches!(phase, Phase::Stopped { .. })).await;
        let expected = match breaks {
            "O jogo está aberto." => "A sincronização não começou",
            _ => "Sem resposta da sincronização",
        };
        assert_eq!(reading.panel().title, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_copy_goes_on_without_a_screen_and_its_result_waits() {
    let session = session([plan("one", 1), plan("two", 1)]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    session.decide(&hero(1), KEEP_THIS);
    session.sync();
    session.set_shown(false);
    // Coming back in the middle does not touch it.
    session.set_shown(true);
    session.set_shown(false);
    sleep(Duration::from_secs(5)).await;
    session.work().may_end.notify_one();
    until(&session, |phase| matches!(phase, Phase::Finished { .. })).await;
    sleep(Duration::from_secs(1)).await;
    session.set_shown(true);
    sleep(Duration::from_secs(1)).await;
    let reading = session.follow().borrow().clone();
    assert!(matches!(phase(&reading), Some(Phase::Finished { .. })));
    // The next return compares again.
    session.set_shown(false);
    session.set_shown(true);
    until(&session, is_planned("two")).await;
}

#[tokio::test(start_paused = true)]
async fn the_copy_of_the_other_phone_shows_here_and_ends() {
    let session = session([plan("one", 1)]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    let copying = LinkState::Copying {
        leads: false,
        save_id: "farm".into(),
        name: "farm".into(),
        direction: Direction::Receive,
        done: 1,
        total: 2,
    };
    session.on_event(Event::Link(copying));
    until(&session, |phase| *phase == Phase::Serving).await;
    // No copy may start now.
    session.sync();
    session.on_event(Event::Link(LinkState::Idle));
    until(&session, |phase| *phase == Phase::Served).await;
    assert!(session.work().synced.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_never_comes_does_not_hold_the_screen() {
    let session = session([plan("lost", 1), plan("two", 1)]);
    session.set_shown(true);
    let is_over = |phase: &Phase| matches!(phase, Phase::NotCompared { .. });
    let reading = until(&session, is_over).await;
    assert!(!reading.is_busy);
    session.reload(true);
    until(&session, is_planned("two")).await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_about_other_versions_is_no_answer() {
    let session = session([plan("one", 1), plan("two", 2)]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    let pick = Pick::new(hero(1), Direction::Send);
    assert_eq!(pick.of(&hero(1)), Some(Direction::Send));
    session.reload(false);
    // The sheet stayed open, with what was marked before somebody played.
    let reading = until(&session, is_planned("two")).await;
    let shown = reading.outlook.unwrap().comparison("hero").unwrap().clone();
    assert_eq!(pick.of(&shown), None);
    assert!(!session.decide(&hero(1), KEEP_THIS));
    assert!(
        session
            .follow()
            .borrow()
            .outlook
            .as_ref()
            .unwrap()
            .decisions
            .is_empty()
    );
    assert!(session.decide(&shown, KEEP_THIS));

    // The same for the button that copies.
    session.sync_seen("one");
    sleep(Duration::from_secs(1)).await;
    assert!(session.work().synced.lock().unwrap().is_empty());
    session.sync_seen("two");
    until(&session, |phase| matches!(phase, Phase::Syncing { .. })).await;
}
