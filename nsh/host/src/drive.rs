//! The Google Drive of the person: signing in, sending and bringing. Nothing here changes a
//! save: what comes from there waits for the same answer as any other arrival.

use std::future::Future;
use std::ops::Deref;
use std::sync::Arc;

use heimdall_cloud::AccountState;
use heimdall_engine::{Engine, Host};
use heimdall_types::{Arrival, CloudList, CloudSent, CloudState, DriveTrouble, Snapshot};
use heimdall_view::drive::{BROUGHT, not_all_sent};

use crate::google::GoogleAccount;
use crate::session::{BROKE, Note, Session, Work, caught};

type Answer<T> = Result<T, DriveTrouble>;

/// The part of [`crate::Work`] that this screen needs. What a `String` says is for the person
/// to read.
pub trait DriveWork: Send + Sync + 'static {
    fn drive_state(&self) -> impl Future<Output = Answer<CloudState>> + Send;
    /// Waits for the person on the screen of Google.
    fn drive_sign_in(&self) -> impl Future<Output = Answer<()>> + Send;
    fn drive_sign_out(&self) -> impl Future<Output = Answer<()>> + Send;
    fn drive_list(&self) -> impl Future<Output = Result<CloudList, String>> + Send;
    /// Only this save, or every one.
    fn drive_send(
        &self,
        save_id: Option<String>,
    ) -> impl Future<Output = Result<CloudSent, String>> + Send;
    /// Leaves it with the arrivals.
    fn drive_fetch(&self, id: String) -> impl Future<Output = Result<Arrival, String>> + Send;
}

/// The engine, and the account whose Drive it uses.
pub struct WithDrive<H: Host> {
    engine: Arc<Engine<H>>,
    account: Arc<GoogleAccount<H>>,
}

impl<H: Host> WithDrive<H> {
    /// `account` is the one that the engine was made with.
    pub fn new(engine: Arc<Engine<H>>, account: Arc<GoogleAccount<H>>) -> Self {
        Self { engine, account }
    }
}

impl<H: Host> Deref for WithDrive<H> {
    type Target = Arc<Engine<H>>;

    fn deref(&self) -> &Self::Target {
        &self.engine
    }
}

impl<H: Host> DriveWork for WithDrive<H> {
    async fn drive_state(&self) -> Answer<CloudState> {
        Ok(match self.account.look().await? {
            AccountState::Unavailable => CloudState::Unavailable,
            AccountState::SignedOut => CloudState::SignedOut,
            AccountState::NeedsPerson => CloudState::NeedsPerson,
            AccountState::SignedIn => CloudState::SignedIn,
        })
    }

    async fn drive_sign_in(&self) -> Answer<()> {
        self.account.enter().await
    }

    async fn drive_sign_out(&self) -> Answer<()> {
        self.account.leave().await
    }

    async fn drive_list(&self) -> Result<CloudList, String> {
        self.engine.cloud_list().await
    }

    async fn drive_send(&self, save_id: Option<String>) -> Result<CloudSent, String> {
        self.engine.cloud_send(save_id).await
    }

    async fn drive_fetch(&self, id: String) -> Result<Arrival, String> {
        self.engine.cloud_fetch(id).await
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
    pub state: Option<CloudState>,
    pub task: Option<Task>,
    /// How many saves were sent, and of how many.
    pub progress: Option<(usize, usize)>,
    /// `None` until the first list.
    pub list: Option<CloudList>,
    /// Everything was sent since the screen opened.
    pub is_sent: bool,
    /// What did not work the last time.
    pub trouble: Option<(Task, DriveTrouble)>,
}

impl Drive {
    /// Both read the saves, or write where a copy does.
    pub(crate) fn is_moving(&self) -> bool {
        self.task.as_ref().is_some_and(Task::moves)
    }
}

impl Task {
    fn moves(&self) -> bool {
        matches!(self, Self::Send | Self::Bring(_))
    }
}

impl<W: Work> Session<W> {
    pub fn open_drive(self: &Arc<Self>) {
        self.change(|state| state.screens.drive.is_sent = false);
        self.run_drive(Task::Load);
    }

