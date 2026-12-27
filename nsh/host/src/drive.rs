//! The Google Drive of the person: signing in, sending and bringing. Nothing here changes a
//! save: what comes from there waits for the same answer as any other arrival.

use std::future::Future;
use std::sync::Arc;

use heimdall_engine::{Engine, Host};
use heimdall_types::{DriveState, DriveTrouble, DriveVersion};
use heimdall_view::drive::{BROUGHT, SAME};

use crate::session::{BROKE, Note, Session, Work, caught};

type Answer<T> = Result<T, DriveTrouble>;

/// The part of [`crate::Work`] that this screen needs.
pub trait DriveWork: Send + Sync + 'static {
    fn drive_state(&self) -> impl Future<Output = Answer<DriveState>> + Send;
    fn drive_sign_in(&self) -> impl Future<Output = Answer<()>> + Send;
    fn drive_sign_out(&self) -> impl Future<Output = Answer<()>> + Send;
    fn drive_versions(&self) -> impl Future<Output = Answer<Vec<DriveVersion>>> + Send;
    /// Every save that is not there yet. `step` gets how many are done, and of how many.
    fn drive_send(
        &self,
        step: impl Fn(usize, usize) + Send + Sync,
    ) -> impl Future<Output = Answer<()>> + Send;
    /// Leaves it with the arrivals. False if this phone already has that version.
    fn drive_bring(&self, id: String) -> impl Future<Output = Answer<bool>> + Send;
}

impl<H: Host> DriveWork for Arc<Engine<H>> {
    async fn drive_state(&self) -> Answer<DriveState> {
        Engine::drive_state(self).await
    }

    async fn drive_sign_in(&self) -> Answer<()> {
        Engine::drive_sign_in(self).await
    }

    async fn drive_sign_out(&self) -> Answer<()> {
        Engine::drive_sign_out(self).await
    }

    // The next three wait for the mailbox (`heimdall-cloud`).
    async fn drive_versions(&self) -> Answer<Vec<DriveVersion>> {
        Err(DriveTrouble::Failed)
    }

    async fn drive_send(&self, _step: impl Fn(usize, usize) + Send + Sync) -> Answer<()> {
        Err(DriveTrouble::Failed)
    }

    async fn drive_bring(&self, _id: String) -> Answer<bool> {
        Err(DriveTrouble::Failed)
    }
}

/// One at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Looks at the account, and at what is there.
    Load,
    SignIn,
    SignOut,
    Send,
    /// The version with this id.
    Bring(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    /// `None` until Android says it.
    pub state: Option<DriveState>,
    pub task: Option<Task>,
    /// How many saves were sent, and of how many.
    pub progress: Option<(usize, usize)>,
    /// `None` until the first list.
    pub versions: Option<Vec<DriveVersion>>,
    /// Everything was sent since the screen opened.
    pub is_sent: bool,
    /// What did not work the last time.
    pub trouble: Option<(Task, DriveTrouble)>,
}

impl<W: Work> Session<W> {
    pub fn open_drive(self: &Arc<Self>) {
        self.change(|state| state.screens.drive.is_sent = false);
        self.run_drive(Task::Load);
    }

    /// Does nothing while another one goes on.
    pub fn run_drive(self: &Arc<Self>, task: Task) {
        let is_busy = self.change(|state| state.screens.drive.task.is_some());
        // Both read the saves, or write where a copy does.
        let moves = matches!(task, Task::Send | Task::Bring(_));
        if is_busy || (moves && self.is_blocked_by_copy()) {
            return;
        }
        let begins = self.change(|state| {
            let drive = &mut state.screens.drive;
            let begins = drive.task.is_none();
            if begins {
                drive.task = Some(task.clone());
                drive.trouble = None;
                drive.progress = None;
            }
            begins
        });
        if !begins {
            return;
        }
        let session = self.clone();
        self.runtime.spawn(async move {
            // No limit of its own: the person may take long at Google, and Drive has limits.
            let work = async { Ok(session.do_drive(&task).await) };
            let done = caught(BROKE, work).await;
            let done = done.unwrap_or(Err(DriveTrouble::Failed));
            session.change(|state| {
                let drive = &mut state.screens.drive;
                drive.task = None;
                drive.progress = None;
                drive.trouble = done.err().map(|trouble| (task, trouble));
            });
        });
    }

    async fn do_drive(self: &Arc<Self>, task: &Task) -> Answer<()> {
        match task {
            Task::Load => {
                let state = self.work.drive_state().await?;
                self.know_drive(state);
                if state == DriveState::SignedIn {
                    self.list_drive().await?;
                }
            }
            Task::SignIn => {
                self.work.drive_sign_in().await?;
                self.know_drive(DriveState::SignedIn);
                self.list_drive().await?;
            }
            Task::SignOut => {
                self.work.drive_sign_out().await?;
                self.know_drive(DriveState::SignedOut);
            }
            Task::Send => {
                self.change(|state| state.screens.drive.is_sent = false);
                let step = |done, all| {
                    self.change(|state| state.screens.drive.progress = Some((done, all)));
                };
                self.work.drive_send(step).await?;
                self.change(|state| state.screens.drive.is_sent = true);
                // What was sent is there, whatever the list says now.
                self.list_drive().await.ok();
            }
            Task::Bring(id) => {
                if self.work.drive_bring(id.clone()).await? {
                    self.load_arrivals();
                    self.tell(Note::GoHome);
                    self.notify(BROUGHT);
                } else {
                    self.notify(SAME);
                }
            }
        }
        Ok(())
    }

    /// Of another account, or of none, the old list is not true.
    fn know_drive(&self, now: DriveState) {
        self.change(|state| {
            let drive = &mut state.screens.drive;
            if drive.state != Some(now) {
                drive.versions = None;
                drive.is_sent = false;
            }
            drive.state = Some(now);
        });
    }

    async fn list_drive(&self) -> Answer<()> {
        let versions = self.work.drive_versions().await?;
        self.change(|state| state.screens.drive.versions = Some(versions));
        Ok(())
    }
}
