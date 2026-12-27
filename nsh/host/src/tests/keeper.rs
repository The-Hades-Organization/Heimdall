//! Backups, restores, and what the rest of the phone shows and asks.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use heimdall_engine::Event;
use heimdall_types::{
    Ahead, Backup, Backups, FolderState, Game, GameSaves, Glance, GlanceList, GlanceSide,
    RestoreFailure, Restored, Shortcuts, Snapshot, Verdict, WidgetKind,
};
use heimdall_view::outlook::Phase;
use heimdall_view::restore::{Errand, Request, Stage};
use heimdall_view::shortcuts::Shortcut;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::sleep;

use super::{FakeWork, is_planned, plan, session, until};
use crate::{Closed, Cover, GoogleAccount, Keeper, Note, Reading, Session, Shelf, WithDrive};

#[derive(Default)]
pub struct Keeps {
    pub is_pressed: Mutex<bool>,
    pub snapshot: Mutex<Snapshot>,
    pub folder: Option<PathBuf>,
    /// What each restore answers, the first one last.
    pub answers: Mutex<Vec<Result<Restored, RestoreFailure>>>,
    pub restored: Mutex<Vec<String>>,
    /// A restore waits for it.
    pub may_restore: Notify,
    accepted: AtomicUsize,
    glances: Mutex<Vec<Glance>>,
    lists: Mutex<Vec<GlanceList>>,
    ahead: Mutex<Ahead>,
    shortcuts: Mutex<Shortcuts>,
}

impl Keeper for FakeWork {
    fn folder(&self) -> Option<PathBuf> {
        self.keeps.folder.clone()
    }

    async fn backups(&self) -> Result<Backups, String> {
        Ok(Backups {
            backups: vec![backup()],
            left_behind: 1,
            not_moved: None,
        })
    }

    async fn restore(&self, id: String) -> Result<Restored, RestoreFailure> {
        self.keeps.restored.lock().unwrap().push(id);
        self.keeps.may_restore.notified().await;
        let answer = self.keeps.answers.lock().unwrap().pop();
        answer.expect("the restore broke")
    }

