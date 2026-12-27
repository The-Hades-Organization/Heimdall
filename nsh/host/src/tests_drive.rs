//! The screen of Google Drive, with an engine and an account that do what the test says.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use heimdall_types::{
    Arrival, CloudAuto, CloudFailure, CloudList, CloudSent, CloudState, DriveTrouble, FolderState,
    Game, GameSaves, Snapshot,
};

use crate::drive::{Drive, DriveWork, Task};
use crate::session::Session;
use crate::tests::{FakeWork, session};
use crate::tests_screens::once;

impl DriveWork for FakeWork {
    async fn drive_state(&self) -> Result<CloudState, DriveTrouble> {
        let state = *self.drive.state.lock().unwrap();
        Ok(state.unwrap_or(CloudState::SignedOut))
    }

    async fn drive_sign_in(&self) -> Result<(), DriveTrouble> {
        if let Some(trouble) = self.drive.sign_in.lock().unwrap().take() {
            return Err(trouble);
        }
        *self.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
        Ok(())
    }

    async fn drive_sign_out(&self) -> Result<(), DriveTrouble> {
        *self.drive.state.lock().unwrap() = Some(CloudState::SignedOut);
        Ok(())
    }

    async fn drive_auto(&self) -> Result<CloudAuto, String> {
        Ok(self.drive.auto.lock().unwrap().clone())
    }

    async fn drive_set_auto(&self, on: bool) -> Result<(), String> {
        self.drive.auto.lock().unwrap().on = on;
        Ok(())
    }

    async fn drive_list(&self) -> Result<CloudList, String> {
        self.drive.lists.fetch_add(1, Ordering::Relaxed);
        Ok(CloudList::default())
    }

    async fn drive_send(&self) -> Result<CloudSent, String> {
        if self.drive.is_slow.load(Ordering::Relaxed) {
            self.may_end.notified().await;
        }
        let failing = self.drive.failing.lock().unwrap().clone();
        let failure = |save_id| CloudFailure {
            save_id,
            reason: "Motivo.".into(),
        };
        Ok(CloudSent {
            sent: vec!["other".into()],
            already: Vec::new(),
            failures: failing.into_iter().map(failure).collect(),
            unread: self.drive.unread.lock().unwrap().clone(),
        })
    }

    async fn drive_fetch(&self, _id: String) -> Result<Arrival, String> {
        Err("Sem internet.".into())
    }
}

async fn rest(session: &Arc<Session<FakeWork>>) -> Drive {
    let is_at_rest = |drive: &Drive| drive.task.is_none() && drive.state.is_some();
    let reading = once(session, |reading| is_at_rest(&reading.screens.drive)).await;
    reading.screens.drive
}

#[tokio::test(start_paused = true)]
async fn nothing_is_listed_until_the_person_signs_in() {
    let session = session([]);
    session.open_drive();
    let drive = rest(&session).await;
    assert_eq!(drive.state, Some(CloudState::SignedOut));
    assert_eq!((drive.list, drive.trouble), (None, None));

    *session.work.drive.sign_in.lock().unwrap() = Some(DriveTrouble::Refused);
    session.run_drive(Task::SignIn);
    let drive = rest(&session).await;
    assert_eq!(drive.trouble, Some((Task::SignIn, DriveTrouble::Refused)));
    assert_eq!(drive.state, Some(CloudState::SignedOut));

    session.run_drive(Task::SignIn);
    let drive = rest(&session).await;
    assert_eq!(drive.state, Some(CloudState::SignedIn));
    assert_eq!(drive.trouble, None);
    assert_eq!(drive.list, Some(CloudList::default()));

    session.run_drive(Task::SignOut);
    let drive = rest(&session).await;
    assert_eq!(drive.state, Some(CloudState::SignedOut));
    assert_eq!(drive.list, None);
}

