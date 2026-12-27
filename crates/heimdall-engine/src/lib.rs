//! What Heimdall does on this phone, whatever draws the screens: the saves, the ADB of
//! this phone, the connection with the other one, the shortcuts and the work with the app
//! closed. [`Engine`] has one method for each thing that an interface can ask for.
//!
//! # What a host has to provide
//!
//! A host is the program that has the screens. It implements [`Host`], makes one
//! [`Engine`] per process and calls [`Engine::start`], with whether the app is on the
//! screen at that moment. What it owes:
//!
//! - **The data folder** ([`Host::private_folder`]). The key of this phone, the pair and
//!   the ledger are there. For whoever comes from v1.x it has to be the folder that Tauri
//!   used, the root of the data of the app, or the person has to pair everything again.
//!   Two engines must never share it. `Background.kt` has to give the same one to the
//!   work with the app closed.
//! - **A Tokio runtime** ([`Host::runtime`]), with time and I/O enabled, that lives as
//!   long as the process and not as long as a screen. The futures of the engine have to
//!   be polled inside it. Several run at the same time, so one that waits, such as
//!   [`Engine::wait_for_peer`] or [`Engine::pair`], must not hold back the others.
//!   Dropping one only loses its answer when it is a [`Engine::sync`],
//!   [`Engine::use_arrival`], [`Engine::restore`], [`Engine::accept`],
//!   [`Engine::close_game`] or [`Engine::pair`]: those go on to their end. Any other
//!   stops where it was, which changes no save.
//! - **The calls to Kotlin** ([`Host::call`]), by the names and the JSON of the
//!   `@Command` methods of `BridgePlugin.kt`:
//!   `status`, `colors`, `openGameInfo`, `openAboutPhone`, `openWirelessDebugging`,
//!   `privilegedProgram`, `createBoxes`, `findAdb`, `turnOnWirelessDebugging`,
//!   `awaitPairingCode`, `endPairing`, `phone`, `announce`, `find`, `stopNetwork`,
//!   `allowLocalNetwork`, `scan`, `keepScreenOn`, `showCopy`, `endCopy`,
//!   `allowNotifications`, `showGlance`, `shortcuts`, `addTile`, `addWidget`,
//!   `takeShortcut`, `worksAhead` and `setWorksAhead`; and, with an account, `driveAuto`
//!   and `setDriveAuto`.
//!   Each runs on the main thread, whatever thread the engine calls from: the Kotlin side
//!   has no locks and counts on it.
//! - **What Tauri did for `BridgePlugin.kt`**, all on the main thread. One object, made
//!   with the first activity, which also schedules the work with the app closed
//!   (`AheadJob.keepScheduled`). `Surfaces.onAppVisible` in each `onResume` and
//!   `Surfaces.onAppLeft` in each `onStop` of the interface: without them that work runs
//!   while the person uses the app, may refuse a restore, and is not ended by opening it.
//! - **The way to the interface** ([`Host::tell`]), in the order of the calls: one queue,
//!   and not one task for each event. A host that cannot keep the order reads
//!   [`Engine::link_state`] at each [`Event::Link`], or a copy that ended may seem to go
//!   on. No event is kept for later: an interface that was not there asks for
//!   [`Engine::link_state`], [`Engine::arrivals`] and [`Engine::take_shortcut`] when it
//!   comes.
//! - **Whether the app is on the screen** ([`Engine::set_on_screen`]), in each `onResume`
//!   and `onPause`, in order. Not `onStart`: the tile and the widgets may only pause the
//!   app, and coming back is when the engine looks for a press. The other phone can only
//!   reach this one, and leave a save in place here, while the app is on the screen or a
//!   copy goes on.
//! - **The Google account**, if it has one: [`Engine::with_account`] in place of
//!   [`Engine::new`]. Without it everything else works the same. The commands are those of
//!   `cloud.rs`; [`Engine::cloud_send`] also goes on to its end if dropped.
//! - **A log.** Failures that the person does not see go to the standard error, which
//!   Android throws away: the host sends it to logcat. The lines never have the name of a
//!   save, a code or a key.
//!
//! `OUTLIVES_ITS_SCREEN`, of each interface, says whether the engine goes on after the last
//! activity. If so, `CopyService` stays until the end of a copy when the app is swiped away.
//!
//! The work with the app closed needs no engine: `Background.kt` calls the functions of
//! `background.rs` by their JNI names, in the library that `Native` loaded. The host has
//! to link this crate in that library, besides what is said above of the Kotlin side.
//!
//! Every message in an error is ready for the person to read, in Portuguese.

