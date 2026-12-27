//! The Google Drive of the person: signing in, sending and bringing. Nothing here changes a
//! save: what comes from there waits for the same answer as any other arrival.

use std::future::Future;
use std::ops::Deref;
use std::sync::Arc;

use heimdall_cloud::AccountState;
use heimdall_engine::{Engine, Host};
use heimdall_types::{Arrival, CloudAuto, CloudList, CloudSent, CloudState, DriveTrouble};
use heimdall_view::drive::{
    BROUGHT, NOT_READ, NOTHING_TO_SEND, SEND_CUT, folder_not_sent, not_all_sent,
};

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
    fn drive_auto(&self) -> impl Future<Output = Result<CloudAuto, String>> + Send;
    fn drive_set_auto(&self, on: bool) -> impl Future<Output = Result<(), String>> + Send;
    fn drive_list(&self) -> impl Future<Output = Result<CloudList, String>> + Send;
    /// Every save. One that fails does not stop the others.
    fn drive_send(&self) -> impl Future<Output = Result<CloudSent, String>> + Send;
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

    async fn drive_auto(&self) -> Result<CloudAuto, String> {
        self.engine.cloud_auto().await
    }

    async fn drive_set_auto(&self, on: bool) -> Result<(), String> {
        self.engine.set_cloud_auto(on).await
    }

    async fn drive_list(&self) -> Result<CloudList, String> {
        self.engine.cloud_list().await
    }

    async fn drive_send(&self) -> Result<CloudSent, String> {
        self.engine.cloud_send(None).await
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
    /// Turns sending by itself on or off.
    Auto(bool),
    Send,
    /// The version with this id.
    Bring(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    /// `None` until Android says it.
    pub state: Option<CloudState>,
    pub task: Option<Task>,
    /// `None` until Android says it.
    pub auto: Option<CloudAuto>,
    /// `None` until the first list.
    pub list: Option<CloudList>,
    /// Its screen shows, or did when the app was left.
    pub is_open: bool,
    /// The app was closed in the middle of the last send.
    pub was_cut: bool,
    /// Everything was sent since the screen opened.
    pub is_sent: bool,
    /// The saves may have changed since the list was asked for.
    pub is_old: bool,
    /// What did not work the last time.
    pub trouble: Option<(Task, DriveTrouble)>,
}

impl Drive {
    /// What a send that the end of the process cut leaves for the next one to tell.
    pub(crate) fn after(was_sending: bool) -> Self {
        let told = DriveTrouble::Told(SEND_CUT.into());
        Self {
            was_cut: was_sending,
            trouble: was_sending.then_some((Task::Send, told)),
            ..Self::default()
        }
    }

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
        self.change(|state| {
            state.screens.drive.is_open = true;
            state.screens.drive.is_sent = false;
        });
        self.run_drive(Task::Load);
    }

    /// Nothing more is asked of Drive by itself.
    pub fn close_drive(&self) {
        self.change(|state| state.screens.drive.is_open = false);
    }

    /// Does nothing while another one goes on.
    pub fn run_drive(self: &Arc<Self>, task: Task) {
        self.begin_drive(task, false);
    }

    /// The saves are other ones, or may be: nothing said about them before is true now.
    pub(crate) fn renew_drive(self: &Arc<Self>) {
        self.change(|state| {
            let drive = &mut state.screens.drive;
            drive.is_sent = false;
            drive.is_old = drive.is_old || drive.list.is_some() || drive.task.is_some();
            drive.list = None;
        });
        self.list_again();
    }

    fn list_again(self: &Arc<Self>) {
        let is_due = self.change(|state| {
            let drive = &state.screens.drive;
            drive.is_open
                && drive.is_old
                && drive.task.is_none()
                && drive.state == Some(CloudState::SignedIn)
        });
        if is_due {
            self.begin_drive(Task::Load, true);
        }
    }

    fn begin_drive(self: &Arc<Self>, task: Task, is_again: bool) {
        let is_busy = self.change(|state| state.screens.drive.task.is_some());
        if is_busy || (task.moves() && self.is_blocked_by_copy()) {
            return;
        }
        let begins = self.change(|state| {
            let drive = &mut state.screens.drive;
            let begins = drive.task.is_none();
            if begins {
                drive.task = Some(task.clone());
                drive.is_old = false;
                // What a send told stays while only the list is made again.
                let is_told = is_again
                    && matches!(
                        drive.trouble,
                        Some((Task::Send | Task::Bring(_), DriveTrouble::Told(_)))
                    );
                let is_cut = drive.was_cut && task == Task::Load;
                if !is_told && !is_cut {
                    drive.trouble = None;
                    drive.was_cut = false;
                }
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
                if let Err(trouble) = done {
                    drive.trouble = Some((task, trouble));
                }
            });
            session.list_again();
        });
    }

    async fn do_drive(self: &Arc<Self>, task: &Task) -> Answer<()> {
        match task {
            Task::Load => {
                let state = self.work.drive_state().await?;
                self.know_drive(state);
                match state {
                    CloudState::SignedIn => {
                        self.know_auto().await?;
                        self.list_drive().await?;
                    }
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
                self.know_auto().await?;
                self.list_drive().await?;
            }
            Task::SignOut => {
                self.work.drive_sign_out().await?;
                self.know_drive(CloudState::SignedOut);
            }
            Task::Auto(on) => {
                let changed = self.work.drive_set_auto(*on).await;
                self.know_auto().await?;
                changed.map_err(DriveTrouble::Told)?;
            }
            Task::Send => {
                self.change(|state| state.screens.drive.is_sent = false);
                self.store.keep_sending(true);
                let sent = caught(BROKE, async { Ok(self.send_drive().await) }).await;
                let sent = sent.unwrap_or(Err(DriveTrouble::Failed));
                self.store.keep_sending(false);
                self.change(|state| {
                    let drive = &mut state.screens.drive;
                    // A save that changed on the way may have gone as it was before.
                    drive.is_sent = sent.is_ok() && !drive.is_old;
                });
                // What it said of the last automatic one may no longer hold.
                self.know_auto().await.ok();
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

    async fn know_auto(&self) -> Answer<()> {
        let auto = self.work.drive_auto().await.map_err(DriveTrouble::Told)?;
        self.change(|state| state.screens.drive.auto = Some(auto));
        Ok(())
    }

    async fn send_drive(&self) -> Answer<()> {
        let sent = self.work.drive_send().await;
        let sent = self.understand(sent).await?;
        if let Some(first) = sent.failures.first() {
            let reason = not_all_sent(sent.failures.len(), &first.reason);
            return self.understand(Err(reason)).await;
        }
        let is_any_sent = !(sent.sent.is_empty() && sent.already.is_empty());
        let mut unread = sent.unread;
        for game in self.change(|state| state.unread_games()) {
            if !unread.contains(&game) {
                unread.push(game);
            }
        }
        if !unread.is_empty() {
            let told = folder_not_sent(&unread, is_any_sent);
            return Err(DriveTrouble::Told(told));
        }
        if !is_any_sent {
            return Err(DriveTrouble::Told(NOTHING_TO_SEND.into()));
        }
        // The engine only tells of what it could read now.
        let is_there = |id: &String| sent.sent.contains(id) || sent.already.contains(id);
        let on_screen = self.change(|state| state.save_ids());
        match on_screen.iter().filter(|id| !is_there(id)).count() {
            0 => Ok(()),
            missing => Err(DriveTrouble::Told(not_all_sent(missing, NOT_READ))),
        }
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
                drive.auto = None;
                drive.is_sent = false;
            }
            drive.state = Some(now);
        });
    }

    async fn list_drive(&self) -> Answer<()> {
        self.change(|state| state.screens.drive.is_old = false);
        let list = self.work.drive_list().await;
        let list = self.understand(list).await?;
        self.change(|state| {
            let drive = &mut state.screens.drive;
            // Of saves that changed meanwhile, another one is on its way.
            drive.list = (!drive.is_old).then_some(list);
        });
        Ok(())
    }
}