#[tokio::test(start_paused = true)]
async fn a_save_that_did_not_go_is_never_told_as_sent() {
    let session = session([]);
    *session.work.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
    session.open_drive();
    rest(&session).await;
    session.run_drive(Task::Send);
    let drive = rest(&session).await;
    assert!(drive.is_sent && drive.trouble.is_none());

    session.work.drive.failing.lock().unwrap().push("a".into());
    session.run_drive(Task::Send);
    let drive = rest(&session).await;
    assert!(!drive.is_sent);
    let told = matches!(drive.trouble, Some((Task::Send, DriveTrouble::Told(_))));
    assert!(told);
}

#[tokio::test(start_paused = true)]
async fn a_lost_permission_asks_for_the_person_and_not_for_another_try() {
    let session = session([]);
    *session.work.drive.state.lock().unwrap() = Some(CloudState::NeedsPerson);
    let task = Task::Bring("version".into());
    session.run_drive(task.clone());
    let reading = once(&session, |r| r.screens.drive.trouble.is_some()).await;
    let trouble = reading.screens.drive.trouble;
    assert_eq!(trouble, Some((task, DriveTrouble::NeedsPerson)));
}

#[tokio::test(start_paused = true)]
async fn a_folder_that_was_not_read_is_never_told_as_sent() {
    let session = session([]);
    *session.work.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
    session.open_drive();
    let trouble_of_sending = async || {
        once(&session, |reading| {
            let drive = &reading.screens.drive;
            drive.task.is_none() && drive.list.is_some()
        })
        .await;
        session.run_drive(Task::Send);
        let drive = rest(&session).await;
        assert!(!drive.is_sent);
        match drive.trouble {
            Some((Task::Send, DriveTrouble::Told(told))) => told,
            other => panic!("{other:?}"),
        }
    };
    // The engine could not read it.
    session
        .work
        .drive
        .unread
        .lock()
        .unwrap()
        .push(Game::Stardew);
    let told = trouble_of_sending().await;
    assert!(
        told.contains("Só uma parte") && told.contains("Stardew"),
        "{told}"
    );
    session.work.drive.unread.lock().unwrap().clear();

    // And the list on the screen does not have it either.
    *session.work.keeps.snapshot.lock().unwrap() = Snapshot {
        taken_at: 1,
        games: vec![GameSaves {
            game: Game::Terraria,
            folder: FolderState::Failed,
            interrupted: false,
            interrupted_saves: Vec::new(),
            saves: Vec::new(),
            untouched: vec![],
        }],
    };
    session.set_shown(true);
    once(&session, |reading| reading.snapshot.is_some()).await;
    let told = trouble_of_sending().await;
    assert!(told.contains("Terraria"), "{told}");
}

#[tokio::test(start_paused = true)]
async fn after_playing_nothing_is_told_as_sent_and_the_list_is_made_again() {
    let session = session([]);
    *session.work.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
    session.set_shown(true);
    session.open_drive();
    rest(&session).await;
    session.run_drive(Task::Send);
    let sent = |reading: &crate::Reading| {
        let drive = &reading.screens.drive;
        drive.is_sent && drive.task.is_none() && drive.list.is_some()
    };
    once(&session, sent).await;
    let lists = || session.work.drive.lists.load(Ordering::Relaxed);
    let before = lists();

    session.set_shown(false);
    session.set_shown(true);
    let again = |reading: &crate::Reading| {
        let drive = &reading.screens.drive;
        !drive.is_sent && drive.task.is_none() && drive.list.is_some()
    };
    once(&session, again).await;
    assert!(lists() > before);

    // Without leaving, a read that finds other saves does the same.
    session.run_drive(Task::Send);
    once(&session, sent).await;
    let before = lists();
    let game = GameSaves {
        game: Game::Terraria,
        folder: FolderState::Read,
        interrupted: false,
        interrupted_saves: Vec::new(),
        saves: Vec::new(),
        untouched: vec![],
    };
    session.work.keeps.snapshot.lock().unwrap().games = vec![game];
    session.reload(true);
    once(&session, again).await;
    assert!(lists() > before);
}

