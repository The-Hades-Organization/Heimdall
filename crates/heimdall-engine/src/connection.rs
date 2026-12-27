//! What an interface can ask of the connection with the other phone, and its life on the
//! screen.

use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use heimdall_core::transfer::{AHEAD, INBOX, OUTBOX};
use heimdall_sync::{Folders, Link};
use heimdall_types::{Arrival, Choice, Copied, Invitation, LinkState, Peer, Plan, Report};
use serde::Deserialize;
use tokio::sync::{OnceCell, watch};
use tokio::time::{Instant, sleep};

use crate::copies::Copies;
use crate::phone::AndroidPhone;
use crate::presence::{self, Cover, Presence, Reception};
use crate::sentences::Queue;
use crate::{Engine, Host, background, shortcuts};

type Result<T> = std::result::Result<T, String>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// In the private folder.
pub const LINK_FOLDER: &str = "link";
pub const READY_FOLDER: &str = "ready";

/// How long the camera or a question of Android counts as being in the app. The answer may
/// come later, or never, and until then the other phone could reach this one.
const ASKING: Duration = Duration::from_secs(120);
const GIVEN_UP: &str = "O pareamento foi cancelado.";

pub struct Connection<H: Host> {
    /// Opened on first use, so that a failure can be tried again.
    link: OnceCell<Link<AndroidPhone<H>>>,
    presence: Presence,
    state: watch::Sender<LinkState>,
    copies: Copies,
    /// The last comparison, to say what a sync copies when no one is on the screen.
    plan: Mutex<Option<Plan>>,
    /// Changes when the person leaves the pairing.
    given_up: watch::Sender<u32>,
    /// One restore at a time, up to the look at what it left.
    restoring: Arc<tokio::sync::Mutex<()>>,
    /// Since when a restore may still be going on without anybody waiting for it.
    unsure_restore: Mutex<Option<Instant>>,
}

impl<H: Host> Default for Connection<H> {
    fn default() -> Self {
        Self {
            link: OnceCell::new(),
            presence: Presence::default(),
            state: watch::Sender::default(),
            copies: Copies::default(),
            plan: Mutex::default(),
            given_up: watch::Sender::default(),
            restoring: Arc::default(),
            unsure_restore: Mutex::default(),
        }
    }
}

impl<H: Host> Connection<H> {
    /// For whoever changes the state or wants to follow it.
    pub fn state(&self) -> &watch::Sender<LinkState> {
        &self.state
    }

    pub fn copies(&self) -> &Copies {
        &self.copies
    }

    pub fn presence(&self) -> &Presence {
        &self.presence
    }

    /// Waits for what the person answers over the app, and says that it still is in use for
    /// what comes next. `None` when they left the pairing meanwhile.
    async fn wait_for_person<T>(&self, asked: impl Future<Output = T>) -> Option<(T, Cover)> {
        let mut given_up = self.given_up.subscribe();
        let mut asked = pin!(asked);
        let cover = self.presence.cover();
        let answer = tokio::select! {
            answer = &mut asked => return Some((answer, cover)),
            _ = given_up.changed() => return None,
            () = sleep(ASKING) => {
                drop(cover);
                tokio::select! {
                    answer = asked => answer,
                    _ = given_up.changed() => return None,
                }
            }
        };
        Some((answer, self.presence.cover()))
    }

    fn keep_plan(&self, plan: Plan) {
        *lock(&self.plan) = Some(plan);
    }

    /// Empty for a plan that is no longer the last one, which the connection refuses.
    fn queue(&self, plan_id: &str, choices: &[Choice]) -> Queue {
        let plan = lock(&self.plan);
        plan.as_ref()
            .filter(|plan| plan.id == plan_id)
            .map_or_else(Queue::default, |plan| Queue::new(plan, choices))
    }
}

