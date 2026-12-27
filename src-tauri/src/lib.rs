//! Heimdall app: gives the Leptos interface what `heimdall-engine` does on this phone.

use std::path::PathBuf;
use std::sync::Arc;

use heimdall_bridge::Bridge;
use heimdall_engine::{Engine, Event, Host};
use heimdall_types::{
    ARRIVAL_EVENT, Action, Ahead, Arrival, Backups, Choice, Colors, Copied, Game, Glance,
    GlanceList, Invitation, LINK_EVENT, LinkState, Peer, Plan, Report, RestoreFailure, Restored,
    SHORTCUT_EVENT, Shortcuts, Snapshot, Status, WidgetKind,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, State, Window, WindowEvent, Wry};
use tokio::runtime::Handle;

type Result<T, E = String> = std::result::Result<T, E>;
type Heimdall<'a> = State<'a, Arc<Engine<Tauri>>>;

const NO_PRIVATE_FOLDER: &str = "O Heimdall não encontrou a própria pasta no celular. \
     Feche o app, abra de novo e repita.";

struct Tauri(AppHandle);

impl Host for Tauri {
    fn private_folder(&self) -> Result<PathBuf> {
        self.0.path().app_data_dir().map_err(|error| {
            eprintln!("private folder: {error}");
            NO_PRIVATE_FOLDER.into()
        })
    }

    fn package(&self) -> String {
        self.0.config().identifier.clone()
    }

    fn runtime(&self) -> Handle {
        tauri::async_runtime::handle().inner().clone()
    }

    async fn call<T: DeserializeOwned + Send>(
        &self,
        command: &str,
        payload: impl Serialize + Send,
    ) -> Result<T> {
        let bridge = self.0.state::<Bridge<Wry>>();
        Ok(bridge.call(command, payload).await?)
    }

    fn tell(&self, event: Event) {
        // Whatever it misses here, it asks for when it comes back.
        let told = match event {
            Event::Link(state) => self.0.emit(LINK_EVENT, state),
            Event::Arrival => self.0.emit(ARRIVAL_EVENT, ()),
            Event::Shortcut => self.0.emit(SHORTCUT_EVENT, ()),
        };
        if let Err(error) = told {
            eprintln!("the interface missed an event: {error}");
        }
    }
}

/// A plugin, because it has to be there before the first window.
fn engine() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("heimdall-engine")
        .setup(|app, _| {
            app.manage(Engine::new(Tauri(app.clone())));
            Ok(())
        })
        .build()
}

#[cfg_attr(not(mobile), allow(unused_variables))] // Only phones suspend a window.
fn on_window_event(window: &Window, event: &WindowEvent) {
    #[cfg(mobile)]
    match event {
        WindowEvent::Suspended => window.state::<Arc<Engine<Tauri>>>().set_on_screen(false),
        WindowEvent::Resumed => window.state::<Arc<Engine<Tauri>>>().set_on_screen(true),
        _ => {}
    }
}

/// Each command is the method of the engine with the same name.
macro_rules! commands {
    ($($name:ident($($argument:ident: $type:ty),*) -> $result:ty;)*) => {
        $(
            #[tauri::command]
            async fn $name(engine: Heimdall<'_>, $($argument: $type),*) -> $result {
                engine.$name($($argument),*).await
            }
        )*
    };
}

commands! {
    status() -> Result<Status>;
    prepare_pairing() -> Result<()>;
    pair() -> Result<bool>;
    read_saves() -> Result<Snapshot>;
    backups() -> Result<Backups>;
    restore(id: String) -> Result<Restored, RestoreFailure>;
    accept(id: String) -> Result<(), RestoreFailure>;
    close_game(game: Game) -> Result<()>;
    colors() -> Result<Colors>;
    perform(action: Action) -> Result<()>;
    peer() -> Result<Option<Peer>>;
    invite() -> Result<Invitation>;
    wait_for_peer() -> Result<Peer>;
    scan_invitation() -> Result<Option<Peer>>;
    cancel_link() -> Result<()>;
    forget_peer() -> Result<()>;
    compare(may_ask: bool) -> Result<Plan>;
    sync(plan_id: String, choices: Vec<Choice>) -> Result<Report>;
    arrivals() -> Result<Vec<Arrival>>;
    use_arrival(arrival: Arrival) -> Result<Copied>;
    drop_arrival(save_id: String, fingerprint: String) -> Result<()>;
    show_glance(glance: Glance) -> Result<()>;
    shortcuts() -> Result<Shortcuts>;
    add_tile() -> Result<bool>;
    add_widget(kind: WidgetKind) -> Result<bool>;
    take_shortcut() -> Result<bool>;
    works_ahead() -> Result<Ahead>;
    set_works_ahead(on: bool, sends: bool) -> Result<()>;
}

#[tauri::command]
fn link_state(engine: Heimdall<'_>) -> LinkState {
    engine.link_state()
}

#[tauri::command]
fn keep_list(engine: Heimdall<'_>, list: GlanceList) {
    engine.keep_list(list);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(heimdall_bridge::init())
        .plugin(engine())
        .setup(|app| {
            // This only runs with an activity, and Android does not report the first time
            // that it shows up.
            app.state::<Arc<Engine<Tauri>>>().start(true);
            Ok(())
        })
        .on_window_event(on_window_event)
        .invoke_handler(tauri::generate_handler![
            status,
            prepare_pairing,
            pair,
            read_saves,
            backups,
            restore,
            accept,
            close_game,
            colors,
            perform,
            link_state,
            peer,
            invite,
            wait_for_peer,
            scan_invitation,
            cancel_link,
            forget_peer,
            compare,
            sync,
            arrivals,
            use_arrival,
            drop_arrival,
            show_glance,
            keep_list,
            shortcuts,
            add_tile,
            add_widget,
            take_shortcut,
            works_ahead,
            set_works_ahead,
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the app");
}