    /// Does nothing while another one goes on.
    pub fn run_drive(self: &Arc<Self>, task: Task) {
        let is_busy = self.change(|state| state.screens.drive.task.is_some());
        if is_busy || (task.moves() && self.is_blocked_by_copy()) {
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
                match state {
                    CloudState::SignedIn => self.list_drive().await?,
                    CloudState::NeedsPerson => return Err(DriveTrouble::NeedsPerson),
                    CloudState::Unavailable => return Err(DriveTrouble::NoServices),
                    CloudState::SignedOut => {}
                }
            }
            Task::SignIn => {
                self.work.drive_sign_in().await?;
                // It may be another account.
                self.know_drive(CloudState::SignedOut);
                self.know_drive(CloudState::SignedIn);
                self.list_drive().await?;
            }
            Task::SignOut => {
                self.work.drive_sign_out().await?;
                self.know_drive(CloudState::SignedOut);
            }
            Task::Send => {
                self.change(|state| state.screens.drive.is_sent = false);
                let sent = self.send_drive().await;
                self.change(|state| state.screens.drive.is_sent = sent.is_ok());
                // Some may be there even so.
                let listed = self.list_drive().await;
                sent.and(listed)?;
            }
            Task::Bring(id) => {
                let fetched = self.work.drive_fetch(id.clone()).await;
                self.understand(fetched).await?;
                self.load_arrivals();
                self.tell(Note::GoHome);
                self.notify(BROUGHT);
            }
        }
        Ok(())
    }

    /// One save at a time, so that the person sees it move.
    async fn send_drive(self: &Arc<Self>) -> Answer<()> {
        let ids = self.change(|state| state.snapshot().map(save_ids).unwrap_or_default());
        if ids.is_empty() {
            let sent = self.work.drive_send(None).await;
            return check(&[self.understand(sent).await?]);
        }
        let mut answers = Vec::new();
        for (done, id) in ids.iter().enumerate() {
            let progress = Some((done, ids.len()));
            self.change(|state| state.screens.drive.progress = progress);
            let sent = self.work.drive_send(Some(id.clone())).await;
            // What stops one stops the rest: the account, the network or the connection.
            answers.push(self.understand(sent).await?);
        }
        check(&answers)
    }

    /// The reason may be that only the person can go on, which has a way out of its own.
    async fn understand<T>(&self, answer: Result<T, String>) -> Answer<T> {
        match answer {
            Ok(value) => Ok(value),
            Err(reason) => Err(match self.work.drive_state().await {
                Ok(CloudState::NeedsPerson) => DriveTrouble::NeedsPerson,
                _ => DriveTrouble::Told(reason),
            }),
        }
    }

    /// Of another account, or of none, the old list is not true.
    fn know_drive(&self, now: CloudState) {
        self.change(|state| {
            let drive = &mut state.screens.drive;
            if drive.state != Some(now) {
                drive.list = None;
                drive.is_sent = false;
            }
            drive.state = Some(now);
        });
    }

    async fn list_drive(&self) -> Answer<()> {
        let list = self.work.drive_list().await;
        let list = self.understand(list).await?;
        self.change(|state| state.screens.drive.list = Some(list));
        Ok(())
    }
}

fn save_ids(snapshot: &Snapshot) -> Vec<String> {
    let saves = snapshot.games.iter().flat_map(|game| &game.saves);
    saves.map(|save| save.id.clone()).collect()
}

fn check(answers: &[CloudSent]) -> Answer<()> {
    let failures: Vec<_> = answers.iter().flat_map(|sent| &sent.failures).collect();
    match failures.first() {
        None => Ok(()),
        Some(first) => Err(DriveTrouble::Told(not_all_sent(
            failures.len(),
            &first.reason,
        ))),
    }
}