#[tokio::test(start_paused = true)]
async fn coming_back_asks_drive_only_with_its_screen_open() {
    let session = session([]);
    *session.work.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
    session.set_shown(true);
    session.open_drive();
    once(&session, |r| r.screens.drive.list.is_some()).await;
    let lists = || session.work.drive.lists.load(Ordering::Relaxed);
    let come_back = async || {
        session.set_shown(false);
        session.set_shown(true);
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    };
    let before = lists();
    session.close_drive();
    come_back().await;
    assert_eq!(lists(), before);
    // The old list is not shown again, though.
    session.open_drive();
    once(&session, |r| r.screens.drive.list.is_some()).await;
    assert_eq!(lists(), before + 1);
    come_back().await;
    assert!(lists() > before + 1);
}

#[tokio::test(start_paused = true)]
async fn leaving_in_the_middle_of_a_send_ends_with_its_result() {
    let session = session([]);
    *session.work.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
    session.work.drive.is_slow.store(true, Ordering::Relaxed);
    session.set_shown(true);
    session.open_drive();
    rest(&session).await;
    session.work.drive.failing.lock().unwrap().push("a".into());
    session.run_drive(Task::Send);
    once(&session, |r| r.screens.drive.task == Some(Task::Send)).await;
    session.set_shown(false);
    session.close_drive();
    session.work.may_end.notify_one();
    let drive = rest(&session).await;
    assert!(!drive.is_sent);
    assert!(matches!(drive.trouble, Some((Task::Send, _))));
}

/// The process ended with the send.
#[tokio::test(start_paused = true)]
async fn a_send_that_was_cut_is_told_the_next_time() {
    let folder = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.tmp/heimdall-host-tests")
        .join(format!("{}-cut", std::process::id()));
    let start = || {
        let mut work = FakeWork::default();
        work.keeps.folder = Some(folder.clone());
        *work.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
        work.drive.is_slow.store(true, Ordering::Relaxed);
        Session::new(work, tokio::runtime::Handle::current())
    };
    let cut = start();
    cut.open_drive();
    rest(&cut).await;
    cut.run_drive(Task::Send);
    once(&cut, |r| r.screens.drive.task == Some(Task::Send)).await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;

    let next = start();
    next.open_drive();
    once(&next, |r| r.screens.drive.list.is_some()).await;
    let drive = rest(&next).await;
    let Some((Task::Send, DriveTrouble::Told(told))) = drive.trouble else {
        panic!("{:?}", drive.trouble);
    };
    assert!(told.contains("parou"), "{told}");
    // Sent now, it is over.
    next.run_drive(Task::Send);
    next.work.may_end.notify_one();
    let done = once(&next, |r| r.screens.drive.is_sent).await;
    assert_eq!(done.screens.drive.trouble, None);
    let last = start();
    last.open_drive();
    assert_eq!(rest(&last).await.trouble, None);
    std::fs::remove_dir_all(folder).unwrap();
}

#[tokio::test(start_paused = true)]
async fn sending_by_itself_is_off_until_the_person_turns_it_on() {
    let session = session([]);
    *session.work.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
    session.open_drive();
    let is_on = |drive: Drive| drive.auto.map(|auto| auto.on);
    assert_eq!(is_on(rest(&session).await), Some(false));
    session.run_drive(Task::Auto(true));
    assert_eq!(is_on(rest(&session).await), Some(true));
    session.run_drive(Task::Auto(false));
    assert_eq!(is_on(rest(&session).await), Some(false));
}

#[tokio::test(start_paused = true)]
async fn a_send_by_hand_looks_again_at_the_automatic_one() {
    let session = session([]);
    *session.work.drive.state.lock().unwrap() = Some(CloudState::SignedIn);
    session.work.drive.auto.lock().unwrap().failure = Some("why".into());
    session.open_drive();
    assert!(rest(&session).await.auto.unwrap().failure.is_some());
    session.work.drive.auto.lock().unwrap().failure = None;
    session.run_drive(Task::Send);
    assert_eq!(rest(&session).await.auto.unwrap().failure, None);
}