async fn open<H: Host>(engine: &Arc<Engine<H>>) -> Result<Link<AndroidPhone<H>>> {
    let private = engine.host.private_folder()?;
    engine.host.call::<()>("createBoxes", ()).await?;
    // Of a run cut short: the app on the screen ended it.
    heimdall_sync::clear(Path::new(AHEAD));
    let folders = Folders {
        ready: private.join(READY_FOLDER),
        arrived: private.join("arrived"),
        private: private.join(LINK_FOLDER),
        outbox: PathBuf::from(OUTBOX),
        inbox: PathBuf::from(INBOX),
    };
    Link::open(AndroidPhone::new(engine.clone()).await?, folders)
}

struct OnTheNetwork<'a, H: Host>(&'a Arc<Engine<H>>);

impl<H: Host> Reception for OnTheNetwork<'_, H> {
    async fn open(&self) -> Result<()> {
        self.0.link().await?.resume().await
    }

    async fn close(&self) {
        if let Some(link) = self.0.connection.link.get() {
            // A copy under way ends by itself, with no one waiting for it.
            drop(link.pause().await);
        }
        if let Err(error) = self.0.host.call::<()>("stopNetwork", ()).await {
            eprintln!("link: stop: {error:?}");
        }
    }
}

/// Listens for the other phone as the app enters and leaves the screen.
pub async fn follow_the_screen<H: Host>(engine: Arc<Engine<H>>) {
    presence::follow(&engine.connection.presence, OnTheNetwork(&engine)).await;
}

#[derive(Deserialize)]
struct Scanned {
    text: Option<String>,
}

impl<H: Host> Engine<H> {
    pub(crate) async fn link(self: &Arc<Self>) -> Result<&Link<AndroidPhone<H>>> {
        self.connection.link.get_or_try_init(|| open(self)).await
    }

    /// From Android 17 on, the person has to allow it. Asked only when they want to
    /// reach the other phone, never on opening the app.
    ///
    /// Unless `may_ask`, it only checks. Asking takes the app off the screen for a
    /// moment, and coming back compares again, so that comparison must not ask.
    async fn allow_local_network(&self, may_ask: bool) -> Result<()> {
        let payload = serde_json::json!({ "ask": may_ask });
        self.host.call("allowLocalNetwork", payload).await
    }

    /// The last state emitted, for an interface that was not there to hear it.
    pub fn link_state(&self) -> LinkState {
        self.connection.state.borrow().clone()
    }

    pub async fn peer(self: &Arc<Self>) -> Result<Option<Peer>> {
        Ok(self.link().await?.peer())
    }

    pub async fn invite(self: &Arc<Self>) -> Result<Invitation> {
        let asked = self.allow_local_network(true);
        let (allowed, _cover) = self
            .connection
            .wait_for_person(asked)
            .await
            .ok_or(GIVEN_UP)?;
        allowed?;
        self.link().await?.invite().await
    }

    pub async fn wait_for_peer(self: &Arc<Self>) -> Result<Peer> {
        let peer = self.link().await?.wait_for_peer().await?;
        // Only a paired phone is announced, and this one already was on the screen.
        self.connection.presence.paired();
        Ok(peer)
    }

    /// `None` when the person closed the camera without reading a code.
    pub async fn scan_invitation(self: &Arc<Self>) -> Result<Option<Peer>> {
        let asked = async {
            self.allow_local_network(true).await?;
            self.host.call::<Scanned>("scan", ()).await
        };
        let Some((scanned, _cover)) = self.connection.wait_for_person(asked).await else {
            return Ok(None);
        };
        match scanned?.text {
            Some(text) => self.link().await?.accept(&text).await.map(Some),
            None => Ok(None),
        }
    }

    /// The person left the pairing: nothing waits for the camera or for Android any more.
    pub async fn cancel_link(self: &Arc<Self>) -> Result<()> {
        self.connection
            .given_up
            .send_modify(|times| *times = times.wrapping_add(1));
        self.link().await?.cancel();
        Ok(())
    }

    pub async fn forget_peer(self: &Arc<Self>) -> Result<()> {
        self.link().await?.forget()?;
        // They were for that phone.
        background::forget(&self.host.private_folder()?, Path::new(AHEAD));
        Ok(())
    }

