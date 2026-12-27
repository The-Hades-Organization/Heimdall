//! Commands of the connection with the other phone, and its life on the screen.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use heimdall_bridge::Bridge;
use heimdall_core::transfer::{AHEAD, INBOX, OUTBOX};
use heimdall_sync::{Folders, Link};
use heimdall_types::{Arrival, Choice, Copied, Invitation, LinkState, Peer, Plan, Report};
use serde::Deserialize;
use tauri::{AppHandle, Manager, State, Window, WindowEvent, Wry};
use tokio::sync::{OnceCell, watch};

use crate::background;
use crate::copies::Copies;
use crate::phone::{AndroidPhone, OpenHere};
use crate::presence::{self, Presence, Reception};
use crate::sentences::Queue;
use crate::shortcuts;

type Result<T> = std::result::Result<T, String>;

const NO_PRIVATE_FOLDER: &str = "O Heimdall não encontrou a própria pasta no celular. \
     Feche o app, abra de novo e repita.";

/// In the private folder.
pub const LINK_FOLDER: &str = "link";
pub const READY_FOLDER: &str = "ready";

#[derive(Default)]
pub struct Connection {
    /// Opened on first use, so that a failure can be tried again.
    link: OnceCell<Link<AndroidPhone>>,
    presence: Presence,
    state: watch::Sender<LinkState>,
    copies: Copies,
    /// The last comparison, to say what a sync copies when no one is on the screen.
    plan: Mutex<Option<Plan>>,
}

impl Connection {
    async fn link(&self, app: &AppHandle) -> Result<&Link<AndroidPhone>> {
        self.link.get_or_try_init(|| open(app)).await
    }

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

    fn keep_plan(&self, plan: Plan) {
        *self.plan.lock().unwrap_or_else(PoisonError::into_inner) = Some(plan);
    }

    /// Empty for a plan that is no longer the last one, which the connection refuses.
    fn queue(&self, plan_id: &str, choices: &[Choice]) -> Queue {
        let plan = self.plan.lock().unwrap_or_else(PoisonError::into_inner);
        plan.as_ref()
            .filter(|plan| plan.id == plan_id)
            .map_or_else(Queue::default, |plan| Queue::new(plan, choices))
    }
}

/// Where only this app gets.
pub fn private_folder(app: &AppHandle) -> Result<PathBuf> {
    app.path().app_data_dir().map_err(|error| {
        eprintln!("private folder: {error}");
        NO_PRIVATE_FOLDER.into()
    })
}

async fn open(app: &AppHandle) -> Result<Link<AndroidPhone>> {
    let private = private_folder(app)?;
    app.state::<Bridge<Wry>>()
        .call::<()>("createBoxes", ())
        .await?;
    // Of a run cut short: the app on the screen ended it.
    heimdall_sync::clear(Path::new(AHEAD));
    let folders = Folders {
        ready: private.join(READY_FOLDER),
        arrived: private.join("arrived"),
        private: private.join(LINK_FOLDER),
        outbox: PathBuf::from(OUTBOX),
        inbox: PathBuf::from(INBOX),
    };
    Link::open(AndroidPhone::new(app.clone()).await?, folders)
}

struct OnTheNetwork<'a> {
    app: &'a AppHandle,
    connection: &'a Connection,
}

impl Reception for OnTheNetwork<'_> {
    async fn open(&self) -> Result<()> {
        self.connection.link(self.app).await?.resume().await
    }

    async fn close(&self) {
        if let Some(link) = self.connection.link.get() {
            // A copy under way ends by itself, with no one waiting for it.
            drop(link.pause().await);
        }
        let bridge = self.app.state::<Bridge<Wry>>();
        if let Err(error) = bridge.call::<()>("stopNetwork", ()).await {
            eprintln!("link: stop: {error:?}");
        }
    }
}

/// Listens for the other phone as the app enters and leaves the screen.
pub async fn follow_the_screen(app: AppHandle) {
    let connection = app.state::<Connection>();
    let reception = OnTheNetwork {
        app: &app,
        connection: &connection,
    };
    presence::follow(&connection.presence, reception).await;
}

#[cfg_attr(not(mobile), allow(unused_variables))] // Only phones suspend a window.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    #[cfg(mobile)]
    match event {
        WindowEvent::Suspended => window.state::<Connection>().presence.set_on_screen(false),
        WindowEvent::Resumed => {
            window.state::<Connection>().presence.set_on_screen(true);
            shortcuts::on_resumed(window.app_handle());
        }
        _ => {}
    }
}

