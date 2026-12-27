//! The screen of Google Drive, with an engine and an account that do what the test says.

use std::sync::Arc;

use heimdall_types::{Arrival, CloudFailure, CloudList, CloudSent, CloudState, DriveTrouble};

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
        Ok(CloudList::default())
    }

    async fn drive_send(&self, save_id: Option<String>) -> Result<CloudSent, String> {
        let id = save_id.unwrap_or_else(|| "all".into());
        self.drive.calls.lock().unwrap().push(id.clone());
        let mut sent = CloudSent::default();
        if self.drive.failing.lock().unwrap().contains(&id) {
            sent.failures.push(CloudFailure {
                save_id: id,
                reason: "Motivo.".into(),
            });
        } else {
            sent.sent.push(id);
        }
        Ok(sent)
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

    let last = session.work.drive.calls.lock().unwrap().last().cloned();
    session.work.drive.failing.lock().unwrap().extend(last);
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
