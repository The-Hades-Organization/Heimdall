//! What Heimdall does on this phone, whatever draws the screens: the saves, the ADB of
//! this phone, the connection with the other one, the shortcuts and the work with the app
//! closed. [`Engine`] has one method for each thing that an interface can ask for.
//!
//! # What a host has to provide
//!
//! A host is the program that has the screens. It implements [`Host`], makes one
//! [`Engine`] per process and calls [`Engine::start`] once:
//!
//! - **The data folder** ([`Host::private_folder`]). The key of this phone, the pair and
//!   the ledger are there. For whoever comes from v1.x it has to be the folder that Tauri
//!   used, the root of the data of the app, or the person has to pair everything again.
//!   Two engines must never share it. `Background.kt` has to give the same one to the
//!   work with the app closed.
//! - **A Tokio runtime** ([`Host::runtime`]), with time and I/O enabled, that lives as
//!   long as the process and not as long as a screen. The futures of the engine have to
//!   be polled inside it, and best in tasks of it: a sync dropped because its screen is
//!   gone stops being followed. Several run at the same time, so one that waits, such as
//!   [`Engine::wait_for_peer`] or [`Engine::pair`], must not hold back the others.
//! - **The calls to Kotlin** ([`Host::call`]), by the names and the JSON of the
//!   `@Command` methods of `BridgePlugin.kt`:
//!   `status`, `colors`, `openGameInfo`, `openAboutPhone`, `openWirelessDebugging`,
//!   `privilegedProgram`, `createBoxes`, `findAdb`, `turnOnWirelessDebugging`,
//!   `awaitPairingCode`, `endPairing`, `phone`, `announce`, `find`, `stopNetwork`,
//!   `allowLocalNetwork`, `scan`, `keepScreenOn`, `showCopy`, `endCopy`,
//!   `allowNotifications`, `showGlance`, `shortcuts`, `addTile`, `addWidget`,
//!   `takeShortcut`, `worksAhead` and `setWorksAhead`.
//! - **The way to the interface** ([`Host::tell`]). An [`Event`] is news and not a
//!   queue: an interface that was not there asks for [`Engine::link_state`],
//!   [`Engine::arrivals`] and [`Engine::take_shortcut`] when it comes.
//! - **Whether the app is on the screen** ([`Engine::set_on_screen`]), each time that
//!   changes. The engine takes it to be there from the start. It only listens for the
//!   other phone while it is, or while a copy goes on.
//!
//! The work with the app closed needs no engine: `Background.kt` calls the functions of
//! `background.rs` by their JNI names, in the library that `Native` loaded. The host only
//! has to link this crate in that library.
//!
//! Every message in an error is ready for the person to read, in Portuguese.

mod access;
mod android;
#[cfg_attr(not(target_os = "android"), allow(dead_code))] // Called from Kotlin.
mod background;
mod commands;
mod connection;
mod copies;
mod phone;
mod presence;
mod sentences;
mod shortcuts;
#[cfg(test)]
mod tests;

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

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

    /// Must not wait for the interface.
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
}

impl<H: Host> Engine<H> {
    pub fn new(host: H) -> Arc<Self> {
        Arc::new(Self {
            host,
            access: Access::default(),
            connection: Connection::default(),
            open_here: OpenHere::default(),
            pairing: Pairing::default(),
            press: Press::default(),
            last_list: LastList::default(),
        })
    }

    /// Begins to listen for the other phone, and to show the copies outside the app.
    pub fn start(self: &Arc<Self>) {
        let runtime = self.host.runtime();
        runtime.spawn(connection::follow_the_screen(self.clone()));
        runtime.spawn(shortcuts::follow_the_copies(self.clone()));
        runtime.spawn(phone::keep_screen_on_while_copying(self.clone()));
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