    async fn accept(&self, _id: String) -> Result<(), RestoreFailure> {
        self.keeps.accepted.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn show_glance(&self, glance: Glance) -> Result<(), String> {
        self.keeps.glances.lock().unwrap().push(glance);
        Ok(())
    }

    fn keep_list(&self, list: GlanceList) {
        self.keeps.lists.lock().unwrap().push(list);
    }

    async fn works_ahead(&self) -> Result<Ahead, String> {
        Ok(*self.keeps.ahead.lock().unwrap())
    }

    async fn set_works_ahead(&self, on: bool, sends: bool) -> Result<(), String> {
        *self.keeps.ahead.lock().unwrap() = Ahead {
            on,
            sends,
            refused: false,
        };
        Ok(())
    }

    async fn shortcuts(&self) -> Result<Shortcuts, String> {
        Ok(self.keeps.shortcuts.lock().unwrap().clone())
    }

    async fn add_shortcut(&self, shortcut: Shortcut) -> Result<bool, String> {
        // Longer than any limit: the person is reading.
        sleep(Duration::from_secs(3_000)).await;
        let mut there = self.keeps.shortcuts.lock().unwrap();
        match shortcut {
            Shortcut::Tile => there.tile = Some(true),
            Shortcut::Widget(kind) => there.added.push(kind),
        }
        Ok(true)
    }
}

/// Of the save `farm` of the plans.
fn backup() -> Backup {
    let mut save = plan("one", 1).comparisons[0].here.clone().unwrap();
    save.saved_at = 7;
    Backup {
        id: "old".into(),
        created_at: 8,
        save,
    }
}

pub fn request() -> Request {
    Request {
        errand: Errand::Restore("old".into()),
        save_name: "farm".into(),
        game: Game::Terraria,
        question: Some("?".into()),
    }
}

/// Nothing to ask, so a shortcut may copy it.
pub fn sure_plan(id: &str) -> heimdall_types::Plan {
    let mut plan = plan(id, 1);
    plan.comparisons.truncate(1);
    plan
}

async fn shelf(session: &Arc<Session<FakeWork>>, is_it: impl Fn(&Shelf) -> bool) -> Reading {
    let mut reading = session.follow();
    let reading = reading.wait_for(|reading| is_it(&reading.shelf));
    let limit = Duration::from_secs(3600);
    let reading = tokio::time::timeout(limit, reading).await;
    reading.expect("it never got there").unwrap().clone()
}

fn stage(shelf: &Shelf) -> Option<&Stage> {
    shelf.dialog.as_ref().map(|(_, stage)| stage)
}

fn has_failed(shelf: &Shelf) -> bool {
    stage(shelf).is_some_and(Stage::has_failed)
}

#[tokio::test(start_paused = true)]
async fn a_restore_needs_a_yes_happens_once_and_can_be_undone() {
    let session = session([plan("one", 1), plan("two", 1), plan("three", 1)]);
    session.set_shown(true);
    let reading = shelf(&session, |shelf| shelf.backups.is_some()).await;
    assert_eq!(reading.shelf.count_of("farm"), 1);
    assert_eq!(reading.shelf.left_behind, 1);
    let mut notes = session.notes();
    let restored = || session.work().keeps.restored.lock().unwrap().clone();

    // Nothing to say yes to.
    session.confirm_restore();
    session.ask_restore(request());
    session.dismiss_restore();
    session.confirm_restore();
    session.ask_restore(request());
    sleep(Duration::from_secs(1)).await;
    assert!(restored().is_empty());

    let done = Restored {
        replaced: Some("replaced".into()),
    };
    *session.work().keeps.answers.lock().unwrap() = vec![Ok(Restored::default()), Ok(done)];
    session.confirm_restore();
    session.confirm_restore();
    // Closing it now would look like giving up.
    session.dismiss_restore();
    shelf(&session, Shelf::is_running).await;
    // Neither a copy nor another return competes with it.
    session.sync();
    session.set_shown(false);
    session.set_shown(true);
    sleep(Duration::from_secs(1)).await;
    assert_eq!(restored(), ["old"]);
    assert!(session.work().synced.lock().unwrap().is_empty());
    session.work().keeps.may_restore.notify_one();
    shelf(&session, |shelf| shelf.dialog.is_none()).await;
    until(&session, is_planned("two")).await;
    let undo = loop {
        if let Note::Done { text, undo } = notes.recv().await.unwrap() {
            assert_eq!(text, "Backup de farm restaurado");
            break undo.unwrap();
        }
    };
    session.undo_restore(undo);
    session.work().keeps.may_restore.notify_one();
    let undone = loop {
        if let Note::Done { text, undo } = notes.recv().await.unwrap() {
            assert_eq!(undo, None);
            break text;
        }
    };
    assert_eq!(undone, "Restauração de farm desfeita");
    assert_eq!(restored(), ["old", "replaced"]);
}

#[tokio::test(start_paused = true)]
async fn a_restore_without_a_clear_answer_is_never_repeated() {
    let unsure = RestoreFailure::Unsure("Confira o save.".into());
    let unchanged = RestoreFailure::Unchanged("Feche o jogo.".into());
    // The one that breaks and the one that never answers may also have changed the save.
    for (answer, answers, may_repeat) in [
        (Some(unchanged), true, true),
        (Some(unsure), true, false),
        (None, true, false),
        (None, false, false),
    ] {
        let session = session([]);
        *session.work().keeps.answers.lock().unwrap() = answer.map(Err).into_iter().collect();
        session.ask_restore(request());
        session.confirm_restore();
        if answers {
            session.work().keeps.may_restore.notify_one();
        }
        shelf(&session, has_failed).await;
        session.confirm_restore();
        sleep(Duration::from_secs(1)).await;
        let count = session.work().keeps.restored.lock().unwrap().len();
        assert_eq!(count, if may_repeat { 2 } else { 1 });
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_is_restored_during_a_copy() {
    let session = session([plan("one", 1)]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    let mut notes = session.notes();
    // Asked before the copy, answered in the middle of it.
    session.ask_restore(request());
    session.sync();
    until(&session, |phase| matches!(phase, Phase::Syncing { .. })).await;
    session.confirm_restore();
    session.undo_restore(request());
    sleep(Duration::from_secs(1)).await;
    assert!(session.work().keeps.restored.lock().unwrap().is_empty());
    let note = notes.recv().await.unwrap();
    assert_eq!(note, Note::Notice("Espere a cópia terminar.".into()));
}

#[tokio::test(start_paused = true)]
async fn accepting_a_save_in_pieces_offers_no_undo() {
    let session = session([]);
    let mut notes = session.notes();
    let save = backup().save;
    session.ask_restore(Request::accept(&save));
    session.confirm_restore();
    let note = notes.recv().await.unwrap();
    let text = "Aviso de farm resolvido".into();
    assert_eq!(note, Note::Done { text, undo: None });
    assert_eq!(session.work().keeps.accepted.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn the_widgets_hear_of_each_comparison_and_doubt_what_a_restore_touches() {
    let session = session([plan("one", 1)]);
    let comparisons = plan("one", 1).comparisons;
    session.work().keeps.snapshot.lock().unwrap().games = vec![GameSaves {
        game: Game::Terraria,
        folder: FolderState::Read,
        interrupted: false,
        interrupted_saves: vec![],
        saves: comparisons.into_iter().filter_map(|c| c.here).collect(),
        untouched: vec![],
    }];
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    sleep(Duration::from_secs(1)).await;
    let glance = session.work().keeps.glances.lock().unwrap().pop().unwrap();
    assert_eq!(glance.title, "Qual hero vale?");
    assert_eq!(glance.counterpart.as_deref(), Some("Moto"));
    assert!(glance.compared_at.is_some());

    *session.work().keeps.answers.lock().unwrap() = vec![];
    session.ask_restore(request());
    session.confirm_restore();
    // Before the restore ends, and even if the app dies in it.
    let list = session.work().keeps.lists.lock().unwrap().pop().unwrap();
    let farm = list.games[0].saves.iter().find(|save| save.id == "farm");
    assert_eq!(farm.unwrap().side, GlanceSide::Unknown);
}

pub async fn press(session: &Arc<Session<FakeWork>>) {
    *session.work().keeps.is_pressed.lock().unwrap() = true;
    session.on_event(Event::Shortcut);
    sleep(Duration::from_millis(100)).await;
}

pub fn synced(session: &Arc<Session<FakeWork>>) -> Vec<String> {
    let synced = session.work().synced.lock().unwrap();
    synced.iter().map(|(id, _)| id.clone()).collect()
}

#[tokio::test(start_paused = true)]
async fn a_shortcut_copies_what_leaves_no_doubt() {
    let session = session([sure_plan("one"), sure_plan("two")]);
    let mut notes = session.notes();
    session.set_shown(true);
    // The comparison of the return is the one that the tap asks for.
    press(&session).await;
    until(&session, |phase| matches!(phase, Phase::Syncing { .. })).await;
    assert_eq!(synced(&session), ["one"]);
    assert_eq!(notes.recv().await.unwrap(), Note::GoHome);
    // Another tap in the middle starts nothing.
    press(&session).await;
    session.work().may_end.notify_one();
    until(&session, |phase| matches!(phase, Phase::Finished { .. })).await;
    sleep(Duration::from_secs(60)).await;
    press(&session).await;
    until(&session, |phase| matches!(phase, Phase::Syncing { .. })).await;
    assert_eq!(synced(&session), ["one", "two"]);
}

#[tokio::test(start_paused = true)]
async fn opening_the_app_never_copies_by_itself() {
    let session = session([sure_plan("one")]);
    session.on_event(Event::Shortcut);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    sleep(Duration::from_secs(60)).await;
    assert!(synced(&session).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_shortcut_leaves_a_question_to_the_person() {
    // One about a save, and one about a save that may be damaged.
    let mut damaged = sure_plan("two");
    if let Some(save) = &mut damaged.comparisons[0].there {
        save.warning = Some(heimdall_types::Warning::Incomplete);
    }
    let mut unread = sure_plan("three");
    unread.unread_there = vec![Game::Stardew];
    let mut blocked = sure_plan("four");
    blocked.comparisons.push(heimdall_types::Comparison {
        save_id: "other".into(),
        here: None,
        there: None,
        verdict: Verdict::Blocked(heimdall_types::Obstacle::NoFolderHere),
    });
    for plan in [plan("one", 1), damaged, unread, blocked] {
        let id = plan.id.clone();
        let session = session([plan]);
        session.set_shown(true);
        press(&session).await;
        until(&session, is_planned(&id)).await;
        sleep(Duration::from_secs(1)).await;
        assert!(synced(&session).is_empty(), "{id}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_shortcut_waits_for_no_dialog_and_no_one_else() {
    for cover in [Cover::Sheet, Cover::Backups, Cover::Errand] {
        let session = session([sure_plan("one"), sure_plan("two")]);
        session.set_shown(true);
        until(&session, is_planned("one")).await;
        sleep(Duration::from_secs(10)).await;
        session.set_cover(cover);
        // The interface did not close what is over the main screen.
        press(&session).await;
        sleep(Duration::from_secs(1)).await;
        assert!(synced(&session).is_empty(), "{cover:?}");
    }
    // The dialog of a restore is an errand too.
    let session = session([sure_plan("one"), sure_plan("two")]);
    session.set_shown(true);
    until(&session, is_planned("one")).await;
    sleep(Duration::from_secs(10)).await;
    session.ask_restore(request());
    press(&session).await;
    assert!(synced(&session).is_empty());
    assert_eq!(session.work().compared.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn leaving_the_app_gives_up_the_copy_of_a_tap() {
    let session = session([sure_plan("slow")]);
    session.set_shown(true);
    *session.work().keeps.is_pressed.lock().unwrap() = true;
    session.on_event(Event::Shortcut);
    // The comparison takes longer than this.
    sleep(Duration::from_millis(10)).await;
    session.set_shown(false);
    sleep(Duration::from_secs(60)).await;
    assert!(synced(&session).is_empty());
}

#[tokio::test]
async fn what_the_person_saw_last_is_there_when_the_app_opens_again() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.tmp/heimdall-host-tests")
        .join(format!("{}-store", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let open = |plans: Vec<heimdall_types::Plan>| {
        let mut work = FakeWork {
            plans: Mutex::new(plans.into()),
            ..FakeWork::default()
        };
        work.keeps.folder = Some(folder.clone());
        Session::new(work, Handle::current())
    };
    let first = open(vec![plan("one", 1)]);
    assert_eq!(first.follow().borrow().snapshot, None);
    first.set_shown(true);
    until(&first, is_planned("one")).await;
    let closed = Closed {
        backups: [Game::Terraria].into(),
        ..Closed::default()
    };
    first.keep_closed(&closed);
    sleep(Duration::from_millis(100)).await;

    let second = open(vec![]);
    assert!(second.follow().borrow().snapshot.is_some());
    assert_eq!(second.closed(), closed);
    sleep(Duration::from_millis(100)).await;
    // The widgets still have the last comparison, before any new read.
    let list = second.work().keeps.lists.lock().unwrap().pop().unwrap();
    assert_eq!(list.counterpart.as_deref(), Some("Moto"));
    assert!(list.compared_at.is_some());

    // Half a file is as good as none.
    fs::write(folder.join("screen/comparison.json"), "{").unwrap();
    let third = open(vec![]);
    sleep(Duration::from_millis(100)).await;
    let list = third.work().keeps.lists.lock().unwrap().pop().unwrap();
    assert_eq!(list.compared_at, None);
    fs::remove_dir_all(folder).unwrap();
}

#[tokio::test]
async fn working_ahead_is_as_the_person_left_it() {
    let session = session([]);
    assert_eq!(session.works_ahead().await, Ok(Ahead::default()));
    let on = Ahead {
        on: true,
        ..Ahead::default()
    };
    session.set_works_ahead(on).await.unwrap();
    assert_eq!(session.works_ahead().await, Ok(on));
}

/// From the session to what Kotlin gets, with the real engine in between.
#[tokio::test(start_paused = true)]
async fn android_may_take_its_time_to_add_a_shortcut() {
    let session = session([]);
    assert_eq!(session.shortcuts().await, Some(Shortcuts::default()));
    for shortcut in [Shortcut::Tile, Shortcut::Widget(WidgetKind::Save)] {
        assert_eq!(session.add_shortcut(shortcut).await, Ok(true));
        assert!(shortcut.is_there(session.shortcuts().await.as_ref()));
    }
}

#[tokio::test]
async fn the_widgets_and_the_switches_reach_kotlin() {
    let (phone, _, _events) = super::phone("keeper");
    let folder = heimdall_engine::Host::private_folder(&phone).unwrap();
    let calls = phone.kotlin().calls.clone();
    let engine = heimdall_engine::Engine::new(phone);
    let account = GoogleAccount::new(super::phone("keeper-drive").0);
    let session = Session::new(WithDrive::new(engine, account), Handle::current());
    assert!(folder.join("screen").is_dir());
    assert!(session.works_ahead().await.unwrap().on);
    let sends = Ahead {
        on: true,
        sends: true,
        refused: false,
    };
    session.set_works_ahead(sends).await.unwrap();
    // This Kotlin has no status to give, and the widgets say so.
    session.set_shown(true);
    let payload_of = |wanted: &str| {
        let calls = calls.lock().unwrap();
        let mut found = calls.iter().filter(|(_, command, _)| command == wanted);
        found.next().map(|(_, _, payload)| payload.clone())
    };
    let glance = loop {
        match payload_of("showGlance") {
            Some(glance) => break glance,
            None => sleep(Duration::from_millis(5)).await,
        }
    };
    let glance: serde_json::Value = serde_json::from_str(&glance).unwrap();
    assert_eq!(glance["glance"]["title"], heimdall_view::panel::NO_STATUS);
    let switches: serde_json::Value =
        serde_json::from_str(&payload_of("setWorksAhead").unwrap()).unwrap();
    assert_eq!(switches, serde_json::json!({ "on": true, "sends": true }));
    fs::remove_dir_all(folder).unwrap();
}