/// From Android 17 on, the person has to allow it. Asked only when they want to
/// reach the other phone, never on opening the app.
///
/// Unless `may_ask`, it only checks. Asking takes the app off the screen for a
/// moment, and coming back compares again, so that comparison must not ask.
async fn allow_local_network(app: &AppHandle, may_ask: bool) -> Result<()> {
    let bridge = app.state::<Bridge<Wry>>();
    let payload = serde_json::json!({ "ask": may_ask });
    Ok(bridge.call("allowLocalNetwork", payload).await?)
}

/// The last state emitted, for an interface that was not there to hear it.
#[tauri::command]
pub fn link_state(connection: State<'_, Connection>) -> LinkState {
    connection.state.borrow().clone()
}

#[tauri::command]
pub async fn peer(app: AppHandle, connection: State<'_, Connection>) -> Result<Option<Peer>> {
    Ok(connection.link(&app).await?.peer())
}

#[tauri::command]
pub async fn invite(app: AppHandle, connection: State<'_, Connection>) -> Result<Invitation> {
    let _cover = connection.presence.cover();
    allow_local_network(&app, true).await?;
    connection.link(&app).await?.invite().await
}

#[tauri::command]
pub async fn wait_for_peer(app: AppHandle, connection: State<'_, Connection>) -> Result<Peer> {
    let peer = connection.link(&app).await?.wait_for_peer().await?;
    // Only a paired phone is announced, and this one already was on the screen.
    connection.presence.paired();
    Ok(peer)
}

#[derive(Deserialize)]
struct Scanned {
    text: Option<String>,
}

/// `None` when the person closed the camera without reading a code.
#[tauri::command]
pub async fn scan_invitation(
    app: AppHandle,
    connection: State<'_, Connection>,
) -> Result<Option<Peer>> {
    let _cover = connection.presence.cover();
    allow_local_network(&app, true).await?;
    let scanned: Scanned = app.state::<Bridge<Wry>>().call("scan", ()).await?;
    match scanned.text {
        Some(text) => connection.link(&app).await?.accept(&text).await.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn cancel_link(app: AppHandle, connection: State<'_, Connection>) -> Result<()> {
    connection.link(&app).await?.cancel();
    Ok(())
}

#[tauri::command]
pub async fn forget_peer(app: AppHandle, connection: State<'_, Connection>) -> Result<()> {
    connection.link(&app).await?.forget()?;
    // They were for that phone.
    background::forget(&private_folder(&app)?, Path::new(AHEAD));
    Ok(())
}

#[tauri::command]
pub async fn compare(
    app: AppHandle,
    connection: State<'_, Connection>,
    may_ask: bool,
) -> Result<Plan> {
    let _cover = connection.presence.cover();
    allow_local_network(&app, may_ask).await?;
    let plan = connection.link(&app).await?.compare().await?;
    connection.keep_plan(plan.clone());
    Ok(plan)
}

#[tauri::command]
pub async fn sync(
    app: AppHandle,
    connection: State<'_, Connection>,
    plan_id: String,
    choices: Vec<Choice>,
) -> Result<Report> {
    let queue = connection.queue(&plan_id, &choices);
    if queue.is_empty() {
        return connection.link(&app).await?.sync(&plan_id, &choices).await;
    }
    let lead = connection.copies.lead(queue, connection.presence.cover());
    shortcuts::ask_for_notifications(&app);
    let result = match connection.link(&app).await {
        Ok(link) => {
            let open_here = app.state::<OpenHere>();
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

/// What the other phone left here while its app was closed.
#[tauri::command]
pub async fn arrivals(app: AppHandle, connection: State<'_, Connection>) -> Result<Vec<Arrival>> {
    connection.link(&app).await?.arrivals().await
}

#[tauri::command]
pub async fn use_arrival(
    app: AppHandle,
    connection: State<'_, Connection>,
    arrival: Arrival,
) -> Result<Copied> {
    // Leaving the screen does not stop the app from listening halfway.
    let _cover = connection.presence.cover();
    connection.link(&app).await?.use_arrival(&arrival).await
}

#[tauri::command]
pub async fn drop_arrival(
    app: AppHandle,
    connection: State<'_, Connection>,
    save_id: String,
    fingerprint: String,
) -> Result<()> {
    let link = connection.link(&app).await?;
    link.drop_arrival(&save_id, &fingerprint).await
}
