//! The screen of Google Drive, with an engine and an account that do what the test says.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use heimdall_types::{
    Arrival, CloudFailure, CloudList, CloudSent, CloudState, DriveTrouble, FolderState, Game,
    GameSaves, Snapshot,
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

    async fn drive_list(&self) -> Result<CloudList, String> {
        self.drive.lists.fetch_add(1, Ordering::Relaxed);
        Ok(CloudList::default())
    }

    async fn drive_send(&self) -> Result<CloudSent, String> {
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