mod access;
mod android;
pub mod auto;
#[cfg_attr(not(target_os = "android"), allow(dead_code))] // Called from Kotlin.
mod background;
#[cfg(target_os = "android")]
pub use background::kotlin::until_stopped;
mod cloud;
mod commands;
mod connection;
mod copies;
pub mod phone;
mod presence;
mod sentences;
mod shortcuts;
#[cfg(test)]
mod tests;

use std::future::{Future, pending};
use std::panic::resume_unwind;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use heimdall_cloud::Account;
use heimdall_types::LinkState;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::runtime::Handle;

use access::Access;
use android::Pairing;
use connection::Connection;
use phone::OpenHere;
use shortcuts::{LastList, Press};

/// What only the program with the screens can do. See the top of this crate.
pub trait Host: Send + Sync + 'static {
    /// Where only this app gets. The error is ready for the person to read.
    fn private_folder(&self) -> Result<PathBuf, String>;

    /// The name of the installed package, which gets the permission to turn on Wireless
    /// debugging.
    fn package(&self) -> String;

    fn runtime(&self) -> Handle;

    /// Calls a command of the Kotlin side. `()` is no argument. The error is ready for the
    /// person to read, also when the answer is not a `T`: the command may even have worked.
    fn call<T: DeserializeOwned + Send>(
        &self,
        command: &str,
        payload: impl Serialize + Send,
    ) -> impl Future<Output = Result<T, String>> + Send;

    /// Must deliver in the order of the calls, and neither wait nor panic: the engine may
    /// hold a lock.
    fn tell(&self, event: Event);
}

/// News for the interface.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The same that [`Engine::link_state`] says from now on.
    Link(LinkState),
    /// The other phone left a version here: see [`Engine::arrivals`].
    Arrival,
    /// The tile or a widget was pressed: see [`Engine::take_shortcut`].
    Shortcut,
}

/// One per process, for as long as it lives: the link holds the engine that holds it.
pub struct Engine<H: Host> {
    host: H,
    access: Access,
    connection: Connection<H>,
    open_here: OpenHere,
    pairing: Pairing,
    press: Press,
    last_list: LastList,
    has_started: AtomicBool,
    cloud: cloud::Cloud,
}

impl<H: Host> Engine<H> {
    pub fn new(host: H) -> Arc<Self> {
        Self::with_account(host, None)
    }

    /// With a place to leave saves away from the phones. `account` brings the way to it.
    pub fn with_account(host: H, account: Option<Arc<dyn Account>>) -> Arc<Self> {
        Arc::new(Self {
            cloud: cloud::Cloud::new(account),
            host,
            access: Access::default(),
            connection: Connection::default(),
            open_here: OpenHere::default(),
            pairing: Pairing::default(),
            press: Press::default(),
            last_list: LastList::default(),
            has_started: AtomicBool::new(false),
        })
    }

    /// Begins to follow the screen, to listen for the other phone while the app is there,
    /// and to show the copies outside the app. Without a screen, `is_on_screen` is false.
    /// Only the first call counts.
    pub fn start(self: &Arc<Self>, is_on_screen: bool) {
        if self.has_started.swap(true, Ordering::SeqCst) {
            return;
        }
        self.connection.presence().set_on_screen(is_on_screen);
        let runtime = self.host.runtime();
        runtime.spawn(connection::follow_the_screen(self.clone()));
        runtime.spawn(shortcuts::follow_the_copies(self.clone()));
        runtime.spawn(phone::keep_screen_on_while_copying(self.clone()));
    }

    /// Goes on to its end even if whoever asked stops waiting for it.
    pub(crate) async fn own<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> T {
        match self.host.runtime().spawn(work).await {
            Ok(done) => done,
            Err(error) => match error.try_into_panic() {
                Ok(panic) => resume_unwind(panic),
                // The runtime is ending, and whoever waits with it.
                Err(_) => pending().await,
            },
        }
    }

    /// Where an interface may also keep what is its own, in a folder of its own.
    pub fn private_folder(&self) -> Result<PathBuf, String> {
        self.host.private_folder()
    }

    pub fn set_on_screen(self: &Arc<Self>, on_screen: bool) {
        self.connection.presence().set_on_screen(on_screen);
        if on_screen {
            shortcuts::on_resumed(self);
        }
    }
}