    pub async fn compare(self: &Arc<Self>, may_ask: bool) -> Result<Plan> {
        let asked = self.allow_local_network(may_ask);
        let (allowed, _cover) = self
            .connection
            .wait_for_person(asked)
            .await
            .ok_or(GIVEN_UP)?;
        allowed?;
        let plan = self.link().await?.compare().await?;
        self.connection.keep_plan(plan.clone());
        Ok(plan)
    }

    pub async fn sync(self: &Arc<Self>, plan_id: String, choices: Vec<Choice>) -> Result<Report> {
        let engine = self.clone();
        self.own(async move { engine.sync_now(plan_id, choices).await })
            .await
    }

    async fn sync_now(self: &Arc<Self>, plan_id: String, choices: Vec<Choice>) -> Result<Report> {
        let queue = self.connection.queue(&plan_id, &choices);
        if queue.is_empty() {
            return self.link().await?.sync(&plan_id, &choices).await;
        }
        let lead = self
            .connection
            .copies
            .lead(queue, self.connection.presence.cover());
        shortcuts::ask_for_notifications(self);
        let result = match self.link().await {
            Ok(link) => {
                let open_here = &self.open_here;
                // What was noted before belongs to a copy that the other phone asked for.
                open_here.take();
                let result = link.sync(&plan_id, &choices).await;
                result.map(|report| Report {
                    open_here: open_here.take(),
                    ..report
                })
            }
            Err(reason) => Err(reason),
        };
        lead.finish(&result);
        result
    }

    /// To be held until after [`Self::after_restoring`], which would otherwise speak of the
    /// next restore too.
    pub(crate) async fn restore_turn(&self) -> tokio::sync::OwnedMutexGuard<()> {
        self.connection.restoring.clone().lock_owned().await
    }

    /// For the restored version not to pass for one that came after the one it replaces.
    /// If that cannot be written, or this phone cannot even connect, what is known is
    /// forgotten. Without one of the two, nothing is restored.
    pub(crate) async fn before_restoring(self: &Arc<Self>) -> Result<()> {
        let noted = match self.link().await {
            Ok(link) => link.before_replacing(),
            Err(message) => Err(message),
        };
        let Err(message) = noted else {
            return Ok(());
        };
        eprintln!("history: {message}");
        let private = self.host.private_folder()?.join(LINK_FOLDER);
        let forgotten = heimdall_sync::forget_past(&private);
        if forgotten.is_err() {
            // Nothing will be restored.
            heimdall_sync::restore_ended(&private);
        }
        forgotten
    }

    pub(crate) fn unsure_restore(&self) -> Option<Instant> {
        *lock(&self.connection.unsure_restore)
    }

    /// Until [`Self::after_restoring`], what is known of the saves stays in doubt.
    pub(crate) fn doubt_restore(&self) {
        *lock(&self.connection.unsure_restore) = Some(Instant::now());
    }

    pub(crate) async fn after_restoring(self: &Arc<Self>) {
        // First, because what follows asks the program too.
        lock(&self.connection.unsure_restore).take();
        let noted = match self.link().await {
            Ok(link) => link.after_replacing().await,
            Err(message) => {
                if let Ok(private) = self.host.private_folder() {
                    heimdall_sync::restore_ended(&private.join(LINK_FOLDER));
                }
                Err(message)
            }
        };
        if let Err(message) = noted {
            eprintln!("history: {message}");
        }
    }

    /// What the other phone left here while its app was closed.
    pub async fn arrivals(self: &Arc<Self>) -> Result<Vec<Arrival>> {
        self.link().await?.arrivals().await
    }

    pub async fn use_arrival(self: &Arc<Self>, arrival: Arrival) -> Result<Copied> {
        let engine = self.clone();
        self.own(async move {
            // Leaving the screen does not stop the app from listening halfway.
            let _cover = engine.connection.presence.cover();
            engine.link().await?.use_arrival(&arrival).await
        })
        .await
    }

    pub async fn drop_arrival(
        self: &Arc<Self>,
        save_id: String,
        fingerprint: String,
    ) -> Result<()> {
        let link = self.link().await?;
        link.drop_arrival(&save_id, &fingerprint)
    }
}
